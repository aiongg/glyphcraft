//! The spellings of a custom parameter (`customParameters.shortAndLongNames`): which names mean
//! one parameter when a font is compiled. Stored parameters keep the spelling they have.
//!
//! The name parameters (`description`, `openTypeNameDescription`…) are not here: they fill name
//! properties, by rules of their own.

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use glyphcraft_plist::Value;

use crate::{Param, Params};

/// The parameter whose `script: value` entries each stand beside the entry without a script.
pub const ITALIC_ANGLE: &str = "italicAngle";

/// The parameters with other spellings: (the catalogue's name, the others). The catalogue
/// (`glyphcraft_fontinfo::catalog`) lists the same spellings, which a test there checks.
pub const VALUE_PARAM_ALIASES: &[(&str, &[&str])] = &[
    ("blueFuzz", &["postscriptBlueFuzz"]),
    ("blueScale", &["postscriptBlueScale"]),
    ("blueShift", &["postscriptBlueShift"]),
    ("codePageRanges", &["openTypeOS2CodePageRanges"]),
    ("fsType", &["openTypeOS2Type"]),
    ("hheaAscender", &["openTypeHheaAscender"]),
    ("hheaDescender", &["openTypeHheaDescender"]),
    ("hheaLineGap", &["openTypeHheaLineGap"]),
    ("isFixedPitch", &["postscriptIsFixedPitch"]),
    ("panose", &["openTypeOS2Panose"]),
    ("strikeoutPosition", &["openTypeOS2StrikeoutPosition"]),
    ("strikeoutSize", &["openTypeOS2StrikeoutSize"]),
    ("subscriptXOffset", &["openTypeOS2SubscriptXOffset"]),
    ("subscriptXSize", &["openTypeOS2SubscriptXSize"]),
    ("subscriptYOffset", &["openTypeOS2SubscriptYOffset"]),
    ("subscriptYSize", &["openTypeOS2SubscriptYSize"]),
    ("superscriptXOffset", &["openTypeOS2SuperscriptXOffset"]),
    ("superscriptXSize", &["openTypeOS2SuperscriptXSize"]),
    ("superscriptYOffset", &["openTypeOS2SuperscriptYOffset"]),
    ("superscriptYSize", &["openTypeOS2SuperscriptYSize"]),
    ("typoAscender", &["openTypeOS2TypoAscender"]),
    ("typoDescender", &["openTypeOS2TypoDescender"]),
    ("typoLineGap", &["openTypeOS2TypoLineGap"]),
    ("underlinePosition", &["postscriptUnderlinePosition"]),
    ("underlineThickness", &["postscriptUnderlineThickness"]),
    ("unicodeRanges", &["openTypeOS2UnicodeRanges"]),
    ("vheaVertAscender", &["openTypeVheaVertTypoAscender", "vheaVertTypoAscender"]),
    ("vheaVertDescender", &["openTypeVheaVertTypoDescender", "vheaVertTypoDescender"]),
    ("vheaVertLineGap", &["openTypeVheaVertTypoLineGap", "vheaVertTypoLineGap"]),
    ("winAscent", &["openTypeOS2WinAscent"]),
    ("winDescent", &["openTypeOS2WinDescent"]),
];

/// The catalogue's spelling of a parameter name: curly quotes as straight ones, and another
/// spelling of [`VALUE_PARAM_ALIASES`] as the name it stands for.
pub fn catalogue_name(name: &str) -> Cow<'_, str> {
    let straight: Cow<'_, str> = if name.contains(['\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}']) {
        Cow::Owned(name.replace(['\u{2018}', '\u{2019}'], "'").replace(['\u{201c}', '\u{201d}'], "\""))
    } else {
        Cow::Borrowed(name)
    };
    match VALUE_PARAM_ALIASES.iter().find(|(_, others)| others.contains(&straight.as_ref())) {
        Some((main, _)) => Cow::Borrowed(*main),
        None => straight,
    }
}

/// The parameter that sets the monospaced flag and, in a source that is no UFO, gives every glyph
/// one advance.
pub const FIXED_PITCH: &str = "isFixedPitch";

