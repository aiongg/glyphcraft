//! The image files a font links to: which images name which file, what each file is, and what an image remembers of its file.
//!
//! - An image remembers the size and the checksum its file had when it was placed, relinked or updated ([`Linked`]), because
//!   its crop and scale count that file's pixels. A file that is another one now has changed; [`refit`] gives the image the
//!   same place and size on the letter with it. Only native files and UFOs keep the record. For an image without one the
//!   session takes the file as it first saw it.
//! - A font in a single file can hold copies of its images ([`PACKED`]): in [`Font::files`], where every edit, Undo step and
//!   document shares the bytes. A save in a form that has a folder for images moves them there, and a folder saved as a single
//!   file takes its `images/` in ([`pack_folder`]).
//! - What is asked of a file is kept by its version ([`KeptFacts`]), so that a list of 40 scans reads each once.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use glyphcraft_color::{AssetError, AssetStore, MAX_ASSET_BYTES};
use glyphcraft_imagery::{ImageFormat, MAX_PIXELS, MAX_SIDE};
use glyphcraft_model::plist::{Dict, Number, Value as Plist};
use glyphcraft_model::{Family, FileStore, Font, Image, Layer, Renamed, Shape, Transform};
use sha2::{Digest as _, Sha256};

use crate::image_carry::{KEYED, name_parts, numbered};
use crate::{Result, Session};

/// What the paths of the images a font holds itself start with: both in [`Image::path`] and in [`Font::files`].
pub const PACKED: &str = "packed images/";
/// What the path of an image starts with whose file did not come along into the font: no file is there, and it shows as missing.
const LEFT: &str = "missing images/";
/// On a copied image, the checksum of the file the font it comes from holds for it.
const HELD: &str = "held";
/// Most bytes of one image a font holds: a larger file is not read either.
pub const MAX_PACKED_ONE: usize = MAX_ASSET_BYTES;
/// Most bytes of all images a font holds. In the file they take a third more.
pub const MAX_PACKED: usize = 512 << 20;
/// The key of [`Linked`] among an image's own.
pub const LINKED: &str = "linked";
/// How far the proportions of two files may differ for the same page scanned again.
const SAME_PROPORTIONS: f64 = 0.01;
/// Most files whose state is kept.
const MAX_KEPT: usize = 20_000;

// ── what an image remembers of its file ─────────────────────────────────────────────────────────

/// A file as it was when an image was fitted to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Linked {
    /// In the units of the image's transform and crop ([`crate::cmd::image::file_size`]).
    pub size: Option<(f64, f64)>,
    pub bytes: u64,
    pub sum: String,
}

impl Linked {
    pub fn of(image: &Image) -> Option<Linked> {
        let record = image.extra.get(Family::Native, LINKED)?.as_dict()?;
        let number = |key: &str| record.get(key).and_then(Plist::as_num).map(|n| n.as_f64()).filter(|n| n.is_finite() && *n > 0.0);
        let sum = record.get("sum")?.as_str()?.to_owned();
        Some(Linked { size: number("width").zip(number("height")), bytes: number("bytes").unwrap_or(0.0) as u64, sum })
    }

    pub fn keep(&self, image: &mut Image) {
        let mut record = Dict::new();
        if let Some((width, height)) = self.size
            && let (Some(width), Some(height)) = (Number::float(width), Number::float(height))
        {
            record.insert("width", Plist::Number(width));
            record.insert("height", Plist::Number(height));
        }
        record.insert("bytes", Plist::Number(Number::int(i64::try_from(self.bytes).unwrap_or(i64::MAX))));
        record.insert("sum", Plist::String(self.sum.as_str().into()));
        image.extra.insert(Family::Native, LINKED, Plist::Dict(record));
    }

    /// The record of a file that holds `bytes`.
    pub fn of_bytes(bytes: &[u8]) -> Linked {
        Linked { size: crate::cmd::image::sizes_of(bytes).1, bytes: bytes.len() as u64, sum: sum_of(bytes) }
    }

    /// Whether the file is the same one. Its size is no part of it: a later build may measure a kind this one doesn't.
    pub fn same(&self, other: &Linked) -> bool {
        self.sum == other.sum
    }
}

/// Fits `image`, whose crop and scale count the pixels of a file of the size `old`, to one of the size `new`: the same part of
/// the page stays at the same place on the letter. When the proportions differ it keeps its width and its lower left corner, and
/// nothing is stretched. Without a size there is nothing to go by, and the numbers stay. False when the crop lies outside the
/// new file: the whole image shows then.
pub fn refit(image: &mut Image, old: Option<(f64, f64)>, new: Option<(f64, f64)>) -> bool {
    let Some((width, height)) = new.filter(|(w, h)| *w > 0.0 && *h > 0.0) else { return true };
    if let Some((was_wide, was_high)) = old.filter(|(w, h)| *w > 0.0 && *h > 0.0) {
        let (x, mut y) = (was_wide / width, was_high / height);
        if (x / y - 1.0).abs() > SAME_PROPORTIONS {
            y = x;
        }
        if x != 1.0 || y != 1.0 {
            match &mut image.transform {
                Transform::Decomposed { scale, .. } => *scale = (scale.0 * x, scale.1 * y),
                Transform::Matrix([a, b, c, d, ..]) => (*a, *b, *c, *d) = (*a * x, *b * x, *c * y, *d * y),
            }
            image.crop = image.crop.map(|[left, bottom, wide, high]| [left / x, bottom / y, wide / x, high / y]);
        }
    }
    let Some([left, bottom, wide, high]) = image.crop else { return true };
    let (from, to) = ((left.max(0.0), bottom.max(0.0)), ((left + wide).min(width), (bottom + high).min(height)));
    let crop = [from.0, from.1, to.0 - from.0, to.1 - from.1];
    let inside = crop.iter().all(|v| v.is_finite()) && to.0 - from.0 > 0.0 && to.1 - from.1 > 0.0;
    image.crop = inside.then_some(crop);
    inside
}

