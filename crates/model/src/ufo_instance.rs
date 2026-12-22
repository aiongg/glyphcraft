//! Font information of a static instance of a UFO-family source that fontmake's instancer gives
//! it beyond interpolation (ufo2ft's `instantiator.py`, MIT; glyphsLib's `DEFAULT_PARAMETERS`,
//! Apache-2.0; both read for this port): PANOSE keeps only the digits every source shares, and
//! the embedding type and the underline take glyphsLib's values where no source states them.
//! The compiler and `font.instantiate` both use these.

use glyphcraft_plist::{Array, Number, Value};

use crate::{Family, Font, Master, Params};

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
    let lists: Vec<Vec<f64>> =
        font.masters.iter().filter_map(|m| m.params.get(PANOSE).or_else(|| font.info.params.get(PANOSE))).filter_map(digits).collect();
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
/// read from a UFO.
pub fn file_has(master: &Master, key: &str) -> bool {
    master.extra.get(Family::Ufo, FONTINFO).and_then(Value::as_dict).is_some_and(|d| d.get(key).is_some())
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
                master.params.get(param).or_else(|| info.get(param)).is_some()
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
