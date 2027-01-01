//! The rows of the menu bar that act on the Glyphs view and its selected glyphs.

use std::collections::BTreeSet;

use glyphcraft_kit::engine::model::glyphdata::han_places;
use glyphcraft_kit::engine::model::{Font, Shape};
use glyphcraft_kit::engine::{BaseSession, EngineError};
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Caret, Cx, Front, Place, RowDef, RowState, Slow, Tool, Value, json, plain};
use glyphcraft_widgets::acting::{self, other_users, targets};
use glyphcraft_widgets::{composite, copied_glyphs};

use crate::review;

/// Removes the glyphs. Where a glyph that stays is built of one of them, the dialog asks what becomes of those parts.
/// Metrics keys that point at a removed glyph are cleared; the numbers stay.
/// Own feature code that names it stays, and the app says where.
pub(crate) fn delete(cx: &Cx<'_>, names: Vec<String>) {
    let Some(font) = cx.font() else { return };
    if names.is_empty() {
        return;
    }
    let go: Vec<String> = names.iter().filter(|name| font.glyph(name).is_some_and(|glyph| !glyph.info.locked)).cloned().collect();
    if other_users(font, &go).is_empty() {
        acting::remove(cx, json!({ "glyphs": names, "metricsKeys": "dissolve" }));
    } else {
        cx.open("23.2.6");
    }
}

/// Whether a person drew in a master of the glyph: a master layer holds more than components, and it can be changed.
fn is_drawn(font: &Font, name: &str) -> bool {
    let Some(glyph) = font.glyph(name).filter(|glyph| !glyph.info.locked) else { return false };
    // Nothing drawn in a Chinese character, a Korean syllable or a component of one is ever replaced.
    if han_places::is_kept(name, glyph.unicodes.first().copied()) {
        return false;
    }
    let mut masters = glyph.layers.iter().filter(|layer| layer.is_master_layer());
    masters.any(|layer| layer.shapes.iter().any(|shape| !matches!(shape, Shape::Component(_))))
}

/// Builds the glyphs of their parts in all masters. Where that replaces a drawing, the dialog asks first, once for all.
fn create_composite(cx: &Cx<'_>) {
    let Some(font) = cx.font() else { return };
    let glyphs = targets(cx);
    if glyphs.is_empty() {
        return;
    }
    let names: Vec<String> = glyphs.iter().filter(|name| is_drawn(font, name)).cloned().collect();
    let params = json!({ "glyphs": glyphs, "allMasters": true });
    if names.is_empty() {
        composite::build(cx, params);
        return;
    }
    let (tried, asked) = (json!({ "glyphs": names, "allMasters": true }), params.clone());
    // Only a drawing that would be replaced is asked about: those alone are tried in a copy first, as thousands of syllables
    // may be selected along with them. Where none can be built, the work itself says why.
    let run = move |session: &mut BaseSession| {
        let mut copy = session.detached()?;
        match copy.session().execute(composite::COMMAND, &tried) {
            Err(EngineError::Cancelled) => Err(EngineError::Cancelled),
            tried => Ok(tried.unwrap_or(Value::Null)),
        }
    };
    let trial = Slow { several: true, run: Box::new(run), ..Slow::new("Create Composite", composite::COMMAND, Value::Null) };
    cx.slow(trial.then_ask(move |answer, stand| {
        let answer = match answer {
            Ok(answer) => answer,
            Err(e) => return Box::new(move |cx| cx.say(plain(&e))),
        };
        let not_built: BTreeSet<&str> =
            answer.get("notComposed").and_then(Value::as_array).into_iter().flatten().filter_map(|one| one.get("glyph")?.as_str()).collect();
        let names: Vec<String> = names.into_iter().filter(|name| !answer.is_null() && !not_built.contains(name.as_str())).collect();
        if names.is_empty() {
            return Box::new(move |cx| composite::build(cx, params));
        }
        stand.question = Some(Question { command: composite::COMMAND, params: asked, names });
        Box::new(|cx| cx.open("23.2.10"))
    }));
}

/// Runs a command that makes glyphs of those selected, and selects them in their place. In a tab the letters stay as they are.
pub(crate) fn make(cx: &Cx<'_>, command: &'static str, glyphs: Vec<String>) {
    if glyphs.is_empty() {
        return;
    }
    cx.work(move |session, _, stand| {
        let answer = match session.execute(command, &json!({ "glyphs": glyphs })) {
            Ok(answer) => answer,
            Err(e) => return Some(plain(&e)),
        };
        copied_glyphs::select(stand, &answer);
        None
    });
}

/// Adds one blank glyph, selects it and opens it: in the line of the tab in front, behind the open letter, else in a tab.
fn new_glyph(cx: &Cx<'_>) {
    cx.work_then(
        |session, desk, stand| {
            let answer = session.execute("glyph.newGlyph", &json!({})).map_err(|e| e.to_string())?;
            let Some(name) = answer.get("name").and_then(|name| name.as_str()).map(str::to_owned) else { return Ok(None) };
            stand.picked.clear();
            stand.picked.insert(name.clone());
            let Front::Tab(id) = stand.front else { return Ok(Some(name)) };
            if let Some(tab) = desk.tab_mut(id) {
                let caret = tab.caret();
                // With a drawing tool the cursor need not be where one works.
                let open = tab.open_place().filter(|_| stand.tool != Tool::Text);
                let place = open.map_or(Place { line: caret.line, letter: caret.at }, |open| Place { letter: open.letter.saturating_add(1), ..open });
                // Undo takes the glyph out of the font and out of the line.
                tab.insert_added(place, name);
                tab.set_caret(Caret { line: place.line, at: place.letter.saturating_add(1) });
                tab.open_at(place);
            }
            Ok(None)
        },
        |cx, made: Result<Option<String>, String>| match made {
            Ok(Some(name)) => crate::open(vec![name], cx),
            Ok(None) => {}
            Err(e) => cx.say(e),
        },
    );
}

