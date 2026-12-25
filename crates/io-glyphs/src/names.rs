//! The name of the font's family and those of its instances, in every format version. This module alone says where a
//! version has such a name and which of two is the name.
//!
//! A document has two places for each: a field ([`Font::family_name`], [`Instance::name`]) and a property (`familyNames`,
//! `styleNames`), which can have other languages beside its default value. An export takes the default value where the
//! property states one ([`default_text`]), else the field. An empty value states nothing.
//!
//! | Version | Family | Instance |
//! |---|---|---|
//! | 2 | the field | the field; the property is kept for this app alone |
//! | 3 | the field and the property | the field and the property |
//! | 4 | the property | the property |
//!
//! Where a version has one place, the document has one name, and the field is it:
//!
//! - Read from version 4, the field has the default value, else that of the first other language ([`Name::in_property`]).
//! - Written in version 4, the property has the field ([`Name::written`]), whoever set it.
//! - From version 3 to 2 or 4, the field takes the name an export takes. From 4 to an older version the default value, where
//!   one is stated, takes the field ([`convert`]). A line names the name that goes, and one that came from another language.
//!
//! For every other name of the font information version 2 has one place too ([`one_text`]).

use std::sync::Arc;

use glyphcraft_model::master_lists::{FAMILY_NAMES, default_at, default_text, other_languages};
use glyphcraft_model::{DEFAULT_LANGUAGE, Extra, Family, Font, Instance, Localized, Properties, Property, PropertyValue};

use crate::usable_name;

const STYLE_NAMES: &str = "styleNames";

/// A name with two places.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Name {
    Family,
    Style,
}

impl Name {
    fn key(self) -> &'static str {
        match self {
            Name::Family => FAMILY_NAMES,
            Name::Style => STYLE_NAMES,
        }
    }

    /// Whether the field can hold `text`: the model refuses some family names.
    fn says(self, text: &str) -> bool {
        match self {
            Name::Family => usable_name(text),
            Name::Style => !text.is_empty(),
        }
    }

    /// The default value of the property, which an export takes before the field.
    pub(crate) fn stated(self, properties: &Properties) -> Option<&str> {
        properties.get(self.key()).and_then(default_text).filter(|text| self.says(text))
    }

    /// The name of a version 4 file.
    pub(crate) fn in_property(self, properties: &Properties) -> Option<&str> {
        let other = || other_languages(properties.get(self.key())?).map(|l| l.value.as_str()).find(|text| self.says(text));
        self.stated(properties).or_else(other)
    }

    /// The properties of a version 4 file of a document whose field is `field`.
    pub(crate) fn written(self, properties: &Properties, field: &str) -> Properties {
        if field.is_empty() || self.in_property(properties) == Some(field) { properties.clone() } else { self.with_default(properties, field) }
    }

    /// `properties` with `text` as the default value. Other languages stay, and so do the places of all properties; a new one goes
    /// first for the family, as the reference app has it, else where its key belongs.
    fn with_default(self, properties: &Properties, text: &str) -> Properties {
        let mut out = properties.clone();
        let value = || Localized { language: DEFAULT_LANGUAGE.into(), value: text.into(), extra: Extra::new() };
        match out.0.iter_mut().find(|p| p.key == self.key()).map(|p| &mut p.value) {
            Some(PropertyValue::Single(old)) => *old = text.into(),
            Some(PropertyValue::Localized(values)) => match default_at(values).and_then(|at| values.get_mut(at)) {
                Some(l) => l.value = text.into(),
                None => values.insert(0, value()),
            },
            None => {
                let after = |p: &Property| p.key.to_lowercase() > self.key().to_lowercase();
                let at = if self == Name::Family { 0 } else { out.0.iter().position(after).unwrap_or(out.0.len()) };
                let property = Property { key: self.key().into(), value: PropertyValue::Localized(vec![value()]), extra: Extra::new() };
                out.0.insert(at, property);
            }
        }
        out
    }

    /// What going from version `from` to another one, `to`, changes of a name.
    fn change(self, field: &str, properties: &Properties, from: u32, to: u32) -> Change {
        let mut change = Change::default();
        let raw = properties.get(self.key()).and_then(default_text);
        if from >= 4 {
            // The document has one name. A default value that says another is not it.
            if let Some(gone) = raw.filter(|text| !field.is_empty() && *text != field) {
                change.properties = Some(self.with_default(properties, field));
                change.value_gone = Some(gone.to_string());
            }
            return change;
        }
        if to == 3 {
            return change;
        }
        if let Some(stated) = self.stated(properties) {
            if stated != field {
                change.field = Some(stated.to_string());
                change.field_gone = !field.is_empty();
            }
        } else if to >= 4 {
            if field.is_empty() {
                change.field = self.in_property(properties).map(str::to_string);
                change.from_other_language = change.field.is_some();
            } else {
                // One the field cannot hold, which the file has no other place for.
                change.value_gone = raw.map(str::to_string);
            }
        }
        change
    }
}

/// What [`Name::change`] found.
#[derive(Default)]
struct Change {
    field: Option<String>,
    properties: Option<Properties>,
    /// The field had another name, which is lost.
    field_gone: bool,
    /// The default value the field replaces.
    value_gone: Option<String>,
    from_other_language: bool,
}

