//! An image file as pixels for the screen, read and decoded on a thread of its own, and small copies of it kept as textures.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use glyphcraft_kit::Cx;
use glyphcraft_kit::engine::color::AssetStore;
use glyphcraft_kit::engine::guard::catch_panic;
use glyphcraft_kit::engine::imagery::{self, ImageFormat, Rgba8};

/// The pixels a point of a PDF page gets.
const PDF: f64 = 4.0;
/// Most files read at a time: a large one takes half a gigabyte until it is made smaller.
const AT_ONCE: usize = 2;

/// What was found in a file. The size is the picture's own: its pixels, or the points of a PDF page.
pub enum Found {
    Pixels(Rgba8, [u32; 2]),
    /// A format that is kept but not drawn.
    Other(ImageFormat),
    Nothing,
}

/// A file as the asset store names it ([`AssetStore::on_layer`]), in the state of `version`, with no side longer than `side`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct File {
    pub font: u64,
    pub stored: String,
    pub version: Option<u64>,
    pub side: u32,
}

/// The texture of a file, and the size of the picture itself. `None` for a file that is not drawn.
pub type Drawn = Option<(TextureHandle, [u32; 2])>;

/// Files as textures. Those not seen for longest go first.
pub struct Pictures {
    kept: HashMap<File, (Drawn, u64)>,
    most: usize,
    reading: Vec<File>,
    /// What the threads found.
    found: Arc<Mutex<Vec<(File, Found)>>>,
}

impl Pictures {
    pub fn new(most: usize) -> Pictures {
        Pictures { kept: HashMap::new(), most, reading: Vec::new(), found: Arc::default() }
    }

    /// Takes in what the threads found: once in each frame.
    pub fn take_in(&mut self, ui: &Ui) {
        let now = ui.ctx().cumulative_frame_nr();
        for (file, found) in std::mem::take(&mut *self.found.lock().unwrap_or_else(PoisonError::into_inner)) {
            self.reading.retain(|one| *one != file);
            let drawn = match found {
                Found::Pixels(image, size) => {
                    let pixels = ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.pixels);
                    Some((ui.ctx().load_texture("picture file", pixels, TextureOptions::LINEAR), size))
                }
                Found::Other(_) | Found::Nothing => None,
            };
            if self.kept.len() >= self.most {
                let mut seen: Vec<u64> = self.kept.values().map(|(_, seen)| *seen).collect();
                seen.sort_unstable();
                // One that is in sight now would only be read again.
                let limit = seen.get(seen.len() / 4).copied().unwrap_or(0).min(now.saturating_sub(2));
                self.kept.retain(|_, (_, seen)| *seen > limit);
            }
            self.kept.insert(file, (drawn, now));
        }
    }

    /// Whether no file is being read.
    pub fn is_idle(&self) -> bool {
        self.reading.is_empty()
    }

    /// Whether `file` was read, also when it can't be drawn.
    pub fn is_known(&self, file: &File) -> bool {
        self.kept.contains_key(file)
    }

    /// The texture of `file`, and while that is not read the last one of an earlier state of it. Nothing is read.
    pub fn last(&self, file: &File) -> Drawn {
        let states = || self.kept.iter().filter(|(one, _)| one.font == file.font && one.stored == file.stored && one.side == file.side);
        let found = self.kept.get(file).or_else(|| states().map(|(_, kept)| kept).max_by_key(|(_, seen)| *seen));
        found.and_then(|(drawn, _)| drawn.clone())
    }

    /// [`Pictures::get`], which reads `file` only when it `reads`.
    pub fn get_if(&mut self, ui: &Ui, cx: &Cx<'_>, file: &File, reads: bool) -> Drawn {
        if reads || self.is_known(file) { self.get(ui, cx, file) } else { None }
    }

    /// The texture of `file`; `None` until it is read, which begins when few others are, and for one that is not drawn.
    pub fn get(&mut self, ui: &Ui, cx: &Cx<'_>, file: &File) -> Drawn {
        if let Some((drawn, seen)) = self.kept.get_mut(file) {
            *seen = ui.ctx().cumulative_frame_nr();
            return drawn.clone();
        }
        if self.reading.len() < AT_ONCE && !self.reading.contains(file) {
            self.reading.push(file.clone());
            let (found, ctx, file) = (Arc::clone(&self.found), ui.ctx().clone(), file.clone());
            cx.work(move |session, _, _| {
                let assets = session.assets();
                let keep = Arc::clone(&found);
                let (again, lost) = (ctx.clone(), file.clone());
                let work = move || {
                    let read = catch_panic(|| decoded(assets.as_ref(), &file.stored, file.side)).unwrap_or(Found::Nothing);
                    found.lock().unwrap_or_else(PoisonError::into_inner).push((file, read));
                    ctx.request_repaint();
                };
                if let Err(e) = std::thread::Builder::new().name("picture file".to_owned()).spawn(work) {
                    keep.lock().unwrap_or_else(PoisonError::into_inner).push((lost, Found::Nothing));
                    again.request_repaint();
                    return Some(format!("The picture could not be read: {e}"));
                }
                None
            });
        }
        None
    }
}

