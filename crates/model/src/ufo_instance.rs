//! Font information of a static instance of a UFO-family source that fontmake's instancer gives
//! it beyond interpolation (ufo2ft's `instantiator.py`, MIT; glyphsLib's `DEFAULT_PARAMETERS`,
//! Apache-2.0; both read for this port): PANOSE keeps only the digits every source shares, and
//! the embedding type and the underline take glyphsLib's values where no source states them.
//! The compiler and `font.instantiate` both use these.

use glyphcraft_plist::{Array, Num, Number, Value};

use crate::{Family, Font, Master, Params, Resolved};

/// The parameter that holds PANOSE.
pub const PANOSE: &str = "panose";
/// The extra key of a UFO master that holds its `fontinfo.plist` as read.
pub const FONTINFO: &str = "fontinfo.plist";

/// glyphsLib's defaults where the font information states none: (parameter, UFO key, value).
pub const GLYPHS_DEFAULTS: [(&str, &str, i64); 3] = [
    ("fsType", "openTypeOS2Type", 3),
    ("underlineThickness", "postscriptUnderlineThickness", 50),
    ("underlinePosition", "postscriptUnderlinePosition", -100),
];

/// The PANOSE digits of an instance away from a single master, as ufo2ft's instantiator gives
/// them: only when the default source has some (`default_has`), each digit the sources that have
/// PANOSE share, 0 where they differ; `None` when every digit is 0 or the default has none.
#[allow(clippy::cast_possible_truncation)]
pub fn shared_panose(font: &Font, default_has: bool) -> Option<Value> {
    const DIGITS: usize = 10;
    if !default_has {
        return None;
    }
    let digits = |v: &Value| -> Option<Vec<f64>> {
        v.as_array().map(|a| a.items.iter().take(DIGITS).map(|d| d.as_num().map_or(f64::NAN, |n| n.as_f64())).collect())
    };
    let lists: Vec<Vec<f64>> = font
        .masters
        .iter()
        .filter_map(|m| m.params.get_spelled(PANOSE).or_else(|| font.info.params.get_spelled(PANOSE)))
        .filter_map(digits)
        .collect();
    let len = lists.iter().map(Vec::len).min().unwrap_or(0);
    let shared: Vec<i64> = (0..DIGITS)
        .map(|i| {
            let mut values = lists.iter().map(|l| l.get(i).copied().unwrap_or(f64::NAN));
            let first = values.next().unwrap_or(f64::NAN);
            if i < len && first.is_finite() && values.all(|v| v == first) { first.round() as i64 } else { 0 }
        })
        .collect();
    shared
        .iter()
        .any(|d| *d != 0)
        .then(|| Value::Array(Array { items: shared.into_iter().map(|d| Value::Number(Number::int(d))).collect(), ..Default::default() }))
}

/// Whether `master`'s `fontinfo.plist`, as read, states `key`; false for a master that was not
/// read from a UFO. An embedding type or an underline value that the UFO format does not allow
/// states nothing.
pub fn file_has(master: &Master, key: &str) -> bool {
    let stated = master.extra.get(Family::Ufo, FONTINFO).and_then(Value::as_dict).and_then(|d| d.get(key));
    stated.is_some_and(|v| match key {
        // The bits of `fsType` the format names.
        "openTypeOS2Type" => {
            let bit = |v: &Value| matches!(v.as_num(), Some(Num::Int(0..=3 | 8 | 9)));
            v.as_array().is_some_and(|a| a.items.iter().all(bit))
        }
        "postscriptUnderlinePosition" | "postscriptUnderlineThickness" => v.as_num().is_some_and(|n| n.as_f64().is_finite()),
        _ => true,
    })
}

/// Whether `master` holds what a UFO states: `font` is a UFO or a designspace, or it was one
/// before it was saved in the native format, which keeps the `fontinfo.plist` as read.
pub fn read_from_ufo(font: &Font, master: &Master) -> bool {
    crate::is_ufo_family(font.source.format) || master.extra.get(Family::Ufo, FONTINFO).is_some()
}

