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
//! Where a version has one place, the document has one name, and both places say it:
//!
//! - Read from version 4, the field has the default value, else that of the first other language ([`Name::in_property`]).
//! - When the document gets such a version, the field takes the default value, as an export does ([`set_format_version`]). A line
//!   names the name that goes, and one that came from another language. A name goes by the version the document has, as a mask
//!   does, and not by the one its kept values are in.
//! - A native file with two names when it is opened, an earlier version put back and a generated font get the names they have in
//!   a document of that version ([`names_in`]).
//! - An edit of one of the places is one of both ([`follow_names`]), and a field made empty leaves no default value.
//! - A document can still have two names: a UFO, which has places of its own in every version, one that took names from another
//!   font in a merge or from its file on disk, and one that Revert to Saved gave the names of its native file back. They become one when it is saved as a `.glyphs` file ([`join_names`]), with a line.
//! - Written in version 4, the property has the field ([`Name::written`]), whoever set it.
//!
//! For every other name of the font information version 2 has one place too ([`one_text`]).

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_model::master_lists::{FAMILY_NAMES, default_at, default_text, is_default, other_languages, remove_default};
use glyphcraft_model::{DEFAULT_LANGUAGE, Extra, Family, Font, Instance, Localized, Properties, Property, PropertyValue, is_ufo_family};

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

    /// Whether a document of format version `version` has one name, and not one in each place.
    fn is_one(self, version: u32) -> bool {
        version >= 4 || (version == 2 && self == Name::Family)
    }

    /// Whether the field can hold `text`: the model refuses some family names.
    fn says(self, text: &str) -> bool {
        match self {
            Name::Family => usable_name(text),
            Name::Style => !text.is_empty(),
        }
    }

    /// The default value of the property, also one the field cannot hold.
    fn default(self, properties: &Properties) -> Option<&str> {
        properties.get(self.key()).and_then(default_text)
    }

    /// The default value of the property, which an export takes before the field.
    pub(crate) fn stated(self, properties: &Properties) -> Option<&str> {
        self.default(properties).filter(|text| self.says(text))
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

    /// `properties` without a default value; other languages stay.
    fn without_default(self, properties: &Properties) -> Properties {
        let mut out = properties.clone();
        if let Some(p) = out.0.iter_mut().find(|p| p.key == self.key()) {
            remove_default(p);
        }
        out.0.retain(|p| p.key != self.key() || !matches!(&p.value, PropertyValue::Localized(values) if values.is_empty()));
        out
    }

    /// What the names of a document change when it gets format version `to`, or is saved in it.
    fn change(self, field: &str, properties: &Properties, to: u32) -> Change {
        let mut change = Change::default();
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
            } else if self.in_property(properties) != Some(field) {
                // One the field cannot hold, which the file has no other place for.
                change.value_gone = self.default(properties).map(str::to_string);
                change.properties = change.value_gone.is_some().then(|| self.with_default(properties, field));
            }
        }
        change
    }

    /// What an edit that left `field` and `properties` changes besides, so that both places say one name. A new field goes before
    /// a new default value, but for an empty one. `was` has the field and the properties before the edit.
    fn joined(self, was: (&str, &Properties), field: &str, properties: &Properties) -> Option<Joined> {
        let default = self.default(properties).filter(|default| *default != field)?;
        let (renamed, restated) = (field != was.0, self.default(was.1) != Some(default));
        if renamed && !(restated && field.is_empty()) {
            let properties = if field.is_empty() { self.without_default(properties) } else { self.with_default(properties, field) };
            return Some(Joined::Properties(properties));
        }
        (restated && self.says(default)).then(|| Joined::Field(default.to_string()))
    }

    /// Takes the texts in other languages that have the name `old` out of `before`, the properties before an edit, when the edit
    /// gave them another default value (`now`): what follows a new name leaves a text alone that was not there before.
    fn leave_languages(self, old: &str, before: &mut Properties, now: &Properties) {
        let old = old.trim();
        if old.is_empty() || self.default(now).is_none() || self.default(before) == self.default(now) {
            return;
        }
        let has_name = |l: &Localized| match self {
            Name::Family => l.value.starts_with(old),
            Name::Style => l.value.trim() == old,
        };
        if let Some(PropertyValue::Localized(values)) = before.0.iter_mut().find(|p| p.key == self.key()).map(|p| &mut p.value) {
            values.retain(|l| is_default(l) || !has_name(l));
        }
    }
}

