//! 23.8.1 What one should know before drawing on: the open letter is locked, a kept version of it is on show, its range
//! overlaps that of another drawing, its hints are not those that are exported, what is selected lies far outside the letter,
//! or an anchor holds the accent one tried to move, or none does.

use egui::{Id, Pos2, Rect, Ui};
use glyphcraft_components::align::{Standing, standing};
use glyphcraft_kit::engine::hinting::HintSettings;
use glyphcraft_kit::engine::hinting::ps::{has_ps_hints, ps_hint_layer};
use glyphcraft_kit::engine::hinting::settings::main_master;
use glyphcraft_kit::engine::interp::labels::{bracket_label, partly_overlap};
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::model::{Component, LayerSide, Shape};
use glyphcraft_kit::message::{Tone, at};
use glyphcraft_kit::{Tool, json};

use crate::hand::LockedCut;
use crate::open::{Open, selected_place};
use crate::{HINTS, Page};

/// How far from the letter something lies far outside, in parts of the em.
const FAR: f64 = 1.0;

pub(crate) fn show(ui: &mut Ui, page: &Page<'_>, cut: Option<&LockedCut>) {
    let Some(open) = Open::of(page) else { return };
    let (cx, room) = (page.cx, page.room);
    let foot = open.at(open.layer.width, crate::behind::bottom(&open));
    let letter = Rect::from_two_pos(open.at(0.0, crate::behind::top(&open)), foot);
    if open.glyph.info.locked {
        if at(ui, letter, room, Tone::Plain, "This letter is locked", Some("Unlock")) {
            cx.run("glyph.toggleLocked", json!({ "glyphs": [open.glyph.name], "locked": false }));
        }
    } else if open.layer.is_backup_layer() && !open.layer.is_background_layer() {
        if at(ui, letter, room, Tone::Plain, "This is a version. It is not in the font.", Some("Show Master")) {
            let master = open.master.id.clone();
            cx.desk(move |desk, stand| desk.show_letter_master(stand, &master));
        }
    } else if let Some(cut) = cut.filter(|cut| still_locked(page, &open, cut)) {
        let words = if cut.shapes.len() == 1 { "This shape is locked" } else { "These shapes are locked" };
        if at(ui, letter, room, Tone::Plain, words, Some("Unlock")) {
            let side = if cut.side == LayerSide::Background { "background" } else { "foreground" };
            cx.run("path.unlockPath", json!({ "glyph": cut.glyph, "layer": cut.layer, "side": side, "shapes": cut.shapes }));
        }
    } else if let Some(words) = overlap(&open) {
        at(ui, letter, room, Tone::Warn, &words, None);
    } else if let Some((id, name)) = idle_hints(&open).filter(|_| cx.is_on(HINTS)) {
        let words = format!("These hints won’t be exported. The font takes those of {name}.");
        if at(ui, letter, room, Tone::Warn, &words, Some(&format!("Show {name}"))) {
            cx.desk(move |desk, stand| desk.show_letter_master(stand, &id));
        }
    } else if !accent(ui, page, &open) && !ui.input(|input| input.pointer.is_decidedly_dragging()) {
        far_outside(ui, page, &open, letter);
    }
}

/// The open drawing's range and another one that shares only a part of it.
fn overlap(open: &Open<'_>) -> Option<String> {
    let font = &open.doc.font;
    let own = open.layer.info.attrs.axis_rules.in_order(&font.axes);
    let others = open.glyph.layers.iter().filter(|layer| layer.master == open.layer.master && !layer.info.attrs.axis_rules.is_empty());
    let other = others.into_iter().find(|layer| !own.is_empty() && partly_overlap(&own, &layer.info.attrs.axis_rules.in_order(&font.axes)))?;
    Some(format!("The ranges {} and {} overlap", bracket_label(font, &open.layer)?, bracket_label(font, other)?))
}

/// Whether the Knife is still at the drawing its line went across, and a shape it crossed is still locked.
fn still_locked(page: &Page<'_>, open: &Open<'_>, cut: &LockedCut) -> bool {
    let locked = |shape: &Shape| matches!(shape, Shape::Path(path) if path.info.locked);
    page.cx.tool() == Tool::Knife
        && open.glyph.name.as_str() == cut.glyph
        && open.layer.id == cut.layer
        && open.side == cut.side
        && cut.shapes.iter().any(|&at| open.layer.shapes.get(at).is_some_and(locked))
}

/// The master whose hints are exported, id and name, while the open drawing of another one has hints by hand.
fn idle_hints(open: &Open<'_>) -> Option<(String, String)> {
    let font = &open.doc.font;
    if open.side == LayerSide::Background || !open.layer.is_master_layer() || !has_ps_hints(&open.layer) {
        return None;
    }
    let settings = HintSettings { main_master: main_master(font), ..HintSettings::default() };
    let used = ps_hint_layer(font, open.glyph, &settings, &open.layer).filter(|used| used.id != open.layer.id)?;
    font.masters.iter().find(|master| master.id == used.id).map(|master| (used.id.clone(), master.name.to_string()))
}

