//! Image files that follow a document between a UFO and the other sources (spec 30 § 2.15, § 3.2).
//!
//! Rows: `image-png`, `image-jpeg`, `roundtrip.lossReport`.
//!
//! - Out of a UFO ([`out_of_ufo`]): the files of `images/` that layers name are written into
//!   `<name> images/` beside the new file, and the layers name them there.
//! - Into a UFO ([`into_ufo`]): the image files layers name are read, turned into PNG files and put
//!   in the `images/` store under the UFO's writer, and the layers name them there. In a document
//!   opened from a UFO a bare file name is a file of `images/`, there or missing; the path of a
//!   file on disk always names a folder ([`disk_path`]), and only those are read.
//!
//! - Between masters and documents ([`keyed`], [`settle`]): a layer copied to another master or
//!   document takes the UFO files it names along into the `images/` folder of the UFO it comes to.
//!
//! A file with other content is never replaced: the new one takes a numbered name. A file with the
//! same content is used as it is.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use glyphcraft_format::output;
use glyphcraft_io_ufo::images::{self};
use glyphcraft_io_ufo::ufo::FilesFrom;
use glyphcraft_model::{FileStore, Font, Glyph, Image, Layer, SourceFormat, is_ufo_family};

/// Most numbered names tried for one file.
const MAX_SUFFIX: usize = 1_000;
/// Most bytes of a file name's stem, so that a number and an extension still fit.
const MAX_STEM: usize = 200;

/// The images of `glyph` that name a file the font holds, one of their UFO's `images/` folder or a packed one
/// ([`crate::links::PACKED`]): (layer's master, stored path) → the file's path in [`Font::files`].
pub fn stored(font: &Font, glyph: &Glyph) -> BTreeMap<(String, String), String> {
    let mut out = BTreeMap::new();
    if font.files.is_empty() {
        return out;
    }
    let in_ufo = is_ufo_family(font.source.format);
    let packed = crate::links::has_packed(&font.files);
    if !in_ufo && !packed {
        return out;
    }
    let files = if font.source.format == SourceFormat::Designspace { FilesFrom::Designspace } else { FilesFrom::Single };
    for layer in &glyph.layers {
        for path in crate::assets::images_of(layer).into_iter().filter_map(|i| i.path.as_deref()) {
            let bare = path.strip_prefix(KEYED).unwrap_or(path);
            if packed && crate::links::is_packed(&font.files, bare) {
                out.insert((layer.master.clone(), path.to_string()), bare.to_string());
            } else if in_ufo && let Some(key) = images::stored_key(font, files, &layer.master, path) {
                out.insert((layer.master.clone(), path.to_string()), key);
            }
        }
    }
    out
}

/// The file of each image of `glyph`, in the order of [`crate::assets::images_of`]; `None` for one the font doesn't hold.
pub fn pictures(font: &Font, glyph: &Glyph) -> Vec<Option<Arc<[u8]>>> {
    let at = stored(font, glyph);
    let key = |layer: &Layer, image: &Image| at.get(&(layer.master.clone(), image.path.clone()?));
    let of = |layer: &Layer| -> Vec<_> {
        let images = crate::assets::images_of(layer).into_iter();
        images.map(|image| key(layer, image).and_then(|key| font.files.0.get(key)).cloned()).collect()
    };
    glyph.layers.iter().flat_map(of).collect()
}

/// Whether two states of a glyph, each with its font, differ only in the names of their images' files, as after a save into a UFO or out
/// of one. An image that one of the fonts holds and the other names on disk is the same by what it remembers of its file
/// ([`crate::links::Linked`]).
pub fn named_anew((a_font, a): (&Font, &Glyph), (b_font, b): (&Font, &Glyph)) -> bool {
    if !is_ufo_family(a_font.source.format) && !is_ufo_family(b_font.source.format) {
        return false;
    }
    let unnamed = |glyph: &Glyph| {
        let mut glyph = glyph.clone();
        glyph.layers.iter_mut().flat_map(crate::assets::images_mut).for_each(|image| image.path = None);
        glyph
    };
    if unnamed(a) != unnamed(b) {
        return false;
    }
    let images = |glyph: &Glyph| -> Vec<Image> { glyph.layers.iter().flat_map(crate::assets::images_of).cloned().collect() };
    let held = pictures(a_font, a).into_iter().zip(pictures(b_font, b));
    images(a).iter().zip(&images(b)).zip(held).all(|((a, b), held)| match held {
        (Some(ours), Some(theirs)) => ours == theirs,
        (Some(bytes), None) | (None, Some(bytes)) => crate::links::Linked::of(a).is_some_and(|linked| linked.sum == crate::links::sum_of(&bytes)),
        (None, None) => a.path == b.path,
    })
}

