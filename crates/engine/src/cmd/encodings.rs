//! Encoding files, name lists and the font comparison table (M13.46). Rows:
//! `view.filterByEncodingFile`, `font.renameGlyphsByNamelist`, `font.compareInTable`,
//! `file.exportEncodingFile`, `font.exportNamelist`, and the engine forms of the first and third:
//! `fontView.addEncodingFilter`, `font.encodingSlots` and `font.compareTable`.
//!
//! `view.filterByEncodingFile` and `font.compareInTable` are shell commands (`kind = "ui"`):
//! the shell reads files and builds its table with the functions below, the same ones the engine
//! commands here use.
//!
//! # Encoding files
//!
//! An encoding file lists the slots of a code page or of a custom character set, in order.
//! [`parse_encoding`] reads these line forms, which may be mixed in one file:
//!
//! | Line | Meaning |
//! |---|---|
//! | `Agrave 192` | glyph `Agrave` in slot 192 (decimal, or hexadecimal with `0x`) |
//! | `0xC0 0x00C0` | slot 0xC0 holds the code point U+00C0 |
//! | `Agrave`, `U+00C0` or `0x00C0` alone | the slot after the last one filled |
//!
//! `%` and `#` start a comment. A line `%%FONTLAB ENCODING: id; Title` or `%%FONTLAB CODEPAGE:
//! id; Title` gives the title; other lines starting with `%%` are skipped. Slots that no line
//! fills are empty. The built-in encodings ([`BUILTIN_ENCODINGS`]) are code pages of 256 slots.
//!
//! # Name lists
//!
//! A name list maps code points to glyph names. [`parse_namelist`] reads:
//!
//! | Line | Meaning |
//! |---|---|
//! | `0x00C0 Agrave` or `U+00C0 Agrave` | U+00C0 is named `Agrave` |
//! | `Agrave;00C0` | the same, in the Adobe Glyph List's layout; entries for a sequence of code points are skipped |
//! | `Agrave` alone | a name without a code point |
//!
//! `%` and `#` start a comment, a line `%%FONTLAB NAMETABLE: Title` gives the title and `Lang:`
//! lines are skipped. A `Based:` line (a list that extends another) is refused. When a code point
//! is named twice, the first name counts. The built-in lists are the glyph data's names (`nice`)
//! and its production names (`production`).
//!
//! Both readers take untrusted bytes: strict UTF-8, at most [`MAX_FILE_BYTES`] bytes and
//! [`MAX_LINES`] lines, names checked against the naming rules, and every failure names its line.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_glyphquery::{self as gq, Filter};
use glyphcraft_model::glyphdata::{GlyphData, validate};
use glyphcraft_model::{Font, Glyph, GlyphTable, Layer, MAX_GLYPHS, MAX_NAME_LEN, RenameReport, Renamed, Shape, insert_by_sort_key, rename_glyphs};
use serde::Serialize;
use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;

/// Largest encoding or name-list file read.
pub const MAX_FILE_BYTES: usize = 8 << 20;
/// Most lines in an encoding or name-list file.
pub const MAX_LINES: usize = 300_000;
/// Most slots in an encoding (the highest slot index is one less).
pub const MAX_SLOTS: usize = 65_536;
/// Most entries in a name list (code points and bare names together).
pub const MAX_NAMES: usize = 200_000;
/// Longest title read from a file header, in bytes.
pub const MAX_TITLE_BYTES: usize = 256;
/// Most fonts in one comparison table.
pub const MAX_COMPARE_FONTS: usize = 64;
/// Rows `font.compareTable` returns when `count` is not given.
pub const DEFAULT_COMPARE_ROWS: usize = 500;
/// Most rows one `font.compareTable` reply holds.
pub const MAX_COMPARE_ROWS: usize = 10_000;
/// Most renaming problems listed in one refusal.
const MAX_LISTED_PROBLEMS: usize = 20;
/// Most skipped glyph names listed in the result of an export.
const MAX_LISTED_SKIPPED: usize = 100;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "font.renameGlyphsByNamelist",
            "Rename Glyphs by Name List…",
            ["Font"],
            None,
            "{namelist?: path | \"nice\" | \"production\", text?: string (a name list's lines, in place of namelist; exactly one of the two), glyphs?: [names] (default every glyph), updateReferences?: bool (default true), updateFeatureCode?: bool (default false), createMissing?: bool (default false)} renames each glyph to the name the name list gives the glyph's first code point (a glyph whose first code point the list does not name keeps its name); an unencoded glyph whose name is a renamed glyph's name plus a suffix follows it (uni0041.sc becomes A.sc). A name list is a text file of lines `0x0041 A`, `U+0041 A`, `A;0041` or a bare name `A`; nice and production are the glyph data's names. updateReferences renames components, metrics keys, kerning, groups and the glyphOrder parameter too; false leaves them all, and stillUsed lists them. updateFeatureCode, whatever updateReferences says, rewrites the glyph names in hand-written feature code as glyph.rename does. Glyphs keep their code points and places. createMissing adds an empty glyph without a code point, in every master, for each bare name of the list that no glyph has after the renaming (all of them, whatever `glyphs` says; a list of bare names only is then accepted); the renames and the new glyphs are one undo step. Refused whole when a new name breaks the naming rules or is taken → {renamed: [{from, to}], created: [names], updated: [{name, place}], stillUsed: [{name, place}]}",
            has_doc,
            rename_by_namelist
        ).files(const { &[FileParam::read("namelist").keywords(&["nice", "production"])] })
        .targets(&[crate::params::TargetKind::Glyphs]),
        cmd!(
            "file.exportEncodingFile",
            "Export Encoding File…",
            ["File", "Export"],
            None,
            "{path: file, name?: string (the title in the file's header; default the family name), glyphs?: [names] (the slots, in this order; default every glyph in the font's order)} writes an encoding file: a header line with the title and one line `glyphName slot` per glyph, slots from 0 in order, which view.filterByEncodingFile reads back as the same slots. A glyph whose name the reader would refuse (outside the naming rules, or one that reads as a number) is left out, and the slots stay consecutive. The file is written atomically; refused when it would pass 8 MiB or 65,536 slots → {path, name?, slots, skipped: [names], skippedCount}",
            has_doc,
            export_encoding_file
        ).files(const { &[FileParam::write("path")] })
        .targets(&[crate::params::TargetKind::Glyphs])
        .writes_files(),
        cmd!(
            "font.exportNamelist",
            "Export Name List…",
            ["File", "Export"],
            None,
            "{path: file, unencoded?: bool (default false: also write the unencoded glyphs' names as bare lines)} writes the font's mapping as a name list: a header line with the family name and one line `0x0041 A` per code point, in the font's glyph order, where the first glyph with a code point names it. font.renameGlyphsByNamelist reads the file back; its bare lines are the names createMissing adds. A glyph whose name the reader would refuse is left out. The file is written atomically → {path, names, unencoded, skipped: [names], skippedCount}",
            has_doc,
            export_namelist
        ).files(const { &[FileParam::write("path")] })
        .writes_files(),
        cmd!(
            "fontView.addEncodingFilter",
            "Add Encoding Filter",
            [],
            None,
            "{path?: file, builtin?: \"ascii\" | \"latin1\" | \"windows1252\" | \"macRoman\" (exactly one of the two), name?: string (the filter's name; default the encoding's title, else the file's name)} puts an encoding's glyphs, in slot order, into a list filter at the top of the Filters section. A list filter of that name there is replaced; a smart filter or folder of that name is kept and the new filter gets a number after its name. A code point slot lists the font's glyph for it, or the glyph data's name for it when the font lacks one. Empty slots are left out of the filter and a glyph in several slots is listed once. Kept in the user settings → {filter: path, slots: number of slots, empty: [slot numbers without an entry]}",
            has_doc,
            add_encoding_filter
        ).files(const { &[FileParam::read("path")] }),
        cmd!(
            query "font.encodingSlots",
            "List Encoding Slots",
            [],
            None,
            "{path?: file, builtin?: \"ascii\" | \"latin1\" | \"windows1252\" | \"macRoman\" (exactly one of the two)} the slots of an encoding file or built-in code page as they apply to the font, empty ones kept → {title: string|null, slots: [glyph name|null] (the index is the slot number), missing: [names the font has no glyph for, each once]}",
            has_doc,
            encoding_slots
        ).files(const { &[FileParam::read("path")] }),
        cmd!(
            query "font.compareTable",
            "Compare Fonts Table",
            [],
            None,
            "{property: \"width\" | \"lsb\" | \"rsb\" | \"nodes\" | \"paths\" | \"components\" | \"anchors\" | \"unicodes\", fonts?: [open documents: positions, titles or paths] (default every open document, at most 64), onlyDifferences?: bool (default false), master?: string (a master's name, looked up in each font; a font without it is read in its first master; default every font's first master), from?: number (default 0), count?: number (default 500, at most 10000)} one row per glyph name any of the fonts has, one value per font (null where it has none). `total` counts the rows after onlyDifferences; `masters` says which master each font was read in, with `fallback: true` where the font lacks the one asked for → {fonts: [titles], masters: [{name, fallback}], property, total, from, rows: [{glyph, values, differ}]}",
            has_doc,
            compare_fonts_table
        ),
    ]
}

