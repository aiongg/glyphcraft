//! 23.8.1 What one should know before drawing on: the open letter is locked, a kept version of it is on show, what is selected
//! lies far outside the letter, or an anchor holds the accent one tried to move, or none does.

use egui::{Id, Pos2, Rect, Ui};
use glyphcraft_components::align::{Standing, standing};
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::model::{Component, LayerSide, Shape};
use glyphcraft_kit::message::{Tone, at};
use glyphcraft_kit::{Tool, json};

use crate::Page;
use crate::open::{Open, selected_place};

/// How far from the letter something lies far outside, in parts of the em.
const FAR: f64 = 1.0;

pub(crate) fn show(ui: &mut Ui, page: &Page<'_>) {
    let Some(open) = Open::of(page) else { return };
    let (cx, room) = (page.cx, page.room);
    let foot = open.at(open.layer.width, crate::behind::bottom(&open));
    let letter = Rect::from_two_pos(open.at(0.0, crate::behind::top(&open)), foot);
    if open.glyph.info.locked {
        if at(ui, letter, room, Tone::Plain, "This letter is locked", Some("Unlock")) {
            cx.run("glyph.toggleLocked", json!({ "glyphs": [open.glyph.name], "locked": false }));
        }
    } else if open.layer.is_backup_layer() {
        if at(ui, letter, room, Tone::Plain, "This is a version. It is not in the font.", Some("Show Master")) {
            let master = open.master.id.clone();
            cx.desk(move |desk, stand| desk.show_letter_master(stand, &master));
        }
    } else if !accent(ui, page, &open) && !ui.input(|input| input.pointer.any_down()) {
        far_outside(ui, page, &open, letter);
    }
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
    let Some(place) = selected_place(page).filter(|_| !anchors.is_empty()) else { return false };
    let held = GlyphData::new().ok().and_then(|data| standing(&open.doc.font, &data, open.glyph, &open.layer).ok());
    let held = held.unwrap_or_default().into_iter().find_map(|(at, how)| match how {
        Standing::Held(anchor) if at == index => Some(anchor),
        _ => None,
    });
    let free = json!({ "glyph": open.glyph.name, "layer": open.layer.id, "components": [index] });
    if let Some(anchor) = held {
        if at(ui, place, page.room, Tone::Plain, &format!("The anchor “{anchor}” holds this accent"), Some("Free It")) {
            page.cx.run("component.disableAutomaticAlignment", free);
        }
        return true;
    }
    let base =
        open.layer.shapes.iter().take(index).find_map(|shape| if let Shape::Component(own) = shape { Some(own.glyph.to_string()) } else { None });
    let (Some(base), false) = (base, anchors.iter().any(|anchor| offers(open, anchor, index))) else { return false };
    let words = format!("{base} has no anchor “{}” for {}", anchors.first().unwrap_or(&""), own.glyph);
    at(ui, place, page.room, Tone::Warn, &words, None);
    true
}
