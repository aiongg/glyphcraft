//! Which components automatic alignment sets side by side, by their settings (`components.autoAlignMixed`).
//!
//! The components that stand side by side are the *row*: it starts at the left edge, and its end is the width. The
//! categories of the components and their anchors have a say too: `glyphcraft_components::align` knows them, and says who
//! gives a layer its width and where the row puts its components.

use crate::{Alignment, Component, Layer, Shape};

/// The glyph the Pixel tool paints with.
pub const PIXEL_GLYPH: &str = "pixel";
/// The glyph it paints round pixels with, so that both kinds can stand in one font.
pub const ROUND_PIXEL_GLYPH: &str = "pixel.round";

/// Whether the Pixel tool paints with the glyph `name`.
pub fn is_pixel_glyph(name: &str) -> bool {
    name == PIXEL_GLYPH || name == ROUND_PIXEL_GLYPH
}

/// Whether `c` is a pixel as the Pixel tool paints it: a component of a pixel glyph ([`is_pixel_glyph`]) with automatic alignment off.
/// It is drawing on top of the letters and no part of the glyph's composition.
pub fn is_painted_pixel(c: &Component) -> bool {
    c.info.alignment == Alignment::Disabled && is_pixel_glyph(&c.glyph)
}

/// Whether a component of `layer` is placed by hand. It releases the letters that only follow the usual rules
/// ([`joins_row`]).
pub fn has_part_by_hand(layer: &Layer) -> bool {
    parts(layer).any(|c| c.info.alignment == Alignment::Disabled)
}

/// Whether alignment sets a component with `alignment` beside the ones before it, on a layer without paths. `by_hand`:
/// a component is placed by hand or counts as such.
pub fn joins_row(alignment: Alignment, by_hand: bool) -> bool {
    match alignment {
        Alignment::Disabled => false,
        Alignment::Default => !by_hand,
        Alignment::Forced | Alignment::Horizontal => true,
    }
}

/// The components of `layer` but for painted pixels.
fn parts(layer: &Layer) -> impl Iterator<Item = &Component> {
    layer.shapes.iter().filter_map(|s| match s {
        Shape::Component(c) if !is_painted_pixel(c) => Some(c),
        _ => None,
    })
}
