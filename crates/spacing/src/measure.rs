//! Sidebearings from a layer's outline, components resolved.
//!
//! LSB = x-min; RSB = width − x-max. Vertically the advance box runs from the top, the master's
//! ascender less the layer's vertical origin (the model measures it down from the ascender), down
//! by the vertical width (the ascender to the descender when the layer has none): TSB = top −
//! y-max; BSB = y-min − bottom.
//!
//! In a master with an italic angle the left and right sidebearings are measured along lines at
//! that angle, through the point at half the x-height: the outline is slanted back around that
//! height before its bounds are taken (the handbook: the italic angle feeds the sidebearing
//! calculation; Inter Italic's stored keys and metrics agree). A glyph of a script with its own
//! `italicAngle` entry is measured at that angle.

use glyphcraft_geom::{Affine, BezPath, Line, ParamCurve, Point, Rect, Shape as _};
use glyphcraft_model::nib::{self, Nib};
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{
    Dimension, Family, Font, Glyph, Layer, MAX_COORDINATE, MAX_OUTLINE_ELEMENTS, Master, Shape, ShapeAttrs, metric, shown_metrics,
};
use glyphcraft_pathops::{Cap, CapAxis, Join, LayerShape, MaskMode, StrokeStyle, Tip, composite};

use crate::{EvalError, Field};

/// The native extra entry of a shape that says what its mask does, where the format version has no code for it.
pub const MASK_MODE_KEY: &str = "maskMode";

/// What a shape with `attrs` does as a mask, if it is one.
pub fn mask_mode(attrs: &ShapeAttrs, glyphs_version: u32) -> Option<MaskMode> {
    let mode = attrs.mask.and_then(|code| MaskMode::from_code(code, glyphs_version))?;
    match attrs.extra.get(Family::Native, MASK_MODE_KEY).and_then(Plist::as_str) {
        Some("intersect") => Some(MaskMode::Intersect),
        Some("subtract") => Some(MaskMode::Subtract),
        _ => Some(mode),
    }
}

/// The native extra key that holds the axis a path's axis-aligned caps are forced to (`x` or
/// `y`); without it the cap picks the nearer axis.
pub const CAP_AXIS_KEY: &str = "lineCapAxis";

/// A stroke size or position as a number. A stored expression that is not a plain number cannot
/// be evaluated yet.
pub fn number(d: &Option<Dimension>, what: &str) -> Result<Option<f64>, String> {
    let Some(d) = d else { return Ok(None) };
    match (d.number(), d) {
        (Some(n), _) => Ok(Some(n)),
        (None, Dimension::Number(n)) => Ok(Some(*n)),
        (None, Dimension::Expression(e)) => Err(format!("the {what} `{e}` is an expression, which cannot be evaluated yet")),
    }
}

/// The axis a path's axis-aligned caps are forced to.
pub fn cap_axis(attrs: &ShapeAttrs) -> CapAxis {
    attrs.extra.get(Family::Native, CAP_AXIS_KEY).and_then(Plist::as_str).and_then(CapAxis::from_name).unwrap_or_default()
}

/// The tip a stroke with `nib` is drawn with.
pub fn tip(nib: Nib) -> Tip {
    match nib.tip {
        nib::Tip::Unstated => Tip::Plain,
        nib::Tip::Oval => Tip::Oval,
        nib::Tip::Flat => Tip::Flat,
    }
}

/// The stroke that `attrs` describe, or `None`
/// when there is no stroke width or it is 0 or less. Unknown join and cap codes read as miter
/// and butt.
pub fn stroke_style(attrs: &ShapeAttrs) -> Result<Option<StrokeStyle>, String> {
    let Some(width) = number(&attrs.stroke_width, "stroke width")? else { return Ok(None) };
    if width <= 0.0 {
        return Ok(None);
    }
    let height = number(&attrs.stroke_height, "stroke height")?.unwrap_or(width);
    // No stored position is a centred stroke in every format version.
    let position = number(&attrs.stroke_pos, "stroke position")?.unwrap_or(0.0);
    let cap = |code: Option<u8>| code.and_then(Cap::from_code).unwrap_or_default();
    let nib = nib::drawn(attrs);
    Ok(Some(StrokeStyle {
        width,
        height,
        angle: nib.angle,
        tip: tip(nib),
        position,
        join: attrs.line_join.and_then(Join::from_code).unwrap_or_default(),
        cap_start: cap(attrs.line_cap_start),
        cap_end: cap(attrs.line_cap_end),
        cap_axis: cap_axis(attrs),
        fill: attrs.fill,
        pen: glyphcraft_model::stroke_scale::path_pen(attrs),
    }))
}

