//! Part of `cmd::layer_display`: what more than one area uses of it.

use glyphcraft_geom::BezPath;
use glyphcraft_model::attach::fit_layer;
use glyphcraft_model::{Font, Layer, Master, Shape, metric};

use super::stroke::drawn_shapes;

/// Most outline elements kept for one background or other layer.
const MAX_ELEMENTS: usize = 200_000;

pub fn concat(parts: Vec<BezPath>) -> BezPath {
    parts.into_iter().fold(BezPath::new(), |mut all, p| {
        all.extend(p.elements().iter().copied());
        all
    })
}

/// What the canvas fills for the foreground of `layer`: serifs, stroke ends, segments and brushes fitted, strokes expanded,
/// masks applied, components resolved. When the composite cannot be built, the shapes with components resolved.
pub fn canvas_outline(font: &Font, layer: &Layer) -> BezPath {
    let fitted = if layer.info.hints.is_empty() { None } else { fit_layer(font, layer).ok().flatten() };
    let shapes = fitted.as_ref().map_or(&layer.shapes, |fit| &fit.shapes);
    drawn_shapes(font, shapes, &layer.master).map(concat).unwrap_or_else(|_| resolved(font, shapes, &layer.master))
}

/// The outline of `shapes` on `master`, components resolved. Shapes that cannot be resolved (a missing component
/// glyph, a cycle, bad coordinates) are left out.
pub fn resolved(font: &Font, shapes: &[Shape], master: &str) -> BezPath {
    let mut out = BezPath::new();
    for shape in shapes {
        let part = match shape {
            Shape::Path(p) => p.to_bez().ok(),
            Shape::Component(c) => font.component_outline(c, master).ok(),
            _ => None,
        };
        let Some(part) = part else { continue };
        if out.elements().len().saturating_add(part.elements().len()) > MAX_ELEMENTS {
            break;
        }
        out.extend(part);
    }
    out
}

/// Descender and ascender of a master, in font units.
pub fn vertical_span(font: &Font, master: &Master) -> (f64, f64) {
    let upm = f64::from(font.units_per_em);
    let ascender = font.metric_pos(master, metric::ASCENDER, upm * 0.8);
    let descender = font.metric_pos(master, metric::DESCENDER, -upm * 0.2);
    if ascender > descender { (descender, ascender) } else { (-upm * 0.2, upm * 0.8) }
}