impl Change {
    /// The line for it. `whose` is empty for the family, else says which instance.
    fn line(&self, name: Name, whose: &str, field: &str, to: u32) -> Option<String> {
        let key = name.key();
        let what = if name == Name::Family { "the family name" } else { "the name" };
        if let Some(gone) = self.value_gone.as_deref().filter(|gone| !gone.trim().is_empty()) {
            return Some(format!("{whose}the {key} field `{gone}`, which {what} `{field}` replaces"));
        }
        let new = self.field.as_deref()?;
        if self.field_gone {
            return Some(format!("{whose}{what} `{field}`, which the {key} field replaces with `{new}`"));
        }
        let empty = || format!("{whose}{what} was empty and is `{new}` in the version {to} file, from the {key} field in another language");
        self.from_other_language.then(empty)
    }
}

/// Takes the names of a document from version `from` to version `to`, another one. Returns a line for each name that is lost or
/// new.
pub(crate) fn convert(font: &mut Font, from: u32, to: u32) -> Vec<String> {
    let mut out = Vec::new();
    let family = Name::Family.change(&font.family_name, &font.info.properties, from, to);
    out.extend(family.line(Name::Family, "", &font.family_name, to));
    if let Some(properties) = family.properties {
        Arc::make_mut(&mut font.info).properties = properties;
    }
    if let Some(field) = family.field {
        font.family_name = field;
    }
    for at in 0..font.instances.len() {
        let Some(i) = font.instances.get(at) else { continue };
        let whose = format!("instance `{}`: ", if i.name.is_empty() { format!("#{}", at.saturating_add(1)) } else { i.name.clone() });
        let kept = kept_key(i).filter(|_| from >= 4).map(str::to_string);
        if let Some(gone) = kept.as_deref().filter(|gone| !gone.trim().is_empty() && *gone != i.name) {
            out.push(format!("{whose}another name the version {from} file had for it, `{gone}`"));
        }
        let style = Name::Style.change(&i.name, &i.properties, from, to);
        out.extend(style.line(Name::Style, &whose, &i.name, to));
        if kept.is_none() && style.field.is_none() && style.properties.is_none() {
            continue;
        }
        let Some(i) = Arc::make_mut(&mut font.instances).get_mut(at) else { continue };
        if kept.is_some() {
            i.extra.remove(Family::Glyphs, KEY);
        }
        if let Some(properties) = style.properties {
            i.properties = properties;
        }
        if let Some(field) = style.field {
            i.name = field;
        }
    }
    out
}

// ── an instance of version 4 ───────────────────────────────────────────────────────────────────

/// The key of an instance's name before version 4. A version 4 file that has it all the same keeps it as it is.
const KEY: &str = "name";

fn kept_key(i: &Instance) -> Option<&str> {
    i.extra.get(Family::Glyphs, KEY)?.as_str()
}

/// Gives an instance of a version 4 file, read with `key` as the text of its `name` key, its name. The property says it, or
/// the key where the property has no default value. The value [`Name::written`] puts back is taken out of the property, so that a
/// new name is the only one.
pub(crate) fn read_v4_style(i: &mut Instance, key: Option<&glyphcraft_plist::Value>) {
    let kept = key.is_some();
    if let Some(key) = key {
        i.extra.push(Family::Glyphs, KEY, key.clone());
    }
    let by_key = !i.name.is_empty() && Name::Style.stated(&i.properties).is_none();
    let Some(name) = Name::Style.in_property(&i.properties).filter(|_| !by_key).map(str::to_string) else { return };
    if !kept {
        let mut rest = i.properties.clone();
        if let Some(PropertyValue::Localized(values)) = rest.0.iter_mut().find(|p| p.key == STYLE_NAMES).map(|p| &mut p.value) {
            values.retain(|l| l.language != DEFAULT_LANGUAGE);
        }
        rest.0.retain(|p| p.key != STYLE_NAMES || !matches!(&p.value, PropertyValue::Localized(values) if values.is_empty()));
        if Name::Style.written(&rest, &name) == i.properties {
            i.properties = rest;
        }
    }
    i.name = name;
}

/// The properties of an instance of a version 4 file. A name its kept `name` key says is not said again.
pub(crate) fn v4_style(i: &Instance) -> Properties {
    let by_key = kept_key(i) == Some(i.name.as_str()) && Name::Style.stated(&i.properties).is_none();
    if by_key { i.properties.clone() } else { Name::Style.written(&i.properties, &i.name) }
}

// ── one place for a name of any kind ───────────────────────────────────────────────────────────

/// The value of a name for a place without languages: the default one, else the first that says something.
pub(crate) fn one_value(values: &[Localized]) -> Option<&Localized> {
    let default = default_at(values).and_then(|at| values.get(at)).filter(|l| !l.value.is_empty());
    default.or_else(|| values.iter().find(|l| !l.value.is_empty())).or_else(|| values.first())
}

/// The text of [`one_value`].
pub(crate) fn one_text(p: &Property) -> Option<&str> {
    match &p.value {
        PropertyValue::Single(text) => Some(text),
        PropertyValue::Localized(values) => one_value(values).map(|l| l.value.as_str()),
    }
}

/// How many values of a name a place without languages has no room for, or states for all languages where they are for one.
pub(crate) fn other_values(p: &Property) -> usize {
    match &p.value {
        PropertyValue::Single(_) => 0,
        PropertyValue::Localized(values) => {
            let stated = values.iter().filter(|l| !l.value.is_empty()).count();
            stated.saturating_sub(usize::from(default_text(p).is_some()))
        }
    }
}