// ── Reading text files ──────────────────────────────────────────────────────────────────────────

/// The bytes of an encoding or name-list file, at most [`MAX_FILE_BYTES`].
pub fn read_text_file(path: &str) -> Result<Vec<u8>> {
    let bytes = crate::io::read_file(std::path::Path::new(path))?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(EngineError::Input(format!("{path} is {} bytes long; at most {MAX_FILE_BYTES} are read", bytes.len())));
    }
    Ok(bytes)
}

/// `bytes` as text: strict UTF-8 without a byte-order mark, within the size limit.
fn decode<'a>(bytes: &'a [u8], what: &str) -> std::result::Result<&'a str, String> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(format!("the {what} is {} bytes long; at most {MAX_FILE_BYTES} are read", bytes.len()));
    }
    let text = std::str::from_utf8(bytes).map_err(|e| {
        let line = bytes.get(..e.valid_up_to()).map_or(1, |ok| ok.iter().filter(|b| **b == b'\n').count() + 1);
        format!("the {what} is not UTF-8 text (line {line})")
    })?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text))
}

/// The lines of `text` numbered from 1, refusing more than [`MAX_LINES`].
fn numbered_lines<'a>(text: &'a str, what: &str) -> std::result::Result<Vec<(usize, &'a str)>, String> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if i >= MAX_LINES {
            return Err(format!("the {what} has more than {MAX_LINES} lines"));
        }
        out.push((i + 1, line));
    }
    Ok(out)
}

/// The title of a `%%FONTLAB <kind>: …` header line, after its `;` when there is one.
fn header_title(line: &str, kinds: &[&str]) -> std::result::Result<Option<String>, String> {
    let upper = line.to_ascii_uppercase();
    for kind in kinds {
        let prefix = format!("%%FONTLAB {kind}:"); // brand-ok: the file-format key
        if upper.starts_with(&prefix) {
            let rest = line.get(prefix.len()..).unwrap_or("");
            let title = rest.split_once(';').map_or(rest, |(_, t)| t).trim();
            if title.len() > MAX_TITLE_BYTES {
                return Err(format!("the title is longer than {MAX_TITLE_BYTES} bytes"));
            }
            return Ok((!title.is_empty()).then(|| title.to_string()));
        }
    }
    Ok(None)
}

/// A line without its comment (from the first `%` or `#`).
fn without_comment(line: &str) -> &str {
    line.find(['%', '#']).and_then(|i| line.get(..i)).unwrap_or(line).trim()
}

/// A whole number in decimal, or in hexadecimal after `0x`.
fn number(token: &str) -> Option<u32> {
    match token.strip_prefix("0x").or_else(|| token.strip_prefix("0X")) {
        Some(hex) if (1..=8).contains(&hex.len()) => u32::from_str_radix(hex, 16).ok(),
        Some(_) => None,
        None if (1..=10).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_digit()) => token.parse().ok(),
        None => None,
    }
}

/// A Unicode scalar value written `U+00C0` or `0x00C0`.
fn code_point(token: &str) -> Option<u32> {
    let hex =
        token.strip_prefix("U+").or_else(|| token.strip_prefix("u+")).or_else(|| token.strip_prefix("0x")).or_else(|| token.strip_prefix("0X"))?;
    if !(1..=6).contains(&hex.len()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().filter(|cp| char::from_u32(*cp).is_some())
}

/// Hexadecimal code point digits, as the Adobe Glyph List writes them (`00C0`).
fn bare_code_point(token: &str) -> Option<u32> {
    if !(4..=6).contains(&token.len()) {
        return None;
    }
    u32::from_str_radix(token, 16).ok().filter(|cp| char::from_u32(*cp).is_some())
}

/// A glyph name the naming rules accept, at most [`MAX_NAME_LEN`] bytes.
fn glyph_name(token: &str) -> std::result::Result<String, String> {
    if token.len() > MAX_NAME_LEN {
        return Err(format!("a glyph name is longer than {MAX_NAME_LEN} bytes"));
    }
    validate(token, false).map_err(|e| format!("`{token}` is not a glyph name: {e}"))?;
    Ok(token.to_string())
}

// ── Encodings ───────────────────────────────────────────────────────────────────────────────────

/// What one encoding slot holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Slot {
    /// A glyph by name.
    Name(String),
    /// A character by code point; the font's glyph for it fills the slot.
    Code(u32),
}

/// An encoding: a title and its slots in order, `None` for an empty slot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Encoding {
    pub title: Option<String>,
    pub slots: Vec<Option<Slot>>,
}

impl Encoding {
    /// Fills slot `at`, refusing a slot past [`MAX_SLOTS`] or one already filled.
    fn put(&mut self, at: usize, slot: Slot) -> std::result::Result<(), String> {
        if at >= MAX_SLOTS {
            return Err(format!("slot {at} is past the last allowed slot, {}", MAX_SLOTS - 1));
        }
        if self.slots.len() <= at {
            self.slots.resize(at + 1, None);
        }
        match self.slots.get_mut(at) {
            Some(place @ None) => {
                *place = Some(slot);
                Ok(())
            }
            _ => Err(format!("slot {at} is filled twice")),
        }
    }

    /// How many slots are filled.
    pub fn filled(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }
}

/// Reads an encoding file (see the module docs for its line forms).
pub fn parse_encoding(bytes: &[u8]) -> std::result::Result<Encoding, String> {
    let text = decode(bytes, "encoding file")?;
    let mut enc = Encoding::default();
    let mut next = 0usize;
    for (n, raw) in numbered_lines(text, "encoding file")? {
        let at_line = |e: String| format!("line {n}: {e}");
        let trimmed = raw.trim();
        if trimmed.starts_with("%%") {
            if enc.title.is_none() {
                enc.title = header_title(trimmed, &["ENCODING", "CODEPAGE"]).map_err(at_line)?;
            }
            continue;
        }
        let line = without_comment(trimmed);
        let tokens: Vec<&str> = line.split_whitespace().take(3).collect();
        let (at, slot) = match tokens.as_slice() {
            [] => continue,
            [one] => match code_point(one) {
                Some(cp) => (next, Slot::Code(cp)),
                None => (next, Slot::Name(glyph_name(one).map_err(at_line)?)),
            },
            [first, second] => match number(first) {
                Some(index) => {
                    let cp = code_point(second).ok_or_else(|| at_line(format!("`{second}` is not a code point (write it as 0x00C0 or U+00C0)")))?;
                    (index as usize, Slot::Code(cp))
                }
                None => {
                    let index = number(second).ok_or_else(|| at_line(format!("`{second}` is not a slot number")))?;
                    (index as usize, Slot::Name(glyph_name(first).map_err(at_line)?))
                }
            },
            _ => return Err(at_line("expected a glyph name and a slot, a slot and a code point, or one name or code point".into())),
        };
        enc.put(at, slot).map_err(at_line)?;
        next = at + 1;
    }
    Ok(enc)
}

/// The built-in encodings, by id.
pub const BUILTIN_ENCODINGS: [(&str, &str); 4] =
    [("ascii", "ASCII"), ("latin1", "ISO 8859-1 (Latin 1)"), ("windows1252", "Windows 1252 (Western)"), ("macRoman", "Mac OS Roman")];

