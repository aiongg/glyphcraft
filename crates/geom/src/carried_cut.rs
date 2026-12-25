//! Where a straight cut of one drawing goes on another drawing of the same outline, such as another master.
//!
//! The cut crosses the same sides there. A cut that is neither level nor upright crosses each at the parameter it has
//! here. A level or upright one stays so: all its places get one coordinate, as near as it can be to those parameters. A
//! short side counts more than a long one, since a unit is a larger share of it.

use std::collections::BTreeMap;

use kurbo::Point;
use kurbo::common::solve_quadratic;

use crate::Piece;

/// The step coordinates are compared in when the font has no grid, in units.
const FINE: f64 = 0.01;
/// Bisection steps to a coordinate on a piece; 2⁻⁶⁰ of it is far below any unit.
const BISECTION_STEPS: usize = 60;

/// The way a cut runs that keeps it on every drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutAxis {
    /// All places of the cut have one y.
    Level,
    /// All have one x.
    Upright,
}

impl CutAxis {
    fn of(self, p: Point) -> f64 {
        match self {
            CutAxis::Level => p.y,
            CutAxis::Upright => p.x,
        }
    }
}

/// One place of a cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CutPlace {
    /// At a point both drawings have: where it is here, and there.
    Fixed(Point, Point),
    /// Inside a piece, at the parameter `t` here. `on` tells the pieces of an outline apart.
    Inside { on: (usize, usize, usize), here: Piece, there: Piece, t: f64 },
}

impl CutPlace {
    fn here(&self) -> Point {
        match self {
            CutPlace::Fixed(here, _) => *here,
            CutPlace::Inside { here, t, .. } => here.eval(*t),
        }
    }
}

/// A part of a piece along which one coordinate only grows or only falls.
#[derive(Clone, Copy, Debug)]
struct Arm {
    /// The parameters it runs between, and the coordinate at each.
    t: (f64, f64),
    at: (f64, f64),
}

impl Arm {
    fn grows(&self) -> bool {
        self.at.1 > self.at.0
    }

    fn away(&self, t: f64) -> f64 {
        (self.t.0 - t).max(t - self.t.1).max(0.0)
    }
}

/// The arms of `piece` along its parameter, without those on which the coordinate stays the same.
fn arms(piece: &Piece, axis: CutAxis) -> Vec<Arm> {
    let turns: Vec<f64> = match piece {
        Piece::Line(_) => Vec::new(),
        Piece::Quad(q) => {
            let (a, b) = (axis.of(q.p1) - axis.of(q.p0), axis.of(q.p2) - axis.of(q.p1));
            vec![a / (a - b)]
        }
        Piece::Cubic(c) => {
            let (a, b, d) = (axis.of(c.p1) - axis.of(c.p0), axis.of(c.p2) - axis.of(c.p1), axis.of(c.p3) - axis.of(c.p2));
            solve_quadratic(a, 2.0 * (b - a), a - 2.0 * b + d).into_iter().collect()
        }
    };
    let mut ends: Vec<f64> = turns.into_iter().filter(|t| *t > 0.0 && *t < 1.0).collect();
    ends.extend([0.0, 1.0]);
    ends.sort_by(f64::total_cmp);
    let value = |t: f64| axis.of(piece.eval(t));
    ends.windows(2)
        .filter_map(|ends| if let [a, b] = ends { Some(Arm { t: (*a, *b), at: (value(*a), value(*b)) }) } else { None })
        .filter(|arm| arm.at.0.is_finite() && arm.at.1.is_finite() && arm.at.0 != arm.at.1)
        .collect()
}

/// The arm of `there` that goes with the place `t` of `here`. `several`: other places of the cut are on this piece too. Then it is
/// the arm with the same number, when both drawings turn as often, so that no two places take one another's.
fn matching(here: &Piece, there: &Piece, t: f64, several: bool, axis: CutAxis) -> Option<Arm> {
    let (own, others) = (arms(here, axis), arms(there, axis));
    let arm = nearest(own.iter().copied(), t)?;
    if several && own.len() == others.len() {
        let same = own.iter().position(|a| a.t == arm.t).and_then(|at| others.get(at)).filter(|a| a.grows() == arm.grows());
        if let Some(same) = same {
            return Some(*same);
        }
    }
    nearest(others.into_iter().filter(|a| a.grows() == arm.grows()), t)
}

