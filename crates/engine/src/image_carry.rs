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
//! A file with other content is never replaced: the new one takes a numbered name. A file with the
//! same content is used as it is.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_color::AssetStore;
use glyphcraft_format::output;
use glyphcraft_io_ufo::images::{self, MAX_CONVERTED};
use glyphcraft_io_ufo::ufo::FilesFrom;
use glyphcraft_model::{Font, Glyph, SourceFormat, is_ufo_family};

use crate::{EngineError, Result};

/// Most bytes of image files one save carries; the images past it stay losses.
const MAX_CARRIED_BYTES: usize = 1 << 30;
/// Most numbered names tried for one file.
const MAX_SUFFIX: usize = 1_000;
/// Most bytes of a file name's stem, so that a number and an extension still fit.
const MAX_STEM: usize = 200;

/// Image files to write, with their bytes.
pub(crate) type Writes = Vec<(PathBuf, Arc<[u8]>)>;

/// What [`out_of_ufo`] did.
#[derive(Default)]
pub(crate) struct Carried {
    /// The files to write beside the new file.
    pub writes: Writes,
    /// The paths in [`Font::files`] of the images that leave the UFO.
    pub keys: BTreeSet<String>,
}

/// The images of `glyph` that name a file of their UFO's `images/` folder: (layer's master, stored
/// path) → the file's path in [`Font::files`]. Empty for a font not read from a UFO.
pub(crate) fn stored(font: &Font, glyph: &Glyph) -> BTreeMap<(String, String), String> {
    let mut out = BTreeMap::new();
    if !is_ufo_family(font.source.format) || font.files.is_empty() {
        return out;
    }
    let files = if font.source.format == SourceFormat::Designspace { FilesFrom::Designspace } else { FilesFrom::Single };
    for layer in &glyph.layers {
        for path in crate::assets::images_of(layer).into_iter().filter_map(|i| i.path.as_deref()) {
            if let Some(key) = images::stored_key(font, files, &layer.master, path) {
                out.insert((layer.master.clone(), path.to_string()), key);
            }
        }
    }
    out
}

/// Whether an image path in a UFO's document names a file on disk, not one of its `images/`
/// folder: it names a folder.
pub(crate) fn on_disk(path: &str) -> bool {
    path.contains(['/', '\\'])
}

/// `path`, of a file on disk, as a UFO's document stores it: with a folder ([`on_disk`]), `./` for
/// a file beside the UFO.
pub(crate) fn disk_path(path: String) -> String {
    if path.is_empty() || on_disk(&path) { path } else { format!("./{path}") }
}

/// Points the images of glyph `i` that `renames` names, by (layer's master, stored path), at their
/// new paths.
fn rename(font: &mut Font, i: usize, renames: &HashMap<(String, String), String>) {
    if renames.is_empty() {
        return;
    }
    let Some(mut glyph) = font.glyphs.get_mut_at(i) else { return };
    for layer in glyph.layers.iter_mut() {
        let master = layer.master.clone();
        for image in crate::assets::images_mut(layer) {
            if let Some(new) = image.path.as_ref().and_then(|p| renames.get(&(master.clone(), p.clone()))) {
                image.path = Some(new.clone());
            }
        }
    }
}

