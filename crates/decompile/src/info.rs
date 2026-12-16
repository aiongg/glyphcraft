//! Font information read into the font's properties and parameters: the `name` table (the inverse
//! of the property-to-name mapping in `glyphcraft_compile::info`, `NAME_PROPERTIES`) and the
//! `OS/2`, `head`, `hhea` and `post` values (the parameters `glyphcraft_compile::info` reads).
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
//! - `OS/2`, `head`, `hhea` and `post` values become the parameters the export reads, the vendor
//!   ID the `vendorID` property and the `head` created time the font's date. A value equal to what
//!   the export computes from the opened ascender, descender, units per em and code points is left
//!   unset; a table that does not read (a truncated `OS/2`) gives no values.
//! - Limits: at most [`MAX_NAME_RECORDS`] records of the table are looked at and a value is cut at
//!   [`MAX_NAME_TEXT`] characters (the compiler's own write limits, so a font this reader opens
//!   writes back whole); both cuts are reported in the warnings.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_model::plist::{Array, Number, Value};
use glyphcraft_model::{DEFAULT_LANGUAGE, Extra, FontInfo, LANGUAGES, Localized, Params, Property, PropertyValue, ranges};
use skrifa::MetadataProvider;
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
pub(crate) fn default_postscript_name(family: &str, style: &str) -> String {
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

/// What the reader already took from the font, which the values left unset at their defaults are
/// compared with: the names the document got, its version, the ascender and descender it uses
/// (the typographic ones, else the line metrics) and its units per em.
pub(crate) struct Basics<'a> {
    pub family: &'a str,
    pub style: &'a str,
    pub major: u16,
    pub minor: u16,
    pub ascender: f64,
    pub descender: f64,
    pub units_per_em: u16,
}

