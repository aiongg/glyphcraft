//! Part of `cmd::path`: what more than one area uses of it.

use glyphcraft_geom::Shape as _;
use glyphcraft_model::curve_type::quadratic_curves;
use glyphcraft_model::{NodeKind, Path, Shape};

use super::*;
use crate::params::kind;

/// How far a quadratic spline may lie from the cubic it replaces, in font units (as the node commands fit).
const QUADRATIC_TOLERANCE: f64 = 1.0;

/// `path` as a new shape of a layer whose side holds `shapes`: its cubic curves become quadratic
/// splines when the layer draws quadratic (as its own curves say, else `font_quadratic`) or
/// `curve` asks for it. Other nodes stay as given.
pub fn follow_curve_type(shapes: &[Shape], font_quadratic: bool, curve: Option<bool>, path: Path, step: f64) -> Path {
    let quadratic = curve.unwrap_or_else(|| quadratic_curves(shapes).unwrap_or(font_quadratic));
    if !quadratic || !path.nodes.iter().any(|n| n.kind == NodeKind::Curve) {
        return path;
    }
    let mut one = [Shape::Path(path)];
    super::pathops::convert_shapes(&mut one, true, QUADRATIC_TOLERANCE, step, false);
    let [Shape::Path(path)] = one else { return Path::new(true, Vec::new()) };
    path
}