// ── what a file is ──────────────────────────────────────────────────────────────────────────────

/// Why an image file is not drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Missing,
    /// It is there, and is no image or a damaged one.
    Unreadable,
    /// It has more bytes or pixels than are read.
    TooLarge,
}

#[derive(Clone, Debug)]
pub struct Facts {
    pub format: ImageFormat,
    pub pixels: Option<(u32, u32)>,
    /// `None` when its bytes were not read.
    pub linked: Option<Linked>,
    pub trouble: Option<(Trouble, String)>,
}

impl Facts {
    fn failed(path: &str, trouble: Trouble, why: String) -> Facts {
        Facts { format: ImageFormat::from_extension(path), pixels: None, linked: None, trouble: Some((trouble, why)) }
    }

    /// Whether an image can be linked to the file: one of a known kind, though it may be too large to be drawn.
    pub fn is_image(&self) -> bool {
        self.linked.is_some() && self.format != ImageFormat::Other && !matches!(self.trouble, Some((Trouble::Unreadable, _)))
    }

    /// The facts of `path`, as the store takes it.
    fn read(store: &dyn AssetStore, path: &str) -> Facts {
        match store.read(path) {
            Ok(bytes) => Facts::of(path, &bytes),
            Err(e @ AssetError::Missing(_)) => Facts::failed(path, Trouble::Missing, e.to_string()),
            Err(e @ AssetError::TooLarge { .. }) => Facts::failed(path, Trouble::TooLarge, e.to_string()),
            Err(e) => Facts::failed(path, Trouble::Unreadable, e.to_string()),
        }
    }

    /// The facts of a file at `path` that holds `bytes`.
    pub fn of(path: &str, bytes: &[u8]) -> Facts {
        let (pixels, size) = crate::cmd::image::sizes_of(bytes);
        let linked = Linked { size, bytes: bytes.len() as u64, sum: sum_of(bytes) };
        let (format, trouble) = match glyphcraft_imagery::sniff(bytes) {
            Err(e) => (ImageFormat::from_extension(path), Some((Trouble::Unreadable, e.to_string()))),
            Ok(info) if info.format == ImageFormat::Other => (info.format, Some((Trouble::Unreadable, "it is not an image file".into()))),
            Ok(info) if matches!(info.format, ImageFormat::Pdf | ImageFormat::Svg) && size.is_none() => {
                (info.format, Some((Trouble::Unreadable, "its size cannot be read".into())))
            }
            Ok(info) => {
                let over = u64::from(info.width).saturating_mul(u64::from(info.height)) > MAX_PIXELS || info.width.max(info.height) > MAX_SIDE;
                let why = || format!("it has {} × {} pixels; at most {MAX_PIXELS} are drawn, {MAX_SIDE} on a side", info.width, info.height);
                (info.format, over.then(|| (Trouble::TooLarge, why())))
            }
        };
        Facts { format, pixels, linked: Some(linked), trouble }
    }
}

/// The checksum of `bytes`: 32 hexadecimal digits.
pub fn sum_of(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().take(16).map(|byte| format!("{byte:02x}")).collect()
}

/// What is known of each file by its [`Session::facts_key`], with the version it was read at, and as the session first saw it.
#[derive(Debug, Default)]
pub struct KeptFacts {
    now: Mutex<HashMap<PathBuf, (u64, Facts)>>,
    first: Mutex<HashMap<PathBuf, Linked>>,
}

impl KeptFacts {
    fn read(&self, store: &dyn AssetStore, file: Option<PathBuf>, stored: &str) -> Facts {
        let (Some(file), Some(version)) = (file, store.version(stored)) else { return Facts::read(store, stored) };
        let now = || self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, facts)) = now().get(&file).filter(|(then, _)| *then == version) {
            return facts.clone();
        }
        let facts = Facts::read(store, stored);
        let mut now = now();
        if now.len() >= MAX_KEPT {
            now.clear();
        }
        now.insert(file.clone(), (version, facts.clone()));
        if let Some(linked) = &facts.linked {
            let mut first = self.first.lock().unwrap_or_else(PoisonError::into_inner);
            if first.len() < MAX_KEPT {
                first.entry(file).or_insert_with(|| linked.clone());
            }
        }
        facts
    }
}

// ── which images name which file ────────────────────────────────────────────────────────────────

/// Where on its layer an image is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Image,
    Background,
    Shape(usize),
    BackgroundShape(usize),
}

impl Spot {
    pub fn behind(self) -> bool {
        matches!(self, Spot::Background | Spot::BackgroundShape(_))
    }
}

#[derive(Clone, Debug)]
pub struct Use {
    pub glyph: String,
    pub layer: String,
    pub master: String,
    pub spot: Spot,
}

/// A file with every image of the font that names it.
#[derive(Clone, Debug)]
pub struct Link {
    /// Names the link: the file on disk, or the path of one the font holds. Empty for images that name no file.
    pub id: String,
    /// What the asset store takes for it.
    pub stored: String,
    /// The path as the first image has it.
    pub path: String,
    pub file: Option<PathBuf>,
    /// The font holds the file itself.
    pub held: bool,
    pub uses: Vec<Use>,
    /// The file as records of pages name it ([`glyphcraft_model::ScanPage::file`]): no image on such a page does.
    pub records: Vec<String>,
}

impl Link {
    /// The file's own name.
    pub fn name(&self) -> &str {
        self.id.rsplit(['/', '\\']).next().unwrap_or_default()
    }

    /// The glyphs that use it, each once, in the order of the font.
    pub fn glyphs(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self.uses.iter().map(|one| one.glyph.as_str()).collect();
        out.dedup();
        out
    }
}

