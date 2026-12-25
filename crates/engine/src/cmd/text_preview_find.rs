//! Text Preview's find and replace and its direction ranges as queries (H11.tp.1).
//!
//! Commands: `textPreview.findMatches`, `textPreview.replaceAll`, `textPreview.shiftRuns`, `textPreview.setRun`.
//! Rows: `spec/inventory/03b-edit-view-display.toml`. They take the preview text as a parameter and change no
//! document: a front end keeps the preview text and its ranges, and asks these what a search finds, what a
//! replacement makes, and where its direction ranges go. The logic is `glyphcraft_textlayout::preview_find`.
//! Positions are character (Unicode scalar) indexes.

use glyphcraft_textlayout::preview_find::{
    BaseDirection, MAX_CHARS, MAX_QUERY_CHARS, MAX_RUNS, Matching, Run, find_matches, match_len, replace, set_run, shift_runs,
};
use serde_json::{Value, json};

use super::*;
use crate::params::Params;
use crate::{Result, Session};

/// Most match starts one answer lists.
const MAX_LISTED: usize = 10_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "textPreview.findMatches",
            "Find Matches in Text Preview Text",
            [],
            None,
            "{text: string (at most 1,000,000 characters), query: string (at most 1,000 characters; the pattern tokens \\s (any space), \\d (any digit), \\l (any letter), \\n (a line end) and \\\\ (a backslash) each match one character), ignoreCase?: bool (default true), matching?: \"contains\" | \"startsWith\" | \"fullWord\" (default \"contains\")} where the search matches, leftmost first and without overlaps. StartsWith and FullWord keep a match no letter, digit or `_` comes before (and, for FullWord, after) → {count, length: characters one match spans, starts: [character indexes] (at most 10,000), truncated}",
            always,
            find_matches_query
        ),
        cmd!(
            query "textPreview.replaceAll",
            "Replace in Text Preview Text",
            [],
            None,
            "{text, query, ignoreCase?, matching? (as textPreview.findMatches), replacement: string (at most 1,000 characters), index?: number (replace only that match; default: every match), runs?: [{start, end, direction: \"ltr\" | \"rtl\"}]} the text with the matches replaced, without changing anything else. Refused when the result would pass 1,000,000 characters or `index` is not a match → {text, replaced: matches replaced, runs?: the ranges moved through the edit}",
            always,
            replace_all
        ).own_text(const { &["text"] }),
        cmd!(
            query "textPreview.shiftRuns",
            "Move Text Preview Direction Ranges",
            [],
            None,
            "{old: string, new: string, runs: [{start, end, direction: \"ltr\" | \"rtl\"}] (character ranges of `old` with their own direction)} the ranges after the text changed from `old` to `new`: characters before the first difference and after the last one keep their ranges, a range reaching into the changed part ends or starts at its edge, and one inside it is dropped → {runs}",
            always,
            shift_runs_query
        ),
        cmd!(
            query "textPreview.setRun",
            "Set Text Preview Direction Range",
            [],
            None,
            "{runs: [{start, end, direction}], range: [start, end] (character indexes), direction: \"default\" | \"ltr\" | \"rtl\" (default clears the range)} the ranges with `range` set to the direction: ranges it overlaps are cut or split, and the result stays sorted. Refused past 1,000 ranges → {runs}",
            always,
            set_run_query
        ),
    ]
}

/// A text of at most [`MAX_CHARS`] characters.
fn text_param<'a>(p: &Params<'a>, key: &str) -> Result<&'a str> {
    let text = p.str(key)?;
    // A character takes at most four bytes, so a longer string cannot fit.
    if text.len() > MAX_CHARS.saturating_mul(4) || text.chars().count() > MAX_CHARS {
        return Err(p.bad(format!("`{key}` holds at most {MAX_CHARS} characters")));
    }
    Ok(text)
}

fn short_param<'a>(p: &Params<'a>, key: &str) -> Result<&'a str> {
    let s = p.str(key)?;
    if s.chars().count() > MAX_QUERY_CHARS {
        return Err(p.bad(format!("`{key}` holds at most {MAX_QUERY_CHARS} characters")));
    }
    Ok(s)
}

