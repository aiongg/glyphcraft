//! Whether a layer draws after an edit what it drew before it, asked of the font as it is once the command has ended: the parts
//! that got their first drawing have their anchors, and what is aligned stands where alignment puts it.

use glyphcraft_components::expressions::follow_changes;
use glyphcraft_components::first_places::{drawn_now, follow_drawings};
use glyphcraft_components::propagate::{BaseRead, base_read};
use glyphcraft_components::{ComponentsError, MAX_COMPONENT_DEPTH};
use glyphcraft_geom::{Affine, BezPath, PathSeg, Piece};
use glyphcraft_model::attach::{fit_layer, fitting_cost};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, Shape};

use super::drawn_shape::Compared;
use super::shape_places::{FIT_WORK, spend};

/// `new`, which a running command made of `old`, as the session leaves it when the command ends (`Session::realign_after`).
pub(super) fn settled(old: &Font, new: &Font, data: &GlyphData) -> Result<Font, ComponentsError> {
    let drawn = drawn_now(old, new);
    let followed = if drawn.is_empty() { None } else { follow_drawings(old, new, data, &drawn) };
    follow_changes(old, followed.unwrap_or_else(|| new.clone()))
}

/// How a layer compares with what it was.
#[derive(Debug, PartialEq)]
pub(super) enum Look {
    /// Within the limit, or it could not be drawn before either.
    Same,
    /// Why it looks different.
    Other(String),
    /// The work was spent before it was known.
    Unknown,
}

/// Whether the layer `id` of `glyph` draws in `new` what it draws in `old`, with the same width, each within `limit` units.
pub(super) fn look(old: &Font, new: &Font, glyph: &str, id: &str, limit: f64, work: &mut usize) -> Look {
    let Some((was_in, was)) = find(old, glyph, id) else { return Look::Same };
    let Some((now_in, now)) = find(new, glyph, id) else { return Look::Other("the layer would be gone".into()) };
    if (was.width - now.width).abs() > limit {
        return Look::Other(format!("the width would change from {:.1} to {:.1}", was.width, now.width));
    }
    let Some(before) = drawing(old, was_in, was, work) else { return if *work == 0 { Look::Unknown } else { Look::Same } };
    let Some(after) = drawing(new, now_in, now, work) else {
        return if *work == 0 { Look::Unknown } else { Look::Other("it could not be drawn".into()) };
    };
    match Compared::between(pieces(&before), pieces(&after), work).and_then(|c| c.off(work)) {
        Some(off) if off <= limit => Look::Same,
        Some(off) => Look::Other(format!("the outline would come out {off:.1} units different")),
        None if *work == 0 => Look::Unknown,
        None => Look::Same,
    }
}

fn find<'f>(font: &'f Font, glyph: &str, id: &str) -> Option<(&'f Glyph, &'f Layer)> {
    let glyph = font.glyph(glyph)?;
    Some((glyph, glyph.layers.iter().find(|l| l.id == id)?))
}

fn pieces(path: &BezPath) -> Vec<Piece> {
    let piece = |s| match s {
        PathSeg::Line(l) => Piece::Line(l),
        PathSeg::Quad(q) => Piece::Quad(q),
        PathSeg::Cubic(c) => Piece::Cubic(c),
    };
    path.segments().map(piece).collect()
}

/// What `layer` of `glyph` draws. On an intermediate layer a component shows its glyph's layer at that place, where it has one;
/// [`Font::layer_outline_of`] reads the master's. `None` when it cannot be drawn or `work` is spent, which is then 0.
fn drawing(font: &Font, glyph: &Glyph, layer: &Layer, work: &mut usize) -> Option<BezPath> {
    let mut out = BezPath::new();
    add(font, glyph, layer, Affine::IDENTITY, 0, &mut out, work)?;
    Some(out)
}

fn add(font: &Font, glyph: &Glyph, layer: &Layer, place: Affine, depth: usize, out: &mut BezPath, work: &mut usize) -> Option<()> {
    if depth > MAX_COMPONENT_DEPTH {
        return None;
    }
    let mut put = |path: BezPath, work: &mut usize| spend(work, path.elements().len().saturating_add(1)).then(|| out.extend(place * path));
    if layer.is_master_layer() {
        return put(font.layer_outline_of(glyph, layer).ok()?, work);
    }
    spend(work, fitting_cost(font, layer).saturating_mul(FIT_WORK).saturating_add(layer.shapes.len()).saturating_add(1)).then_some(())?;
    // As the outline of a master leaves out what cannot be fitted.
    let fitted = fit_layer(font, layer).ok().flatten().map(|fit| fit.shapes);
    for shape in fitted.as_ref().unwrap_or(&layer.shapes) {
        match shape {
            Shape::Path(path) => put(path.to_bez().ok()?, work)?,
            Shape::Component(c) => {
                let base = font.glyph(&c.glyph)?;
                match base_read(font, base, layer, c) {
                    Some(BaseRead::Layer(read)) if !read.is_master_layer() && base.info.parts.is_empty() => {
                        let mut part = BezPath::new();
                        add(font, base, read, c.affine(), depth + 1, &mut part, work)?;
                        put(part, work)?;
                    }
                    _ => put(font.component_outline(c, &layer.master).ok()?, work)?,
                }
            }
            Shape::Image(_) | Shape::Raw(_) => {}
        }
    }
    Some(())
}
