//! One font for each palette (`eachPalette`): copies of a font that hold the colors of one palette and carry its name, so that
//! all of them can be installed beside the font with every palette.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_color::export::{COLOR_PALETTE_FOR_CPAL, COLOR_PALETTE_FOR_SVG};
use glyphcraft_color::palette::{self, COLOR_PALETTES_PARAM};
use glyphcraft_model::plist::Value;
use glyphcraft_model::{Font, Params as Parameters, Properties, PropertyValue};

use crate::Result;
use crate::params::Params;

/// The longest part a palette's name adds to the family name, in characters.
const MAX_SUFFIX_CHARS: usize = 31;

/// The names that are a family name and get the palette's name after it.
const FAMILY_KEYS: [&str; 9] = [
    "familyNames",
    "preferredFamilyNames",
    "preferredFamilyName",
    "openTypeNamePreferredFamilyName",
    "styleMapFamilyNames",
    "styleMapFamilyName",
    "WWSFamilyName",
    "openTypeNameWWSFamilyName",
    "Variable Font Family Name",
];
/// The PostScript names and file names, which get it before their style part.
const STEM_KEYS: [&str; 5] =
    ["postscriptFontName", "variablePostscriptFontName", "variationsPostScriptNamePrefix", "fileName", "Variable Font File Name"];
/// Names stated whole, which every palette would repeat: without them the compiler makes each from the names above.
const DERIVED_KEYS: [&str; 8] = [
    "uniqueID",
    "openTypeNameUniqueID",
    "postscriptFullName",
    "postscriptFullNames",
    "compatibleFullNames",
    "compatibleFullName",
    "openTypeNameCompatibleFullName",
    COLOR_PALETTE_FOR_CPAL,
];
/// The `name` IDs of those names, for `Name Table Entry` parameters.
const NAME_IDS: [&str; 8] = ["1", "3", "4", "6", "16", "18", "21", "25"];

/// The fonts `eachPalette` asks for besides the one with every palette; none when it is off, or the export has no color.
pub(super) fn asked(p: &Params<'_>, font: &Font, title: &str, warnings: &mut Vec<String>) -> Result<Vec<Variant>> {
    if !p.bool_or("eachPalette", false)? || !p.bool_or("color", true)? || !glyphcraft_color::export::has_color_layers(font) {
        return Ok(Vec::new());
    }
    Ok(variants(font, title, warnings))
}

/// How many palettes `font` has: the most any of the font and its masters states.
pub(super) fn count(font: &Font) -> usize {
    let masters = font.masters.iter().map(|m| Some(m.id.as_str()));
    std::iter::once(None).chain(masters).filter_map(|m| palette::read(font, m).ok()).map(|p| p.palettes().len()).max().unwrap_or(0)
}

/// What a PostScript name keeps of `name`, without case.
fn key(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_graphic() && !"[](){}<>/%".contains(*c)).map(|c| c.to_ascii_lowercase()).collect()
}

/// The name each palette adds to the family name: its own, else `Palette N` by its place. One that leaves the PostScript name
/// or the file name as another's also gets its place.
fn suffixes(font: &Font, count: usize) -> Vec<String> {
    let default = font.default_master().ok().map(|m| m.id.clone());
    let info = |master: Option<&str>| palette::stored(font, master).ok().flatten().map(palette::palette_info).unwrap_or_default();
    let (own, master) = (info(None), info(default.as_deref()));
    let mut taken = HashSet::new();
    (0..count)
        .map(|at| {
            let place = at.saturating_add(1);
            let stated = own.get(at).and_then(|i| i.name.as_deref()).or_else(|| master.get(at).and_then(|i| i.name.as_deref()));
            let stated: String = stated.unwrap_or_default().chars().filter(|c| !c.is_control()).take(MAX_SUFFIX_CHARS).collect();
            let base = if stated.trim().is_empty() { format!("Palette {place}") } else { stated.trim().to_owned() };
            let mut name = base.clone();
            let mut next = place;
            while key(&name).is_empty() || !taken.insert(key(&name)) {
                name = format!("{base} {next}");
                next = next.saturating_add(1);
            }
            name
        })
        .collect()
}

/// `name` with `part` before its first `-`, where the style begins.
fn in_stem(name: &str, part: &str) -> String {
    match name.split_once('-') {
        Some((family, style)) => format!("{family}{part}-{style}"),
        None => format!("{name}{part}"),
    }
}

