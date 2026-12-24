//! Words and numbers: Inter in two weights, figures of one width.

use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, FontFamily, FontId, Galley, Painter, Pos2, Rect, Ui};

/// The semibold face.
pub fn semibold() -> FontFamily {
    FontFamily::Name(craft::ui::fonts::SEMIBOLD.into())
}

/// `text` laid out on one line, with figures of one width.
pub fn lay(painter: &Painter, text: &str, font: FontId, colour: Color32) -> Arc<Galley> {
    let mut format = TextFormat::simple(font, colour);
    format.font_features = egui::epaint::text::FontFeatures::new([(b"tnum", 1)]);
    painter.layout_job(LayoutJob::single_section(text.to_string(), format))
}

/// `text`, cut with … where it is wider than `width`.
pub fn lay_in(painter: &Painter, text: &str, font: FontId, colour: Color32, width: f32) -> Arc<Galley> {
    let mut format = TextFormat::simple(font, colour);
    format.font_features = egui::epaint::text::FontFeatures::new([(b"tnum", 1)]);
    let mut job = LayoutJob::single_section(text.to_string(), format);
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

/// Writes `text` from `at` (the middle of its left end), cut with … where it is wider than `width`.
pub fn lay_line(ui: &Ui, at: Pos2, text: &str, font: FontId, colour: Color32, width: f32) {
    let galley = lay_in(ui.painter(), text, font, colour, width);
    ui.painter().galley(Align2::LEFT_CENTER.anchor_size(at, galley.size()).min, galley, colour);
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

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn numbers_are_short() {
        let of = [50.0, -6.0, 0.04, -0.01, 12.25, f64::NAN].map(number);
        assert_eq!(of, ["50", "\u{2212}6", "0", "0", "12.3", "–"]);
    }
}
