//! Closing with unsaved work, as a query (`app.closePlan`): which open documents and projects a close or a quit has to
//! ask about, in the order the window asks, and which close without a question. The answer loop (Save, Don't Save,
//! Apply to All, the save picker) stays with the caller, which then saves or passes the documents it gives up in
//! `file.close`'s `discard` list. Ported from the window's `app/close.rs`, which keeps its copy until the new UI
//! replaces it.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::*;
use crate::model::SourceFormat;
use crate::params::Params;

/// Most ids one list may name.
const MAX_IDS: usize = 100_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "app.closePlan",
        "Get Close Plan",
        [],
        None,
        "{purpose: \"quit\" | \"close\", documents?: [document id] (the fonts to close; default: the active one for close, every open font for quit), projects?: [project id] (the projects to close; default: none for close, every open project for quit)} → {ask: [{document: id, kind: \"font\" | \"project\", title, needsPath: bool}], free: [{document: id, kind}]}: what closing asks about first. `ask` lists the fonts, then the projects, with unsaved changes, in the order they were opened; `needsPath` says saving it needs a file chosen first (never saved, or saved in a format Save cannot write back, such as a compiled font). `free` lists the others, which close without a question. A font with unsaved changes closes with `file.close` and `discard` naming it, or once saved",
        always,
        close_plan
    )]
}

/// The ids a list parameter names, or `None` without it.
fn ids(p: &Params, key: &str) -> Result<Option<BTreeSet<u64>>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    if list.len() > MAX_IDS {
        return Err(p.bad(format!("`{key}` holds {} ids; at most {MAX_IDS} are allowed", list.len())));
    }
    list.iter().map(|v| v.as_u64().ok_or_else(|| p.bad(format!("`{key}` holds ids; `{v}` is not one")))).collect::<Result<_>>().map(Some)
}

fn close_plan(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("app.closePlan", v)?;
    let quit = match p.str("purpose")? {
        "quit" => true,
        "close" => false,
        other => return Err(p.bad(format!("`purpose` is \"quit\" or \"close\", not \"{other}\""))),
    };
    let fonts = ids(&p, "documents")?;
    let projects = ids(&p, "projects")?;
    for id in fonts.iter().flatten() {
        if !s.documents().iter().any(|d| d.id == *id) {
            return Err(p.bad(format!("there is no open document {id}")));
        }
    }
    for id in projects.iter().flatten() {
        if !s.projects().iter().any(|d| d.id == *id) {
            return Err(p.bad(format!("there is no open project {id}")));
        }
    }
    let active = s.active().map(|d| d.id);
    let font_in = |id: u64| match &fonts {
        Some(set) => set.contains(&id),
        None => quit || Some(id) == active,
    };
    let project_in = |id: u64| match &projects {
        Some(set) => set.contains(&id),
        None => quit,
    };
    let mut ask = Vec::new();
    let mut free = Vec::new();
    for doc in s.documents().iter().filter(|d| font_in(d.id)) {
        if doc.modified() {
            let needs_path = doc.path.is_none() || doc.file_format() == SourceFormat::Binary;
            ask.push(json!({"document": doc.id, "kind": "font", "title": doc.title, "needsPath": needs_path}));
        } else {
            free.push(json!({"document": doc.id, "kind": "font"}));
        }
    }
    for project in s.projects().iter().filter(|d| project_in(d.id)) {
        if project.modified() {
            ask.push(json!({"document": project.id, "kind": "project", "title": project.title, "needsPath": project.path.is_none()}));
        } else {
            free.push(json!({"document": project.id, "kind": "project"}));
        }
    }
    Ok(json!({"ask": ask, "free": free}))
}
