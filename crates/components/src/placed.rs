//! Where a copy of a glyph stands in a layer, and how the glyph opens from there.
//!
//! A layer has copies of other glyphs: components among its shapes, corners, caps, segments and brushes among its hints.
//! [`copy_at`] gives the place of one as an affine, whatever kind it is, and [`opens`] is the one test every way in asks:
//!
//! | The copy | [`Opens`] |
//! |---|---|
//! | a component of a letter | [`Opens::InLine`]: the letter has a place in text |
//! | a component of a mark, or of a glyph without export and character, that its place alone puts there | [`Opens::InPlace`] |
//! | the same, where the place can't be undone (scaled to nothing) or the copy is bent | [`Opens::Alone`] |
//!
//! An attachment has no place yet: [`copy_at`] answers `None` for a hint.

use glyphcraft_geom::Affine;
use glyphcraft_glyphdata::{GlyphData, SubCategory};
use glyphcraft_model::{Font, Layer, Shape};

use crate::compose::is_mark;

/// The smallest determinant of a place that points can be taken back through: a scale of a thousandth both ways.
const LEAST_DETERMINANT: f64 = 1e-6;
/// How far, in font units, the nodes of a copy may lie from where its place alone puts them, rounding included.
const MOST_OFF: f64 = 1.0;

/// Where in a layer a copy is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum At {
    /// A component, by its index among the shapes.
    Shape(usize),
    /// An attachment, by its index among the hints.
    Hint(usize),
}

/// A copy of a glyph in a layer.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedCopy {
    /// The original.
    pub glyph: String,
    /// The original's units to the layer's.
    pub by: Affine,
    /// How far the farthest node of the copy lies from where `by` puts it, in units of the layer; 0 for a component.
    pub off: f64,
    /// The original's anchors the place comes from: moving one would move the copy.
    pub hangs: Vec<String>,
}

/// How the original of a copy opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// Over the letter that has the copy, where the copy stands.
    InPlace,
    /// By itself, without the letter: the copy is no picture of it that one can draw on.
    Alone,
    /// In the line of text, as a letter.
    InLine,
}

/// The copy at `at` in `layer`; `None` for what is no copy, and where `font` lacks the original.
pub fn copy_at(font: &Font, layer: &Layer, at: At) -> Option<PlacedCopy> {
    let At::Shape(shape) = at else { return None };
    let Shape::Component(component) = layer.shapes.get(shape)? else { return None };
    let original = font.glyph(&component.glyph)?;
    let drawn = component.pinned_layer(original).or_else(|| original.layer(&layer.master));
    let anchors = drawn.map(|drawn| drawn.anchors.as_slice()).unwrap_or_default();
    let hangs = anchors.iter().map(|anchor| &anchor.name).filter(|name| name.starts_with('_')).cloned().collect();
    Some(PlacedCopy { glyph: original.name.clone(), by: component.affine(), off: 0.0, hangs })
}

/// How the original of the copy at `at` in `layer` opens. What is no copy opens nothing in place.
pub fn opens(font: &Font, data: &GlyphData, layer: &Layer, at: At) -> Opens {
    let Some(copy) = copy_at(font, layer, at) else { return Opens::InLine };
    // The glyphs of attachments have no place in text, whatever their names say.
    if matches!(at, At::Shape(_)) && !is_part(font, data, &copy.glyph) {
        return Opens::InLine;
    }
    if has_inverse(copy.by) && copy.off <= MOST_OFF { Opens::InPlace } else { Opens::Alone }
}

/// Whether points can be taken through `by` and back.
pub fn has_inverse(by: Affine) -> bool {
    let determinant = by.determinant().abs();
    by.as_coeffs().iter().all(|v| v.is_finite()) && determinant.is_finite() && determinant >= LEAST_DETERMINANT
}

/// Whether the glyph is drawn to stand on or in others: a mark, but not one with a width of its own in the line (Spacing
/// Combining), or a glyph that is neither exported nor has a character.
fn is_part(font: &Font, data: &GlyphData, name: &str) -> bool {
    let Some(glyph) = font.glyph(name) else { return false };
    if !glyph.export && glyph.unicodes.is_empty() {
        return true;
    }
    let sub_category = match glyph.info.sub_category.as_deref() {
        Some(stored) => SubCategory::parse(stored),
        None => data.lookup(name, &glyph.unicodes).sub_category.map(|s| s.value),
    };
    is_mark(font, data, name) && sub_category != Some(SubCategory::SpacingCombining)
}