/// Slots 0x80 to 0xFF of Windows code page 1252; 0 is an empty slot.
const WINDOWS_1252_HIGH: [u32; 128] = [
    0x20AC, 0x0000, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x0000, 0x017D, 0x0000, 0x0000, 0x2018,
    0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x0000, 0x017E, 0x0178, 0x00A0, 0x00A1, 0x00A2, 0x00A3,
    0x00A4, 0x00A5, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x00AA, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x00AF, 0x00B0, 0x00B1, 0x00B2, 0x00B3, 0x00B4, 0x00B5,
    0x00B6, 0x00B7, 0x00B8, 0x00B9, 0x00BA, 0x00BB, 0x00BC, 0x00BD, 0x00BE, 0x00BF, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00C4, 0x00C5, 0x00C6, 0x00C7,
    0x00C8, 0x00C9, 0x00CA, 0x00CB, 0x00CC, 0x00CD, 0x00CE, 0x00CF, 0x00D0, 0x00D1, 0x00D2, 0x00D3, 0x00D4, 0x00D5, 0x00D6, 0x00D7, 0x00D8, 0x00D9,
    0x00DA, 0x00DB, 0x00DC, 0x00DD, 0x00DE, 0x00DF, 0x00E0, 0x00E1, 0x00E2, 0x00E3, 0x00E4, 0x00E5, 0x00E6, 0x00E7, 0x00E8, 0x00E9, 0x00EA, 0x00EB,
    0x00EC, 0x00ED, 0x00EE, 0x00EF, 0x00F0, 0x00F1, 0x00F2, 0x00F3, 0x00F4, 0x00F5, 0x00F6, 0x00F7, 0x00F8, 0x00F9, 0x00FA, 0x00FB, 0x00FC, 0x00FD,
    0x00FE, 0x00FF,
];

/// Slots 0x80 to 0xFF of Mac OS Roman.
const MAC_ROMAN_HIGH: [u32; 128] = [
    0x00C4, 0x00C5, 0x00C7, 0x00C9, 0x00D1, 0x00D6, 0x00DC, 0x00E1, 0x00E0, 0x00E2, 0x00E4, 0x00E3, 0x00E5, 0x00E7, 0x00E9, 0x00E8, 0x00EA, 0x00EB,
    0x00ED, 0x00EC, 0x00EE, 0x00EF, 0x00F1, 0x00F3, 0x00F2, 0x00F4, 0x00F6, 0x00F5, 0x00FA, 0x00F9, 0x00FB, 0x00FC, 0x2020, 0x00B0, 0x00A2, 0x00A3,
    0x00A7, 0x2022, 0x00B6, 0x00DF, 0x00AE, 0x00A9, 0x2122, 0x00B4, 0x00A8, 0x2260, 0x00C6, 0x00D8, 0x221E, 0x00B1, 0x2264, 0x2265, 0x00A5, 0x00B5,
    0x2202, 0x2211, 0x220F, 0x03C0, 0x222B, 0x00AA, 0x00BA, 0x03A9, 0x00E6, 0x00F8, 0x00BF, 0x00A1, 0x00AC, 0x221A, 0x0192, 0x2248, 0x2206, 0x00AB,
    0x00BB, 0x2026, 0x00A0, 0x00C0, 0x00C3, 0x00D5, 0x0152, 0x0153, 0x2013, 0x2014, 0x201C, 0x201D, 0x2018, 0x2019, 0x00F7, 0x25CA, 0x00FF, 0x0178,
    0x2044, 0x20AC, 0x2039, 0x203A, 0xFB01, 0xFB02, 0x2021, 0x00B7, 0x201A, 0x201E, 0x2030, 0x00C2, 0x00CA, 0x00C1, 0x00CB, 0x00C8, 0x00CD, 0x00CE,
    0x00CF, 0x00CC, 0x00D3, 0x00D4, 0xF8FF, 0x00D2, 0x00DA, 0x00DB, 0x00D9, 0x0131, 0x02C6, 0x02DC, 0x00AF, 0x02D8, 0x02D9, 0x02DA, 0x00B8, 0x02DD,
    0x02DB, 0x02C7,
];

/// A built-in encoding by id or title (case ignored): 256 slots, the control characters empty.
pub fn builtin_encoding(name: &str) -> Option<Encoding> {
    let (id, title) = BUILTIN_ENCODINGS.iter().find(|(id, title)| id.eq_ignore_ascii_case(name) || title.eq_ignore_ascii_case(name))?;
    let high: Option<&[u32; 128]> = match *id {
        "windows1252" => Some(&WINDOWS_1252_HIGH),
        "macRoman" => Some(&MAC_ROMAN_HIGH),
        _ => None,
    };
    let latin1 = *id == "latin1";
    let slots = (0u32..256)
        .map(|i| {
            let cp = match i {
                0x20..=0x7E => i,
                0x80..=0xFF => match high {
                    Some(table) => table.get((i - 0x80) as usize).copied().unwrap_or(0),
                    None if latin1 && i >= 0xA0 => i,
                    None => 0,
                },
                _ => 0,
            };
            (cp != 0).then_some(Slot::Code(cp))
        })
        .collect();
    Some(Encoding { title: Some((*title).to_string()), slots })
}

/// The glyph name each slot stands for in `font`: the name a slot gives, or for a code point the
/// font's glyph with it (the first in the font's glyph list), else the glyph data's name for it.
pub fn slot_names(font: &Font, data: &GlyphData, enc: &Encoding) -> Vec<Option<String>> {
    let mut by_code: HashMap<u32, &str> = HashMap::new();
    for g in font.glyphs.iter() {
        for cp in &g.unicodes {
            by_code.entry(*cp).or_insert(g.name.as_str());
        }
    }
    enc.slots
        .iter()
        .map(|slot| match slot {
            None => None,
            Some(Slot::Name(n)) => Some(n.clone()),
            Some(Slot::Code(cp)) => Some(by_code.get(cp).map_or_else(|| data.nice_name(*cp), |n| (*n).to_string())),
        })
        .collect()
}

// ── Name lists ──────────────────────────────────────────────────────────────────────────────────

/// A name list: names by code point, and names given without one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameList {
    pub title: Option<String>,
    pub names: BTreeMap<u32, String>,
    pub bare: Vec<String>,
}

/// Reads a name list (see the module docs for its line forms).
pub fn parse_namelist(bytes: &[u8]) -> std::result::Result<NameList, String> {
    let text = decode(bytes, "name list")?;
    let mut list = NameList::default();
    let mut entries = 0usize;
    for (n, raw) in numbered_lines(text, "name list")? {
        let at_line = |e: String| format!("line {n}: {e}");
        let trimmed = raw.trim();
        if trimmed.starts_with("%%") {
            if list.title.is_none() {
                list.title = header_title(trimmed, &["NAMETABLE"]).map_err(at_line)?;
            }
            continue;
        }
        let line = without_comment(trimmed);
        if line.is_empty() || line.get(..5).is_some_and(|k| k.eq_ignore_ascii_case("lang:")) {
            continue;
        }
        if line.get(..6).is_some_and(|k| k.eq_ignore_ascii_case("based:")) {
            return Err(at_line("this list extends another one (`Based:`), which is not supported; give the full list".into()));
        }
        entries += 1;
        if entries > MAX_NAMES {
            return Err(format!("the name list has more than {MAX_NAMES} entries"));
        }
        if let Some((name, codes)) = line.split_once(';') {
            let name = glyph_name(name.trim()).map_err(at_line)?;
            let codes: Vec<&str> = codes.split_whitespace().take(2).collect();
            match codes.as_slice() {
                [one] => {
                    let cp = bare_code_point(one).ok_or_else(|| at_line(format!("`{one}` is not a code point")))?;
                    list.names.entry(cp).or_insert(name);
                }
                // A name for a sequence of characters names no single code point.
                [_, _] => {}
                _ => return Err(at_line("a code point must follow the `;`".into())),
            }
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().take(3).collect();
        match tokens.as_slice() {
            [one] => list.bare.push(glyph_name(one).map_err(at_line)?),
            [code, name] => {
                let cp = code_point(code).ok_or_else(|| at_line(format!("`{code}` is not a code point (write it as 0x00C0 or U+00C0)")))?;
                let name = glyph_name(name).map_err(at_line)?;
                list.names.entry(cp).or_insert(name);
            }
            _ => return Err(at_line("expected a code point and a name".into())),
        }
    }
    Ok(list)
}

/// What a glyph set file lists.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct GlyphSetLines {
    pub code_points: Vec<u32>,
    pub names: Vec<String>,
}

