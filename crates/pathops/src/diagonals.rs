//! Straight diagonal strokes keep their thickness when an outline is slanted or made narrower or wider.
//!
//! Such a change leaves the horizontal width of an upright stem where it was asked to be, but a stroke that runs
//! diagonally comes out thinner or thicker across. Two straight segments that face each other through the ink, no
//! further apart than they are long, are the two edges of a stroke. Each pair is moved apart or together by half the
//! difference, and the nodes go to where the edges then meet their neighbors.

use glyphcraft_geom::{BezPath, Point, Shape as _, Vec2};

use crate::contour::{Contour, round_to_grid};

/// A segment this close to level or upright, in degrees, is no diagonal.
const UPRIGHT_DEGREES: f64 = 8.0;
/// The two edges of a stroke lean at most this far from each other, in degrees.
const TAPER_DEGREES: f64 = 15.0;
/// A corner goes at most this many times as far as its edges do; a sharper one moves with its edge instead.
const MITER_LIMIT: f64 = 6.0;
/// Above this many straight segments the outline is left alone: every segment is held against every other.
const MAX_LINES: usize = 2_000;

/// A straight segment from node `from` to node `to` of contour `contour`.
#[derive(Clone, Copy)]
struct Line {
    contour: usize,
    from: usize,
    to: usize,
}

impl Line {
    fn ends(&self, contours: &[Contour]) -> Option<(Point, Point)> {
        let nodes = &contours.get(self.contour)?.nodes;
        Some((nodes.get(self.from)?.point, nodes.get(self.to)?.point))
    }

    /// Its direction, of length 1, and its length.
    fn direction(&self, contours: &[Contour]) -> Option<(Vec2, f64)> {
        let (a, b) = self.ends(contours)?;
        let length = (b - a).hypot();
        (length.is_finite() && length > 1e-6).then(|| ((b - a) / length, length))
    }
}

fn lines(contours: &[Contour]) -> Vec<Line> {
    let mut out = Vec::new();
    for (contour, c) in contours.iter().enumerate() {
        let count = c.nodes.len();
        for to in 0..count {
            let Some(from) = to.checked_sub(1).or_else(|| c.closed.then(|| count.saturating_sub(1))) else { continue };
            if from != to && c.nodes.get(from).is_some_and(|n| n.on_curve()) && c.nodes.get(to).is_some_and(|n| n.on_curve()) {
                out.push(Line { contour, from, to });
            }
        }
    }
    out
}

/// How far along `direction` from `origin` the line through `a` and `b` is met.
fn meet(origin: Point, direction: Vec2, a: Point, b: Point) -> Option<f64> {
    let across = direction.cross(b - a);
    (across.abs() > 1e-9).then(|| (a - origin).cross(b - a) / across)
}

/// The pairs of edges, each with the side (1 or -1) of the first one that the second lies on, the same for both.
fn strokes(contours: &[Contour], lines: &[Line]) -> Vec<(usize, usize, f64)> {
    let mut ink = BezPath::new();
    for path in contours.iter().filter(|c| c.closed).filter_map(|c| c.to_bez().ok()) {
        ink.extend(path);
    }
    let upright = UPRIGHT_DEGREES.to_radians().sin();
    let taper = TAPER_DEGREES.to_radians().cos();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let (Some((a, b)), Some((along, length))) = (line.ends(contours), line.direction(contours)) else { continue };
        if along.x.abs() < upright || along.y.abs() < upright {
            continue;
        }
        let middle = a.midpoint(b);
        let left = Vec2::new(-along.y, along.x);
        let side = match (ink.winding(middle + left * 0.5) != 0, ink.winding(middle - left * 0.5) != 0) {
            (true, false) => 1.0,
            (false, true) => -1.0,
            _ => continue,
        };
        let inwards = left * side;
        // The nearest straight segment that the ray through the ink leaves it by.
        let facing = lines
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .filter_map(|(j, other)| {
                let ((c, d), (run, reach)) = (other.ends(contours)?, other.direction(contours)?);
                let distance = meet(middle, inwards, c, d).filter(|t| *t > 0.5)?;
                let hit = middle + inwards * distance;
                let at = (hit - c).dot(run);
                (at >= -0.5 && at <= reach + 0.5).then_some((j, distance, run, reach))
            })
            .min_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((j, distance, run, reach)) = facing
            && run.dot(along) < -taper
            && distance <= length.max(reach)
            && ink.winding(middle + inwards * (distance * 0.5)) != 0
        {
            out.push((i, j, side));
        }
    }
    out
}

/// The distance across a stroke from the middle of edge `first` to the line of edge `second`, on `side`.
fn thickness(contours: &[Contour], first: &Line, second: &Line, side: f64) -> Option<f64> {
    let (a, b) = first.ends(contours)?;
    let (c, d) = second.ends(contours)?;
    let (along, _) = first.direction(contours)?;
    meet(a.midpoint(b), Vec2::new(-along.y, along.x) * side, c, d).filter(|t| *t > 0.0)
}

