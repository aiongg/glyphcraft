//! Display aids as data: what the canvas draws in front of a layer's outline besides the outline itself. The
//! window's overlay and the `layer.displayAids` query both call [`layer_aids`], so a headless client gets what the
//! canvas shows.
//!
//! | Aid | Data |
//! |---|---|
//! | Tunni lines | per cubic segment, the line between its handle ends and the Tunni point (`view.showTunniLines`) |
//! | tension | each handle's length as a percentage of the distance to the Tunni point (`view.showCurveTension`) |
//! | curve length | the arc length of each curved segment, at its middle (`view.showCurveLength`) |
//! | indexes | numbers of contours, segments, nodes, components and anchors (`view.showIndexes`) |
//! | metrics beam | the sidebearings measured on a horizontal line (`view.showMetricsBeam`) |
//! | curvature comb | teeth along each curve, each as long as the curvature there times a scale, and the steps of curvature at smooth joins (`view.showCurvature`) |

use glyphcraft_geom::curvature::{comb_tooth, curvature, tangent};
use glyphcraft_geom::{BezPath, ParamCurveArclen, Piece, Point, Segment, segments};
use glyphcraft_model::{Layer, Shape};

use crate::drag_aids::tunni_point;

/// Most labels (tensions, lengths, indexes) one call returns; a pathological glyph stops there.
pub const MAX_LABELS: usize = 20_000;
/// Most comb teeth one call returns.
pub const MAX_COMB_TEETH: usize = 50_000;
/// Samples taken along each curved piece for the comb, ends included.
pub const COMB_SAMPLES: usize = 16;
/// Tooth length per unit of curvature when the caller gives no scale: a curve of radius 500 gets 20 font units.
pub const DEFAULT_COMB_SCALE: f64 = 10_000.0;
/// Accuracy of a curve length, in font units.
const LENGTH_ACCURACY: f64 = 1e-3;
/// Flattening accuracy for the beam, in font units.
const BEAM_TOLERANCE: f64 = 0.05;
/// A change of curvature below this is no step.
const STEP_EPS: f64 = 1e-9;
/// Two tangents closer than this (sine of the angle) are one direction.
const SMOOTH_SIN: f64 = 1e-3;

/// Which index numbers to list.
#[derive(Clone, Copy, Debug, Default)]
pub struct Indexes {
    pub contours: bool,
    pub segments: bool,
    pub points: bool,
    pub components: bool,
    pub anchors: bool,
}

/// Which aids to compute.
#[derive(Clone, Debug, Default)]
pub struct AidSet {
    pub tunni: bool,
    pub tension: bool,
    pub length: bool,
    pub indexes: Indexes,
    /// The curvature comb, with the tooth length per unit of curvature (`None`: [`DEFAULT_COMB_SCALE`]).
    pub comb: Option<Option<f64>>,
    /// The beam's height, when it is on.
    pub beam: Option<f64>,
}

/// What an index number numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexKind {
    Contour,
    Segment,
    Point,
    Component,
    Anchor,
}

impl IndexKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Contour => "contour",
            Self::Segment => "segment",
            Self::Point => "point",
            Self::Component => "component",
            Self::Anchor => "anchor",
        }
    }
}

/// One tooth of the comb: the point on the curve, the end of the tooth and the curvature there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tooth {
    pub segment: usize,
    pub on: Point,
    pub tip: Point,
    pub curvature: f64,
}

/// A jump of curvature where two segments join with the same tangent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// The segment that ends at the join.
    pub segment: usize,
    pub at: Point,
    pub before: f64,
    pub after: f64,
}

/// One display aid.
#[derive(Clone, Debug, PartialEq)]
pub enum Aid {
    /// The dashed line between the handle ends of a cubic and the point where the lines through its handles meet.
    Tunni { shape: usize, segment: usize, from: Point, to: Point, point: Option<Point> },
    /// A handle's length as a percentage of its distance to the Tunni point, beside the handle end `at`.
    Tension { shape: usize, segment: usize, at: Point, percent: f64 },
    /// The arc length of a curved segment, beside its middle.
    Length { shape: usize, segment: usize, at: Point, value: f64 },
    /// An index `text` beside `at`; `shape` is the shape the number belongs to (an anchor's own index otherwise).
    Index { kind: IndexKind, at: Point, text: String },
    /// The comb of one path.
    Comb { shape: usize, teeth: Vec<Tooth>, steps: Vec<Step> },
    /// The beam at height `y` with the sidebearings measured on it (`None` where the line misses the outline).
    Beam { y: f64, left: Option<f64>, right: Option<f64> },
}