fn has_font(cx: &Cx<'_>) -> RowState {
    enabled(cx.doc().is_some())
}

fn in_glyphs(cx: &Cx<'_>) -> RowState {
    enabled(cx.doc().is_some() && cx.tab().is_none())
}

fn has_targets(cx: &Cx<'_>) -> RowState {
    enabled(acting::any(cx))
}

fn picked_in_glyphs(cx: &Cx<'_>) -> RowState {
    enabled(cx.tab().is_none() && acting::any(cx))
}

fn enabled(on: bool) -> RowState {
    if on { RowState::ON } else { RowState::OFF }
}

/// Leaves a row for the view, which has the clipboard and the list of the glyphs shown.
fn wish(cx: &Cx<'_>, row: &'static str) {
    cx.desk(move |_, stand| stand.overview.wish = Some(row));
}

fn run_on(cx: &Cx<'_>, command: &'static str) {
    let glyphs = targets(cx);
    // A background has no anchors, and a mask neither.
    if glyphs.is_empty() || (cx.in_background() && command == "glyph.setAnchorsForAllMasters") {
        return;
    }
    let mut params = json!({ "glyphs": glyphs });
    if cx.in_background()
        && command == "glyph.decomposeGlyph"
        && let Some(map) = params.as_object_mut()
    {
        // The command takes a side only with one glyph, the open letter.
        if let Some(open) = map.remove("glyphs").and_then(|glyphs| glyphs.get(0).cloned()) {
            map.insert("glyph".into(), open);
        }
        map.insert("side".into(), json!(cx.side().as_str()));
    }
    // The drawing one sees: in a letter that can be a version or a special layer.
    let layer = if cx.selected_letters().is_empty() { cx.layer().or(cx.master()) } else { cx.master() };
    if let (Some(layer), Some(map)) = (layer, params.as_object_mut())
        && command == "glyph.decomposeGlyph"
    {
        map.insert("layer".into(), json!(layer));
    }
    cx.run(command, params);
}

/// In the Glyphs view the next glyph is the next of those shown, which the view knows.
fn reviewed(cx: &Cx<'_>) {
    match cx.tab() {
        None => wish(cx, review::REVIEWED),
        Some(_) => review::reviewed_in_tab(cx, targets(cx)),
    }
}

/// From the open letter, or the letters selected in a line, to their cells.
pub(crate) const SHOW: &str = "view.show-in-glyphs-view";

fn show_in_glyphs(cx: &Cx<'_>) {
    let glyphs = targets(cx);
    if glyphs.is_empty() {
        return;
    }
    cx.desk(move |_, stand| {
        stand.picked = glyphs.into_iter().collect();
        stand.front = Front::Glyphs;
        stand.overview.wish = Some(SHOW);
    });
}

/// A row that changes the drawing in front, so it can't be used while the background is worked on.
fn in_front(cx: &Cx<'_>) -> RowState {
    if cx.in_background() { RowState::OFF } else { has_targets(cx) }
}

fn in_a_tab(cx: &Cx<'_>) -> RowState {
    enabled(cx.tab().is_some() && acting::any(cx))
}

pub const ROWS: &[RowDef] = &[
    RowDef::new(SHOW, show_in_glyphs).when(in_a_tab),
    RowDef::new("view.zoom-in", |cx| wish(cx, "view.zoom-in")).when(in_glyphs),
    RowDef::new("view.zoom-out", |cx| wish(cx, "view.zoom-out")).when(in_glyphs),
    RowDef::new("edit.cut", |cx| wish(cx, "edit.cut")).when(picked_in_glyphs),
    RowDef::new("edit.copy", |cx| wish(cx, "edit.copy")).when(picked_in_glyphs),
    RowDef::new("edit.paste", |cx| wish(cx, "edit.paste")).when(in_glyphs),
    RowDef::new("edit.paste-special", |cx| cx.open("23.2.11")).when(has_font),
    RowDef::new("edit.select-all", |cx| wish(cx, "edit.select-all")).when(in_glyphs),
    RowDef::new("edit.deselect-all", |cx| cx.desk(|_, stand| stand.picked.clear())).when(picked_in_glyphs),
    RowDef::new("edit.find-glyph", |cx| wish(cx, "edit.find-glyph")).when(in_glyphs),
    RowDef::new("glyph.new-glyph", new_glyph).when(has_font),
    RowDef::new("glyph.duplicate", |cx| make(cx, "glyph.duplicateGlyph", targets(cx))).when(has_targets),
    RowDef::new("glyph.delete-glyph", |cx| delete(cx, targets(cx))).when(picked_in_glyphs),
    RowDef::new("glyph.update-glyph-info", |cx| run_on(cx, "glyph.updateGlyphInfo")).when(has_targets),
    RowDef::new(review::REVIEWED, reviewed).when(has_targets),
    RowDef::new("glyph.to-review", |cx| review::to_review(cx, targets(cx))).when(has_targets),
    RowDef::new("glyph.create-composite", create_composite).when(in_front),
    RowDef::new("glyph.decompose", |cx| run_on(cx, "glyph.decomposeGlyph")).when(has_targets),
    RowDef::new("glyph.set-anchors", |cx| run_on(cx, "glyph.setAnchorsForAllMasters")).when(in_front),
];