/// Gives the straight diagonal strokes of `after` the thickness they have in `before`, the same outline before it was
/// slanted, narrowed or widened (not mirrored), and rounds the nodes that move to multiples of `grid`. Both hold the
/// same contours with the same nodes in the same order; otherwise nothing changes.
pub fn keep_diagonals(before: &[Contour], after: &mut [Contour], grid: f64) {
    let alike = before.len() == after.len()
        && before.iter().zip(after.iter()).all(|(a, b)| {
            a.closed == b.closed && a.nodes.len() == b.nodes.len() && a.nodes.iter().zip(&b.nodes).all(|(x, y)| x.on_curve() == y.on_curve())
        });
    let lines = lines(before);
    if !alike || lines.len() > MAX_LINES {
        return;
    }
    // How each edge moves across: the first pair it belongs to says.
    let mut moves: Vec<Option<Vec2>> = vec![None; lines.len()];
    for (i, j, side) in strokes(before, &lines) {
        let (Some(first), Some(second)) = (lines.get(i), lines.get(j)) else { continue };
        let (Some(was), Some(is)) = (thickness(before, first, second, side), thickness(after, first, second, side)) else { continue };
        let half = (was - is) / 2.0;
        if !half.is_finite() || half.abs() < 0.25 {
            continue;
        }
        for (edge, line) in [(i, first), (j, second)] {
            let Some((along, _)) = line.direction(after) else { continue };
            if let Some(slot) = moves.get_mut(edge).filter(|slot| slot.is_none()) {
                *slot = Some(Vec2::new(-along.y, along.x) * (-side * half));
            }
        }
    }
    let old: Vec<Contour> = after.to_vec();
    for (contour, c) in old.iter().enumerate() {
        let count = c.nodes.len();
        for (node, n) in c.nodes.iter().enumerate().filter(|(_, n)| n.on_curve()) {
            let find = |end: fn(&Line) -> usize| lines.iter().position(|l| l.contour == contour && end(l) == node);
            let (into, out) = (find(|l| l.to), find(|l| l.from));
            let shift = |edge: Option<usize>| edge.and_then(|e| moves.get(e).copied().flatten());
            let (first, second) = (shift(into), shift(out));
            let Some(plain) = first.or(second) else { continue };
            let corner = into.zip(out).and_then(|(p, q)| {
                let (along_in, _) = lines.get(p)?.direction(&old)?;
                let (along_out, _) = lines.get(q)?.direction(&old)?;
                let a = n.point + first.unwrap_or_default();
                let b = n.point + second.unwrap_or_default();
                let t = meet(a, along_in, b, b + along_out)?;
                let at = a + along_in * t;
                let far = first.unwrap_or_default().hypot().max(second.unwrap_or_default().hypot()) * MITER_LIMIT;
                ((at - n.point).hypot() <= far).then_some(at)
            });
            let place = corner.unwrap_or(n.point + plain);
            if !place.is_finite() {
                continue;
            }
            let place = round_to_grid(place, grid);
            let delta = place - n.point;
            let Some(target) = after.get_mut(contour) else { continue };
            if let Some(moved) = target.nodes.get_mut(node) {
                moved.point = place;
            }
            // The handles beside the node go with it.
            let back = node.checked_sub(1).or_else(|| c.closed.then(|| count.saturating_sub(1)));
            let ahead = Some(node.saturating_add(1)).filter(|k| *k < count).or_else(|| c.closed.then_some(0));
            for k in [back, ahead].into_iter().flatten() {
                if let Some(handle) = target.nodes.get_mut(k).filter(|h| !h.on_curve()) {
                    handle.point = round_to_grid(handle.point + delta, grid);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use glyphcraft_geom::Affine;

    use super::*;
    use crate::contour::contours_from_bez;

    /// The distance from `p` to the line through `a` and `b`.
    fn off(p: Point, a: Point, b: Point) -> f64 {
        ((b - a).cross(p - a) / (b - a).hypot()).abs()
    }

    #[test]
    fn a_narrowed_v_keeps_the_thickness_of_its_arms() {
        // Flat ends on top and at the bottom; the arms widen downwards, so they are measured half way up.
        let upright = contours_from_bez(&BezPath::from_svg("M0,700 L200,0 L400,0 L600,700 L500,700 L300,100 L100,700 Z").unwrap());
        let mut narrow = upright.clone();
        for n in narrow.iter_mut().flat_map(|c| &mut c.nodes) {
            n.point = Affine::scale_non_uniform(0.6, 1.0) * n.point;
        }
        let thick = |c: &[Contour]| {
            let p = |k: usize| c[0].nodes[k].point;
            (off(p(0).midpoint(p(1)), p(5), p(6)), off(p(2).midpoint(p(3)), p(4), p(5)))
        };
        let was = thick(&upright);
        assert!(was.0 - thick(&narrow).0 > 20.0, "scaling alone makes the arms thinner");
        keep_diagonals(&upright, &mut narrow, 1.0);
        let is = thick(&narrow);
        assert!((is.0 - was.0).abs() < 3.0 && (is.1 - was.1).abs() < 3.0, "{was:?} {is:?}");
        // The flat ends stay level.
        let y: Vec<f64> = narrow[0].nodes.iter().map(|n| n.point.y).collect();
        assert_eq!((y[0], y[1], y[2], y[3], y[4], y[6]), (700.0, 0.0, 0.0, 700.0, 700.0, 700.0));
    }

    #[test]
    fn upright_stems_and_solid_wedges_stay() {
        for path in ["M0,0 L100,0 L100,700 L0,700 Z", "M0,0 L600,0 L300,200 Z"] {
            let before = contours_from_bez(&BezPath::from_svg(path).unwrap());
            let mut after = before.clone();
            for n in after.iter_mut().flat_map(|c| &mut c.nodes) {
                n.point.x *= 0.5;
            }
            let scaled = after.clone();
            keep_diagonals(&before, &mut after, 1.0);
            assert_eq!(after, scaled, "{path}");
        }
    }
}
