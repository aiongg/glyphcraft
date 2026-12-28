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
//! - The English names 1, 2, 16 and 17 stay as the reader gives them (family and style); the
//!   other languages' become Name Table Entry parameters (2 and 17 only in a static font, whose
//!   instances would all take them). The WWS names (21, 22) and the variations PostScript name
//!   prefix (25) are properties. English names 1, 2 and 4 that the export would write differently,
//!   and names below 256 that no property holds, are named in a warning; from 256 on, names
//!   belong to the tables that refer to them.
//! - A record in a Windows language with no OpenType tag is not read and the warning says how many
//!   languages; a Macintosh record in another language and a record on any other platform are not
//!   read. Macintosh English records turn Export Mac Name Table Entries on.
//! - `OS/2`, `head`, `hhea`, `vhea` and `post` values become the parameters the export reads, the
//!   vendor ID the `vendorID` property and the `head` created time the font's date. A value equal
//!   to what the export computes from the opened metrics, units per em, advance widths and code
//!   points is left unset; a table that does not read (a truncated `OS/2`) gives no values.
//! - Style bits (`fsSelection`) other than the ones the style name and italic angle give become the
//!   default master's Style Flags parameter ([`style_flags`]).
//! - Limits: at most [`MAX_NAME_RECORDS`] records of the table are looked at and a value is cut at
//!   [`MAX_NAME_TEXT`] characters (the compiler's own write limits, so a font this reader opens
//!   writes back whole); both cuts are reported in the warnings.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_model::param_names::STYLE_FLAGS;
use glyphcraft_model::plist::{Array, Number, Str, Value};
use glyphcraft_model::{DEFAULT_LANGUAGE, Extra, FontInfo, LANGUAGES, Localized, Param, Params, Property, PropertyValue, ranges};
use skrifa::raw::tables::name::{Name, NameRecord};
use skrifa::raw::{FontRef, TableProvider};
use skrifa::string::LocalizedString;
use skrifa::{GlyphId, MetadataProvider};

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
    ("WWSFamilyName", 21, Kind::Url),
    ("WWSSubfamilyName", 22, Kind::Url),
    ("variationsPostScriptNamePrefix", 25, Kind::Single),
];

/// The names the export makes from the family and style.
const FAMILY_NAMES: [u16; 4] = [1, 2, 16, 17];
/// The parameter that states one name record: `id platform encoding language; text`.
const NAME_TABLE_ENTRY: &str = "Name Table Entry";
/// The parameter that writes Macintosh records beside the Windows ones.
const MAC_NAMES: &str = "Export Mac Name Table Entries";
/// The first name ID that belongs to the table that refers to it.
const FIRST_FONT_NAME_ID: u16 = 256;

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

/// The strings of name `id` in Windows languages other than English, the first of each language.
pub(crate) fn other_languages(font: &FontRef, id: u16) -> Vec<Localized> {
    let Ok(name) = font.name() else { return Vec::new() };
    let mut out: Vec<Localized> = Vec::new();
    for record in name.name_record().iter().take(MAX_NAME_RECORDS) {
        if record.name_id().to_u16() != id || record.platform_id() != 3 || record.language_id() == 0x409 {
            continue;
        }
        let Some(tag) = tag_of(record.language_id()).filter(|tag| !out.iter().any(|l| l.language == *tag)) else { continue };
        if let Some(value) = decode(&name, record, &mut 0) {
            out.push(Localized { language: tag.into(), value, extra: Extra::new() });
        }
    }
    out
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
/// compared with: the names the document got, its version and its metrics.
pub(crate) struct Basics<'a> {
    pub family: &'a str,
    pub style: &'a str,
    pub major: u16,
    pub minor: u16,
    pub measures: Basis,
}

/// The metrics of a master the export's defaults are worked out from: the typographic ascender
/// and descender (else the line metrics) and `post`'s italic angle among them.
#[derive(Clone, Copy)]
pub(crate) struct Basis {
    pub units_per_em: f64,
    pub ascender: f64,
    pub descender: f64,
    pub x_height: f64,
    pub italic_angle: f64,
}

/// A metric of `OS/2`, `hhea`, `vhea` or `post`: the parameter it becomes, the `MVAR` tag that varies
/// it and its value.
pub(crate) struct Measure {
    pub param: &'static str,
    pub mvar: Option<&'static [u8; 4]>,
    pub value: i64,
}

