//! `commands.search`: the engine half of a command palette. Typing narrows the command list by the words of a
//! label, a menu path or an id; the empty text lists the commands run last.

use serde_json::{Value, json};

use super::*;
use crate::params::Params;
use crate::shortcuts::{Platform, built_in};
use crate::window_commands::{WINDOW_COMMANDS, WindowSpec};

/// Longest search text, in bytes.
const MAX_SEARCH_TEXT: usize = 1024;
/// Most words of the text that count; the others are ignored.
const MAX_QUERY_WORDS: usize = 16;
/// Most results one call returns.
const MAX_LIMIT: i64 = 1_000;
/// Results returned when `limit` is not given.
const DEFAULT_LIMIT: i64 = 50;
/// How many distinct commands count as recently run.
const RECENT: usize = 20;
/// What a label word, a menu word and an id word each add to a query word's score.
const LABEL_WORD: u32 = 3;
const MENU_WORD: u32 = 2;
const ID_WORD: u32 = 1;
/// Added when the label starts with the text.
const LABEL_STARTS: u32 = 5;
/// Added to a recently run command.
const RECENT_BONUS: u32 = 2;

/// A command a search finds.
enum Hit {
    Engine(&'static CommandSpec),
    /// One of the window's, listed while no window has handed its own list over.
    Window(&'static WindowSpec),
}

impl Hit {
    fn id(&self) -> &'static str {
        match self {
            Hit::Engine(c) => c.id,
            Hit::Window(c) => c.id,
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Hit::Engine(c) => c.label,
            Hit::Window(c) => c.label,
        }
    }

    fn menu(&self) -> &'static [&'static str] {
        match self {
            Hit::Engine(c) => c.menu,
            Hit::Window(c) => c.menu,
        }
    }

    fn shortcut(&self) -> Option<&'static str> {
        match self {
            Hit::Engine(c) => c.shortcut.map(|text| built_in(c.id, text, Platform::here())),
            Hit::Window(c) => c.shortcut,
        }
    }

    /// Why it cannot run now; what a window command needs is the window's to say.
    fn refused(&self, s: &Session) -> Option<String> {
        match self {
            Hit::Engine(c) => (c.enabled)(s).err(),
            Hit::Window(_) => None,
        }
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "commands.search",
        "Search Commands",
        [],
        None,
        "{text?: string (at most 1024 bytes; empty lists the commands run last), limit?: integer 1–1000 (default 50), includeDisabled?: bool (default true)} → {results: [{id, label, menu, shortcut, enabled, reason?, help?, score, host?: true}]}: the engine commands, and the window's (those commands.list {host: true} gives, marked `host`, which the window runs) while no window has handed its own list over, in which every word of `text` starts a word of the label, the menu path or the id (split at dots and capital letters), ignoring case, best first. A label word counts 3, a menu word 2, an id word 1, a label that starts with the text 5, and each of the last 20 distinct commands run 2; ties go to the command run last, then the shorter label. With no text the score is 20 for the command run last, down to 1 for the twentieth. `help` is the command's text for a person, where one is written. `enabled` and `reason` are the command's own enabled rule, as `commands.list` gives them, without any selection; a window command is always enabled",
        always,
        search
    )]
}

