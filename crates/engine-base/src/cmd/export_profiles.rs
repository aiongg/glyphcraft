//! Part of `cmd::export_profiles`: what more than one area uses of it.

use std::collections::HashMap;

use base64::Engine as _;
use glyphcraft_geom::{Affine, BezPath, PathEl, Point, Rect, Shape as _};
use glyphcraft_model::{Glyph, Shape};
use glyphcraft_render::color::artwork::{self, Drawable, Item, Leaf};

use super::*;

/// Most bytes of images in one PDF picture.
const MAX_PDF_IMAGE_BYTES: usize = 256 << 20;
/// The zlib level of PDF streams (0 to 10).
const PDF_FLATE_LEVEL: u8 = 6;

/// What a picture draws, in font units, bottom first.
pub enum Mark<'a> {
    /// An outline filled in black.
    Outline(&'a BezPath),
    /// A piece of colour artwork.
    Item(&'a Item),
}

/// Pixels per unit `scale` over `rect` (font units): the image size and the map from font units
/// to its pixels.
pub fn raster_grid(rect: Rect, scale: f64) -> std::result::Result<(u32, u32, Affine), String> {
    let (w, h) = ((rect.width() * scale).ceil(), (rect.height() * scale).ceil());
    let side = f64::from(glyphcraft_render::MAX_SIDE);
    if !(w.is_finite() && h.is_finite()) || w > side || h > side {
        return Err(format!("the picture would be larger than {side} pixels on a side; choose fewer pixels per em"));
    }
    let transform = Affine::translate((-rect.x0 * scale, rect.y1 * scale)) * Affine::scale_non_uniform(scale, -scale);
    Ok(((w as u32).max(1), (h as u32).max(1), transform))
}

/// `v` rounded to three decimals, in its shortest form, with no negative zero.
pub fn num(v: f64) -> String {
    let r = if v.is_finite() { (v * 1000.0).round() / 1000.0 } else { 0.0 };
    if r == 0.0 { "0".to_string() } else { format!("{r}") }
}

/// The path operators of `outline`'s closed contours.
fn path_ops(content: &mut String, outline: &BezPath) {
    use std::fmt::Write as _;
    let (mut current, mut start) = (Point::ZERO, Point::ZERO);
    let pt = |q: Point| format!("{} {}", num(q.x), num(q.y));
    for el in glyphcraft_render::closed_contours(outline).elements() {
        match *el {
            PathEl::MoveTo(q) => {
                let _ = writeln!(content, "{} m", pt(q));
                (current, start) = (q, q);
            }
            PathEl::LineTo(q) => {
                let _ = writeln!(content, "{} l", pt(q));
                current = q;
            }
            PathEl::QuadTo(c, q) => {
                let c1 = current + (c - current) * (2.0 / 3.0);
                let c2 = q + (c - q) * (2.0 / 3.0);
                let _ = writeln!(content, "{} {} {} c", pt(c1), pt(c2), pt(q));
                current = q;
            }
            PathEl::CurveTo(c1, c2, q) => {
                let _ = writeln!(content, "{} {} {} c", pt(c1), pt(c2), pt(q));
                current = q;
            }
            PathEl::ClosePath => {
                content.push_str("h\n");
                current = start;
            }
        }
    }
}

/// The objects of a one-page PDF after the catalog, the page tree, the page and its content.
#[derive(Default)]
pub struct PdfParts {
    pub content: String,
    objects: Vec<Vec<u8>>,
    /// Image objects, named `/Im<index>`.
    images: Vec<usize>,
    /// Fill opacities in thousandths and their graphics state objects, named `/A<thousandths>`.
    alphas: Vec<(u32, usize)>,
    image_bytes: usize,
}

/// Objects 1 to 4 are the catalog, the page tree, the page and its content.
const PDF_FIXED_OBJECTS: usize = 4;

/// A stream object of `data`, compressed with Flate.
fn pdf_stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let data = miniz_oxide::deflate::compress_to_vec_zlib(data, PDF_FLATE_LEVEL);
    let space = if dict.is_empty() { "" } else { " " };
    let mut out = format!("<< {dict}{space}/Filter /FlateDecode /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(&data);
    out.extend_from_slice(b"\nendstream");
    out
}

impl PdfParts {
    /// Adds an object; answers its number.
    fn add(&mut self, body: Vec<u8>) -> usize {
        self.objects.push(body);
        PDF_FIXED_OBJECTS + self.objects.len()
    }

    /// The operator that sets fill opacity `a` (below 1).
    fn alpha(&mut self, a: f32) -> String {
        let key = (a.clamp(0.0, 1.0) * 1000.0).round() as u32;
        if !self.alphas.iter().any(|(k, _)| *k == key) {
            let n = self.add(format!("<< /Type /ExtGState /ca {} >>", num(f64::from(key) / 1000.0)).into_bytes());
            self.alphas.push((key, n));
        }
        format!("/A{key} gs\n")
    }

    /// Draws `image` (premultiplied) over `place` (font units), with its alpha as a soft mask.
    fn image(&mut self, image: &glyphcraft_render::Image, place: Rect) -> std::result::Result<(), String> {
        use std::fmt::Write as _;
        let pixels = image.pixels.as_chunks::<4>().0;
        if pixels.iter().all(|p| p[3] == 0) {
            return Ok(());
        }
        self.image_bytes = self.image_bytes.saturating_add(pixels.len().saturating_mul(4));
        if self.image_bytes > MAX_PDF_IMAGE_BYTES {
            return Err(format!(
                "the PDF would hold more than {} MB of images; choose fewer glyphs or fewer pixels per em",
                MAX_PDF_IMAGE_BYTES >> 20
            ));
        }
        let mut rgb = Vec::with_capacity(pixels.len() * 3);
        let mut alpha = Vec::with_capacity(pixels.len());
        for p in pixels {
            let a = u32::from(p[3]);
            let straight = |c: u8| (u32::from(c) * 255 + a / 2).checked_div(a).map_or(0, |v| v.min(255) as u8);
            rgb.extend([straight(p[0]), straight(p[1]), straight(p[2])]);
            alpha.push(p[3]);
        }
        let (w, h) = (image.width, image.height);
        let mask = self
            .add(pdf_stream(&format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8"), &alpha));
        let n = self.add(pdf_stream(
            &format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask {mask} 0 R"),
            &rgb,
        ));
        let _ = writeln!(
            self.content,
            "q {} 0 0 {} {} {} cm /Im{} Do Q",
            num(place.width()),
            num(place.height()),
            num(place.x0),
            num(place.y0),
            self.images.len()
        );
        self.images.push(n);
        Ok(())
    }

    /// `item` rasterised at `scale` pixels per unit over its own area within `frame`.
    fn raster(&mut self, item: &Item, frame: Rect, scale: f64, leaf_only: Option<&Leaf>) -> std::result::Result<(), String> {
        let Some(rect) = item.bounds().map(|b| b.intersect(frame)).filter(|r| r.width() > 0.0 && r.height() > 0.0) else { return Ok(()) };
        let (w, h, transform) = raster_grid(rect, scale)?;
        let image = match leaf_only {
            Some(leaf) => artwork::leaf_image(leaf, transform, w, h),
            None => artwork::rasterize(std::slice::from_ref(item), transform, w, h),
        }
        .map_err(|e| e.to_string())?;
        let (pw, ph) = (f64::from(w) / scale, f64::from(h) / scale);
        self.image(&image, Rect::new(rect.x0, rect.y1 - ph, rect.x0 + pw, rect.y1))
    }

    /// Draws `mark`: outlines and one-colour fills as vector paths, gradient fills as an image
    /// clipped by their outlines, and the image-only effects as images.
    pub fn mark(&mut self, mark: &Mark, frame: Rect, scale: f64) -> std::result::Result<(), String> {
        match mark {
            Mark::Outline(outline) => {
                if !outline.elements().is_empty() {
                    path_ops(&mut self.content, outline);
                    self.content.push_str("f\n");
                }
                Ok(())
            }
            Mark::Item(item) => match item {
                Item::Fill(d) => self.fill(item, d, frame, scale),
                _ => self.raster(item, frame, scale, None),
            },
        }
    }

    fn fill(&mut self, item: &Item, d: &Drawable, frame: Rect, scale: f64) -> std::result::Result<(), String> {
        use std::fmt::Write as _;
        let Some((last, outer)) = d.clips.split_last() else { return Ok(()) };
        // An outline without a closed contour holds no area. As a clipping path it would have no operators, and
        // the fill would show unclipped.
        if d.clips.iter().any(|clip| glyphcraft_render::closed_contours(clip).elements().is_empty()) {
            return Ok(());
        }
        match d.leaf.solid() {
            Some([_, _, _, a]) if a <= 0.0 => {}
            Some([r, g, b, a]) => {
                self.content.push_str("q\n");
                for clip in outer {
                    path_ops(&mut self.content, clip);
                    self.content.push_str("W n\n");
                }
                let _ = writeln!(self.content, "{} {} {} rg", num(f64::from(r)), num(f64::from(g)), num(f64::from(b)));
                if a < 1.0 {
                    let state = self.alpha(a);
                    self.content.push_str(&state);
                }
                path_ops(&mut self.content, last);
                self.content.push_str("f\nQ\n");
            }
            None => {
                self.content.push_str("q\n");
                for clip in &d.clips {
                    path_ops(&mut self.content, clip);
                    self.content.push_str("W n\n");
                }
                self.raster(item, frame, scale, Some(&d.leaf))?;
                self.content.push_str("Q\n");
            }
        }
        Ok(())
    }
}

/// The file of the one page `parts` draws, `width` by `height` points.
pub fn pdf_document(parts: PdfParts, width: f64, height: f64) -> Vec<u8> {
    use std::fmt::Write as _;
    let mut resources = String::new();
    if !parts.images.is_empty() {
        resources.push_str("/XObject <<");
        for (i, n) in parts.images.iter().enumerate() {
            let _ = write!(resources, " /Im{i} {n} 0 R");
        }
        resources.push_str(" >> ");
    }
    if !parts.alphas.is_empty() {
        resources.push_str("/ExtGState <<");
        for (key, n) in &parts.alphas {
            let _ = write!(resources, " /A{key} {n} 0 R");
        }
        resources.push_str(" >> ");
    }
    let content = parts.content;
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << {resources}>> /Contents 4 0 R >>", num(width), num(height))
            .into_bytes(),
        pdf_stream("", content.as_bytes()),
    ];
    objects.extend(parts.objects);
    let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for o in offsets {
        let _ = writeln!(tail, "{o:010} 00000 n ");
    }
    let _ = writeln!(tail, "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF", objects.len() + 1);
    out.extend_from_slice(tail.as_bytes());
    out
}

/// What [`placed_pdf`] draws at one glyph origin, in font units.
pub enum PlacedArt<'a> {
    /// Filled black.
    Outline(&'a BezPath),
    /// Colour artwork, bottom first.
    Items(&'a [Item]),
    /// An image whose pixels (y up from its bottom left) `place` maps to font units.
    Bitmap { image: &'a glyphcraft_imagery::Rgba8, place: Affine },
}

/// Image pixels per point of the images in a [`placed_pdf`] page.
const PLACED_PIXELS_PER_POINT: f64 = 4.0;

/// A one-page PDF of `size` points with each glyph of `placed` (name, origin from the bottom left in points, drawing)
/// at `scale` points per font unit, marked with its name. A drawing placed more than once is drawn, and its images are
/// held, once: its operators are in font units around the glyph's origin.
pub fn placed_pdf(size: [f64; 2], scale: f64, placed: &[(&str, [f64; 2], PlacedArt)]) -> std::result::Result<Vec<u8>, String> {
    use std::fmt::Write as _;
    let mut parts = PdfParts::default();
    // The operators of each colour drawing, by where its pieces or pixels are kept and how it is placed.
    let mut made: HashMap<(usize, [u64; 6]), String> = HashMap::new();
    for (name, [x, y], art) in placed {
        let name: String = name.chars().filter(|c| c.is_ascii_graphic() && !matches!(c, '(' | ')' | '\\')).collect();
        let _ = writeln!(parts.content, "/Glyph << /Name ({name}) >> BDC\nq {s} 0 0 {s} {} {} cm", num(*x), num(*y), s = scale);
        let key = match art {
            PlacedArt::Outline(_) => None,
            PlacedArt::Items(items) => Some((items.as_ptr() as usize, [0; 6])),
            PlacedArt::Bitmap { image, place } => Some((std::ptr::from_ref(*image) as usize, place.as_coeffs().map(f64::to_bits))),
        };
        if let Some(again) = key.and_then(|key| made.get(&key)) {
            parts.content.push_str(again);
            parts.content.push_str("Q\nEMC\n");
            continue;
        }
        let start = parts.content.len();
        match art {
            PlacedArt::Outline(outline) => parts.mark(&Mark::Outline(outline), Rect::ZERO, 1.0)?,
            PlacedArt::Items(items) => {
                if let Some(frame) = artwork::bounds(items) {
                    let longest = frame.width().max(frame.height()).max(1.0);
                    let per_unit = (scale * PLACED_PIXELS_PER_POINT).min(f64::from(glyphcraft_render::MAX_SIDE - 1) / longest);
                    for item in *items {
                        parts.mark(&Mark::Item(item), frame, per_unit)?;
                    }
                }
            }
            PlacedArt::Bitmap { image, place } => {
                let pixels = image.pixels.as_chunks::<4>().0.iter().flat_map(|[r, g, b, a]| {
                    let over = |c: &u8| ((u32::from(*c) * u32::from(*a) + 127) / 255) as u8;
                    [over(r), over(g), over(b), *a]
                });
                let premultiplied =
                    glyphcraft_render::Image::from_rgba_premultiplied(image.width, image.height, pixels.collect()).map_err(|e| e.to_string())?;
                let c = place.as_coeffs();
                if c.iter().all(|v| v.is_finite()) {
                    let _ = writeln!(parts.content, "q {} {} {} {} {} {} cm", c[0], c[1], c[2], c[3], c[4], c[5]);
                    parts.image(&premultiplied, Rect::new(0.0, 0.0, f64::from(image.width), f64::from(image.height)))?;
                    parts.content.push_str("Q\n");
                }
            }
        }
        if let Some(key) = key {
            made.insert(key, parts.content.get(start..).unwrap_or_default().to_string());
        }
        parts.content.push_str("Q\nEMC\n");
    }
    Ok(pdf_document(parts, size[0], size[1]))
}
