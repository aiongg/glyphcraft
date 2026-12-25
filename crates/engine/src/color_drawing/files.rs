//! The files colour glyphs draw from, read once per document: iColor images decoded, svg files turned into outlines,
//! pattern images decoded. Each is kept with the version its file had and read again when that is another one, so the
//! store that is handed in decides when the disk is asked ([`crate::kept_files`]).

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glyphcraft_color::AssetStore;
use glyphcraft_color::svg_draw::{self, SvgShape};
use glyphcraft_geom::Affine;
use glyphcraft_imagery::{self as imagery, Rgba8};
use glyphcraft_model::{Family, ShapeAttrs};
use glyphcraft_render::color::artwork::{Item, Pattern};

use super::Content;

/// Most files kept; past it the cache empties.
pub const MAX_COLOR_FILES: usize = 512;
/// Most bytes of decoded pixels kept; past it the cache empties.
pub const MAX_COLOR_FILE_BYTES: usize = 256 << 20;
/// Most bytes of decoded pixels the colour drawings of one line or page hold together ([`Held`]).
pub const MAX_HELD_BYTES: usize = 256 << 20;
/// Most pixels an iColor image or a pattern image is decoded to.
pub const MAX_COLOR_IMAGE_PIXELS: u64 = 1 << 24;
/// Longest side of an iColor image as a texture; a larger image is drawn from a smaller copy.
pub const MAX_BITMAP_SIDE: u32 = 4096;
/// The shape attribute that names a path's pattern image (the attributes commands' key).
pub const PATTERN_IMAGE_KEY: &str = "patternImage";

/// An iColor image ready to draw: its pixels (straight RGBA, rows top to bottom), and how many pixels of the file
/// each pixel spans, across and down (1 unless the file was larger than [`MAX_BITMAP_SIDE`]).
#[derive(Clone, Debug)]
pub struct Bitmap {
    pub image: Arc<Rgba8>,
    pub step: (f64, f64),
    /// Tells this image from every other one decoded ([`next_serial`]).
    pub serial: u64,
}

/// A number for a decoded image that no other gets, unlike its place in memory, which a later image can have.
pub fn next_serial() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// What was made of a file, and the version the file had before it was read; `None`: it was missing.
struct Read<T> {
    version: Option<u64>,
    made: T,
}

#[derive(Default)]
pub struct ColorFiles {
    doc: Option<u64>,
    bitmaps: HashMap<String, Read<Option<Bitmap>>>,
    #[allow(clippy::type_complexity)]
    svgs: HashMap<(String, [u64; 6]), Read<Arc<Vec<SvgShape>>>>,
    patterns: HashMap<String, Read<Option<Pattern>>>,
    bytes: usize,
}

/// What `kept` has for `key` while the file is at `version`. An entry of another version goes, and `size` of it with it.
fn current<K: Hash + Eq, T: Clone>(
    kept: &mut HashMap<K, Read<T>>,
    key: &K,
    version: Option<u64>,
    bytes: &mut usize,
    size: impl Fn(&T) -> usize,
) -> Option<T> {
    let read = kept.get(key)?;
    if read.version == version {
        return Some(read.made.clone());
    }
    *bytes = bytes.saturating_sub(size(&read.made));
    kept.remove(key);
    None
}

fn bitmap_size(bitmap: &Option<Bitmap>) -> usize {
    bitmap.as_ref().map_or(0, |b| b.image.pixels.len())
}

fn pattern_size(pattern: &Option<Pattern>) -> usize {
    pattern.as_ref().map_or(0, |p| p.image.pixels.len())
}

impl ColorFiles {
    /// Empties the cache when `doc` is another document than the one it was filled for.
    pub fn follow(&mut self, doc: Option<u64>) {
        if self.doc != doc {
            *self = ColorFiles { doc, ..ColorFiles::default() };
        }
    }

    /// Makes room for `size` more bytes and one more file.
    fn room(&mut self, size: usize) {
        let files = self.bitmaps.len() + self.svgs.len() + self.patterns.len();
        if files >= MAX_COLOR_FILES || self.bytes.saturating_add(size) > MAX_COLOR_FILE_BYTES {
            let doc = self.doc;
            *self = ColorFiles { doc, ..ColorFiles::default() };
        }
        self.bytes = self.bytes.saturating_add(size);
    }

    /// The iColor image at `path`; `None` when it cannot be read or decoded.
    pub fn bitmap(&mut self, assets: &dyn AssetStore, path: &str) -> Option<Bitmap> {
        let (key, version) = (path.to_string(), assets.version(path));
        if let Some(found) = current(&mut self.bitmaps, &key, version, &mut self.bytes, bitmap_size) {
            return found;
        }
        let decoded = assets.read(path).ok().and_then(|b| imagery::decode_rgba(&b, MAX_COLOR_IMAGE_PIXELS).ok()).and_then(fit);
        self.room(bitmap_size(&decoded));
        self.bitmaps.insert(key, Read { version, made: decoded.clone() });
        decoded
    }

