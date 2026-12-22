//! What the UFO specification allows a value to be: font information, identifiers and colours.
//!
//! Ported from fontTools' `ufoLib` (MIT; see `NOTICE`): `validators.py` and the value tables of
//! `__init__.py` (`fontInfoAttributesVersion2ValueData`, `fontInfoAttributesVersion3ValueData`),
//! at 9d3adb44ed3ce295dd2f3ef78a2d4acb8f567efd. ufoLib refuses a file that breaks these rules;
//! here the value is kept as the file has it, named in a warning and not used.
//!
//! Wider than ufoLib on purpose:
//! - A whole number written as a real (`<real>800.0</real>`) is a whole number.
//! - In a UFO 2 every key of whole numbers may hold a fraction (ufoLib allows it for most of them
//!   and rounds).
//! - Any text is a `styleMapStyleName`: one outside the four styles is kept in the lib
//!   ([`crate::ufo::STYLE_MAP_STYLE_LIB`]).
//! - A guideline's colour, identifier or angle does not refuse the list of guidelines
//!   ([`crate::design::guide_problems`]).

use std::collections::HashSet;

use glyphcraft_plist::{Dict, Value};

use crate::design;
use crate::fontinfo::{Kind, kind_of};

const MAX_IDENTIFIER: usize = 100;
/// The most values of a `postscriptBlueValues` list, of an `…OtherBlues` list and of a stem snap list.
pub(crate) const MAX_BLUES: usize = 14;
pub(crate) const MAX_OTHER_BLUES: usize = 10;
pub(crate) const MAX_STEM_SNAPS: usize = 12;

/// Whether `v` can be an object's identifier: 1 to 100 characters from space to `~`.
pub(crate) fn identifier(v: &str) -> bool {
    (1..=MAX_IDENTIFIER).contains(&v.len()) && v.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

/// Whether `v` is a colour: four numbers from 0 to 1, separated by commas.
pub(crate) fn color(v: &str) -> bool {
    let mut parts = 0usize;
    for part in v.split(',') {
        parts += 1;
        if parts > 4 || !part.trim().parse::<f64>().is_ok_and(|n| (0.0..=1.0).contains(&n)) {
            return false;
        }
    }
    parts == 4
}

fn num(v: &Value) -> Option<f64> {
    v.as_num().map(|n| n.as_f64()).filter(|f| f.is_finite())
}

fn whole(v: &Value) -> bool {
    num(v).is_some_and(|f| f.fract() == 0.0)
}

fn whole_from(v: &Value, least: f64) -> bool {
    num(v).is_some_and(|f| f.fract() == 0.0 && f >= least)
}

fn items(v: &Value) -> Option<&[Value]> {
    v.as_array().map(|a| a.items.as_slice())
}

fn all(v: &Value, each: impl Fn(&Value) -> bool) -> bool {
    items(v).is_some_and(|i| i.iter().all(each))
}

/// A list of whole numbers for which `allowed` holds.
// Whole and in the range of the bit numbers, so the conversion is exact.
#[allow(clippy::cast_possible_truncation)]
fn bits(v: &Value, allowed: impl Fn(i64) -> bool) -> bool {
    all(v, |i| num(i).is_some_and(|f| f.fract() == 0.0 && (0.0..128.0).contains(&f) && allowed(f as i64)))
}

/// What an entry of a dictionary holds.
#[derive(Clone, Copy)]
enum Entry {
    Text,
    Whole,
    List,
}

/// `v` as a dictionary with only the keys of `keys`, each of its type, and every key that is
/// required (`true`). A `dir` is `ltr` or `rtl`.
fn dict<'a>(v: &'a Value, keys: &[(&str, Entry, bool)]) -> Option<&'a Dict> {
    let d = v.as_dict()?;
    let required = keys.iter().filter(|(_, _, required)| *required).all(|(k, ..)| d.get(k).is_some());
    let typed = d.entries.iter().all(|(k, v)| {
        let k = k.as_str();
        keys.iter().find(|(name, ..)| *name == k).is_some_and(|(_, entry, _)| match entry {
            Entry::Text => v.as_str().is_some_and(|t| k != "dir" || matches!(t, "ltr" | "rtl")),
            Entry::Whole => whole(v),
            Entry::List => v.as_array().is_some(),
        })
    });
    (required && typed).then_some(d)
}

