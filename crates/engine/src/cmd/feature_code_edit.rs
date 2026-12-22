//! The feature code editor's editing keys and find stepping as queries (Font Info › Features, H11.code.1).
//!
//! Commands: `text.codeEdit`, `text.bracketPair`, `font.features.findStep`, `font.features.gutterMarks`.
//! Rows: `spec/inventory/06-font-info.toml`. The logic is `glyphcraft_features::code_edit`. Offsets are
//! Unicode scalar indexes, with UTF-16 code units alongside in every reply that gives a range.

use glyphcraft_features::code_edit::{self, Diag, EditOp, Step};
use glyphcraft_features::{EntryRef, MAX_ENTRY_BYTES};
use serde_json::{Value, json};

use super::features::{entry_param, group};
use super::features_compile::{diagnostics_json, fix_labels};
use super::features_find::{MAX_MATCHES, Search, entry_json, every_entry, unsaved_code};
use super::*;
use crate::feature_state::SessionFeaturesExt as _;
use crate::params::Params;
use crate::{Result, Session};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "text.codeEdit",
            "Code Editor Key",
            [],
            None,
            "{text: string (at most 4 MB), selection: [start, end] (Unicode scalar indexes; equal for a caret), op: \"indent\" | \"outdent\" | \"toggleComment\" | \"newLine\"} what the key does to the code, without changing anything. Indent and Outdent act on every line the selection touches (a tab more; a tab, else up to four spaces, fewer); Toggle Comment puts `# ` after each line's indentation, or takes it away when every line with text starts with `#`; New Line breaks the line in place of the selection and repeats the indentation. Lines over 1 MB are left alone → {edit: {replace: [start, end], insert, select: [start, end] (in the new text), replaceUtf16, selectUtf16} | null (the key changes nothing)}",
            always,
            code_edit_key
        ),
        cmd!(
            query "text.bracketPair",
            "Bracket Pair",
            [],
            None,
            "{text: string (at most 4 MB), caret: number (Unicode scalar index)} the bracket beside the caret (the one before it first) and its partner, among ( ), [ ] and { }, looked for within 100,000 characters → {pair: {brackets: [at the caret, its partner] (scalar indexes), utf16: [..]} | null}",
            always,
            bracket_pair
        ),
        cmd!(
            query "font.features.findStep",
            "Step Through Feature Code Matches",
            [],
            None,
            "{query: string, matchCase?: bool, wholeWord?: bool, regex?: bool (as font.features.find), kind: \"prefix\"|\"class\"|\"feature\", name: string, index?: number (the entry the editor shows), code?: string (its unsaved text), selection: [start, end] (scalar indexes in that text), direction: \"next\" | \"previous\", allEntries?: bool (default false)} the match Find Next or Previous selects: the next one after the selection (before it for previous) in the entry, else with allEntries the first (last) match of the next (previous) entry that has one, going round the sidebar order, else the entry's first (last) match, wrapping → {step: {entry: {kind, name, index}, range: [start, end], rangeUtf16, wrapped: bool, sameEntry: bool, count: matches in that entry} | null (no match anywhere in scope)}",
            has_doc,
            find_step
        ),
        cmd!(
            query "font.features.gutterMarks",
            "Feature Code Gutter Marks",
            [],
            None,
            "{kind: \"prefix\"|\"class\"|\"feature\", name: string, index?: number} what the editor's gutter shows beside each line of the entry with diagnostics from the last compile: one mark per line, in line order (at most 1,000): whether one of them is an error (else a warning), whether one has a fix, and the first one's message. Empty while the last compile no longer describes the font → {marks: [{line (from 1), error, fixable, message}], compiled: bool, current: bool}",
            has_doc,
            gutter_marks
        ),
    ]
}

fn text_param<'a>(p: &Params<'a>) -> Result<&'a str> {
    let text = p.str("text")?;
    if text.len() > MAX_ENTRY_BYTES {
        return Err(p.bad(format!("`text` has {} bytes, more than the {MAX_ENTRY_BYTES} one entry may hold", text.len())));
    }
    Ok(text)
}

fn index_param(p: &Params, v: &Value, what: &str) -> Result<usize> {
    let n = v.as_f64().filter(|n| n.fract() == 0.0 && *n >= 0.0 && *n <= MAX_ENTRY_BYTES as f64);
    n.map(|n| n as usize).ok_or_else(|| p.bad(format!("`{what}` must be whole numbers from 0 to {MAX_ENTRY_BYTES}")))
}

fn selection(p: &Params) -> Result<(usize, usize)> {
    let a = p.array("selection")?;
    match a.as_slice() {
        [s, e] => Ok((index_param(p, s, "selection")?, index_param(p, e, "selection")?)),
        _ => Err(p.bad("`selection` must be [start, end]")),
    }
}

fn pair(text: &str, a: usize, b: usize) -> (Value, Value) {
    (json!([a, b]), json!([code_edit::utf16_offset(text, a), code_edit::utf16_offset(text, b)]))
}

fn code_edit_key(_s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("text.codeEdit", raw)?;
    let text = text_param(&p)?;
    let sel = selection(&p)?;
    let op = match p.str("op")? {
        "indent" => EditOp::Indent,
        "outdent" => EditOp::Outdent,
        "toggleComment" => EditOp::ToggleComment,
        "newLine" => EditOp::NewLine,
        other => return Err(p.bad(format!("`op` must be \"indent\", \"outdent\", \"toggleComment\" or \"newLine\", got \"{other}\""))),
    };
    let Some(edit) = code_edit::code_edit(text, sel, op) else { return Ok(json!({ "edit": null })) };
    let (replace, replace16) = pair(text, edit.replace.0, edit.replace.1);
    // The selection is in the new text.
    let chars: Vec<char> = text.chars().collect();
    let head: String = chars.iter().take(edit.replace.0).collect();
    let tail: String = chars.iter().skip(edit.replace.1).collect();
    let after = format!("{head}{}{tail}", edit.insert);
    let (select, select16) = pair(&after, edit.select.0, edit.select.1);
    Ok(json!({ "edit": {
        "replace": replace,
        "insert": edit.insert,
        "select": select,
        "replaceUtf16": replace16,
        "selectUtf16": select16,
    }}))
}