/// The outline of one layer (master or not), its components read from their glyphs' layers of
/// the layer's master, its masks applied; in a masked layer the
/// stroked paths count as drawn, else by their middle lines. Bounded by the model's component-depth and outline-size limits.
pub fn outline(font: &Font, layer: &Layer) -> Result<BezPath, EvalError> {
    let mut parts = Vec::with_capacity(layer.shapes.len());
    let mut budget = MAX_OUTLINE_ELEMENTS;
    let version = font.source.glyphs_version.unwrap_or(3);
    let mut masked = false;
    for shape in &layer.shapes {
        let attrs = match shape {
            Shape::Path(p) => Some(&p.info.attrs),
            Shape::Component(c) => Some(&c.info.attrs),
            Shape::Image(_) | Shape::Raw(_) => None,
        };
        let mask = attrs.and_then(|a| mask_mode(a, version));
        masked |= mask.is_some();
        let part = match shape {
            Shape::Path(p) => p.to_bez().map_err(EvalError::Measure)?,
            Shape::Component(c) => {
                let numbers = c.transform.numbers();
                if numbers.iter().any(|v| !v.is_finite()) {
                    return Err(EvalError::Measure("a component transform is not a number".into()));
                }
                font.component_outline(c, &layer.master).map_err(|e| EvalError::Measure(e.to_string()))?
            }
            Shape::Image(_) | Shape::Raw(_) => continue,
        };
        budget = budget.checked_sub(part.elements().len()).ok_or_else(|| EvalError::Measure("the outline is too large to measure".into()))?;
        // A stroke that cannot be read counts as none.
        let stroke = match shape {
            Shape::Path(p) => stroke_style(&p.info.attrs).ok().flatten(),
            _ => None,
        };
        parts.push((part, stroke, mask));
    }
    if !masked {
        return Ok(parts.into_iter().fold(BezPath::new(), |mut all, (part, ..)| {
            all.extend(part);
            all
        }));
    }
    let shapes: Vec<LayerShape> = parts.into_iter().map(|(part, stroke, mask)| LayerShape { outline: vec![part], stroke, mask }).collect();
    let drawn = composite(&shapes).map_err(|e| EvalError::Measure(e.to_string()))?;
    Ok(drawn.into_iter().fold(BezPath::new(), |mut all, part| {
        all.extend(part);
        all
    }))
}

/// For a layer with an italic angle (its master's, or its glyph's script's `italicAngle`): the
/// tangent of the angle and the height the slanted measuring lines are taken through.
fn slant(font: &Font, layer: &Layer) -> Option<(f64, f64)> {
    let m = font.masters.iter().find(|m| m.id == layer.master)?;
    slant_of(font, m, shown_metrics::layer_italic_angle(font, m, layer))
}

/// How far the point of a measuring line at height `y` lies right of where that line passes half the x-height: 0 in a
/// layer without an italic angle. What is measured across an outline at `y` is measured from there.
pub fn slant_at(font: &Font, glyph: &Glyph, layer: &Layer, y: f64) -> f64 {
    glyph_slant(font, glyph, layer).map_or(0.0, |(tan, y0)| tan * (y - y0))
}

/// [`slant`] with the layer's glyph at hand, which `layer` may be a copy of or interpolated from.
pub(crate) fn glyph_slant(font: &Font, glyph: &Glyph, layer: &Layer) -> Option<(f64, f64)> {
    let m = font.masters.iter().find(|m| m.id == layer.master)?;
    slant_of(font, m, shown_metrics::glyph_italic_angle(font, m, Some(glyph), None))
}

fn slant_of(font: &Font, m: &Master, angle: Option<f64>) -> Option<(f64, f64)> {
    let angle = angle.unwrap_or(0.0);
    if !angle.is_finite() || angle == 0.0 || angle.abs() >= 89.0 {
        return None;
    }
    let half_x = font.metric_pos(m, metric::X_HEIGHT, f64::from(font.units_per_em) * 0.5) / 2.0;
    half_x.is_finite().then(|| (angle.to_radians().tan(), half_x))
}

/// The outline sidebearings are measured on: [`outline`], slanted back around half the x-height
/// in a master with an italic angle. Moving the layer sideways moves this outline by as much.
pub fn measured_outline(font: &Font, layer: &Layer) -> Result<BezPath, EvalError> {
    slanted_back(font, layer, slant(font, layer))
}