/// Reads a glyph set file: a name list ([`parse_namelist`]), where a line may also be a code
/// point alone (`U+00C0`).
pub fn parse_glyph_set(bytes: &[u8]) -> std::result::Result<GlyphSetLines, String> {
    let text = decode(bytes, "glyph set")?;
    let mut out = GlyphSetLines::default();
    let mut rest = String::new();
    for (_, line) in numbered_lines(text, "glyph set")? {
        // Each line stays, emptied when it is read here, so the list's line numbers hold.
        match code_point(without_comment(line.trim())) {
            Some(cp) => out.code_points.push(cp),
            None => rest.push_str(line),
        }
        rest.push('\n');
    }
    if out.code_points.len() > MAX_NAMES {
        return Err(format!("the glyph set has more than {MAX_NAMES} entries"));
    }
    let list = parse_namelist(rest.as_bytes())?;
    out.code_points.extend(list.names.into_keys());
    out.names = list.bare;
    Ok(out)
}

/// The built-in name lists.
pub const BUILTIN_NAMELISTS: [&str; 2] = ["nice", "production"];

/// Where a rename takes its names from: a built-in list ([`BUILTIN_NAMELISTS`]), a name-list
/// file, or a name list's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameSource<'a> {
    /// `nice`, `production`, or a file's path.
    List(&'a str),
    /// The lines of a name list.
    Text(&'a str),
}

/// One rename a name list asks for. `problem`, when set, is why it cannot be made; one such
/// rename refuses the whole list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlannedRename {
    pub from: String,
    pub to: String,
    pub problem: Option<String>,
}

/// Where renamed glyphs take their names from.
enum Names {
    File(NameList),
    Nice,
    Production,
}

impl Names {
    /// The names the list gives without a code point.
    fn bare(&self) -> &[String] {
        match self {
            Names::File(list) => &list.bare,
            Names::Nice | Names::Production => &[],
        }
    }

    fn name_for(&self, data: &GlyphData, cp: u32) -> Option<String> {
        match self {
            Names::File(list) => list.names.get(&cp).cloned(),
            Names::Nice => Some(data.nice_name(cp)),
            Names::Production => Some(data.production_name(&data.nice_name(cp), &[cp])),
        }
    }
}

/// A name list read from `bytes`; `what` names it in messages. A list with bare names only is
/// accepted when `allow_bare` is set.
fn names_from_bytes(bytes: &[u8], what: &str, allow_bare: bool) -> std::result::Result<Names, String> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(format!("{what} is {} bytes long; at most {MAX_FILE_BYTES} are read", bytes.len()));
    }
    let list = parse_namelist(bytes).map_err(|e| format!("{what}: {e}"))?;
    if list.names.is_empty() && !(allow_bare && !list.bare.is_empty()) {
        return Err(format!("{what} names no code points"));
    }
    Ok(Names::File(list))
}

fn read_names(source: NameSource<'_>, allow_bare: bool) -> Result<std::result::Result<Names, String>> {
    Ok(match source {
        NameSource::List("nice") => Ok(Names::Nice),
        NameSource::List("production") => Ok(Names::Production),
        NameSource::List(path) => names_from_bytes(&read_text_file(path)?, path, allow_bare),
        NameSource::Text(text) => names_from_bytes(text.as_bytes(), "the name list", allow_bare),
    })
}

/// The renames a name list asks for among `targets`: encoded glyphs by their first code point
/// (a glyph whose first code point the list does not name keeps its name, whatever its other code
/// points are), then unencoded glyphs named after a renamed one plus a suffix.
fn planned_renames(font: &Font, data: &GlyphData, names: &Names, targets: &[String]) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    let mut bases: HashMap<&str, String> = HashMap::new();
    for name in targets {
        let Some(g) = font.glyph(name) else { continue };
        let Some(new) = g.unicodes.first().and_then(|cp| names.name_for(data, *cp)) else { continue };
        if new != *name {
            bases.insert(name.as_str(), new.clone());
            pairs.push((name.clone(), new));
        }
    }
    for name in targets {
        let Some(g) = font.glyph(name) else { continue };
        if !g.unicodes.is_empty() {
            continue;
        }
        let Some((base, suffix)) = name.split_once('.') else { continue };
        if let Some(new_base) = bases.get(base) {
            pairs.push((name.clone(), format!("{new_base}.{suffix}")));
        }
    }
    pairs
}

/// `pairs` with each new name checked against the naming rules and the names already taken.
fn checked_renames(font: &Font, pairs: Vec<(String, String)>) -> Vec<PlannedRename> {
    let renamed: HashSet<String> = pairs.iter().map(|(old, _)| old.clone()).collect();
    let mut taken: HashSet<String> = font.glyphs.iter().map(|g| g.name.clone()).filter(|n| !renamed.contains(n)).collect();
    pairs
        .into_iter()
        .map(|(from, to)| {
            let exports = font.glyph(&from).is_none_or(|g| g.export);
            let problem = if to.len() > MAX_NAME_LEN {
                Some(format!("the new name is longer than {MAX_NAME_LEN} bytes"))
            } else if let Err(e) = validate(&to, exports) {
                Some(e.to_string())
            } else if !taken.insert(to.clone()) {
                Some("the name is taken".to_string())
            } else {
                None
            };
            PlannedRename { from, to, problem }
        })
        .collect()
}

/// The renames `source` asks for in `font` among `targets` (every glyph when `None`), each with
/// its problem, without renaming anything: what `font.renameGlyphsByNamelist` would do. The outer
/// error is a file that cannot be read, the inner one a list that cannot be used.
pub fn preview_renames(
    font: &Font,
    data: &GlyphData,
    source: NameSource<'_>,
    targets: Option<&[String]>,
) -> Result<std::result::Result<Vec<PlannedRename>, String>> {
    Ok(plan_renames(font, data, source, targets, false)?.map(|(planned, _)| planned))
}

/// The renames planned and the bare names of the list, or why the list cannot be used.
type RenamePlan = std::result::Result<(Vec<PlannedRename>, Vec<String>), String>;

/// [`preview_renames`], and the list's bare names; `allow_bare` accepts a list that has no
/// code points.
fn plan_renames(font: &Font, data: &GlyphData, source: NameSource<'_>, targets: Option<&[String]>, allow_bare: bool) -> Result<RenamePlan> {
    let names = match read_names(source, allow_bare)? {
        Ok(names) => names,
        Err(e) => return Ok(Err(e)),
    };
    let all: Vec<String>;
    let targets = match targets {
        Some(list) => list,
        None => {
            all = font.glyphs.iter().map(|g| g.name.clone()).collect();
            &all
        }
    };
    Ok(Ok((checked_renames(font, planned_renames(font, data, &names, targets)), names.bare().to_vec())))
}

/// Renames glyphs and nothing else: references keep the old names, and the report lists them as still used.
fn rename_names_only(font: &mut Font, pairs: &[(String, String)]) -> Result<RenameReport> {
    let followed = rename_glyphs(&mut Font::clone(font), pairs)?;
    let map: HashMap<&str, &str> = pairs.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let glyphs = font
        .glyphs
        .as_arcs()
        .iter()
        .map(|g| {
            let mut arc = Arc::clone(g);
            if let Some(new) = map.get(g.name.as_str()) {
                Arc::make_mut(&mut arc).name = (*new).to_string();
            }
            arc
        })
        .collect();
    font.glyphs = GlyphTable::from_glyphs(glyphs);
    Ok(RenameReport {
        renamed: pairs.iter().map(|(a, b)| Renamed { from: a.clone(), to: b.clone() }).collect(),
        still_used: followed.updated.into_iter().chain(followed.still_used).collect(),
        ..RenameReport::default()
    })
}

/// The `namelist` or `text` parameter: exactly one of them.
fn name_source<'a>(p: &Params<'a>) -> Result<NameSource<'a>> {
    match (p.opt_str("namelist")?, p.opt_str("text")?) {
        (Some(_), Some(_)) => Err(p.bad("give `namelist` or `text`, not both")),
        (Some(list), None) => Ok(NameSource::List(list)),
        (None, Some(text)) => Ok(NameSource::Text(text)),
        (None, None) => Err(p.bad("give `namelist` (a file, nice or production) or `text` (a name list's lines)")),
    }
}

/// The bare names that no glyph has once `pairs` are applied, each once, checked against the
/// naming rules and the glyph limit.
fn missing_names(font: &Font, pairs: &[(String, String)], bare: &[String]) -> std::result::Result<Vec<String>, String> {
    let renamed: HashSet<&str> = pairs.iter().map(|(from, _)| from.as_str()).collect();
    let mut taken: HashSet<&str> = font.glyphs.iter().map(|g| g.name.as_str()).filter(|n| !renamed.contains(n)).collect();
    taken.extend(pairs.iter().map(|(_, to)| to.as_str()));
    let mut missing = Vec::new();
    for name in bare {
        if !taken.insert(name.as_str()) {
            continue;
        }
        validate(name, !name.starts_with('_')).map_err(|e| format!("`{name}` cannot be created: {e}"))?;
        missing.push(name.clone());
    }
    if font.glyphs.len().saturating_add(missing.len()) > MAX_GLYPHS {
        return Err(format!("the font would hold more than {MAX_GLYPHS} glyphs"));
    }
    Ok(missing)
}

