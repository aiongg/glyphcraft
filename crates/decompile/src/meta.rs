//! The `meta` table of a compiled font read into the `meta Table` parameter the compiler writes
//! it from (`glyphcraft_compile::extras::meta_table`; row `open.compiledIsLossy`).
//!
//! Every record becomes an entry `{tag, data}` of the font's parameter, in table order. The data
//! of `dlng` and `slng` is their text (`Latn,Cyrl`); the data of any other tag is hexadecimal
//! text, because it is binary. The compiler writes only `dlng` and `slng`, with a warning for the
//! rest, so the other tags stay in the source without reaching a new export.
//!
//! Records past [`MAX_ENTRIES`] and data longer than [`MAX_DATA`] bytes are left out with a
//! warning, as are records whose data lies outside the table.

use glyphcraft_model::plist::{Array, Dict, Str, Value};
use skrifa::raw::FontRef;
use skrifa::raw::types::Tag;

use crate::Decompiled;

/// The tables [`import`] reads, which `lib.rs` leaves out of its "tables not read" warning.
pub(crate) const TABLES: [&str; 1] = ["meta"];

/// The font parameter the compiler reads (`glyphcraft_compile::extras::META_PARAM`).
pub const META_PARAM: &str = "meta Table";
/// Most records read.
pub const MAX_ENTRIES: usize = 4_096;
/// Longest data of one record, in bytes.
pub const MAX_DATA: usize = 4_096;

const HEADER: usize = 16;
const RECORD: usize = 12;

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Reads the `meta` table of `sfnt` into the `meta Table` parameter of `d.font`.
pub(crate) fn import(sfnt: &FontRef, d: &mut Decompiled) {
    let Some(table) = sfnt.table_data(Tag::new(b"meta")) else { return };
    let entries = read_table(table.as_bytes(), &mut d.warnings);
    if !entries.is_empty() {
        let list = Value::Array(Array { items: entries, ..Default::default() });
        std::sync::Arc::make_mut(&mut d.font.info).params.set(META_PARAM, list);
    }
}

