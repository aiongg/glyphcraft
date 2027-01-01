//! Part of `cmd::image`: what more than one area uses of it.

use glyphcraft_color::AssetStore;
use glyphcraft_geom::{Point, Rect, Shape as _, Vec2};
use glyphcraft_imagery::{self as imagery, ImageFormat};
use glyphcraft_model::{Image, Layer, LayerSide, MAX_COORDINATE, Transform};

use super::common::in_range;
use super::*;
use crate::EngineError;
use crate::params::{Params, Targets};

/// Pixels per point a placed PDF's page is drawn at by [`decode_pixels`], before it is lowered to
/// fit the caller's pixel budget.
pub(crate) const PDF_PIXELS_PER_POINT: f64 = 4.0;

// ── addressing ──────────────────────────────────────────────────────────────────────────────────

/// The image a command addresses on `layer`.
pub fn image_of(layer: &Layer, side: LayerSide) -> Option<&Image> {
    layer.image_on(side)
}

/// Where the addressed image is stored, for placing or editing it.
pub fn image_slot(layer: &mut Layer, side: LayerSide) -> &mut Option<Image> {
    match side {
        LayerSide::Foreground | LayerSide::Mask => &mut layer.info.image,
        LayerSide::Background | LayerSide::BackgroundMask => &mut layer.info.background.get_or_insert_with(Default::default).image,
    }
}

pub fn no_image(p: &Params, t: &Targets) -> EngineError {
    let side = if !t.side.of_image().is_outline() { " background" } else { "" };
    p.bad(format!("layer `{}` of glyph `{}` has no{side} image", t.layer.as_deref().unwrap_or_default(), t.glyph))
}

pub fn locked(p: &Params, t: &Targets) -> EngineError {
    p.bad(format!("the image on glyph `{}` is locked: unlock it first", t.glyph))
}

/// The addressed image as it is now, refused when the layer has none.
pub fn current<'f>(s: &'f Session, p: &Params, t: &Targets) -> Result<&'f Image> {
    let r = t.resolve(s.font()?)?;
    image_of(r.layer, t.side).ok_or_else(|| no_image(p, t))
}

/// What the asset store takes for the file of the addressed image; `None` without an image or a file.
pub fn file_of(s: &Session, t: &Targets) -> Result<Option<String>> {
    let layer = t.resolve(s.font()?)?.layer;
    let path = image_of(layer, t.side).and_then(|image| image.path.as_deref());
    Ok(path.map(|path| s.assets().on_layer(&layer.master, path).into_owned()))
}

// ── the file behind an image ────────────────────────────────────────────────────────────────────

/// What the image file says about itself.
pub struct Probe {
    pub resolved: bool,
    pub format: ImageFormat,
    /// The pixel size, when the header states one.
    pub pixels: Option<(u32, u32)>,
    pub problem: Option<String>,
}

pub fn probe(store: &dyn AssetStore, path: Option<&str>) -> Probe {
    probe_page(store, path, 1)
}

/// [`probe`], with the size of page `page` of a PDF.
pub fn probe_page(store: &dyn AssetStore, path: Option<&str>, page: u32) -> Probe {
    let Some(path) = path else {
        return Probe { resolved: false, format: ImageFormat::Other, pixels: None, problem: Some("the image names no file".into()) };
    };
    let guess = ImageFormat::from_extension(path);
    match store.read(path) {
        Err(e) => Probe { resolved: false, format: guess, pixels: None, problem: Some(e.to_string()) },
        Ok(bytes) => match imagery::sniff(&bytes) {
            Err(e) => Probe { resolved: true, format: guess, pixels: None, problem: Some(e.to_string()) },
            Ok(info) if info.format == ImageFormat::Pdf => match pdf_page_size(&bytes, page) {
                Ok(size) => Probe { resolved: true, format: info.format, pixels: Some(size), problem: None },
                Err(e) => Probe { resolved: true, format: info.format, pixels: None, problem: Some(e) },
            },
            Ok(info) => {
                let pixels = (info.width > 0 && info.height > 0).then_some((info.width, info.height));
                let problem = (!info.format.decodable())
                    .then(|| format!("{} images are kept as references and not drawn", format_name(info.format).to_uppercase()));
                Probe { resolved: true, format: info.format, pixels, problem }
            }
        },
    }
}