/// A file name's stem and extension, without folders and without characters a UFO or a package
/// refuses.
fn name_parts(path: &str) -> (String, Option<String>) {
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
fn numbered<'a>(stem: &'a str, ext: Option<&'a str>) -> impl Iterator<Item = String> + 'a {
    let dot = ext.map(|e| format!(".{e}")).unwrap_or_default();
    std::iter::once(format!("{stem}{dot}")).chain((1..=MAX_SUFFIX).map(move |n| format!("{stem}_{n}{dot}")))
}

/// What is at a path an image would be written to.
#[derive(PartialEq)]
enum At {
    Nothing,
    Same,
    Other,
}

fn at(path: &Path, bytes: &[u8]) -> At {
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

/// Writes the images `font`'s layers name in its UFO's `images/` folder into `<name> images/`
/// beside `to`, and names them there: the changes to `font`, and the files still to write
/// ([`write`]). Without `to`, only says which files would leave the UFO. An error when a file would
/// be written outside the automation write root; nothing is written here.
pub(crate) fn out_of_ufo(font: &mut Font, to: Option<&Path>) -> Result<Carried> {
    let mut out = Carried::default();
    let folder = to.map(|to| {
        let stem = to.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let name = format!("{stem} images");
        (to.parent().unwrap_or(Path::new("")).join(&name), name)
    });
    // By the file's path in the store, its new path; by lower-case name, the file taking it.
    let mut placed: HashMap<String, String> = HashMap::new();
    let mut names: HashMap<String, (String, Arc<[u8]>)> = HashMap::new();
    let mut total = 0usize;
    for i in 0..font.glyphs.len() {
        let Some(glyph) = font.glyphs.as_arcs().get(i) else { continue };
        let found = stored(font, glyph);
        let mut renames = HashMap::new();
        for ((master, path), key) in found {
            if let Some(new) = placed.get(&key) {
                renames.insert((master, path), new.clone());
                continue;
            }
            let Some(bytes) = font.files.0.get(&key).cloned() else { continue };
            if placed.len() >= MAX_CONVERTED || total.saturating_add(bytes.len()) > MAX_CARRIED_BYTES {
                continue;
            }
            let Some((dir, dir_name)) = &folder else {
                out.keys.insert(key);
                continue;
            };
            let (stem, ext) = name_parts(&path);
            let mut chosen = None;
            for name in numbered(&stem, ext.as_deref()) {
                let lower = name.to_lowercase();
                if let Some((taken, held)) = names.get(&lower) {
                    if *held == bytes {
                        chosen = Some(taken.clone());
                        break;
                    }
                    continue;
                }
                let target = dir.join(&name);
                match at(&target, &bytes) {
                    At::Other => continue,
                    At::Same => {}
                    At::Nothing => {
                        crate::file_access::check_write(&target)
                            .map_err(|e| EngineError::Io(format!("refusing to write {}: {e}", target.display())))?;
                        total = total.saturating_add(bytes.len());
                        out.writes.push((target, bytes.clone()));
                    }
                }
                names.insert(lower, (name.clone(), bytes.clone()));
                chosen = Some(name);
                break;
            }
            let Some(name) = chosen else { continue };
            let new = format!("{dir_name}/{name}");
            placed.insert(key.clone(), new.clone());
            out.keys.insert(key);
            renames.insert((master, path), new);
        }
        rename(font, i, &renames);
    }
    if let Some((dir, _)) = folder
        && !out.writes.is_empty()
        && (output::held_file(&dir) || (dir.exists() && !dir.is_dir()))
    {
        return Err(EngineError::Io(format!("cannot write images to {}: it is a file", dir.display())));
    }
    Ok(out)
}

/// Writes the files [`out_of_ufo`] planned.
pub(crate) fn write(writes: &Writes) -> Result<()> {
    for (path, bytes) in writes {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            output::create_dir_all(parent).map_err(|e| EngineError::Io(format!("cannot create {}: {e}", parent.display())))?;
        }
        glyphcraft_format::write_atomic(path, bytes)?;
    }
    Ok(())
}

/// The PNG file of the image at `path`: a PNG file as it is, another image decoded and encoded.
/// `None` when it cannot be read or decoded within the image limits. Without `decode` only the
/// header is read, and the file is empty.
fn read_png(assets: &dyn AssetStore, path: &str, decode: bool) -> Option<Arc<[u8]>> {
    use glyphcraft_imagery::{ImageFormat, MAX_PIXELS, MAX_SIDE};
    let bytes = assets.read(path).ok()?;
    let info = glyphcraft_imagery::sniff(&bytes).ok()?;
    let fits = info.width <= MAX_SIDE && info.height <= MAX_SIDE && u64::from(info.width) * u64::from(info.height) <= MAX_PIXELS;
    if !info.format.decodable() || !fits {
        return None;
    }
    if !decode {
        return Some(Arc::from(Vec::new()));
    }
    if info.format == ImageFormat::Png {
        return Some(bytes);
    }
    let image = glyphcraft_imagery::decode_rgba(&bytes, MAX_PIXELS).ok()?;
    glyphcraft_imagery::to_png(&image).ok().map(Arc::from)
}

/// Where [`into_ufo`] puts the images.
pub(crate) struct IntoUfo<'a> {
    /// The writer the files are for.
    pub files: FilesFrom,
    /// Only the layers of this master.
    pub only: Option<&'a str>,
    /// The folder on disk of the UFO whose files are under a prefix of [`Font::files`], whose
    /// images of other content are not replaced.
    pub folder: &'a dyn Fn(&str) -> Option<PathBuf>,
    /// Whether to decode the images; without, only their headers are read and the files are empty.
    pub decode: bool,
    /// The font names the files of its own UFO, so only a path that names a folder is a file on
    /// disk ([`on_disk`]).
    pub in_ufo: bool,
}