/// What an image path [`keyed`] made starts with, and what the asset store of a UFO's document takes for a file of its
/// `images/` folders ([`crate::assets`]): the file's path in [`Font::files`] follows. No file name holds it.
pub const KEYED: char = '\0';

/// `font` with each image of a file in its UFO's `images/` folder naming that file by its path in
/// [`Font::files`], so that its layers can go to another master or document, where [`settle`] or
/// [`settle_on_disk`] names the file again. The records of pages whose scan the font holds name that in the same way. `None` when
/// neither a layer nor a record names such a file.
pub fn keyed(font: &Font) -> Option<Font> {
    let mut out: Option<Font> = None;
    for (i, glyph) in font.glyphs.as_arcs().iter().enumerate() {
        let found = stored(font, glyph);
        if found.is_empty() {
            continue;
        }
        let renames: HashMap<(String, String), String> = found.into_iter().map(|(at, key)| (at, format!("{KEYED}{key}"))).collect();
        rename(out.get_or_insert_with(|| font.clone()), i, &renames);
    }
    let bare = |file: &str| file.strip_prefix(KEYED).unwrap_or(file).to_owned();
    let held = |page: &glyphcraft_model::ScanPage| page.file.as_deref().is_some_and(|file| crate::links::is_packed(&font.files, &bare(file)));
    if font.scans.iter().any(held) {
        for page in Arc::make_mut(&mut out.get_or_insert_with(|| font.clone()).scans).iter_mut().filter(|page| held(page)) {
            page.file = page.file.take().map(|file| format!("{KEYED}{}", bare(&file)));
        }
    }
    out
}

/// Whether `layer` names an image as [`keyed`] does.
fn has_keyed(layer: &Layer) -> bool {
    crate::assets::images_of(layer).into_iter().any(|i| i.path.as_deref().is_some_and(|p| p.starts_with(KEYED)))
}

/// Names the images [`keyed`] marked, whose files are in `files`, in the `images/` folder of the
/// UFO of their layer's master, for a font of the UFO family. A file of another UFO is added there,
/// under a numbered name when the folder has other content under its own. The scans that records name so
/// ([`Session::bring_scans`](crate::Session::bring_scans)) go into the font itself.
///
/// Returns why an image the other font holds itself did not come along: it shows as missing then.
pub fn settle(font: &mut Font, files: &FileStore) -> Vec<String> {
    let mut left = BTreeSet::new();
    let from = if font.source.format == SourceFormat::Designspace { FilesFrom::Designspace } else { FilesFrom::Single };
    // By lower-case path in the store, the path there.
    let mut taken: HashMap<String, String> = font.files.0.keys().map(|k| (k.to_lowercase(), k.clone())).collect();
    let mut prefixes: HashMap<String, Option<String>> = HashMap::new();
    // By the UFO's prefix and the file's path in `files`, its name in that UFO.
    let mut placed: HashMap<(String, String), String> = HashMap::new();
    let in_ufo = is_ufo_family(font.source.format);
    for i in 0..font.glyphs.len() {
        let Some(glyph) = font.glyphs.as_arcs().get(i).cloned() else { continue };
        let mut renames = HashMap::new();
        for layer in glyph.layers.iter().filter(|l| has_keyed(l)) {
            if !prefixes.contains_key(&layer.master) {
                let prefix = match from {
                    FilesFrom::Designspace => glyphcraft_io_ufo::designspace::keep_ufo_name(font, &layer.master),
                    _ => images::folder(font, from, &layer.master),
                };
                prefixes.insert(layer.master.clone(), prefix);
            }
            let prefix = prefixes.get(&layer.master).cloned().flatten();
            for path in crate::assets::images_of(layer).into_iter().filter_map(|im| im.path.as_deref()) {
                let Some(key) = path.strip_prefix(KEYED) else { continue };
                if !in_ufo && key.starts_with(crate::links::PACKED) {
                    let name = file_name(key);
                    let packed = match files.0.get(key) {
                        Some(bytes) => crate::links::pack(font, &name, bytes),
                        None => Err(format!("the file of the image `{name}` is not there any more")),
                    };
                    let new = packed.unwrap_or_else(|why| {
                        left.insert(why);
                        crate::links::left_path(key)
                    });
                    renames.insert((layer.master.clone(), path.to_string()), new);
                    continue;
                }
                let new = prefix.as_deref().and_then(|prefix| {
                    let at = (prefix.to_string(), key.to_string());
                    if let Some(name) = placed.get(&at) {
                        return Some(name.clone());
                    }
                    let name = place(font, files, prefix, key, &mut taken)?;
                    placed.insert(at, name.clone());
                    Some(name)
                });
                // Without a place it stays a file its UFO lacks, which the loss report names.
                let held_itself = key.starts_with(crate::links::PACKED);
                let new = new.unwrap_or_else(|| {
                    if !held_itself {
                        return file_name(key);
                    }
                    left.insert(format!("the image `{}` did not come along", file_name(key)));
                    crate::links::left_path(key)
                });
                renames.insert((layer.master.clone(), path.to_string()), new);
            }
        }
        drop(glyph);
        rename(font, i, &renames);
    }
    let keyed = font.scans.iter().enumerate().filter_map(|(at, page)| Some((at, page.file.as_deref()?.strip_prefix(KEYED)?.to_owned())));
    for (at, key) in keyed.collect::<Vec<_>>() {
        let name = file_name(&key);
        let packed = match files.0.get(&key) {
            Some(bytes) => crate::links::pack(font, &name, bytes),
            None => Err(format!("the scan `{name}` is not there any more")),
        };
        let new = packed.unwrap_or_else(|why| {
            left.insert(why);
            crate::links::left_path(&key)
        });
        if let Some(page) = Arc::make_mut(&mut font.scans).get_mut(at) {
            page.file = Some(new);
        }
    }
    left.into_iter().collect()
}