/// The aids `set` asks for on `layer`. `component_centers` has one entry per component in shape order: where its
/// index sits (`None`: the component's origin); `outline` is the composite outline the beam measures.
pub fn layer_aids(layer: &Layer, component_centers: &[Option<Point>], outline: &BezPath, width: f64, set: &AidSet) -> Vec<Aid> {
    let mut out = Vec::new();
    let mut budget = MAX_LABELS;
    let mut teeth_budget = MAX_COMB_TEETH;
    let ix = set.indexes;
    let mut component = 0usize;
    for (s, shape) in layer.shapes.iter().enumerate() {
        match shape {
            Shape::Path(path) => {
                let points = path.node_points();
                // What is measured is the outline; the points are numbered where they are drawn.
                let segs = segments(&path.resolved().node_points(), path.closed);
                if ix.contours
                    && let Some(first) = points.first()
                {
                    label(&mut out, &mut budget, IndexKind::Contour, first.point, s.to_string());
                }
                for (k, seg) in segs.iter().enumerate() {
                    let cubic = match seg.pieces.as_slice() {
                        [Piece::Cubic(cb)] => Some(*cb),
                        _ => None,
                    };
                    if let Some(cb) = cubic.filter(|_| set.tunni) {
                        out.push(Aid::Tunni { shape: s, segment: k, from: cb.p1, to: cb.p2, point: tunni_point(cb) });
                    }
                    if let Some(cb) = cubic.filter(|_| set.tension)
                        && let Some((first, second)) = glyphcraft_pathops::tension::tension(cb)
                    {
                        for (at, percent) in [(cb.p1, first), (cb.p2, second)] {
                            if budget > 0 {
                                budget -= 1;
                                out.push(Aid::Tension { shape: s, segment: k, at, percent });
                            }
                        }
                    }
                    if set.length
                        && !seg.handles.is_empty()
                        && let Some(mid) = middle(seg)
                        && budget > 0
                    {
                        budget -= 1;
                        let value: f64 = seg.pieces.iter().map(piece_length).sum();
                        out.push(Aid::Length { shape: s, segment: k, at: mid, value });
                    }
                    if ix.segments
                        && let Some(mid) = middle(seg)
                    {
                        label(&mut out, &mut budget, IndexKind::Segment, mid, k.to_string());
                    }
                }
                if ix.points {
                    for (n, node) in points.iter().enumerate() {
                        label(&mut out, &mut budget, IndexKind::Point, node.point, n.to_string());
                    }
                }
                if let Some(scale) = set.comb {
                    out.push(comb(s, &segs, path.closed, scale.unwrap_or(DEFAULT_COMB_SCALE), &mut teeth_budget));
                }
            }
            Shape::Component(c) => {
                let center = component_centers.get(component).copied().flatten();
                component += 1;
                if ix.components {
                    label(&mut out, &mut budget, IndexKind::Component, center.unwrap_or_else(|| c.affine() * Point::ZERO), s.to_string());
                }
            }
            _ => {}
        }
    }
    if ix.anchors {
        for (i, anchor) in layer.anchors.iter().enumerate() {
            label(&mut out, &mut budget, IndexKind::Anchor, Point::new(anchor.x, anchor.y), i.to_string());
        }
    }
    if let Some(y) = set.beam {
        let (left, right) = sidebearings_at(outline, width, y).map_or((None, None), |(l, r)| (Some(l), Some(r)));
        out.push(Aid::Beam { y, left, right });
    }
    out
}

fn label(out: &mut Vec<Aid>, budget: &mut usize, kind: IndexKind, at: Point, text: String) {
    if *budget == 0 {
        return;
    }
    *budget -= 1;
    out.push(Aid::Index { kind, at, text });
}

