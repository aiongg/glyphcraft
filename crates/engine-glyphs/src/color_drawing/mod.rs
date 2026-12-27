//! Part of `color_drawing`: what only this area uses of it.

pub mod files;
pub mod raster;

pub use glyphcraft_engine_base::color_drawing::*;

pub use self::files::Held;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use glyphcraft_color::export;
use glyphcraft_color::layers::{self as kinds};
use glyphcraft_geom::Affine;
use glyphcraft_model::{Font, Glyph, Layer, Master, Shape};
use glyphcraft_render::color::artwork::{self, Item};

/// One glyph's colour drawing, with a key that changes whenever the drawing does: the key of its textures.
#[derive(Clone, Debug)]
pub struct ColorArt {
    pub content: Content,
    pub key: u64,
}

impl PartialEq for ColorArt {
    // Comparing the key spares comparing every path and pixel on each projection.
    fn eq(&self, other: &ColorArt) -> bool {
        self.key == other.key
    }
}

impl ColorArt {
    pub fn new(content: Content) -> ColorArt {
        let mut h = DefaultHasher::new();
        match &content {
            Content::Items(items) => {
                0u8.hash(&mut h);
                for item in items {
                    match item {
                        // A pattern's pixels never change once decoded: its serial number stands for them.
                        Item::Pattern { outline, pattern } => {
                            format!("{outline:?}").hash(&mut h);
                            (pattern.serial, pattern.unit.to_bits()).hash(&mut h);
                        }
                        other => format!("{other:?}").hash(&mut h),
                    }
                }
            }
            Content::Bitmap { bitmap, place } => {
                1u8.hash(&mut h);
                bitmap.serial.hash(&mut h);
                place.as_coeffs().map(f64::to_bits).hash(&mut h);
            }
        }
        ColorArt { key: h.finish(), content }
    }
}

/// A glyph of a line in colour: its drawing and where its origin lies, in the line's font units.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedColor {
    pub at: [f64; 2],
    pub art: Arc<ColorArt>,
}

/// How the canvas draws `glyph` in colour while it shows `layer`; `None` for the ordinary drawing.
pub fn mode(font: &Font, glyph: &Glyph, layer: &Layer, dark: bool) -> Option<Mode> {
    if let Some(kind) = kinds::kind(layer) {
        return Some(Mode::Layers { master: layer.master.clone(), kind });
    }
    if !layer.is_master_layer() {
        return None;
    }
    layered(font, &layer.master, |id| id == layer.master || glyph.layer(id).is_some_and(|l| l.info.visible), dark)
}

/// A key of a drawing that is the same in every call and process of one build while the drawing is the same, unlike
/// [`ColorArt::key`], which stands for decoded images by their serial numbers.
pub fn data_key(content: &Content) -> String {
    let mut h = DefaultHasher::new();
    match content {
        Content::Items(items) => {
            0u8.hash(&mut h);
            for item in items {
                match item {
                    Item::Pattern { outline, pattern } => {
                        format!("{outline:?}").hash(&mut h);
                        (pattern.image.width, pattern.image.height, pattern.unit.to_bits()).hash(&mut h);
                        pattern.image.pixels.hash(&mut h);
                    }
                    other => format!("{other:?}").hash(&mut h),
                }
            }
        }
        Content::Bitmap { bitmap, place } => {
            1u8.hash(&mut h);
            (bitmap.image.width, bitmap.image.height).hash(&mut h);
            bitmap.image.pixels.hash(&mut h);
            place.as_coeffs().map(f64::to_bits).hash(&mut h);
        }
    }
    format!("{:016x}", h.finish())
}

/// A Font View cell's colour drawing of `glyph` in `mode` (see [`cell_mode`]); `None` when it has none.
pub fn cell_color(font: &Font, glyph: &Glyph, mode: &Mode, src: &mut Sources<'_>) -> Option<Arc<ColorArt>> {
    if !has_color(glyph, mode) {
        return None;
    }
    content(font, glyph, mode, None, src).filter(|c| !c.is_empty()).map(|c| Arc::new(ColorArt::new(c)))
}

/// Changes whenever what colour drawings read besides the glyphs does: the palettes and the Master Colors.
pub fn stamp(font: &Font, master: &str) -> u64 {
    let mut h = DefaultHasher::new();
    format!("{:?}", glyphcraft_color::palette::read(font, Some(master)).ok()).hash(&mut h);
    for m in font.masters.iter() {
        format!("{:?}{:?}", m.params.get(export::MASTER_COLOR), m.params.get(MASTER_COLOR_DARK)).hash(&mut h);
    }
    h.finish()
}
