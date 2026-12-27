//! Part of `cmd::drawn_shape`: what more than one area uses of it.

use std::collections::HashMap;

use glyphcraft_geom::{Line, Piece, Point, Rect, Vec2};
use glyphcraft_model::{Path, Shape};

use super::shape_places::spend;

/// Points looked at on each piece of a curve to tell two outlines apart.
const SAMPLES: usize = 24;
/// What the nearest place on a piece takes to find, in work units.
const NEAREST_WORK: usize = 100;

// ── Two drawings compared ───────────────────────────────────────────────────────────────────────

pub fn controls(piece: &Piece) -> Vec<Point> {
    match piece {
        Piece::Line(l) => vec![l.p0, l.p1],
        Piece::Quad(q) => vec![q.p0, q.p1, q.p2],
        Piece::Cubic(c) => vec![c.p0, c.p1, c.p2, c.p3],
    }
}

fn has_length(piece: &Piece) -> bool {
    controls(piece).windows(2).any(|w| w.first() != w.last())
}

/// What the paths of two layers draw, side by side.
pub struct Compared {
    a: Vec<Piece>,
    b: Vec<Piece>,
    /// The pieces that only the one has. Those that both have are not looked at one by one.
    only_a: Vec<Piece>,
    only_b: Vec<Piece>,
}

impl Compared {
    /// `None` when `work` is spent, which is then 0, here and in the other functions.
    pub fn of(a: &[Shape], b: &[Shape], work: &mut usize) -> Option<Compared> {
        let pieces = |shapes: &[Shape]| -> Vec<Piece> {
            let paths = shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None });
            paths.flat_map(|p| p.segments()).flat_map(|s| s.pieces).collect()
        };
        Compared::between(pieces(a), pieces(b), work)
    }

    /// Two drawings by their pieces, in whatever order. Pieces without a length count for nothing.
    pub fn between(mut a: Vec<Piece>, mut b: Vec<Piece>, work: &mut usize) -> Option<Compared> {
        a.retain(has_length);
        b.retain(has_length);
        spend(work, a.len().saturating_add(b.len())).then_some(())?;
        let key = |piece: &Piece| -> Vec<(u64, u64)> { controls(piece).iter().map(|p| ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits())).collect() };
        let mut count: HashMap<Vec<(u64, u64)>, usize> = HashMap::new();
        for piece in &b {
            *count.entry(key(piece)).or_default() += 1;
        }
        let mut only_a = Vec::new();
        for piece in &a {
            match count.get_mut(&key(piece)) {
                Some(n) if *n > 0 => *n -= 1,
                _ => only_a.push(*piece),
            }
        }
        let mut only_b = Vec::new();
        for piece in &b {
            if let Some(n) = count.get_mut(&key(piece)).filter(|n| **n > 0) {
                *n -= 1;
                only_b.push(*piece);
            }
        }
        Some(Compared { a, b, only_a, only_b })
    }

    /// How far apart the two are at most: the largest distance from a point of the one to the other. `None` also when a point is
    /// not a number.
    pub fn off(&self, work: &mut usize) -> Option<f64> {
        let every = |_: &Piece| true;
        Some(farthest(&self.only_a, &self.b, every, work)?.max(farthest(&self.only_b, &self.a, every, work)?))
    }

    /// Whether each curve of the one lies within `limit` of curves of its own kind on the other: a quadratic one that comes out
    /// cubic or as lines can keep its place and still is another outline.
    pub fn same_curves(&self, limit: f64, work: &mut usize) -> Option<bool> {
        let kinds: [fn(&Piece) -> bool; 2] = [|p| matches!(p, Piece::Quad(_)), |p| matches!(p, Piece::Cubic(_))];
        for (from, to) in [(&self.only_a, &self.b), (&self.only_b, &self.a)] {
            for kind in kinds {
                if farthest(from, to, kind, work)? > limit {
                    return Some(false);
                }
            }
        }
        Some(true)
    }
}

/// The largest distance from a point of the pieces `from` to the nearest of `to`, by those that `takes` picks: 0 where `from` has
/// none, and without end where only `to` has none. Pieces without a length count for nothing.
pub fn farthest(from: &[Piece], to: &[Piece], takes: impl Fn(&Piece) -> bool, work: &mut usize) -> Option<f64> {
    let takes = |p: &&Piece| has_length(p) && takes(p);
    let from: Vec<&Piece> = from.iter().filter(takes).collect();
    if from.is_empty() {
        return Some(0.0);
    }
    spend(work, to.len().saturating_add(1)).then_some(())?;
    let boxes: Vec<(Rect, &Piece)> = to.iter().filter(takes).map(|p| Some((p.bounds()?, p))).collect::<Option<_>>()?;
    let mut most = 0.0f64;
    for piece in from {
        for i in 0..=SAMPLES {
            let p = piece.eval(i as f64 / SAMPLES as f64);
            if !(p.x.is_finite() && p.y.is_finite()) || !spend(work, boxes.len().saturating_add(1)) {
                return None;
            }
            let mut least = f64::INFINITY;
            for (bounds, piece) in &boxes {
                let outside = Vec2::new((bounds.x0 - p.x).max(p.x - bounds.x1).max(0.0), (bounds.y0 - p.y).max(p.y - bounds.y1).max(0.0));
                if outside.hypot() < least {
                    spend(work, NEAREST_WORK).then_some(())?;
                    least = least.min(piece.nearest(p)?.0);
                }
            }
            most = most.max(least);
        }
    }
    Some(most)
}