/// What [`Name::joined`] found.
enum Joined {
    Field(String),
    Properties(Properties),
}

/// What [`Name::change`] found.
#[derive(Default)]
struct Change {
    field: Option<String>,
    /// The field had another name, which is lost.
    field_gone: bool,
    /// The default value the field replaces, and the properties with the field in its place.
    value_gone: Option<String>,
    properties: Option<Properties>,
    from_other_language: bool,
}

impl Change {
    /// The line for it. `whose` is empty for the family, else says which instance.
    fn line(&self, name: Name, whose: &str, field: &str, to: u32) -> Option<String> {
        let (what, label) = if name == Name::Family { ("the family name", "Family Names") } else { ("the name", "Style Names") };
        if let Some(gone) = self.value_gone.as_deref().filter(|gone| !gone.trim().is_empty()) {
            return Some(format!("{whose}{what} `{field}` replaces `{gone}` in {label}"));
        }
        let new = self.field.as_deref()?;
        if self.field_gone {
            return Some(format!("{whose}{what} `{field}` is replaced by `{new}` from {label}"));
        }
        let empty = || format!("{whose}{what} was empty and is `{new}` in version {to}, from another language in {label}");
        self.from_other_language.then(empty)
    }
}

/// Makes `to` the format version of a document, and its masks ([`crate::keep_mask_modes`]) and names what they are in that
/// version. The other values it keeps stay in the form they have until they are written ([`crate::convert`]). Two names where the
/// version has one place become one, also when the document had the version before ([`join_names`]). Returns a line for each name that
/// is lost or new.
pub fn set_format_version(font: &mut Font, to: u32) -> Vec<String> {
    let from = font.source.glyphs_version.unwrap_or(3);
    crate::keep_mask_modes(font, from, to);
    font.source.set_glyphs_version(to);
    texts(names_of_version(font, from, to))
}

/// Makes two names of the document one where its format version has one place, as an export names it. Returns a line for each name that
/// is lost or new. For a document that is saved as a `.glyphs` file, which a UFO is too then: elsewhere [`names_in`] leaves a UFO
/// its two places.
pub fn join_names(font: &mut Font) -> Vec<String> {
    let version = font.source.glyphs_version.unwrap_or(3);
    texts(names_of_version(font, version, version))
}

/// `font` with the names it has in `document`, before it becomes that document or its font: those of the format version `document` has.
/// For a font that is opened, `document` is the font itself. A UFO has places of its own, so what goes into one stays as it is.
/// Returns a line for each name that is lost or new by that; `font` keeps its own version.
pub fn names_in(font: &Font, document: &Font) -> (Font, Vec<NameLine>) {
    let mut out = font.clone();
    if is_ufo_family(document.source.format) {
        return (out, Vec::new());
    }
    let version = |font: &Font| font.source.glyphs_version.unwrap_or(3);
    let lines = names_of_version(&mut out, version(font), version(document));
    (out, lines)
}

/// What [`names_in`] says of a name that is lost or new.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameLine {
    /// The place of the instance it is about; `None` for the family.
    pub instance: Option<usize>,
    pub text: String,
}

fn texts(lines: Vec<NameLine>) -> Vec<String> {
    lines.into_iter().map(|line| line.text).collect()
}

/// Gives a font whose names are those of version `from` the ones it has in version `to`.
fn names_of_version(font: &mut Font, from: u32, to: u32) -> Vec<NameLine> {
    let change = |name: Name, field: &str, properties: &Properties| {
        if from != to || name.is_one(to) { name.change(field, properties, to) } else { Change::default() }
    };
    let mut out = Vec::new();
    let family = change(Name::Family, &font.family_name, &font.info.properties);
    out.extend(family.line(Name::Family, "", &font.family_name, to).map(|text| NameLine { instance: None, text }));
    if let Some(field) = family.field {
        font.family_name = field;
    }
    if let Some(properties) = family.properties {
        Arc::make_mut(&mut font.info).properties = properties;
    }
    for at in 0..font.instances.len() {
        let Some(i) = font.instances.get(at) else { continue };
        let whose = format!("instance `{}`: ", if i.name.is_empty() { format!("#{}", at.saturating_add(1)) } else { i.name.clone() });
        let kept = kept_key(i).filter(|_| to < 4).map(str::to_string);
        if let Some(gone) = kept.as_deref().filter(|gone| !gone.trim().is_empty() && *gone != i.name) {
            let text = format!("{whose}another name the version 4 file had for it, `{gone}`");
            out.push(NameLine { instance: Some(at), text });
        }
        let style = change(Name::Style, &i.name, &i.properties);
        out.extend(style.line(Name::Style, &whose, &i.name, to).map(|text| NameLine { instance: Some(at), text }));
        if kept.is_none() && style.field.is_none() && style.properties.is_none() {
            continue;
        }
        let Some(i) = Arc::make_mut(&mut font.instances).get_mut(at) else { continue };
        if kept.is_some() {
            i.extra.remove(Family::Glyphs, KEY);
        }
        if let Some(field) = style.field {
            i.name = field;
        }
        if let Some(properties) = style.properties {
            i.properties = properties;
        }
    }
    out
}

