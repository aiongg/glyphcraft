//! Where letters stand in cells so that each is seen whole, its accents too: all of a list in one size, or each by itself.

use egui::{Color32, Painter, Rect, pos2};
use glyphcraft_kit::letters::BezPath;
use kurbo::Shape as _;

use super::Drawn;

/// How far letters reach at least and at most above the baseline and below it, and how wide they are at most, in ems. A letter
/// that goes beyond is cut, so that a broken one doesn't make all others tiny.
const ABOVE: [f64; 2] = [0.95, 1.6];
const BELOW: [f64; 2] = [0.33, 0.8];
const WIDE: f64 = 2.0;
/// What stays free above and below them.
const EDGE: f32 = 2.0;

/// The size of the letters of a list: one scale and one place of the baseline for all of them.
#[derive(Clone, Copy, Debug)]
pub struct OneSize {
    em: f64,
    above: f64,
    below: f64,
    wide: f64,
}

impl OneSize {
    /// By the tallest, the deepest and the widest of `letters`, each with its width; `em` is that of the font.
    pub fn of<'a>(letters: impl Iterator<Item = (&'a BezPath, f64)>, em: f64) -> OneSize {
        let em = em.max(1.0);
        let mut size = OneSize { em, above: 0.0, below: 0.0, wide: 0.0 };
        for (path, width) in letters {
            size.wide = size.wide.max(width);
            if let Some([low, high]) = reach(path) {
                size.above = size.above.max(high);
                size.below = size.below.max(-low);
            }
        }
        let within = |reach: f64, [least, most]: [f64; 2]| reach.clamp(least * em, most * em);
        OneSize { em, above: within(size.above, ABOVE), below: within(size.below, BELOW), wide: size.wide.clamp(1.0, WIDE * em) }
    }

    /// The points for one font unit in cells of this size, and how far below their top the baseline is.
    pub(super) fn stand(&self, wide: f32, high: f32) -> (f32, f32) {
        let upright = f64::from((high - 2.0 * EDGE).max(1.0)) / (self.above + self.below).max(1.0);
        let scale = upright.min(f64::from(wide.max(1.0)) / self.wide) as f32;
        // Letters that are small for their width stand in the middle.
        let free = high - (self.above + self.below) as f32 * scale;
        (scale, free / 2.0 + self.above as f32 * scale)
    }
}

/// The lowest and the highest point of a drawing. `None` for one that draws nothing.
fn reach(path: &BezPath) -> Option<[f64; 2]> {
    let bounds = path.bounding_box();
    (!path.elements().is_empty() && bounds.is_finite()).then_some([bounds.y0, bounds.y1])
}

/// The scale and the baseline of one letter in `place`: `scale` and `line`, unless it would be cut above or below. Then it is
/// moved, and made smaller when it is higher than `place`.
pub(super) fn unclipped(path: &BezPath, place: Rect, scale: f32, line: f32) -> (f32, f32) {
    let Some([low, high]) = reach(path) else { return (scale, line) };
    let fits = f64::from(place.height()) / (high - low).max(1.0);
    let scale = scale.min(fits as f32);
    let (highest, lowest) = (place.top() + high as f32 * scale, place.bottom() + low as f32 * scale);
    (scale, line.min(lowest).max(highest))
}

/// Fills a glyph in the middle of `place`, as `Letters::paint_in` does, and whole.
pub fn whole_glyph(painter: &Painter, drawn: Drawn<'_>, name: &str, place: Rect, ink: Color32) {
    let Some(path) = drawn.letters.outline(drawn.doc, name, drawn.master) else { return };
    let usual = place.height() / (f32::from(drawn.doc.font.units_per_em.max(1)) * 1.5);
    let (scale, line) = unclipped(&path, place, usual, place.top() + place.height() * 0.74);
    let width = super::advance(drawn, name).unwrap_or(0.0) as f32;
    let at = pos2(place.center().x - width * scale / 2.0, line);
    let painter = painter.with_clip_rect(painter.clip_rect().intersect(place));
    drawn.letters.paint(&painter, drawn.doc, name, drawn.master, at, scale, ink);
}