fn slanted_back(font: &Font, layer: &Layer, slant: Option<(f64, f64)>) -> Result<BezPath, EvalError> {
    let mut path = outline(font, layer)?;
    if let Some(slant) = slant {
        slant_back(&mut path, slant);
    }
    Ok(path)
}

fn slant_back(path: &mut BezPath, (tan, y0): (f64, f64)) {
    path.apply_affine(Affine::new([1.0, 0.0, -tan, 1.0, tan * y0, 0.0]));
}

/// The bounds of a layer's outline, slanted back in an italic master; `None` for an empty layer.
pub fn bounds(font: &Font, layer: &Layer) -> Result<Option<Rect>, EvalError> {
    path_bounds(&measured_outline(font, layer)?)
}

/// [`measured_outline`] of a layer of `glyph`, or of a copy of one. The other functions of this
/// module search the font for the layer's glyph while an `italicAngle` entry names a script, so
/// what measures many glyphs uses this one, [`glyph_bounds`], [`glyph_metric`] and
/// [`glyph_sidebearings_at_height`].
pub fn glyph_measured_outline(font: &Font, glyph: &Glyph, layer: &Layer) -> Result<BezPath, EvalError> {
    slanted_back(font, layer, glyph_slant(font, glyph, layer))
}

/// [`bounds`] of a layer of `glyph`, or of a copy of one.
pub fn glyph_bounds(font: &Font, glyph: &Glyph, layer: &Layer) -> Result<Option<Rect>, EvalError> {
    bounds_with(font, layer, glyph_slant(font, glyph, layer))
}

/// [`bounds`] with the layer's slant ([`glyph_slant`]) at hand.
pub(crate) fn bounds_with(font: &Font, layer: &Layer, slant: Option<(f64, f64)>) -> Result<Option<Rect>, EvalError> {
    path_bounds(&slanted_back(font, layer, slant)?)
}

/// The bounds of a layer's outline as drawn, not slanted back in an italic master (the box an
/// AFM file gives); `None` for an empty layer.
pub fn upright_bounds(font: &Font, layer: &Layer) -> Result<Option<Rect>, EvalError> {
    path_bounds(&outline(font, layer)?)
}

fn path_bounds(path: &BezPath) -> Result<Option<Rect>, EvalError> {
    if path.elements().is_empty() {
        return Ok(None);
    }
    let r = path.bounding_box();
    let ok = [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE);
    if !ok {
        return Err(EvalError::Measure(format!("the outline reaches beyond ±{MAX_COORDINATE}")));
    }
    Ok(Some(r))
}

/// The top and bottom of a layer's vertical advance box.
fn vertical_box(font: &Font, layer: &Layer) -> (f64, f64) {
    let upm = f64::from(font.units_per_em);
    let (asc, desc) = match font.masters.iter().find(|m| m.id == layer.master) {
        Some(m) => font.column_em(m),
        None => (upm * 0.8, -upm * 0.2),
    };
    let top = asc - layer.info.vert_origin.unwrap_or(0.0);
    (top, top - layer.info.vert_width.unwrap_or(asc - desc))
}

/// One metric of a layer from given bounds: `None` for a sidebearing of an empty layer.
pub(crate) fn metric_from(font: &Font, layer: &Layer, field: Field, b: Option<Rect>) -> Option<f64> {
    match field {
        Field::Width => Some(layer.width),
        Field::Left => b.map(|b| b.x0),
        Field::Right => b.map(|b| layer.width - b.x1),
        Field::Top => b.map(|b| vertical_box(font, layer).0 - b.y1),
        Field::Bottom => b.map(|b| b.y0 - vertical_box(font, layer).1),
        Field::VertWidth => {
            let (top, bottom) = vertical_box(font, layer);
            Some(top - bottom)
        }
        Field::VertOrigin => Some(layer.info.vert_origin.unwrap_or(0.0)),
    }
}

/// A layer's metric as it is: its width, vertical width or vertical origin, or a sidebearing from
/// its outline's bounds (`None` for an empty layer).
pub fn metric(font: &Font, layer: &Layer, field: Field) -> Result<Option<f64>, EvalError> {
    let b = if field.is_sidebearing() { bounds(font, layer)? } else { None };
    Ok(metric_from(font, layer, field, b))
}

/// [`metric`] of a layer of `glyph`, or of a copy of one.
pub fn glyph_metric(font: &Font, glyph: &Glyph, layer: &Layer, field: Field) -> Result<Option<f64>, EvalError> {
    let b = if field.is_sidebearing() { glyph_bounds(font, glyph, layer)? } else { None };
    Ok(metric_from(font, layer, field, b))
}