/// A PDF's first page size in whole points, the size Edit View draws it at: what a PDF has in
/// place of a pixel size.
pub fn pdf_size(bytes: &[u8]) -> std::result::Result<(u32, u32), String> {
    pdf_page_size(bytes, 1)
}

/// [`pdf_size`] of page `page`, from 1.
pub fn pdf_page_size(bytes: &[u8], page: u32) -> std::result::Result<(u32, u32), String> {
    let size = if page <= 1 { glyphcraft_io_pdf::page_size(bytes) } else { glyphcraft_io_pdf::page_size_at(bytes, page as usize - 1) };
    let (w, h) = size.map_err(|e| no_page(&e, page).unwrap_or_else(|| format!("the PDF page cannot be read: {e}")))?;
    let side = |v: f64| v.round().clamp(1.0, f64::from(u32::MAX)) as u32;
    Ok((side(w), side(h)))
}

/// What to say where a PDF has pages, but not as many.
fn no_page(e: &glyphcraft_io_pdf::PdfError, page: u32) -> Option<String> {
    (page > 1 && *e == glyphcraft_io_pdf::PdfError::NoPage).then(|| format!("the PDF has no page {page}"))
}

pub fn format_name(f: ImageFormat) -> &'static str {
    match f {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpeg",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Pdf => "pdf",
        ImageFormat::Psd => "psd",
        ImageFormat::Svg => "svg",
        ImageFormat::Other => "other",
    }
}

/// The pixel size of the image file `bytes` (a PDF's first page in points), and its size as [`file_size`] gives it.
pub fn sizes_of(bytes: &[u8]) -> (Option<(u32, u32)>, Option<(f64, f64)>) {
    let wide = |(w, h): (u32, u32)| (f64::from(w), f64::from(h));
    match imagery::sniff(bytes) {
        Ok(info) if info.format == ImageFormat::Pdf => {
            let size = pdf_size(bytes).ok();
            (size, size.map(wide))
        }
        Ok(info) if info.format == ImageFormat::Svg => (None, viewport(bytes)),
        Ok(info) => {
            let size = (info.width > 0 && info.height > 0).then_some((info.width, info.height));
            (size, size.map(wide))
        }
        Err(_) => (None, None),
    }
}

fn viewport(svg: &[u8]) -> Option<(f64, f64)> {
    let side = |v: f64| v.is_finite() && v > 0.0;
    glyphcraft_color::svg_draw::viewport(svg).ok().filter(|(w, h)| side(*w) && side(*h))
}

/// The width and height of the file at `path` in the units an image's transform scales: its pixels (a PDF's first page
/// in points), or those of an SVG file's viewport. The one size of an image file: its box, crop and reported size all
/// come from here.
pub fn file_size(s: &Session, path: Option<&str>) -> Option<(f64, f64)> {
    page_size(s, path, 1)
}

/// [`file_size`] of page `page` of a PDF.
pub fn page_size(s: &Session, path: Option<&str>, page: u32) -> Option<(f64, f64)> {
    let store = s.assets();
    let found = probe_page(store.as_ref(), path, page);
    if found.format != ImageFormat::Svg || !found.resolved {
        return found.pixels.map(|(w, h)| (f64::from(w), f64::from(h)));
    }
    viewport(&store.read(path?).ok()?)
}

// ── the image as a target of other commands ─────────────────────────────────────────────────────

/// Whether the command's `image` flag adds the layer's placed image (on the addressed side) to
/// its targets.
pub fn targeted(p: &Params) -> Result<bool> {
    p.bool_or("image", false)
}

/// The addressed side's placed image, for another command to change: refused when the layer has
/// none or it is locked.
pub fn target_mut<'l>(p: &Params, t: &Targets, layer: &'l mut Layer) -> Result<&'l mut Image> {
    let id = layer.id.clone();
    let image = layer.image_on_mut(t.side);
    let side = if !t.side.of_image().is_outline() { " background" } else { "" };
    let image = image.ok_or_else(|| p.bad(format!("layer `{}` of glyph `{}` has no{side} image", id, t.glyph)))?;
    if image.locked {
        return Err(locked(p, t));
    }
    Ok(image)
}

