//! `CFF ` and `CFF2`: the header, the Name, Top DICT and String INDEXes, the Top, Font and Private
//! DICTs, the charset, the charstrings by length, and the glyph names of a name-keyed charset.
//! DICT operators are named as Adobe Technical Note #5176 and the `CFF2` specification name them.

use glyphcraft_cff::raw::{DictEntry, Index, operator_len, parse_dict, read_dict_number, read_index};

use super::raw::{Ty, count, nth, peek};
use super::variations::item_variation_store;
use super::{Kids, MAX_LIST_ITEMS, Tree, join};
use crate::limits::MAX_GLYPHS;
use crate::sfnt::SfntFont;

/// Longest string a SID is shown as, in bytes: many glyphs may name one string.
const MAX_STRING: usize = 255;

const CHARSET: u16 = 15;
const CHAR_STRINGS: u16 = 17;
const PRIVATE: u16 = 18;
const SUBRS: u16 = 19;
const VSTORE: u16 = 24;
const ROS: u16 = 1230;
const FD_ARRAY: u16 = 1236;
const FD_SELECT: u16 = 1237;

fn operator_name(op: u16) -> Option<&'static str> {
    Some(match op {
        0 => "version",
        1 => "Notice",
        2 => "FullName",
        3 => "FamilyName",
        4 => "Weight",
        5 => "FontBBox",
        6 => "BlueValues",
        7 => "OtherBlues",
        8 => "FamilyBlues",
        9 => "FamilyOtherBlues",
        10 => "StdHW",
        11 => "StdVW",
        13 => "UniqueID",
        14 => "XUID",
        CHARSET => "charset",
        16 => "Encoding",
        CHAR_STRINGS => "CharStrings",
        PRIVATE => "Private",
        SUBRS => "Subrs",
        20 => "defaultWidthX",
        21 => "nominalWidthX",
        22 => "vsindex",
        VSTORE => "vstore",
        1200 => "Copyright",
        1201 => "isFixedPitch",
        1202 => "ItalicAngle",
        1203 => "UnderlinePosition",
        1204 => "UnderlineThickness",
        1205 => "PaintType",
        1206 => "CharstringType",
        1207 => "FontMatrix",
        1208 => "StrokeWidth",
        1209 => "BlueScale",
        1210 => "BlueShift",
        1211 => "BlueFuzz",
        1212 => "StemSnapH",
        1213 => "StemSnapV",
        1214 => "ForceBold",
        1217 => "LanguageGroup",
        1218 => "ExpansionFactor",
        1219 => "initialRandomSeed",
        1220 => "SyntheticBase",
        1221 => "PostScript",
        1222 => "BaseFontName",
        1223 => "BaseFontBlend",
        ROS => "ROS",
        1231 => "CIDFontVersion",
        1232 => "CIDFontRevision",
        1233 => "CIDFontType",
        1234 => "CIDCount",
        1235 => "UIDBase",
        FD_ARRAY => "FDArray",
        FD_SELECT => "FDSelect",
        1238 => "FontName",
        _ => return None,
    })
}

/// Where `part`, a slice of `d`, starts in it.
fn start_of(d: &[u8], part: &[u8]) -> usize {
    (part.as_ptr() as usize).saturating_sub(d.as_ptr() as usize).min(d.len())
}

/// The numbers before a DICT entry's operator; `blend` stands where the DICT has that operator.
fn operands(entry: &DictEntry) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < entry.raw.len() && out.len() <= MAX_LIST_ITEMS {
        if entry.raw.get(i) == Some(&23) {
            out.push("blend".to_string());
            i += 1;
            continue;
        }
        match read_dict_number(&entry.raw, i) {
            Ok((v, next)) => {
                out.push(v.to_string());
                i = next;
            }
            Err(e) => {
                out.push(e.to_string());
                break;
            }
        }
    }
    out
}

/// Operand `i` of operator `op` as an offset or size.
fn entry_number(entries: &[DictEntry], op: u16, i: usize) -> Option<usize> {
    entries.iter().find(|e| e.op == op).and_then(|e| e.int(i)).and_then(|v| usize::try_from(v).ok())
}