/// After an edit of a document whose format version has one place for a name: a new default value of the property is the name, and
/// a new name is the default value. `before` is the font before the edit, with the instances at the places they have in `font`. A
/// UFO has places of its own.
///
/// An edit of the default value leaves the other languages as they are: those with the old name are taken out of `before`, so that
/// they do not count as names that follow the new one.
pub fn follow_names(before: &mut Font, font: &mut Font) {
    let version = font.source.glyphs_version.unwrap_or(3);
    if is_ufo_family(font.source.format) {
        return;
    }
    if Name::Family.is_one(version) {
        let joined = Name::Family.joined((before.family_name.as_str(), &before.info.properties), &font.family_name, &font.info.properties);
        Name::Family.leave_languages(&before.family_name, &mut Arc::make_mut(&mut before.info).properties, &font.info.properties);
        match joined {
            Some(Joined::Field(name)) => font.family_name = name,
            Some(Joined::Properties(properties)) => Arc::make_mut(&mut font.info).properties = properties,
            None => {}
        }
    }
    if !Name::Style.is_one(version) || before.instances.len() != font.instances.len() {
        return;
    }
    for at in 0..font.instances.len() {
        let (Some(old), Some(now)) = (before.instances.get(at), font.instances.get(at)) else { continue };
        let joined = Name::Style.joined((old.name.as_str(), &old.properties), &now.name, &now.properties);
        let renamed = now.name != old.name || matches!(joined, Some(Joined::Field(_)));
        // A name under the key of the older versions, which the file has all the same, is the old one, unless the edit brought it.
        let stale = renamed && kept_key(now).is_some_and(|key| kept_key(old) == Some(key));
        if old.properties != now.properties
            && let Some(old) = Arc::make_mut(&mut before.instances).get_mut(at)
        {
            let name = old.name.clone();
            Name::Style.leave_languages(&name, &mut old.properties, &now.properties);
        }
        if joined.is_none() && !stale {
            continue;
        }
        let Some(i) = Arc::make_mut(&mut font.instances).get_mut(at) else { continue };
        if stale {
            i.extra.remove(Family::Glyphs, KEY);
        }
        match joined {
            Some(Joined::Field(name)) => i.name = name,
            Some(Joined::Properties(properties)) => i.properties = properties,
            None => {}
        }
    }
}

/// For what follows a new name after a merge with `other` (full names, names in other languages): a field that came from a font where
/// the default value says something else is not the name there, so nothing is made from it. `before`, the font before the merge
/// with the instances at the places they have in `font`, gets such a field as it is now, so that it does not count as new.
pub fn leave_other_fields(before: &mut Font, font: &Font, other: &Font) {
    let differs = |name: Name, field: &str, properties: &Properties| name.default(properties).is_some_and(|default| default != field);
    if font.family_name == other.family_name && differs(Name::Family, &other.family_name, &other.info.properties) {
        before.family_name.clone_from(&font.family_name);
    }
    let fields: HashSet<&str> = other.instances.iter().filter(|i| differs(Name::Style, &i.name, &i.properties)).map(|i| i.name.as_str()).collect();
    if fields.is_empty() || before.instances.len() != font.instances.len() {
        return;
    }
    for (old, now) in Arc::make_mut(&mut before.instances).iter_mut().zip(font.instances.iter()) {
        if fields.contains(now.name.as_str()) {
            old.name.clone_from(&now.name);
        }
    }
}

/// Names a new copy of an instance in the places its original has its name in.
pub fn name_copy(copy: &mut Instance, name: &str) {
    copy.extra.remove(Family::Glyphs, KEY);
    let listed = copy.properties.get(STYLE_NAMES).is_some();
    if listed {
        copy.properties = Name::Style.with_default(&copy.properties, name);
    }
    if !listed || !copy.name.is_empty() {
        copy.name = name.to_string();
    }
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