/// One text of the WOFF metadata.
fn woff_text(v: &Value) -> bool {
    dict(v, &[("text", Entry::Text, true), ("language", Entry::Text, false), ("dir", Entry::Text, false), ("class", Entry::Text, false)]).is_some()
}

/// The list `key` of `d`, when it has one, holds only values `each` accepts.
fn list(d: &Dict, key: &str, each: impl Fn(&Value) -> bool) -> bool {
    d.get(key).is_none_or(|v| all(v, each))
}

fn woff(key: &str, v: &Value) -> bool {
    use Entry::{List, Text};
    match key {
        "woffMetadataUniqueID" => dict(v, &[("id", Text, true)]).is_some(),
        "woffMetadataVendor" => dict(v, &[("name", Text, true), ("url", Text, false), ("dir", Text, false), ("class", Text, false)]).is_some(),
        "woffMetadataLicensee" => dict(v, &[("name", Text, true), ("dir", Text, false), ("class", Text, false)]).is_some(),
        "woffMetadataCredits" => {
            let keys = [("name", Text, true), ("url", Text, false), ("role", Text, false), ("dir", Text, false), ("class", Text, false)];
            let credits = dict(v, &[("credits", List, true)]).and_then(|d| d.get("credits")).and_then(items);
            credits.is_some_and(|c| !c.is_empty() && c.iter().all(|one| dict(one, &keys).is_some()))
        }
        "woffMetadataDescription" => dict(v, &[("url", Text, false), ("text", List, true)]).is_some_and(|d| list(d, "text", woff_text)),
        "woffMetadataLicense" => {
            dict(v, &[("url", Text, false), ("text", List, false), ("id", Text, false)]).is_some_and(|d| list(d, "text", woff_text))
        }
        "woffMetadataCopyright" | "woffMetadataTrademark" => dict(v, &[("text", List, true)]).is_some_and(|d| list(d, "text", woff_text)),
        "woffMetadataExtensions" => {
            let item = |v: &Value| {
                dict(v, &[("id", Text, false), ("names", List, true), ("values", List, true)])
                    .is_some_and(|d| list(d, "names", woff_text) && list(d, "values", woff_text))
            };
            let extension = |v: &Value| {
                dict(v, &[("names", List, false), ("items", List, true), ("id", Text, false)])
                    .is_some_and(|d| list(d, "names", woff_text) && list(d, "items", item))
            };
            items(v).is_some_and(|i| !i.is_empty() && i.iter().all(extension))
        }
        _ => true,
    }
}

fn gasp(v: &Value) -> bool {
    let keys = [("rangeMaxPPEM", Entry::Whole, true), ("rangeGaspBehavior", Entry::List, true)];
    let ranges = all(v, |r| {
        dict(r, &keys).is_some_and(|d| {
            d.get("rangeMaxPPEM").is_some_and(|p| whole_from(p, 0.0)) && d.get("rangeGaspBehavior").is_some_and(|b| bits(b, |b| (0..4).contains(&b)))
        })
    });
    let sizes: Vec<f64> = items(v).unwrap_or_default().iter().filter_map(|r| r.as_dict()?.get("rangeMaxPPEM").and_then(num)).collect();
    ranges && sizes.is_sorted()
}

fn name_records(v: &Value) -> bool {
    use Entry::{Text, Whole};
    let keys =
        [("nameID", Whole, true), ("platformID", Whole, true), ("encodingID", Whole, true), ("languageID", Whole, true), ("string", Text, true)];
    all(v, |r| dict(r, &keys).is_some())
}