/// Reads the image files `font`'s layers name, other than those already in the UFO's `images/`
/// folder, and names each as a PNG file there. Returns the new files by their path in
/// [`Font::files`], which the caller adds. An image that cannot be read or decoded keeps naming its
/// file on disk ([`disk_path`]), and the loss report names it. A UFO 2 has no images.
pub(crate) fn into_ufo(font: &mut Font, to: &IntoUfo<'_>, assets: &dyn AssetStore) -> BTreeMap<String, Arc<[u8]>> {
    let mut made: BTreeMap<String, Arc<[u8]>> = BTreeMap::new();
    if font.source.ufo_version == Some(2) {
        return made;
    }
    // By lower-case path in the store, the path and the file there.
    let mut taken: HashMap<String, (String, Arc<[u8]>)> = font.files.0.iter().map(|(k, v)| (k.to_lowercase(), (k.clone(), v.clone()))).collect();
    let mut read: HashMap<String, Option<Arc<[u8]>>> = HashMap::new();
    let mut total = 0usize;
    for i in 0..font.glyphs.len() {
        let Some(glyph) = font.glyphs.as_arcs().get(i).cloned() else { continue };
        if crate::linked::is_linked(&glyph.info.user_data) {
            continue;
        }
        let mut renames = HashMap::new();
        for layer in glyph.layers.iter().filter(|l| to.only.is_none_or(|only| l.master == only)) {
            for path in crate::assets::images_of(layer).into_iter().filter_map(|im| im.path.as_deref()) {
                if (to.in_ufo && !on_disk(path)) || images::stored_key(font, to.files, &layer.master, path).is_some() {
                    continue;
                }
                if !read.contains_key(path) {
                    let png = (read.len() < MAX_CONVERTED)
                        .then(|| read_png(assets, path, to.decode))
                        .flatten()
                        .filter(|png| total.saturating_add(png.len()) <= MAX_CARRIED_BYTES);
                    total = total.saturating_add(png.as_ref().map_or(0, |p| p.len()));
                    read.insert(path.to_string(), png);
                }
                let Some(png) = read.get(path).cloned().flatten() else {
                    if !on_disk(path) {
                        renames.insert((layer.master.clone(), path.to_string()), disk_path(path.to_string()));
                    }
                    continue;
                };
                let prefix = if to.files == FilesFrom::Designspace {
                    glyphcraft_io_ufo::designspace::keep_ufo_name(font, &layer.master)
                } else {
                    images::folder(font, to.files, &layer.master)
                };
                let Some(prefix) = prefix else { continue };
                let (stem, ext) = name_parts(path);
                let ext = ext.filter(|e| e.eq_ignore_ascii_case("png")).unwrap_or_else(|| "png".into());
                let folder = (to.folder)(&prefix);
                for name in numbered(&stem, Some(&ext)) {
                    let key = format!("{prefix}images/{name}");
                    if let Some((held_key, held)) = taken.get(&key.to_lowercase()) {
                        if *held != png {
                            continue;
                        }
                        let Some(held_name) = held_key.rsplit('/').next() else { continue };
                        renames.insert((layer.master.clone(), path.to_string()), held_name.to_string());
                        break;
                    }
                    if to.decode && folder.as_ref().is_some_and(|f| at(&f.join("images").join(&name), &png) == At::Other) {
                        continue;
                    }
                    taken.insert(key.to_lowercase(), (key.clone(), png.clone()));
                    made.insert(key, png.clone());
                    renames.insert((layer.master.clone(), path.to_string()), name);
                    break;
                }
            }
        }
        drop(glyph);
        rename(font, i, &renames);
    }
    made
}
