//! Words and numbers: Inter in two weights, figures of one width.

use std::sync::Arc;

use egui::epaint::text::TextDirection;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, Context, FontFamily, FontId, Galley, Id, Painter, Pos2, Rect, Ui, Vec2, pos2, vec2};

use super::way;
use crate::places::tokens::gap;

/// The semibold face.
pub fn semibold() -> FontFamily {
    FontFamily::Name(craft::ui::fonts::SEMIBOLD.into())
}

/// `text` in one run, with figures of one width.
fn job(text: &str, font: FontId, colour: Color32) -> LayoutJob {
    let mut format = TextFormat::simple(font, colour);
    format.font_features = egui::epaint::text::FontFeatures::new([(b"tnum", 1)]);
    directed(LayoutJob::single_section(text.to_string(), format))
}

/// `job` for a window that reads from the right: its words are set from there, and a line without any, such as a number
/// or a name out of the font, from the left, so that its signs stay where they are written.
pub fn directed(mut job: LayoutJob) -> LayoutJob {
    if way::from_right() {
        job.direction = if way::line_from_right(&job.text) { TextDirection::RightToLeft } else { TextDirection::LeftToRight };
    }
    job
}

/// `text` laid out on one line, with figures of one width.
pub fn lay(painter: &Painter, text: &str, font: FontId, colour: Color32) -> Arc<Galley> {
    painter.layout_job(job(text, font, colour))
}

/// `text` in as many lines as it takes in `width`.
pub fn lay_lines(painter: &Painter, text: &str, font: FontId, colour: Color32, width: f32) -> Arc<Galley> {
    painter.layout_job(directed(LayoutJob::simple(text.to_string(), font, colour, width)))
}

/// `text`, cut with … where it is wider than `width`.
pub fn lay_in(painter: &Painter, text: &str, font: FontId, colour: Color32, width: f32) -> Arc<Galley> {
    let mut job = job(text, font, colour);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    painter.layout_job(job)
}

/// Writes `text` with `anchor` at `at`; returns where it stands.
pub fn say(ui: &Ui, at: Pos2, anchor: Align2, text: &str, font: FontId, colour: Color32) -> Rect {
    say_on(ui.painter(), at, anchor, text, font, colour)
}

pub fn say_on(painter: &Painter, at: Pos2, anchor: Align2, text: &str, font: FontId, colour: Color32) -> Rect {
    let galley = lay(painter, text, font, colour);
    let rect = anchor.anchor_size(at, galley.size());
    painter.galley(rect.min, galley, colour);
    rect
}

/// Where a line `size` large stands in the room that begins at `at`, the middle of its left end, and is `width` wide: at the
/// end one begins to read at.
fn in_line(at: Pos2, width: f32, size: Vec2) -> Rect {
    if way::from_right() {
        Align2::RIGHT_CENTER.anchor_size(pos2(at.x + width.max(0.0), at.y), size)
    } else {
        Align2::LEFT_CENTER.anchor_size(at, size)
    }
}

/// Writes `text` into the room that begins at `at` (the middle of its left end) and is `width` wide, from where one begins to
/// read, cut with … where it is wider. One that is cut stands whole at the pointer.
pub fn lay_line(ui: &Ui, at: Pos2, text: &str, font: FontId, colour: Color32, width: f32) {
    let galley = lay_in(ui.painter(), text, font, colour, width);
    let rect = in_line(at, width, galley.size());
    tell_cut(ui, rect, &galley, text);
    ui.painter().galley(rect.min, galley, colour);
}

/// [`lay_line`] in a control whose own tooltip tells what is cut. Gives whether it is.
pub fn write_line(ui: &Ui, at: Pos2, text: &str, font: FontId, colour: Color32, width: f32) -> bool {
    let galley = lay_in(ui.painter(), text, font, colour, width);
    let cut = galley.elided;
    ui.painter().galley(in_line(at, width, galley.size()).min, galley, colour);
    cut
}

/// Says `whole` at the pointer over `rect`, where `galley`, which stands there, is cut. For a name that is laid out by hand:
/// no name is cut without it, or two things that begin alike can't be told apart.
pub fn tell_cut(ui: &Ui, rect: Rect, galley: &Galley, whole: &str) {
    if galley.elided {
        super::controls::tip(ui, ("cut", rect.left().to_bits(), rect.top().to_bits()), rect, whole);
    }
}

/// A number as the window writes it: whole when it is whole, one decimal otherwise, a real minus sign.
pub fn number(v: f64) -> String {
    if !v.is_finite() {
        return "–".into();
    }
    let rounded = (v * 10.0).round() / 10.0;
    let text = if rounded.fract() == 0.0 { format!("{rounded:.0}") } else { format!("{rounded:.1}") };
    let text = if text == "-0" { "0".to_string() } else { text };
    text.replace('-', "\u{2212}")
}

/// Where the rooms are kept that numbers have on the paper of a slot, with their pass.
fn rooms(slot: Id) -> Id {
    slot.with("places.paper.rooms")
}

/// A number stands in `rect` on the paper of `slot` in this pass: what is painted after it gives way ([`beside`]).
pub fn take_room(ctx: &Context, slot: Id, rect: Rect) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let (at, taken) = d.get_temp_mut_or_default::<(u64, Vec<Rect>)>(rooms(slot));
        if *at != pass {
            (*at, *taken) = (pass, Vec::new());
        }
        taken.push(rect);
    });
}

/// `rect` moved to the right until it covers none of the numbers on the paper of `slot`.
pub fn beside(ctx: &Context, slot: Id, rect: Rect) -> Rect {
    give_way(ctx, slot, rect, |rect, over| vec2(over.right() + gap::S - rect.left(), 0.0))
}

fn give_way(ctx: &Context, slot: Id, mut rect: Rect, by: impl Fn(Rect, Rect) -> Vec2) -> Rect {
    let pass = ctx.cumulative_pass_nr();
    let taken = ctx.data(|d| d.get_temp::<(u64, Vec<Rect>)>(rooms(slot))).filter(|(at, _)| *at == pass).map(|(_, taken)| taken).unwrap_or_default();
    for _ in 0..taken.len() {
        let Some(over) = taken.iter().find(|over| over.intersects(rect)) else { break };
        rect = rect.translate(by(rect, *over));
    }
    rect
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn numbers_are_short() {
        let of = [50.0, -6.0, 0.04, -0.01, 12.25, f64::NAN].map(number);
        assert_eq!(of, ["50", "\u{2212}6", "0", "0", "12.3", "–"]);
    }
}