/// The entries of the `meta` table in `bytes`.
fn read_table(bytes: &[u8], warnings: &mut Vec<String>) -> Vec<Value> {
    let Some(count) = u32_at(bytes, 12).filter(|_| u32_at(bytes, 0) == Some(1)) else {
        warnings.push("the `meta` table could not be read: its header is not version 1".into());
        return Vec::new();
    };
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    let room = bytes.len().saturating_sub(HEADER) / RECORD;
    if count > room {
        warnings.push(format!("the `meta` table lists {count} records but has room for {room}; the rest were left out"));
    }
    if count.min(room) > MAX_ENTRIES {
        warnings.push(format!("the `meta` table has {} records; only the first {MAX_ENTRIES} were read", count.min(room)));
    }
    let mut entries = Vec::new();
    let (mut outside, mut long, mut unreadable) = (0usize, 0usize, 0usize);
    for i in 0..count.min(room).min(MAX_ENTRIES) {
        let at = HEADER + i * RECORD;
        let (Some(tag), Some(offset), Some(length)) = (bytes.get(at..at + 4), u32_at(bytes, at + 4), u32_at(bytes, at + 8)) else { break };
        let (offset, length) = (usize::try_from(offset).unwrap_or(usize::MAX), usize::try_from(length).unwrap_or(usize::MAX));
        let Some(data) = offset.checked_add(length).and_then(|end| bytes.get(offset..end)) else {
            outside += 1;
            continue;
        };
        if data.len() > MAX_DATA {
            long += 1;
            continue;
        }
        let Some(tag) = std::str::from_utf8(tag).ok().filter(|t| t.bytes().all(|b| b.is_ascii_graphic() || b == b' ')) else {
            unreadable += 1;
            continue;
        };
        let text = if matches!(tag, "dlng" | "slng") {
            match std::str::from_utf8(data) {
                Ok(t) => t.trim().to_string(),
                Err(_) => {
                    unreadable += 1;
                    continue;
                }
            }
        } else {
            hex(data)
        };
        let mut entry = Dict::new();
        entry.insert("tag", Value::String(Str::new(tag)));
        entry.insert("data", Value::String(Str::new(text.as_str())));
        entries.push(Value::Dict(entry));
    }
    let too_long = format!("holds more than {MAX_DATA} bytes");
    for (n, what) in [(outside, "points outside the table"), (long, too_long.as_str()), (unreadable, "has a tag or text that cannot be read")] {
        if n > 0 {
            warnings.push(format!(
                "{n} {records} left out: each {what}",
                records = glyphcraft_model::noun(n, "record of the `meta` table was", "records of the `meta` table were")
            ));
        }
    }
    entries
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use glyphcraft_compile::{Flavour, Options, compile};
    use glyphcraft_model::Font;

    use super::*;

    pub(crate) fn languages() -> Font {
        let mut f = Font::new("Meta Sans");
        let entry = |tag: &str, data: &str| {
            let mut d = Dict::new();
            d.insert("tag", Value::String(Str::new(tag)));
            d.insert("data", Value::String(Str::new(data)));
            Value::Dict(d)
        };
        let list = Value::Array(Array { items: vec![entry("dlng", "Latn,Cyrl"), entry("slng", "Latn")], ..Default::default() });
        Arc::make_mut(&mut f.info).params.set(META_PARAM, list);
        f
    }

    fn meta_bytes(font: &[u8]) -> Vec<u8> {
        FontRef::new(font).unwrap().table_data(Tag::new(b"meta")).unwrap().as_bytes().to_vec()
    }

    #[test]
    fn an_opened_font_keeps_its_languages_and_exports_the_same_table() {
        let source = languages();
        let out = compile(&source, &source.default_target().unwrap(), Flavour::TrueType, &Options::default()).unwrap();
        let d = crate::decompile(&out.bytes, None).unwrap();
        assert!(!d.warnings.iter().any(|w| w.contains("meta")), "{:?}", d.warnings);
        let param = d.font.info.params.get(META_PARAM).and_then(Value::as_array).unwrap();
        let read: Vec<(&str, &str)> = param
            .items
            .iter()
            .map(|e| {
                let e = e.as_dict().unwrap();
                (e.get("tag").and_then(Value::as_str).unwrap(), e.get("data").and_then(Value::as_str).unwrap())
            })
            .collect();
        assert_eq!(read, [("dlng", "Latn,Cyrl"), ("slng", "Latn")]);
        let again = compile(&d.font, &d.font.default_target().unwrap(), Flavour::TrueType, &Options::default()).unwrap();
        assert_eq!(meta_bytes(&again.bytes), meta_bytes(&out.bytes));
    }

    /// A `meta` table of version 1 with `records` (tag, data offset, data length) and `data` after them.
    fn table(records: &[(&[u8; 4], u32, u32)], data: &[u8]) -> Vec<u8> {
        let mut t = Vec::new();
        for v in [1u32, 0, 0, u32::try_from(records.len()).unwrap()] {
            t.extend(v.to_be_bytes());
        }
        for (tag, offset, length) in records {
            t.extend(*tag);
            t.extend(offset.to_be_bytes());
            t.extend(length.to_be_bytes());
        }
        t.extend(data);
        t
    }

    #[test]
    fn other_tags_come_back_as_hex_and_a_record_past_the_table_end_is_left_out() {
        let first = u32::try_from(HEADER + 3 * RECORD).unwrap();
        let bytes = table(&[(b"dlng", first, 4), (b"bild", first + 4, 3), (b"slng", first + 100, 4)], b"Latn\x01\x02\xff");
        let mut warnings = Vec::new();
        let entries = read_table(&bytes, &mut warnings);
        let read: Vec<(&str, &str)> = entries
            .iter()
            .map(|e| {
                let e = e.as_dict().unwrap();
                (e.get("tag").and_then(Value::as_str).unwrap(), e.get("data").and_then(Value::as_str).unwrap())
            })
            .collect();
        assert_eq!(read, [("dlng", "Latn"), ("bild", "0102ff")]);
        assert!(warnings.iter().any(|w| w.contains("1 record of") && w.contains("outside the table")), "{warnings:?}");
    }

    #[test]
    fn a_count_beyond_the_table_is_read_as_far_as_the_table_goes() {
        let mut bytes = table(&[], b"");
        bytes.get_mut(12..16).unwrap().copy_from_slice(&1_000_000u32.to_be_bytes());
        let mut warnings = Vec::new();
        assert!(read_table(&bytes, &mut warnings).is_empty());
        assert!(warnings.iter().any(|w| w.contains("room for 0")), "{warnings:?}");
    }
}