/// Reads the file; the limits on what is read are those of `imagery` and `io-pdf`.
pub fn decoded(assets: &dyn AssetStore, file: &str, side: u32) -> Found {
    let Ok(bytes) = assets.read(file) else { return Found::Nothing };
    let Ok(info) = imagery::sniff(&bytes) else { return Found::Nothing };
    if info.format == ImageFormat::Pdf {
        return page(&bytes, side);
    }
    if !info.format.decodable() {
        return Found::Other(info.format);
    }
    if bytes.len() > imagery::MAX_FILE_BYTES {
        return Found::Nothing;
    }
    match imagery::decode_rgba(&bytes, imagery::MAX_PIXELS) {
        Ok(image) => whole(image).map_or(Found::Nothing, |image| {
            let size = [image.width, image.height];
            Found::Pixels(shrunk(image, side), size)
        }),
        Err(_) => Found::Nothing,
    }
}

/// The first page of a PDF, whose size counts in points.
fn page(bytes: &[u8], side: u32) -> Found {
    let Ok((width, height)) = glyphcraft_io_pdf::page_size(bytes) else { return Found::Nothing };
    let points = |length: f64| length.round().clamp(1.0, f64::from(u32::MAX)) as u32;
    let fit = f64::from(side) / width.max(height);
    let scale = if fit.is_finite() && fit > 0.0 { PDF.min(fit) } else { return Found::Nothing };
    match glyphcraft_io_pdf::render_pdf(bytes, scale, u64::from(side) * u64::from(side)) {
        Ok(drawn) => whole(drawn.image).map_or(Found::Nothing, |image| Found::Pixels(shrunk(image, side), [points(width), points(height)])),
        Err(_) => Found::Nothing,
    }
}

/// The picture, when it has just the pixels its size says.
fn whole(image: Rgba8) -> Option<Rgba8> {
    let pixels = u64::from(image.width) * u64::from(image.height) * 4;
    (pixels > 0 && u64::try_from(image.pixels.len()).ok() == Some(pixels)).then_some(image)
}

/// Smaller by a whole factor, so that no side is longer than `side`: each pixel is the mean of a square.
fn shrunk(image: Rgba8, side: u32) -> Rgba8 {
    let by = image.width.max(image.height).div_ceil(side.max(1)) as usize;
    if by <= 1 {
        return image;
    }
    let (width, height) = (image.width as usize, image.height as usize);
    let (across, down) = (width.div_ceil(by), height.div_ceil(by));
    let mut pixels = Vec::with_capacity(across * down * 4);
    for top in (0..height).step_by(by) {
        for left in (0..width).step_by(by) {
            let (mut sum, mut count) = ([0u32; 4], 0u32);
            for y in top..(top + by).min(height) {
                let from = (y * width + left) * 4;
                let until = (y * width + (left + by).min(width)) * 4;
                for pixel in image.pixels.get(from..until).unwrap_or_default().chunks_exact(4) {
                    for (sum, part) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(*part);
                    }
                    count += 1;
                }
            }
            pixels.extend(sum.map(|sum| sum.checked_div(count).and_then(|mean| u8::try_from(mean).ok()).unwrap_or(0)));
        }
    }
    let smaller = |length: usize| u32::try_from(length).unwrap_or(u32::MAX);
    Rgba8 { width: smaller(across), height: smaller(down), pixels }
}
