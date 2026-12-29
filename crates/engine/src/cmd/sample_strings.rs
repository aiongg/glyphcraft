//! The Sample Strings settings headless: list, add, remove, rename, set and reset the groups of sample strings stored as
//! `sampleStrings.groups` (`crate::sample_strings`). Each command reads the groups the settings hold (the built-in
//! ones while none are stored), checks the limits, and stores the whole list or nothing. They answer with the groups
//! after the change and `group`, the index the Settings window shows next.

use serde::Deserialize;
use serde_json::{Value, json};

use super::*;
use crate::params::Params;
use crate::sample_strings::{Group, MAX_GROUPS, MAX_NAME_CHARS, MAX_STRING_BYTES, MAX_STRINGS, NEW_GROUP, default_groups, groups};
use crate::settings::Reserved;
use crate::word_lists::{Changes, MAX_ORDERED, MAX_OWN_LISTS, MAX_WORDS, is_name, is_word};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "settings.listSampleStrings",
            "List Sample Strings",
            [],
            None,
            "{} the groups of sample strings, the built-in ones while none are stored → {groups: [{name, strings}], builtIn: bool, resettable: whether settings.resetSampleStrings would change them}",
            always,
            list
        ),
        cmd!(
            "settings.addSampleStringGroup",
            "Add Group",
            [],
            None,
            "{name?: string, strings?: [string]} append a sample-string group (the Sample Strings section's plus button); without a name it is called New Group (New Group 2, 3… when taken); a name another group has is refused. At most 256 groups and 10,000 strings over all groups; a string holds at most 4,096 bytes and a name 128 characters → {groups, group: index of the new group}",
            always,
            add
        ),
        cmd!(
            "settings.removeSampleStringGroup",
            "Remove Group",
            [],
            None,
            "{group: name | index} delete a sample-string group with all its strings (the minus button) → {groups, group: the index that takes its place, or the last}",
            always,
            remove
        ),
        cmd!(
            "settings.renameSampleStringGroup",
            "Rename Group",
            [],
            None,
            "{group: name | index, name: string} give a sample-string group another name (the section's Name field); the limits are those of Add Group, and a name another group has is refused → {groups, group}",
            always,
            rename
        ),
        cmd!(
            "settings.setSampleStrings",
            "Set Sample Strings",
            [],
            None,
            "{group: name | index, strings: [string]} replace the strings of one group (the section's text field, one string per line); the limits are those of Add Group → {groups, group}",
            always,
            set
        ),
        cmd!(
            "settings.restoreTextLists",
            "Restore Text Lists",
            [],
            None,
            "{sampleStrings?: [{name, strings}] | null, wordLists?: object | null} put back the groups of sample strings and the word lists as settings.get read sampleStrings.groups and words.lists before (null: the built-in ones): how the Settings window takes a change back, and keeps the lists in the order they were dragged into (the order of `sampleStrings`, and `wordLists.order`, the ids of the word lists) → {}",
            always,
            restore
        ),
        cmd!(
            "settings.resetSampleStrings",
            "Default",
            [],
            None,
            "{} restore the built-in sample strings, removing the groups added → {groups, group: 0}",
            always,
            reset
        ),
    ]
}

fn groups_json(groups: &[Group]) -> Value {
    Value::Array(groups.iter().map(|g| json!({"name": g.name, "strings": g.strings})).collect())
}

fn answer(groups: &[Group], group: usize) -> Value {
    json!({ "groups": groups_json(groups), "group": group })
}

fn store(s: &mut Session, p: &Params, groups: &[Group]) -> Result<()> {
    let list: Vec<Value> = groups.iter().map(|g| json!({"name": g.name, "strings": g.strings})).collect();
    s.settings_mut().set_reserved(Reserved::SampleStrings, &list).map_err(|e| p.bad(e.to_string()))
}

/// Stores both lists as they were read before, within the limits of the commands that write them.
fn restore(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.restoreTextLists", v)?;
    let groups = v.get("sampleStrings").map(|value| (value, checked_stored_groups(value)));
    let words = v.get("wordLists").map(|value| (value, checked_stored_words(value)));
    if groups.as_ref().is_some_and(|(_, fits)| !fits) || words.as_ref().is_some_and(|(_, fits)| !fits) {
        return Err(p.bad("these are not lists as the settings keep them"));
    }
    let mut after = s.settings().clone();
    for (r, value) in [(Reserved::SampleStrings, groups), (Reserved::WordLists, words)] {
        match value {
            Some((Value::Null, _)) => after.clear_reserved(r),
            Some((value, _)) => after.set_reserved(r, value).map_err(|e| p.bad(e.to_string()))?,
            None => {}
        }
    }
    *s.settings_mut() = after;
    Ok(json!({}))
}

