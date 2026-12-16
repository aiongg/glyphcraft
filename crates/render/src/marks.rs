//! Marks drawn over a picture: filled and stroked paths, as the reporter drawings of
//! `preview.render` need. A mark's path is in font units, mapped to pixels by the caller's
//! transform; its stroke width is in pixels, so lines keep their look at every scale.

use glyphcraft_geom::{Affine, BezPath};
use tiny_skia::{FillRule, Paint, Pixmap, Stroke, Transform};

use crate::{Image, RenderError, closed_contours, skia_path};

/// One path with an optional fill and stroke. Colours are straight (not premultiplied) RGBA.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub path: BezPath,
    pub fill: Option<[u8; 4]>,
    /// Colour and width in pixels.
    pub stroke: Option<([u8; 4], f64)>,
}

fn paint(color: [u8; 4]) -> Paint<'static> {
    let mut paint = Paint::default();
    let [r, g, b, a] = color;
    paint.set_color_rgba8(r, g, b, a);
    paint.anti_alias = true;
    paint
}

/// Draws `marks` over `image` in order, each path mapped to pixels by `to_pixels`. A fill covers
/// the path's closed contours only; a stroke covers all of them.
pub fn draw_marks(image: &mut Image, marks: &[Mark], to_pixels: Affine) -> Result<(), RenderError> {
    if marks.is_empty() {
        return Ok(());
    }
    let size = tiny_skia::IntSize::from_wh(image.width, image.height).ok_or(RenderError::Empty)?;
    let mut pixmap = Pixmap::from_vec(std::mem::take(&mut image.pixels), size).ok_or(RenderError::BadPixels)?;
    for mark in marks {
        if let Some(color) = mark.fill
            && let Some(path) = skia_path(&closed_contours(&mark.path), to_pixels)
        {
            pixmap.fill_path(&path, &paint(color), FillRule::Winding, Transform::identity(), None);
        }
        if let Some((color, width)) = mark.stroke
            && width.is_finite()
            && width > 0.0
            && let Some(path) = skia_path(&mark.path, to_pixels)
        {
            let stroke = Stroke { width: width as f32, ..Stroke::default() };
            pixmap.stroke_path(&path, &paint(color), &stroke, Transform::identity(), None);
        }
    }
    image.pixels = pixmap.take();
    Ok(())
}
