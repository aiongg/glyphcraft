//! The names that are made from the family name: full names, PostScript names and the other family names a font, its
//! masters and its export entries keep beside it. An export writes them as they stand, and a variable font takes those of
//! its default master, so a new family name has to reach them ([`follow`]).
//!
//! A kept name is made from the family name `News` when it is
//! - in a name for people, `News` itself or `News` and a space before more (`News Bold`, not `Newsreader`);
//! - in a PostScript name, the family name without what a PostScript name cannot hold, and then the end, a sign, a capital
//!   or a digit: `News-Bold`, `News16pt-Bold`, not `Newsreader-Bold`. A digit after a digit and a capital after a capital
//!   begin no new word (`Font1` in `Font12`). In a name of the greatest length the family name may be cut short;
//! - in a unique identifier, one of its parts between semicolons, as either.
//!
//! Every other name was chosen on its own and stays. A name that is made from the style name too follows by
//! [`crate::made_names`], which goes first.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::plist::{Str, Value};
use glyphcraft_model::{Font, Params, Properties, PropertyValue, UserData};

use crate::MAX_FIELD_BYTES;

/// Longest PostScript name, in characters.
pub(crate) const MAX_POSTSCRIPT_NAME: usize = 63;
/// The most names one message lists.
const MAX_LISTED: usize = 3;
/// The most characters of a name a message shows.
const MAX_SHOWN: usize = 60;
/// The family names in every language. Beside a family name of plain letters they are the place for another spelling.
pub(crate) const FAMILY_NAMES: &str = "familyNames";
pub(crate) const NAME_ENTRY: &str = "Name Table Entry";
/// The user data in which a designspace states font information in the keys of a UFO.
const PUBLIC_INFO: &str = "public.fontInfo";
/// The name records in it.
pub(crate) const NAME_RECORDS: &str = "openTypeNameRecords";
/// The name of the Macintosh font family, which no exported font has.
pub(crate) const FOND_NAME: &str = "macintoshFONDName";

/// How a name holds the family name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Form {
    /// A name for people.
    Plain,
    /// A PostScript name.
    PostScript,
    /// The PostScript name prefix of a variable font: letters and digits only.
    Prefix,
    /// A unique identifier: parts with semicolons between them.
    Unique,
    /// The name of a style, which holds no family name.
    Style,
}

/// How the property, the parameter or the font information key `key` holds the family name; `None` for one that does not.
fn form_of(key: &str) -> Option<Form> {
    Some(match key {
        FAMILY_NAMES
        | "familyName"
        | "preferredFamilyNames"
        | "preferredFamilyName"
        | "openTypeNamePreferredFamilyName"
        | "WWSFamilyName"
        | "openTypeNameWWSFamilyName"
        | "styleMapFamilyNames"
        | "styleMapFamilyName"
        | "compatibleFullNames"
        | "compatibleFullName"
        | "openTypeNameCompatibleFullName"
        | "postscriptFullNames"
        | "postscriptFullName"
        | FOND_NAME
        | "Variable Font Family Name" => Form::Plain,
        "postscriptFontName" | "postscriptFontNames" | "variablePostscriptFontName" => Form::PostScript,
        "variationsPostScriptNamePrefix" => Form::Prefix,
        "uniqueID" | "openTypeNameUniqueID" => Form::Unique,
        "styleNames"
        | "styleName"
        | "preferredSubfamilyNames"
        | "preferredSubfamilyName"
        | "openTypeNamePreferredSubfamilyName"
        | "WWSSubfamilyName"
        | "openTypeNameWWSSubfamilyName"
        | "styleMapStyleNames"
        | "styleMapStyleName" => Form::Style,
        _ => return None,
    })
}

/// How the name with the name ID `id` holds the family name.
fn form_of_id(id: u16) -> Option<Form> {
    match id {
        1 | 4 | 16 | 18 | 21 => Some(Form::Plain),
        2 | 17 | 22 => Some(Form::Style),
        3 => Some(Form::Unique),
        6 | 20 => Some(Form::PostScript),
        25 => Some(Form::Prefix),
        _ => None,
    }
}