/// Every file the scans and the other images of `font` are in, as it names them: those its images name, and those the records of its pages
/// do. Whoever drops, packs, copies, relinks or lists files goes by these.
pub fn named_files(font: &Font) -> BTreeSet<&str> {
    let images = font.glyphs.iter().flat_map(|glyph| &glyph.layers).flat_map(crate::assets::images_of);
    images.filter_map(|image| image.path.as_deref()).chain(font.scans.iter().filter_map(|page| page.file.as_deref())).collect()
}

/// Every image of `layer` with its place.
pub fn images_at(layer: &Layer) -> Vec<(Spot, &Image)> {
    let among =
        |shapes: &[Shape]| shapes.iter().enumerate().filter_map(|(at, shape)| matches!(shape, Shape::Image(_)).then_some(at)).collect::<Vec<_>>();
    let mut spots = vec![Spot::Image, Spot::Background];
    spots.extend(among(&layer.shapes).into_iter().map(Spot::Shape));
    spots.extend(layer.info.background.iter().flat_map(|b| among(&b.shapes)).map(Spot::BackgroundShape));
    spots.into_iter().filter_map(|spot| Some((spot, image_at(layer, spot)?))).collect()
}

pub fn image_at(layer: &Layer, spot: Spot) -> Option<&Image> {
    match spot {
        Spot::Image => layer.info.image.as_ref(),
        Spot::Background => layer.info.background.as_ref()?.image.as_ref(),
        Spot::Shape(at) => among(layer.shapes.get(at)),
        Spot::BackgroundShape(at) => among(layer.info.background.as_ref()?.shapes.get(at)),
    }
}

fn among(shape: Option<&Shape>) -> Option<&Image> {
    match shape {
        Some(Shape::Image(image)) => Some(image),
        _ => None,
    }
}

fn image_at_mut(layer: &mut Layer, spot: Spot) -> Option<&mut Image> {
    fn among(shape: Option<&mut Shape>) -> Option<&mut Image> {
        match shape {
            Some(Shape::Image(image)) => Some(image),
            _ => None,
        }
    }
    match spot {
        Spot::Image => layer.info.image.as_mut(),
        Spot::Background => layer.info.background.as_mut()?.image.as_mut(),
        Spot::Shape(at) => among(layer.shapes.get_mut(at)),
        Spot::BackgroundShape(at) => among(layer.info.background.as_mut()?.shapes.get_mut(at)),
    }
}

/// Gives each image of `link` the file `now` at `path`, with the same part of the page at the same place ([`refit`]). `first` is
/// what an image that remembers no file is fitted to. The glyphs whose crop lies outside the new file come back.
pub fn repoint(font: &mut Font, link: &Link, path: &str, now: &Linked, first: Option<&Linked>) -> Result<BTreeSet<String>> {
    change(font, link, |image| {
        let old = Linked::of(image).or_else(|| first.cloned()).and_then(|linked| linked.size);
        let kept = refit(image, old, now.size);
        image.path = Some(path.to_owned());
        now.keep(image);
        kept
    })
}

/// Runs `change` on each image of `link`. It says whether the image kept its crop; the glyphs of those that didn't come back.
pub fn change(font: &mut Font, link: &Link, mut change: impl FnMut(&mut Image) -> bool) -> Result<BTreeSet<String>> {
    let mut lost = BTreeSet::new();
    for one in &link.uses {
        let mut glyph = font.glyph_mut(&one.glyph)?;
        let Some(layer) = glyph.layers.iter_mut().find(|layer| layer.id == one.layer) else { continue };
        if image_at_mut(layer, one.spot).is_some_and(|image| !change(image)) {
            lost.insert(one.glyph.clone());
        }
    }
    Ok(lost)
}

impl Session {
    /// The files the active font links to, in the order of their names.
    pub fn links(&self) -> Result<Vec<Link>> {
        let (font, store) = (self.font()?, self.assets());
        let mut found: BTreeMap<String, Link> = BTreeMap::new();
        let link_of = |path: &str, stored: String| {
            let held = stored.starts_with(KEYED);
            let file = self.asset_file(&stored).map(|file| crate::assets::normalize(&file).unwrap_or(file));
            let id = match (held, &file) {
                (true, _) => stored.trim_start_matches(KEYED).to_owned(),
                (false, Some(file)) => file.to_string_lossy().into_owned(),
                (false, None) => path.to_owned(),
            };
            Link { id, stored, path: path.to_owned(), file, held, uses: Vec::new(), records: Vec::new() }
        };
        for glyph in font.glyphs.iter() {
            for layer in &glyph.layers {
                for (spot, image) in images_at(layer) {
                    let path = image.path.as_deref().unwrap_or_default();
                    let link = link_of(path, store.on_layer(&layer.master, path).into_owned());
                    let one = Use { glyph: glyph.name.clone(), layer: layer.id.clone(), master: layer.master.clone(), spot };
                    found.entry(link.id.clone()).or_insert(link).uses.push(one);
                }
            }
        }
        for path in font.scans.iter().filter_map(|page| page.file.as_deref()).collect::<BTreeSet<_>>() {
            // No file of a UFO's own: those have a glyph each.
            let stored = if is_packed(&font.files, path) { format!("{KEYED}{path}") } else { path.to_owned() };
            let link = link_of(path, stored);
            found.entry(link.id.clone()).or_insert(link).records.push(path.to_owned());
        }
        let mut links: Vec<Link> = found.into_values().collect();
        links.sort_by_cached_key(|link| (link.name().to_lowercase(), link.id.clone()));
        Ok(links)
    }

    /// What the file `stored` is, as [`AssetStore::on_layer`] gives it. It is read again only when it is another one.
    pub fn link_facts(&self, stored: &str) -> Facts {
        self.link_reader(stored)()
    }

