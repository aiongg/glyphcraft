//! Small pictures of a letter, for the head of Properties and the rows of Layers: its drawing in a box, or one of its shapes
//! in ink over the rest of the letter in a pale tone.

use egui::{Color32, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::engine::model::{Glyph, Layer};
use glyphcraft_kit::letters::{BezPath, fill};
use glyphcraft_kit::{Cx, Look, size};
use glyphcraft_widgets::color_paint;

/// The height of a row that has a picture.
pub const ROW: f32 = 28.0;
/// The width of a picture.
pub const WIDTH: f32 = 26.0;

/// Draws the box of a picture at the left end of `room` and gives its place.
pub fn frame(ui: &Ui, room: Rect) -> Rect {
    let square = Rect::from_min_size(pos2(room.left(), room.top() + 2.0), vec2(WIDTH, room.height() - 4.0));
    let look = Look::of(ui);
    ui.painter().rect_filled(square, size::RADIUS, look.paper);
    ui.painter().rect_stroke(square, size::RADIUS, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    square
}

/// Fills `outline`, of a drawing `width` units wide, into the box of a picture.
pub fn paint(ui: &Ui, square: Rect, units_per_em: u16, width: f64, outline: &BezPath, colour: Color32) {
    if !ui.is_rect_visible(square) {
        return;
    }
    let (at, scale) = placed(square, units_per_em, width);
    fill(&ui.painter().with_clip_rect(ui.clip_rect().intersect(square)), outline, at, scale, colour);
}

/// Fills a glyph as `layer` of it shows it into the box of a picture. It is filled once and kept until it changes.
pub fn paint_glyph(ui: &Ui, cx: &Cx<'_>, square: Rect, width: f64, glyph: &str, layer: &str, colour: Color32) {
    let Some(doc) = cx.doc().filter(|_| ui.is_rect_visible(square)) else { return };
    let (at, scale) = placed(square, doc.font.units_per_em, width);
    cx.letters.paint(&ui.painter().with_clip_rect(ui.clip_rect().intersect(square)), doc, glyph, layer, at, scale, colour);
}

/// The colors of a color drawing in the box of a picture. False when `layer` is none.
pub fn paint_color(ui: &Ui, cx: &Cx<'_>, square: Rect, units_per_em: u16, glyph: &Glyph, layer: &Layer) -> bool {
    if !ui.is_rect_visible(square) {
        return false;
    }
    let (at, scale) = placed(square, units_per_em, layer.width);
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(square));
    color_paint::paint(&painter, cx, glyph, layer, at, scale, Look::of(ui).ink)
}

/// Where the origin of a drawing `width` units wide lies in the box, and the points per unit. A wide letter is drawn smaller,
/// so that all of it is there.
fn placed(square: Rect, units_per_em: u16, width: f64) -> (Pos2, f32) {
    let scale = (square.height() / (f32::from(units_per_em.max(1)) * 1.25)).min((square.width() - 2.0) / (width as f32).max(1.0));
    (pos2(square.center().x - width as f32 * scale / 2.0, square.top() + square.height() * 0.74), scale)
}