/// The name ID of a Name Table Entry with the numbers `head` before its semicolon, and [`form_of_id`] of it.
fn form_of_entry(head: &str) -> Option<(u16, Form)> {
    let id = crate::value::entry_number(head.split_whitespace().next()?)?;
    Some((id, form_of_id(id)?))
}

/// The language of a Name Table Entry or a record with these numbers; `None` where it is US English (on the Macintosh
/// platform, English) or not stated, so that the name stands for all languages.
fn entry_language(platform: Option<u16>, language: Option<u16>) -> Option<String> {
    let (platform, language) = (platform?, language?);
    (!matches!((platform, language), (0, _) | (1, 0) | (3, 0x409))).then(|| format!("language {language}"))
}

/// The family name as names of `form` hold it.
pub(crate) fn held_as(form: Form, family: &str) -> String {
    let family = family.trim();
    match form {
        Form::Plain | Form::Unique | Form::Style => family.to_string(),
        Form::PostScript => family.chars().filter(|c| c.is_ascii_graphic() && !"[](){}<>/%".contains(*c)).collect(),
        Form::Prefix => family.chars().filter(char::is_ascii_alphanumeric).collect(),
    }
}

/// What follows the family name `family`, given as [`held_as`] gives it, in `name`; `None` when the name is not made from it.
fn rest_of<'a>(form: Form, name: &'a str, family: &str) -> Option<&'a str> {
    let last = family.chars().next_back()?;
    let rest = name.strip_prefix(family)?;
    let Some(next) = rest.chars().next() else { return Some(rest) };
    let new_word = match form {
        Form::Plain | Form::Unique | Form::Style => next == ' ',
        Form::PostScript | Form::Prefix if next.is_ascii_digit() => !last.is_ascii_digit(),
        Form::PostScript | Form::Prefix if next.is_uppercase() => !last.is_uppercase(),
        Form::PostScript | Form::Prefix => !next.is_alphanumeric(),
    };
    new_word.then_some(rest)
}

/// [`rest_of`], also of a name of the greatest length for whose end the family name was cut short ([`renamed`]).
fn made_from<'a>(form: Form, name: &'a str, family: &str) -> Option<&'a str> {
    rest_of(form, name, family).or_else(|| {
        if !matches!(form, Form::PostScript | Form::Prefix) || name.chars().count() != MAX_POSTSCRIPT_NAME {
            return None;
        }
        let cut: String = name.chars().zip(family.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a).collect();
        rest_of(form, name, &cut)
    })
}

/// Whether `name` goes with the family name `family`: made from it, or the shorter family name it is made from itself
/// (`Lato` beside `Lato Light`). A name with text tokens is not judged.
fn goes_with(form: Form, name: &str, family: &str) -> bool {
    let family = held_as(form, family);
    // A PostScript name states the family before its hyphen.
    let own = if form == Form::PostScript { name.split('-').next().unwrap_or(name) } else { name };
    matches!(form, Form::Unique | Form::Style)
        || name.trim().is_empty()
        || name.contains("{{{")
        || made_from(form, name, &family).is_some()
        || rest_of(form, &family, own).is_some()
}

/// `name` with the family name `to` in place of `from`; `None` when it stays: it is not made from `from`, already made from
/// a `to` that itself begins with `from`, or nothing of `to` can stand in it.
pub(crate) fn renamed(form: Form, name: &str, from: &str, to: &str) -> Option<String> {
    if form == Form::Style {
        return None;
    }
    if form == Form::Unique {
        let part = |part: &str| renamed(Form::Plain, part, from, to).or_else(|| renamed(Form::PostScript, part, from, to));
        let new: Vec<Option<String>> = name.split(';').map(part).collect();
        if new.iter().all(Option::is_none) {
            return None;
        }
        return Some(name.split(';').zip(new).map(|(old, new)| new.unwrap_or_else(|| old.to_string())).collect::<Vec<_>>().join(";"));
    }
    let (from, to) = (held_as(form, from), held_as(form, to));
    let rest = made_from(form, name, &from)?;
    if to.is_empty() || (rest_of(form, &to, &from).is_some() && made_from(form, name, &to).is_some()) {
        return None;
    }
    let new = match form {
        Form::Plain | Form::Unique | Form::Style => Some(format!("{to}{rest}")).filter(|new| new.len() <= MAX_FIELD_BYTES),
        // The family gives way: the rest tells the styles apart.
        Form::PostScript | Form::Prefix => {
            let room = MAX_POSTSCRIPT_NAME.checked_sub(rest.chars().count()).filter(|room| *room > 0)?;
            Some(format!("{}{rest}", to.chars().take(room).collect::<String>()))
        }
    }?;
    (new != name).then_some(new)
}

