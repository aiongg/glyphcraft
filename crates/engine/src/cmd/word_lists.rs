//! The word lists headless: list, add, change, remove and bring back the lists of words letters are looked at in
//! (`crate::word_lists`). The settings keep what differs from the built-in lists (`words.lists`); each command checks
//! the limits and stores all of it or nothing. The commands that change something answer with `list`, the id of the
//! list to look at next.

use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;
use crate::settings::Reserved;
use crate::word_lists::{
    Changes, MAX_NAME_CHARS, MAX_OWN_LISTS, MAX_WORD_CHARS, MAX_WORDS, NEW_LIST, OwnList, all, built_in, changes, is_name, is_word,
};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "settings.listWordLists",
            "List Word Lists",
            [],
            None,
            "{} the lists of words letters are looked at in, the built-in ones by language and the user's own. The id of a built-in list is its language code. A changed list has other words than the built-in ones, a removed one is not offered → {lists: [{id, name, ownName, words, builtIn: bool, changed: bool, removed: bool}]}",
            always,
            list
        ),
        cmd!(
            "settings.addWordList",
            "Add Word List",
            [],
            None,
            "{name?: string, words?: [string]} add a word list of the user's own; without a name it is called New List. At most 100 lists of 5,000 words; a word holds no spaces and at most 64 characters, a name at most 64 → {list: id of the new list}",
            always,
            add
        ),
        cmd!(
            "settings.setWordList",
            "Change Word List",
            [],
            None,
            "{list: id, words?: [string], name?: string (for a list of the user's own)} replace the words of a list, its name, or both; a word given twice is kept once. A built-in list keeps the words given here until settings.resetWordLists → {list}",
            always,
            set
        ),
        cmd!(
            "settings.removeWordList",
            "Remove Word List",
            [],
            None,
            "{list: id} delete a list of the user's own, or stop offering a built-in one until settings.resetWordLists → {list: id of the list that takes its place}",
            always,
            remove
        ),
        cmd!(
            "settings.resetWordLists",
            "Restore Built-in Word Lists",
            [],
            None,
            "{list?: id of a built-in list (default: all of them)} bring back a built-in list with its own words. The user's own lists stay → {list}",
            always,
            reset
        ),
    ]
}

fn store(s: &mut Session, p: &Params, changes: &Changes) -> Result<()> {
    if *changes == Changes::default() {
        s.settings_mut().clear_reserved(Reserved::WordLists);
        return Ok(());
    }
    s.settings_mut().set_reserved(Reserved::WordLists, changes).map_err(|e| p.bad(e.to_string()))
}

/// The words at `words`, each once.
fn checked_words(p: &Params) -> Result<Option<Vec<String>>> {
    let Some(given) = p.opt_strings("words")? else { return Ok(None) };
    if given.len() > MAX_WORDS {
        return Err(p.bad(format!("a list holds at most {MAX_WORDS} words")));
    }
    if let Some(wrong) = given.iter().find(|word| !is_word(word)) {
        let shown: String = wrong.chars().filter(|c| !c.is_control()).take(40).collect();
        return Err(p.bad(format!("a word has from 1 to {MAX_WORD_CHARS} characters and no spaces: `{shown}`")));
    }
    let mut seen = std::collections::HashSet::new();
    Ok(Some(given.into_iter().filter(|word| seen.insert(*word)).map(str::to_string).collect()))
}

fn checked_name<'a>(p: &Params<'a>) -> Result<Option<&'a str>> {
    match p.opt_str("name")? {
        Some(name) if !is_name(name) => Err(p.bad(format!("`name` must have from 1 to {MAX_NAME_CHARS} characters"))),
        name => Ok(name),
    }
}

/// The built-in words of the list `id`.
fn built_in_words(id: &str) -> Option<&'static [String]> {
    built_in().iter().find(|list| list.id == id).map(|list| list.words.as_slice())
}

fn unknown(p: &Params, id: &str) -> EngineError {
    let shown: String = id.chars().take(40).collect();
    p.bad(format!("there is no word list `{shown}`; settings.listWordLists names them"))
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("settings.listWordLists", v)?;
    let lists: Vec<Value> = all(s.settings())
        .iter()
        .map(|l| {
            json!({
                "id": l.id, "name": l.name, "ownName": l.own_name, "words": l.words,
                "builtIn": l.built_in, "changed": l.changed, "removed": l.removed,
            })
        })
        .collect();
    Ok(json!({ "lists": lists }))
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.addWordList", v)?;
    let name = checked_name(&p)?.unwrap_or(NEW_LIST).to_string();
    let words = checked_words(&p)?.unwrap_or_default();
    let mut changes = changes(s.settings());
    if changes.own.len() >= MAX_OWN_LISTS {
        return Err(p.bad(format!("there are at most {MAX_OWN_LISTS} word lists of your own")));
    }
    // One of the first MAX_OWN_LISTS + 1 numbers is free.
    let id = (1..=MAX_OWN_LISTS + 1).map(|n| format!("own-{n}")).find(|id| changes.own.iter().all(|own| own.id != *id));
    let id = id.ok_or_else(|| p.bad("there is no room for another word list"))?;
    changes.own.push(OwnList { id: id.clone(), name, words });
    store(s, &p, &changes)?;
    Ok(json!({ "list": id }))
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.setWordList", v)?;
    let id = p.str("list")?;
    let (name, words) = (checked_name(&p)?, checked_words(&p)?);
    if name.is_none() && words.is_none() {
        return Err(p.bad("give `words`, `name` or both"));
    }
    let mut changes = changes(s.settings());
    if let Some(built_in) = built_in_words(id) {
        if name.is_some() {
            return Err(p.bad("a built-in list keeps its name"));
        }
        let words = words.unwrap_or_default();
        if words == built_in {
            changes.words.remove(id);
        } else {
            changes.words.insert(id.to_string(), words);
        }
    } else {
        let own = changes.own.iter_mut().find(|own| own.id == id).ok_or_else(|| unknown(&p, id))?;
        if let Some(name) = name {
            own.name = name.to_string();
        }
        if let Some(words) = words {
            own.words = words;
        }
    }
    store(s, &p, &changes)?;
    Ok(json!({ "list": id }))
}

fn remove(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.removeWordList", v)?;
    let id = p.str("list")?;
    let mut changes = changes(s.settings());
    let next = if built_in_words(id).is_some() {
        // It stays in the Settings window, where one brings it back.
        if !changes.removed.iter().any(|removed| removed == id) {
            changes.removed.push(id.to_string());
        }
        id.to_string()
    } else {
        let at = changes.own.iter().position(|own| own.id == id).ok_or_else(|| unknown(&p, id))?;
        changes.own.remove(at);
        let next = changes.own.get(at).or(changes.own.last()).map(|own| own.id.clone());
        next.or_else(|| built_in().last().map(|list| list.id.clone())).unwrap_or_default()
    };
    store(s, &p, &changes)?;
    Ok(json!({ "list": next }))
}

fn reset(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.resetWordLists", v)?;
    let id = p.opt_str("list")?;
    let mut changes = changes(s.settings());
    match id {
        Some(id) if built_in_words(id).is_none() => return Err(unknown(&p, id)),
        Some(id) => {
            changes.words.remove(id);
            changes.removed.retain(|removed| removed != id);
        }
        None => {
            changes.words.clear();
            changes.removed.clear();
        }
    }
    store(s, &p, &changes)?;
    let first = || built_in().first().map(|list| list.id.as_str());
    Ok(json!({ "list": id.or_else(first) }))
}