/// The string `sid` names: a standard string or one of the font's String INDEX.
fn string(strings: &Index<'_>, sid: i64) -> Option<String> {
    let sid = u16::try_from(sid).ok()?;
    if let Some(standard) = glyphcraft_cff::standard_string(sid) {
        return Some(standard.to_string());
    }
    let i = usize::from(sid).checked_sub(glyphcraft_cff::STANDARD_STRING_COUNT)?;
    strings.items.get(i).map(|s| String::from_utf8_lossy(s.get(..MAX_STRING).unwrap_or(s)).into_owned())
}

/// A DICT as one leaf per entry, and its entries.
fn dict(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], name: &str, bytes: &[u8], cff2: bool, strings: &Index<'_>) -> Vec<DictEntry> {
    let at = start_of(d, bytes);
    // Charged before parsing: many Font DICTs may name one Private DICT that fails at its end.
    if !t.charge(bytes.len() / 16) {
        return Vec::new();
    }
    let entries = match parse_dict(bytes, cff2) {
        Ok(entries) => entries,
        Err(e) => {
            t.error_at(k, name, at, e);
            return Vec::new();
        }
    };
    k.extend(t.group(name, "DICT", Some(at), |t, k| {
        let mut here = at;
        for entry in &entries {
            if t.truncated || !t.charge(1 + entry.raw.len() / 16) {
                break;
            }
            let mut values = operands(entry);
            // The operators whose operands are string identifiers.
            let sids = match entry.op {
                0..=4 | 1200 | 1221 | 1222 | 1238 if !cff2 => 1,
                ROS if !cff2 => 2,
                _ => 0,
            };
            for (i, value) in values.iter_mut().enumerate().take(sids) {
                if let Some(s) = entry.int(i).and_then(|sid| string(strings, sid)) {
                    *value = s;
                }
            }
            let label = operator_name(entry.op).map_or_else(|| format!("operator {}", entry.op), str::to_string);
            k.extend(t.leaf_at(label, "operator", here, join(values.into_iter())));
            here = here.saturating_add(entry.raw.len()).saturating_add(operator_len(entry.op));
        }
    }));
    entries
}

/// The INDEX at `at`, or an `error` node named `name`.
fn index<'a>(t: &mut Tree<'_>, k: &mut Kids, d: &'a [u8], name: &str, at: usize, cff2: bool) -> Option<Index<'a>> {
    // Charged before reading: many DICTs may name one INDEX that fails only at its last item.
    let claimed = count(d, at, if cff2 { Ty::U32 } else { Ty::U16 });
    if !t.charge(claimed.min(d.len()) / 16) {
        return None;
    }
    match read_index(d, at, cff2) {
        Ok(index) => Some(index),
        Err(e) => {
            t.error_at(k, name, at, e);
            None
        }
    }
}

/// An INDEX's items, one leaf each.
fn items(
    t: &mut Tree<'_>,
    k: &mut Kids,
    d: &[u8],
    name: &str,
    at: usize,
    list: &Index<'_>,
    leaf: impl Fn(&mut Tree<'_>, usize, &[u8]) -> (String, String),
) {
    t.array(k, name, at, list.items.len(), |t, k, i| {
        let Some(item) = list.items.get(i) else { return false };
        let (label, value) = leaf(t, i, item);
        k.extend(t.leaf_at(label, "INDEX item", start_of(d, item), value));
        true
    });
}

/// The Private DICT a Top or Font DICT names, and its local subroutines.
fn private(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], entries: &[DictEntry], cff2: bool, strings: &Index<'_>) {
    let (Some(size), Some(offset)) = (entry_number(entries, PRIVATE, 0), entry_number(entries, PRIVATE, 1)) else { return };
    let Some(bytes) = d.get(offset..offset.saturating_add(size)) else {
        t.error_at(k, "privateDict", offset, "the Private DICT ends outside the table");
        return;
    };
    let inner = dict(t, k, d, "privateDict", bytes, cff2, strings);
    if let Some(subrs) = entry_number(&inner, SUBRS, 0) {
        let at = offset.saturating_add(subrs);
        if let Some(list) = index(t, k, d, "localSubrs", at, cff2) {
            items(t, k, d, "localSubrs", at, &list, |_, i, item| (i.to_string(), format!("{} bytes", item.len())));
        }
    }
}

