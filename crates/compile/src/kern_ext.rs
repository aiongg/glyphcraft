//! Use Extension Kerning: the pair lookups of the kerning features written as `GPOS` extension
//! lookups (type 9), whose subtables are reached by 32-bit offsets.
//!
//! The feature compiler cannot mark a generated lookup as an extension, so the compiled `GPOS` is
//! read back and the pair lookups (type 2) that a `kern`, `dist` or `vkrn` feature lists are
//! wrapped. Hand-written kerning lookups in those features are wrapped too: the parameter
//! concerns the font's kerning, not only the generated part.

use std::collections::BTreeSet;

use read_fonts::{FontData, FontRead};
use write_fonts::from_obj::ToOwnedTable;
use write_fonts::tables::gpos::{ExtensionPosFormat1, ExtensionSubtable, Gpos, PositionLookup};
use write_fonts::tables::layout::Lookup;

/// The parameter's name, for messages.
pub(crate) const USE_EXTENSION_KERNING: &str = "Use Extension Kerning";

const KERNING_FEATURES: [[u8; 4]; 3] = [*b"kern", *b"dist", *b"vkrn"];

/// `gpos` with the kerning pair lookups as extension lookups. `None` when the table cannot be
/// read or written again, or has no pair lookup to wrap.
pub(crate) fn extend(gpos: &[u8]) -> Option<Vec<u8>> {
    let read = read_fonts::tables::gpos::Gpos::read(FontData::new(gpos)).ok()?;
    let mut table: Gpos = read.to_owned_table();
    let wanted: BTreeSet<usize> = table
        .feature_list
        .feature_records
        .iter()
        .filter(|r| KERNING_FEATURES.contains(&r.feature_tag.to_be_bytes()))
        .flat_map(|r| r.feature.lookup_list_indices.iter().map(|i| usize::from(*i)))
        .collect();
    let mut changed = false;
    for (index, lookup) in table.lookup_list.lookups.iter_mut().enumerate() {
        if !wanted.contains(&index) {
            continue;
        }
        let PositionLookup::Pair(pair) = &mut **lookup else { continue };
        // An extension lookup has its type in its subtables.
        if pair.subtables.is_empty() {
            continue;
        }
        let mut wrapped = Lookup::new(
            pair.lookup_flag,
            std::mem::take(&mut pair.subtables).into_iter().map(|s| ExtensionSubtable::Pair(ExtensionPosFormat1::new(2, s.into_inner()))).collect(),
        );
        wrapped.mark_filtering_set = pair.mark_filtering_set;
        **lookup = PositionLookup::Extension(wrapped);
        changed = true;
    }
    if !changed {
        return None;
    }
    write_fonts::dump_table(&table).ok()
}