/// The font information of `font`: the properties of its `name` table, and the parameters, date
/// and vendor the `OS/2`, `head`, `hhea` and `post` tables give.
pub(crate) fn read(font: &FontRef, basics: &Basics<'_>, warnings: &mut Vec<String>) -> Arc<FontInfo> {
    let Basics { family, style, major, minor, .. } = *basics;
    let mut info = FontInfo::default();
    read_tables(font, basics, &mut info);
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

fn int(v: i64) -> Value {
    Value::Number(Number::int(v))
}

/// Sets the parameter `name` to `value` unless that is the export's own default.
fn set_int(params: &mut Params, name: &str, value: i64, default: i64) {
    if value != default {
        params.set(name, int(value));
    }
}

fn bit_list(bits: impl IntoIterator<Item = u32>) -> Value {
    Value::Array(Array { items: bits.into_iter().map(|b| int(i64::from(b))).collect(), ..Default::default() })
}

/// The compiler's rounding of a default: half up.
fn round(v: f64) -> i64 {
    (v + 0.5).floor() as i64
}

/// The set bits of `words`, least significant word first.
fn set_bits(words: &[u32]) -> BTreeSet<u32> {
    (0u32..).zip(words).flat_map(|(w, word)| (0..32).filter(move |b| word & (1u32 << b) != 0).map(move |b| w * 32 + b)).collect()
}

/// Days since 1970-01-01 to a civil date (proleptic Gregorian), after Howard Hinnant's algorithm.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// A `head` date (seconds since 1904-01-01) as the `.glyphs` format writes it
/// (`2026-10-08 12:00:00 +0000`); `None` for 0 (no date) or one before 1970 or past year 9999.
fn head_date(seconds: i64) -> Option<String> {
    const EPOCH_1904: i64 = 2_082_844_800;
    let unix = seconds.checked_sub(EPOCH_1904).filter(|u| (1..253_402_300_800).contains(u))?;
    let (y, m, d) = civil(unix.div_euclid(86_400));
    let t = unix.rem_euclid(86_400);
    Some(format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} +0000", t / 3_600, t % 3_600 / 60, t % 60))
}

/// The values of `OS/2`, `head`, `hhea` and `post` that the export would not give by itself, under
/// the parameter names `glyphcraft_compile::info` reads. A value equal to the export's default is
/// left unset, so a later edit of the metrics keeps moving it.
fn read_tables(font: &FontRef, basics: &Basics<'_>, info: &mut FontInfo) {
    let upm = f64::from(basics.units_per_em);
    let (ascender, descender) = (basics.ascender, basics.descender);
    let params = &mut info.params;

    // The line gap the export derives from the em, and so the defaults that follow it.
    let default_gap = (upm * 1.2 + descender - ascender).max(0.0);
    let mut typo_gap = round(default_gap);
    if let Ok(os2) = font.os2() {
        typo_gap = i64::from(os2.s_typo_line_gap());
        set_int(params, "typoLineGap", typo_gap, round(default_gap));
        set_int(params, "winAscent", i64::from(os2.us_win_ascent()), round(ascender + typo_gap as f64));
        set_int(params, "winDescent", i64::from(os2.us_win_descent()), round(descender.abs()));
        set_int(params, "weightClass", i64::from(os2.us_weight_class()), 400);
        set_int(params, "widthClass", i64::from(os2.us_width_class()), 5);
        let fs_type = u32::from(os2.fs_type());
        if fs_type != 1 << 3 {
            params.set("fsType", bit_list(set_bits(&[fs_type])));
        }
        if os2.fs_selection().bits() & (1 << 7) != 0 {
            params.set("Use Typo Metrics", int(1));
        }
        if os2.fs_selection().bits() & (1 << 8) != 0 {
            params.set("Has WWS Names", int(1));
        }
        let panose = os2.panose_10();
        if panose.iter().any(|b| *b != 0) {
            params.set("panose", Value::Array(Array { items: panose.iter().map(|b| int(i64::from(*b))).collect(), ..Default::default() }));
        }
        let vendor = vendor_text(font);
        if vendor != DEFAULT_VENDOR {
            info.properties.0.push(Property { key: "vendorID".into(), value: PropertyValue::Single(vendor), extra: Extra::new() });
        }
        // The ranges the export computes from the code points are not stated.
        let code_points: BTreeSet<u32> = font.charmap().mappings().map(|(cp, _)| cp).filter(|cp| char::from_u32(*cp).is_some()).collect();
        let stated_ranges = set_bits(&[os2.ul_unicode_range_1(), os2.ul_unicode_range_2(), os2.ul_unicode_range_3(), os2.ul_unicode_range_4()]);
        if stated_ranges != ranges::unicode_range_bits(&code_points) {
            params.set("unicodeRanges", bit_list(stated_ranges));
        }
        if let (Some(one), Some(two)) = (os2.ul_code_page_range_1(), os2.ul_code_page_range_2()) {
            let stated_pages = set_bits(&[one, two]);
            if stated_pages != ranges::code_page_bits(&code_points) {
                params.set("codePageRanges", bit_list(stated_pages));
            }
        }
    }
    if let Ok(hhea) = font.hhea() {
        set_int(params, "hheaAscender", i64::from(hhea.ascender().to_i16()), round(ascender + typo_gap as f64));
        set_int(params, "hheaDescender", i64::from(hhea.descender().to_i16()), round(descender));
        set_int(params, "hheaLineGap", i64::from(hhea.line_gap().to_i16()), 0);
    }
    if let Ok(post) = font.post() {
        set_int(params, "underlinePosition", i64::from(post.underline_position().to_i16()), -100);
        set_int(params, "underlineThickness", i64::from(post.underline_thickness().to_i16()), 50);
        if post.is_fixed_pitch() != 0 {
            params.set("isFixedPitch", int(1));
        }
    }
    if let Ok(head) = font.head() {
        set_int(params, "openTypeHeadLowestRecPPEM", i64::from(head.lowest_rec_ppem()), 6);
        let flags = u32::from(head.flags().bits());
        if flags != 0b11 {
            params.set("openTypeHeadFlags", bit_list(set_bits(&[flags])));
        }
        info.date = head_date(head.created().as_secs());
    }
}
