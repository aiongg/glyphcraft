//! Other names for a copy of a font, so that it can be installed beside the font it is made of.

use std::sync::Arc;

use glyphcraft_model::plist::Value;
use glyphcraft_model::{Font, Params, Properties, PropertyValue};

/// The names that are a family name.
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
/// The PostScript names and file names.
const STEM_KEYS: [&str; 5] =
    ["postscriptFontName", "variablePostscriptFontName", "variationsPostScriptNamePrefix", "fileName", "Variable Font File Name"];
/// Names stated whole, which every copy would repeat: without them the compiler makes each from the names above.
const DERIVED_KEYS: [&str; 7] = [
    "uniqueID",
    "openTypeNameUniqueID",
    "postscriptFullName",
    "postscriptFullNames",
    "compatibleFullNames",
    "compatibleFullName",
    "openTypeNameCompatibleFullName",
];
/// The `name` IDs of those names, for `Name Table Entry` parameters.
const NAME_IDS: [&str; 8] = ["1", "3", "4", "6", "16", "18", "21", "25"];

/// `name` with `part` before its first `-`, where the style begins.
pub(super) fn in_stem(name: &str, part: &str) -> String {
    match name.split_once('-') {
        Some((family, style)) => format!("{family}{part}-{style}"),
        None => format!("{name}{part}"),
    }
}

/// Changes the parameters of `font` itself, of its masters and of its instances.
pub(super) fn each_params(font: &mut Font, mut change: impl FnMut(&mut Params)) {
    change(&mut Arc::make_mut(&mut font.info).params);
    Arc::make_mut(&mut font.masters).iter_mut().for_each(|master| change(&mut master.params));
    Arc::make_mut(&mut font.instances).iter_mut().for_each(|instance| change(&mut instance.params));
}

/// What a copy is called, each from the name of the font it is made of.
pub(super) struct Names<'a> {
    /// A family name.
    pub family: &'a dyn Fn(&str) -> String,
    /// A PostScript name or file name.
    pub stem: &'a dyn Fn(&str) -> String,
}

impl Names<'_> {
    /// Renames everything in `font` but its family name.
    pub(super) fn give(&self, font: &mut Font) {
        self.properties(&mut Arc::make_mut(&mut font.info).properties);
        Arc::make_mut(&mut font.instances).iter_mut().for_each(|instance| self.properties(&mut instance.properties));
        each_params(font, |params| self.params(params));
    }

    fn renamed(&self, key: &str, value: &str) -> Option<String> {
        if value.is_empty() {
            None
        } else if FAMILY_KEYS.contains(&key) {
            Some((self.family)(value))
        } else if STEM_KEYS.contains(&key) {
            Some((self.stem)(value))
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

    fn params(&self, params: &mut Params) {
        params.0.retain(|p| {
            let entry = p.name == "Name Table Entry"
                && p.value.as_str().is_some_and(|text| text.split([' ', ';']).next().is_some_and(|id| NAME_IDS.contains(&id)));
            !(entry || DERIVED_KEYS.contains(&p.name.as_str()))
        });
        for param in &mut params.0 {
            if let Some(new) = param.value.as_str().and_then(|value| self.renamed(&param.name, value)) {
                param.value = Value::String(new.into());
            }
        }
    }
}