    /// [`Session::link_facts`] for a thread of its own: a large scan takes a while. The answer is kept for this session too.
    pub fn link_reader(&self, stored: &str) -> impl FnOnce() -> Facts + Send + 'static {
        let (store, kept, stored) = (self.assets(), Arc::clone(&self.assets.facts), stored.to_owned());
        let file = self.facts_key(&stored);
        move || kept.read(store.as_ref(), file, &stored)
    }

    /// What [`Session::link_facts`] found, when the file is the same one still or is gone: nothing is read.
    pub fn link_facts_kept(&self, stored: &str) -> Option<Facts> {
        let store = self.assets();
        if !store.exists(stored) {
            return Some(Facts::read(store.as_ref(), stored));
        }
        let (file, version) = (self.facts_key(stored)?, store.version(stored)?);
        let kept = self.assets.facts.now.lock().unwrap_or_else(PoisonError::into_inner);
        kept.get(&file).filter(|(then, _)| *then == version).map(|(_, facts)| facts.clone())
    }

    /// What the facts of a file are kept by: its path on disk, and for one the font holds its path there with the document.
    fn facts_key(&self, stored: &str) -> Option<PathBuf> {
        if stored.starts_with(KEYED) {
            return self.active().map(|doc| PathBuf::from(format!("{stored}@{}", doc.id)));
        }
        self.asset_file(stored)
    }

    /// The file of `link` as this session first saw it: what an image that remembers none is fitted to.
    pub fn first_seen(&self, link: &Link) -> Option<Linked> {
        let first = self.assets.facts.first.lock().unwrap_or_else(PoisonError::into_inner);
        first.get(link.file.as_ref()?).cloned()
    }

    /// The one of `links` that `text` names: its id, its path in the font, its file, or its name. A path or a name that several
    /// of them have names none: two UFOs of a designspace can each have an `a.png`.
    pub fn find_link<'l>(&self, links: &'l [Link], text: &str) -> Option<&'l Link> {
        if let Some(link) = links.iter().find(|link| link.id == text) {
            return Some(link);
        }
        let mut stored = links.iter().filter(|link| link.path == text);
        if let Some(link) = stored.next() {
            return stored.next().is_none().then_some(link);
        }
        let file = self.asset_file(text).and_then(|file| crate::assets::normalize(&file));
        if let Some(link) = links.iter().find(|link| file.is_some() && link.file == file) {
            return Some(link);
        }
        let mut named = links.iter().filter(|link| !text.is_empty() && link.name() == text);
        named.next().filter(|_| named.next().is_none())
    }

    /// Whether `link`'s file is another one than that an image of it is fitted to. The images of a UFO are its own, and never are.
    pub fn link_changed(&self, link: &Link, facts: &Facts) -> bool {
        let of_ufo = link.held && !link.path.starts_with(PACKED);
        let (Some(now), Ok(font), false) = (&facts.linked, self.font(), of_ufo) else { return false };
        let first = self.first_seen(link);
        link.uses.iter().any(|one| {
            let image = font.glyph(&one.glyph).and_then(|g| g.layers.iter().find(|l| l.id == one.layer)).and_then(|l| image_at(l, one.spot));
            image.and_then(|image| Linked::of(image).or_else(|| first.clone())).is_some_and(|then| !then.same(now))
        })
    }
}

// ── copied images ───────────────────────────────────────────────────────────────────────────────

impl Session {
    /// The files of the copied `layers` that the font they come from holds itself, for [`crate::image_carry::settle`] in the edit
    /// that pastes them, which the images then name as [`crate::image_carry::keyed`] does. The clipboard has only their paths and
    /// the checksum [`note_held`] left. They come from the open documents and their steps of Undo. Where the file is gone the
    /// image shows as missing, and never another one of that name.
    pub fn bring_packed<'l>(&self, layers: impl Iterator<Item = &'l mut Layer>) -> FileStore {
        let mut out = FileStore::default();
        let mut found: HashMap<String, Vec<(Arc<[u8]>, String)>> = HashMap::new();
        for image in layers.flat_map(crate::assets::images_mut) {
            let held = image.extra.remove(Family::Native, HELD);
            let Some(path) = image.path.clone().filter(|path| path.starts_with(PACKED)) else { continue };
            let files = found.entry(path.clone()).or_insert_with(|| self.held_at(&path));
            // What it was fitted to is asked only where nobody noted what was held: that file can have changed since.
            let sum = held
                .as_ref()
                .and_then(Plist::as_str)
                .map(str::to_owned)
                .or_else(|| Linked::of(image).filter(|_| files.len() > 1).map(|linked| linked.sum));
            let bytes = match sum {
                Some(sum) => files.iter().find(|(_, one)| *one == sum),
                None => files.first().filter(|_| files.len() == 1),
            };
            let bytes = bytes.map(|(bytes, _)| bytes);
            let here = self.font().ok().and_then(|font| font.files.0.get(&path));
            if bytes.zip(here).is_some_and(|(bytes, here)| bytes == here) {
                continue;
            }
            if let Some(bytes) = bytes {
                out.0.insert(path.clone(), Arc::clone(bytes));
            }
            image.path = Some(format!("{KEYED}{path}"));
        }
        out
    }

    /// The files open documents hold at `path`, now or in a step of Undo, with their checksums.
    fn held_at(&self, path: &str) -> Vec<(Arc<[u8]>, String)> {
        let mut found: Vec<Arc<[u8]>> = Vec::new();
        for doc in self.documents() {
            let steps = doc.history.undo.iter().rev().chain(&doc.history.redo).map(|step| &step.font);
            for bytes in std::iter::once(&doc.font).chain(steps).filter_map(|font| font.files.0.get(path)) {
                if found.iter().all(|one| !Arc::ptr_eq(one, bytes) && one != bytes) {
                    found.push(Arc::clone(bytes));
                }
            }
        }
        found.into_iter().map(|bytes| (Arc::clone(&bytes), sum_of(&bytes))).collect()
    }
}

