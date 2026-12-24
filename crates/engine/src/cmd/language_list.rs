//! The list of languages headless: list it, with what the font has of each language, and add, correct, remove and
//! bring back languages (`crate::language_list`). The settings keep what differs from the built-in languages
//! (`languages.list`); each command checks the limits and stores all of it or nothing. The commands that change
//! something answer with `language`, the id of the language to look at next.

use std::collections::BTreeSet;

use glyphcraft_model::glyphdata::sets::{Language, marks_of};
use glyphcraft_model::glyphdata::{GeneralCategory, GlyphData};
use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::language_list::{
    Changes, Correction, Coverage, Entry, MAX_CORRECTED, MAX_LETTER_CHARS, MAX_LETTERS, MAX_NAME_CHARS, MAX_OWN_LANGUAGES, NEW_LANGUAGE, Own,
    built_in, changes, corrected, finds, folded, is_name, letter, letters_of, with_capitals,
};
use crate::params::Params;
use crate::settings::Reserved;

/// Most missing letters one entry of the list names; `missing` counts them all.
const MAX_LACKS: usize = 100;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "settings.listLanguages",
            "List Languages",
            [],
            None,
            "{language?: id, script?: id, find?: string, letters?: bool, font?: bool} the languages, each in one script, by name: those built in, with the user's corrections, and the user's own. find looks in the names, the languages' own names and the start of the ids; script takes a script id such as latin. letters adds the letters a language needs, the marks they carry, freeMarks (the marks that go on any letter, not only on the letters listed with them), the extra letters used now and then, the figures and the punctuation. font adds what the open font has of each and puts the language it has the largest share of first: covered, how many characters it needs, how many are missing, and up to 100 of those as lacks → {languages: [{id, name, ownName, script, builtIn: bool, changed: bool, letters?: [string], marks?: [string], freeMarks?: [string], extra?: [string], figures?: [string], punctuation?: [string], covered?: bool, needs?: number, missing?: number, lacks?: [string]}]}",
            always,
            list
        ),
        cmd!(
            "settings.addLanguage",
            "Add Language",
            [],
            None,
            "{name?: string, ownName?: string, script?: id, letters?: [string], marks?: [string]} add a language of the user's own; without a name it is called New Language. A letter is one character, or several that count as one (dž, or a letter with its marks), at most 16; capitals are added. marks takes marks besides those the letters carry. Without a script it is the one most letters belong to. At most 200 languages → {language: id of the new language}",
            always,
            add
        ),
        cmd!(
            "settings.setLanguage",
            "Change Language",
            [],
            None,
            "{language: id, name?: string, ownName?: string, script?: id, letters?: [string], marks?: [string]} replace what is given: the names, the script, all letters, or all marks. Of a built-in language only the difference is kept, so later improvements to it still show; settings.resetLanguages brings it back → {language}",
            always,
            set
        ),
        cmd!(
            "settings.removeLanguage",
            "Remove Language",
            [],
            None,
            "{language: id} delete a language of the user's own; a built-in one stays → {language: id of the language that takes its place}",
            always,
            remove
        ),
        cmd!(
            "settings.resetLanguages",
            "Restore Built-in Languages",
            [],
            None,
            "{language?: id of a built-in language (default: all of them)} take back the user's corrections. The user's own languages stay → {language}",
            always,
            reset
        ),
    ]
}

fn store(s: &mut Session, p: &Params, changes: &Changes) -> Result<()> {
    if *changes == Changes::default() {
        s.settings_mut().clear_reserved(Reserved::Languages);
        return Ok(());
    }
    s.settings_mut().set_reserved(Reserved::Languages, changes).map_err(|e| p.bad(e.to_string()))
}

fn shown(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(40).collect()
}

fn unknown(p: &Params, id: &str) -> EngineError {
    p.bad(format!("there is no language `{}`; settings.listLanguages names them", shown(id)))
}

/// What a command gives of a language.
struct Given {
    name: Option<String>,
    own_name: Option<String>,
    script: Option<String>,
    letters: Option<Vec<String>>,
    marks: Option<Vec<String>>,
}

