//! Part of `cmd::view_export`: what more than one area uses of it.

use base64::Engine as _;
use glyphcraft_geom::{BezPath, PathEl, Point, Shape as _};
use glyphcraft_model::Shape;
use glyphcraft_proof::Segment;

use super::*;
use crate::interp_cache::SessionInterpExt as _;
use crate::prelude::*;

/// `path` as the proof's writers take an outline.
pub fn segments(path: &BezPath) -> Vec<Segment> {
    let xy = |p: Point| [p.x, p.y];
    path.elements()
        .iter()
        .map(|el| match *el {
            PathEl::MoveTo(p) => Segment::Move(xy(p)),
            PathEl::LineTo(p) => Segment::Line(xy(p)),
            PathEl::QuadTo(c, p) => Segment::Quad(xy(c), xy(p)),
            PathEl::CurveTo(a, b, p) => Segment::Cubic(xy(a), xy(b), xy(p)),
            PathEl::ClosePath => Segment::Close,
        })
        .collect()
}
