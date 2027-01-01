//! The character lists of CID-keyed fonts: which number (CID) a character has in the public collections for Chinese,
//! Japanese and Korean. The built-in ones (`data/cid-lists.bin`, made by `cargo run -p glyphcraft-han-data -- cid-lists`)
//! come from the cid2code.txt files of cmap-resources (BSD-3-Clause, `data/LICENSE-cmap-resources.txt`). A font can hold a
//! list of its own, read from a CMap file, in the same form.
//!
//! Each list has every supplement: a CID belongs to the first supplement whose last CID is not below it.

use std::sync::OnceLock;

static DATA: &[u8] = include_bytes!("../data/cid-lists.bin");

/// The registry of the built-in lists, as it stands in a font.
pub const REGISTRY: &str = "Adobe"; // brand-ok: the CFF registry value

/// The first bytes of the unpacked file, with the version of its layout.
const MAGIC: &[u8] = b"CIDL\x01";
/// The largest unpacked file that is read.
const MAX_BYTES: usize = 4 << 20;
const MAX_LISTS: usize = 64;
const MAX_SUPPLEMENTS: usize = 64;
/// Longest ordering, in bytes.
const MAX_NAME: usize = 64;
/// Most codes of one list: every Unicode code point.
const MAX_CODES: usize = 0x11_0000;
const LAST_CODE: u32 = 0x10_FFFF;
/// Highest CID of a CID-keyed font.
const MAX_CID: u32 = 65_534;

/// Code points and their CIDs, in the order of the code points, each of them once.
pub type Codes = Vec<(u32, u32)>;

/// One character list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    /// The ordering: `Japan1`.
    pub ordering: String,
    /// The last CID of each supplement, from supplement 0; empty when it isn't known.
    pub last: Vec<u32>,
    pub codes: Codes,
    /// The CIDs of the vertical forms.
    pub vertical: Codes,
    /// For characters whose CID in `codes` came with a later supplement: the one they had before.
    pub before: Codes,
}

fn find(codes: &[(u32, u32)], code: u32) -> Option<u32> {
    let at = codes.binary_search_by_key(&code, |(code, _)| *code).ok()?;
    codes.get(at).map(|(_, cid)| *cid)
}

impl List {
    /// The highest supplement.
    pub fn newest(&self) -> u32 {
        u32::try_from(self.last.len().saturating_sub(1)).unwrap_or(0)
    }

    /// Whether `cid` is in `supplement`. Above the highest one that is known, every CID of the list is.
    pub fn holds(&self, cid: u32, supplement: u32) -> bool {
        let last = usize::try_from(supplement).ok().and_then(|at| self.last.get(at));
        last.or(self.last.last()).is_none_or(|last| cid <= *last)
    }

    /// The CID of the character `code` in `supplement`.
    pub fn cid(&self, code: u32, supplement: u32) -> Option<u32> {
        [&self.codes, &self.before].into_iter().filter_map(|codes| find(codes, code)).find(|cid| self.holds(*cid, supplement))
    }

    /// The CID of the vertical form of the character `code` in `supplement`.
    pub fn vertical(&self, code: u32, supplement: u32) -> Option<u32> {
        find(&self.vertical, code).filter(|cid| self.holds(*cid, supplement))
    }
}

/// The built-in lists, in the order they are offered. There are none when the data can't be read.
pub fn built_in() -> &'static [List] {
    static LISTS: OnceLock<Vec<List>> = OnceLock::new();
    LISTS.get_or_init(|| read(DATA).unwrap_or_default())
}

/// The built-in list of an ordering.
pub fn list(registry: &str, ordering: &str) -> Option<&'static List> {
    built_in().iter().find(|list| registry == REGISTRY && list.ordering == ordering)
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn number(&mut self) -> Option<u32> {
        let mut out = 0u32;
        for shift in [0u32, 7, 14, 21, 28] {
            let (first, rest) = self.0.split_first()?;
            self.0 = rest;
            out |= u32::from(first & 0x7F).checked_shl(shift).filter(|part| part >> shift == u32::from(first & 0x7F))?;
            if first & 0x80 == 0 {
                return Some(out);
            }
        }
        None
    }

    fn count(&mut self, most: usize) -> Option<usize> {
        usize::try_from(self.number()?).ok().filter(|count| *count <= most)
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn codes(&mut self) -> Option<Codes> {
        let count = self.count(MAX_CODES)?;
        // A code is at least two bytes.
        let mut out = Vec::with_capacity(count.min(self.0.len() / 2));
        let (mut next, mut expected) = (0u32, 0u32);
        for _ in 0..count {
            let code = next.checked_add(self.number()?).filter(|code| *code <= LAST_CODE)?;
            let apart = self.number()?;
            let half = apart >> 1;
            let cid = if apart & 1 == 0 { expected.checked_add(half)? } else { expected.checked_sub(half)?.checked_sub(1)? };
            out.push((code, Some(cid).filter(|cid| *cid <= MAX_CID)?));
            (next, expected) = (code.checked_add(1)?, cid.saturating_add(1));
        }
        Some(out)
    }
}