/// The arm nearest to `t`.
fn nearest(arms: impl Iterator<Item = Arm>, t: f64) -> Option<Arm> {
    arms.min_by(|a, b| a.away(t).total_cmp(&b.away(t)))
}

/// The way a cut along `line` through `places` runs, on a grid of `step` units: that of the line, else that of the places it
/// makes. `None` for a slanted cut.
fn axis(line: (Point, Point), places: &[CutPlace], step: f64) -> Option<CutAxis> {
    let one = |points: &[Point]| {
        let along = |axis: CutAxis| {
            let mut near = points.iter().map(|p| (axis.of(*p) / step).round());
            let first = near.next();
            near.all(|at| Some(at) == first)
        };
        match (along(CutAxis::Level), along(CutAxis::Upright)) {
            (true, false) => Some(CutAxis::Level),
            (false, true) => Some(CutAxis::Upright),
            _ => None,
        }
    };
    one(&[line.0, line.1]).or_else(|| one(&places.iter().map(CutPlace::here).collect::<Vec<_>>()))
}

/// The parameters at which a cut along `line`, which crosses this drawing at `places`, crosses the other one; what stands for
/// a [`CutPlace::Fixed`] means nothing. New nodes go on a grid of `grid` units. An error is the way the cut runs, when no
/// single coordinate crosses the same sides there.
pub fn carry_cut(line: (Point, Point), places: &[CutPlace], grid: f64) -> Result<Vec<f64>, CutAxis> {
    let step = if grid.is_finite() && grid > FINE { grid } else { FINE };
    let as_here = || places.iter().map(|place| if let CutPlace::Inside { t, .. } = place { *t } else { 0.0 }).collect();
    // A line drawn along a side that is level itself, a little off it, is no level cut of that side, which keeps its share.
    let crosses = |place: &CutPlace, axis: CutAxis| if let CutPlace::Inside { here, .. } = place { !arms(here, axis).is_empty() } else { true };
    let several = |axis: CutAxis| places.iter().filter(|place| crosses(place, axis)).take(2).count() > 1;
    let Some(axis) = axis(line, places, step).filter(|axis| several(*axis)) else { return Ok(as_here()) };
    let mut on_piece: BTreeMap<(usize, usize, usize), usize> = BTreeMap::new();
    for place in places {
        if let CutPlace::Inside { on, .. } = place {
            *on_piece.entry(*on).or_default() += 1;
        }
    }

    // The coordinate the points both drawings have give, the room the sides leave, and the mean of the places on them.
    let mut fixed: Option<f64> = None;
    let (mut low, mut high) = (f64::NEG_INFINITY, f64::INFINITY);
    let (mut sum, mut weights) = (0.0, 0.0);
    let mut found: Vec<Option<Arm>> = Vec::with_capacity(places.len());
    for place in places {
        match place {
            _ if !crosses(place, axis) => found.push(None),
            CutPlace::Fixed(_, there) => {
                let at = axis.of(*there);
                if !at.is_finite() || fixed.is_some_and(|other| (other / step).round() != (at / step).round()) {
                    return Err(axis);
                }
                fixed = fixed.or(Some(at));
                found.push(None);
            }
            CutPlace::Inside { on, here, there, t } => {
                let several = on_piece.get(on).is_some_and(|count| *count > 1);
                let arm = matching(here, there, *t, several, axis).ok_or(axis)?;
                let (least, most) = (arm.at.0.min(arm.at.1), arm.at.0.max(arm.at.1));
                let weight = (most - least).powi(-2);
                sum += weight * axis.of(there.eval(t.clamp(arm.t.0, arm.t.1)));
                weights += weight;
                // A node of the cut never falls on an end of the side.
                (low, high) = (low.max(least + step), high.min(most - step));
                found.push(Some(arm));
            }
        }
    }
    let target = match fixed {
        Some(at) => at,
        None if low <= high => (((sum / weights).max(low).min(high)) / step).round() * step,
        None => return Err(axis),
    };
    // Rounding may take it up to half a step into the room kept free.
    if !target.is_finite() || target < low - 0.6 * step || target > high + 0.6 * step {
        return Err(axis);
    }

    let mut out = Vec::with_capacity(places.len());
    let mut sides: Vec<((usize, usize, usize), f64, f64)> = Vec::new();
    for (place, arm) in places.iter().zip(found) {
        let CutPlace::Inside { on, there, t, .. } = place else {
            out.push(0.0);
            continue;
        };
        let Some(arm) = arm else {
            out.push(*t);
            continue;
        };
        let (mut a, mut b) = arm.t;
        for _ in 0..BISECTION_STEPS {
            let middle = f64::midpoint(a, b);
            if (axis.of(there.eval(middle)) < target) == arm.grows() {
                a = middle;
            } else {
                b = middle;
            }
        }
        let at = f64::midpoint(a, b);
        sides.push((*on, *t, at));
        out.push(at);
    }
    // Two places on one piece stay two, in their order.
    sides.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let keeps_order = |pair: &[((usize, usize, usize), f64, f64)]| if let [a, b] = pair { a.0 != b.0 || a.1 == b.1 || a.2 < b.2 } else { true };
    if sides.windows(2).all(keeps_order) { Ok(out) } else { Err(axis) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use kurbo::{CubicBez, Line};

    use super::*;

    fn side(on: usize, here: ((f64, f64), (f64, f64)), there: ((f64, f64), (f64, f64)), t: f64) -> CutPlace {
        let line = |(a, b): ((f64, f64), (f64, f64))| Piece::Line(Line::new(a, b));
        CutPlace::Inside { on: (0, on, 0), here: line(here), there: line(there), t }
    }

    fn point(place: &CutPlace, t: f64) -> Point {
        match place {
            CutPlace::Fixed(_, there) => *there,
            CutPlace::Inside { there, .. } => there.eval(t),
        }
    }

    const LEVEL: (Point, Point) = (Point::new(-50.0, 200.0), Point::new(300.0, 200.0));

    /// The stem of an E: its left side is the whole height, its right one the room between two arms, which is elsewhere in the
    /// bold drawing.
    fn stem(bold_right: (f64, f64)) -> [CutPlace; 2] {
        [
            side(0, ((0.0, 800.0), (0.0, 0.0)), ((0.0, 800.0), (0.0, 0.0)), 0.75),
            side(1, ((100.0, 100.0), (100.0, 350.0)), ((180.0, bold_right.0), (180.0, bold_right.1)), 0.4),
        ]
    }

    #[test]
    fn a_level_cut_stays_level_on_sides_of_other_lengths() {
        for (right, y) in [((150.0, 330.0), 222.0), ((500.0, 700.0), 580.0)] {
            let places = stem(right);
            let ts = carry_cut(LEVEL, &places, 1.0).unwrap();
            let at: Vec<Point> = places.iter().zip(&ts).map(|(place, t)| point(place, *t)).collect();
            assert!((at[0].y - at[1].y).abs() < 1e-6, "{at:?}");
            assert!((at[0].y - y).abs() < 25.0, "near the place on the short side: {at:?}");
        }
        // The same turned by a quarter, with a line drawn by hand that is a little off.
        let turned = |place: CutPlace| match place {
            CutPlace::Inside { on, here: Piece::Line(a), there: Piece::Line(b), t } => {
                let turn = |l: Line| Piece::Line(Line::new((l.p0.y, l.p0.x), (l.p1.y, l.p1.x)));
                CutPlace::Inside { on, here: turn(a), there: turn(b), t }
            }
            other => other,
        };
        let places = stem((150.0, 330.0)).map(turned);
        let ts = carry_cut((Point::new(200.4, -50.0), Point::new(199.7, 300.0)), &places, 1.0).unwrap();
        assert!((point(&places[0], ts[0]).x - point(&places[1], ts[1]).x).abs() < 1e-6);
    }

    #[test]
    fn a_slanted_cut_and_a_single_place_keep_their_share() {
        let places = stem((150.0, 330.0));
        let mut slanted = places;
        if let CutPlace::Inside { t, .. } = &mut slanted[1] {
            *t = 0.8;
        }
        assert_eq!(carry_cut((Point::new(-50.0, 150.0), Point::new(300.0, 500.0)), &slanted, 1.0), Ok(vec![0.75, 0.8]));
        assert_eq!(carry_cut(LEVEL, &places[..1], 1.0), Ok(vec![0.75]));
    }

    #[test]
    fn a_cut_that_cannot_stay_level_says_so() {
        // The sides have no height in common, or a node the cut goes through is above the side.
        let apart = [stem((150.0, 330.0))[0], side(1, ((100.0, 100.0), (100.0, 350.0)), ((180.0, 900.0), (180.0, 990.0)), 0.4)];
        assert_eq!(carry_cut(LEVEL, &apart, 1.0), Err(CutAxis::Level));
        let flat = [stem((150.0, 330.0))[0], side(1, ((100.0, 100.0), (100.0, 350.0)), ((180.0, 90.0), (280.0, 90.0)), 0.4)];
        assert_eq!(carry_cut(LEVEL, &flat, 1.0), Err(CutAxis::Level));
        let node = |y: f64| CutPlace::Fixed(Point::new(0.0, 200.0), Point::new(0.0, y));
        assert_eq!(carry_cut(LEVEL, &[node(400.0), stem((150.0, 330.0))[1]], 1.0), Err(CutAxis::Level));
        assert_eq!(carry_cut(LEVEL, &[node(400.0), node(401.0)], 1.0), Err(CutAxis::Level));
        let places = [node(300.0), stem((150.0, 330.0))[1]];
        let ts = carry_cut(LEVEL, &places, 1.0).unwrap();
        assert!((point(&places[1], ts[1]).y - 300.0).abs() < 1e-6, "at the height of the node");
    }

    #[test]
    fn a_line_drawn_along_a_level_side_is_no_level_cut() {
        let top = side(2, ((0.0, 200.0), (100.0, 200.0)), ((0.0, 260.0), (180.0, 260.0)), 0.5);
        let places = [top, stem((150.0, 330.0))[1]];
        assert_eq!(carry_cut((Point::new(-50.0, 200.3), Point::new(300.0, 199.8)), &places, 1.0), Ok(vec![0.5, 0.4]));
        // The other sides are cut level all the same.
        let [left, right] = stem((150.0, 330.0));
        let places = [top, left, right];
        let ts = carry_cut((Point::new(-50.0, 200.3), Point::new(300.0, 199.8)), &places, 1.0).unwrap();
        assert_eq!(ts[0], 0.5);
        assert!((point(&left, ts[1]).y - point(&right, ts[2]).y).abs() < 1e-6, "{ts:?}");
    }

    /// Three places on one curve that rises, falls and rises. In the other drawing it falls later and by 5 units only, so that all
    /// three are nearest to its first part.
    #[test]
    fn three_places_on_one_wave_each_keep_their_part_of_it() {
        let wave = |[a, b, c, d]: [f64; 4]| Piece::Cubic(CubicBez::new((0.0, a), (100.0, b), (200.0, c), (300.0, d)));
        let here = wave([-600.0, 3400.0 / 3.0, -4400.0 / 3.0, 1600.0]);
        let there = wave([0.0, 5600.0, 3700.0, 4300.0]);
        let places = [0.2, 0.5, 0.6].map(|t| CutPlace::Inside { on: (0, 1, 0), here, there, t });
        let ts = carry_cut((Point::new(-50.0, 0.0), Point::new(400.0, 0.0)), &places, 1.0).unwrap();
        assert!(ts[0] < 0.7 && (0.7..0.8).contains(&ts[1]) && ts[2] > 0.8, "{ts:?}");
        let y = |i: usize| point(&places[i], ts[i]).y;
        assert!((y(0) - y(1)).abs() < 1e-6 && (y(1) - y(2)).abs() < 1e-6, "{ts:?}");
    }

    /// Both places are on one curve, whose top is further right in the other drawing: each stays on its side of it.
    #[test]
    fn two_places_on_one_arch_stay_on_either_side_of_its_top() {
        let arch = |a: f64, b: f64| Piece::Cubic(CubicBez::new((0.0, 0.0), (0.0, a), (300.0, b), (300.0, 0.0)));
        let place = |t| CutPlace::Inside { on: (0, 3, 0), here: arch(400.0, 400.0), there: arch(100.0, 600.0), t };
        let places = [place(0.4), place(0.6)];
        let y = places[0].here().y;
        let ts = carry_cut((Point::new(-50.0, y), Point::new(400.0, y)), &places, 1.0).unwrap();
        assert!(ts[0] < 0.6 && ts[1] > 0.6, "{ts:?}");
        assert!((point(&places[0], ts[0]).y - point(&places[1], ts[1]).y).abs() < 1e-6);
        // A drawing without a top has one place only.
        let rising = Piece::Cubic(CubicBez::new((0.0, 0.0), (0.0, 100.0), (300.0, 200.0), (300.0, 300.0)));
        let gone = places.map(|place| match place {
            CutPlace::Inside { on, here, t, .. } => CutPlace::Inside { on, here, there: rising, t },
            other => other,
        });
        assert_eq!(carry_cut((Point::new(-50.0, y), Point::new(400.0, y)), &gone, 1.0), Err(CutAxis::Level));
    }
}
