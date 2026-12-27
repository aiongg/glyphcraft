//! Which editor a Font Info row takes: a check box, a number or text field, a menu of the
//! parameter's values, one text per language, a dialog of its own. The kinds follow the catalogue's
//! value kinds ([`crate::catalog::ParamKind`]) and the parameter rows' `values`; the font adds the
//! choices that name its own axes and masters.
//!
//! The window draws one editor per kind; headless callers read the kind to know what a value may
//! be and which values a menu offers (`font.info.rows`).
//!
//! Rows: `font.info.rows` (H3.q.6).

use glyphcraft_model::plist::Value;
use glyphcraft_model::{Font, StyleClass};

use crate::catalog::{self, Names, ParamKind};
use crate::names;
use crate::target::Scope;
use crate::value as fv;

/// Most choices a menu lists (the font's axes or masters).
const MAX_CHOICES: usize = 256;

/// The kinds of editor a row takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorKind {
    Bool,
    Number,
    Text,
    /// A list, one item per line.
    Lines,
    /// One of the values in `choices`.
    Menu,
    /// Any of the values in `choices`.
    MultiMenu,
    /// A master of the font, by id.
    Master,
    /// An axis of the font, by tag.
    Axis,
    /// One field per dictionary entry.
    Dict,
    /// A parameter holding one text per language.
    Localized,
    /// A General field holding one text per language.
    Languages,
    /// A value edited in a dialog of its own (see [`EditorSpec::dialog`]).
    Dialog,
    /// Text of the form `name; feature code`.
    Code,
    /// A value no editor shows.
    Summary,
}

impl EditorKind {
    pub fn name(self) -> &'static str {
        match self {
            EditorKind::Bool => "bool",
            EditorKind::Number => "number",
            EditorKind::Text => "text",
            EditorKind::Lines => "lines",
            EditorKind::Menu => "menu",
            EditorKind::MultiMenu => "multiMenu",
            EditorKind::Master => "master",
            EditorKind::Axis => "axis",
            EditorKind::Dict => "dict",
            EditorKind::Localized => "localized",
            EditorKind::Languages => "languages",
            EditorKind::Dialog => "dialog",
            EditorKind::Code => "code",
            EditorKind::Summary => "summary",
        }
    }
}

/// An editor and what it offers.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorSpec {
    pub kind: EditorKind,
    /// The values a menu offers; empty for the other kinds.
    pub choices: Vec<String>,
    /// The dialog that edits the value (`os2Bits`, `panose`, `axisLocation`…), also beside a text
    /// editor that names glyphs.
    pub dialog: Option<&'static str>,
}

impl EditorSpec {
    fn of(kind: EditorKind) -> EditorSpec {
        EditorSpec { kind, choices: Vec::new(), dialog: None }
    }
}

/// The parameters whose value is a name, a semicolon and feature code.
pub const FEATURE_CODE_PARAMS: [&str; 6] = ["Add Class", "Add Prefix", "Add Feature", "Replace Class", "Replace Prefix", "Replace Feature"];

/// The standard weight classes the Exports tab's menu lists.
pub const WEIGHT_CLASSES: [u16; 9] = [100, 200, 300, 400, 500, 600, 700, 800, 900];
/// The standard width classes the Exports tab's menu lists.
pub const WIDTH_CLASSES: [u16; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 9];
/// The standard weight classes with their usual names.
pub const NAMED_WEIGHT_CLASSES: [(u16, &str); 9] = [
    (100, "Thin"),
    (200, "ExtraLight"),
    (300, "Light"),
    (400, "Regular"),
    (500, "Medium"),
    (600, "SemiBold"),
    (700, "Bold"),
    (800, "ExtraBold"),
    (900, "Black"),
];
/// The width classes with their usual names.
pub const NAMED_WIDTH_CLASSES: [(u16, &str); 9] = [
    (1, "Ultra Condensed"),
    (2, "Extra Condensed"),
    (3, "Condensed"),
    (4, "SemiCondensed"),
    (5, "Medium (normal)"),
    (6, "Semi Expanded"),
    (7, "Expanded"),
    (8, "Extra Expanded"),
    (9, "Ultra Expanded"),
];
/// Class names older sources store instead of numbers: letters and digits only, lower case.
const WEIGHT_NAMES: &[(&str, u16)] = &[
    ("thin", 100),
    ("hairline", 100),
    ("extralight", 200),
    ("ultralight", 200),
    ("light", 300),
    ("normal", 400),
    ("regular", 400),
    ("medium", 500),
    ("semibold", 600),
    ("demibold", 600),
    ("bold", 700),
    ("extrabold", 800),
    ("ultrabold", 800),
    ("black", 900),
    ("heavy", 900),
];
const WIDTH_NAMES: &[(&str, u16)] = &[
    ("ultracondensed", 1),
    ("extracondensed", 2),
    ("condensed", 3),
    ("semicondensed", 4),
    ("medium", 5),
    ("mediumnormal", 5),
    ("normal", 5),
    ("semiexpanded", 6),
    ("expanded", 7),
    ("extraexpanded", 8),
    ("ultraexpanded", 9),
];
/// The class an instance has when its source states none.
const DEFAULT_WEIGHT_CLASS: f64 = 400.0;
const DEFAULT_WIDTH_CLASS: f64 = 5.0;