/// A list of an even count of numbers, at most `most`.
fn zones(v: &Value, most: usize) -> bool {
    all(v, |n| num(n).is_some()) && items(v).is_some_and(|i| i.len() <= most && i.len().is_multiple_of(2))
}

/// Whether `fontinfo.plist` of a UFO of format `version` may hold `v` under `key`. A key the
/// format does not know may hold anything.
pub(crate) fn font_info(key: &str, v: &Value, version: u32) -> bool {
    let Some(kind) = kind_of(key) else { return true };
    let three = version >= 3;
    let count = |n: usize| items(v).is_some_and(|i| i.len() == n);
    match key {
        "unitsPerEm" => num(v).is_some_and(|f| f >= 0.0 || !three),
        "versionMinor" | "openTypeHeadLowestRecPPEM" | "openTypeOS2WinAscent" | "openTypeOS2WinDescent" if three => whole_from(v, 0.0),
        "openTypeOS2WeightClass" | "woffMajorVersion" | "woffMinorVersion" => whole_from(v, 0.0),
        "openTypeOS2WidthClass" => whole(v) && num(v).is_some_and(|f| (1.0..=9.0).contains(&f)),
        "postscriptWindowsCharacterSet" => whole(v) && num(v).is_some_and(|f| (1.0..=20.0).contains(&f)),
        "openTypeHeadCreated" => v.as_str().is_some_and(crate::fontinfo::is_ufo_date),
        "openTypeHeadFlags" => bits(v, |b| b < 15),
        "openTypeOS2Selection" => bits(v, |b| matches!(b, 1..=4 | 7..=9)),
        "openTypeOS2Type" => bits(v, |b| matches!(b, 0..=3 | 8 | 9)),
        "openTypeOS2UnicodeRanges" => bits(v, |_| true),
        "openTypeOS2CodePageRanges" => bits(v, |b| b < 64),
        "openTypeOS2Panose" => count(10) && all(v, |d| if three { whole_from(d, 0.0) } else { whole(d) }),
        "openTypeOS2FamilyClass" => {
            count(2) && bits(v, |b| b < 16) && items(v).and_then(|i| i.first()).and_then(num).is_some_and(|class| class <= 14.0)
        }
        "postscriptBlueValues" | "postscriptFamilyBlues" => zones(v, MAX_BLUES),
        "postscriptOtherBlues" | "postscriptFamilyOtherBlues" => zones(v, MAX_OTHER_BLUES),
        "postscriptStemSnapH" | "postscriptStemSnapV" => all(v, |n| num(n).is_some()) && items(v).is_some_and(|i| i.len() <= MAX_STEM_SNAPS),
        "openTypeGaspRangeRecords" => gasp(v),
        "openTypeNameRecords" => name_records(v),
        design::GUIDELINES => all(v, |g| design::guide_of(g).is_some()),
        _ => match kind {
            Kind::Str => v.as_str().is_some(),
            Kind::Int => num(v).is_some_and(|f| f.fract() == 0.0 || !three),
            Kind::Num => num(v).is_some(),
            Kind::Bool => v.as_bool().is_some(),
            Kind::IntList => all(v, whole),
            Kind::NumList => all(v, |n| num(n).is_some()),
            Kind::Any => woff(key, v),
        },
    }
}

/// The keys of `info` whose value a UFO of format `version` may not hold ([`font_info`]), in file
/// order. A key that repeats is judged by its first value, the one that is read.
pub(crate) fn bad_keys(info: &Dict, version: u32) -> Vec<String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut bad = Vec::new();
    for (k, v) in &info.entries {
        if seen.insert(k.as_str()) && !font_info(k.as_str(), v, version) {
            bad.push(k.as_str().to_string());
        }
    }
    bad
}
