//! 3.2.6 The italic angle on the page: what leans with it, by how much, and the dashed guides of the upright box.

use egui::{Painter, Pos2, Shape, Stroke, pos2};
use glyphcraft_kit::engine::model::{Font, Glyph, Master, metric, shown_metrics};

use crate::open::Open;
use crate::plan::{Letter, Row};
use crate::{Page, behind};

/// The steepest angle that is drawn, the same as for the numbers of the sides.
const STEEPEST: f64 = 89.0;
/// The dashes of a slanted guide, and the room between two.
const DASH: (f32, f32) = (5.0, 3.5);

/// The slant of a letter in a master with an italic angle. It turns around half the x-height: a line leans left below it and
/// right above it, so that the box stays where the numbers of the sides are measured.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lean {
    tan: f64,
    half: f64,
}

impl Lean {
    /// `None` for an upright letter.
    pub fn of(font: &Font, master: &Master, glyph: Option<&Glyph>) -> Option<Lean> {
        let tan = shown_metrics::glyph_slant(font, master, glyph, behind::data());
        let half = font.metric_pos(master, metric::X_HEIGHT, f64::from(font.units_per_em) * 0.5) / 2.0;
        (tan != 0.0 && tan.abs() < STEEPEST.to_radians().tan() && half.is_finite()).then_some(Lean { tan, half })
    }

    /// How far right of its place a point at height `y` stands, in units of the font.
    pub fn at(self, y: f64) -> f64 {
        self.tan * (y - self.half)
    }
}

/// The slant of a place in a line of text, in the units of the plan, where `y` goes down.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tilt(Option<(Lean, f64, f64)>);

impl Tilt {
    pub fn at(self, y: f64) -> f64 {
        self.0.map_or(0.0, |(lean, baseline, scale)| lean.at((baseline - y) / scale) * scale)
    }

    pub fn leans(self) -> bool {
        self.0.is_some()
    }
}

impl Page<'_> {
    /// How `letter` leans. A letter that stands upright in a column has nothing that leans.
    pub fn tilt(&self, row: &Row, letter: &Letter) -> Tilt {
        let found = || {
            if self.plan.flow.columns() && !letter.lies() {
                return None;
            }
            let font = self.cx.font()?;
            let lean = Lean::of(font, font.master(&letter.master).ok()?, font.glyph(&letter.glyph).map(|glyph| &**glyph))?;
            Some((lean, letter.origin().1, row.scale)).filter(|_| row.scale > 0.0)
        };
        Tilt(found())
    }

    /// How the gap before letter `at` of a row leans: as the letter before it, and at the start as the one after. An empty
    /// line leans as its master.
    pub fn tilt_at(&self, row: &Row, at: usize) -> Tilt {
        let letter = |at: usize| row.letters.iter().find(|letter| letter.at.letter == at);
        if let Some(letter) = at.checked_sub(1).and_then(letter).or_else(|| letter(at)) {
            return self.tilt(row, letter);
        }
        let font = self.cx.font().filter(|_| !self.plan.flow.columns() && row.scale > 0.0);
        let lean = font.and_then(|font| Lean::of(font, font.master(&row.master).ok()?, None));
        Tilt(lean.map(|lean| (lean, row.baseline, row.scale)))
    }

    /// The gap nearest to a point, found along the slant: its line, the letter it stands before, and its x at that height.
    pub fn gap_at(&self, x: f64, y: f64) -> Option<(usize, usize, f64)> {
        let row = self.plan.row_at(y)?;
        let height = y.clamp(row.top.min(row.bottom), row.top.max(row.bottom));
        let lean = |at: usize| if self.plan.flow.columns() { 0.0 } else { self.tilt_at(row, row.first.saturating_add(at)).at(height) };
        let stands = |at: usize| row.gap(at) + lean(at);
        // Of several at one place the last: marks without a width stay with the letter before them.
        let near = (0..=row.letters.len()).rev().min_by(|a, b| (stands(*a) - x).abs().total_cmp(&(stands(*b) - x).abs()))?;
        Some((row.line, row.first.saturating_add(near), stands(near)))
    }

    /// The ground between two places along a line, from `top` to `bottom`, leaning as `tilt`.
    pub fn leaning(&self, tilt: Tilt, (left, right): (f64, f64), (top, bottom): (f64, f64), color: egui::Color32) -> Shape {
        if !tilt.leans() {
            return Shape::rect_filled(self.area((left, top), (right, bottom)), 0.0, color);
        }
        let corner = |x: f64, y: f64| self.screen(x + tilt.at(y), y);
        Shape::convex_polygon(vec![corner(left, top), corner(right, top), corner(right, bottom), corner(left, bottom)], color, Stroke::NONE)
    }
}

impl Open<'_> {
    /// How far the box is moved sideways at height `y`: 0 in the upright box.
    pub fn shift(&self, y: f64) -> f64 {
        self.lean.filter(|_| self.page.slanted).map_or(0.0, |lean| lean.at(y))
    }

    /// A point of the box and of what belongs to it, on the screen.
    pub fn boxed(&self, x: f64, y: f64) -> Pos2 {
        self.at(x + self.shift(y), y)
    }
}

/// Dashed lines at the italic angle, through `x` at half the x-height, from `low` to `high`: they stand beside the upright box.
pub(crate) fn guides(painter: &Painter, open: &Open<'_>, at: &[f64], (low, high): (f64, f64)) {
    let Some(lean) = open.lean.filter(|_| !open.page.slanted) else { return };
    // Only what the window shows is dashed: a letter seen from near is far larger than it.
    let seen = painter.clip_rect();
    let height = |y: f32| (f64::from(open.origin.y - y)) / open.scale;
    let (low, high) = (low.max(height(seen.bottom())), high.min(height(seen.top())));
    if !(open.scale > 0.0 && low < high) {
        return;
    }
    let stroke = Stroke::new(1.0, open.page.look.slant);
    for &x in at {
        let ends: [Pos2; 2] = [low, high].map(|y| open.at(x + lean.at(y), y));
        let ends = ends.map(|end| pos2(end.x, end.y));
        if ends.iter().all(|end| end.x.abs() < 1e6 && end.y.abs() < 1e6) {
            painter.extend(Shape::dashed_line(&ends, stroke, DASH.0, DASH.1));
        }
    }
}
