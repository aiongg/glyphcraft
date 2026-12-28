//! A letter with a mark across its left upright and one across its level bar: where stems are measured.

use egui::{Rect, Ui, pos2};
use glyphcraft_kit::Look;
use glyphcraft_kit::letters::fill;
use kurbo::{BezPath, Line, Shape};

/// How far the crossing of the upright is from the foot of the letter, and of the bar from its left, as parts of its box.
const UPRIGHT_AT: f64 = 0.25;
const BAR_AT: f64 = 0.5;

/// The places where `outline` crosses the line from `from` to `to`, in order along it, as parts of it.
fn crossings(outline: &BezPath, from: kurbo::Point, to: kurbo::Point) -> Vec<f64> {
    let line = Line::new(from, to);
    let mut all: Vec<f64> = outline.segments().flat_map(|segment| segment.intersect_line(line)).map(|hit| hit.line_t).collect();
    all.sort_by(f64::total_cmp);
    all.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    all
}

/// Draws `outline` as large as fits `place`, and the marks asked for.
pub fn stem_marks(ui: &Ui, place: Rect, outline: &BezPath, upright: bool, bar: bool) {
    let bounds = outline.bounding_box();
    if !bounds.is_finite() || bounds.width() <= 0.0 || bounds.height() <= 0.0 {
        return;
    }
    let scale = (f64::from(place.width()) / bounds.width()).min(f64::from(place.height()) / bounds.height());
    let left = f64::from(place.center().x) - bounds.center().x * scale;
    let foot = f64::from(place.bottom()) + bounds.y0 * scale;
    let screen = |x: f64, y: f64| pos2((left + x * scale) as f32, (foot - y * scale) as f32);
    let look = Look::of(ui);
    fill(ui.painter(), outline, pos2(left as f32, foot as f32), scale as f32, look.ink);
    let mark = look.hand;
    if upright {
        let y = bounds.y0 + bounds.height() * UPRIGHT_AT;
        let (from, to) = (kurbo::Point::new(bounds.x0 - 1.0, y), kurbo::Point::new(bounds.x1 + 1.0, y));
        if let [a, b, ..] = crossings(outline, from, to)[..] {
            let x = |t: f64| from.x + (to.x - from.x) * t;
            let (a, b) = (screen(x(a), y), screen(x(b), y));
            ui.painter().rect_filled(Rect::from_min_max(pos2(a.x, a.y - 3.0), pos2(b.x, a.y + 3.0)), 0.0, mark);
            for end in [a.x, b.x] {
                ui.painter().rect_filled(Rect::from_min_max(pos2(end - 2.0, a.y - 13.0), pos2(end + 2.0, a.y + 13.0)), 0.0, mark);
            }
        }
    }
    if bar {
        let x = bounds.x0 + bounds.width() * BAR_AT;
        let (from, to) = (kurbo::Point::new(x, bounds.y0 - 1.0), kurbo::Point::new(x, bounds.y1 + 1.0));
        let hits = crossings(outline, from, to);
        // The stretch of ink nearest the middle of the letter.
        let y = |t: f64| from.y + (to.y - from.y) * t;
        let middle = bounds.center().y;
        let off = |pair: &[f64]| pair.iter().map(|t| y(*t)).sum::<f64>() / 2.0 - middle;
        if let Some(&[a, b]) = hits.chunks_exact(2).min_by(|a, b| off(a).abs().total_cmp(&off(b).abs())) {
            let (a, b) = (screen(x, y(a)), screen(x, y(b)));
            ui.painter().rect_filled(Rect::from_min_max(pos2(a.x - 2.0, b.y), pos2(a.x + 2.0, a.y)), 0.0, mark);
            for end in [a.y, b.y] {
                ui.painter().rect_filled(Rect::from_min_max(pos2(a.x - 13.0, end - 1.5), pos2(a.x + 13.0, end + 1.5)), 0.0, mark);
            }
        }
    }
}
