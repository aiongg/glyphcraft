//! Font information read from the `name` table into the font's properties: the inverse of the
//! property-to-name mapping in `glyphcraft_compile::info` (`NAME_PROPERTIES`).
//!
//! Rows: `open.compiledIsLossy`, `open.compiledFormats`.
//!
//! Contract:
//! - The text properties (copyright, trademark, manufacturer, designer, description, license,
//!   sample text, compatible full name) come back localized: the English record is the `dflt`
//!   value, every other Windows record is a value in its OpenType language tag. The URLs
//!   (manufacturer, designer, license) stay a plain value unless the font has them in a second
//!   language. Unique ID, PostScript name and version string are plain values.
//! - A value the export would compute anyway is left unset, so editing the family or style keeps
//!   updating it: the version string equal to `Version M.mmm` (a trailing `;GlyphCraft x.y` stamp
//!   is not part of the comparison), the PostScript name equal to the family and style joined,
//!   and the unique ID equal to version, vendor and PostScript name.
//! - Names 1, 2, 16 and 17 stay as the reader gives them (family and style). A record in a Windows
//!   language with no OpenType tag is not read and the warning says how many languages; a
//!   Macintosh record in another language and a record on any other platform are not read.
//! - Limits: at most [`MAX_NAME_RECORDS`] records of the table are looked at and a value is cut at
//!   [`MAX_NAME_TEXT`] characters (the compiler's own write limits, so a font this reader opens
//!   writes back whole); both cuts are reported in the warnings.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_model::{DEFAULT_LANGUAGE, Extra, FontInfo, LANGUAGES, Localized, Property, PropertyValue};
use skrifa::raw::tables::name::{Name, NameRecord};
use skrifa::raw::{FontRef, TableProvider};
use skrifa::string::LocalizedString;

/// Most name records looked at.
pub const MAX_NAME_RECORDS: usize = 1_000;
/// Most characters of one name string kept.
pub const MAX_NAME_TEXT: usize = 8_000;

/// The vendor id the compiler writes when the font has none.
const DEFAULT_VENDOR: &str = "NONE";
/// What the compiler appends to the version string of a font whose source gives none.
const STAMP: &str = ";GlyphCraft ";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// One value per language.
    Localized,
    /// One value, or one per language when the font names a second language.
    Url,
    /// One value for every language.
    Single,
}

/// Property keys in the order they are written, with the name id each reads.
const PROPERTIES: &[(&str, u16, Kind)] = &[
    ("copyrights", 0, Kind::Localized),
    ("uniqueID", 3, Kind::Single),
    ("versionString", 5, Kind::Single),
    ("postscriptFontName", 6, Kind::Single),
    ("trademarks", 7, Kind::Localized),
    ("manufacturers", 8, Kind::Localized),
    ("designers", 9, Kind::Localized),
    ("descriptions", 10, Kind::Localized),
    ("manufacturerURL", 11, Kind::Url),
    ("designerURL", 12, Kind::Url),
    ("licenses", 13, Kind::Localized),
    ("licenseURL", 14, Kind::Url),
    ("compatibleFullNames", 18, Kind::Localized),
    ("sampleTexts", 19, Kind::Localized),
];

/// The strings of one name id: the English one (with the rank of the record it came from) and the
/// others by language tag, in table order.
#[derive(Default)]
struct Strings {
    default: Option<(u8, String)>,
    others: Vec<(&'static str, String)>,
}

/// The OpenType language tag of a Windows language id.
fn tag_of(language: u16) -> Option<&'static str> {
    LANGUAGES.iter().find(|(_, id)| *id == language).map(|(tag, _)| *tag)
}

/// The text of a record: control characters other than line feed and tab removed, at most
/// [`MAX_NAME_TEXT`] characters; `None` when blank. `cut` counts the strings that were too long.
fn decode(name: &Name, record: &NameRecord, cut: &mut usize) -> Option<String> {
    let mut text = String::new();
    let mut chars = 0usize;
    for c in LocalizedString::new(name, record).chars() {
        if c.is_control() && !matches!(c, '\n' | '\t') {
            continue;
        }
        if chars == MAX_NAME_TEXT {
            *cut += 1;
            break;
        }
        text.push(c);
        chars += 1;
    }
    (!text.trim().is_empty()).then_some(text)
}

/// The PostScript name the compiler makes from a family and a style.
fn default_postscript_name(family: &str, style: &str) -> String {
    let mut ps = family.replace(' ', "");
    if !style.is_empty() {
        ps.push('-');
        ps.push_str(&style.split_ascii_whitespace().collect::<Vec<_>>().join(" "));
    }
    ps.retain(|c| !c.is_ascii_whitespace() && !"[](){}<>/%".contains(c) && (33..127).contains(&u32::from(c)));
    ps
}