fn fd_array(t: &mut Tree<'_>, k: &mut Kids, d: &[u8], at: usize, cff2: bool, strings: &Index<'_>) {
    let Some(list) = index(t, k, d, "fdArray", at, cff2) else { return };
    t.array(k, "fdArray", at, list.items.len(), |t, k, i| {
        let Some(item) = list.items.get(i) else { return false };
        k.extend(t.group(i.to_string(), "Font DICT", Some(start_of(d, item)), |t, k| {
            let entries = dict(t, k, d, "fontDict", item, cff2, strings);
            private(t, k, d, &entries, cff2, strings);
        }));
        true
    });
}

/// The charset at `offset` (0, 1 and 2 are the predefined ones): the string identifier, or CID,
/// of each of the first `glyphs` glyphs, with the byte offset it was read from. `None` when the
/// table ends inside it or its format is not known.
fn charset(d: &[u8], offset: usize, glyphs: usize) -> Option<Vec<(u16, usize)>> {
    let glyphs = glyphs.min(MAX_GLYPHS + 1);
    if offset <= 2 {
        return Some((0..glyphs).map_while(|gid| glyphcraft_cff::predefined_charset_sid(offset, gid).map(|sid| (sid, 0))).collect());
    }
    let format = count(d, offset, Ty::U8);
    peek(d, offset, Ty::U8)?;
    let mut out = vec![(0u16, offset)];
    let mut at = offset.saturating_add(1);
    while out.len() < glyphs {
        let first = peek(d, at, Ty::U16)? as u16;
        match format {
            0 => {
                out.push((first, at));
                at = at.saturating_add(2);
            }
            1 | 2 => {
                let ty = if format == 1 { Ty::U8 } else { Ty::U16 };
                let left = peek(d, at.saturating_add(2), ty)? as u16;
                for step in 0..=left {
                    if out.len() >= glyphs {
                        break;
                    }
                    out.push((first.wrapping_add(step), at));
                }
                at = at.saturating_add(2).saturating_add(ty.size());
            }
            _ => return None,
        }
    }
    out.truncate(glyphs);
    Some(out)
}

pub(super) fn cff(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let header = [("major", Ty::U8), ("minor", Ty::U8), ("hdrSize", Ty::U8), ("offSize", Ty::U8)];
    if t.record(k, d, 0, &header).is_none() {
        return;
    }
    let names_at = count(d, 2, Ty::U8);
    let Some(names) = index(t, k, d, "nameIndex", names_at, false) else { return };
    items(t, k, d, "nameIndex", names_at, &names, |_, i, item| (i.to_string(), String::from_utf8_lossy(item).into_owned()));
    let Some(tops) = index(t, k, d, "topDictIndex", names.end, false) else { return };
    let Some(strings) = index(t, k, d, "stringIndex", tops.end, false) else { return };
    let Some(top_bytes) = tops.items.first() else {
        t.error_at(k, "topDict", names.end, "the Top DICT INDEX is empty");
        return;
    };
    let top = dict(t, k, d, "topDict", top_bytes, false, &strings);
    items(t, k, d, "stringIndex", tops.end, &strings, |_, i, item| (i.to_string(), String::from_utf8_lossy(item).into_owned()));
    if let Some(subrs) = index(t, k, d, "globalSubrs", strings.end, false) {
        items(t, k, d, "globalSubrs", strings.end, &subrs, |_, i, item| (i.to_string(), format!("{} bytes", item.len())));
    }
    let cid = top.iter().any(|e| e.op == ROS);
    if let Some(at) = entry_number(&top, CHAR_STRINGS, 0)
        && let Some(strings_of_glyphs) = index(t, k, d, "charStrings", at, false)
    {
        let glyphs = strings_of_glyphs.items.len();
        let offset = entry_number(&top, CHARSET, 0).unwrap_or(0);
        match charset(d, offset, glyphs) {
            Some(ids) => t.array(k, "charset", if offset <= 2 { 0 } else { offset }, ids.len(), |t, k, gid| {
                let Some(&(id, at)) = ids.get(gid) else { return false };
                let value = if cid { format!("CID {id}") } else { string(&strings, i64::from(id)).unwrap_or_else(|| format!("SID {id}")) };
                k.extend(t.leaf_at(gid.to_string(), if cid { "CID" } else { "SID" }, at, value));
                true
            }),
            None => t.error_at(k, "charset", offset, "the charset cannot be read"),
        }
        items(t, k, d, "charStrings", at, &strings_of_glyphs, |t, i, item| (t.glyph(i as u32), format!("{} bytes", item.len())));
    }
    private(t, k, d, &top, false, &strings);
    if let Some(at) = entry_number(&top, FD_ARRAY, 0) {
        fd_array(t, k, d, at, false, &strings);
    }
    if let Some(at) = entry_number(&top, FD_SELECT, 0) {
        t.sub(k, "fdSelect", "FDSelect", at, |t, k, at| {
            t.field(k, d, at, "format", Ty::U8);
        });
    }
}

