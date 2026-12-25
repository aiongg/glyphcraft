//! The rulers at the top and the left of a paper, in font units: counted from where zero stands on the paper, to the right
//! and upwards. They know of no tool and no letter; who shows them says where zero is and how large a unit is.
//!
//! The steps are craft's ([`canvas::Rulers::ticks`]). craft's own ruler counts downwards only, which would give the
//! heights over the baseline a minus sign, so the drawing is done here: a long tick with its number beside it, those
//! of the left ruler turned to read upwards, and a dashed mark on both rulers where the pointer is.

use std::f32::consts::FRAC_PI_2;

use craft::behavior::RulerUnits;
use craft::behavior::kurbo::Point;
use craft::ui::canvas::{self, TickRule};
use craft::ui::primitives::TickRank;
use egui::epaint::TextShape;
use egui::{Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};

use crate::places::kit;
use crate::places::tokens::{Look, font, size};

/// The lengths of the short ticks and of the one halfway between two numbers.
const SHORT: f32 = 4.0;
const HALF: f32 = 7.0;
/// From a long tick to its number, and from the upper edge to the numbers of the top ruler.
const BESIDE: f32 = 2.0;
const EDGE: f32 = 1.0;
/// The arms of the cross in the corner, and the dashes of the pointer's mark.
const ARM: f32 = 4.0;
const DASH: f32 = 1.5;
/// Values further from zero than this have no ticks.
const FAR: f64 = 1e12;

/// How deep a ruler is. It grows with the text size of the settings.
pub fn band() -> f32 {
    size::RULER + font(size::RULER_NUMBER).size - size::RULER_NUMBER
}

/// The two rulers of a paper and the corner where they meet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rulers {
    pub top: Rect,
    pub left: Rect,
    pub corner: Rect,
    /// The paper beside them.
    paper: Rect,
    /// Where zero is on screen, and the points a unit takes there to the right and upwards.
    zero: Point,
    scale: [f64; 2],
}

impl Rulers {
    /// The rulers inside `room`, with zero at the screen point `zero` and `scale` points to a unit.
    pub fn new(room: Rect, zero: Point, scale: f64) -> Rulers {
        let inner = room.min + vec2(band(), band());
        Rulers {
            top: Rect::from_min_max(pos2(inner.x, room.top()), pos2(room.right(), inner.y)),
            left: Rect::from_min_max(pos2(room.left(), inner.y), pos2(inner.x, room.bottom())),
            corner: Rect::from_min_max(room.min, inner),
            paper: Rect::from_min_max(inner, room.max),
            zero,
            scale: [scale; 2],
        }
    }

    /// These with `scale` points to a unit to the right and upwards. Less than none counts the other way.
    pub fn with_scale(self, scale: [f64; 2]) -> Rulers {
        Rulers { scale, ..self }
    }

    /// The ticks of the top ruler: the value, where it stands on screen, its rank.
    fn across(&self) -> Vec<(f64, f32, TickRank)> {
        let [scale, _] = self.scale;
        let value = |x: f32| (f64::from(x) - self.zero.x) / scale;
        let ticks = ticks(value(self.top.left()), value(self.top.right()), scale);
        ticks.into_iter().map(|(v, rank)| (v, (self.zero.x + v * scale) as f32, rank)).collect()
    }

    /// The ticks of the left ruler, which counts upwards.
    fn up(&self) -> Vec<(f64, f32, TickRank)> {
        let [_, scale] = self.scale;
        let value = |y: f32| (self.zero.y - f64::from(y)) / scale;
        let ticks = ticks(value(self.left.bottom()), value(self.left.top()), scale);
        ticks.into_iter().map(|(v, rank)| (v, (self.zero.y - v * scale) as f32, rank)).collect()
    }

    /// Draws them over the paper.
    pub fn paint(&self, ui: &Ui) {
        let look = Look::of(ui);
        let face = font(size::RULER_NUMBER);
        let stroke = Stroke::new(1.0, look.dot);
        let whole = ui.painter();
        for part in [self.top, self.left, self.corner] {
            whole.rect_filled(part, 0.0, look.pane);
        }

        let (top, painter) = (self.top, ui.painter_at(self.top));
        for (value, x, rank) in self.across() {
            let at = painter.round_to_pixel_center(x);
            painter.vline(at, top.bottom() - length(rank)..=top.bottom(), stroke);
            if rank == TickRank::Major {
                let number = kit::lay(&painter, &kit::number(value), face.clone(), look.text);
                painter.galley(pos2(at + BESIDE, top.top() + EDGE), number, look.text);
            }
        }

        let (left, painter) = (self.left, ui.painter_at(self.left));
        // Between the edge and the short ticks.
        let middle = (left.left() + left.right() - SHORT) / 2.0;
        for (value, y, rank) in self.up() {
            let at = painter.round_to_pixel_center(y);
            painter.hline(left.right() - length(rank)..=left.right(), at, stroke);
            if rank == TickRank::Major {
                let number = kit::lay(&painter, &kit::number(value), face.clone(), look.text);
                let from = pos2(middle - number.size().y / 2.0, at - BESIDE);
                painter.add(TextShape::new(from, number, look.text).with_angle(-FRAC_PI_2));
            }
        }

        let (x, y) = (whole.round_to_pixel_center(self.paper.left() - 1.0), whole.round_to_pixel_center(self.paper.top() - 1.0));
        whole.vline(x, self.left.y_range(), look.rule());
        whole.hline(self.top.x_range(), y, look.rule());
        let centre = self.corner.center();
        let (x, y) = (whole.round_to_pixel_center(centre.x), whole.round_to_pixel_center(centre.y));
        whole.hline(x - ARM..=x + ARM, y, stroke);
        whole.vline(x, y - ARM..=y + ARM, stroke);

        if let Some([across, up]) = self.marks(ui) {
            let stroke = Stroke::new(1.0, look.quiet);
            ui.painter_at(self.top).extend(Shape::dashed_line(&across, stroke, DASH, DASH));
            ui.painter_at(self.left).extend(Shape::dashed_line(&up, stroke, DASH, DASH));
        }
    }