fn checked_stored_groups(value: &Value) -> bool {
    let Some(groups) = value.as_array() else { return value.is_null() };
    let mut count = 0usize;
    let fits = |group: &Value| {
        let name = group.get("name").and_then(Value::as_str);
        let Some(strings) = group.get("strings").and_then(Value::as_array) else { return false };
        count = count.saturating_add(strings.len());
        name.is_some_and(|name| name.chars().count() <= MAX_NAME_CHARS)
            && strings.iter().all(|one| one.as_str().is_some_and(|one| one.len() <= MAX_STRING_BYTES))
    };
    groups.len() <= MAX_GROUPS && groups.iter().all(fits) && count <= MAX_STRINGS
}

fn checked_stored_words(value: &Value) -> bool {
    if value.is_null() {
        return true;
    }
    let Ok(changes) = Changes::deserialize(value) else { return false };
    let words = |list: &Vec<String>| list.len() <= MAX_WORDS && list.iter().all(|word| is_word(word));
    changes.own.len() <= MAX_OWN_LISTS
        && changes.order.len() <= MAX_ORDERED
        && changes.own.iter().all(|own| !own.id.is_empty() && is_name(&own.name) && words(&own.words))
        && changes.words.values().all(words)
}

/// The strings at `key`, within the limits; `left` is how many strings the other groups leave room for.
fn checked_strings(p: &Params, key: &str, left: usize) -> Result<Option<Vec<String>>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    if list.len() > left {
        return Err(p.bad(format!("the sample strings hold at most {MAX_STRINGS} strings; {left} more fit")));
    }
    let strings = p.opt_strings(key)?.unwrap_or_default();
    if let Some(long) = strings.iter().find(|s| s.len() > MAX_STRING_BYTES) {
        let shown: String = long.chars().take(40).collect();
        return Err(p.bad(format!("a sample string holds at most {MAX_STRING_BYTES} bytes: `{shown}…`")));
    }
    Ok(Some(strings.into_iter().map(str::to_string).collect()))
}

/// The group `group` names, by name or index.
fn group_index(p: &Params, groups: &[Group]) -> Result<usize> {
    match p.get("group") {
        Some(Value::String(name)) => {
            // Stored settings can hold one name twice: then only the index says which is meant.
            let mut named = groups.iter().enumerate().filter(|(_, g)| g.name == *name).map(|(i, _)| i);
            match (named.next(), named.next()) {
                (Some(at), None) => Ok(at),
                (Some(_), Some(_)) => Err(p.bad(format!("several sample-string groups are called `{name}`; give the index of one"))),
                _ => Err(p.bad(format!("there is no sample-string group `{name}`"))),
            }
        }
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .filter(|i| *i < groups.len())
            .ok_or_else(|| p.bad(format!("`group` must be below {}, the number of groups", groups.len()))),
        _ => Err(p.bad("give `group`, a group's name or index")),
    }
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("settings.listSampleStrings", v)?;
    let built_in = !matches!(s.settings().reserved::<Value>(Reserved::SampleStrings), Ok(Some(Value::Array(_))));
    let all = groups(s.settings());
    let resettable = !built_in && with_built_in(&all) != all;
    Ok(json!({ "groups": groups_json(&all), "builtIn": built_in, "resettable": resettable }))
}

fn add(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.addSampleStringGroup", v)?;
    let mut all = groups(s.settings());
    if all.len() >= MAX_GROUPS {
        return Err(p.bad(format!("there are at most {MAX_GROUPS} sample-string groups")));
    }
    let used: usize = all.iter().map(|g| g.strings.len()).sum();
    let name = match p.opt_str("name")? {
        Some(name) => {
            checked_name(&p, name)?;
            refuse_taken(&p, &all, None, name)?;
            name.to_string()
        }
        None => free_name(&all, NEW_GROUP),
    };
    let strings = checked_strings(&p, "strings", MAX_STRINGS.saturating_sub(used))?.unwrap_or_default();
    all.push(Group { name, strings });
    store(s, &p, &all)?;
    Ok(answer(&all, all.len().saturating_sub(1)))
}

