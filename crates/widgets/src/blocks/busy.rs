//! The ring and the bar of work under way.

use egui::{Color32, Pos2, Sense, Shape, Stroke, Ui, vec2};
use glyphcraft_kit::Look;

const RADIUS: f32 = 6.0;
/// The share of the ring that turns while nobody knows how much is left, and how long it takes to go around.
const PIECE: f32 = 0.25;
const AROUND: f64 = 0.9;

/// The ring around `middle`, of which the share `part` is drawn from the share `from` on, clockwise from the top.
pub fn ring_part(ui: &Ui, middle: Pos2, from: f32, part: f32) {
    let look = Look::of(ui);
    ring_in(ui, middle, (from, part), (look.track, look.icon));
}

/// The same in colors of its own: that of the whole ring, and that of the part.
fn ring_in(ui: &Ui, middle: Pos2, (from, part): (f32, f32), (track, ink): (Color32, Color32)) {
    ui.painter().circle_stroke(middle, RADIUS, Stroke::new(2.0, track));
    let steps = 48.0;
    let end = (part.clamp(0.0, 1.0) * steps).round() as usize;
    let point = |at: usize| {
        let turn = (from + at as f32 / steps) * std::f32::consts::TAU;
        middle + RADIUS * vec2(turn.sin(), -turn.cos())
    };
    ui.painter().add(Shape::line((0..=end).map(point).collect(), Stroke::new(2.0, ink)));
}

/// The ring on a dark message: filled to `share`, or turning without one.
pub fn on_message(ui: &Ui, middle: Pos2, share: Option<f32>, ink: Color32) {
    let (from, part) = match share {
        Some(share) => (0.0, share),
        None => {
            ui.ctx().request_repaint();
            ((ui.input(|input| input.time) / AROUND).fract() as f32, PIECE)
        }
    };
    ring_in(ui, middle, (from, part), (ink.gamma_multiply(0.35), ink));
}

/// The ring around `middle` that turns until the work is done.
pub fn turning(ui: &Ui, middle: Pos2) {
    let from = (ui.input(|input| input.time) / AROUND).fract() as f32;
    ring_part(ui, middle, from, PIECE);
    ui.ctx().request_repaint();
}

/// A bar as wide as the room, filled to `share` of it; `None` leaves it empty.
pub fn bar(ui: &mut Ui, share: Option<f32>) {
    let look = Look::of(ui);
    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(all, 3.0, look.track);
    if let Some(share) = share {
        let part = all.with_max_x(all.min.x + (all.width() * share).max(6.0));
        ui.painter().rect_filled(part, 3.0, look.fill);
    }
}
