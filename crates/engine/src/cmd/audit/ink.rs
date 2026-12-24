//! Whether two drawings show the same: what is black in one and white in the other. It asks how thick a difference is,
//! not how large: an edge moved by half a unit along its whole length is none, a small hole that is gone is one.

use glyphcraft_geom::{BezPath, PathEl, Point, flatten};

/// How far the straight pieces may lie from the curves, in units.
const FLATNESS: f64 = 0.25;
/// Most straight pieces of a drawing; one with more is not compared.
const MAX_EDGES: usize = 200_000;
/// Most lines the comparison follows across the drawings.
const MAX_LINES: usize = 512;

/// The drawing of a layer in straight pieces, filled with the nonzero rule.
pub(super) struct Ink {
    edges: Vec<[Point; 2]>,
    /// The heights at which segments end: every contour that covers anything has two of them.
    heights: Vec<f64>,
}

#[derive(Clone, Copy)]
enum Line {
    /// All points of one height.
    Level,
    /// All points at one place from left to right.
    Upright,
}

type Span = [f64; 2];

impl Ink {
    /// `None` when the outline can't be measured. What is not closed covers nothing.
    pub(super) fn of(outline: &[BezPath]) -> Option<Ink> {
        let mut ink = Ink { edges: Vec::new(), heights: Vec::new() };
        for path in outline {
            ink.heights.extend(path.elements().iter().filter_map(PathEl::end_point).map(|p| p.y));
            let (mut start, mut last) = (Point::ZERO, Point::ZERO);
            // The pieces of a contour count once it closes.
            let mut open: Vec<[Point; 2]> = Vec::new();
            flatten(path, FLATNESS, |el| match el {
                PathEl::MoveTo(p) => {
                    open.clear();
                    (start, last) = (p, p);
                }
                PathEl::LineTo(p) => {
                    open.push([last, p]);
                    last = p;
                }
                PathEl::ClosePath => {
                    open.push([last, start]);
                    last = start;
                    ink.edges.append(&mut open);
                }
                PathEl::QuadTo(..) | PathEl::CurveTo(..) => {}
            });
            if ink.edges.len() > MAX_EDGES {
                return None;
            }
        }
        let finite = ink.edges.iter().flatten().all(|p| p.is_finite()) && ink.heights.iter().all(|y| y.is_finite());
        finite.then_some(ink)
    }

    /// The black stretches along the line at `at`.
    fn spans(&self, line: Line, at: f64) -> Vec<Span> {
        let mut hits: Vec<(f64, i32)> = Vec::new();
        for [a, b] in &self.edges {
            let ((from, low), (to, high)) = match line {
                Line::Level => ((a.x, a.y), (b.x, b.y)),
                Line::Upright => ((a.y, a.x), (b.y, b.x)),
            };
            let turn = match (low <= at, high <= at) {
                (true, false) => 1,
                (false, true) => -1,
                _ => continue,
            };
            hits.push((from + (at - low) / (high - low) * (to - from), turn));
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut out, mut winding, mut from) = (Vec::new(), 0i32, 0.0);
        for (at, turn) in hits {
            let was = winding;
            winding = winding.saturating_add(turn);
            if was == 0 {
                from = at;
            } else if winding == 0 && at > from {
                out.push([from, at]);
            }
        }
        out
    }

    /// Does anything wider and higher than `least` units show in one drawing and not in the other? What moves by less,
    /// as an edge does when its points are rounded, is no difference.
    pub(super) fn differs(&self, other: &Ink, least: f64) -> bool {
        let mut heights: Vec<f64> = self.heights.iter().chain(&other.heights).copied().collect();
        heights.sort_by(f64::total_cmp);
        heights.dedup();
        let lines: Vec<f64> = heights.windows(2).filter_map(|w| Some((w.first()? + w.get(1)?) / 2.0)).collect();
        let step = lines.len().div_ceil(MAX_LINES).max(1);
        lines.into_iter().step_by(step).any(|y| {
            let wide = differing(&self.spans(Line::Level, y), &other.spans(Line::Level, y));
            wide.into_iter().filter(|[from, to]| to - from > least).any(|[from, to]| {
                [0.25, 0.5, 0.75].iter().any(|part| {
                    let x = from + (to - from) * part;
                    let high = differing(&self.spans(Line::Upright, x), &other.spans(Line::Upright, x));
                    high.iter().any(|[low, top]| *low <= y && y <= *top && top - low > least)
                })
            })
        })
    }
}

/// The stretches that only one of two lists covers. Each list is in order and its stretches don't touch.
fn differing(a: &[Span], b: &[Span]) -> Vec<Span> {
    let mut ends: Vec<f64> = a.iter().chain(b).flatten().copied().collect();
    ends.sort_by(f64::total_cmp);
    // Each end switches between "the same in both" and "only in one".
    ends.chunks_exact(2).filter_map(|pair| Some([*pair.first()?, *pair.get(1)?])).filter(|[from, to]| to > from).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use glyphcraft_geom::{Rect, Shape};

    use super::*;

    const LEAST: f64 = 2.0;

    fn ink(paths: &[BezPath]) -> Ink {
        Ink::of(paths).unwrap()
    }

    fn disc(r: f64) -> BezPath {
        let (c, k) = (300.0, r * 0.5523);
        let mut path = BezPath::new();
        path.move_to((c + r, c));
        path.curve_to((c + r, c + k), (c + k, c + r), (c, c + r));
        path.curve_to((c - k, c + r), (c - r, c + k), (c - r, c));
        path.curve_to((c - r, c - k), (c - k, c - r), (c, c - r));
        path.curve_to((c + k, c - r), (c + r, c - k), (c + r, c));
        path.close_path();
        path
    }

    fn square(at: f64, size: f64) -> BezPath {
        Rect::new(at, at, at + size, at + size).to_path(0.1)
    }

    #[test]
    fn what_shows_is_compared_and_not_how_it_is_drawn() {
        let hole = |r: f64| disc(r).reverse_subpaths();
        let ring = ink(&[disc(200.0), hole(120.0)]);
        // The hole filled; a small shape gone; a hole that is somewhere else.
        assert!(ring.differs(&ink(&[disc(200.0), disc(120.0)]), LEAST));
        assert!(ring.differs(&ink(&[disc(200.0)]), LEAST));
        assert!(ink(&[square(0.0, 500.0), square(600.0, 6.0)]).differs(&ink(&[square(0.0, 500.0)]), LEAST));
        assert!(ink(&[square(0.0, 100.0)]).differs(&ink(&[]), LEAST));
        // The same drawing in another order, from another direction, with one shape twice, or moved by a rounding.
        assert!(!ring.differs(&ink(&[hole(120.0), disc(200.0)]), LEAST));
        assert!(!ring.differs(&ink(&[hole(200.0), disc(120.0)]), LEAST));
        assert!(!ink(&[square(0.0, 100.0), square(0.0, 100.0)]).differs(&ink(&[square(0.0, 100.0)]), LEAST));
        assert!(!ring.differs(&ink(&[disc(200.5), hole(119.5)]), LEAST));
        let slanted = BezPath::from_svg("M0 0 L500 1 L500 100 L0 100 Z").unwrap();
        assert!(!ink(&[slanted]).differs(&ink(&[Rect::new(0.0, 0.0, 500.0, 100.0).to_path(0.1)]), LEAST));
    }

    #[test]
    fn an_open_line_covers_nothing() {
        let open = BezPath::from_svg("M0 0 L500 0 L500 500").unwrap();
        assert!(!ink(&[open]).differs(&ink(&[]), LEAST));
    }
}