/// Moves the addressed image by `d` font units, keeping the form its transform is stored in.
pub fn move_by(p: &Params, t: &Targets, layer: &mut Layer, d: Vec2) -> Result<()> {
    let image = target_mut(p, t, layer)?;
    let moved = match image.transform {
        Transform::Decomposed { pos, scale, angle, slant } => Transform::Decomposed { pos: (pos.0 + d.x, pos.1 + d.y), scale, angle, slant },
        Transform::Matrix([a, b, c, dd, e, f]) => Transform::Matrix([a, b, c, dd, e + d.x, f + d.y]),
    };
    let [.., e, f] = moved.affine().as_coeffs();
    if !(in_range(e) && in_range(f)) {
        return Err(p.bad(format!("the move takes the image beyond ±{MAX_COORDINATE}")));
    }
    image.place(moved);
    Ok(())
}

/// Removes the addressed image from the layer.
pub fn remove(p: &Params, t: &Targets, layer: &mut Layer) -> Result<()> {
    target_mut(p, t, layer)?;
    match t.side.of_image() {
        LayerSide::Foreground | LayerSide::Mask => layer.info.image = None,
        LayerSide::Background | LayerSide::BackgroundMask => {
            if let Some(b) = layer.info.background.as_mut() {
                b.image = None;
            }
        }
    }
    Ok(())
}

/// The box, in font units, of the addressed image's shown part (by its mask or crop, else the whole image):
/// what a box origin of a transformation is measured on. Without a pixel size, the image's
/// position alone. Refused when the layer has no image or it is locked.
pub fn shown_box(s: &Session, p: &Params, t: &Targets) -> Result<Rect> {
    let image = current(s, p, t)?;
    if image.locked {
        return Err(locked(p, t));
    }
    if let Some(mask) = image.mask.as_ref().and_then(|mask| mask.outline()) {
        return Ok(mask.bounding_box());
    }
    let affine = image.transform.affine();
    let Some((pw, ph)) = page_size(s, file_of(s, t)?.as_deref(), image.page.unwrap_or(1)) else {
        let at = affine * Point::ZERO;
        return Ok(Rect::from_points(at, at));
    };
    let [x, y, w, h] = image.crop.unwrap_or([0.0, 0.0, pw, ph]);
    let [a, b, c, d] = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(u, v)| affine * Point::new(u, v));
    Ok(Rect::from_points(a, c).union_pt(b).union_pt(d))
}

/// A placed image's file decoded to pixels, rows top to bottom.
pub struct Decoded {
    pub image: imagery::Rgba8,
    /// Units of the image's own space one pixel spans: 1 for pixel formats; for a PDF, whose
    /// units are points, the inverse of the resolution the page was drawn at.
    pub units_per_pixel: f64,
}

/// `bytes` decoded within `max_pixels`: PNG, JPEG and TIFF through `glyphcraft_imagery`; a PDF's
/// first page drawn by `glyphcraft_io_pdf` at [`PDF_PIXELS_PER_POINT`], or lower when the page
/// would take more than `max_pixels`.
pub fn decode_pixels(bytes: &[u8], max_pixels: u64) -> std::result::Result<Decoded, String> {
    decode_page(bytes, 1, max_pixels)
}

/// [`decode_pixels`] of page `page`, from 1, of a PDF. Any other file has one.
pub fn decode_page(bytes: &[u8], page: u32, max_pixels: u64) -> std::result::Result<Decoded, String> {
    let info = imagery::sniff(bytes).map_err(|e| e.to_string())?;
    if info.format != ImageFormat::Pdf {
        let image = imagery::decode_rgba(bytes, max_pixels).map_err(|e| e.to_string())?;
        return Ok(Decoded { image, units_per_pixel: 1.0 });
    }
    let index = page.saturating_sub(1) as usize;
    let drawn = glyphcraft_io_pdf::render_pdf_page(bytes, index, PDF_PIXELS_PER_POINT, max_pixels);
    let drawn = drawn.map_err(|e| no_page(&e, page).unwrap_or_else(|| format!("the PDF page cannot be drawn: {e}")))?;
    let ppp = drawn.pixels_per_point;
    if !(ppp.is_finite() && ppp > 0.0) || drawn.image.width == 0 || drawn.image.height == 0 {
        return Err("the PDF page has no size to draw".into());
    }
    Ok(Decoded { image: drawn.image, units_per_pixel: 1.0 / ppp })
}