/// The comb of one path: [`COMB_SAMPLES`] teeth along each curved piece (a line has none, its curvature being zero)
/// and the steps of curvature at joins whose tangents agree.
fn comb(shape: usize, segs: &[Segment], closed: bool, scale: f64, budget: &mut usize) -> Aid {
    let scale = if scale.is_finite() { scale } else { DEFAULT_COMB_SCALE };
    let mut teeth = Vec::new();
    let mut steps = Vec::new();
    for (k, seg) in segs.iter().enumerate() {
        for piece in seg.pieces.iter().filter(|p| !matches!(p, Piece::Line(_))) {
            for i in 0..=COMB_SAMPLES {
                if *budget == 0 {
                    break;
                }
                let t = i as f64 / COMB_SAMPLES as f64;
                if let (Some((on, tip)), Some(curvature)) = (comb_tooth(piece, t, scale), curvature(piece, t)) {
                    *budget -= 1;
                    teeth.push(Tooth { segment: k, on, tip, curvature });
                }
            }
        }
        let next = if k + 1 < segs.len() {
            segs.get(k + 1)
        } else if closed {
            segs.first()
        } else {
            None
        };
        if let (Some(last), Some(first)) = (seg.pieces.last(), next.and_then(|n| n.pieces.first()))
            && let (Some(a), Some(b)) = (tangent(last, 1.0), tangent(first, 0.0))
            && a.cross(b).abs() < SMOOTH_SIN
            && a.dot(b) > 0.0
            && let (Some(before), Some(after)) = (curvature(last, 1.0), curvature(first, 0.0))
            && (after - before).abs() > STEP_EPS
        {
            steps.push(Step { segment: k, at: last.eval(1.0), before, after });
        }
    }
    Aid::Comb { shape, teeth, steps }
}

fn piece_length(piece: &Piece) -> f64 {
    let length = match piece {
        Piece::Line(l) => l.arclen(LENGTH_ACCURACY),
        Piece::Quad(q) => q.arclen(LENGTH_ACCURACY),
        Piece::Cubic(cb) => cb.arclen(LENGTH_ACCURACY),
    };
    if length.is_finite() { length } else { 0.0 }
}

/// The point halfway through a segment's pieces.
pub fn middle(seg: &Segment) -> Option<Point> {
    let count = seg.pieces.len();
    let piece = seg.pieces.get(count / 2)?;
    Some(piece.eval(if count % 2 == 1 { 0.5 } else { 0.0 }))
}

/// The left and right sidebearings of `outline` measured at height `y`: from 0 to the first crossing, and from the
/// last crossing to `width`. `None` where the line misses the outline.
pub fn sidebearings_at(outline: &BezPath, width: f64, y: f64) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut last: Option<Point> = None;
    let mut first: Option<Point> = None;
    let mut cross = |a: Point, b: Point| {
        if (a.y - y) * (b.y - y) > 0.0 || a.y == b.y {
            return;
        }
        let x = a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x);
        if x.is_finite() {
            lo = lo.min(x);
            hi = hi.max(x);
        }
    };
    let mut count = 0usize;
    glyphcraft_geom::flatten(outline, BEAM_TOLERANCE, |el| {
        count += 1;
        if count > MAX_BEAM_ELEMENTS {
            return;
        }
        match el {
            glyphcraft_geom::PathEl::MoveTo(p) => {
                first = Some(p);
                last = Some(p);
            }
            glyphcraft_geom::PathEl::LineTo(p) => {
                if let Some(a) = last {
                    cross(a, p);
                }
                last = Some(p);
            }
            glyphcraft_geom::PathEl::ClosePath => {
                if let (Some(a), Some(b)) = (last, first) {
                    cross(a, b);
                }
                last = first;
            }
            _ => {}
        }
    });
    (lo <= hi).then_some((lo, width - hi))
}

/// Most flattened elements the beam looks at.
const MAX_BEAM_ELEMENTS: usize = 200_000;

#[cfg(test)]
#[path = "aids_tests.rs"]
mod tests;
