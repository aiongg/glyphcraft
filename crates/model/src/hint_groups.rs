//! Hint values by script: the glyphs of a font in groups (Han, Kana, Hangul, Latin, Other), each with alignment zones and
//! stems of its own. The font's user data says that it has them; values somebody edited are in the user data of a master, and a
//! group without any takes those measured on its glyphs.

use glyphcraft_plist::{Array, Dict, Number, Str, Value};

use crate::{AlignmentZone, Font, Master, UserData};

/// In the font's user data: the hint values are by script.
pub const BY_SCRIPT_KEY: &str = "com.glyphcraft.hintValuesByScript";
/// In a master's user data: the edited values, a dictionary for each group.
pub const GROUP_VALUES_KEY: &str = "com.glyphcraft.scriptHintValues";
const ZONES: &str = "zones";
const STEMS_H: &str = "horizontalStems";
const STEMS_V: &str = "verticalStems";
/// Most zones, and most stems of a direction, that are read.
pub const MAX_VALUES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScriptGroup {
    Han,
    Kana,
    Hangul,
    Latin,
    Other,
}

impl ScriptGroup {
    pub const ALL: [ScriptGroup; 5] = [Self::Han, Self::Kana, Self::Hangul, Self::Latin, Self::Other];

    /// The name in a file, in a sub-font's name and in the window.
    pub fn name(self) -> &'static str {
        match self {
            Self::Han => "Han",
            Self::Kana => "Kana",
            Self::Hangul => "Hangul",
            Self::Latin => "Latin",
            Self::Other => "Other",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|group| group.name() == name)
    }

    /// Glyphs drawn in a square, for which a rasteriser has rules of its own (the Private DICT's `LanguageGroup` 1).
    pub fn is_square(self) -> bool {
        matches!(self, Self::Han | Self::Kana | Self::Hangul)
    }

    /// The group of a character. Figures, punctuation and signs of the Latin blocks go with the letters they are drawn with.
    pub fn of_code(code: u32) -> Self {
        match code {
            0x20..=0x24F | 0x1E00..=0x1EFF | 0x2000..=0x214F | 0x2C60..=0x2C7F | 0xA720..=0xA7FF | 0xFB00..=0xFB06 => Self::Latin,
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF65..=0xFF9F | 0x1AFF0..=0x1B16F => Self::Kana,
            0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF | 0xFFA0..=0xFFDC => Self::Hangul,
            0x2E80..=0x2FDF | 0x3005 | 0x3007 | 0x3021..=0x3029 | 0x3038..=0x303B => Self::Han,
            // Bopomofo is drawn in the square of the characters whose sound it gives.
            0x3100..=0x312F | 0x31A0..=0x31BF => Self::Han,
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF => Self::Han,
            _ => Self::Other,
        }
    }

    /// The group of a script of the glyph data, for a glyph without a character.
    pub fn of_script(script: &str) -> Self {
        match script.to_lowercase().as_str() {
            "han" | "bopomofo" => Self::Han,
            "kana" | "hiragana" | "katakana" => Self::Kana,
            "hangul" => Self::Hangul,
            "latin" => Self::Latin,
            _ => Self::Other,
        }
    }
}

/// The zones and stems of a group.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupValues {
    pub zones: Vec<AlignmentZone>,
    /// Widths of horizontal stems, the usual one first.
    pub stems_h: Vec<f64>,
    pub stems_v: Vec<f64>,
}

/// Whether `font` has hint values by script.
pub fn by_script(font: &Font) -> bool {
    font.info.user_data.get(BY_SCRIPT_KEY).is_some_and(|v| matches!(v, Value::Number(n) if n.value().as_f64() == 1.0))
}

pub fn set_by_script(data: &mut UserData, on: bool) {
    if on {
        data.0.insert(BY_SCRIPT_KEY, Value::Number(Number::int(1)));
    } else {
        remove(&mut data.0, BY_SCRIPT_KEY);
    }
}

fn remove(dict: &mut Dict, key: &str) {
    if let Some(at) = dict.entries.iter().position(|(k, _)| k.as_str() == key) {
        dict.remove_at(at);
    }
}

