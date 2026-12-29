//! Scaling that keeps the strokes ([`glyphcraft_medial`], a crate of its own so that the model can use it), on the
//! contours of this crate.

pub use glyphcraft_medial::{Kept, MAX_MEDIAL_NODES, Measured, SCALES, Scaling, Shares};

use crate::contour::{Contour, NodeKind};
use crate::{PathOpError, check};

/// The other drawing of the same letter, and the letter whose height and strokes set the vertical scale (a capital H)
/// in both drawings.
pub struct Second<'a> {
    pub drawing: &'a [Contour],
    pub height: Option<(&'a [Contour], &'a [Contour])>,
}

fn plain(contours: &[Contour]) -> Result<Vec<glyphcraft_medial::Contour>, PathOpError> {
    let node = |n: &crate::contour::Node| {
        check(n.point.x)?;
        check(n.point.y)?;
        let kind = match n.kind {
            NodeKind::Line => glyphcraft_medial::NodeKind::Line,
            NodeKind::Curve => glyphcraft_medial::NodeKind::Curve,
            NodeKind::QCurve => glyphcraft_medial::NodeKind::QCurve,
            NodeKind::OffCurve => glyphcraft_medial::NodeKind::OffCurve,
        };
        Ok(glyphcraft_medial::Node { point: n.point, kind })
    };
    contours
        .iter()
        .map(|c| Ok(glyphcraft_medial::Contour { closed: c.closed, nodes: c.nodes.iter().map(node).collect::<Result<_, PathOpError>>()? }))
        .collect()
}

fn error(e: glyphcraft_medial::Error) -> PathOpError {
    match e {
        glyphcraft_medial::Error::NotFinite => PathOpError::NotFinite,
        glyphcraft_medial::Error::OutOfRange(v) => PathOpError::OutOfRange(v),
        glyphcraft_medial::Error::TooManyNodes(n) => PathOpError::TooManyNodes(n),
        glyphcraft_medial::Error::Invalid(why) => PathOpError::Invalid(why),
    }
}

/// [`glyphcraft_medial::keep`].
pub fn keep(contours: &[Contour], scaling: &Scaling) -> Result<Kept, PathOpError> {
    glyphcraft_medial::keep(&plain(contours)?, scaling).map_err(error)
}

/// [`glyphcraft_medial::blend`].
pub fn blend(contours: &[Contour], second: &Second, scaling: &Scaling) -> Result<Kept, PathOpError> {
    let other = plain(second.drawing)?;
    let height = second.height.map(|(a, b)| Ok::<_, PathOpError>((plain(a)?, plain(b)?))).transpose()?;
    let second = glyphcraft_medial::Second { drawing: &other, height: height.as_ref().map(|(a, b)| (a.as_slice(), b.as_slice())) };
    glyphcraft_medial::blend(&plain(contours)?, &second, scaling).map_err(error)
}

/// [`glyphcraft_medial::measured`]; empty for a drawing that can't be measured.
pub fn measured(contours: &[Contour], em: f64, heights: &[f64]) -> Measured {
    plain(contours).map_or_else(|_| Measured::default(), |c| glyphcraft_medial::measured(&c, em, heights))
}

/// [`glyphcraft_medial::leaning`]; 0 for a drawing that can't be measured.
pub fn leaning(contours: &[Contour], slant: f64) -> f64 {
    plain(contours).map_or(0.0, |c| glyphcraft_medial::leaning(&c, slant))
}