/// The `fields` of a layer of `glyph`, whose outline is built once, and only for a sidebearing. `None` as in [`glyph_metric`],
/// and for a sidebearing of an outline that can't be built.
pub fn glyph_metrics<const N: usize>(font: &Font, glyph: &Glyph, layer: &Layer, fields: [Field; N]) -> [Option<f64>; N] {
    let b = if fields.iter().any(|field| field.is_sidebearing()) { glyph_bounds(font, glyph, layer).ok().flatten() } else { None };
    fields.map(|field| metric_from(font, layer, field, b))
}

/// The left and right sidebearings of `path`, an outline of a layer of `glyph` that the caller has at hand, such as the one it
/// draws. They are measured as [`glyph_metric`] measures them; `None` when nothing is drawn.
pub fn outline_sidebearings(font: &Font, glyph: &Glyph, layer: &Layer, path: &BezPath) -> Result<Option<(f64, f64)>, EvalError> {
    let bounds = match glyph_slant(font, glyph, layer) {
        Some(slant) => {
            let mut path = path.clone();
            slant_back(&mut path, slant);
            path_bounds(&path)?
        }
        None => path_bounds(path)?,
    };
    Ok(bounds.map(|b| (b.x0, layer.width - b.x1)))
}

/// The left and right sidebearings measured on the horizontal line at height `y`: from the left
/// edge of the advance to the first point where the outline meets the line, and from the last
/// such point to the right edge. `None` when the outline does not reach that height.
pub fn sidebearings_at_height(font: &Font, layer: &Layer, y: f64) -> Result<Option<(f64, f64)>, EvalError> {
    sides_at_height(font, layer, y, || slant(font, layer))
}

/// [`sidebearings_at_height`] of a layer of `glyph`, or of a copy of one.
pub fn glyph_sidebearings_at_height(font: &Font, glyph: &Glyph, layer: &Layer, y: f64) -> Result<Option<(f64, f64)>, EvalError> {
    sides_at_height(font, layer, y, || glyph_slant(font, glyph, layer))
}

fn sides_at_height(font: &Font, layer: &Layer, y: f64, slant: impl FnOnce() -> Option<(f64, f64)>) -> Result<Option<(f64, f64)>, EvalError> {
    if !y.is_finite() {
        return Err(EvalError::Measure("the height is not a number".into()));
    }
    let path = outline(font, layer)?;
    Ok(at_height(&path, y, slant()).map(|(first, last)| (first, layer.width - last)))
}

/// The first and last x where `path`, a layer's outline, meets the line at height `y`; with the
/// layer's `slant`, moved along the italic angle to the height the sidebearings are
/// measured at.
pub(crate) fn at_height(path: &BezPath, y: f64, slant: Option<(f64, f64)>) -> Option<(f64, f64)> {
    let (first, last) = crossings(path, y)?;
    let shift = slant.map_or(0.0, |(tan, y0)| tan * (y - y0));
    Some((first - shift, last - shift))
}

/// The smallest and largest x where `path` meets the line at height `y`.
pub fn crossings(path: &BezPath, y: f64) -> Option<(f64, f64)> {
    if path.elements().is_empty() {
        return None;
    }
    let r = path.bounding_box();
    if !(r.y0..=r.y1).contains(&y) {
        return None;
    }
    let line = Line::new(Point::new(r.x0 - 1.0, y), Point::new(r.x1 + 1.0, y));
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for seg in path.segments() {
        for hit in seg.intersect_line(line) {
            let x = seg.eval(hit.segment_t).x;
            if x.is_finite() {
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
    }
    (lo <= hi).then_some((lo, hi))
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_model::{Dimension, Path};

    #[test]
    fn a_mask_counts_on_a_layer_with_a_stroke() {
        let mut stroked = Path::rect(0.0, 0.0, 400.0, 400.0);
        stroked.info.attrs.stroke_width = Some(Dimension::Number(20.0));
        let mut mask = Path::rect(300.0, -50.0, 500.0, 500.0);
        mask.info.attrs.mask = Some(1);
        let mut layer = Layer::new("m", 500.0);
        layer.shapes = vec![Shape::Path(stroked), Shape::Path(mask)];
        let b = outline(&Font::new("Test"), &layer).map(|o| o.bounding_box());
        assert!(matches!(b, Ok(b) if (b.x0 + 10.0).abs() < 1.0 && (b.x1 - 300.0).abs() < 1.0), "{b:?}");
    }
}