/// The letters at `key`, composed, each once.
fn checked_letters(p: &Params, key: &str) -> Result<Option<Vec<String>>> {
    let Some(given) = p.opt_strings(key)? else { return Ok(None) };
    if given.len() > MAX_LETTERS {
        return Err(p.bad(format!("`{key}` holds at most {MAX_LETTERS}")));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(given.len());
    for text in given {
        let Some(letter) = letter(text) else {
            return Err(p.bad(format!("one of `{key}` has from 1 to {MAX_LETTER_CHARS} characters and no spaces: `{}`", shown(text))));
        };
        if seen.insert(letter.clone()) {
            out.push(letter);
        }
    }
    Ok(Some(out))
}

fn checked_name(p: &Params, key: &str) -> Result<Option<String>> {
    match p.opt_str(key)? {
        Some(name) if !is_name(name) => Err(p.bad(format!("`{key}` must have from 1 to {MAX_NAME_CHARS} characters"))),
        name => Ok(name.map(|n| n.trim().to_string())),
    }
}

impl Given {
    fn read(p: &Params, data: &GlyphData) -> Result<Given> {
        let own_name = match p.opt_str("ownName")? {
            Some("") => Some(String::new()),
            _ => checked_name(p, "ownName")?,
        };
        let script = p.opt_str("script")?;
        if let Some(script) = script
            && !data.has_script(script)
            && !built_in().iter().any(|l| l.script == script)
        {
            return Err(p.bad(format!("the glyph data has no script `{}`; ids look like latin or cyrillic", shown(script))));
        }
        let marks = checked_letters(p, "marks")?;
        let is_mark = |c: char| matches!(data.general_category(u32::from(c)), GeneralCategory::Mn | GeneralCategory::Me | GeneralCategory::Mc);
        if let Some(wrong) = marks.iter().flatten().find(|m| !m.chars().all(is_mark)) {
            return Err(p.bad(format!("`{}` is not a mark", shown(wrong))));
        }
        let given = Given {
            name: checked_name(p, "name")?,
            own_name,
            script: script.map(str::to_string),
            letters: checked_letters(p, "letters")?,
            // A letter with several marks gives each of them.
            marks: marks.map(|m| m.iter().flat_map(|m| m.chars()).collect::<BTreeSet<char>>().into_iter().map(String::from).collect()),
        };
        Ok(given)
    }

    fn is_empty(&self) -> bool {
        self.name.is_none() && self.own_name.is_none() && self.script.is_none() && self.letters.is_none() && self.marks.is_none()
    }
}

/// The marks of `given` that are not in `known`.
fn besides(given: Vec<String>, known: &[u32]) -> Vec<String> {
    given.into_iter().filter(|m| !m.chars().all(|c| known.contains(&u32::from(c)))).collect()
}

/// Puts what is given into a language of the user's own.
fn put_own(own: &mut Own, given: Given, data: &GlyphData) {
    if let Some(name) = given.name {
        own.name = name;
    }
    if let Some(own_name) = given.own_name {
        own.own_name = own_name;
    }
    if let Some(script) = given.script {
        own.script = script;
    }
    if let Some(letters) = given.letters {
        own.letters = with_capitals(&letters).into_iter().collect();
    }
    if let Some(marks) = given.marks {
        let characters: Vec<u32> = own.letters.iter().flat_map(|l| l.chars()).map(u32::from).collect();
        own.marks = besides(marks, &marks_of(data, &characters));
    }
}

/// Puts what is given into the correction of a built-in language.
fn put_correction(correction: &mut Correction, built_in: &Language, given: Given, data: &GlyphData) {
    if let Some(name) = given.name {
        correction.name = (name != built_in.name).then_some(name);
    }
    if let Some(own_name) = given.own_name {
        correction.own_name = (own_name != built_in.own_name).then_some(own_name);
    }
    if let Some(script) = given.script {
        correction.script = (script != built_in.script).then_some(script);
    }
    if let Some(letters) = given.letters {
        let wanted = with_capitals(&letters);
        let now = letters_of(built_in);
        // A character that is only part of a letter need not be given beside it.
        let parts: BTreeSet<String> = wanted.iter().filter(|l| l.chars().nth(1).is_some()).flat_map(|l| l.chars()).map(String::from).collect();
        correction.added = wanted.difference(&now).cloned().collect();
        correction.taken_out = now.difference(&wanted).filter(|l| !parts.contains(*l)).cloned().collect();
    }
    if let Some(marks) = given.marks {
        correction.marks.clear();
        correction.marks = besides(marks, &corrected(built_in, correction, data).marks);
    }
}

fn built_in_language(id: &str) -> Option<&'static Language> {
    built_in().iter().find(|language| language.id == id)
}

fn signs(characters: &[u32]) -> Vec<String> {
    characters.iter().filter_map(|c| char::from_u32(*c)).map(String::from).collect()
}