/// `ignoreCase` and `matching`.
fn options(p: &Params) -> Result<(bool, Matching)> {
    let ignore_case = p.bool_or("ignoreCase", true)?;
    let matching = match p.opt_str("matching")? {
        None => Matching::default(),
        Some(name) => Matching::from_name(name).ok_or_else(|| p.bad("`matching` must be \"contains\", \"startsWith\" or \"fullWord\""))?,
    };
    Ok((ignore_case, matching))
}

fn whole(p: &Params, v: Option<&Value>, what: &str) -> Result<usize> {
    v.and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n <= MAX_CHARS)
        .ok_or_else(|| p.bad(format!("`{what}` must be whole numbers from 0 to {MAX_CHARS}")))
}

fn runs_param(p: &Params, key: &str) -> Result<Option<Vec<Run>>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    if list.len() > MAX_RUNS {
        return Err(p.bad(format!("`{key}` holds at most {MAX_RUNS} ranges")));
    }
    let mut out = Vec::with_capacity(list.len());
    for r in list {
        let direction = match r.get("direction").and_then(Value::as_str).and_then(BaseDirection::from_name) {
            Some(d @ (BaseDirection::Ltr | BaseDirection::Rtl)) => d,
            _ => return Err(p.bad(format!("each range of `{key}` needs a `direction` of \"ltr\" or \"rtl\""))),
        };
        out.push(Run { start: whole(p, r.get("start"), key)?, end: whole(p, r.get("end"), key)?, direction });
    }
    Ok(Some(out))
}

fn runs_json(runs: &[Run]) -> Value {
    Value::Array(runs.iter().map(|r| json!({"start": r.start, "end": r.end, "direction": r.direction.name()})).collect())
}

fn find_matches_query(_s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("textPreview.findMatches", raw)?;
    let text = text_param(&p, "text")?;
    let query = short_param(&p, "query")?;
    let (ignore_case, matching) = options(&p)?;
    let starts = find_matches(text, query, ignore_case, matching);
    let truncated = starts.len() > MAX_LISTED;
    let listed: Vec<usize> = starts.iter().take(MAX_LISTED).copied().collect();
    Ok(json!({ "count": starts.len(), "length": match_len(query), "starts": listed, "truncated": truncated }))
}

fn replace_all(_s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("textPreview.replaceAll", raw)?;
    let text = text_param(&p, "text")?;
    let query = short_param(&p, "query")?;
    let with = short_param(&p, "replacement")?;
    let (ignore_case, matching) = options(&p)?;
    let only = p.opt_int("index", 0, MAX_CHARS as i64)?.map(|i| i as usize);
    let runs = runs_param(&p, "runs")?;
    let made = replace(text, query, with, ignore_case, matching, only).map_err(|e| p.bad(e.to_string()))?;
    let mut out = json!({ "text": made.text, "replaced": made.replaced });
    if let (Some(runs), Some(o)) = (runs, out.as_object_mut()) {
        let moved = shift_runs(text, &made.text, &runs);
        o.insert("runs".into(), runs_json(&moved));
    }
    Ok(out)
}

fn shift_runs_query(_s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("textPreview.shiftRuns", raw)?;
    let old = text_param(&p, "old")?;
    let new = text_param(&p, "new")?;
    let runs = runs_param(&p, "runs")?.ok_or_else(|| p.bad("`runs` is required"))?;
    Ok(json!({ "runs": runs_json(&shift_runs(old, new, &runs)) }))
}

fn set_run_query(_s: &mut Session, raw: &Value) -> Result<Value> {
    let p = Params::new("textPreview.setRun", raw)?;
    let runs = runs_param(&p, "runs")?.ok_or_else(|| p.bad("`runs` is required"))?;
    let range = p.array("range")?;
    let (start, end) = match range.as_slice() {
        [s, e] => (whole(&p, Some(s), "range")?, whole(&p, Some(e), "range")?),
        _ => return Err(p.bad("`range` must be [start, end]")),
    };
    if start > end {
        return Err(p.bad("`range` must not end before it starts"));
    }
    let direction = BaseDirection::from_name(p.str("direction")?).ok_or_else(|| p.bad("`direction` must be \"default\", \"ltr\" or \"rtl\""))?;
    let out = set_run(&runs, start, end, direction);
    if out.len() > MAX_RUNS {
        return Err(p.bad(format!("the text holds at most {MAX_RUNS} ranges with their own direction")));
    }
    Ok(json!({ "runs": runs_json(&out) }))
}
