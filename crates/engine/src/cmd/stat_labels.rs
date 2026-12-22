//! `font.statLabels.list` and `font.statLabels.set`: the names for combinations of axis values,
//! written as `STAT` axis value format 4 and as a designspace's `<labels>`.
//!
//! Rows: `font.statLabels.list`, `font.statLabels.set`.

use std::sync::Arc;

use glyphcraft_model::axes::mapping;
use glyphcraft_model::{Font, LangName, LocationLabel, MAX_LOCATION_LABELS, MAX_NAME_LEN};
use serde_json::{Map, Value, json};

use super::*;
use crate::params::Params;

/// Most translated names one label keeps.
const MAX_LABEL_NAMES: usize = 100;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.statLabels.list",
            "List STAT Location Labels",
            [],
            None,
            "{} → {labels: [{name, location: {tag: user value}, elidable, olderSibling, names: {language: name}}]}: the names for combinations of axis values; an axis a label leaves out sits at its default",
            has_doc,
            list
        ),
        cmd!(
            "font.statLabels.set",
            "Set STAT Location Label",
            [],
            None,
            "{name: the label to add or change, newName?, location?: {axis tag: user value} (replaces the label's location), elidable?: bool, olderSibling?: bool, names?: {BCP 47 language tag: name} (replaces the translations), remove?: bool} → {labels}, as font.statLabels.list gives them",
            has_doc,
            set
        ),
    ]
}

fn labels_json(font: &Font) -> Value {
    let labels: Vec<Value> = font
        .info
        .location_labels
        .iter()
        .map(|l| {
            let location: Map<String, Value> = l.location.iter().map(|(t, v)| (t.clone(), json!(v))).collect();
            let names: Map<String, Value> = l.names.iter().map(|n| (n.language.clone(), json!(n.name))).collect();
            json!({"name": l.name, "location": location, "elidable": l.elidable, "olderSibling": l.older_sibling, "names": names})
        })
        .collect();
    json!({ "labels": labels })
}

fn list(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("font.statLabels.list", v)?;
    Ok(labels_json(s.font()?))
}

fn checked_name<'a>(p: &Params, key: &str, name: &'a str) -> Result<&'a str> {
    if name.trim().is_empty() {
        return Err(p.bad(format!("`{key}` is empty")));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(p.bad(format!("`{key}` has more than {MAX_NAME_LEN} characters")));
    }
    Ok(name)
}

fn location_param(p: &Params, font: &Font) -> Result<Option<Vec<(String, f64)>>> {
    let Some(object) = p.opt_object("location")? else { return Ok(None) };
    let mut out = Vec::with_capacity(object.len().min(font.axes.len()));
    for (tag, value) in object {
        let Some(i) = font.axes.iter().position(|a| a.tag == *tag) else {
            return Err(p.bad(format!("`location`: the font has no axis `{tag}`")));
        };
        let Some(value) = value.as_f64().filter(|v| v.is_finite()) else {
            return Err(p.bad(format!("`location`: `{tag}` must be a number")));
        };
        let map = mapping(font, i);
        if !(map.minimum()..=map.maximum()).contains(&value) {
            return Err(p.bad(format!("`location`: {value} is outside `{tag}`, which runs from {} to {}", map.minimum(), map.maximum())));
        }
        out.push((tag.clone(), value));
    }
    // In axis order, as a designspace and the table list them.
    out.sort_by_key(|(t, _)| font.axes.iter().position(|a| a.tag == *t));
    Ok(Some(out))
}

fn names_param(p: &Params) -> Result<Option<Vec<LangName>>> {
    let Some(object) = p.opt_object("names")? else { return Ok(None) };
    if object.len() > MAX_LABEL_NAMES {
        return Err(p.bad(format!("`names` has more than {MAX_LABEL_NAMES} languages")));
    }
    let mut out = Vec::with_capacity(object.len());
    for (language, name) in object {
        let language = checked_name(p, "names", language)?;
        let Some(name) = name.as_str() else { return Err(p.bad(format!("`names`: `{language}` must be a text"))) };
        out.push(LangName { language: language.to_string(), name: checked_name(p, "names", name)?.to_string() });
    }
    Ok(Some(out))
}

fn opt_flag(p: &Params, key: &str) -> Result<Option<bool>> {
    match p.get(key) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(other) => Err(p.bad(format!("`{key}` must be true or false, found {other}"))),
    }
}

fn set(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.statLabels.set", v)?;
    let name = checked_name(&p, "name", p.str("name")?)?;
    let font = s.font()?;
    let at = font.info.location_labels.iter().position(|l| l.name == name);
    if p.bool_or("remove", false)? {
        let Some(at) = at else { return Err(p.bad(format!("there is no label `{name}`"))) };
        s.edit("Remove STAT Label", |font| {
            let labels = &mut Arc::make_mut(&mut font.info).location_labels;
            if at < labels.len() {
                labels.remove(at);
            }
            Ok(())
        })?;
        return Ok(labels_json(s.font()?));
    }
    if font.axes.is_empty() {
        return Err(p.bad("the font has no axes"));
    }
    if at.is_none() && font.info.location_labels.len() >= MAX_LOCATION_LABELS {
        return Err(p.bad(format!("the font already has {MAX_LOCATION_LABELS} labels")));
    }
    let mut label = at
        .and_then(|i| font.info.location_labels.get(i))
        .cloned()
        .unwrap_or_else(|| LocationLabel { name: name.to_string(), ..LocationLabel::default() });
    if let Some(new) = p.opt_str("newName")? {
        let new = checked_name(&p, "newName", new)?;
        if new != name && font.info.location_labels.iter().any(|l| l.name == new) {
            return Err(p.bad(format!("there is already a label `{new}`")));
        }
        label.name = new.to_string();
    }
    if let Some(location) = location_param(&p, font)? {
        label.location = location;
    }
    if let Some(elidable) = opt_flag(&p, "elidable")? {
        label.elidable = elidable;
    }
    if let Some(older) = opt_flag(&p, "olderSibling")? {
        label.older_sibling = older;
    }
    if let Some(names) = names_param(&p)? {
        label.names = names;
    }
    if at.and_then(|i| font.info.location_labels.get(i)) != Some(&label) {
        s.edit("Set STAT Label", |font| {
            let labels = &mut Arc::make_mut(&mut font.info).location_labels;
            match at.and_then(|i| labels.get_mut(i)) {
                Some(slot) => *slot = label,
                None => labels.push(label),
            }
            Ok(())
        })?;
    }
    Ok(labels_json(s.font()?))
}