/// The vendor id as the compiler spells it in the unique ID: the four characters without trailing
/// spaces, or `NONE` for a blank or non-printable one.
pub(crate) fn vendor_text(font: &FontRef) -> String {
    let Ok(os2) = font.os2() else { return DEFAULT_VENDOR.into() };
    let tag = os2.ach_vend_id();
    let bytes = tag.to_be_bytes();
    if !bytes.iter().all(|b| (0x20..=0x7E).contains(b)) {
        return DEFAULT_VENDOR.into();
    }
    let text: String = bytes.iter().map(|b| char::from(*b)).collect();
    let text = text.trim_end();
    if text.trim().is_empty() { DEFAULT_VENDOR.into() } else { text.into() }
}

/// The properties of `font`'s `name` table. `family` and `style` are the names the document got,
/// and `major` and `minor` its version, for the values left unset when they equal the default.
pub(crate) fn read(font: &FontRef, family: &str, style: &str, major: u16, minor: u16, warnings: &mut Vec<String>) -> Arc<FontInfo> {
    let mut info = FontInfo::default();
    let Ok(name) = font.name() else { return Arc::new(info) };
    let records = name.name_record();
    if records.len() > MAX_NAME_RECORDS {
        warnings.push(format!("the name table has {} records; only the first {MAX_NAME_RECORDS} were read", records.len()));
    }
    let wanted: BTreeSet<u16> = PROPERTIES.iter().map(|(_, id, _)| *id).collect();
    let mut by_id: BTreeMap<u16, Strings> = BTreeMap::new();
    let (mut cut, mut untagged) = (0usize, BTreeSet::new());
    for record in records.iter().take(MAX_NAME_RECORDS) {
        let id = record.name_id().to_u16();
        if !wanted.contains(&id) {
            continue;
        }
        // The default value comes from Windows English first, then Macintosh English, then the
        // Unicode platform.
        let (rank, tag) = match (record.platform_id(), record.language_id()) {
            (3, 0x409) => (3u8, None),
            (3, language) => match tag_of(language) {
                Some(tag) => (0, Some(tag)),
                None => {
                    untagged.insert(language);
                    continue;
                }
            },
            (1, 0) => (2, None),
            (0, _) => (1, None),
            _ => continue,
        };
        let entry = by_id.entry(id).or_default();
        match tag {
            None if entry.default.as_ref().is_some_and(|(r, _)| *r >= rank) => continue,
            Some(tag) if entry.others.iter().any(|(t, _)| *t == tag) => continue,
            _ => {}
        }
        let Some(text) = decode(&name, record, &mut cut) else { continue };
        match tag {
            None => entry.default = Some((rank, text)),
            Some(tag) => entry.others.push((tag, text)),
        }
    }
    if cut > 0 {
        warnings.push(format!("{cut} name strings were cut at {MAX_NAME_TEXT} characters"));
    }
    if !untagged.is_empty() {
        warnings.push(format!("name strings in {} Windows languages with no OpenType language tag were not read", untagged.len()));
    }

    let english = |id: u16| by_id.get(&id).and_then(|s| s.default.as_ref()).map(|(_, t)| t.as_str());
    // The stamp the compiler adds to a version string it made up is not part of the value.
    let version = english(5).map(|v| v.split(STAMP).next().unwrap_or(v).to_string());
    let default_version = format!("Version {major}.{minor:0>3}");
    let effective_version = version.clone().unwrap_or_else(|| default_version.clone());
    let postscript = english(6).map(str::to_string);
    let effective_postscript = postscript.clone().unwrap_or_else(|| default_postscript_name(family, style));
    let default_unique = format!("{};{};{effective_postscript}", effective_version.replace("Version ", ""), vendor_text(font));

    for (key, id, kind) in PROPERTIES {
        let Some(strings) = by_id.get(id) else { continue };
        let value = match (*key, kind) {
            ("versionString", _) => match &version {
                Some(v) if *v != default_version => PropertyValue::Single(v.clone()),
                _ => continue,
            },
            ("postscriptFontName", _) => match &postscript {
                Some(p) if *p != default_postscript_name(family, style) => PropertyValue::Single(p.clone()),
                _ => continue,
            },
            ("uniqueID", _) => match &strings.default {
                Some((_, u)) if *u != default_unique => PropertyValue::Single(u.clone()),
                _ => continue,
            },
            (_, Kind::Url) if strings.others.is_empty() => match &strings.default {
                Some((_, v)) => PropertyValue::Single(v.clone()),
                None => continue,
            },
            _ => {
                let localized = |language: &str, value: &String| Localized { language: language.into(), value: value.clone(), extra: Extra::new() };
                let values: Vec<Localized> = strings
                    .default
                    .iter()
                    .map(|(_, v)| localized(DEFAULT_LANGUAGE, v))
                    .chain(strings.others.iter().map(|(tag, v)| localized(tag, v)))
                    .collect();
                if values.is_empty() {
                    continue;
                }
                PropertyValue::Localized(values)
            }
        };
        info.properties.0.push(Property { key: (*key).into(), value, extra: Extra::new() });
    }
    Arc::new(info)
}