pub(super) fn cff2(t: &mut Tree<'_>, k: &mut Kids, d: &[u8]) {
    let header = [("majorVersion", Ty::U8), ("minorVersion", Ty::U8), ("headerSize", Ty::U8), ("topDictLength", Ty::U16)];
    if t.record(k, d, 0, &header).is_none() {
        return;
    }
    let start = count(d, 2, Ty::U8);
    let end = start.saturating_add(count(d, 3, Ty::U16));
    let Some(bytes) = d.get(start..end) else {
        t.error_at(k, "topDict", start, "the Top DICT ends outside the table");
        return;
    };
    let strings = Index::default();
    let top = dict(t, k, d, "topDict", bytes, true, &strings);
    if let Some(subrs) = index(t, k, d, "globalSubrs", end, true) {
        items(t, k, d, "globalSubrs", end, &subrs, |_, i, item| (i.to_string(), format!("{} bytes", item.len())));
    }
    if let Some(at) = entry_number(&top, VSTORE, 0) {
        t.sub(k, "variationStore", "VariationStore", at, |t, k, at| {
            if t.field(k, d, at, "length", Ty::U16).is_some() {
                let store = nth(at, 1, 2);
                t.sub(k, "itemVariationStore", "ItemVariationStore", store, |t, k, s| item_variation_store(t, k, d, s));
            }
        });
    }
    if let Some(at) = entry_number(&top, CHAR_STRINGS, 0)
        && let Some(list) = index(t, k, d, "charStrings", at, true)
    {
        items(t, k, d, "charStrings", at, &list, |t, i, item| (t.glyph(i as u32), format!("{} bytes", item.len())));
    }
    if let Some(at) = entry_number(&top, FD_ARRAY, 0) {
        fd_array(t, k, d, at, true, &strings);
    }
    if let Some(at) = entry_number(&top, FD_SELECT, 0) {
        t.sub(k, "fdSelect", "FDSelect", at, |t, k, at| {
            t.field(k, d, at, "format", Ty::U8);
        });
    }
}

/// The glyph names a name-keyed `CFF ` gives, by glyph id; empty for a CID-keyed or unreadable
/// table. A `CFF2` table names no glyphs.
pub(super) fn glyph_names(font: &SfntFont) -> Vec<String> {
    let names = || -> Option<Vec<String>> {
        let d = font.get(*b"CFF ")?;
        let names = read_index(d, usize::from(*d.get(2)?), false).ok()?;
        let tops = read_index(d, names.end, false).ok()?;
        let strings = read_index(d, tops.end, false).ok()?;
        let top = parse_dict(tops.items.first()?, false).ok()?;
        if top.iter().any(|e| e.op == ROS) {
            return None;
        }
        let glyphs = read_index(d, entry_number(&top, CHAR_STRINGS, 0)?, false).ok()?.items.len();
        let ids = charset(d, entry_number(&top, CHARSET, 0).unwrap_or(0), glyphs)?;
        // Custom strings are looked up once each; a name is at most as long as its String INDEX item.
        Some(ids.iter().map(|&(sid, _)| string(&strings, i64::from(sid)).unwrap_or_default()).collect())
    };
    names().unwrap_or_default()
}