/// A spelling with a meaning of its own: `isFixedPitch` also gives every glyph one advance, while
/// this one, which opening a compiled font writes, only sets the flag of `post` and `CFF `.
pub const FIXED_PITCH_FLAG: &str = "postscriptIsFixedPitch";

/// `params` with `isFixedPitch` spelled [`FIXED_PITCH_FLAG`], so that a source that is no UFO keeps
/// its advances; `None` when it has no `isFixedPitch`. Where both spellings are switched on the
/// first `isFixedPitch` stands, as in [`canonical_params`].
pub fn fixed_pitch_as_flag(params: &Params) -> Option<Params> {
    let short = |p: &Param| p.name == FIXED_PITCH;
    if !params.0.iter().any(short) {
        return None;
    }
    let on = params.0.iter().any(|p| !p.disabled && short(p));
    let kept = params.0.iter().filter(|p| !(on && !p.disabled && p.name == FIXED_PITCH_FLAG));
    Some(Params(kept.map(|p| if short(p) { Param { name: FIXED_PITCH_FLAG.into(), ..p.clone() } } else { p.clone() }).collect()))
}

/// The master parameter that states the style bits of `fsSelection` as bit numbers, in place of the
/// ones the export takes from the style name and the italic angle. Only the font of the master
/// itself, or a variable font whose origin it is, has them: an instance has a style of its own.
pub const STYLE_FLAGS: &str = "Style Flags";

/// `params` with each enabled parameter under its catalogue name, but for [`FIXED_PITCH_FLAG`],
/// which keeps its spelling. Where one list has a parameter under the catalogue's name and under
/// another spelling, the catalogue's (the short name) wins, as in glyphsLib; of two other
/// spellings, the first does.
pub fn canonical_params(params: &Params) -> Params {
    let stated: HashSet<&str> = params.0.iter().filter(|p| !p.disabled).map(|p| p.name.as_str()).collect();
    let mut renamed: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(params.0.len());
    for p in &params.0 {
        let name = catalogue_name(&p.name);
        if p.disabled || name == p.name {
            out.push(p.clone());
        } else if !stated.contains(name.as_ref()) && renamed.insert(name.to_string()) {
            let name = if p.name == FIXED_PITCH_FLAG { p.name.clone() } else { name.into_owned() };
            out.push(Param { name, ..p.clone() });
        }
    }
    Params(out)
}

/// The script of a `script: value` text, in lower case.
fn script_of(v: &Value) -> Option<String> {
    v.as_str()?.split_once(':').map(|(script, _)| script.trim().to_lowercase())
}

/// What two parameters are compared by: the catalogue's name and, for [`ITALIC_ANGLE`], the script.
pub type ParamKey<'a> = (Cow<'a, str>, Option<String>);

/// The [`ParamKey`] of `p`. A parameter of a more specific level takes the place of those with
/// its key.
pub fn key(p: &Param) -> ParamKey<'_> {
    let name = catalogue_name(&p.name);
    let script = if name == ITALIC_ANGLE { script_of(&p.value) } else { None };
    (name, script)
}

/// Whether `own`, a parameter of a more specific level, takes the place of `other`: the same
/// name in any spelling and, for [`ITALIC_ANGLE`], the same script or both without one. To
/// compare whole lists, collect their [`key`]s: a list may hold a great many rows.
pub fn replaces(own: &Param, other: &Param) -> bool {
    key(own) == key(other)
}

/// The enabled parameters of `params` by catalogue name, each the one [`Params::get_spelled`]
/// finds: for looking up many names in one list.
pub fn by_name(params: &Params) -> HashMap<Cow<'_, str>, &Param> {
    let mut out: HashMap<Cow<'_, str>, &Param> = HashMap::new();
    for p in params.0.iter().filter(|p| !p.disabled) {
        let name = catalogue_name(&p.name);
        let own_spelling = name == p.name;
        match out.entry(name) {
            Entry::Vacant(e) => {
                e.insert(p);
            }
            Entry::Occupied(mut e) => {
                if own_spelling && *e.key() != e.get().name {
                    e.insert(p);
                }
            }
        }
    }
    out
}