/// The last part of a path in [`Font::files`].
pub(crate) fn file_name(key: &str) -> String {
    key.rsplit('/').next().unwrap_or(key).to_string()
}

/// The name in the `images/` folder under `prefix` of the file at `key` of `files`, which is added
/// to `font` when the folder lacks it. `None` when there is no such file or no free name.
fn place(font: &mut Font, files: &FileStore, prefix: &str, key: &str, taken: &mut HashMap<String, String>) -> Option<String> {
    let bytes = files.0.get(key)?;
    let folder = format!("{prefix}images/");
    if let Some(name) = key.strip_prefix(&folder)
        && font.files.0.get(key).is_some_and(|held| held == bytes)
    {
        return Some(name.to_string());
    }
    let (stem, ext) = name_parts(key);
    for name in numbered(&stem, ext.as_deref()) {
        let new = format!("{folder}{name}");
        let Some(held) = taken.get(&new.to_lowercase()) else {
            taken.insert(new.to_lowercase(), new.clone());
            Arc::make_mut(&mut font.files).0.insert(new, bytes.clone());
            return Some(name);
        };
        if font.files.0.get(held).is_some_and(|held| held == bytes) {
            return held.strip_prefix(&folder).map(str::to_string).or(Some(name));
        }
    }
    None
}

/// Names the images [`keyed`] marked in `font`, the font of the document at `path`, by the files on
/// disk of its UFOs, for a document that has no `images/` folder. An image whose file is not on
/// disk as the font holds it (the font is not saved, or its UFO is compressed) names no file after.
/// A packed image stays marked, for [`settle`]. Returns how many files those are.
pub fn settle_on_disk(font: &mut Font, path: Option<&Path>) -> usize {
    let root = path.and_then(|p| std::path::absolute(p).ok()).and_then(|p| match font.source.format {
        SourceFormat::Designspace => p.parent().map(Path::to_path_buf),
        _ => Some(p),
    });
    let mut known: HashMap<String, Option<String>> = HashMap::new();
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.layers.iter().any(has_keyed)) {
            continue;
        }
        let files = Arc::clone(&font.files);
        let Some(mut glyph) = font.glyphs.get_mut_at(i) else { continue };
        for image in glyph.layers.iter_mut().flat_map(crate::assets::images_mut) {
            let Some(key) = image.path.as_deref().and_then(|p| p.strip_prefix(KEYED)) else { continue };
            if key.starts_with(crate::links::PACKED) {
                continue;
            }
            let found = known.entry(key.to_string()).or_insert_with(|| {
                let file = root.as_ref()?.join(key);
                let bytes = files.0.get(key)?;
                (at(&file, bytes) == At::Same).then(|| file.to_str().map(str::to_string)).flatten()
            });
            image.path = found.clone();
        }
    }
    known.values().filter(|k| k.is_none()).count()
}