/// Notes on the images of copied `layers` which file `font` holds for them, for [`Session::bring_packed`]: an empty note where
/// it holds none, so that the image shows as missing wherever it is pasted.
pub fn note_held<'l>(font: &Font, layers: impl Iterator<Item = &'l mut Layer>) {
    let mut sums: HashMap<String, String> = HashMap::new();
    for image in layers.flat_map(crate::assets::images_mut) {
        let Some(path) = image.path.as_deref().filter(|path| path.starts_with(PACKED)) else { continue };
        let sum = sums.entry(path.to_owned()).or_insert_with(|| font.files.0.get(path).map(|bytes| sum_of(bytes)).unwrap_or_default());
        image.extra.insert(Family::Native, HELD, Plist::String(sum.as_str().into()));
    }
}

/// Gives `font` the images it lacks of the glyphs `names` that came back from `state`, an earlier state of it, where `state`
/// holds them itself. One whose path has another file by now gets a path of its own. Says which found no room.
pub fn bring_back<'n>(font: &mut Font, state: &Font, names: impl Iterator<Item = &'n String>) -> Vec<String> {
    let mut left = BTreeSet::new();
    if !has_packed(&state.files) {
        return Vec::new();
    }
    let mut placed: HashMap<String, String> = HashMap::new();
    for name in names {
        let (Some(old), Some(at)) = (state.glyph(name), font.glyphs.position(name)) else { continue };
        let old = Arc::clone(old);
        let came = |layer: &str, image: &Image| {
            let path = image.path.as_deref().filter(|path| path.starts_with(PACKED))?;
            let was = old.layers.iter().filter(|one| one.id == layer).flat_map(crate::assets::images_of).any(|one| one == image);
            state.files.0.get(path).filter(|_| was).map(|bytes| (path.to_owned(), Arc::clone(bytes)))
        };
        let Some(glyph) = font.glyph(name).cloned() else { continue };
        let back: Vec<_> =
            glyph.layers.iter().flat_map(|layer| crate::assets::images_of(layer).into_iter().filter_map(|image| came(&layer.id, image))).collect();
        for (path, bytes) in back {
            if font.files.0.get(&path).is_some_and(|now| *now == bytes) || placed.contains_key(&path) {
                continue;
            }
            let new = pack(font, path.trim_start_matches(PACKED), &bytes).unwrap_or_else(|why| {
                left.insert(why);
                left_path(&path)
            });
            placed.insert(path, new);
        }
        if placed.is_empty() {
            continue;
        }
        let Some(mut glyph) = font.glyphs.get_mut_at(at) else { continue };
        for layer in glyph.layers.iter_mut() {
            let id = layer.id.clone();
            for image in crate::assets::images_mut(layer) {
                if let Some(new) = came(&id, image).and_then(|(path, _)| placed.get(&path)) {
                    image.path = Some(new.clone());
                }
            }
        }
    }
    left.into_iter().collect()
}

/// Where a font names a file.
enum Names {
    /// The glyph, the layer and the place among the images there.
    Image([usize; 3]),
    /// The place of a record in [`Font::scans`].
    Record(usize),
}

/// A file named in a font put together from two, for [`join_held`].
struct Joined {
    place: Names,
    path: String,
    /// The file it is to show; `None` where the side it comes from holds none.
    bytes: Option<Arc<[u8]>>,
    /// Its glyph is locked in the first font: it keeps its path.
    locked: bool,
    /// The font has that file, or none, at its path already.
    stays: bool,
}

/// Gives each image and each page of `font`, which was put together from the two fonts `sides`, the file that the one it comes from holds
/// for it. `font` has the files of one of them, or none of their images. Where two files have one path, one of them gets another,
/// never that of a glyph locked in the first font; an image whose own side holds no file shows as missing. When a file moves,
/// those that no image shows are left out. `renames` are the glyphs of the first font with their names in `font`. Says which
/// found no room.
pub fn join_held(font: &mut Font, sides: [&Font; 2], renames: &[Renamed]) -> Vec<String> {
    if sides.iter().all(|side| !has_packed(&side.files)) {
        return Vec::new();
    }
    let files = Arc::clone(&font.files);
    let images = joined_images(font, sides, renames);
    if images.iter().all(|one| one.stays) {
        return Vec::new();
    }
    // Each path that is given away, with its file, and how it is spelled.
    let mut given: HashMap<String, Option<Arc<[u8]>>> = HashMap::new();
    let mut spelled: HashMap<String, String> = HashMap::new();
    let mut moves: Vec<&Joined> = Vec::new();
    let (locked, free): (Vec<&Joined>, Vec<&Joined>) = images.iter().partition(|one| one.locked);
    let (stay, go): (Vec<&Joined>, Vec<&Joined>) = free.into_iter().partition(|one| one.stays);
    for one in locked.into_iter().chain(stay) {
        match given.get(&one.path) {
            None => {
                given.insert(one.path.clone(), one.bytes.clone());
                spelled.insert(one.path.to_lowercase(), one.path.clone());
            }
            Some(held) if same_file(held, &one.bytes) => {}
            Some(_) => moves.push(one),
        }
    }
    moves.extend(go);
    let mut room = given.values().flatten().map(|bytes| bytes.len()).fold(0, usize::saturating_add);
    let mut left = BTreeSet::new();
    let mut moved: HashMap<(&str, *const u8), String> = HashMap::new();
    for one in moves {
        let new = match &one.bytes {
            None => left_path(&one.path),
            Some(bytes) => match moved.get(&(one.path.as_str(), bytes.as_ptr())) {
                Some(new) => new.clone(),
                None => {
                    let new = free_path(&given, &spelled, &one.path, bytes).and_then(|(path, is_new)| {
                        if is_new {
                            if let Some(why) = no_room(one.path.trim_start_matches(PACKED), room, bytes.len()) {
                                return Err(why);
                            }
                            room = room.saturating_add(bytes.len());
                            spelled.insert(path.to_lowercase(), path.clone());
                            given.insert(path.clone(), Some(Arc::clone(bytes)));
                        }
                        Ok(path)
                    });
                    let new = new.unwrap_or_else(|why| {
                        left.insert(why);
                        left_path(&one.path)
                    });
                    moved.insert((one.path.as_str(), bytes.as_ptr()), new.clone());
                    new
                }
            },
        };
        if new == one.path {
            continue;
        }
        let [at, on, n] = match one.place {
            Names::Image(at) => at,
            Names::Record(at) => {
                if let Some(page) = Arc::make_mut(&mut font.scans).get_mut(at) {
                    page.file = Some(new);
                }
                continue;
            }
        };
        let Some(mut glyph) = font.glyphs.get_mut_at(at) else { continue };
        let Some(layer) = glyph.layers.get_mut(on) else { continue };
        if let Some(image) = crate::assets::images_mut(layer).into_iter().nth(n) {
            image.path = Some(new);
        }
    }
    let mut store = FileStore::clone(&files);
    store.0.retain(|path, _| !path.starts_with(PACKED));
    store.0.extend(given.into_iter().filter_map(|(path, bytes)| Some((path, bytes?))));
    font.files = Arc::new(store);
    left.into_iter().collect()
}