    /// The outlines of the svg file at `path` placed by `place`; empty when it cannot be read.
    pub fn svg(&mut self, assets: &dyn AssetStore, path: &str, place: Affine) -> Arc<Vec<SvgShape>> {
        let key = (path.to_string(), place.as_coeffs().map(f64::to_bits));
        let version = assets.version(path);
        if let Some(found) = current(&mut self.svgs, &key, version, &mut self.bytes, |_| 0) {
            return found;
        }
        let shapes = Arc::new(assets.read(path).ok().and_then(|b| svg_draw::shapes(&b, place).ok()).unwrap_or_default());
        self.room(0);
        self.svgs.insert(key, Read { version, made: Arc::clone(&shapes) });
        shapes
    }

    /// The pattern image a path's attributes name, straight pixels as decoded, one image pixel per font unit; `None`
    /// when they name none or it cannot be read (a PDF pattern is drawn by image export only).
    pub fn pattern(&mut self, assets: &dyn AssetStore, attrs: &ShapeAttrs) -> Option<Pattern> {
        let file = attrs.extra.get(Family::Native, PATTERN_IMAGE_KEY)?.as_str()?.trim();
        if file.is_empty() {
            return None;
        }
        let (key, version) = (file.to_string(), assets.version(file));
        if let Some(known) = current(&mut self.patterns, &key, version, &mut self.bytes, pattern_size) {
            return known;
        }
        let pattern = assets.read(file).ok().and_then(|b| imagery::decode_rgba(&b, MAX_COLOR_IMAGE_PIXELS).ok()).filter(whole).map(|image| Pattern {
            image: Arc::new(image),
            unit: 1.0,
            serial: next_serial(),
        });
        self.room(pattern_size(&pattern));
        self.patterns.insert(key, Read { version, made: pattern.clone() });
        pattern
    }
}

/// Counts the pixels that the drawings kept for one line or page hold, each image once.
#[derive(Debug)]
pub struct Held {
    images: HashSet<usize>,
    left: usize,
}

impl Default for Held {
    fn default() -> Self {
        Held::up_to(MAX_HELD_BYTES)
    }
}

impl Held {
    /// Room for `bytes` of decoded pixels.
    pub fn up_to(bytes: usize) -> Held {
        Held { images: HashSet::new(), left: bytes }
    }

    /// Whether `content` fits beside what was taken before; it is counted when it does. The caller keeps what it takes.
    pub fn take(&mut self, content: &Content) -> bool {
        let mut found: Vec<&Arc<Rgba8>> = match content {
            Content::Bitmap { bitmap, .. } => vec![&bitmap.image],
            Content::Items(items) => {
                items.iter().filter_map(|i| if let Item::Pattern { pattern, .. } = i { Some(&pattern.image) } else { None }).collect()
            }
        };
        found.sort_by_key(|image| kept_at(image));
        found.dedup_by_key(|image| kept_at(image));
        found.retain(|image| !self.images.contains(&kept_at(image)));
        let size = found.iter().fold(0usize, |sum, image| sum.saturating_add(image.pixels.len()));
        let Some(left) = self.left.checked_sub(size) else { return false };
        self.left = left;
        self.images.extend(found.into_iter().map(kept_at));
        true
    }
}

/// Tells one image from another while both are kept.
fn kept_at(image: &Arc<Rgba8>) -> usize {
    Arc::as_ptr(image) as usize
}

/// Whether `image` has pixels and exactly `width × height` of them.
fn whole(image: &Rgba8) -> bool {
    let expected = u64::from(image.width) * u64::from(image.height) * 4;
    image.width > 0 && image.height > 0 && u64::try_from(image.pixels.len()).ok() == Some(expected)
}

/// `image` as an iColor bitmap, shrunk by nearest pixels to [`MAX_BITMAP_SIDE`] on its longer side.
fn fit(image: Rgba8) -> Option<Bitmap> {
    if !whole(&image) {
        return None;
    }
    let (w, h) = (image.width, image.height);
    if w <= MAX_BITMAP_SIDE && h <= MAX_BITMAP_SIDE {
        return Some(Bitmap { image: Arc::new(image), step: (1.0, 1.0), serial: next_serial() });
    }
    let k = f64::from(w.max(h)) / f64::from(MAX_BITMAP_SIDE);
    let (nw, nh) = (((f64::from(w) / k).floor() as u32).max(1), ((f64::from(h) / k).floor() as u32).max(1));
    let mut pixels = Vec::with_capacity(nw as usize * nh as usize * 4);
    for y in 0..nh {
        let sy = ((f64::from(y) + 0.5) * f64::from(h) / f64::from(nh)) as usize;
        for x in 0..nw {
            let sx = ((f64::from(x) + 0.5) * f64::from(w) / f64::from(nw)) as usize;
            let at = (sy.min(h as usize - 1) * w as usize + sx.min(w as usize - 1)) * 4;
            pixels.extend_from_slice(image.pixels.get(at..at + 4).unwrap_or(&[0, 0, 0, 0]));
        }
    }
    let step = (f64::from(w) / f64::from(nw), f64::from(h) / f64::from(nh));
    Some(Bitmap { image: Arc::new(Rgba8 { width: nw, height: nh, pixels }), step, serial: next_serial() })
}