fn remove(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.removeSampleStringGroup", v)?;
    let mut all = groups(s.settings());
    let at = group_index(&p, &all)?;
    all.remove(at);
    store(s, &p, &all)?;
    Ok(answer(&all, at.min(all.len().saturating_sub(1))))
}

/// Refuses a name a group other than `own` has: commands address a group by its name, so no two share one.
fn refuse_taken(p: &Params, groups: &[Group], own: Option<usize>, name: &str) -> Result<()> {
    if groups.iter().enumerate().any(|(i, g)| Some(i) != own && g.name == name) {
        return Err(p.bad(format!("there is already a sample-string group `{name}`")));
    }
    Ok(())
}

/// `base`, or the first of `base 2`, `base 3`… that no group has.
fn free_name(groups: &[Group], base: &str) -> String {
    let taken = |name: &str| groups.iter().any(|g| g.name == name);
    if !taken(base) {
        return base.to_string();
    }
    (2..=groups.len().saturating_add(1)).map(|n| format!("{base} {n}")).find(|name| !taken(name)).unwrap_or_else(|| base.to_string())
}

/// `name` when it can name a group.
fn checked_name<'a>(p: &Params, name: &'a str) -> Result<&'a str> {
    if name.trim().is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(p.bad(format!("`name` must be from 1 to {MAX_NAME_CHARS} characters")));
    }
    Ok(name)
}

fn rename(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.renameSampleStringGroup", v)?;
    let mut all = groups(s.settings());
    let at = group_index(&p, &all)?;
    let name = checked_name(&p, p.opt_str("name")?.ok_or_else(|| p.bad("give `name`, the new name"))?)?;
    refuse_taken(&p, &all, Some(at), name)?;
    if let Some(g) = all.get_mut(at) {
        g.name = name.to_string();
    }
    store(s, &p, &all)?;
    Ok(answer(&all, at))
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.setSampleStrings", v)?;
    let mut all = groups(s.settings());
    let at = group_index(&p, &all)?;
    let others: usize = all.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, g)| g.strings.len()).sum();
    let strings = checked_strings(&p, "strings", MAX_STRINGS.saturating_sub(others))?.ok_or_else(|| p.bad("give `strings`, a list of strings"))?;
    if let Some(g) = all.get_mut(at) {
        g.strings = strings;
    }
    store(s, &p, &all)?;
    Ok(answer(&all, at))
}

/// The built-in groups as they come with the app, and after them the groups of `all` that have none of their names.
fn with_built_in(all: &[Group]) -> Vec<Group> {
    let mut kept = default_groups();
    let own: Vec<Group> = all.iter().filter(|g| kept.iter().all(|b| b.name != g.name)).cloned().collect();
    kept.extend(own);
    kept
}

fn reset(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("settings.resetSampleStrings", v)?;
    let all = with_built_in(&groups(s.settings()));
    if all == default_groups() {
        s.settings_mut().clear_reserved(Reserved::SampleStrings);
    } else {
        if all.len() > MAX_GROUPS || all.iter().map(|g| g.strings.len()).sum::<usize>() > MAX_STRINGS {
            return Err(p.bad("there is no room for the built-in groups beside your own; remove one of yours first"));
        }
        store(s, &p, &all)?;
    }
    Ok(answer(&all, 0))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Group, Params, default_groups, group_index, with_built_in};

    #[test]
    fn a_reset_keeps_the_groups_of_ones_own() {
        let mut all = default_groups();
        all.remove(0);
        all.iter_mut().for_each(|g| g.strings.clear());
        let own = Group { name: "Mine".into(), strings: vec!["abc".into()] };
        all.insert(1, own.clone());
        let mut expected = default_groups();
        expected.push(own);
        assert_eq!(with_built_in(&all), expected);
    }

    #[test]
    fn a_name_that_several_groups_have_picks_none_of_them() {
        let group = |name: &str| Group { name: name.into(), strings: Vec::new() };
        let groups = [group("Twice"), group("Once"), group("Twice")];
        let at = |v: serde_json::Value| Params::new("settings.removeSampleStringGroup", &v).and_then(|p| group_index(&p, &groups)).ok();
        assert_eq!(at(json!({"group": "Twice"})), None);
        assert_eq!(at(json!({"group": "Once"})), Some(1));
        assert_eq!(at(json!({"group": 2})), Some(2));
    }
}