fn read_numbers(dict: &Dict, key: &str, most: usize) -> Vec<f64> {
    let items = dict.get(key).and_then(Value::as_array).map(|a| a.items.as_slice()).unwrap_or_default();
    let number = |v: &Value| match v {
        Value::Number(n) => Some(n.value().as_f64()).filter(|v| v.is_finite()),
        Value::String(s) => s.as_str().trim().parse().ok().filter(|v: &f64| v.is_finite()),
        _ => None,
    };
    items.iter().take(most).map_while(number).collect()
}

/// The values somebody gave `group` in `master`.
pub fn edited(master: &Master, group: ScriptGroup) -> Option<GroupValues> {
    let dict = master.user_data.get(GROUP_VALUES_KEY)?.as_dict()?.get(group.name())?.as_dict()?;
    let zones = read_numbers(dict, ZONES, MAX_VALUES * 2);
    Some(GroupValues {
        zones: zones.as_chunks::<2>().0.iter().map(|[pos, size]| AlignmentZone { pos: *pos, size: *size }).collect(),
        stems_h: read_numbers(dict, STEMS_H, MAX_VALUES),
        stems_v: read_numbers(dict, STEMS_V, MAX_VALUES),
    })
}

/// Gives `group` values of its own in a master, or takes them away.
pub fn set_edited(data: &mut UserData, group: ScriptGroup, values: Option<&GroupValues>) {
    let mut groups = data.get(GROUP_VALUES_KEY).and_then(Value::as_dict).cloned().unwrap_or_default();
    match values {
        Some(values) => {
            let list = |numbers: &mut dyn Iterator<Item = f64>| {
                let number = |v: f64| if v.fract() == 0.0 && v.abs() < 1e9 { Some(Number::int(v as i64)) } else { Number::float(v) };
                Value::Array(Array { items: numbers.filter_map(number).map(Value::Number).collect(), ..Default::default() })
            };
            let mut dict = Dict::new();
            dict.insert(ZONES, list(&mut values.zones.iter().flat_map(|zone| [zone.pos, zone.size])));
            dict.insert(STEMS_H, list(&mut values.stems_h.iter().copied()));
            dict.insert(STEMS_V, list(&mut values.stems_v.iter().copied()));
            groups.insert(Str::new(group.name()), Value::Dict(dict));
        }
        None => remove(&mut groups, group.name()),
    }
    if groups.is_empty() {
        remove(&mut data.0, GROUP_VALUES_KEY);
    } else {
        data.0.insert(GROUP_VALUES_KEY, Value::Dict(groups));
    }
}

/// The edited values of `group` at a place between masters: each number the sum of the masters' by weight (`x` for what is
/// measured across, `y` for what is measured up). `None` where a master has none, or another count of them.
pub fn between(masters: &[(&Master, f64, f64)], group: ScriptGroup) -> Option<GroupValues> {
    let all: Vec<(GroupValues, f64, f64)> =
        masters.iter().map(|(master, x, y)| edited(master, group).map(|values| (values, *x, *y))).collect::<Option<_>>()?;
    let (first, _, _) = all.first()?;
    let same = |values: &GroupValues| {
        (values.zones.len(), values.stems_h.len(), values.stems_v.len()) == (first.zones.len(), first.stems_h.len(), first.stems_v.len())
    };
    if !all.iter().all(|(values, _, _)| same(values)) {
        return None;
    }
    let sum = |of: &dyn Fn(&GroupValues) -> Option<f64>, across: bool| -> f64 {
        all.iter().map(|(values, x, y)| of(values).unwrap_or_default() * if across { *x } else { *y }).sum()
    };
    Some(GroupValues {
        zones: (0..first.zones.len())
            .map(|at| AlignmentZone { pos: sum(&|v| v.zones.get(at).map(|z| z.pos), false), size: sum(&|v| v.zones.get(at).map(|z| z.size), false) })
            .collect(),
        stems_h: (0..first.stems_h.len()).map(|at| sum(&|v| v.stems_h.get(at).copied(), false)).collect(),
        stems_v: (0..first.stems_v.len()).map(|at| sum(&|v| v.stems_v.get(at).copied(), true)).collect(),
    })
}
