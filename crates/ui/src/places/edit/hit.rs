//! What a point on the canvas is on.

use craft::behavior::kurbo::Point;
use egui::Pos2;

use super::eye::Eye;
use super::lay::{Laid, Line};
use super::texts::Spot;
use crate::places::shared::line::Side;

/// How near the pointer takes a side, the middle of a gap, and a height line, in points on the screen.
const SIDE: f64 = 12.0;
const GAP: f64 = 14.0;
const HEIGHT: f64 = 4.0;

/// Everything a point is on, worked out once for a pointer event. A tool reads what it acts on. The points of the letter
/// that is open for drawing are the toolbox's ([`super::outline`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// The line, by its place in [`Laid::lines`]. A point is on the line whose room it is in, also beside its letters.
    pub line: usize,
    /// The point on that line: font units from its left end and over its baseline.
    pub x: f64,
    pub y: f64,
    /// The letter whose advance holds the point, by its place in [`Line::letters`], and the half of it.
    pub letter: Option<usize>,
    pub half: Side,
    /// The side of a letter within reach. Where two letters meet it is that of the one under the pointer.
    pub side: Option<(usize, Side)>,
    /// The gap whose middle is within reach, by its place in [`Line::gaps`].
    pub gap: Option<usize>,
    /// The height line within reach, by its place in [`Line::heights`].
    pub height: Option<usize>,
    /// The caret place nearest to the point, among the items of the text.
    pub caret: usize,
}

impl Hit {
    /// What `at` on the screen is on; `None` beside every line.
    pub fn of(laid: &Laid, eye: &Eye, at: Pos2) -> Option<Hit> {
        let p: Point = eye.to_canvas(at);
        let i = laid.lines.partition_point(|line| line.bottom <= p.y);
        let line = laid.lines.get(i).filter(|line| line.top <= p.y)?;
        let points = line.scale * eye.zoom;
        if !(p.x.is_finite() && points > 0.0) {
            return None;
        }
        let (x, y) = ((p.x - line.left) / line.scale, (line.base - p.y) / line.scale);
        let letter = line.letter_at(x);
        let half =
            letter.and_then(|i| line.letters.get(i)).map_or(Side::Left, |l| if x < l.x + l.drawn.width / 2.0 { Side::Left } else { Side::Right });
        let nearest = |all: &mut dyn Iterator<Item = (f64, usize)>, reach: f64| {
            let near = all.filter(|(d, _)| *d * points <= reach).min_by(|a, b| a.0.total_cmp(&b.0));
            near.map(|(_, i)| i)
        };
        let gap = nearest(&mut line.gaps.iter().enumerate().map(|(i, g)| (((g.from + g.to) / 2.0 - x).abs(), i)), GAP);
        let height = nearest(&mut line.heights.iter().enumerate().map(|(i, height)| ((height - y).abs(), i)), HEIGHT);
        Some(Hit { line: i, x, y, letter, half, side: side(line, x, letter, SIDE / points), gap, height, caret: line.caret_at(x) })
    }

    /// The letter as what is held.
    pub fn spot(&self, laid: &Laid) -> Option<Spot> {
        laid.lines.get(self.line)?.spot(self.letter?)
    }
}

/// The side nearest to `x` within `reach` units; of two at one place that of the letter `under` the pointer. Letters put
/// around those of the text have none.
fn side(line: &Line, x: f64, under: Option<usize>, reach: f64) -> Option<(usize, Side)> {
    let sides = line.letters.iter().enumerate().filter(|(_, l)| l.stands() && !l.is_around());
    let sides = sides.flat_map(|(i, l)| [(i, Side::Left, l.x), (i, Side::Right, l.x + l.drawn.width)]);
    let near = sides.map(|(i, side, at)| ((at - x).abs(), Some(i) != under, i, side)).filter(|(d, ..)| *d <= reach);
    near.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))).map(|(_, _, i, side)| (i, side))
}