/// Whether two files [`joined_images`] found at one path are the same.
fn same_file(one: &Option<Arc<[u8]>>, two: &Option<Arc<[u8]>>) -> bool {
    match (one, two) {
        (Some(one), Some(two)) => Arc::ptr_eq(one, two),
        (one, two) => one.is_none() && two.is_none(),
    }
}

/// The images and pages of `font` with a path for a file the font holds, each with the file it is to show.
fn joined_images(font: &Font, sides: [&Font; 2], renames: &[Renamed]) -> Vec<Joined> {
    let was: HashMap<&str, &str> = renames.iter().map(|one| (one.to.as_str(), one.from.as_str())).collect();
    // The files at a path in `font` and its sides, equal ones as one and the same: many glyphs can show one large page.
    let mut at_path: HashMap<String, [Option<Arc<[u8]>>; 3]> = HashMap::new();
    // The images of each side by their paths, for a glyph that has another name now.
    let mut by_path: Option<[HashMap<&str, Vec<&Image>>; 2]> = None;
    let of_side = |side: &'_ Font, glyph: &str, image: &Image| {
        side.glyph(glyph).is_some_and(|glyph| glyph.layers.iter().flat_map(crate::assets::images_of).any(|one| one == image))
    };
    // The file at `path` in `font` and in each side.
    let mut held_at = |path: &str| -> [Option<Arc<[u8]>>; 3] {
        let held = at_path.entry(path.to_owned()).or_insert_with(|| {
            let [one, two] = sides.map(|side| side.files.0.get(path).cloned());
            let here = font.files.0.get(path).cloned();
            let one = if one == here { here.clone() } else { one };
            let two = [&here, &one].into_iter().find(|held| **held == two).cloned().unwrap_or(two);
            [here, one, two]
        });
        held.clone()
    };
    let mut out = Vec::new();
    for (at, page) in font.scans.iter().enumerate() {
        let Some(path) = page.file.as_deref().filter(|path| path.starts_with(PACKED)) else { continue };
        let [here, mine, theirs] = held_at(path);
        let of_side = |side: &Font| side.scans.iter().any(|one| one.id == page.id && one.file == page.file);
        let bytes = match sides.map(of_side) {
            [true, false] => mine,
            [false, true] => theirs,
            _ => here.clone().or(mine).or(theirs),
        };
        let stays = same_file(&bytes, &here);
        out.push(Joined { place: Names::Record(at), path: path.to_owned(), bytes, locked: false, stays });
    }
    for (at, glyph) in font.glyphs.iter().enumerate() {
        let names = [was.get(glyph.name.as_str()).copied().unwrap_or(&glyph.name), glyph.name.as_str()];
        let is_locked = sides.iter().zip(names).next().and_then(|(side, name)| side.glyph(name)).is_some_and(|glyph| glyph.info.locked);
        for (on, layer) in glyph.layers.iter().enumerate() {
            for (n, image) in crate::assets::images_of(layer).into_iter().enumerate() {
                let Some(path) = image.path.as_deref().filter(|path| path.starts_with(PACKED)) else { continue };
                let [here, mine, theirs] = held_at(path);
                let mut one = Joined { place: Names::Image([at, on, n]), path: path.to_owned(), bytes: here.clone(), locked: false, stays: true };
                let alike = same_file(&mine, &theirs) && same_file(&here, &mine);
                if !alike || is_locked {
                    let [first, second] = sides;
                    let [own, new] = names;
                    let mut from = [of_side(first, own, image), of_side(second, new, image)];
                    if from == [false, false] {
                        let by_path = by_path.get_or_insert_with(|| sides.map(images_by_path));
                        from = [0, 1].map(|n| by_path.get(n).and_then(|side| side.get(path)).is_some_and(|all| all.contains(&image)));
                    }
                    one.locked = is_locked && from.first() == Some(&true);
                    let bytes = match from {
                        [true, false] => &mine,
                        [false, true] => &theirs,
                        _ if one.locked => &mine,
                        _ => [&here, &mine, &theirs].into_iter().find(|held| held.is_some()).unwrap_or(&here),
                    };
                    (one.bytes, one.stays) = (bytes.clone(), same_file(bytes, &here) && (bytes.is_some() || alike || one.locked));
                }
                out.push(one);
            }
        }
    }
    out
}

fn images_by_path(font: &Font) -> HashMap<&str, Vec<&Image>> {
    let mut out: HashMap<&str, Vec<&Image>> = HashMap::new();
    for image in font.glyphs.iter().flat_map(|glyph| &glyph.layers).flat_map(crate::assets::images_of) {
        if let Some(path) = image.path.as_deref().filter(|path| path.starts_with(PACKED)) {
            out.entry(path).or_default().push(image);
        }
    }
    out
}