/// The metrics `font` states, each after the ones its default follows from.
pub(crate) fn measures(font: &FontRef) -> Vec<Measure> {
    let mut out = Vec::new();
    let mut add = |param: &'static str, mvar: Option<&'static [u8; 4]>, value: i64| out.push(Measure { param, mvar, value });
    if let Ok(post) = font.post() {
        add("underlinePosition", Some(b"undo"), i64::from(post.underline_position().to_i16()));
        add("underlineThickness", Some(b"unds"), i64::from(post.underline_thickness().to_i16()));
    }
    if let Ok(os2) = font.os2() {
        add("typoLineGap", Some(b"hlgp"), i64::from(os2.s_typo_line_gap()));
        add("winAscent", Some(b"hcla"), i64::from(os2.us_win_ascent()));
        add("winDescent", Some(b"hcld"), i64::from(os2.us_win_descent()));
        add("subscriptXSize", Some(b"sbxs"), i64::from(os2.y_subscript_x_size()));
        add("subscriptYSize", Some(b"sbys"), i64::from(os2.y_subscript_y_size()));
        add("subscriptYOffset", Some(b"sbyo"), i64::from(os2.y_subscript_y_offset()));
        add("subscriptXOffset", Some(b"sbxo"), i64::from(os2.y_subscript_x_offset()));
        add("superscriptXSize", Some(b"spxs"), i64::from(os2.y_superscript_x_size()));
        add("superscriptYSize", Some(b"spys"), i64::from(os2.y_superscript_y_size()));
        add("superscriptYOffset", Some(b"spyo"), i64::from(os2.y_superscript_y_offset()));
        add("superscriptXOffset", Some(b"spxo"), i64::from(os2.y_superscript_x_offset()));
        add("strikeoutSize", Some(b"strs"), i64::from(os2.y_strikeout_size()));
        add("strikeoutPosition", Some(b"stro"), i64::from(os2.y_strikeout_position()));
    }
    if let Ok(hhea) = font.hhea() {
        add("hheaAscender", None, i64::from(hhea.ascender().to_i16()));
        add("hheaDescender", None, i64::from(hhea.descender().to_i16()));
        add("hheaLineGap", None, i64::from(hhea.line_gap().to_i16()));
        add("openTypeHheaCaretSlopeRise", Some(b"hcrs"), i64::from(hhea.caret_slope_rise()));
        add("openTypeHheaCaretSlopeRun", Some(b"hcrn"), i64::from(hhea.caret_slope_run()));
        add("openTypeHheaCaretOffset", Some(b"hcof"), i64::from(hhea.caret_offset()));
    }
    if let Ok(vhea) = font.vhea() {
        add("openTypeVheaCaretSlopeRise", Some(b"vcrs"), i64::from(vhea.caret_slope_rise()));
        add("openTypeVheaCaretSlopeRun", Some(b"vcrn"), i64::from(vhea.caret_slope_run()));
        add("openTypeVheaCaretOffset", Some(b"vcof"), i64::from(vhea.caret_offset()));
    }
    out
}

/// What the export writes for `param` when it is not stated, before rounding
/// (`glyphcraft_compile::info`): from `basis` and the values of the parameters before it.
pub(crate) fn export_default(param: &str, basis: &Basis, earlier: &BTreeMap<&'static str, i64>) -> f64 {
    let Basis { units_per_em: upm, ascender, descender, x_height, italic_angle } = *basis;
    let of = |name: &str, or: f64| earlier.get(name).map_or(or, |v| *v as f64);
    // The offset a slant of the font's angle gives.
    let slanted = |offset: f64| if italic_angle.abs() >= f64::EPSILON { offset * (-italic_angle).to_radians().tan() } else { 0.0 };
    let gap = (upm * 1.2 + descender - ascender).max(0.0);
    match param {
        "underlinePosition" => -100.0,
        "underlineThickness" => 50.0,
        "typoLineGap" => gap,
        "winAscent" | "hheaAscender" => ascender + of("typoLineGap", gap),
        "winDescent" => descender.abs(),
        "hheaDescender" => descender,
        "openTypeHheaCaretSlopeRise" => upm,
        "openTypeHheaCaretSlopeRun" => slanted(upm),
        "subscriptXSize" => upm * 0.65,
        "subscriptYSize" => upm * 0.6,
        "subscriptYOffset" => upm * 0.075,
        "subscriptXOffset" => slanted(-of("subscriptYOffset", upm * 0.075)),
        "superscriptXSize" => of("subscriptXSize", upm * 0.65),
        "superscriptYSize" => of("subscriptYSize", upm * 0.6),
        "superscriptYOffset" => upm * 0.35,
        "superscriptXOffset" => slanted(of("superscriptYOffset", upm * 0.35)),
        "strikeoutSize" => of("underlineThickness", 50.0),
        "strikeoutPosition" if x_height != 0.0 => x_height * 0.6,
        "strikeoutPosition" => upm * 0.22,
        "openTypeVheaCaretSlopeRun" => 1.0,
        _ => 0.0,
    }
}