    /// The lines that mark the pointer on the top and on the left ruler, while it is over the paper.
    fn marks(&self, ui: &Ui) -> Option<[[Pos2; 2]; 2]> {
        let at = ui.input(|i| i.pointer.latest_pos()).filter(|p| p.is_finite() && ui.rect_contains_pointer(self.paper) && self.paper.contains(*p))?;
        let (x, y) = (ui.painter().round_to_pixel_center(at.x), ui.painter().round_to_pixel_center(at.y));
        let across = [pos2(x, self.top.top()), pos2(x, self.top.bottom())];
        Some([across, [pos2(self.left.left(), y), pos2(self.left.right(), y)]])
    }
}

fn length(rank: TickRank) -> f32 {
    match rank {
        TickRank::Major => band(),
        TickRank::Mid => HALF,
        _ => SHORT,
    }
}

/// The ticks from `from` to `to` and one number past each end, at `scale` points to a unit: whole units only, which is
/// what letters are drawn in. With a scale less than none the values fall on the way. None when a value is no number or too
/// far away.
fn ticks(from: f64, to: f64, scale: f64) -> Vec<(f64, TickRank)> {
    let (low, high, scale) = if scale < 0.0 { (to, from, -scale) } else { (from, to, scale) };
    let sound = scale.is_finite() && scale > 0.0 && low.abs() <= FAR && high.abs() <= FAR && low <= high;
    if !sound {
        return Vec::new();
    }
    let ticks = canvas::Rulers::ticks(&RulerUnits::pixels(), TickRule::Metric, scale, low..=high);
    let whole = |v: f64| (v - v.round()).abs() < 1e-6;
    ticks.into_iter().filter(|t| whole(t.value)).map(|t| (t.value.round(), t.rank)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(ticks: &[(f64, f32, TickRank)]) -> Vec<(f64, f32)> {
        ticks.iter().filter(|t| t.2 == TickRank::Major).map(|t| (t.0, t.1)).collect()
    }

    #[test]
    fn they_count_from_zero_to_the_right_and_upwards() {
        let room = Rect::from_min_size(pos2(100.0, 50.0), vec2(600.0, 400.0));
        let rulers = Rulers::new(room, Point::new(300.0, 350.0), 0.5);
        let (across, up) = (numbers(&rulers.across()), numbers(&rulers.up()));
        for (value, x) in [(0.0, 300.0), (200.0, 400.0), (-200.0, 200.0)] {
            assert!(across.contains(&(value, x)), "{value}: {across:?}");
        }
        for (value, y) in [(0.0, 350.0), (400.0, 150.0), (-200.0, 450.0)] {
            assert!(up.contains(&(value, y)), "{value}: {up:?}");
        }
    }

    #[test]
    fn a_mirrored_axis_counts_to_the_left_and_each_has_its_own_scale() {
        let room = Rect::from_min_size(pos2(100.0, 50.0), vec2(600.0, 400.0));
        let rulers = Rulers::new(room, Point::new(300.0, 350.0), 0.5).with_scale([-0.5, 1.0]);
        let (across, up) = (numbers(&rulers.across()), numbers(&rulers.up()));
        for (value, x) in [(0.0, 300.0), (200.0, 200.0), (-200.0, 400.0)] {
            assert!(across.contains(&(value, x)), "{value}: {across:?}");
        }
        for (value, y) in [(0.0, 350.0), (200.0, 150.0)] {
            assert!(up.contains(&(value, y)), "{value}: {up:?}");
        }
    }

    #[test]
    fn numbers_have_room_and_ticks_are_whole_units_at_every_size() {
        for scale in [0.01, 0.07, 0.25, 0.5, 1.0, 1.7, 3.0, 8.0, 25.0, 100.0] {
            let ticks = ticks(-3.0 / scale, 900.0 / scale, scale);
            let long: Vec<f64> = ticks.iter().filter(|t| t.1 == TickRank::Major).map(|t| t.0).collect();
            assert!(long.contains(&0.0), "{scale}");
            assert!(long.windows(2).all(|w| (w[1] - w[0]) * scale >= 60.0 - 1e-6), "{scale}: {long:?}");
            assert!(ticks.windows(2).all(|w| w[1].0 - w[0].0 >= 1.0), "{scale}: {ticks:?}");
        }
    }

    #[test]
    fn a_view_that_makes_no_sense_has_no_ticks() {
        for (low, high, scale) in [
            (0.0, 10.0, 0.0),
            (0.0, 10.0, -1.0),
            (10.0, 0.0, 0.0),
            (0.0, 10.0, f64::NAN),
            (f64::NAN, 10.0, 1.0),
            (0.0, f64::INFINITY, 1.0),
            (0.0, 1e300, 1e-300),
            (10.0, 0.0, 1.0),
        ] {
            assert!(ticks(low, high, scale).is_empty(), "{low} {high} {scale}");
        }
    }
}