impl Params {
    /// The value of the enabled parameter `name` (a catalogue name), else of the first enabled
    /// one under another spelling of it.
    pub fn get_spelled(&self, name: &str) -> Option<&Value> {
        self.get(name).or_else(|| {
            let (_, others) = VALUE_PARAM_ALIASES.iter().find(|(main, _)| *main == name)?;
            self.0.iter().find(|p| !p.disabled && others.contains(&p.name.as_str())).map(|p| &p.value)
        })
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_plist::Str;

    use super::*;

    fn text(name: &str, value: &str) -> Param {
        Param::new(name, Value::String(Str::from(value)))
    }

    fn pairs(params: &Params) -> Vec<(&str, &str)> {
        params.0.iter().map(|p| (p.name.as_str(), p.value.as_str().unwrap_or(""))).collect()
    }

    #[test]
    fn one_list_reads_every_spelling_as_the_catalogue_name() {
        let params = Params(vec![
            text("openTypeOS2TypoAscender", "1"),
            text("typoAscender", "2"),
            text("vheaVertTypoLineGap", "3"),
            text("openTypeVheaVertTypoLineGap", "4"),
            text("Don\u{2019}t use Production Names", "1"),
        ]);
        assert_eq!(pairs(&canonical_params(&params)), [("typoAscender", "2"), ("vheaVertLineGap", "3"), ("Don't use Production Names", "1")]);
        assert_eq!(params.get_spelled("vheaVertLineGap").and_then(Value::as_str), Some("3"));
        assert_eq!(params.get_spelled("typoAscender").and_then(Value::as_str), Some("2"));
        // A switched-off short name leaves the long one in force.
        let off = Params(vec![Param { disabled: true, ..text("typoAscender", "2") }, text("openTypeOS2TypoAscender", "1")]);
        assert_eq!(canonical_params(&off).get("typoAscender").and_then(Value::as_str), Some("1"));
        // The flag alone stays apart from the parameter that also sets the advances, which wins beside it.
        let flag = Params(vec![text("postscriptIsFixedPitch", "1")]);
        assert_eq!(pairs(&canonical_params(&flag)), [("postscriptIsFixedPitch", "1")]);
        let both = Params(vec![text("postscriptIsFixedPitch", "1"), text("isFixedPitch", "0")]);
        assert_eq!(pairs(&canonical_params(&both)), [("isFixedPitch", "0")]);
        assert!(replaces(&text("postscriptIsFixedPitch", "0"), &text("isFixedPitch", "1")));
        // As the flag alone: the value that was in force stays, and a switched-off one stays off.
        let as_flag =
            |list: &Params| fixed_pitch_as_flag(list).map(|p| pairs(&p).iter().map(|(n, v)| (n.to_string(), v.to_string())).collect::<Vec<_>>());
        let flags = |values: &[&str]| Some(values.iter().map(|v| ("postscriptIsFixedPitch".to_string(), v.to_string())).collect::<Vec<_>>());
        assert_eq!(as_flag(&flag), None);
        assert_eq!(as_flag(&both), flags(&["0"]));
        let short_off = Params(vec![Param { disabled: true, ..text("isFixedPitch", "0") }, text("postscriptIsFixedPitch", "1")]);
        assert_eq!(as_flag(&short_off), flags(&["0", "1"]));
        assert_eq!(fixed_pitch_as_flag(&short_off).unwrap().get(FIXED_PITCH_FLAG).and_then(Value::as_str), Some("1"));
        // The index answers as `get_spelled` does.
        for list in [&params, &off] {
            let index = by_name(list);
            for name in ["typoAscender", "vheaVertLineGap", "winAscent"] {
                assert_eq!(index.get(name).map(|p| &p.value), list.get_spelled(name), "{name}");
            }
        }
    }

    #[test]
    fn a_scripted_italic_angle_does_not_replace_the_plain_one() {
        let plain = text(ITALIC_ANGLE, "5");
        assert!(!replaces(&text(ITALIC_ANGLE, "cyrillic: 9"), &plain));
        assert!(replaces(&text(ITALIC_ANGLE, "7"), &plain));
        assert!(replaces(&text(ITALIC_ANGLE, "Cyrillic: 7"), &text(ITALIC_ANGLE, "cyrillic:9")));
        assert!(replaces(&text("openTypeOS2Type", ""), &text("fsType", "")));
    }
}