/// The path for `bytes`, which had the path `was`: one of `given` that has the same bytes, or a new one, and whether it is new.
fn free_path(
    given: &HashMap<String, Option<Arc<[u8]>>>,
    spelled: &HashMap<String, String>,
    was: &str,
    bytes: &Arc<[u8]>,
) -> std::result::Result<(String, bool), String> {
    let (stem, ext) = name_parts(was);
    for name in numbered(&stem, ext.as_deref()) {
        let path = format!("{PACKED}{name}");
        match spelled.get(&path.to_lowercase()) {
            None => return Ok((path, true)),
            Some(held) if given.get(held).is_some_and(|held| held.as_ref() == Some(bytes)) => return Ok((held.clone(), false)),
            Some(_) => {}
        }
    }
    Err(format!("there is no free name for `{stem}` in the font"))
}

// ── images the font holds ───────────────────────────────────────────────────────────────────────

/// Whether `stored`, as [`AssetStore::on_layer`] gives it, is a file in the font and not one on the disk.
pub fn is_inside(stored: &str) -> bool {
    stored.starts_with(KEYED) || stored.starts_with(PACKED)
}

/// Whether `path` is that of an image `files` holds.
pub fn is_packed(files: &FileStore, path: &str) -> bool {
    path.starts_with(PACKED) && files.0.contains_key(path)
}

pub fn has_packed(files: &FileStore) -> bool {
    files.0.range::<str, _>((Bound::Included(PACKED), Bound::Unbounded)).next().is_some_and(|(path, _)| path.starts_with(PACKED))
}

/// The bytes of all images `files` holds.
pub fn packed_bytes(files: &FileStore) -> usize {
    files
        .0
        .range::<str, _>((Bound::Included(PACKED), Bound::Unbounded))
        .take_while(|(path, _)| path.starts_with(PACKED))
        .map(|(_, bytes)| bytes.len())
        .sum()
}

/// Why a font that holds `held` bytes of images can't take one of `more` bytes, when it can't.
pub fn no_room(name: &str, held: usize, more: usize) -> Option<String> {
    const MB: usize = 1 << 20;
    if more > MAX_PACKED_ONE {
        return Some(format!("`{name}` has {} MB; a font in a single file holds images of at most {} MB", more / MB, MAX_PACKED_ONE / MB));
    }
    (held.saturating_add(more) > MAX_PACKED)
        .then(|| format!("with `{name}` the images in the font would have more than {} MB; saved as a folder it has room for it", MAX_PACKED / MB))
}

/// Puts `bytes`, the file another font holds itself at `key`, into `font`, and gives its path. Nothing limits it: that font had
/// room for it.
pub fn hold(font: &mut Font, key: &str, bytes: &Arc<[u8]>) -> String {
    let free = |path: &str| font.files.0.get(path).is_none_or(|held| held == bytes);
    let path = if key.starts_with(PACKED) && free(key) {
        key.to_owned()
    } else {
        let (stem, ext) = name_parts(key);
        numbered(&stem, ext.as_deref()).map(|name| format!("{PACKED}{name}")).find(|path| free(path)).unwrap_or_else(|| key.to_owned())
    };
    Arc::make_mut(&mut font.files).0.insert(path.clone(), Arc::clone(bytes));
    path
}

/// Puts `bytes` into `font` under `name`, or with a number, and gives its path. The same bytes are held once.
pub fn pack(font: &mut Font, name: &str, bytes: &Arc<[u8]>) -> std::result::Result<String, String> {
    if let Some(why) = no_room(name, 0, bytes.len()) {
        return Err(why);
    }
    let (stem, ext) = name_parts(name);
    let taken: HashMap<String, String> =
        font.files.0.keys().filter(|path| path.starts_with(PACKED)).map(|path| (path.to_lowercase(), path.clone())).collect();
    for name in numbered(&stem, ext.as_deref()) {
        let path = format!("{PACKED}{name}");
        match taken.get(&path.to_lowercase()) {
            Some(held) if font.files.0.get(held).is_some_and(|held| held == bytes) => return Ok(held.clone()),
            Some(_) => continue,
            None => {}
        }
        if let Some(why) = no_room(&name, packed_bytes(&font.files), bytes.len()) {
            return Err(why);
        }
        Arc::make_mut(&mut font.files).0.insert(path.clone(), Arc::clone(bytes));
        return Ok(path);
    }
    Err(format!("there is no free name for `{name}` in the font"))
}

/// Takes out the files among `paths` that `font` names no more ([`named_files`]).
pub fn drop_unused(font: &mut Font, paths: &[String]) {
    let mut gone: BTreeSet<&str> = paths.iter().map(String::as_str).filter(|path| is_packed(&font.files, path)).collect();
    if gone.is_empty() {
        return;
    }
    let named = named_files(font);
    gone.retain(|path| !named.contains(path));
    drop_packed(font, |path| gone.contains(path));
}

/// Takes out the images `font` names nowhere ([`named_files`]). Undo steps hold their own.
pub fn drop_unnamed(font: &mut Font) {
    let all: Vec<String> = font.files.0.keys().filter(|path| path.starts_with(PACKED)).cloned().collect();
    if !all.is_empty() {
        drop_unused(font, &all);
    }
}

/// The path for an image whose file, `key` in the font it comes from, `font` does not get: it shows as missing, and never as
/// another image `font` holds under that name.
pub fn left_path(key: &str) -> String {
    format!("{LEFT}{}", key.rsplit('/').next().unwrap_or(key))
}

/// Takes the images the font holds out of it, those `which` says.
pub fn drop_packed(font: &mut Font, which: impl Fn(&str) -> bool) {
    if has_packed(&font.files) {
        Arc::make_mut(&mut font.files).0.retain(|path, _| !(path.starts_with(PACKED) && which(path)));
    }
}