fn rename_by_namelist(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.renameGlyphsByNamelist", v)?;
    let source = name_source(&p)?;
    let update = p.bool_or("updateReferences", true)?;
    let create = p.bool_or("createMissing", false)?;
    let scope = rename_code::scope(&p)?;
    let command = p.command();
    let data = s.glyph_data()?;
    let font = s.font()?;
    let targets = p.opt_glyphs("glyphs", font)?;
    let (planned, bare) = plan_renames(font, &data, source, targets.as_deref(), create)?.map_err(|e| p.bad(e))?;
    // Every new name is checked before anything is renamed: a list with a problem is refused whole.
    let problems: Vec<String> = planned.iter().filter_map(|r| r.problem.as_ref().map(|why| format!("`{}` to `{}`: {why}", r.from, r.to))).collect();
    if !problems.is_empty() {
        let count = problems.len();
        let listed: Vec<String> = problems.into_iter().take(MAX_LISTED_PROBLEMS).collect();
        let more = if count > listed.len() { format!(" and {} more", count - listed.len()) } else { String::new() };
        return Err(p.bad(format!("nothing was done: {}{more}", listed.join("; "))));
    }
    let pairs: Vec<(String, String)> = planned.into_iter().map(|r| (r.from, r.to)).collect();
    let missing = if create { missing_names(font, &pairs, &bare).map_err(|e| p.bad(format!("nothing was done: {e}")))? } else { Vec::new() };
    if pairs.is_empty() && missing.is_empty() {
        return Ok(json!({"renamed": [], "created": [], "updated": [], "stillUsed": []}));
    }
    let report = s.edit_renaming("Rename Glyphs by Name List", |font, renames| {
        let report = rename_code::glyphs(command, font, &pairs, scope, |font| {
            Ok(if pairs.is_empty() {
                RenameReport::default()
            } else if update {
                rename_glyphs(font, &pairs)?
            } else {
                rename_names_only(font, &pairs)?
            })
        })?;
        renames.extend_from_slice(&report.renamed);
        let fresh = missing.iter().map(|name| super::glyph_set::fresh_glyph(font, &data, name, &[])).collect();
        insert_by_sort_key(font, &data, fresh)?;
        Ok(report)
    })?;
    let renamed: Vec<Value> = report.renamed.iter().map(|r| json!({"from": r.from, "to": r.to})).collect();
    Ok(
        json!({"renamed": renamed, "created": missing, "updated": rename_code::references(&report.updated), "stillUsed": rename_code::references(&report.still_used)}),
    )
}

// ── Writing encoding files and name lists ───────────────────────────────────────────────────────

/// A glyph name an encoding file or a name list can hold and its reader accepts: within the naming
/// rules, and not one that reads as a slot number (`123`, `0x41`).
fn listable(name: &str) -> bool {
    name.len() <= MAX_NAME_LEN && validate(name, false).is_ok() && number(name).is_none()
}

/// A title for a header line: one line, no `;`, at most [`MAX_TITLE_BYTES`] bytes.
fn header_text(title: &str) -> String {
    let mut out = String::new();
    for c in title.trim().chars().map(|c| if c.is_control() || c == ';' { ' ' } else { c }) {
        if out.len() + c.len_utf8() > MAX_TITLE_BYTES {
            break;
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// What [`encoding_text`] and [`namelist_text`] produced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListText {
    pub text: String,
    /// Slots written (encoding) or code point lines written (name list).
    pub count: usize,
    /// Bare name lines written (name list only).
    pub unencoded: usize,
    /// Glyph names left out because the reader would refuse them, at most [`MAX_LISTED_SKIPPED`].
    pub skipped: Vec<String>,
    /// How many glyphs were left out.
    pub skipped_count: usize,
}

impl ListText {
    fn skip(&mut self, name: &str) {
        self.skipped_count += 1;
        if self.skipped.len() < MAX_LISTED_SKIPPED {
            self.skipped.push(name.to_string());
        }
    }
}

/// The encoding file for `names` in this order: a header with `title` (left out when empty) and
/// a line `name slot` for each name [`parse_encoding`] accepts, slots from 0 without gaps.
pub fn encoding_text(title: &str, names: &[String]) -> std::result::Result<ListText, String> {
    let mut out = ListText::default();
    let title = header_text(title);
    if !title.is_empty() {
        out.text.push_str("%%FONTLAB ENCODING: 0; "); // brand-ok: the file-format key
        out.text.push_str(&title);
        out.text.push('\n');
    }
    for name in names {
        if !listable(name) {
            out.skip(name);
            continue;
        }
        if out.count >= MAX_SLOTS {
            return Err(format!("an encoding holds at most {MAX_SLOTS} slots"));
        }
        out.text.push_str(name);
        out.text.push(' ');
        out.text.push_str(&out.count.to_string());
        out.text.push('\n');
        out.count += 1;
    }
    if out.count == 0 {
        return Err("there is no glyph to write a slot for".into());
    }
    if out.text.len() > MAX_FILE_BYTES {
        return Err(format!("the encoding file would pass {MAX_FILE_BYTES} bytes"));
    }
    Ok(out)
}

/// The name list of `font`: `0x0041 A` for each code point, named by the first glyph (in the
/// font's order) that has it, then, with `unencoded`, a bare line for each glyph without one.
pub fn namelist_text(font: &Font, unencoded: bool) -> std::result::Result<ListText, String> {
    let mut out = ListText::default();
    let title = header_text(&font.family_name);
    if !title.is_empty() {
        out.text.push_str("%%FONTLAB NAMETABLE: "); // brand-ok: the file-format key
        out.text.push_str(&title);
        out.text.push('\n');
    }
    let mut seen = HashSet::new();
    let mut bare = String::new();
    for g in font.glyphs.iter() {
        if !listable(&g.name) {
            if unencoded || !g.unicodes.is_empty() {
                out.skip(&g.name);
            }
            continue;
        }
        for cp in &g.unicodes {
            if char::from_u32(*cp).is_some() && seen.insert(*cp) {
                out.text.push_str(&format!("0x{cp:04X} {}\n", g.name));
                out.count += 1;
            }
        }
        if unencoded && g.unicodes.is_empty() {
            bare.push_str(&g.name);
            bare.push('\n');
            out.unencoded += 1;
        }
        if out.count + out.unencoded > MAX_NAMES {
            return Err(format!("a name list holds at most {MAX_NAMES} entries"));
        }
    }
    out.text.push_str(&bare);
    if out.count + out.unencoded == 0 {
        return Err("no glyph has a code point to write".into());
    }
    if out.text.len() > MAX_FILE_BYTES {
        return Err(format!("the name list would pass {MAX_FILE_BYTES} bytes"));
    }
    Ok(out)
}

/// The `path` parameter of an export.
fn export_path<'a>(p: &Params<'a>) -> Result<&'a std::path::Path> {
    let path = p.str("path")?;
    if path.trim().is_empty() {
        return Err(p.bad("`path` is empty"));
    }
    Ok(std::path::Path::new(path))
}

fn export_encoding_file(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.exportEncodingFile", v)?;
    let path = export_path(&p)?;
    let font = s.font()?;
    let names = match p.opt_glyphs("glyphs", font)? {
        Some(names) => names,
        None => font.glyphs.iter().map(|g| g.name.clone()).collect(),
    };
    let title = p.opt_str("name")?.map_or_else(|| font.family_name.clone(), str::to_string);
    let list = encoding_text(&title, &names).map_err(|e| p.bad(e))?;
    super::metrics_io::write_text(path, &list.text)?;
    Ok(json!({
        "path": path.to_string_lossy(),
        "name": header_text(&title),
        "slots": list.count,
        "skipped": list.skipped,
        "skippedCount": list.skipped_count,
    }))
}

fn export_namelist(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.exportNamelist", v)?;
    let path = export_path(&p)?;
    let unencoded = p.bool_or("unencoded", false)?;
    let list = namelist_text(s.font()?, unencoded).map_err(|e| p.bad(e))?;
    super::metrics_io::write_text(path, &list.text)?;
    Ok(json!({
        "path": path.to_string_lossy(),
        "names": list.count,
        "unencoded": list.unencoded,
        "skipped": list.skipped,
        "skippedCount": list.skipped_count,
    }))
}

