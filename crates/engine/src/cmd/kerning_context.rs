//! The Info box's kerning part as a query: the kerning of the edited glyph in a tab's text towards the glyph before and
//! after it, the locks in each pair, and in text mode the glyph before it with its lock and the group that faces the
//! edited glyph. The window's Info box shows this reply (`docs/spec/03b-edit-view-display.md`, Info box).

use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::Direction;
use glyphcraft_textlayout::item_master;
use serde_json::{Value, json};

use super::kerning::pair_report;
use super::text::tab;
use super::*;
use crate::params::Params;
use crate::prelude::*;
use crate::spacing_state::SessionSpacingExt;
use crate::text_session::WritingDirection;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "editView.kerningContext",
        "Get Info Box Kerning",
        [],
        None,
        "{tab?: id (default: the showing tab's, else \"1\"), index?: integer (the item to describe; default the edited glyph: the item after the cursor), textMode?: bool (default false: the glyph before the edited one is described only in text mode), master?: id (default: the one the tab draws in, else the first)} the kerning around the edited glyph of the tab's text → {tab, glyph, index, direction: \"ltr\"|\"rtl\"|\"vertical\", edges: [{edge: \"left\"|\"right\"|\"top\"|\"bottom\", neighbour: glyph name|null, own: \"left\"|\"right\" (the edited glyph's side in the pair), pair: {left, right, master, value: number|null, step, applied: {left, right}|null, kind: \"glyph\"|\"group\"|\"exception\"|null, locks: {left, right: \"closed\"|\"open\"|\"ungrouped\"}, groups: {left, right}, editSides: {left, right} (where a typed value is stored: the group behind a closed lock, else the glyph)}|null}] (the edge drawn first, then the other; pair is null at the start or end of a line, next to a placeholder or a missing glyph, and between glyphs shown in different masters), preceding: pair|null (text mode: the pair with the glyph before the edited one), precedingGroupCommand: the command that sets that glyph's group facing the edited glyph}; pairs are in logical order; `kind` is \"exception\" when a lock is open, else \"group\" when a group takes part in the stored pair that applies, else \"glyph\"",
        has_doc,
        kerning_context
    )]
}

/// A pair in the Info box's spelling, from `kerning.getPair`'s reply.
fn describe(left: &str, right: &str, master: &str, report: Value) -> Value {
    let word = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let lock = |k: &str| report.get("locks").and_then(|l| word(l, k)).unwrap_or_default();
    let group = |k: &str| report.get("groups").and_then(|g| word(g, k));
    let step = word(&report, "step");
    let applies = step.is_some();
    let kind = match step.as_deref() {
        None => Value::Null,
        Some(_) if lock("left") == "open" || lock("right") == "open" => json!("exception"),
        Some("glyphGlyph") => json!("glyph"),
        Some(_) => json!("group"),
    };
    let edit_side = |side: &str, glyph: &str| match (lock(side).as_str(), group(side)) {
        ("closed", Some(g)) => format!("@{g}"),
        _ => glyph.to_string(),
    };
    let value = if applies { report.get("value").cloned().unwrap_or(Value::Null) } else { Value::Null };
    let applied = report.get("pair").filter(|v| !v.is_null()).cloned();
    json!({
        "left": left, "right": right, "master": master, "value": value, "step": step,
        "applied": applied,
        "kind": kind,
        "locks": report.get("locks"), "groups": report.get("groups"),
        "editSides": {"left": edit_side("left", left), "right": edit_side("right", right)},
    })
}

/// The pair of items `first` and `first + 1` when both show glyphs in one master.
fn item_pair(s: &mut Session, font: &Font, tab: &str, direction: Direction, home: &str, first: Option<usize>) -> Option<Value> {
    let first = first?;
    let second = first.checked_add(1)?;
    let session = s.text_session(tab)?;
    let text = &session.text;
    let master = item_master(font, home, text, None, first)?;
    if item_master(font, home, text, None, second)?.id != master.id {
        return None;
    }
    let (left, right) = (text.item_glyph(first)?.to_string(), text.item_glyph(second)?.to_string());
    let master = master.id.clone();
    let index = s.kern_index().ok()?;
    let report = pair_report(&index, direction, &master, &left, &right).ok()?;
    Some(describe(&left, &right, &master, report))
}

fn kerning_context(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.kerningContext", v)?;
    let tab = tab(s, &p)?;
    let text_mode = p.bool_or("textMode", false)?;
    let font = s.font()?.clone();
    let home = match p.opt_str("master")? {
        Some(id) => font.master(id).map(|m| m.id.clone()).map_err(|_| p.bad(format!("the font has no master `{id}`")))?,
        None => match s.edit_tab(&tab).and_then(|t| t.current_master(&font)) {
            Some(current) => current.id.clone(),
            None => font.default_master()?.id.clone(),
        },
    };
    let session = s.text_session(&tab).cloned().unwrap_or_default();
    let text = &session.text;
    let at = match p.get("index") {
        None => text.edited_index(),
        Some(i) => Some(
            i.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n < text.len())
                .ok_or_else(|| p.bad(format!("`index` must be a whole number below the text's length ({})", text.len())))?,
        ),
    };
    let Some(at) = at.filter(|i| text.item_glyph(*i).is_some()) else {
        return Err(p.bad("the tab's text has no edited glyph"));
    };
    let glyph = text.item_glyph(at).unwrap_or_default().to_string();
    let writing = session.direction;
    let direction = Direction::from_name(writing.layout().name()).unwrap_or(Direction::Ltr);
    let before = item_pair(s, &font, &tab, direction, &home, at.checked_sub(1));
    let after = item_pair(s, &font, &tab, direction, &home, Some(at));
    let neighbour = |offset: isize| {
        let i = at.checked_add_signed(offset)?;
        session.text.item_glyph(i).map(str::to_string)
    };
    let (prev, next) = (neighbour(-1), neighbour(1));
    let edge = |name: &str, neighbour: Option<String>, own: &str, pair: Option<Value>| json!({"edge": name, "neighbour": neighbour, "own": own, "pair": pair});
    let (edges, command) = match writing {
        WritingDirection::Ltr => (vec![edge("left", prev, "right", before.clone()), edge("right", next, "left", after)], "kerning.setRightGroup"),
        WritingDirection::Rtl => (vec![edge("left", next, "left", after), edge("right", prev, "right", before.clone())], "kerning.setLeftGroup"),
        WritingDirection::Ttb => (vec![edge("top", prev, "right", before.clone()), edge("bottom", next, "left", after)], "kerning.setBottomGroup"),
    };
    Ok(json!({
        "tab": tab, "glyph": glyph, "index": at, "direction": direction.name(),
        "edges": edges,
        "preceding": if text_mode { before } else { None },
        "precedingGroupCommand": command,
    }))
}