/// glyphsLib's defaults an instance of `font` whose master is `master` takes: each (parameter,
/// UFO key, value) no source states. A UFO-family source's reader fills these keys with ufo2ft's
/// defaults, so there the files decide: `master`'s for the embedding type, which is copied from
/// the default source, any master's for the underline, which is interpolated. In other formats
/// the parameters of `master` and `info` decide.
pub fn glyphs_defaults(font: &Font, info: &Params, master: &Master) -> Vec<(&'static str, &'static str, Value)> {
    let ufo = crate::is_ufo_family(font.source.format);
    GLYPHS_DEFAULTS
        .into_iter()
        .filter(|(param, key, _)| {
            let stated = if !ufo {
                master.params.get_spelled(param).or_else(|| info.get_spelled(param)).is_some()
            } else if *param == "fsType" {
                file_has(master, key)
            } else {
                font.masters.iter().any(|m| file_has(m, key))
            };
            !stated
        })
        .map(|(param, key, value)| {
            let value = if param == "fsType" {
                Value::Array(Array { items: vec![Value::Number(Number::int(value))], ..Default::default() })
            } else {
                Value::Number(Number::int(value))
            };
            (param, key, value)
        })
        .collect()
}

/// Names: (UFO key, property key, localised, name id of its localised records).
pub const NAMES: &[(&str, &str, bool, Option<u16>)] = &[
    ("copyright", "copyrights", true, Some(0)),
    ("trademark", "trademarks", true, Some(7)),
    ("openTypeNameManufacturer", "manufacturers", true, Some(8)),
    ("openTypeNameManufacturerURL", "manufacturerURL", false, None),
    ("openTypeNameDesigner", "designers", true, Some(9)),
    ("openTypeNameDesignerURL", "designerURL", false, None),
    ("openTypeNameDescription", "descriptions", true, Some(10)),
    ("openTypeNameLicense", "licenses", true, Some(13)),
    ("openTypeNameLicenseURL", "licenseURL", false, None),
    ("openTypeNameSampleText", "sampleTexts", true, Some(19)),
    ("openTypeNameVersion", "versionString", false, None),
    ("openTypeOS2VendorID", "vendorID", false, None),
    ("openTypeNameUniqueID", "uniqueID", false, None),
];

/// Parameters whose reference name differs from the UFO key: (reference name, UFO key). A value
/// is the same on both sides, except `winAscent` and `winDescent`, which are absolute values.
pub const RENAMED: &[(&str, &str)] = &[
    ("compatibleFullName", "openTypeNameCompatibleFullName"),
    ("preferredFamilyName", "openTypeNamePreferredFamilyName"),
    ("preferredSubfamilyName", "openTypeNamePreferredSubfamilyName"),
    ("WWSFamilyName", "openTypeNameWWSFamilyName"),
    ("WWSSubfamilyName", "openTypeNameWWSSubfamilyName"),
    ("hheaAscender", "openTypeHheaAscender"),
    ("hheaDescender", "openTypeHheaDescender"),
    ("hheaLineGap", "openTypeHheaLineGap"),
    ("panose", "openTypeOS2Panose"),
    ("fsType", "openTypeOS2Type"),
    ("typoAscender", "openTypeOS2TypoAscender"),
    ("typoDescender", "openTypeOS2TypoDescender"),
    ("typoLineGap", "openTypeOS2TypoLineGap"),
    ("unicodeRanges", "openTypeOS2UnicodeRanges"),
    ("strikeoutSize", "openTypeOS2StrikeoutSize"),
    ("strikeoutPosition", "openTypeOS2StrikeoutPosition"),
    ("subscriptXSize", "openTypeOS2SubscriptXSize"),
    ("subscriptYSize", "openTypeOS2SubscriptYSize"),
    ("subscriptXOffset", "openTypeOS2SubscriptXOffset"),
    ("subscriptYOffset", "openTypeOS2SubscriptYOffset"),
    ("superscriptXSize", "openTypeOS2SuperscriptXSize"),
    ("superscriptYSize", "openTypeOS2SuperscriptYSize"),
    ("superscriptXOffset", "openTypeOS2SuperscriptXOffset"),
    ("superscriptYOffset", "openTypeOS2SuperscriptYOffset"),
    ("vheaVertAscender", "openTypeVheaVertTypoAscender"),
    ("vheaVertDescender", "openTypeVheaVertTypoDescender"),
    ("vheaVertLineGap", "openTypeVheaVertTypoLineGap"),
    ("blueScale", "postscriptBlueScale"),
    ("blueShift", "postscriptBlueShift"),
    ("isFixedPitch", "postscriptIsFixedPitch"),
    ("underlinePosition", "postscriptUnderlinePosition"),
    ("underlineThickness", "postscriptUnderlineThickness"),
    ("winAscent", "openTypeOS2WinAscent"),
    ("winDescent", "openTypeOS2WinDescent"),
    ("weightClass", "openTypeOS2WeightClass"),
    ("widthClass", "openTypeOS2WidthClass"),
    // glyphsLib's other spelling of the gasp parameter's name is handled with it.
    ("GASP Table", "openTypeGaspRangeRecords"),
];