/// The names of a palette's font: `family` follows family names, `stem` goes into PostScript and file names.
struct Suffix {
    family: String,
    stem: String,
}

impl Suffix {
    fn renamed(&self, key: &str, value: &str) -> Option<String> {
        if value.is_empty() {
            None
        } else if FAMILY_KEYS.contains(&key) {
            Some(format!("{value} {}", self.family))
        } else if STEM_KEYS.contains(&key) {
            Some(in_stem(value, &self.stem))
        } else {
            None
        }
    }

    fn properties(&self, properties: &mut Properties) {
        properties.0.retain(|p| !DERIVED_KEYS.contains(&p.key.as_str()));
        for property in &mut properties.0 {
            let key = property.key.as_str();
            let values: Vec<&mut String> = match &mut property.value {
                PropertyValue::Single(value) => vec![value],
                PropertyValue::Localized(list) => list.iter_mut().map(|one| &mut one.value).collect(),
            };
            for value in values {
                if let Some(new) = self.renamed(key, value) {
                    *value = new;
                }
            }
        }
    }

    fn params(&self, params: &mut Parameters) {
        params.0.retain(|p| {
            let entry = p.name == "Name Table Entry"
                && p.value.as_str().is_some_and(|text| text.split([' ', ';']).next().is_some_and(|id| NAME_IDS.contains(&id)));
            !(entry || DERIVED_KEYS.contains(&p.name.as_str()) || p.name == COLOR_PALETTE_FOR_SVG)
        });
        for param in &mut params.0 {
            if let Some(new) = param.value.as_str().and_then(|value| self.renamed(&param.name, value)) {
                param.value = Value::String(new.into());
            }
        }
    }
}

/// Leaves of a `Color Palettes` parameter only palette `at`, or palette 0 where it has none of that place.
fn keep_palette(params: &mut Parameters, at: usize) -> bool {
    let mut missing = false;
    for param in params.0.iter_mut().filter(|p| p.name == COLOR_PALETTES_PARAM) {
        let list = match &mut param.value {
            Value::Array(a) => Some(&mut a.items),
            Value::Dict(d) => d.entries.iter_mut().find(|(k, _)| k.as_str() == "palettes").and_then(|(_, v)| match v {
                Value::Array(a) => Some(&mut a.items),
                _ => None,
            }),
            _ => None,
        };
        if let Some(list) = list
            && !list.is_empty()
        {
            missing |= at >= list.len();
            let one = list.get(at).or_else(|| list.first()).cloned();
            *list = one.into_iter().collect();
        }
    }
    missing
}

/// One font of one palette.
pub(super) struct Variant {
    /// The palette's name, as the family name has it.
    pub palette: String,
    pub font: Font,
}

/// The font of each palette of `font`, none when it has fewer than two. `title` stands for a family without a name. A master
/// that lacks a palette gives its first, as the export of every palette does, with a warning.
pub(super) fn variants(font: &Font, title: &str, warnings: &mut Vec<String>) -> Vec<Variant> {
    let count = count(font);
    if count < 2 {
        return Vec::new();
    }
    let family = if font.family_name.trim().is_empty() { title } else { font.family_name.as_str() };
    suffixes(font, count)
        .into_iter()
        .enumerate()
        .map(|(at, name)| {
            let suffix = Suffix { stem: name.chars().filter(|c| c.is_ascii_alphanumeric()).collect(), family: name };
            let mut out = font.clone();
            out.family_name = format!("{family} {}", suffix.family);
            let info = Arc::make_mut(&mut out.info);
            suffix.properties(&mut info.properties);
            suffix.params(&mut info.params);
            let mut missing = keep_palette(&mut info.params, at);
            for master in Arc::make_mut(&mut out.masters) {
                suffix.params(&mut master.params);
                missing |= keep_palette(&mut master.params, at);
            }
            for instance in Arc::make_mut(&mut out.instances) {
                suffix.properties(&mut instance.properties);
                suffix.params(&mut instance.params);
            }
            if missing {
                warnings.push(format!("a master has no palette {}, so {} has that master's first palette", at.saturating_add(1), suffix.family));
            }
            Variant { palette: suffix.family, font: out }
        })
        .collect()
}
