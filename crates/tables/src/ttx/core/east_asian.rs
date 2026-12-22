//! The double-byte encodings of old East Asian `name` records, as the Python codecs fontTools
//! uses map them, with fontTools' additions for the Macintosh ones (`encodings/codecs.py`, MIT).
//! `crates/tables/crosscheck/east_asian.py` writes the data and describes its form.

use std::collections::HashMap;
use std::sync::OnceLock;

static DATA: &[u8] = include_bytes!("../../../data/east_asian.bin");

/// One encoding: a table of the data, and the single bytes a Macintosh variant adds to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EastAsian {
    table: usize,
    extra: &'static [(u8, char)],
}

const SHIFT_JIS_TABLE: usize = 0;
const GB2312_TABLE: usize = 1;
const BIG5_TABLE: usize = 2;
const EUC_KR_TABLE: usize = 3;
const JOHAB_TABLE: usize = 4;

pub(crate) const SHIFT_JIS: EastAsian = EastAsian { table: SHIFT_JIS_TABLE, extra: &[] };
pub(crate) const GB2312: EastAsian = EastAsian { table: GB2312_TABLE, extra: &[] };
pub(crate) const BIG5: EastAsian = EastAsian { table: BIG5_TABLE, extra: &[] };
pub(crate) const EUC_KR: EastAsian = EastAsian { table: EUC_KR_TABLE, extra: &[] };
pub(crate) const JOHAB: EastAsian = EastAsian { table: JOHAB_TABLE, extra: &[] };
pub(crate) const MAC_JAPANESE: EastAsian =
    EastAsian { table: SHIFT_JIS_TABLE, extra: &[(0xFC, '|'), (0x80, '\\'), (0xA0, '\u{a0}'), (0xFD, '©'), (0xFE, '™'), (0xFF, '…')] };
pub(crate) const MAC_TRADITIONAL_CHINESE: EastAsian =
    EastAsian { table: BIG5_TABLE, extra: &[(0x80, '\\'), (0xA0, '\u{a0}'), (0xFD, '©'), (0xFE, '™'), (0xFF, '…')] };
pub(crate) const MAC_KOREAN: EastAsian =
    EastAsian { table: EUC_KR_TABLE, extra: &[(0x80, '\u{a0}'), (0x81, '₩'), (0x82, '—'), (0x83, '©'), (0xFE, '™'), (0xFF, '…')] };
pub(crate) const MAC_SIMPLIFIED_CHINESE: EastAsian =
    EastAsian { table: GB2312_TABLE, extra: &[(0x80, 'ü'), (0xA0, '\u{a0}'), (0xFD, '©'), (0xFE, '™'), (0xFF, '…')] };

/// The characters of one lead byte, from the trail byte `first` on.
struct Row {
    lead: u8,
    first: u8,
    units: &'static [u8],
}

impl Row {
    fn get(&self, trail: u8) -> Option<char> {
        let at = 2 * usize::from(trail.checked_sub(self.first)?);
        let unit = u16::from_be_bytes([*self.units.get(at)?, *self.units.get(at + 1)?]);
        char::from_u32(u32::from(unit)).filter(|c| *c != '\0')
    }
}

/// The rows of every encoding, by lead byte.
fn tables() -> &'static [Vec<Row>] {
    static TABLES: OnceLock<Vec<Vec<Row>>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut rest = DATA;
        let mut tables = Vec::new();
        while let Some((count, mut after)) = rest.split_first() {
            let mut rows = Vec::with_capacity(usize::from(*count));
            for _ in 0..*count {
                let Some(([lead, first, last], units)) = after.split_first_chunk::<3>() else { break };
                let len = 2 * (usize::from(last.saturating_sub(*first)) + 1);
                let Some((units, next)) = units.split_at_checked(len) else { break };
                rows.push(Row { lead: *lead, first: *first, units });
                after = next;
            }
            tables.push(rows);
            rest = after;
        }
        tables
    })
}

/// The code of every character of encoding `table`: one byte below 0x100, else two.
fn codes(table: usize) -> Option<&'static HashMap<char, u16>> {
    static CODES: OnceLock<Vec<HashMap<char, u16>>> = OnceLock::new();
    let all = CODES.get_or_init(|| {
        let codes = |rows: &Vec<Row>| {
            let mut map = HashMap::new();
            for row in rows {
                for trail in row.first..=u8::MAX {
                    if let Some(c) = row.get(trail) {
                        map.insert(c, u16::from_be_bytes([row.lead, trail]));
                    }
                }
            }
            map
        };
        tables().iter().map(codes).collect()
    });
    all.get(table)
}

impl EastAsian {
    /// The text of `bytes`; `None` when a byte has no meaning in the encoding.
    pub fn decode(self, bytes: &[u8]) -> Option<String> {
        let rows = tables().get(self.table)?;
        let row = |lead: u8| rows.binary_search_by_key(&lead, |r| r.lead).ok().and_then(|i| rows.get(i));
        let mut out = String::with_capacity(bytes.len());
        let mut rest = bytes;
        while let Some((&b, after)) = rest.split_first() {
            if b < 0x80 {
                out.push(char::from(b));
                rest = after;
                continue;
            }
            if let Some(c) = row(0).and_then(|r| r.get(b)) {
                out.push(c);
                rest = after;
            } else if let Some((c, next)) = after.split_first().and_then(|(trail, next)| Some((row(b)?.get(*trail)?, next))) {
                out.push(c);
                rest = next;
            } else {
                out.push(self.extra.iter().find(|(byte, _)| *byte == b)?.1);
                rest = after;
            }
        }
        Some(out)
    }

    /// The bytes of `c`, `None` when the encoding does not have it.
    pub fn encode(self, c: char) -> Option<Vec<u8>> {
        if c.is_ascii() {
            return Some(vec![c as u8]);
        }
        match codes(self.table)?.get(&c) {
            Some(code) => Some(code.to_be_bytes().into_iter().skip(usize::from(*code < 0x100)).collect()),
            None => self.extra.iter().find(|(_, extra)| *extra == c).map(|(byte, _)| vec![*byte]),
        }
    }
}