/// Windows code pages and their `ulCodePageRange` bits (from glyphsLib's `CODEPAGE_RANGES`).
pub const CODE_PAGE_BITS: &[(i64, i64)] = &[
    (1252, 0),
    (1250, 1),
    (1251, 2),
    (1253, 3),
    (1254, 4),
    (1255, 5),
    (1256, 6),
    (1257, 7),
    (1258, 8),
    (874, 16),
    (932, 17),
    (936, 18),
    (949, 19),
    (950, 20),
    (1361, 21),
    (869, 48),
    (866, 49),
    (865, 50),
    (864, 51),
    (863, 52),
    (862, 53),
    (861, 54),
    (860, 55),
    (857, 56),
    (855, 57),
    (852, 58),
    (775, 59),
    (737, 60),
    (708, 61),
    (850, 62),
    (437, 63),
];

/// The lib key of a designspace, a `<variable-font>` or an `<instance>` whose dictionary of UFO
/// font info keys overrides the font information (designspaceLib's common lib keys).
pub const PUBLIC_FONT_INFO: &str = "public.fontInfo";
/// The most entries of one `public.fontInfo` read.
const MAX_PUBLIC_KEYS: usize = 1_000;
/// Keys that [`apply_public_font_info`] does not apply: the compiler reads them from elsewhere
/// than the names and parameters, or they need converting that it does not do.
const NOT_APPLIED: [&str; 12] = [
    "unitsPerEm",
    "ascender",
    "descender",
    "xHeight",
    "capHeight",
    "italicAngle",
    "guidelines",
    "note",
    "year",
    "openTypeHeadCreated",
    "openTypeGaspRangeRecords",
    "openTypeNameRecords",
];

/// Puts the values of a `public.fontInfo` dictionary in place of those of `font`, as ufo2ft's
/// instantiator does (`merge_public_font_info`; MIT), except the UFO keys in `keep`. Returns the
/// keys that were not applied.
pub fn apply_public_font_info(info: &Value, font: &mut Resolved, keep: &[&str]) -> Vec<String> {
    let Some(dict) = info.as_dict() else { return vec![PUBLIC_FONT_INFO.to_string()] };
    let mut skipped = Vec::new();
    for (key, value) in dict.entries.iter().take(MAX_PUBLIC_KEYS) {
        let key = key.as_str();
        if keep.contains(&key) {
            continue;
        }
        if NOT_APPLIED.contains(&key) || !apply_key(key, value, font) {
            skipped.push(key.to_string());
        }
    }
    skipped
}

fn int_list(values: &[i64]) -> Value {
    Value::Array(Array { items: values.iter().map(|v| Value::Number(Number::int(*v))).collect(), ..Default::default() })
}

fn ints(value: &Value) -> Option<Vec<i64>> {
    value.as_array()?.items.iter().take(MAX_PUBLIC_KEYS).map(whole).collect()
}

#[allow(clippy::cast_possible_truncation)]
fn whole(value: &Value) -> Option<i64> {
    value.as_num().map(|n| n.as_f64()).filter(|n| n.is_finite() && n.fract() == 0.0).map(|n| n as i64)
}