/// Something selected that has no part near the letter, as after pasting from another app.
fn far_outside(ui: &mut Ui, page: &Page<'_>, open: &Open<'_>, letter: Rect) {
    let Some(tab) = page.cx.tab().filter(|tab| !tab.selection.shapes.is_empty() || !tab.selection.points.is_empty()) else { return };
    let em = f64::from(open.doc.font.units_per_em);
    let Some(place) = selected_place(page).filter(|place| place.is_finite()) else { return };
    if letter.expand((em * FAR * open.scale) as f32).intersects(place) || open.scale <= 0.0 {
        return;
    }
    if at(ui, letter, page.room, Tone::Warn, "The selection lies far outside the letter", Some("Move into the Letter")) {
        let away = letter.center() - place.center();
        let whole = |(x, y): (f64, f64)| (x.round(), y.round());
        let (dx, dy) = whole((f64::from(away.x) / open.scale, -f64::from(away.y) / open.scale));
        let points: Vec<_> = tab.selection.points.iter().collect();
        let shapes: Vec<_> = tab.selection.shapes.iter().collect();
        let side = if open.side == LayerSide::Background { "background" } else { "foreground" };
        let moved = json!({ "glyph": open.glyph.name, "layer": open.layer.id, "side": side, "points": points, "shapes": shapes, "dx": dx, "dy": dy });
        page.cx.run("selection.move", moved);
    }
}

/// The anchors a glyph hangs on, without their underscore.
fn hangs_on<'a>(open: &'a Open<'_>, glyph: &str) -> Vec<&'a str> {
    let layer = open.doc.font.glyph(glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == open.master.id));
    layer.map(|layer| layer.anchors.iter().filter_map(|anchor| anchor.name.strip_prefix('_')).collect()).unwrap_or_default()
}

/// Whether the letter has an anchor of this name for the component at `before` and those in front of it.
fn offers(open: &Open<'_>, anchor: &str, before: usize) -> bool {
    let has = |own: &Component| {
        let layer = open.doc.font.glyph(&own.glyph).and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == open.master.id));
        layer.is_some_and(|layer| layer.anchors.iter().any(|own| *own.name == *anchor))
    };
    open.layer.shapes.iter().take(before).any(|shape| matches!(shape, Shape::Component(own) if has(own)))
}

/// The one selected component, after one tried to drag it: an anchor holds it, or the letter lacks the anchor it hangs on.
fn accent(ui: &mut Ui, page: &Page<'_>, open: &Open<'_>) -> bool {
    let one = page.cx.tab().filter(|tab| tab.selection.points.is_empty() && tab.selection.shapes.len() == 1);
    let Some(index) = one.and_then(|tab| tab.selection.shapes.first().copied()) else { return false };
    let Some(Shape::Component(own)) = open.layer.shapes.get(index).filter(|_| open.side == LayerSide::Foreground) else { return false };
    let tried = Id::unique("tried to move an accent");
    let this = (open.glyph.name.to_string(), open.layer.id.to_string(), index);
    let (dragged, from) = ui.input(|input| (input.pointer.is_decidedly_dragging(), input.pointer.press_origin()));
    let on_it = |from: Pos2| selected_place(page).is_some_and(|place| place.contains(from));
    if dragged && page.cx.tool() == Tool::Select && from.is_some_and(on_it) {
        ui.data_mut(|data| data.insert_temp(tried, this.clone()));
    }
    if ui.data(|data| data.get_temp::<(String, String, usize)>(tried)) != Some(this) {
        return false;
    }
    let anchors = hangs_on(open, &own.glyph);
    let Some(place) = selected_place(page) else { return false };
    let held = GlyphData::new().ok().and_then(|data| standing(&open.doc.font, &data, open.glyph, &open.layer).ok());
    let held = held.unwrap_or_default().into_iter().find_map(|(at, how)| match how {
        Standing::Held(anchor) if at == index => Some(format!("The anchor “{anchor}” holds this accent")),
        Standing::Carries(anchor) if at == index => Some(format!("The anchor “{anchor}” holds this letter")),
        _ => None,
    });
    let free = json!({ "glyph": open.glyph.name, "layer": open.layer.id, "components": [index] });
    if let Some(words) = held {
        if at(ui, place, page.room, Tone::Plain, &words, Some("Free It")) {
            page.cx.run("component.disableAutomaticAlignment", free);
        }
        return true;
    }
    let base =
        open.layer.shapes.iter().take(index).find_map(|shape| if let Shape::Component(own) = shape { Some(own.glyph.to_string()) } else { None });
    let (Some(base), false, false) = (base, anchors.is_empty(), anchors.iter().any(|anchor| offers(open, anchor, index))) else { return false };
    let words = format!("{base} has no anchor “{}” for {}", anchors.first().unwrap_or(&""), own.glyph);
    at(ui, place, page.room, Tone::Warn, &words, None);
    true
}