/// A weight class as the field shows it: its number, a known name's number, or 400 when the source
/// states none. `None` for a name the table does not know.
pub fn weight_class(class: Option<&StyleClass>) -> Option<f64> {
    class_value(class, WEIGHT_NAMES, DEFAULT_WEIGHT_CLASS)
}

/// A width class as [`weight_class`] reads a weight; 5 when none is stated.
pub fn width_class(class: Option<&StyleClass>) -> Option<f64> {
    class_value(class, WIDTH_NAMES, DEFAULT_WIDTH_CLASS)
}

fn class_value(class: Option<&StyleClass>, names: &[(&str, u16)], default: f64) -> Option<f64> {
    match class {
        None => Some(default),
        Some(StyleClass::Number(n)) => n.is_finite().then_some(*n),
        Some(StyleClass::Name(name)) => {
            let key: String = name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
            names.iter().find(|(k, _)| *k == key).map(|(_, n)| f64::from(*n))
        }
    }
}

/// The dialog that edits the parameter `name` at `scope`, if its value has one.
pub fn param_dialog(name: &str, scope: Scope) -> Option<&'static str> {
    Some(match (name, scope) {
        ("fsType" | "codePageRanges" | "unicodeRanges", _) => "os2Bits",
        ("panose", _) => "panose",
        ("TTFStems", Scope::Master) => "ttfStems",
        ("TTFZones", Scope::Master | Scope::Font) => "ttfZones",
        ("Axis Location", Scope::Master | Scope::Instance) => "axisLocation",
        ("Virtual Master", Scope::Font) => "virtualMaster",
        ("Axis Mappings", Scope::Font | Scope::Instance) => "axisMappings",
        ("Color Palettes", Scope::Font) => "colorPalettes",
        ("Master Color" | "Master Color Dark", Scope::Master) => "masterColor",
        ("gasp Table" | "meta Table", _) => "records",
        _ => return None,
    })
}