// ── Encodings as a filter or a list ─────────────────────────────────────────────────────────────

/// The encoding the `path` or `builtin` parameter names, and the file's stem.
fn encoding_param(p: &Params) -> Result<(Encoding, Option<String>)> {
    match (p.opt_str("path")?, p.opt_str("builtin")?) {
        (Some(path), None) => {
            let bytes = read_text_file(path)?;
            let encoding = parse_encoding(&bytes).map_err(|e| p.bad(format!("{path}: {e}")))?;
            let stem = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned());
            Ok((encoding, stem))
        }
        (None, Some(name)) => {
            let ids: Vec<&str> = BUILTIN_ENCODINGS.iter().map(|(id, _)| *id).collect();
            let encoding = builtin_encoding(name).ok_or_else(|| p.bad(format!("`builtin` must be one of {}", ids.join(", "))))?;
            Ok((encoding, None))
        }
        _ => Err(p.bad("give `path` (an encoding file) or `builtin` (a code page), one of the two")),
    }
}

fn add_encoding_filter(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("fontView.addEncodingFilter", v)?;
    let given = p.opt_str("name")?.map(str::trim).filter(|n| !n.is_empty());
    let (encoding, stem) = encoding_param(&p)?;
    let data = s.glyph_data()?;
    let names: Vec<String> = slot_names(s.font()?, &data, &encoding).into_iter().flatten().collect();
    if names.is_empty() {
        return Err(p.bad("the encoding has no filled slots"));
    }
    let glyphs = gq::list_names(names.iter().map(String::as_str)).map_err(|e| p.bad(e.to_string()))?;
    let wanted = given.map(str::to_string).or_else(|| encoding.title.clone()).or(stem).unwrap_or_else(|| "Encoding".to_string());
    let wanted = gq::check_filter_name(&wanted).map_err(|e| p.bad(format!("`name`: {e}")))?;

    let mut items = super::font_view::stored_filters(s)?;
    let taken = items.iter().find(|f| f.name() == wanted).map(Filter::kind);
    let path = match taken {
        Some("list") => {
            let at = [wanted.clone()];
            gq::replace_filter(&mut items, &at, Filter::List { name: wanted, glyphs })
        }
        _ => {
            let name = if taken.is_some() {
                let used: Vec<String> = items.iter().map(|f| f.name().to_string()).collect();
                crate::dialog::unique_filter_name_among(&used, &wanted)
            } else {
                wanted
            };
            gq::add_filter(&mut items, &[], Filter::List { name, glyphs })
        }
    }
    .map_err(|e| p.bad(e.to_string()))?;
    super::font_view::store_filters(s, &p, &items)?;
    let empty: Vec<usize> = encoding.slots.iter().enumerate().filter(|(_, slot)| slot.is_none()).map(|(i, _)| i).collect();
    Ok(json!({ "filter": path, "slots": encoding.slots.len(), "empty": empty }))
}

fn encoding_slots(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.encodingSlots", v)?;
    let (encoding, _) = encoding_param(&p)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let slots = slot_names(font, &data, &encoding);
    let mut seen = HashSet::new();
    let missing: Vec<&str> = slots.iter().flatten().map(String::as_str).filter(|n| font.glyph(n).is_none() && seen.insert(*n)).collect();
    Ok(json!({ "title": encoding.title, "slots": slots, "missing": missing }))
}

// ── The comparison table ────────────────────────────────────────────────────────────────────────

/// The properties a comparison table can show: id and column caption.
pub const COMPARE_PROPERTIES: [(&str, &str); 8] = [
    ("width", "Width"),
    ("lsb", "Left Sidebearing"),
    ("rsb", "Right Sidebearing"),
    ("nodes", "Nodes"),
    ("paths", "Paths"),
    ("components", "Components"),
    ("anchors", "Anchors"),
    ("unicodes", "Unicode"),
];

/// One glyph's row: the property in each font (`null` where the font lacks the glyph or the
/// value), and whether the fonts disagree.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CompareRow {
    pub glyph: String,
    pub values: Vec<Value>,
    pub differ: bool,
}

/// The documents `refs` names: positions in the open-document list, titles or file paths. `None`
/// is every open document. Refuses an unknown, repeated or excess reference.
pub fn resolve_documents(s: &Session, refs: Option<&Value>) -> std::result::Result<Vec<u64>, String> {
    let docs = s.documents();
    let Some(refs) = refs.filter(|v| !v.is_null()) else {
        return Ok(docs.iter().take(MAX_COMPARE_FONTS).map(|d| d.id).collect());
    };
    let list = refs.as_array().ok_or("`fonts` must be a list of open documents (positions, titles or paths)")?;
    if list.len() > MAX_COMPARE_FONTS {
        return Err(format!("`fonts` holds {} documents; at most {MAX_COMPARE_FONTS} are compared", list.len()));
    }
    let mut out = Vec::with_capacity(list.len());
    for r in list {
        let doc = match r {
            Value::Number(n) => n.as_u64().and_then(|i| usize::try_from(i).ok()).and_then(|i| docs.get(i)),
            Value::String(t) => docs
                .iter()
                .find(|d| d.title == *t)
                .or_else(|| docs.iter().find(|d| d.path.as_deref().is_some_and(|p| p.to_string_lossy() == t.as_str()))),
            _ => None,
        };
        let doc = doc.ok_or_else(|| format!("{r} is not an open document"))?;
        if out.contains(&doc.id) {
            return Err(format!("{r} is listed twice"));
        }
        out.push(doc.id);
    }
    Ok(out)
}

/// A measured value rounded to hundredths of a unit, so tiny float differences do not count.
fn measured(v: f64) -> Value {
    if v.is_finite() { json!((v * 100.0).round() / 100.0) } else { Value::Null }
}

fn layer_value(font: &Font, glyph: &Glyph, layer: &Layer, property: &str) -> Value {
    let count = |f: fn(&Shape) -> usize| json!(layer.shapes.iter().map(f).sum::<usize>());
    match property {
        "width" => measured(layer.width),
        "lsb" | "rsb" => match glyphcraft_spacing::measure::glyph_bounds(font, glyph, layer) {
            Ok(Some(r)) if property == "lsb" => measured(r.x0),
            Ok(Some(r)) => measured(layer.width - r.x1),
            _ => Value::Null,
        },
        "nodes" => count(|s| if let Shape::Path(p) = s { p.nodes.len() } else { 0 }),
        "paths" => count(|s| usize::from(matches!(s, Shape::Path(_)))),
        "components" => count(|s| usize::from(matches!(s, Shape::Component(_)))),
        "anchors" => json!(layer.anchors.len()),
        _ => Value::Null,
    }
}

/// One value of the table: `property` of glyph `name` in the master `master` of `font`.
fn cell(font: &Font, master: Option<&str>, name: &str, property: &str) -> Value {
    let Some(g) = font.glyph(name) else { return Value::Null };
    if property == "unicodes" {
        return json!(g.unicodes.iter().map(|c| format!("{c:04X}")).collect::<Vec<_>>().join(" "));
    }
    let Some(layer) = master.and_then(|id| g.layer(id)) else { return Value::Null };
    layer_value(font, g, layer, property)
}

/// Refuses an unknown property and more than [`MAX_COMPARE_FONTS`] fonts.
fn check_comparison(fonts: usize, property: &str) -> std::result::Result<(), String> {
    if !COMPARE_PROPERTIES.iter().any(|(id, _)| *id == property) {
        let ids: Vec<&str> = COMPARE_PROPERTIES.iter().map(|(id, _)| *id).collect();
        return Err(format!("`{property}` is not a property to compare; use one of {}", ids.join(", ")));
    }
    if fonts > MAX_COMPARE_FONTS {
        return Err(format!("at most {MAX_COMPARE_FONTS} fonts are compared"));
    }
    Ok(())
}

/// The rows' glyph names: every name any font has, in the first font's glyph list order, then
/// each further font's extra glyphs in its order.
fn compared_names<'a>(fonts: &[&'a Font]) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for font in fonts {
        for g in font.glyphs.iter() {
            if seen.insert(g.name.as_str()) {
                names.push(g.name.as_str());
            }
        }
    }
    names
}

/// The row of `name`, each font read in its entry of `masters`.
fn compare_row(fonts: &[&Font], masters: &[Option<&str>], name: &str, property: &str) -> CompareRow {
    let values: Vec<Value> = fonts.iter().zip(masters).map(|(f, m)| cell(f, *m, name, property)).collect();
    let differ = values.windows(2).any(|w| w.first() != w.get(1));
    CompareRow { glyph: name.to_string(), values, differ }
}