fn row(entry: &Entry, letters: bool, coverage: Option<&Coverage>) -> Value {
    let mut row = serde_json::Map::new();
    let texts = [("id", &entry.id), ("name", &entry.name), ("ownName", &entry.own_name), ("script", &entry.script)];
    row.extend(texts.map(|(key, text)| (key.to_string(), json!(text))));
    row.insert("builtIn".into(), json!(entry.built_in));
    row.insert("changed".into(), json!(entry.changed));
    if letters {
        let with = |characters: &[u32], sequences: &[String]| -> Value {
            let mut all = signs(characters);
            all.extend(sequences.iter().cloned());
            json!(all)
        };
        row.insert("letters".into(), with(&entry.characters, &entry.sequences));
        row.insert("marks".into(), with(&entry.marks, &[]));
        row.insert("freeMarks".into(), with(&entry.free_marks, &[]));
        row.insert("extra".into(), with(&entry.extra, &entry.extra_sequences));
        row.insert("figures".into(), with(&entry.figures, &[]));
        row.insert("punctuation".into(), with(&entry.punctuation, &[]));
    }
    if let Some(c) = coverage {
        let lacks: Vec<u32> = c.missing.iter().copied().take(MAX_LACKS).collect();
        row.insert("covered".into(), json!(c.covered()));
        row.insert("needs".into(), json!(c.needs));
        row.insert("missing".into(), json!(c.missing.len()));
        row.insert("lacks".into(), json!(signs(&lacks)));
    }
    Value::Object(row)
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.listLanguages", v)?;
    let (id, script) = (p.opt_str("language")?, p.opt_str("script")?);
    let find = p.opt_str("find")?.map(folded).unwrap_or_default();
    let letters = p.bool_or("letters", false)?;
    let languages = s.languages()?;
    if let Some(id) = id
        && !languages.iter().any(|l| l.id == id)
    {
        return Err(unknown(&p, id));
    }
    let wanted = |l: &Entry| id.is_none_or(|id| l.id == id) && script.is_none_or(|script| l.script == script) && finds(l, &find);
    let rows: Vec<Value> = if p.bool_or("font", false)? {
        let coverage = s.language_coverage()?;
        coverage.iter().filter_map(|c| Some((languages.get(c.at)?, c))).filter(|(l, _)| wanted(l)).map(|(l, c)| row(l, letters, Some(c))).collect()
    } else {
        let mut chosen: Vec<&Entry> = languages.iter().filter(|l| wanted(l)).collect();
        chosen.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        chosen.into_iter().map(|l| row(l, letters, None)).collect()
    };
    Ok(json!({ "languages": rows }))
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.addLanguage", v)?;
    let data = s.glyph_data_without_document()?;
    let given = Given::read(&p, &data)?;
    let mut changes = changes(s.settings());
    if changes.own.len() >= MAX_OWN_LANGUAGES {
        return Err(p.bad(format!("there are at most {MAX_OWN_LANGUAGES} languages of your own")));
    }
    // One of the first MAX_OWN_LANGUAGES + 1 numbers is free.
    let id = (1..=MAX_OWN_LANGUAGES + 1).map(|n| format!("own-{n}")).find(|id| changes.own.iter().all(|own| own.id != *id));
    let id = id.ok_or_else(|| p.bad("there is no room for another language"))?;
    let mut own = Own { id: id.clone(), name: NEW_LANGUAGE.to_string(), ..Own::default() };
    put_own(&mut own, given, &data);
    changes.own.push(own);
    store(s, &p, &changes)?;
    Ok(json!({ "language": id }))
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.setLanguage", v)?;
    let id = p.str("language")?;
    let data = s.glyph_data_without_document()?;
    let given = Given::read(&p, &data)?;
    if given.is_empty() {
        return Err(p.bad("give `name`, `ownName`, `script`, `letters` or `marks`"));
    }
    let mut changes = changes(s.settings());
    if let Some(built_in) = built_in_language(id) {
        let mut correction = changes.corrected.remove(id).unwrap_or_default();
        put_correction(&mut correction, built_in, given, &data);
        if corrected(built_in, &correction, &data) != *built_in {
            if changes.corrected.len() >= MAX_CORRECTED {
                return Err(p.bad(format!("at most {MAX_CORRECTED} built-in languages can be corrected")));
            }
            changes.corrected.insert(id.to_string(), correction);
        }
    } else {
        let own = changes.own.iter_mut().find(|own| own.id == id).ok_or_else(|| unknown(&p, id))?;
        put_own(own, given, &data);
    }
    store(s, &p, &changes)?;
    Ok(json!({ "language": id }))
}

fn remove(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.removeLanguage", v)?;
    let id = p.str("language")?;
    if built_in_language(id).is_some() {
        return Err(p.bad("a built-in language cannot be removed; settings.resetLanguages takes back what you changed"));
    }
    let mut changes = changes(s.settings());
    let at = changes.own.iter().position(|own| own.id == id).ok_or_else(|| unknown(&p, id))?;
    changes.own.remove(at);
    let next = changes.own.get(at).or(changes.own.last()).map(|own| own.id.clone());
    let next = next.or_else(|| first_by_name(s)).unwrap_or_default();
    store(s, &p, &changes)?;
    Ok(json!({ "language": next }))
}

/// The built-in language that comes first by name.
fn first_by_name(s: &Session) -> Option<String> {
    let languages = s.languages().ok()?;
    languages.iter().filter(|l| l.built_in).min_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id))).map(|l| l.id.clone())
}

fn reset(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.resetLanguages", v)?;
    let id = p.opt_str("language")?;
    let mut changes = changes(s.settings());
    match id {
        Some(id) if built_in_language(id).is_none() => return Err(unknown(&p, id)),
        Some(id) => {
            changes.corrected.remove(id);
        }
        None => changes.corrected.clear(),
    }
    store(s, &p, &changes)?;
    let next = id.map(str::to_string).or_else(|| first_by_name(s)).unwrap_or_default();
    Ok(json!({ "language": next }))
}