/// The font information of `font`: the properties of its `name` table, and the parameters, date
/// and vendor the `OS/2`, `head`, `hhea` and `post` tables give.
pub(crate) fn read(font: &FontRef, basics: &Basics<'_>, warnings: &mut Vec<String>) -> Arc<FontInfo> {
    let Basics { family, style, major, minor, .. } = *basics;
    let variable = font.fvar().is_ok();
    let mut info = FontInfo::default();
    read_tables(font, &basics.measures, &mut info);
    let Ok(name) = font.name() else { return Arc::new(info) };
    let records = name.name_record();
    if records.len() > MAX_NAME_RECORDS {
        warnings.push(format!("the name table has {} records; only the first {MAX_NAME_RECORDS} were read", records.len()));
    }
    let known: BTreeSet<u16> = PROPERTIES.iter().map(|(_, id, _)| *id).chain(FAMILY_NAMES).chain([4]).collect();
    let mut by_id: BTreeMap<u16, Strings> = BTreeMap::new();
    let (mut cut, mut untagged) = (0usize, BTreeSet::new());
    // Names the export leaves out or writes differently.
    let mut lost: BTreeSet<u16> = BTreeSet::new();
    let mut mac = false;
    for record in records.iter().take(MAX_NAME_RECORDS) {
        let id = record.name_id().to_u16();
        if !known.contains(&id) {
            if id < FIRST_FONT_NAME_ID {
                lost.insert(id);
            }
            continue;
        }
        mac |= record.platform_id() == 1 && record.language_id() == 0;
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
        warnings.push(format!(
            "{cut} {strings} cut at {MAX_NAME_TEXT} characters",
            strings = glyphcraft_model::noun(cut, "name string was", "name strings were")
        ));
    }
    if !untagged.is_empty() {
        warnings.push(format!(
            "name strings in {} Windows {languages} with no OpenType language tag were not read",
            untagged.len(),
            languages = glyphcraft_model::noun(untagged.len(), "language", "languages")
        ));
    }

    let english = |id: u16| by_id.get(&id).and_then(|s| s.default.as_ref()).map(|(_, t)| t.as_str());
    let bits = style_bits(font, basics);
    let made = [(1, legacy_family(family, style, bits)), (2, ribbi_name(bits).to_string()), (4, full_name(family, style))];
    lost.extend(made.iter().filter(|(id, text)| english(*id).is_some_and(|t| t.trim() != text)).map(|(id, _)| *id));
    for id in FAMILY_NAMES.into_iter().chain([4]) {
        let others: &[(&'static str, String)] = by_id.get(&id).map_or(&[], |s| s.others.as_slice());
        // An instance has another style, so its style and full name would be wrong.
        if variable && matches!(id, 2 | 4 | 17) {
            if !others.is_empty() {
                lost.insert(id);
            }
            continue;
        }
        for (tag, text) in others {
            let Some((_, language)) = LANGUAGES.iter().find(|(t, _)| t == tag) else { continue };
            let encoding = if text.chars().all(|c| u32::from(c) < 0xFFFF) { 1 } else { 10 };
            info.params.0.push(Param::new(NAME_TABLE_ENTRY, Value::String(Str::new(format!("{id} 3 {encoding} 0x{language:x}; {text}")))));
        }
    }
    if mac {
        info.params.set(MAC_NAMES, int(1));
    }
    if !lost.is_empty() {
        let ids: Vec<String> = lost.iter().map(u16::to_string).collect();
        warnings.push(format!("names an export leaves out or writes from the family and style instead: name IDs {}", ids.join(", ")));
    }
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
            (_, k) if *k == Kind::Single || (*k == Kind::Url && strings.others.is_empty()) => match &strings.default {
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

const REGULAR: u16 = 1 << 6;
const BOLD: u16 = 1 << 5;
const ITALIC: u16 = 1;
/// The bits of `fsSelection` with parameters of their own: `USE_TYPO_METRICS` and `WWS`.
const OWN_PARAMS: u16 = (1 << 7) | (1 << 8);

/// The style bits of `fsSelection` the export sets for a master of this name and angle
/// (`glyphcraft_compile::info::derive`).
fn default_style_bits(basics: &Basics<'_>) -> u16 {
    let mut bits = 0;
    if basics.measures.italic_angle != 0.0 || basics.style.split_ascii_whitespace().any(|w| matches!(w, "Italic" | "Oblique")) {
        bits |= ITALIC;
    }
    if matches!(basics.style, "Bold" | "Bold Italic" | "Bold Oblique") {
        bits |= BOLD;
    }
    if bits == 0 { REGULAR } else { bits }
}

/// The style bits an export of the opened font sets: the font's own, which [`style_flags`] states
/// where they are not the default ones.
fn style_bits(font: &FontRef, basics: &Basics<'_>) -> u16 {
    font.os2().map_or_else(|_| default_style_bits(basics), |os2| os2.fs_selection().bits() & !OWN_PARAMS)
}

/// The master parameter for the style bits of `font`, where an export would set others from the
/// style name and the italic angle.
pub(crate) fn style_flags(font: &FontRef, basics: &Basics<'_>) -> Option<Param> {
    let bits = style_bits(font, basics);
    (bits != default_style_bits(basics)).then(|| Param::new(STYLE_FLAGS, bit_list(set_bits(&[u32::from(bits)]))))
}

fn ribbi_name(bits: u16) -> &'static str {
    match (bits & BOLD != 0, bits & ITALIC != 0) {
        (true, true) => "Bold Italic",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (false, false) => "Regular",
    }
}

/// Name ID 4 as the export makes it.
fn full_name(family: &str, style: &str) -> String {
    std::iter::once(family).chain(style.split_ascii_whitespace()).collect::<Vec<_>>().join(" ")
}

/// Name ID 1 as the export makes it for a style with the style bits `bits`: the family with the
/// style's words, less the last Regular, Bold and Italic or Oblique that the bits say.
fn legacy_family(family: &str, style: &str, bits: u16) -> String {
    let (mut bold, mut italic) = (bits & BOLD != 0, bits & ITALIC != 0);
    let mut regular = !(bold || italic);
    let mut words = Vec::new();
    for word in style.split_whitespace().rev() {
        let said = match word {
            "Regular" => &mut regular,
            "Bold" => &mut bold,
            "Italic" | "Oblique" => &mut italic,
            _ => {
                words.push(word);
                continue;
            }
        };
        if !std::mem::take(said) {
            words.push(word);
        }
    }
    words.push(family);
    words.reverse();
    words.join(" ")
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

/// Whether an export of the opened font finds by itself that it is monospaced ([`glyphcraft_spacing::monospace`]).
fn monospaced(font: &FontRef) -> bool {
    let (Ok(maxp), Ok(hmtx)) = (font.maxp(), font.hmtx()) else { return false };
    let long = hmtx.h_metrics();
    let Some(last) = long.last().map(|m| m.advance()) else { return false };
    let advances: Vec<u16> = (0..usize::from(maxp.num_glyphs())).map(|i| long.get(i).map_or(last, |m| m.advance())).collect();
    let chars = font.charmap().mappings().map(|(c, glyph)| (c, glyph.to_u32() as usize));
    let classes = font.gdef().ok().and_then(|g| g.glyph_class_def()).and_then(Result::ok);
    let is_mark = |glyph: usize| u32::try_from(glyph).is_ok_and(|g| classes.as_ref().is_some_and(|c| c.get(GlyphId::new(g)) == 3));
    glyphcraft_spacing::monospace::monospaced(&advances, chars, is_mark) == Some(true)
}

/// The values of `OS/2`, `head`, `hhea`, `vhea` and `post` that the export would not give by itself,
/// under the parameter names `glyphcraft_compile::info` reads. A value equal to the export's default
/// is left unset, so a later edit of the metrics keeps moving it.
fn read_tables(font: &FontRef, basis: &Basis, info: &mut FontInfo) {
    let params = &mut info.params;
    let mut earlier: BTreeMap<&'static str, i64> = BTreeMap::new();
    for m in measures(font) {
        set_int(params, m.param, m.value, round(export_default(m.param, basis, &earlier)));
        earlier.insert(m.param, m.value);
    }
    let monospaced = monospaced(font);
    let fixed_pitch = font.post().map_or(monospaced, |post| post.is_fixed_pitch() != 0);
    if let Ok(os2) = font.os2() {
        set_int(params, "weightClass", i64::from(os2.us_weight_class()), 400);
        set_int(params, "widthClass", i64::from(os2.us_width_class()), 5);
        let [class, subclass] = os2.s_family_class().to_be_bytes();
        if (class, subclass) != (0, 0) {
            params.set("openTypeOS2FamilyClass", bit_list([u32::from(class), u32::from(subclass)]));
        }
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
        // The export gives the digits of a monospaced font unless the font says that it is none.
        let default = if monospaced && fixed_pitch { glyphcraft_spacing::monospace::PANOSE } else { [0; 10] };
        if panose != default {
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
    set_int(params, "postscriptIsFixedPitch", i64::from(fixed_pitch), i64::from(monospaced));
    if let Ok(head) = font.head() {
        set_int(params, "openTypeHeadLowestRecPPEM", i64::from(head.lowest_rec_ppem()), 6);
        let flags = u32::from(head.flags().bits());
        if flags != 0b11 {
            params.set("openTypeHeadFlags", bit_list(set_bits(&[flags])));
        }
        info.date = head_date(head.created().as_secs());
    }
}