fn search(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("commands.search", v)?;
    let text = p.opt_str("text")?.unwrap_or_default();
    if text.len() > MAX_SEARCH_TEXT {
        return Err(p.bad(format!("`text` is {} bytes; at most {MAX_SEARCH_TEXT} are allowed", text.len())));
    }
    let limit = p.opt_int("limit", 1, MAX_LIMIT)?.unwrap_or(DEFAULT_LIMIT) as usize;
    let include_disabled = p.bool_or("includeDisabled", true)?;
    let query: Vec<String> = words(text, false).into_iter().take(MAX_QUERY_WORDS).collect();
    let recent = recent_commands(s);

    // (score, rank among the recent commands, label length, registry position)
    let mut hits: Vec<(u32, usize, usize, Hit)> = Vec::new();
    if query.is_empty() {
        for (rank, id) in recent.iter().enumerate() {
            if let Some(spec) = super::registry::find(id) {
                hits.push(((RECENT - rank) as u32, rank, spec.label.len(), Hit::Engine(spec)));
            }
        }
    } else {
        let starts = query.join(" ");
        let window = if s.window_commands().is_empty() { WINDOW_COMMANDS } else { &[] };
        for hit in super::registry::command_specs().iter().map(Hit::Engine).chain(window.iter().map(Hit::Window)) {
            let Some(mut score) = score(&hit, &query, &starts) else { continue };
            let rank = recent.iter().position(|id| id == hit.id());
            if rank.is_some() {
                score += RECENT_BONUS;
            }
            hits.push((score, rank.unwrap_or(usize::MAX), hit.label().len(), hit));
        }
        // Stable: equal keys keep the registry order.
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    }

    let mut results = Vec::new();
    for (score, _, _, hit) in hits {
        if results.len() >= limit {
            break;
        }
        let refused = hit.refused(s);
        if refused.is_some() && !include_disabled {
            continue;
        }
        let mut entry = json!({
            "id": hit.id(),
            "label": hit.label(),
            "menu": hit.menu(),
            "shortcut": hit.shortcut(),
            "enabled": refused.is_none(),
            "score": score,
        });
        if let Value::Object(m) = &mut entry {
            if let Some(help) = crate::help::text(hit.id()) {
                m.insert("help".into(), json!(help));
            }
            if let Some(reason) = refused {
                m.insert("reason".into(), json!(reason));
            }
            if matches!(hit, Hit::Window(_)) {
                m.insert("host".into(), json!(true));
            }
        }
        results.push(entry);
    }
    Ok(json!({ "results": results }))
}

/// The score of `hit` for the query words, or `None` when a word starts no word of its label, menu path or id.
/// `starts` is the query words joined by one space.
fn score(hit: &Hit, query: &[String], starts: &str) -> Option<u32> {
    let label = words(hit.label(), false);
    let menu: Vec<String> = hit.menu().iter().flat_map(|m| words(m, false)).collect();
    let id = words(hit.id(), true);
    let mut total = 0;
    for q in query {
        let hit = |list: &[String]| list.iter().any(|w| w.starts_with(q.as_str()));
        let (in_label, in_menu, in_id) = (hit(&label), hit(&menu), hit(&id));
        if !(in_label || in_menu || in_id) {
            return None;
        }
        total += u32::from(in_label) * LABEL_WORD + u32::from(in_menu) * MENU_WORD + u32::from(in_id) * ID_WORD;
    }
    if label.join(" ").starts_with(starts) {
        total += LABEL_STARTS;
    }
    Some(total)
}

/// The lowercase words of `text`: runs of letters and digits; with `camel`, also split where a capital follows a
/// lowercase letter or a digit (`removeOverlap` → remove, overlap).
fn words(text: &str, camel: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut before_lower = false;
    for c in text.chars() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                out.push(std::mem::take(&mut word));
            }
            before_lower = false;
            continue;
        }
        if camel && c.is_uppercase() && before_lower && !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
        before_lower = c.is_lowercase() || c.is_numeric();
        word.extend(c.to_lowercase());
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// The last [`RECENT`] distinct commands that ran successfully, newest first, from the event log.
fn recent_commands(s: &mut Session) -> Vec<String> {
    let page = s.events(0);
    let mut out: Vec<String> = Vec::new();
    for event in page.events.iter().rev() {
        if event.get("kind").and_then(Value::as_str) != Some("command") || event.get("ok").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(id) = event.get("command").and_then(Value::as_str) else { continue };
        if !out.iter().any(|seen| seen == id) {
            out.push(id.to_string());
            if out.len() >= RECENT {
                break;
            }
        }
    }
    out
}