/// Reads what [`write`] made; `None` when it is damaged.
pub fn read(data: &[u8]) -> Option<Vec<List>> {
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, MAX_BYTES).ok()?;
    let mut bytes = Bytes(raw.strip_prefix(MAGIC)?);
    let count = bytes.count(MAX_LISTS)?;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let length = bytes.count(MAX_NAME)?;
        let ordering = std::str::from_utf8(bytes.take(length)?).ok()?.to_string();
        let supplements = bytes.count(MAX_SUPPLEMENTS)?;
        let last: Vec<u32> = (0..supplements).map(|_| bytes.number().filter(|cid| *cid <= MAX_CID)).collect::<Option<_>>()?;
        if !last.is_sorted() {
            return None;
        }
        out.push(List { ordering, last, codes: bytes.codes()?, vertical: bytes.codes()?, before: bytes.codes()? });
    }
    bytes.0.is_empty().then_some(out)
}

/// The file [`read`] reads. Codes stand as steps from the one before, and CIDs as what differs from the next one in the row.
pub fn write(lists: &[List]) -> Vec<u8> {
    let number = |out: &mut Vec<u8>, mut value: u32| {
        while value > 0x7F {
            out.push((value & 0x7F) as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    };
    let count = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
    let mut out = MAGIC.to_vec();
    number(&mut out, count(lists.len()));
    for list in lists {
        number(&mut out, count(list.ordering.len()));
        out.extend(list.ordering.as_bytes());
        number(&mut out, count(list.last.len()));
        list.last.iter().for_each(|cid| number(&mut out, *cid));
        for codes in [&list.codes, &list.vertical, &list.before] {
            number(&mut out, count(codes.len()));
            let (mut next, mut expected) = (0u32, 0u32);
            for (code, cid) in codes {
                number(&mut out, code.saturating_sub(next));
                let apart = match cid.checked_sub(expected) {
                    Some(more) => more << 1,
                    None => (expected.saturating_sub(*cid).saturating_sub(1) << 1) | 1,
                };
                number(&mut out, apart);
                (next, expected) = (code.saturating_add(1), cid.saturating_add(1));
            }
        }
    }
    miniz_oxide::deflate::compress_to_vec_zlib(&out, 9)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn the_lists_give_the_published_numbers() {
        let names: Vec<(&str, u32)> = built_in().iter().map(|list| (list.ordering.as_str(), list.newest())).collect();
        assert_eq!(names, [("Japan1", 7), ("GB1", 6), ("CNS1", 7), ("Korea1", 2), ("KR", 9), ("Manga1", 0)]);
        let japan = list(REGISTRY, "Japan1").unwrap();
        // A, あ, 亜, the era name that came with supplement 7, and the vertical 。
        assert_eq!([0x41, 0x3042, 0x4E9C].map(|code| japan.cid(code, 7).unwrap()), [34, 843, 1125]);
        assert_eq!((japan.cid(0x32FF, 7), japan.cid(0x32FF, 6)), (Some(23058), None));
        assert_eq!(japan.vertical(0x3002, 7), Some(7888));
        // The form of 2004 came with supplement 5; before, the character had the older one.
        assert_eq!([7, 3].map(|supplement| japan.cid(0x53A9, supplement)), [Some(20271), Some(1243)]);
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let list = List { ordering: "Own".into(), last: vec![9], codes: vec![(0x20, 1), (0x41, 9), (0x42, 3)], ..List::default() };
        let whole = write(std::slice::from_ref(&list));
        assert_eq!(read(&whole), Some(vec![list]));
        for cut in 0..whole.len() {
            assert_eq!(read(&whole[..cut]), None, "{cut}");
        }
        let pack = |raw: &[u8]| miniz_oxide::deflate::compress_to_vec_zlib(raw, 1);
        // A count far beyond the data, a code beyond Unicode, a CID below 0.
        for raw in [&b"CIDL\x01\x01\0\0\xFF\xFF\x3F"[..], b"CIDL\x01\x01\0\0\x01\xFF\xFF\xFF\x7F\0\0\0", b"CIDL\x01\x01\0\0\x01\0\x01\0\0"] {
            assert_eq!(read(&pack(raw)), None, "{raw:?}");
        }
    }
}