/// One name a font, a master or an export entry keeps.
pub(crate) struct Kept<'a> {
    pub(crate) form: Form,
    pub(crate) key: &'a str,
    /// The name ID of an entry or a record of the name table; 0 where the key says which name it is.
    pub(crate) id: u16,
    /// Its language, when it is not the one of all languages.
    pub(crate) language: Option<&'a str>,
    pub(crate) text: String,
    /// It is in a parameter that is switched off.
    pub(crate) off: bool,
}

/// Whether a property, a parameter or user data under `key` can hold a name [`each`] visits.
pub(crate) fn holds_names(key: &str) -> bool {
    matches!(key, NAME_ENTRY | PUBLIC_INFO) || form_of(key).is_some()
}

/// Asks `change` for a new text of each name that a font, a master or an export entry keeps in these three places.
pub(crate) fn each(properties: &mut Properties, params: &mut Params, user_data: &mut UserData, change: &mut dyn FnMut(&Kept<'_>) -> Option<String>) {
    for p in &mut properties.0 {
        let Some(form) = form_of(&p.key) else { continue };
        let mut ask = |language: Option<&str>, text: &mut String| {
            if let Some(new) = change(&Kept { form, key: &p.key, id: 0, language, text: text.clone(), off: false }) {
                *text = new;
            }
        };
        match &mut p.value {
            PropertyValue::Single(text) => ask(None, text),
            PropertyValue::Localized(values) => values.iter_mut().for_each(|l| ask(other_language(&l.language), &mut l.value)),
        }
    }
    for p in params.0.iter_mut().filter(|p| holds_names(&p.name)) {
        let mut value = p.value.clone();
        let (mut changed, off) = (false, p.disabled);
        let mut ask = |language: Option<&str>, value: &mut Value| {
            let Value::String(text) = &*value else { return };
            let text = text.as_str();
            let new = if p.name == NAME_ENTRY {
                let Some((head, name)) = text.split_once(';') else { return };
                let Some((id, form)) = form_of_entry(head) else { return };
                let number = |at: usize| head.split_whitespace().nth(at).and_then(crate::value::entry_number);
                let own = entry_language(number(1), number(3));
                let language = language.or(own.as_deref());
                let new = change(&Kept { form, key: NAME_ENTRY, id, language, text: name.trim().to_string(), off });
                new.map(|new| format!("{head}; {new}"))
            } else {
                let Some(form) = form_of(&p.name) else { return };
                change(&Kept { form, key: &p.name, id: 0, language, text: text.to_string(), off })
            };
            if let Some(new) = new {
                *value = Value::String(Str::new(new));
                changed = true;
            }
        };
        if let Value::Array(languages) = &mut value {
            for item in &mut languages.items {
                let Value::Dict(item) = item else { continue };
                let Some(language) = item.get("language").and_then(Value::as_str).map(str::to_string) else { continue };
                if let Some(value) = item.get_mut("value") {
                    ask(other_language(&language), value);
                }
            }
        } else {
            ask(None, &mut value);
        }
        if changed {
            p.set_value(value);
        }
    }
    if let Some((_, Value::Dict(info))) = user_data.0.entries.iter_mut().find(|(key, _)| key.as_str() == PUBLIC_INFO) {
        let mut ask = |(id, form): (u16, Form), key: &str, language: Option<&str>, value: &mut Value| {
            let Value::String(text) = &*value else { return };
            let new = change(&Kept { form, key, id, language, text: text.as_str().to_string(), off: false });
            if let Some(new) = new {
                *value = Value::String(Str::new(new));
            }
        };
        for (key, value) in &mut info.entries {
            if let Some(form) = form_of(key.as_str()) {
                ask((0, form), key.as_str(), None, value);
            } else if key.as_str() == NAME_RECORDS
                && let Value::Array(records) = value
            {
                for record in &mut records.items {
                    let Value::Dict(record) = record else { continue };
                    let number = |key: &str| {
                        let v = record.get(key).and_then(Value::as_num)?.as_f64();
                        // Compared below, so only a value that converts exactly is taken.
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let whole = v as u16;
                        (f64::from(whole) == v).then_some(whole)
                    };
                    let form = number("nameID").and_then(|id| Some((id, form_of_id(id)?)));
                    let language = entry_language(number("platformID"), number("languageID"));
                    if let (Some(form), Some(name)) = (form, record.get_mut("string")) {
                        ask(form, NAME_RECORDS, language.as_deref(), name);
                    }
                }
            }
        }
    }
}

/// Shows `look` each name kept in these three places.
pub(crate) fn look_at(properties: &Properties, params: &Params, user_data: &UserData, look: &mut dyn FnMut(&Kept<'_>)) {
    // Only what holds names is copied: the rest can be large.
    let mut properties = Properties(properties.0.iter().filter(|p| holds_names(&p.key)).cloned().collect());
    let mut params = Params(params.0.iter().filter(|p| holds_names(&p.name)).cloned().collect());
    let mut info = UserData::default();
    if let Some(stated) = user_data.get(PUBLIC_INFO) {
        info.0.insert(PUBLIC_INFO, stated.clone());
    }
    each(&mut properties, &mut params, &mut info, &mut |name| {
        look(name);
        None
    });
}

/// What tells a kept name from the others of its font, master or export entry: name ID, form, key, language and text. Names
/// with one key can have several IDs and forms: the entries and records of the name table do.
pub(crate) type NameId = (u16, Form, String, Option<String>, String);

/// The places [`each`] reads.
pub(crate) type Places<'a> = (&'a Properties, &'a Params, &'a UserData);

pub(crate) fn id_of(name: &Kept<'_>) -> NameId {
    (name.id, name.form, name.key.to_string(), name.language.map(str::to_string), name.text.clone())
}

/// `language`, unless it stands for all languages.
fn other_language(language: &str) -> Option<&str> {
    (!matches!(language, "dflt" | "default" | "ENG")).then_some(language)
}

/// The names of one kind that a message lists.
#[derive(Default)]
pub(crate) struct Listed {
    names: Vec<String>,
    more: usize,
}

impl Listed {
    pub(crate) fn add(&mut self, name: &Kept<'_>, of: &str) {
        if self.names.len() >= MAX_LISTED {
            self.more += 1;
            return;
        }
        let shown: String = name.text.chars().take(MAX_SHOWN).collect();
        let cut = if shown.len() < name.text.len() { "…" } else { "" };
        let language = name.language.map(|l| format!(" in {l}")).unwrap_or_default();
        self.names.push(format!("{}{language} `{shown}{cut}` of {of}", name.key));
    }

    /// `what` and the names; `None` without any.
    pub(crate) fn message(self, what: &str) -> Option<String> {
        let more = if self.more > 0 { format!(" and {} more", self.more) } else { String::new() };
        (!self.names.is_empty()).then(|| format!("{what}: {}{more}", self.names.join(", ")))
    }
}

/// After an edit gave the font another family name: every name that is made from the old one ([`crate::family_names`])
/// and that has the text it had before gets the new one in its place, in every language, in `font`, its masters and its export
/// entries. `before` is the font before the edit, its export entries in the order they have in `font`; its drawings are not
/// read. Without a new family name nothing changes.
///
/// Returns what to tell the user: the names that stay and do not go with the new family name, and the PostScript names whose
/// family had to be shortened.
#[must_use]
pub fn follow(before: &Font, font: &mut Font) -> Vec<String> {
    let (from, to) = (before.family_name.trim().to_string(), font.family_name.trim().to_string());
    if from == to || to.is_empty() {
        return Vec::new();
    }
    let (mut stay, mut short) = (Listed::default(), Listed::default());
    // The new texts of the names of one font, master or export entry.
    let mut renames = |old: Places<'_>, now: Places<'_>, of: &str| -> HashMap<NameId, String> {
        let mut stood = HashSet::new();
        look_at(old.0, old.1, old.2, &mut |name| {
            stood.insert(id_of(name));
        });
        let mut out = HashMap::new();
        look_at(now.0, now.1, now.2, &mut |name| {
            let id = id_of(name);
            // A name the edit wrote anew is the user's word.
            if !stood.contains(&id) {
                return;
            }
            let Some(new) = renamed(name.form, &name.text, &from, &to) else {
                if !goes_with(name.form, &name.text, &to) {
                    stay.add(name, of);
                }
                return;
            };
            if matches!(name.form, Form::PostScript | Form::Prefix) && !new.starts_with(&held_as(name.form, &to)) {
                short.add(&Kept { text: new.clone(), ..*name }, of);
            }
            out.insert(id, new);
        });
        out
    };
    let write = |new: &HashMap<NameId, String>, properties: &mut Properties, params: &mut Params, user_data: &mut UserData| {
        each(properties, params, user_data, &mut |name| new.get(&id_of(name)).cloned());
    };

    let new = renames(
        (&before.info.properties, &before.info.params, &before.info.user_data),
        (&font.info.properties, &font.info.params, &font.info.user_data),
        "the font",
    );
    if !new.is_empty() {
        let info = Arc::make_mut(&mut font.info);
        write(&new, &mut info.properties, &mut info.params, &mut info.user_data);
    }
    for i in 0..font.masters.len() {
        let Some(now) = font.masters.get(i) else { continue };
        let Some(old) = before.masters.iter().find(|old| old.id == now.id) else { continue };
        let of = format!("the master `{}`", now.name);
        let new = renames((&old.properties, &old.params, &old.user_data), (&now.properties, &now.params, &now.user_data), &of);
        if !new.is_empty()
            && let Some(m) = Arc::make_mut(&mut font.masters).get_mut(i)
        {
            write(&new, &mut m.properties, &mut m.params, &mut m.user_data);
        }
    }
    // Entries that were added or taken out are not told apart from the others by their place.
    let entries = if before.instances.len() == font.instances.len() { before.instances.len() } else { 0 };
    for i in 0..entries {
        let (Some(old), Some(now)) = (before.instances.get(i), font.instances.get(i)) else { continue };
        let of = format!("the export entry `{}`", crate::target::instance_name(now));
        let new = renames((&old.properties, &old.params, &old.user_data), (&now.properties, &now.params, &now.user_data), &of);
        if !new.is_empty()
            && let Some(entry) = Arc::make_mut(&mut font.instances).get_mut(i)
        {
            write(&new, &mut entry.properties, &mut entry.params, &mut entry.user_data);
        }
    }
    let stay = stay.message("these names are not made from the old family name and stay as they are");
    let short = short_message(short);
    stay.into_iter().chain(short).collect()
}

/// What to tell the user about the PostScript names `short` whose family had to be shortened.
pub(crate) fn short_message(short: Listed) -> Option<String> {
    short.message(&format!("a PostScript name has at most {MAX_POSTSCRIPT_NAME} characters, so the family is shortened in these"))
}

/// What Font Info says under the family name when the font or a master keeps names for all languages that do not go with it.
/// `familyNames` is left out: it is there to give the family another spelling. So are names no exported font has.
pub(crate) fn apart(font: &Font) -> Option<String> {
    let family = font.family_name.trim();
    if family.is_empty() {
        return None;
    }
    let mut listed = Listed::default();
    let mut judge = |places: Places<'_>, of: &str| {
        look_at(places.0, places.1, places.2, &mut |name| {
            // A family name without a letter of a PostScript name says nothing about one.
            let shown = !name.off && !matches!(name.key, FAMILY_NAMES | FOND_NAME);
            let judged = shown && name.language.is_none() && !held_as(name.form, family).is_empty();
            if judged && !goes_with(name.form, &name.text, family) {
                listed.add(name, of);
            }
        });
    };
    judge((&font.info.properties, &font.info.params, &font.info.user_data), "the font");
    for m in font.masters.iter() {
        judge((&m.properties, &m.params, &m.user_data), &format!("the master `{}`", m.name));
    }
    listed.message("these names are not made from the family name, and exported fonts can show them")
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::plist::Array;
    use glyphcraft_model::{Instance, Localized, Master, Param, Property};

    use super::*;

    /// One name kept under `key` in the font, in a master and in an export entry, after `from` became `to`.
    fn after(key: &str, text: &str, from: &str, to: &str) -> String {
        let mut properties = Properties::default();
        properties.set(key, text, true);
        let params = Params(vec![Param::new(key, Value::String(text.into()))]);
        let mut before = Font { family_name: from.into(), ..Font::default() };
        let info = Arc::make_mut(&mut before.info);
        (info.properties, info.params) = (properties.clone(), params.clone());
        before.masters = Arc::new(vec![Master { id: "m1".into(), properties: properties.clone(), params: params.clone(), ..Master::default() }]);
        before.instances = Arc::new(vec![Instance { properties, params, ..Instance::default() }]);
        let mut font = Font { family_name: to.into(), ..before.clone() };
        let _ = follow(&before, &mut font);
        let said = |properties: &Properties, params: &Params| {
            let param = params.get(key).and_then(Value::as_str).unwrap().to_string();
            assert_eq!(properties.value(key), Some(param.as_str()), "a property and a parameter follow one rule");
            param
        };
        let all = [
            said(&font.info.properties, &font.info.params),
            said(&font.masters[0].properties, &font.masters[0].params),
            said(&font.instances[0].properties, &font.instances[0].params),
        ];
        assert!(all.iter().all(|one| *one == all[0]), "{all:?}");
        let [one, ..] = all;
        one
    }

    #[test]
    fn a_name_made_from_the_family_name_follows_it() {
        let long = "B".repeat(70);
        let cut = |rest: &str| format!("{}{rest}", "B".repeat(63 - rest.len()));
        let rest = format!("-{}", "x".repeat(62));
        let (whole, shortened, full) = (format!("News{rest}"), cut("-Bold"), format!("{long} Bold"));
        let (plain, ps, prefix, unique) = ("preferredFamilyNames", "postscriptFontName", "variationsPostScriptNamePrefix", "uniqueID");
        let table: &[(&str, &str, &str, &str, &str)] = &[
            // The whole name, or the family and a space.
            (plain, "News", "News", "Lector", "Lector"),
            ("postscriptFullName", "News 16pt Bold", "News", "Lector", "Lector 16pt Bold"),
            (plain, "Newsreader", "News", "Lector", "Newsreader"),
            (plain, "News-Bold", "News", "Lector", "News-Bold"),
            (plain, "The News", "News", "Lector", "The News"),
            (plain, "news", "News", "Lector", "news"),
            (plain, "News Bold", "News", "Ünï", "Ünï Bold"),
            ("postscriptFullName", "News Bold", "News", long.as_str(), full.as_str()),
            // The PostScript form.
            (ps, "News-Bold", "News", "Lector Pro", "LectorPro-Bold"),
            (ps, "News16pt-Bold", "News", "Lector", "Lector16pt-Bold"),
            (ps, "NewsDisplay-Bold", "News", "Lector", "LectorDisplay-Bold"),
            (ps, "Newsreader-Bold", "News", "Lector", "Newsreader-Bold"),
            (ps, "BigNews-Bold", "Big News", "Lector", "Lector-Bold"),
            (ps, "Font12-Bold", "Font1", "Lector", "Font12-Bold"),
            (ps, "ABC-Bold", "AB", "Lector", "ABC-Bold"),
            (ps, "News-Bold", "News", "Le(c)tör/%", "Lectr-Bold"),
            (ps, "News-Bold", "News", "ข่าว", "News-Bold"),
            (ps, "News-Bold", "News", long.as_str(), shortened.as_str()),
            (ps, shortened.as_str(), long.as_str(), "Lector", "Lector-Bold"),
            (ps, shortened.as_str(), long.as_str(), "News", "News-Bold"),
            (ps, whole.as_str(), "News", "Lector", whole.as_str()),
            (ps, "-Bold", "ข่าว", "Lector", "-Bold"),
            (prefix, "BigNewsVar", "Big-News", "Lector-2", "Lector2Var"),
            (unique, "1.0;NONE;News-Bold", "News", "Lector Pro", "1.0;NONE;LectorPro-Bold"),
            (unique, "News Bold;2020", "News", "Lector Pro", "Lector Pro Bold;2020"),
            // A longer and a shorter name of one family.
            (plain, "News Pro Bold", "News", "News Pro", "News Pro Bold"),
            (plain, "News Bold", "News", "News Pro", "News Pro Bold"),
            (plain, "News Pro Bold", "News Pro", "News", "News Bold"),
            (ps, "NewsPro-Bold", "News", "News Pro", "NewsPro-Bold"),
            // No old name, no new one, the same one.
            (plain, " Bold", "", "Lector", " Bold"),
            (plain, "News Bold", "News", "", "News Bold"),
            (plain, "News Bold", "News", " News ", "News Bold"),
            // Names of other things.
            ("preferredSubfamilyNames", "News", "News", "Lector", "News"),
            ("fileName", "News", "News", "Lector", "News"),
        ];
        for (key, text, from, to, expected) in table {
            assert_eq!(after(key, text, from, to), *expected, "{key} `{text}`, `{from}` to `{to}`");
        }
    }

    #[test]
    fn a_name_follows_in_every_language_and_place_and_the_ones_that_stay_are_named() {
        let localized = |language: &str, value: &str| Localized { language: language.into(), value: value.into(), extra: Default::default() };
        let mut before = Font { family_name: "News".into(), ..Font::default() };
        let info = Arc::make_mut(&mut before.info);
        let values = vec![localized("dflt", "News"), localized("DEU", "News Schrift"), localized("THA", "ข่าว")];
        info.properties.0.push(Property { key: FAMILY_NAMES.into(), value: PropertyValue::Localized(values), extra: Default::default() });
        for entry in ["16 3 1 0x407; News", "9; News", "1 3 1 1033; News", "3; 1.0;NONE;News-Bold", "6 1 0 0; News-Bold"] {
            info.params.0.push(Param::new(NAME_ENTRY, Value::String(entry.into())));
        }
        let mut stated = glyphcraft_model::plist::Dict::new();
        stated.insert("postscriptFontName", Value::String("News-VF".into()));
        let mut record = glyphcraft_model::plist::Dict::new();
        record.insert("nameID", Value::Number(glyphcraft_model::plist::Number::int(6)));
        record.insert("string", Value::String("News-Mac".into()));
        stated.insert(NAME_RECORDS, Value::Array(Array { items: vec![Value::Dict(record)], ..Default::default() }));
        info.user_data.0.insert(PUBLIC_INFO, Value::Dict(stated));
        let mut font = Font { family_name: "Lector".into(), ..before.clone() };
        let said = follow(&before, &mut font);

        let Some(PropertyValue::Localized(values)) = font.info.properties.get(FAMILY_NAMES).map(|p| &p.value) else { panic!() };
        assert_eq!(values.iter().map(|l| l.value.as_str()).collect::<Vec<_>>(), ["Lector", "Lector Schrift", "ข่าว"]);
        let entries: Vec<&str> = font.info.params.all(NAME_ENTRY).filter_map(Value::as_str).collect();
        let expected = ["16 3 1 0x407; Lector", "9; News", "1 3 1 1033; Lector", "3; 1.0;NONE;Lector-Bold", "6 1 0 0; Lector-Bold"];
        assert_eq!(entries, expected, "name ID 9 is the designer");
        let stated = font.info.user_data.get(PUBLIC_INFO).and_then(Value::as_dict).unwrap();
        assert_eq!(stated.get("postscriptFontName").and_then(Value::as_str), Some("Lector-VF"));
        let record = stated.get(NAME_RECORDS).and_then(Value::as_array).and_then(|a| a.items.first()).and_then(Value::as_dict).unwrap();
        assert_eq!(record.get("string").and_then(Value::as_str), Some("Lector-Mac"));
        assert!(matches!(&said[..], [one] if one.contains("familyNames in THA `ข่าว` of the font")), "{said:?}");
        assert_eq!(apart(&font), None, "another spelling of the family is no fault");

        // What the edit wrote itself stands.
        let mut font = Font { family_name: "News Pro".into(), ..before.clone() };
        Arc::make_mut(&mut font.info).properties.set(FAMILY_NAMES, "News Text", true);
        let _ = follow(&before, &mut font);
        assert_eq!(font.info.properties.value(FAMILY_NAMES), Some("News Text"));
    }

    /// The entries and records of the name table share a key, and a font of one style can have its family name in several of them.
    #[test]
    fn each_name_of_the_name_table_gets_the_family_in_its_own_form() {
        use glyphcraft_model::plist::{Dict, Number};
        let record = |id: i64| {
            let mut record = Dict::new();
            record.insert("nameID", Value::Number(Number::int(id)));
            record.insert("string", Value::String("News".into()));
            Value::Dict(record)
        };
        for ids in [[1, 6], [6, 1]] {
            let mut before = Font { family_name: "News".into(), ..Font::default() };
            let info = Arc::make_mut(&mut before.info);
            for id in ids {
                info.params.0.push(Param::new(NAME_ENTRY, Value::String(format!("{id} 3 1 1033; News").into())));
            }
            let mut stated = Dict::new();
            stated.insert(NAME_RECORDS, Value::Array(Array { items: ids.map(record).to_vec(), ..Default::default() }));
            info.user_data.0.insert(PUBLIC_INFO, Value::Dict(stated));
            let mut font = Font { family_name: "Lector Pro".into(), ..before.clone() };
            assert_eq!(follow(&before, &mut font), Vec::<String>::new());
            let wanted = ids.map(|id| if id == 6 { "LectorPro" } else { "Lector Pro" });
            let entries: Vec<&str> = font.info.params.all(NAME_ENTRY).filter_map(Value::as_str).filter_map(|e| Some(e.split_once("; ")?.1)).collect();
            assert_eq!(entries, wanted);
            let stated = font.info.user_data.get(PUBLIC_INFO).and_then(Value::as_dict).unwrap();
            let records = stated.get(NAME_RECORDS).and_then(Value::as_array).unwrap();
            let texts: Vec<&str> = records.items.iter().filter_map(|r| r.as_dict()?.get("string")?.as_str()).collect();
            assert_eq!(texts, wanted);
        }
    }

    #[test]
    fn font_info_names_what_does_not_go_with_the_family_name() {
        let mut font = Font { family_name: "Lato Light".into(), ..Font::default() };
        let mut master = Master { id: "m1".into(), name: "Light".into(), ..Master::default() };
        master.properties.set("preferredFamilyNames", "Lato", true);
        master.properties.set("postscriptFontName", "Lato-Light", false);
        master.properties.set("postscriptFullName", "{{{familyName}}} One", false);
        // Neither is in an exported font.
        master.params.0.push(Param { disabled: true, ..Param::new("postscriptFontName", Value::String("Old-Light".into())) });
        master.params.0.push(Param::new(FOND_NAME, Value::String("Old".into())));
        font.masters = Arc::new(vec![master]);
        assert_eq!(apart(&font), None, "the family of all weights beside the one of this weight");
        let long = Font { family_name: "B".repeat(70), ..Font::default() };
        let mut cut = long.clone();
        Arc::make_mut(&mut cut.info).properties.set("postscriptFontName", &format!("{}-Bold", "B".repeat(58)), false);
        assert_eq!(apart(&cut), None, "a family name cut short for the length of a PostScript name");
        // Another spelling in another language is no fault; the English name is judged.
        let mut entries = long.clone();
        let params = &mut Arc::make_mut(&mut entries.info).params.0;
        params.push(Param::new(NAME_ENTRY, Value::String("1 3 1 1041; ニュース".into())));
        assert_eq!(apart(&entries), None);
        Arc::make_mut(&mut entries.info).params.0.push(Param::new(NAME_ENTRY, Value::String("1 3 1 0x409; Other".into())));
        assert!(apart(&entries).is_some_and(|said| said.contains("Name Table Entry `Other` of the font") && !said.contains("ニ")));
        for name in ["Other", "Latoya"] {
            Arc::make_mut(&mut font.masters)[0].properties.set("preferredFamilyNames", name, true);
            let said = apart(&font).unwrap();
            assert!(said.contains(&format!("preferredFamilyNames `{name}` of the master `Light`")), "{said}");
        }
    }
}
