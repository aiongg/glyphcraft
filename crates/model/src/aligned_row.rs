//! Which components automatic alignment sets side by side, and whether they give a layer its width
//! (`components.autoAlignMixed`).
//!
//! The components that stand side by side are the *row*: it starts at the left edge, and its end is the width. The rule
//! needs no anchors, so everything that asks who decides a width asks here. Where the row puts its
//! components is worked out in `glyphcraft_components::align`.

use crate::{Alignment, Component, Font, Layer, Shape};

/// The glyph the Pixel tool paints with.
pub const PIXEL_GLYPH: &str = "pixel";

/// Whether `c` is a pixel as the Pixel tool paints it: a component of [`PIXEL_GLYPH`] with automatic alignment off.
/// It is drawing on top of the letters and no part of the glyph's composition.
pub fn is_painted_pixel(c: &Component) -> bool {
    c.info.alignment == Alignment::Disabled && c.glyph == PIXEL_GLYPH
}

/// Whether a component of `layer` is placed by hand. It releases the letters that only follow the usual rules
/// ([`joins_row`]).
pub fn has_part_by_hand(layer: &Layer) -> bool {
    parts(layer).any(|c| c.info.alignment == Alignment::Disabled)
}

/// Whether alignment sets a component with `alignment` beside the ones before it, on a layer without paths. `by_hand`:
/// what [`has_part_by_hand`] says of the layer.
pub fn joins_row(alignment: Alignment, by_hand: bool) -> bool {
    match alignment {
        Alignment::Disabled => false,
        Alignment::Default => !by_hand,
        Alignment::Forced | Alignment::Horizontal => true,
    }
}

/// Whether automatic alignment gives `layer` its width and sidebearings. If not, they are the designer's and no edit of
/// a base changes them. It does when the font allows alignment, the layer has no drawing of its own, and its first
/// component stands in the row.
pub fn derives_width(font: &Font, layer: &Layer) -> bool {
    font.info.settings.disables_automatic_alignment != Some(true)
        && !layer.shapes.iter().any(|s| matches!(s, Shape::Path(_) | Shape::Raw(_)))
        && parts(layer).next().is_some_and(|c| joins_row(c.info.alignment, has_part_by_hand(layer)))
}

/// The components of `layer` but for painted pixels.
fn parts(layer: &Layer) -> impl Iterator<Item = &Component> {
    layer.shapes.iter().filter_map(|s| match s {
        Shape::Component(c) if !is_painted_pixel(c) => Some(c),
        _ => None,
    })
}