/// The comparison table of `property` across `fonts`, each read in its first master: one row per
/// glyph name any font has.
pub fn compare_table(fonts: &[&Font], property: &str) -> std::result::Result<Vec<CompareRow>, String> {
    check_comparison(fonts.len(), property)?;
    let masters: Vec<Option<&str>> = fonts.iter().map(|f| f.masters.first().map(|m| m.id.as_str())).collect();
    Ok(compared_names(fonts).into_iter().map(|name| compare_row(fonts, &masters, name, property)).collect())
}

fn compare_fonts_table(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.compareTable", v)?;
    let property = p.str("property")?;
    let only = p.bool_or("onlyDifferences", false)?;
    let wanted = p.opt_str("master")?;
    let from = p.opt_int("from", 0, i64::from(u32::MAX))?.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let count = p.opt_int("count", 0, MAX_COMPARE_ROWS as i64)?.and_then(|n| usize::try_from(n).ok()).unwrap_or(DEFAULT_COMPARE_ROWS);
    let ids = resolve_documents(s, p.get("fonts")).map_err(|e| p.bad(e))?;
    if ids.is_empty() {
        return Err(p.bad("`fonts` names no document"));
    }
    let docs: Vec<&crate::DocState> = ids.iter().filter_map(|id| s.documents().iter().find(|d| d.id == *id)).collect();
    let fonts: Vec<&Font> = docs.iter().map(|d| d.font.as_ref()).collect();
    check_comparison(fonts.len(), property).map_err(|e| p.bad(e))?;

    let mut masters = Vec::with_capacity(fonts.len());
    let mut read_in = Vec::with_capacity(fonts.len());
    for font in &fonts {
        let found = wanted.and_then(|name| font.masters.iter().find(|m| m.name == name));
        let master = found.or_else(|| font.masters.first());
        masters.push(master.map(|m| m.id.as_str()));
        read_in.push(json!({ "name": master.map(|m| m.name.as_str()), "fallback": wanted.is_some() && found.is_none() }));
    }

    let names = compared_names(&fonts);
    let row = |name: &str| compare_row(&fonts, &masters, name, property);
    let (total, rows): (usize, Vec<CompareRow>) = if only {
        let mut total = 0usize;
        let mut rows = Vec::new();
        for r in names.into_iter().map(row).filter(|r| r.differ) {
            if total >= from && rows.len() < count {
                rows.push(r);
            }
            total += 1;
        }
        (total, rows)
    } else {
        (names.len(), names.into_iter().skip(from).take(count).map(row).collect())
    };
    let titles: Vec<&str> = docs.iter().map(|d| d.title.as_str()).collect();
    Ok(json!({"fonts": titles, "masters": read_in, "property": property, "total": total, "from": from, "rows": rows}))
}