/// The editor of the custom parameter `name` holding `value` at `scope` of `font`.
pub fn param_editor(font: &Font, scope: Scope, name: &str, value: &Value) -> EditorSpec {
    if let Some(dialog) = param_dialog(name, scope) {
        return EditorSpec { dialog: Some(dialog), ..EditorSpec::of(EditorKind::Dialog) };
    }
    if FEATURE_CODE_PARAMS.contains(&name) && text_of(value).is_some() {
        return EditorSpec::of(EditorKind::Code);
    }
    let spec = catalog::lookup(name);
    // A glyph list or a name table entry has a picker beside its text.
    let picker = match names::names_of(name) {
        Names::Glyph => Some("glyphs"),
        _ => (name == "Name Table Entry").then_some("records"),
    };
    match names::names_of(name) {
        Names::Axis => {
            let current = text_of(value).unwrap_or_default();
            let tags = font.axes.iter().map(|a| a.tag.clone()).chain([current]);
            return EditorSpec { choices: distinct(tags), ..EditorSpec::of(EditorKind::Axis) };
        }
        Names::Master if spec.is_some_and(|s| s.kind == ParamKind::List) => {
            let listed: Vec<String> = match value {
                Value::String(s) => s.as_str().split([',', '\n']).map(|n| n.trim().to_string()).collect(),
                other => fv::lines(other).map(|l| l.into_iter().map(|n| n.trim().to_string()).collect()).unwrap_or_default(),
            };
            if matches!(value, Value::String(_)) || fv::lines(value).is_some() {
                let names = font.masters.iter().map(|m| m.name.clone()).chain(listed);
                return EditorSpec { choices: distinct(names), ..EditorSpec::of(EditorKind::MultiMenu) };
            }
        }
        Names::Master => {
            let choices = font.masters.iter().take(MAX_CHOICES).map(|m| m.id.clone()).collect();
            return EditorSpec { choices, ..EditorSpec::of(EditorKind::Master) };
        }
        Names::Glyph | Names::Nothing => {}
    }
    let kind = spec.map_or_else(|| kind_of(value), |s| s.kind);
    let choices: Vec<String> = spec.map(|s| s.choices.iter().map(|c| (*c).to_string()).collect()).unwrap_or_default();
    let mut editor = match kind {
        ParamKind::Number | ParamKind::String if !choices.is_empty() => EditorSpec { choices, ..EditorSpec::of(EditorKind::Menu) },
        ParamKind::List if !choices.is_empty() => EditorSpec { choices, ..EditorSpec::of(EditorKind::MultiMenu) },
        ParamKind::Bool => EditorSpec::of(EditorKind::Bool),
        ParamKind::Number => EditorSpec::of(EditorKind::Number),
        ParamKind::String if text_of(value).is_some() => EditorSpec::of(EditorKind::Text),
        ParamKind::List if fv::lines(value).is_some() => EditorSpec::of(EditorKind::Lines),
        ParamKind::Dict if matches!(value, Value::Dict(_)) => EditorSpec::of(EditorKind::Dict),
        ParamKind::Localized if fv::localized(value).is_some() => EditorSpec::of(EditorKind::Localized),
        _ => EditorSpec::of(EditorKind::Summary),
    };
    editor.dialog = picker;
    editor
}

/// The editor of the General field `key` at `scope`. `number` says the stored value is a number
/// (a built-in field such as Units per Em).
pub fn field_editor(scope: Scope, key: &str, number: bool) -> EditorSpec {
    let spec = crate::fields::field(scope, key);
    match spec {
        Some(f) if f.localizable => EditorSpec::of(EditorKind::Languages),
        None if number => EditorSpec::of(EditorKind::Number),
        Some(f) if f.built_in && key == "weightClass" => {
            EditorSpec { choices: WEIGHT_CLASSES.iter().map(u16::to_string).collect(), ..EditorSpec::of(EditorKind::Menu) }
        }
        Some(f) if f.built_in && key == "widthClass" => {
            EditorSpec { choices: WIDTH_CLASSES.iter().map(u16::to_string).collect(), ..EditorSpec::of(EditorKind::Menu) }
        }
        Some(f) if f.built_in && number => EditorSpec::of(EditorKind::Number),
        _ => EditorSpec::of(EditorKind::Text),
    }
}

fn distinct(items: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items.take(MAX_CHOICES) {
        if !item.is_empty() && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.as_str().to_string()),
        Value::Number(_) => fv::number(value).map(|n| n.to_string()),
        Value::Bool(b) => Some(if *b { "1".into() } else { "0".into() }),
        _ => None,
    }
}

/// The kind of editor for a value of a parameter the catalogue does not know.
fn kind_of(value: &Value) -> ParamKind {
    match value {
        Value::Bool(_) => ParamKind::Bool,
        Value::Number(_) => ParamKind::Number,
        Value::Array(_) => ParamKind::List,
        Value::Dict(_) => ParamKind::Dict,
        _ => ParamKind::String,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_model::plist::Str;

    fn s(t: &str) -> Value {
        Value::String(Str::new(t))
    }

    #[test]
    fn kinds_follow_the_catalogue() {
        if catalog::all().is_empty() {
            return;
        }
        let font = Font::new("T");
        let kind = |name: &str, v: &Value| param_editor(&font, Scope::Font, name, v).kind;
        assert_eq!(kind("panose", &s("")), EditorKind::Dialog);
        assert_eq!(kind("Add Class", &s("x; @a = [a];")), EditorKind::Code);
        assert_eq!(kind("designers", &Value::Bool(true)), EditorKind::Summary);
        assert_eq!(kind("Some Unknown Parameter", &Value::Bool(true)), EditorKind::Bool);
    }

    #[test]
    fn classes_read_names_and_defaults() {
        assert_eq!(weight_class(None), Some(400.0));
        assert_eq!(weight_class(Some(&StyleClass::Name("Semi-Bold".into()))), Some(600.0));
        assert_eq!(width_class(Some(&StyleClass::Name("Wide".into()))), None);
    }
}
