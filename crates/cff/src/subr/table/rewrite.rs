//! Rewriting a whole `CFF ` or `CFF2` table: DICT entries removed, the charstrings replaced, and
//! the table laid out again (row `tables.recompileCff`). Everything else is copied as
//! [`Table::write`] copies it.

use super::super::{CharstringSet, SubrError};
use super::{Entry, OP_MAXSTACK, Table};
use crate::cff2::{MAX_STACK, SPEC_DEFAULT_STACK};
use crate::write_options::deepest_stack;

/// What [`rewrite_table`] removes from the DICTs.
#[derive(Clone, Copy, Debug, Default)]
pub struct TableRewrite<'a> {
    /// Operators (`12 n` written as `1200 + n`) removed from the Top DICT and every Font DICT.
    pub top: &'a [u16],
    /// Operators removed from every Private DICT.
    pub private: &'a [u16],
    /// Remove `FamilyBlues` and `FamilyOtherBlues` from a Private DICT where their operands are
    /// the same as those of `BlueValues` and `OtherBlues`.
    pub dedupe_family_blues: bool,
}

const OP_BLUE_VALUES: u16 = 6;
const OP_OTHER_BLUES: u16 = 7;
const OP_FAMILY_BLUES: u16 = 8;
const OP_FAMILY_OTHER_BLUES: u16 = 9;

/// The table with the DICT entries `rewrite` names removed and the charstrings `edit` returns
/// from the table's own. `edit` must keep the number of glyphs and Font DICTs. Returns the table
/// and the operators removed, each once, in the order first found.
///
/// A `CFF2` table without `maxstack` whose new charstrings stack more operands than the
/// specification's default of 193 gets one, by the rule [`crate::cff2`] writes tables with.
pub fn rewrite_table(
    data: &[u8],
    cff2: bool,
    rewrite: &TableRewrite<'_>,
    edit: &mut dyn FnMut(&CharstringSet) -> Result<CharstringSet, SubrError>,
) -> Result<(Vec<u8>, Vec<u16>), SubrError> {
    let mut table = Table::read(data, cff2)?;
    let mut removed: Vec<u16> = Vec::new();
    let mut drop = |entries: &mut Vec<Entry>, ops: &[u16]| {
        entries.retain(|e| {
            let gone = ops.contains(&e.op);
            if gone && !removed.contains(&e.op) {
                removed.push(e.op);
            }
            !gone
        });
    };
    drop(&mut table.top, rewrite.top);
    if let Some(dicts) = table.font_dicts.as_mut() {
        for d in dicts.iter_mut() {
            drop(d, rewrite.top);
        }
    }
    for p in table.privates.iter_mut() {
        drop(p, rewrite.private);
        if rewrite.dedupe_family_blues {
            let same = |p: &[Entry], family: u16, own: u16| {
                let operands = |op: u16| p.iter().find(|e| e.op == op).map(|e| e.raw.as_slice());
                operands(family).is_some_and(|f| operands(own) == Some(f))
            };
            let mut ops = Vec::new();
            for (family, own) in [(OP_FAMILY_BLUES, OP_BLUE_VALUES), (OP_FAMILY_OTHER_BLUES, OP_OTHER_BLUES)] {
                if same(p.as_slice(), family, own) {
                    ops.push(family);
                }
            }
            drop(p, &ops);
        }
    }
    // A removed Encoding takes its data with it: the font has StandardEncoding.
    if !table.top.iter().any(|e| e.op == super::OP_ENCODING) {
        table.encoding = None;
    }
    let set = edit(&table.set)?;
    if cff2
        && set.charstrings != table.set.charstrings
        && !table.top.iter().any(|e| e.op == OP_MAXSTACK)
        && set.charstrings.iter().any(|code| deepest_stack(code) > SPEC_DEFAULT_STACK)
    {
        let mut raw = Vec::new();
        crate::number::encode_dict_int(MAX_STACK as i64, "maxstack", &mut raw).map_err(|e| SubrError::Invalid(e.to_string()))?;
        table.top.push(Entry { op: OP_MAXSTACK, raw, ints: vec![Some(MAX_STACK as i64)] });
    }
    Ok((table.write(&set)?, removed))
}
