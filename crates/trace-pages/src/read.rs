//! A file as a page to read: its ink, and a small picture of it for the list.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Color32, ColorImage};
use glyphcraft_imagery::{MAX_FILE_BYTES, MAX_PIXELS, Rgba8, decode_rgba, sniff};
use glyphcraft_io_pdf::{MAX_PDF_BYTES, PdfError, looks_like_pdf, render_pdf_page};
use glyphcraft_kit::engine::cmd::image::PDF_PIXELS_PER_POINT;
use glyphcraft_scan::Picture;

/// The longer side of the small picture, in pixels.
const SMALL: u32 = 260;

/// A page of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub file: PathBuf,
    /// The page of a PDF, from 0.
    pub index: usize,
}

impl Source {
    pub fn name(&self) -> String {
        let name = self.file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if self.index == 0 { name } else { format!("{name}, page {}", self.index + 1) }
    }
}

pub struct Scanned {
    pub picture: Arc<Picture>,
    pub small: Arc<ColorImage>,
    /// The size of a pixel in the units of the file: pixels, or points of a PDF.
    pub unit: f64,
    /// The file may have another page after this one.
    pub more: bool,
}

/// `None` past the last page of a PDF.
pub fn read(source: &Source) -> Result<Option<Scanned>, String> {
    let bytes = bytes(&source.file)?;
    let pdf = looks_like_pdf(&bytes);
    let (image, unit) = if pdf {
        // As it is drawn behind a letter: pixel for pixel the same.
        match render_pdf_page(&bytes, source.index, PDF_PIXELS_PER_POINT, MAX_PIXELS) {
            Ok(page) => (page.image, page.pixels_per_point.recip()),
            Err(PdfError::NoPage) if source.index > 0 => return Ok(None),
            Err(e) => return Err(e.to_string()),
        }
    } else {
        if !sniff(&bytes).is_ok_and(|info| info.format.decodable()) {
            return Err("this is no PNG, JPEG, TIFF, PSD or PDF".to_owned());
        }
        (decode_rgba(&bytes, MAX_PIXELS).map_err(|e| e.to_string())?, 1.0)
    };
    let picture = ink(&image).map_err(|e| e.to_string())?;
    Ok(Some(Scanned { picture: Arc::new(picture), small: Arc::new(small(&image)), unit, more: pdf }))
}

fn bytes(file: &Path) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    let is_pdf = file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("pdf"));
    let most = if is_pdf { MAX_PDF_BYTES } else { MAX_FILE_BYTES };
    if size > most as u64 {
        return Err(format!("the file is larger than {} MB", most >> 20));
    }
    std::fs::read(file).map_err(|e| e.to_string())
}

/// The channels of a pixel on white paper.
fn on_white(pixel: &[u8]) -> [u32; 3] {
    let &[r, g, b, a] = pixel else { return [255; 3] };
    let a = u32::from(a);
    [r, g, b].map(|c| (u32::from(c) * a + 255 * (255 - a)) / 255)
}

fn ink(image: &Rgba8) -> Result<Picture, glyphcraft_scan::Error> {
    let dark = |pixel: &[u8]| {
        let [r, g, b] = on_white(pixel);
        255 - ((77 * r + 150 * g + 29 * b) >> 8).min(255) as u8
    };
    Picture::new(image.width, image.height, image.pixels.chunks_exact(4).map(dark).collect())
}

fn small(image: &Rgba8) -> ColorImage {
    let step = image.width.max(image.height).div_ceil(SMALL).max(1) as usize;
    let (width, height) = (image.width as usize, image.height as usize);
    let (w, h) = ((width / step).max(1), (height / step).max(1));
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut count) = ([0_u32; 3], 0_u32);
            for row in (y * step..((y + 1) * step).min(height)).step_by(1 + step / 4) {
                let from = 4 * (row * width + x * step);
                let to = 4 * (row * width + ((x + 1) * step).min(width));
                for pixel in image.pixels.get(from..to).unwrap_or_default().chunks_exact(4) {
                    for (sum, c) in sum.iter_mut().zip(on_white(pixel)) {
                        *sum += c;
                    }
                    count += 1;
                }
            }
            let [r, g, b] = sum.map(|c| (c / count.max(1)).min(255) as u8);
            pixels.push(Color32::from_rgb(r, g, b));
        }
    }
    ColorImage::new([w, h], pixels)
}
