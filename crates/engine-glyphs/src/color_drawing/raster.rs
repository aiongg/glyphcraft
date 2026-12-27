//! Part of `color_drawing::raster`: what only this area uses of it.

pub use glyphcraft_engine_base::color_drawing::raster::*;

use glyphcraft_geom::{Affine, Shape as _};
use glyphcraft_render::Image;
use glyphcraft_render::color::artwork::{self, Item};
use glyphcraft_render::color::{Bitmaps, composite_image};

use super::{Content, PlacedColor};

/// Lays each drawing of `colors` over `image`, a picture of the line they are placed on: `to_pixels` maps the line's
/// font units to pixels. A drawing outside the image is passed over. `plain` is the colour of a glyph past its work
/// budget, straight RGBA.
pub fn draw_over(image: &mut Image, colors: &[PlacedColor], to_pixels: Affine, plain: [f32; 4]) {
    let mut bitmaps = Bitmaps::default();
    for placed in colors {
        let place = to_pixels * Affine::translate((placed.at[0], placed.at[1]));
        match &placed.art.content {
            Content::Items(items) => items_over(image, items, place, plain),
            Content::Bitmap { bitmap, place: own } => bitmaps.draw(image, &bitmap.image, place * *own),
        }
    }
}

fn items_over(image: &mut Image, items: &[Item], to_pixels: Affine, plain: [f32; 4]) {
    let Some(bounds) = artwork::bounds(items) else { return };
    let b = to_pixels.transform_rect_bbox(bounds);
    if ![b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite()) {
        return;
    }
    // Rounded out, so the picture is a whole number of pixels and falls on the image's own.
    let (x0, y0) = (b.x0.max(0.0).floor(), b.y0.max(0.0).floor());
    let (x1, y1) = (b.x1.min(f64::from(image.width)).ceil(), b.y1.min(f64::from(image.height)).ceil());
    if !(x1 > x0 && y1 > y0) {
        return;
    }
    let (width, height) = ((x1 - x0) as u32, (y1 - y0) as u32);
    let (pixels, _) = rasterise(items, Affine::translate((-x0, -y0)) * to_pixels, width, height, plain);
    if let Ok(art) = Image::from_rgba_premultiplied(width, height, pixels) {
        composite_image(image, &art, x0 as i64, y0 as i64);
    }
}
