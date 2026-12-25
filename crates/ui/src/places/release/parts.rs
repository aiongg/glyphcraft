//! What the middle of Export, Compare and the checks have in common: words over several lines, the one filled button, a bar
//! that says how far something is.

use std::sync::Arc;

use egui::{Align2, Color32, FontId, Rect, Response, Ui, pos2, vec2};

use crate::places::PlaceCx;
use crate::places::kit::{self, Way, say};
use crate::places::shared::doc::Doc;
use crate::places::shared::line::{Line, Stage};
use crate::places::shared::order::Kind;
use crate::places::shared::scripts::{is_drawn, script_of};
use crate::places::tokens::{Look, bold, font, gap, size};

/// Words over as many lines as they need.
pub fn lines(ui: &mut Ui, words: &str, face: FontId, colour: Color32) -> Rect {
    let galley = kit::lay_lines(ui.painter(), words, face, colour, ui.available_width());
    let rect = ui.allocate_space(galley.size()).1;
    ui.painter().galley(rect.min, galley, colour);
    rect
}

/// Quiet words over as many lines as they need.
pub fn note(ui: &mut Ui, words: &str) {
    let look = &Look::of(ui);
    lines(ui, words, font(size::SMALL), look.quiet);
}

/// [`lines`] that answer something one did: a screen reader reads them, and a request finds them. `id` tells them apart.
pub fn told(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, words: &str, face: FontId, colour: Color32) {
    let rect = lines(ui, words, face, colour);
    let response = ui.interact(rect, ui.scope_id().with(("told", id)), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words));
}

/// The button of a page that is filled with the accent.
pub fn main_button(ui: &mut Ui, words: &str, enabled: bool) -> Response {
    let look = &Look::of(ui);
    let galley = kit::lay(ui.painter(), words, bold(size::TEXT), look.on_hold);
    let rect = ui.allocate_space(vec2(galley.size().x + 2.0 * gap::L, size::control() + gap::XS)).1;
    let response = kit::press(ui, rect, ui.scope_id().with(("main", kit::key(ui, words))), words, enabled);
    ui.painter().rect_filled(rect, look.radius, if enabled { look.hold } else { look.track });
    kit::controls::focus_ring(ui, &response, rect, look);
    ui.painter().galley(Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size()).min, galley, look.on_hold);
    response
}

/// Controls beside each other.
pub fn beside(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control() + gap::XS)).1;
    kit::part(ui, rect, name, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap::S;
        add(ui);
    });
}

/// How far something is: a bar over the width that is left.
pub fn bar(ui: &mut Ui, name: &str, part: f32) {
    let look = &Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), 6.0)).1;
    let response = ui.interact(rect, ui.scope_id().with(("bar", kit::key(ui, name))), egui::Sense::hover());
    let percent = f64::from((part * 100.0).round());
    response.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, name);
        info.value = Some(percent);
        info
    });
    ui.painter().rect_filled(rect, 3.0, look.track);
    let filled = Rect::from_min_size(rect.min, vec2(rect.width() * part.clamp(0.0, 1.0), rect.height()));
    ui.painter().rect_filled(Way::of(rect).rect(filled), 3.0, look.hold);
}

/// Words on the line of a row, with quiet words at its end.
pub fn line(ui: &mut Ui, words: &str, end: &str) {
    let look = &Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
    let way = Way::of(rect);
    let end = way.rect(say(ui, way.pos(rect.right_center()), way.anchor(Align2::RIGHT_CENTER), end, font(size::SMALL), look.quiet));
    let room = way.rect(Rect::from_min_max(rect.min, pos2(end.left() - gap::S, rect.bottom())));
    kit::lay_line(ui, room.left_center(), words, font(size::TEXT), look.text, room.width());
}

/// The glyphs that write `text`, when the font can: each character has a drawing or is a space, and they stand one after the
/// other from the left, which letters that join or read from the right do not.
pub fn own_letters(doc: &Doc, text: &str) -> Option<Vec<Arc<str>>> {
    const PLAIN: [&str; 3] = ["Latin", "Greek", "Cyrillic"];
    let plain = |c: char| script_of(c).is_none_or(|script| PLAIN.contains(&script));
    let names = doc.letters(text);
    if names.is_empty() || names.len() != text.chars().count() || !text.chars().all(plain) {
        return None;
    }
    let blank = |name: &str| doc.order.entry(name).is_some_and(|entry| entry.kind == Kind::Blank);
    let there = |name: &Arc<str>| blank(name) || doc.font.glyph(name).is_some_and(|glyph| is_drawn(glyph));
    names.iter().all(there).then_some(names)
}

/// Draws `line` at the end of `room` one begins to read at, `size` points to the em, and smaller where it is wider than the
/// room. Its letters follow each other as they do in the font.
pub fn set(ui: &Ui, cx: &PlaceCx<'_>, line: &Line, room: Rect, size: f32, colour: Color32) {
    /// How far under the middle of the room the baseline lies, of the size.
    const BASE: f32 = 0.3;
    let (wide, em) = (line.width as f32, cx.view.em() as f32);
    if !wide.is_finite() || wide <= 0.0 || !room.is_positive() {
        return;
    }
    let scale = (size / em).min(room.width() / wide);
    let left = Way::of(room).rect(Rect::from_min_size(room.min, vec2(wide * scale, room.height()))).left();
    let origin = pos2(left, room.center().y + em * scale * BASE);
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(room.expand2(vec2(size / 4.0, 0.0))));
    Stage { origin, scale }.draw(&painter, &Look::of(ui), cx.ink, line, colour);
}
