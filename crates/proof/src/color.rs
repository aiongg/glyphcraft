//! Letters in their colors in a PDF proof ([`crate::proof_in_color`]): what the caller gives for a glyph, written as the
//! form that glyph is placed by.
//!
//! Plain opaque colors are filled outlines. Anything else (gradients, shadows, transparent colors, images) comes as a
//! picture: 8 bits of RGB and, when a pixel is not opaque, a soft mask.

use pdf_writer::{Content, Filter, Finish as _, Name, Pdf, Rect, Ref};

use crate::font::Outline;
use crate::vector::Segment;

/// The picture's resource name in its form.
const PICTURE: Name<'static> = Name(b"P");
/// Compression of pictures, 0 to 10: the usual balance of time and size.
const COMPRESSION: u8 = 6;

/// An outline filled with one opaque color.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorFill {
    /// In font units, y up; filled by the nonzero rule.
    pub segments: Vec<Segment>,
    /// Red, green and blue from 0 to 1.
    pub color: [f32; 3],
}

/// A letter as pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPicture {
    pub width: u32,
    pub height: u32,
    /// Straight RGBA, 8 bits each, rows top to bottom.
    pub pixels: Vec<u8>,
    /// Maps the unit square, whose bottom left is the picture's, to font units: `[a, b, c, d, e, f]`.
    pub place: [f64; 6],
}

/// What a glyph draws in color.
#[derive(Clone, Debug, PartialEq)]
pub enum ColorDrawing {
    /// Bottom first.
    Fills(Vec<ColorFill>),
    Picture(ColorPicture),
}

/// Gives a proof the colors of its font's glyphs.
pub trait Colors {
    /// Whether the glyph `name` of the compiled font may have colors.
    fn has(&self, name: &str) -> bool;
    /// Its drawing, with about `pixels_per_unit` pixels per font unit when it is a picture; `None` draws the glyph black.
    fn drawing(&mut self, name: &str, pixels_per_unit: f64) -> Option<ColorDrawing>;
}

/// Writes `drawing` as the form `form`, stretched by `scale`; whether there was something to write. A picture whose
/// pixels do not match its size is not written.
pub(crate) fn write(pdf: &mut Pdf, next: &mut Ref, form: Ref, drawing: &ColorDrawing, scale: [f64; 2]) -> bool {
    match drawing {
        ColorDrawing::Fills(fills) => write_fills(pdf, form, fills, scale),
        ColorDrawing::Picture(picture) => write_picture(pdf, next, form, picture, scale),
    }
}

fn write_fills(pdf: &mut Pdf, form: Ref, fills: &[ColorFill], scale: [f64; 2]) -> bool {
    let outlines: Vec<([f32; 3], Outline)> =
        fills.iter().map(|f| (f.color, crate::vector::outline(&f.segments))).filter(|(_, outline)| !outline.els.is_empty()).collect();
    let Some(bounds) = outlines.iter().filter_map(|(_, o)| o.bounds).reduce(|[a, b, c, d], [e, f, g, h]| [a.min(e), b.min(f), c.max(g), d.max(h)])
    else {
        return false;
    };
    let mut c = Content::new();
    c.transform(stretch(scale));
    for (color, outline) in &outlines {
        let [r, g, b] = color.map(part);
        c.set_fill_rgb(r, g, b);
        super::pdf::path(&mut c, &outline.els);
        c.fill_nonzero();
    }
    let bytes = c.finish();
    let mut object = pdf.form_xobject(form, &bytes);
    object.bbox(rect(bounds, scale));
    object.resources();
    true
}

fn write_picture(pdf: &mut Pdf, next: &mut Ref, form: Ref, picture: &ColorPicture, scale: [f64; 2]) -> bool {
    let (Ok(width), Ok(height)) = (i32::try_from(picture.width), i32::try_from(picture.height)) else { return false };
    let bytes = (picture.width as usize).checked_mul(picture.height as usize).and_then(|n| n.checked_mul(4));
    if width == 0 || height == 0 || bytes != Some(picture.pixels.len()) || !picture.place.iter().all(|v| v.is_finite()) {
        return false;
    }
    let mut colors = Vec::with_capacity(picture.pixels.len() / 4 * 3);
    let mut alphas = Vec::with_capacity(picture.pixels.len() / 4);
    for &[r, g, b, a] in picture.pixels.as_chunks::<4>().0 {
        colors.extend([r, g, b]);
        alphas.push(a);
    }
    let image = next.bump();
    let mask = alphas.iter().any(|a| *a != u8::MAX).then(|| next.bump());

    let colors = miniz_oxide::deflate::compress_to_vec_zlib(&colors, COMPRESSION);
    let mut object = pdf.image_xobject(image, &colors);
    object.filter(Filter::FlateDecode);
    object.width(width).height(height).bits_per_component(8);
    object.color_space().device_rgb();
    if let Some(mask) = mask {
        object.s_mask(mask);
    }
    object.finish();
    if let Some(mask) = mask {
        let alphas = miniz_oxide::deflate::compress_to_vec_zlib(&alphas, COMPRESSION);
        let mut object = pdf.image_xobject(mask, &alphas);
        object.filter(Filter::FlateDecode);
        object.width(width).height(height).bits_per_component(8);
        object.color_space().device_gray();
    }

    let mut c = Content::new();
    c.transform(stretch(scale));
    c.transform(picture.place.map(super::pdf::coord));
    c.x_object(PICTURE);
    let bytes = c.finish();
    let [a, b, c, d, e, f] = picture.place;
    let (xs, ys) = ([e, e + a, e + c, e + a + c], [f, f + b, f + d, f + b + d]);
    let least = |v: [f64; 4]| v.into_iter().fold(f64::INFINITY, f64::min);
    let most = |v: [f64; 4]| v.into_iter().fold(f64::NEG_INFINITY, f64::max);
    let mut object = pdf.form_xobject(form, &bytes);
    object.bbox(rect([least(xs), least(ys), most(xs), most(ys)], scale));
    object.resources().x_objects().pair(PICTURE, image);
    true
}

fn stretch([x, y]: [f64; 2]) -> [f32; 6] {
    [super::pdf::coord(x), 0.0, 0.0, super::pdf::coord(y), 0.0, 0.0]
}

fn rect([x0, y0, x1, y1]: [f64; 4], [x, y]: [f64; 2]) -> Rect {
    use super::pdf::coord;
    Rect::new(coord(x0 * x), coord(y0 * y), coord(x1 * x), coord(y1 * y))
}

/// A part of a color as PDF takes it.
fn part(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}