/// Takes the images in the folder of the font at `from` into `font`, which is on its way into the single file `to`, whose folder
/// its image paths are told from. Returns why one stays outside.
pub fn pack_folder(font: &mut Font, from: &Path, to: &Path) -> Vec<String> {
    let absolute = |path: &Path| std::path::absolute(path).ok().and_then(|path| crate::assets::normalize(&path));
    let (Some(images), Some(base)) = (absolute(&crate::own_pictures::beside(from)), absolute(to).and_then(|to| to.parent().map(Path::to_path_buf)))
    else {
        return Vec::new();
    };
    let (mut outside, mut fitted) = (Vec::new(), HashMap::new());
    let mut placed: HashMap<PathBuf, Option<String>> = HashMap::new();
    let mut place = |font: &mut Font, path: &str| -> Option<String> {
        if is_packed(&font.files, path) {
            return None;
        }
        let file = crate::assets::normalize(&base.join(path)).filter(|file| file.starts_with(&images))?;
        if !placed.contains_key(&file) {
            let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            // One that is gone keeps its path, which the font shows as missing.
            let new = crate::io::read_file(&file).ok().and_then(|bytes| {
                let new = pack(font, &name, &Arc::from(bytes.as_slice())).map_err(|why| outside.push(why)).ok()?;
                fitted.insert(new.clone(), Linked::of_bytes(&bytes));
                Some(new)
            });
            placed.insert(file.clone(), new);
        }
        placed.get(&file).cloned().flatten()
    };
    let mut packed = Vec::new();
    for at in 0..font.glyphs.len() {
        let Some(glyph) = font.glyphs.as_arcs().get(at).cloned() else { continue };
        let mut renames = HashMap::new();
        for layer in &glyph.layers {
            for path in crate::assets::images_of(layer).into_iter().filter_map(|image| image.path.as_deref()) {
                if let Some(new) = place(font, path) {
                    renames.insert((layer.master.clone(), path.to_owned()), new);
                }
            }
        }
        drop(glyph);
        crate::image_carry::rename(font, at, &renames);
        if !renames.is_empty() {
            packed.push(at);
        }
    }
    let files: Vec<String> = font.scans.iter().filter_map(|page| page.file.clone()).collect();
    let moved: HashMap<String, String> = files.into_iter().filter_map(|path| Some((path.clone(), place(font, &path)?))).collect();
    crate::kept_pages::rewrite_paths(font, |path| moved.get(path).cloned());
    for at in packed {
        // One that remembered no file was fitted to this one, as far as anybody knows.
        let Some(mut glyph) = font.glyphs.get_mut_at(at) else { continue };
        for image in glyph.layers.iter_mut().flat_map(crate::assets::images_mut).filter(|image| Linked::of(image).is_none()) {
            if let Some(linked) = image.path.as_deref().and_then(|path| fitted.get(path)) {
                linked.keep(image);
            }
        }
    }
    outside
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn image(crop: [f64; 4]) -> Image {
        let transform = Transform::Decomposed { pos: (10.0, -20.0), scale: (0.5, 0.5), angle: 0.0, slant: (0.0, 0.0) };
        Image { transform, crop: Some(crop), ..Image::default() }
    }

    /// The corners of the shown part on the letter.
    fn shown(image: &Image) -> [glyphcraft_geom::Point; 2] {
        let [x, y, w, h] = image.crop.unwrap();
        [(x, y), (x + w, y + h)].map(|at| image.transform.affine() * glyphcraft_geom::Point::from(at))
    }

    #[test]
    fn the_same_part_of_a_page_scanned_again_stays_where_it_was() {
        let mut one = image([100.0, 200.0, 50.0, 60.0]);
        let before = shown(&one);
        assert!(refit(&mut one, Some((1000.0, 2000.0)), Some((2000.0, 4000.0))));
        assert_eq!(one.crop, Some([200.0, 400.0, 100.0, 120.0]));
        for (now, then) in shown(&one).iter().zip(before) {
            assert!((*now - then).hypot() < 1e-9);
        }
        // Other proportions: the width counts, and nothing is stretched.
        let mut one = image([100.0, 200.0, 50.0, 60.0]);
        assert!(refit(&mut one, Some((1000.0, 2000.0)), Some((2000.0, 3000.0))));
        assert_eq!(one.crop, Some([200.0, 400.0, 100.0, 120.0]));
        assert!(matches!(one.transform, Transform::Decomposed { scale: (0.25, 0.25), .. }));
        // Without the old size the pixels stay, cut off at the edge of the new file, and gone outside it.
        let mut one = image([100.0, 200.0, 50.0, 60.0]);
        assert!(refit(&mut one, None, Some((120.0, 4000.0))));
        assert_eq!(one.crop, Some([100.0, 200.0, 20.0, 60.0]));
        assert!(!refit(&mut one, None, Some((50.0, 50.0))));
        assert_eq!(one.crop, None);
    }

    #[test]
    fn what_an_image_remembers_comes_back() {
        let mut one = Image::default();
        assert_eq!(Linked::of(&one), None);
        let linked = Linked { size: Some((1580.0, 12.5)), bytes: 77, sum: sum_of(b"page") };
        linked.keep(&mut one);
        assert_eq!(Linked::of(&one), Some(linked));
    }

    #[test]
    fn packed_images_are_held_once_and_never_replaced() {
        let mut font = Font::new("Packed");
        let (one, other): (Arc<[u8]>, Arc<[u8]>) = (Arc::from(&b"one"[..]), Arc::from(&b"other"[..]));
        assert_eq!(pack(&mut font, "a.png", &one).unwrap(), "packed images/a.png");
        assert_eq!(pack(&mut font, "a.png", &Arc::from(&b"one"[..])).unwrap(), "packed images/a.png");
        assert_eq!(pack(&mut font, "A.png", &other).unwrap(), "packed images/A_1.png");
        assert!(Arc::ptr_eq(font.files.0.get("packed images/a.png").unwrap(), &one));
        drop_unused(&mut font, &["packed images/a.png".into()]);
        assert!(has_packed(&font.files) && !is_packed(&font.files, "packed images/a.png"));
        drop_unnamed(&mut font);
        assert!(!has_packed(&font.files));
    }
}