/// [`compare_table`] over open documents by id, as the JSON `font.compareInTable` returns:
/// `{fonts: [titles], property, rows: [{glyph, values, differ}]}`.
pub fn compare_documents(s: &Session, ids: &[u64], property: &str) -> std::result::Result<Value, String> {
    let docs: Vec<&crate::DocState> = ids.iter().filter_map(|id| s.documents().iter().find(|d| d.id == *id)).collect();
    let fonts: Vec<&Font> = docs.iter().map(|d| d.font.as_ref()).collect();
    let rows = compare_table(&fonts, property)?;
    let titles: Vec<&str> = docs.iter().map(|d| d.title.as_str()).collect();
    Ok(json!({"fonts": titles, "property": property, "rows": rows}))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use super::*;

    #[test]
    fn an_encoding_file_keeps_empty_slots_in_place() {
        let text = "%%FONTLAB ENCODING: 1; Test Set\n% a comment\nspace 32\nA 65\nB\n0x44 0x0044 % D by code point\nU+0045\nzero 0x48\n";
        let enc = parse_encoding(text.as_bytes()).unwrap();
        assert_eq!(enc.title.as_deref(), Some("Test Set"));
        assert_eq!(enc.slots.len(), 0x49);
        assert_eq!(enc.slots[32], Some(Slot::Name("space".into())));
        assert_eq!(enc.slots[65], Some(Slot::Name("A".into())));
        assert_eq!(enc.slots[66], Some(Slot::Name("B".into())), "a lone name takes the next slot");
        assert_eq!(enc.slots[0x44], Some(Slot::Code(0x44)));
        assert_eq!(enc.slots[0x45], Some(Slot::Code(0x45)));
        assert_eq!(enc.slots[0x48], Some(Slot::Name("zero".into())));
        assert_eq!(enc.slots[0], None);
        assert_eq!(enc.slots[0x46], None, "a gap stays an empty slot");
        assert_eq!(enc.filled(), 6);

        let font = Font::new("Test");
        let data = GlyphData::new().unwrap();
        let names = slot_names(&font, &data, &enc);
        assert_eq!(names[0x44].as_deref(), Some("D"), "a code point names the font's glyph for it");
        assert_eq!(names[0x47], None);
    }

    #[test]
    fn untrusted_encoding_and_name_list_files_are_refused_with_the_line() {
        assert!(parse_encoding(b"A 65\nB 65\n").unwrap_err().contains("line 2"), "a slot filled twice");
        assert!(parse_encoding(b"A 70000\n").unwrap_err().contains("past the last allowed slot"));
        assert!(parse_encoding(b"A B C\n").unwrap_err().starts_with("line 1"));
        assert!(parse_encoding(b"A\xff 65\n").unwrap_err().contains("not UTF-8"));
        assert!(parse_encoding(b"0x41 0xD800\n").unwrap_err().contains("not a code point"), "a surrogate is no code point");
        assert!(parse_encoding(b"A/B 65\n").unwrap_err().contains("not a glyph name"));
        let many = "A\n".repeat(MAX_LINES + 1);
        assert!(parse_encoding(many.as_bytes()).unwrap_err().contains("lines"));
        assert!(parse_namelist(b"Based: other\n").unwrap_err().contains("Based"));
        assert!(parse_namelist(b"0x41 A B\n").is_err());
    }

    #[test]
    fn name_lists_read_every_layout_and_keep_the_first_name() {
        let text = "%%FONTLAB NAMETABLE: Mine\n# comment\nLang: en\n0x0041 Alpha\nU+0042 Beta\nGamma;0043\nOther;0041\nlig;0066 0069\nbare\n";
        let list = parse_namelist(text.as_bytes()).unwrap();
        assert_eq!(list.title.as_deref(), Some("Mine"));
        assert_eq!(list.names.get(&0x41).map(String::as_str), Some("Alpha"), "the first name for a code point counts");
        assert_eq!(list.names.get(&0x42).map(String::as_str), Some("Beta"));
        assert_eq!(list.names.get(&0x43).map(String::as_str), Some("Gamma"));
        assert_eq!(list.names.len(), 3, "a sequence names no code point");
        assert_eq!(list.bare, vec!["bare".to_string()]);
    }

    #[test]
    fn builtin_encodings_follow_the_code_pages() {
        let w = builtin_encoding("windows1252").unwrap();
        assert_eq!(w.slots.len(), 256);
        assert_eq!(w.slots[0x80], Some(Slot::Code(0x20AC)));
        assert_eq!(w.slots[0x81], None);
        assert_eq!(w.slots[0x41], Some(Slot::Code(0x41)));
        assert_eq!(w.slots[0x0A], None);
        let m = builtin_encoding("Mac OS Roman").unwrap();
        assert_eq!(m.slots[0xDE], Some(Slot::Code(0xFB01)));
        let l = builtin_encoding("latin1").unwrap();
        assert_eq!(l.slots[0x85], None);
        assert_eq!(l.slots[0xE9], Some(Slot::Code(0xE9)));
        assert!(builtin_encoding("nothing").is_none());
    }

    /// The longest text each limit allows is read, one more byte, line, slot or entry is refused.
    #[test]
    fn every_limit_holds_at_the_limit_and_one_past() {
        // Bytes: one long comment line, so only the size decides.
        let comment = |n: usize| format!("%{}", "x".repeat(n - 1));
        assert_eq!(parse_encoding(comment(MAX_FILE_BYTES).as_bytes()).unwrap().slots.len(), 0);
        assert_eq!(parse_namelist(comment(MAX_FILE_BYTES).as_bytes()).unwrap().names.len(), 0);
        assert!(parse_encoding(comment(MAX_FILE_BYTES + 1).as_bytes()).unwrap_err().contains("bytes long"));
        assert!(parse_namelist(comment(MAX_FILE_BYTES + 1).as_bytes()).unwrap_err().contains("bytes long"));
        // The size is checked before the text is decoded, so bytes that are no text are refused for their size.
        assert!(parse_encoding(&vec![0xFF; MAX_FILE_BYTES + 1]).unwrap_err().contains("bytes long"));

        // Lines.
        let blank = "\n".repeat(MAX_LINES);
        assert!(parse_encoding(blank.as_bytes()).is_ok());
        assert!(parse_namelist(blank.as_bytes()).is_ok());
        let too_many = "\n".repeat(MAX_LINES + 1);
        assert!(parse_encoding(too_many.as_bytes()).unwrap_err().contains("lines"));
        assert!(parse_namelist(too_many.as_bytes()).unwrap_err().contains("lines"));

        // Slots: the last allowed slot, by number and by position; the first one past.
        for last in ["A 65535", "A 0xFFFF"] {
            let enc = parse_encoding(last.as_bytes()).unwrap();
            assert_eq!((enc.slots.len(), enc.filled()), (MAX_SLOTS, 1), "{last}");
        }
        for past in ["A 65536", "A 0x10000", "A 0xFFFFFFFF", "A 4294967295", "0x10000 0x41"] {
            assert!(parse_encoding(past.as_bytes()).unwrap_err().contains("past the last allowed slot"), "{past}");
        }
        for not_a_slot in ["A 99999999999", "A 0x1FFFFFFFF", "A -1", "A 1.5"] {
            assert!(parse_encoding(not_a_slot.as_bytes()).unwrap_err().contains("not a slot number"), "{not_a_slot}");
        }
        let names = |n: usize| (0..n).map(|i| format!("g{i}\n")).collect::<String>();
        assert_eq!(parse_encoding(names(MAX_SLOTS).as_bytes()).unwrap().filled(), MAX_SLOTS);
        assert!(parse_encoding(names(MAX_SLOTS + 1).as_bytes()).unwrap_err().contains("line 65537"));

        // Entries of a name list: names with code points and bare names count together; comments, headers and `Lang:` lines do not.
        let bare = |n: usize| (0..n).map(|i| format!("g{i}\n")).collect::<String>();
        let list = parse_namelist(bare(MAX_NAMES).as_bytes()).unwrap();
        assert_eq!(list.bare.len(), MAX_NAMES);
        assert!(parse_namelist(bare(MAX_NAMES + 1).as_bytes()).unwrap_err().contains("entries"));
        let mixed = |coded: usize, bare: usize| {
            let coded: String = (0..coded).map(|i| format!("0x{:04X} n{i}\n", 0x1_0000 + i)).collect();
            format!("{coded}{}", (0..bare).map(|i| format!("b{i}\n")).collect::<String>())
        };
        let list = parse_namelist(mixed(MAX_NAMES / 2, MAX_NAMES / 2).as_bytes()).unwrap();
        assert_eq!((list.names.len(), list.bare.len()), (MAX_NAMES / 2, MAX_NAMES / 2));
        assert!(parse_namelist(mixed(MAX_NAMES / 2, MAX_NAMES / 2 + 1).as_bytes()).unwrap_err().contains("entries"));
        let with_noise = format!("{}{}", "% comment\nLang: en\n%%FONTLAB NAMETABLE: T\n".repeat(25_000), bare(MAX_NAMES));
        assert_eq!(parse_namelist(with_noise.as_bytes()).unwrap().bare.len(), MAX_NAMES, "comments are no entries");

        // Titles and names.
        let title = |n: usize| format!("%%FONTLAB ENCODING: 1; {}\n", "t".repeat(n));
        assert_eq!(parse_encoding(title(MAX_TITLE_BYTES).as_bytes()).unwrap().title.map(|t| t.len()), Some(MAX_TITLE_BYTES));
        assert!(parse_encoding(title(MAX_TITLE_BYTES + 1).as_bytes()).unwrap_err().contains("title"));
        let long_name = |n: usize| format!("{} 1\n", "n".repeat(n));
        assert!(parse_encoding(long_name(MAX_NAME_LEN).as_bytes()).is_ok());
        assert!(parse_encoding(long_name(MAX_NAME_LEN + 1).as_bytes()).unwrap_err().contains("longer"));
        assert!(parse_namelist(format!("0x41 {}\n", "n".repeat(MAX_NAME_LEN + 1)).as_bytes()).unwrap_err().contains("longer"));
    }

    #[test]
    fn odd_lines_are_refused_with_their_number_or_skipped() {
        for (text, says) in [
            ("A 0\nB 0\n", "line 2"),
            ("0x41 0x41\n0x41 0x42\n", "line 2"),
            ("\u{feff}\u{feff}A 1\n", "not a glyph name"),
            ("A\0 1\n", "not a glyph name"),
            ("A 1\nB\tC\tD\n", "line 2"),
            ("A 1\r\nB\u{ff}\n", "line 2"),
            ("0x41 U+\n", "not a code point"),
            ("0x41 0x110000\n", "not a code point"),
            ("0x41 U+DFFF\n", "not a code point"),
            ("0x41 0x1234567\n", "not a code point"),
            ("%%FONTLAB ENCODING: 1; a\nA B C D\n", "line 2"),
            ("A;00C0\n", "not a glyph name"),
        ] {
            let e = parse_encoding(text.as_bytes()).unwrap_err();
            assert!(e.contains(says), "{text:?}: {e}");
        }
        for (text, says) in [
            ("0x41 A\nbased: x\n", "line 2"),
            ("BASED:x\n", "Based"),
            ("A;\n", "code point"),
            ("A;zzzz\n", "not a code point"),
            ("A;D800\n", "not a code point"),
            ("A;110000\n", "not a code point"),
            ("A;41\n", "not a code point"),
            (";0041\n", "not a glyph name"),
            ("0xZZ A\n", "not a code point"),
            ("0x0000041 A\n", "not a code point"),
            ("%%FONTLAB NAMETABLE: x\nU+41 A B\n", "line 2"),
        ] {
            let e = parse_namelist(text.as_bytes()).unwrap_err();
            assert!(e.contains(says), "{text:?}: {e}");
        }
        // Skipped, not refused: other `%%` lines, `Lang:` in any case, an AGL line for a sequence, a lone carriage return.
        let list = parse_namelist(b"%%OTHER stuff\nLANG: de\nlang:fr\nfi;0066 0069\n0x41 A\r\n\r\n").unwrap();
        assert_eq!(list.names.len(), 1);
        assert!(parse_encoding(b"%%OTHER stuff\n%%FONTLAB CODEPAGE: 1; Page\n").is_ok());
        let both = parse_encoding(b"A 1\rB 2\n");
        assert!(both.is_err(), "a lone carriage return does not end a line, so the line has four fields");
    }

    /// Every character of a good file replaced in turn by awkward ones: both readers answer, whatever they say.
    #[test]
    fn a_good_file_with_any_character_replaced_never_panics() {
        let encoding = "%%FONTLAB ENCODING: 1; Test Set\n% a comment\nspace 32\nA 65\nB\n0x44 0x0044 % D\nU+0045\nzero 0x48\n";
        let namelist = "%%FONTLAB NAMETABLE: Mine\n# comment\nLang: en\n0x0041 Alpha\nU+0042 Beta\nGamma;0043\nlig;0066 0069\nbare\n";
        let replacements = ["\0", "\n", "\r", "\t", ";", "%", "#", "0x", "U+", "-", "9", "é", "\u{10FFFF}", "\u{feff}", "\u{85}", "\u{2028}"];
        let mut answered = 0usize;
        for text in [encoding, namelist] {
            for (at, c) in text.char_indices() {
                for r in replacements {
                    let mut changed = String::with_capacity(text.len() + 4);
                    changed.push_str(text.get(..at).unwrap_or_default());
                    changed.push_str(r);
                    changed.push_str(text.get(at + c.len_utf8()..).unwrap_or_default());
                    let _ = parse_encoding(changed.as_bytes());
                    let _ = parse_namelist(changed.as_bytes());
                    answered += 1;
                }
                // The text cut off here, and the bytes cut inside a character.
                let _ = parse_encoding(text.as_bytes().get(..at).unwrap_or_default());
                let _ = parse_namelist(text.as_bytes().get(..at + 1).unwrap_or_default());
            }
        }
        assert!(answered > 2000, "{answered}");
    }
}
