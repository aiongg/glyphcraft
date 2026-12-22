//! Variable TrueType outlines: one glyph's sources made point-compatible and quadratic (M9.5).
//!
//! Rows: `compile.cu2quAcrossMasters`, `intermediateLayer.sparseInExport`.
//!
//! Contract: every cubic segment is converted in all sources of the glyph at once
//! (`glyphcraft_geom::cu2qu_multi`), so each source gets the same points; `glyf` is then written
//! from the origin's outlines by the static writer. The curve modes that keep cubic curves keep
//! a segment cubic in every source or in none. Sources that are not point-compatible after
//! conversion are refused.

use glyphcraft_geom::cu2qu_multi::curves_to_quadratic;
use glyphcraft_geom::{BezPath, CubicBez, PathEl, Point};

use crate::CompileError;
use crate::outline::CurveMode;

/// `sources` (one list of contours per source, the same structure in each) with every cubic
/// segment replaced by the same number of quadratic segments in each source, within `tolerance`
/// font units. [`CurveMode::Mixed`] replaces only the segments that one quadratic curve fits in
/// every source, and the other modes none.
pub fn converted_sources(glyph: &str, sources: &[Vec<BezPath>], tolerance: f64, curves: CurveMode) -> Result<Vec<Vec<BezPath>>, CompileError> {
    let bad = |message: String| CompileError::Glyph { glyph: glyph.to_string(), message };
    let contours = sources.first().map_or(0, Vec::len);
    if sources.iter().any(|s| s.len() != contours) {
        return Err(bad("its sources do not have the same number of contours".into()));
    }
    let mut out: Vec<Vec<BezPath>> = vec![Vec::with_capacity(contours); sources.len()];
    for c in 0..contours {
        let paths: Vec<&BezPath> = sources.iter().filter_map(|s| s.get(c)).collect();
        let len = paths.first().map_or(0, |p| p.elements().len());
        if paths.iter().any(|p| p.elements().len() != len) {
            return Err(bad(format!("contour {c} does not have the same segments in every source")));
        }
        let mut built: Vec<BezPath> = vec![BezPath::new(); paths.len()];
        let mut last: Vec<Point> = vec![Point::ZERO; paths.len()];
        let mut start: Vec<Point> = vec![Point::ZERO; paths.len()];
        for e in 0..len {
            let els: Vec<PathEl> = paths.iter().filter_map(|p| p.elements().get(e).copied()).collect();
            let same_kind = els.windows(2).all(|w| {
                matches!(
                    (w.first(), w.get(1)),
                    (Some(PathEl::MoveTo(_)), Some(PathEl::MoveTo(_)))
                        | (Some(PathEl::LineTo(_)), Some(PathEl::LineTo(_)))
                        | (Some(PathEl::QuadTo(..)), Some(PathEl::QuadTo(..)))
                        | (Some(PathEl::CurveTo(..)), Some(PathEl::CurveTo(..)))
                        | (Some(PathEl::ClosePath), Some(PathEl::ClosePath))
                )
            });
            if !same_kind {
                return Err(bad(format!("contour {c} has a curve in one source where another has a line")));
            }
            if let Some(PathEl::CurveTo(..)) = els.first()
                && matches!(curves, CurveMode::Cu2Qu | CurveMode::Mixed)
            {
                let cubics: Vec<CubicBez> = els
                    .iter()
                    .zip(&last)
                    .filter_map(|(el, &p0)| match *el {
                        PathEl::CurveTo(a, b, p) => Some(CubicBez::new(p0, a, b, p)),
                        _ => None,
                    })
                    .collect();
                let quads = curves_to_quadratic(&cubics, tolerance);
                if curves == CurveMode::Mixed && !quads.as_ref().is_some_and(|q| q.iter().all(|spline| spline.len() == 1)) {
                    for ((path, el), (l, cubic)) in built.iter_mut().zip(&els).zip(last.iter_mut().zip(&cubics)) {
                        path.push(*el);
                        *l = cubic.p3;
                    }
                    continue;
                }
                let quads = quads.ok_or_else(|| bad(format!("a curve of contour {c} cannot be made quadratic in every source at once")))?;
                for ((path, spline), (l, cubic)) in built.iter_mut().zip(quads).zip(last.iter_mut().zip(&cubics)) {
                    spline.iter().for_each(|q| path.quad_to(q.p1, q.p2));
                    *l = cubic.p3;
                }
                continue;
            }
            for ((path, el), (l, s)) in built.iter_mut().zip(&els).zip(last.iter_mut().zip(start.iter_mut())) {
                path.push(*el);
                match *el {
                    PathEl::MoveTo(p) => (*l, *s) = (p, p),
                    PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => *l = p,
                    PathEl::ClosePath => *l = *s,
                }
            }
        }
        for (slot, path) in out.iter_mut().zip(built) {
            slot.push(path);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    fn bowl(size: f64) -> BezPath {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.curve_to((0.0, size * 0.55), (size * 0.45, size), (size, size));
        p.line_to((size, 0.0));
        p.close_path();
        p
    }

    #[test]
    fn every_source_gets_the_same_points() {
        let out = converted_sources("o", &[vec![bowl(100.0)], vec![bowl(1000.0)]], 1.0, CurveMode::Cu2Qu).unwrap();
        let kinds = |p: &BezPath| p.elements().iter().map(std::mem::discriminant).collect::<Vec<_>>();
        assert_eq!(kinds(&out[0][0]), kinds(&out[1][0]));
        assert!(out[1][0].elements().iter().filter(|e| matches!(e, PathEl::QuadTo(..))).count() > 1);
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((0.0, 100.0));
        line.line_to((100.0, 100.0));
        line.close_path();
        assert!(converted_sources("o", &[vec![bowl(100.0)], vec![line]], 1.0, CurveMode::Cu2Qu).is_err());
    }

    /// A curve that one quadratic fits in the small source only stays cubic in both.
    #[test]
    fn mixed_keeps_a_curve_cubic_in_every_source_or_in_none() {
        let is_cubic = |p: &BezPath| p.elements().iter().any(|e| matches!(e, PathEl::CurveTo(..)));
        let mixed = |sizes: [f64; 2]| {
            let out = converted_sources("o", &[vec![bowl(sizes[0])], vec![bowl(sizes[1])]], 1.0, CurveMode::Mixed).unwrap();
            [is_cubic(&out[0][0]), is_cubic(&out[1][0])]
        };
        assert_eq!(mixed([4.0, 5.0]), [false, false]);
        assert_eq!(mixed([4.0, 1000.0]), [true, true]);
        let kept = converted_sources("o", &[vec![bowl(4.0)], vec![bowl(5.0)]], 1.0, CurveMode::KeepCubic).unwrap();
        assert!(is_cubic(&kept[0][0]) && is_cubic(&kept[1][0]));
    }
}