/// Whether an image path in a UFO's document names a file on disk, not one of its `images/`
/// folder: it names a folder.
pub fn on_disk(path: &str) -> bool {
    path.contains(['/', '\\'])
}

/// `path`, of a file on disk, as a UFO's document stores it: with a folder ([`on_disk`]), `./` for
/// a file beside the UFO.
pub fn disk_path(path: String) -> String {
    if path.is_empty() || on_disk(&path) { path } else { format!("./{path}") }
}

/// Points the images of glyph `i` that `renames` names, by (layer's master, stored path), at their
/// new paths.
pub fn rename(font: &mut Font, i: usize, renames: &HashMap<(String, String), String>) {
    rename_converted(font, i, renames, &HashMap::new());
}

/// A file that was made into another one with the same picture: the checksum it had, and the record of the new one.
#[derive(Clone)]
pub struct Converted {
    pub was: String,
    pub now: crate::links::Linked,
}

impl Converted {
    pub fn new(was: &[u8], now: &[u8]) -> Converted {
        Converted { was: crate::links::sum_of(was), now: crate::links::Linked::of_bytes(now) }
    }

    /// An image that remembers the old file remembers the new one. One fitted to an earlier state of the old file goes on
    /// telling that it changed.
    pub fn take_over(&self, image: &mut Image) {
        if crate::links::Linked::of(image).is_some_and(|linked| linked.sum == self.was) {
            self.now.keep(image);
        }
    }
}

/// [`rename`], where the files of `converted`, by the old paths, are not the same ones but made from them.
pub fn rename_converted(font: &mut Font, i: usize, renames: &HashMap<(String, String), String>, converted: &HashMap<(String, String), Converted>) {
    if renames.is_empty() {
        return;
    }
    let Some(mut glyph) = font.glyphs.get_mut_at(i) else { return };
    for layer in glyph.layers.iter_mut() {
        let master = layer.master.clone();
        for image in crate::assets::images_mut(layer) {
            let Some(at) = image.path.clone().map(|path| (master.clone(), path)) else { continue };
            if let Some(new) = renames.get(&at) {
                image.path = Some(new.clone());
                if let Some(converted) = converted.get(&at) {
                    converted.take_over(image);
                }
            }
        }
    }
}

/// A file name's stem and extension, without folders and without characters a UFO or a package
/// refuses.
pub fn name_parts(path: &str) -> (String, Option<String>) {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = name.chars().map(|c| if c.is_control() || c == ':' { '_' } else { c }).collect();
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, Some(ext.to_string())),
        _ => (clean.as_str(), None),
    };
    let mut short = String::new();
    for c in stem.chars() {
        if short.len().saturating_add(c.len_utf8()) > MAX_STEM {
            break;
        }
        short.push(c);
    }
    if matches!(short.as_str(), "" | "." | "..") {
        short = "image".into();
    }
    (short, ext.filter(|e| e.len() <= 16))
}

/// `stem.ext`, then `stem_1.ext`, `stem_2.ext`…
pub fn numbered<'a>(stem: &'a str, ext: Option<&'a str>) -> impl Iterator<Item = String> + 'a {
    let dot = ext.map(|e| format!(".{e}")).unwrap_or_default();
    std::iter::once(format!("{stem}{dot}")).chain((1..=MAX_SUFFIX).map(move |n| format!("{stem}_{n}{dot}")))
}

/// What is at a path an image would be written to.
#[derive(PartialEq)]
pub enum At {
    Nothing,
    Same,
    Other,
}

pub fn at(path: &Path, bytes: &[u8]) -> At {
    if let Some(held) = output::held(path) {
        return if held == bytes { At::Same } else { At::Other };
    }
    // A link that leads nowhere is something too.
    if !output::exists(path) && std::fs::symlink_metadata(path).is_err() {
        return At::Nothing;
    }
    let same = crate::file_access::check_read(path).is_ok()
        && std::fs::metadata(path).is_ok_and(|m| m.is_file() && usize::try_from(m.len()).is_ok_and(|n| n == bytes.len()))
        && std::fs::read(path).is_ok_and(|held| held == bytes);
    if same { At::Same } else { At::Other }
}
