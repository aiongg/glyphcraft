//! A file as a page to read: its ink, and a small picture of it for the list.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Color32, ColorImage};
use glyphcraft_imagery::{MAX_PIXELS, Rgba8, decode_rgba, most_bytes, sniff};
use glyphcraft_io_pdf::{PdfError, looks_like_pdf, render_pdf_page};
use glyphcraft_kit::engine::assets::normalize;
use glyphcraft_kit::engine::links::sum_of;
use glyphcraft_kit::engine::scan_view::PDF_PIXELS_PER_POINT;
use glyphcraft_kit::{Label, fill, own};
use glyphcraft_scan::Picture;
use glyphcraft_widgets::files_in::Kept;

/// The longer side of the small picture, in pixels.
const SMALL: u32 = 260;

/// A page of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub file: PathBuf,
    /// The page of a PDF, from 0.
    pub index: usize,
    /// What is in the file, when the font holds it itself.
    pub held: Option<Arc<[u8]>>,
}

impl Source {
    pub fn of(kept: &Kept) -> Source {
        Source { file: kept.file.clone(), index: kept.index, held: kept.held.clone() }
    }

    /// Whether both are one page of one file.
    pub fn is(&self, other: &Source) -> bool {
        let whole = |file: &Path| std::path::absolute(file).ok().and_then(|file| normalize(&file));
        self.index == other.index && (self.file == other.file || whole(&self.file).is_some_and(|file| Some(file) == whole(&other.file)))
    }

    /// In English, for the messages that are kept.
    pub fn name(&self) -> String {
        self.label().english().to_owned()
    }

    pub fn label(&self) -> Label<'static> {
        let name = self.file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if self.index == 0 { own(name) } else { fill!("{name}, page {number}", name, number = self.index + 1) }
    }
}

pub struct Scanned {
    pub picture: Arc<Picture>,
    pub small: Arc<ColorImage>,
    /// The size of a pixel in the units of the file: pixels, or points of a PDF.
    pub unit: f64,
    /// The checksum of the file.
    pub sum: Arc<str>,
    /// The file may have another page after this one.
    pub more: bool,
}

/// `None` past the last page of a PDF.
pub fn read(source: &Source) -> Result<Option<Scanned>, String> {
    if source.file.to_str().is_none() {
        return Err("the name of the file or of a folder it is in is not in UTF-8".to_owned());
    }
    let bytes: Arc<[u8]> = match &source.held {
        Some(held) => Arc::clone(held),
        None => bytes(&source.file)?.into(),
    };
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
    Ok(Some(Scanned { picture: Arc::new(picture), small: Arc::new(small(&image)), unit, sum: sum_of(&bytes).into(), more: pdf }))
}

fn bytes(file: &Path) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    let most = most_bytes(&file.to_string_lossy());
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