/// Applies one key; `false` when the value is not of the key's type.
fn apply_key(key: &str, value: &Value, font: &mut Resolved) -> bool {
    let text = value.as_str();
    if let Some((_, property, localized, _)) = NAMES.iter().find(|(k, ..)| *k == key) {
        let Some(s) = text else { return false };
        font.properties.set(property, s, *localized);
        return true;
    }
    match key {
        "familyName" | "styleName" => {
            let Some(s) = text else { return false };
            let (property, field) = if key == "familyName" { ("familyNames", &mut font.family_name) } else { ("styleNames", &mut font.style_name) };
            *field = s.to_string();
            if font.properties.get(property).is_some() {
                font.properties.set(property, s, true);
            }
            font.params.remove(key);
        }
        "versionMajor" | "versionMinor" => {
            let Some(v) = whole(value).and_then(|v| u16::try_from(v).ok()) else { return false };
            if key == "versionMajor" {
                font.version_major = v;
            } else {
                font.version_minor = v;
            }
        }
        "styleMapFamilyName" | "styleMapStyleName" => {
            let Some(s) = text else { return false };
            font.properties.remove(&format!("{key}s"));
            font.params.set(key, Value::String(s.into()));
        }
        "postscriptFontName" | "postscriptFullName" => {
            let Some(s) = text else { return false };
            font.params.remove(key);
            font.properties.set(key, s, false);
        }
        "openTypeOS2Selection" => {
            let Some(bits) = ints(value) else { return false };
            for (bit, name) in [(7, "Use Typo Metrics"), (8, "Has WWS Names")] {
                font.params.set(name, Value::Number(Number::int(i64::from(bits.contains(&bit)))));
            }
            let rest: Vec<i64> = bits.into_iter().filter(|b| *b != 7 && *b != 8).collect();
            font.params.set("openTypeOS2SelectionUnsupportedBits", int_list(&rest));
        }
        "openTypeOS2CodePageRanges" => {
            let Some(bits) = ints(value) else { return false };
            let known = |b: &i64| CODE_PAGE_BITS.iter().find(|(_, bit)| bit == b).map(|(page, _)| *page);
            let pages: Vec<i64> = bits.iter().filter_map(known).collect();
            let rest: Vec<i64> = bits.iter().copied().filter(|b| known(b).is_none()).collect();
            font.params.set("codePageRanges", int_list(&pages));
            font.params.set("codePageRangesUnsupportedBits", int_list(&rest));
        }
        _ => {
            let name = RENAMED.iter().find(|(_, ufo)| *ufo == key).map_or(key, |(name, _)| *name);
            let mut value = value.without_spellings();
            if matches!(key, "openTypeOS2WinAscent" | "openTypeOS2WinDescent") {
                let Some(n) = whole(&value) else { return false };
                value = Value::Number(Number::int(n.saturating_abs()));
            }
            // A property of the same name would win over the parameter.
            font.properties.remove(name);
            font.properties.remove(&format!("{name}s"));
            font.params.set(name, value);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use glyphcraft_plist::Dict;

    use super::*;

    #[test]
    fn a_value_the_ufo_format_does_not_allow_states_nothing() {
        let list = |items: Vec<Value>| Value::Array(Array { items, ..Default::default() });
        let int = |i: i64| Value::Number(Number::int(i));
        let text = || Value::String("3".into());
        let (fs_type, position) = ("openTypeOS2Type", "postscriptUnderlinePosition");
        let cases = [
            ("no bits", fs_type, list(vec![]), true),
            ("bits", fs_type, list(vec![int(2), int(8)]), true),
            ("a reserved bit", fs_type, list(vec![int(7)]), false),
            ("bits as text", fs_type, list(vec![text()]), false),
            ("a number for bits", fs_type, int(3), false),
            ("a position", position, int(-75), true),
            ("a position as text", position, text(), false),
            ("another key", "copyright", int(1), true),
        ];
        let mut wrong = Vec::new();
        for (case, key, value, want) in cases {
            let mut font = Font::new("Stated");
            font.source.format = crate::SourceFormat::Ufo;
            let mut master = font.masters[0].clone();
            assert!(!file_has(&master, key), "{case}: not read from a UFO");
            let mut info = Dict::new();
            info.insert(key, value);
            master.extra.insert(Family::Ufo, FONTINFO, Value::Dict(info));
            if file_has(&master, key) != want {
                wrong.push(case);
            }
            // An unusable embedding type gives the instance glyphsLib's default.
            if key == fs_type {
                let given = glyphs_defaults(&font, &Params::default(), &master).iter().any(|(param, ..)| *param == "fsType");
                assert_eq!(given, !want, "{case}");
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }
}