fn bracket_pair(_s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("text.bracketPair", raw)?;
    let text = text_param(&p)?;
    let caret = p.opt_int("caret", 0, MAX_ENTRY_BYTES as i64)?.ok_or_else(|| p.bad("`caret` is required"))? as usize;
    let Some((at, partner)) = code_edit::bracket_pair(text, caret) else { return Ok(json!({ "pair": null })) };
    let (brackets, utf16) = (json!([at, partner]), json!([code_edit::utf16_offset(text, at), code_edit::utf16_offset(text, partner)]));
    Ok(json!({ "pair": { "brackets": brackets, "utf16": utf16 } }))
}

/// The matches of `text` as scalar and UTF-16 ranges, in text order.
fn match_ranges(search: &Search, text: &str) -> Result<Vec<code_edit::MatchRange>> {
    let (found, _) = search.matches(text, MAX_MATCHES)?;
    Ok(code_edit::match_offsets(text, &found))
}

fn find_step(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.findStep", raw)?;
    let search = Search::parse(&p)?;
    let step = match p.str("direction")? {
        "next" => Step::Next,
        "previous" => Step::Previous,
        other => return Err(p.bad(format!("`direction` must be \"next\" or \"previous\", got \"{other}\""))),
    };
    let all = p.bool_or("allEntries", false)?;
    let sel = selection(&p)?;
    let sel = (sel.0.min(sel.1), sel.0.max(sel.1));
    let f = &s.font()?.features;
    let shown: EntryRef = entry_param(&p, f)?;
    let code = unsaved_code(&p)?;
    let entries = every_entry(f);
    let position = entries.iter().position(|r| *r == shown).ok_or_else(|| p.bad("the entry is gone"))?;
    let text_of = |i: usize| -> &str {
        match entries.get(i) {
            Some(r) if i == position => code.unwrap_or_else(|| group(f, r.kind).get(r.index).map_or("", |e| e.code.as_str())),
            Some(r) => group(f, r.kind).get(r.index).map_or("", |e| e.code.as_str()),
            None => "",
        }
    };
    let here = match_ranges(&search, text_of(position))?;
    let tuples: Vec<(usize, usize)> = here.iter().map(|m| (m.start, m.end)).collect();
    let reply = |index: usize, m: &code_edit::MatchRange, count: usize, wrapped: bool| -> Value {
        let entry = entries.get(index).map_or(Value::Null, |r| entry_json(f, *r));
        json!({ "step": {
            "entry": entry,
            "range": [m.start, m.end],
            "rangeUtf16": [m.start_utf16, m.end_utf16],
            "wrapped": wrapped,
            "sameEntry": index == position,
            "count": count,
        }})
    };
    let at = |range: Option<(usize, usize)>| range.and_then(|r| here.iter().find(|m| (m.start, m.end) == r));
    if let Some(m) = at(code_edit::step_in(&tuples, sel, step)) {
        return Ok(reply(position, m, here.len(), false));
    }
    if all {
        let mut with: Vec<usize> = Vec::new();
        for i in 0..entries.len() {
            if i == position {
                if !here.is_empty() {
                    with.push(i);
                }
            } else if !match_ranges(&search, text_of(i))?.is_empty() {
                with.push(i);
            }
        }
        if let Some(target) = code_edit::next_entry(&with, position, step) {
            let found = match_ranges(&search, text_of(target))?;
            let pick = match step {
                Step::Next => found.first(),
                Step::Previous => found.last(),
            };
            if let Some(m) = pick {
                let wrapped = match step {
                    Step::Next => target < position,
                    Step::Previous => target > position,
                };
                return Ok(reply(target, m, found.len(), wrapped));
            }
        }
    }
    match at(code_edit::wrap_in(&tuples, step)) {
        Some(m) => Ok(reply(position, m, here.len(), true)),
        None => Ok(json!({ "step": null })),
    }
}

fn gutter_marks(s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("font.features.gutterMarks", raw)?;
    let font = s.font()?;
    let entry = entry_param(&p, &font.features)?;
    let Some(state) = s.feature_state() else { return Ok(json!({ "marks": [], "compiled": false, "current": false })) };
    let current = state.is_current(s, s.doc()?);
    if !current {
        return Ok(json!({ "marks": [], "compiled": true, "current": false }));
    }
    let fixes = fix_labels(font, &state, current);
    let diagnostics: Vec<Diag> = diagnostics_json(&font.features, &state, Some(entry), &fixes)
        .iter()
        .map(|d| Diag {
            line: d.get("line").and_then(Value::as_u64).unwrap_or(0),
            error: d.get("severity").and_then(Value::as_str) == Some("error"),
            fixable: d.get("fixes").and_then(Value::as_array).is_some_and(|f| !f.is_empty()),
            message: d.get("message").and_then(Value::as_str).unwrap_or_default().to_string(),
        })
        .collect();
    let marks: Vec<Value> = code_edit::line_marks(&diagnostics)
        .into_iter()
        .map(|m| json!({ "line": m.line, "error": m.error, "fixable": m.fixable, "message": m.message }))
        .collect();
    Ok(json!({ "marks": marks, "compiled": true, "current": true }))
}
