//! 10.2.8 The marks To Review and Reviewed: setting them, and going on to the next glyph that is to review.

use std::collections::HashSet;

use glyphcraft_kit::engine::Session;
use glyphcraft_kit::state::Place;
use glyphcraft_kit::{Cx, Front, Value, json, plain};

use crate::shown::List;

/// The row of the menu bar.
pub(crate) const REVIEWED: &str = "glyph.reviewed";
const NONE_LEFT: &str = "No glyph is left to review";

/// The rule for the glyphs that are to review.
pub(crate) fn rule() -> Value {
    json!({ "property": "toReview", "op": "is", "value": true })
}

/// Whether a mark of the query `glyphs.cellMarks` is that of a glyph to review.
pub(crate) fn is_to_review(mark: &Value) -> bool {
    mark.get("review").and_then(Value::as_str) == Some("toReview")
}

pub(crate) fn to_review(cx: &Cx<'_>, glyphs: Vec<String>) {
    cx.run("glyph.setReview", json!({ "glyphs": glyphs, "review": "toReview" }));
}

/// Marks the glyphs Reviewed and gives those that are left to review.
fn mark(session: &mut Session, glyphs: &[String]) -> Result<HashSet<String>, String> {
    session.execute("glyph.setReview", &json!({ "glyphs": glyphs, "review": "reviewed" })).map_err(|e| plain(&e))?;
    let query = json!({ "rules": { "all": [rule()] }, "knownCompatibility": true });
    let answer = session.query("fontView.queryGlyphs", &query).map_err(|e| plain(&e))?;
    Ok(answer.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect())
}

/// The first of `names` that is left after the last of `done`, and from the beginning when none comes after it.
fn next<'a>(names: &[&'a str], done: &[String], left: &HashSet<String>) -> Option<&'a str> {
    let done: HashSet<&str> = done.iter().map(String::as_str).collect();
    let after = names.iter().rposition(|name| done.contains(name)).map_or(0, |at| at.saturating_add(1));
    names.iter().skip(after).chain(names.iter().take(after)).copied().find(|name| left.contains(*name))
}

/// The next glyph of the font that is left.
fn next_in_font(session: &Session, done: &[String], left: &HashSet<String>) -> Option<String> {
    let names: Vec<&str> = session.font().ok()?.glyphs.iter().map(|glyph| glyph.name.as_str()).collect();
    next(&names, done, left).map(str::to_owned)
}

/// Marks the glyphs of the Glyphs view Reviewed and selects the next one to review: of those shown, otherwise of the font.
pub(crate) fn reviewed(cx: &Cx<'_>, glyphs: Vec<String>, list: &List) {
    if glyphs.is_empty() {
        return;
    }
    let shown = list.names.clone();
    cx.work(move |session, _, stand| {
        let left = match mark(session, &glyphs) {
            Ok(left) => left,
            Err(problem) => return Some(problem),
        };
        let shown: Vec<&str> = shown.iter().map(String::as_str).collect();
        let Some(name) = next(&shown, &glyphs, &left).map(str::to_owned).or_else(|| next_in_font(session, &glyphs, &left)) else {
            return Some(NONE_LEFT.to_owned());
        };
        stand.picked = std::iter::once(name).collect();
        None
    });
}

/// Marks the glyphs of a tab Reviewed and opens the next letter of the line that is to review. When the line has none, the
/// next glyph of the font stands in the place of the open letter.
pub(crate) fn reviewed_in_tab(cx: &Cx<'_>, glyphs: Vec<String>) {
    if glyphs.is_empty() {
        return;
    }
    cx.work(move |session, desk, stand| {
        let left = match mark(session, &glyphs) {
            Ok(left) => left,
            Err(problem) => return Some(problem),
        };
        if left.is_empty() {
            return Some(NONE_LEFT.to_owned());
        }
        let Front::Tab(id) = stand.front else { return None };
        let tab = desk.tab_mut(id)?;
        // Without an open letter there is none to go on from.
        let open = tab.open_place()?;
        let count = tab.lines().get(open.line).map_or(0, |line| line.letters.len());
        let places = (open.letter.saturating_add(1)..count).chain(0..open.letter).map(|letter| Place { line: open.line, letter });
        let place = places.into_iter().find(|place| tab.shown_letter(*place).is_some_and(|name| left.contains(name)));
        match place {
            Some(place) => tab.open_at(place),
            None => {
                if let Some(name) = next_in_font(session, &glyphs, &left) {
                    tab.replace(open, name, false);
                }
            }
        }
        None
    });
}
