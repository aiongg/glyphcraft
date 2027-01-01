//! Part of `image_carry`: what only this area uses of it.

pub use glyphcraft_engine_base::image_carry::*;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_color::AssetStore;
use glyphcraft_io_ufo::images::{self, MAX_CONVERTED};
use glyphcraft_io_ufo::ufo::FilesFrom;
use glyphcraft_model::Font;

/// Most bytes of image files one save carries; the images past it stay losses.
pub const MAX_CARRIED_BYTES: usize = 1 << 30;

/// The PNG file of the image at `path`: a PNG file as it is, another image decoded and encoded.
/// `None` when it cannot be read or decoded within the image limits. Without `decode` only the
/// header is read, and the file is empty. With it what an image that remembers the other image's file is to remember.
fn read_png(assets: &dyn AssetStore, path: &str, decode: bool) -> Option<(Arc<[u8]>, Option<Converted>)> {
    use glyphcraft_imagery::{ImageFormat, MAX_PIXELS};
    let bytes = assets.read(path).ok()?;
    if !becomes_png(&bytes) {
        return None;
    }
    let info = glyphcraft_imagery::sniff(&bytes).ok()?;
    if !decode {
        return Some((Arc::from(Vec::new()), None));
    }
    if info.format == ImageFormat::Png {
        return Some((bytes, None));
    }
    let image = glyphcraft_imagery::decode_rgba(&bytes, MAX_PIXELS).ok()?;
    let png = glyphcraft_imagery::to_png(&image).ok()?;
    let converted = Converted::new(&bytes, &png);
    Some((Arc::from(png), Some(converted)))
}

/// Whether [`into_ufo`] takes the image file `bytes`, as far as its header says.
fn becomes_png(bytes: &[u8]) -> bool {
    use glyphcraft_imagery::{MAX_PIXELS, MAX_SIDE};
    glyphcraft_imagery::sniff(bytes).is_ok_and(|info| {
        info.format.decodable() && info.width <= MAX_SIDE && info.height <= MAX_SIDE && u64::from(info.width) * u64::from(info.height) <= MAX_PIXELS
    })
}

/// Where [`into_ufo`] puts the images.
pub struct IntoUfo<'a> {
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
pub fn into_ufo(font: &mut Font, to: &IntoUfo<'_>, assets: &dyn AssetStore) -> BTreeMap<String, Arc<[u8]>> {
    let mut made: BTreeMap<String, Arc<[u8]>> = BTreeMap::new();
    if font.source.ufo_version == Some(2) {
        return made;
    }
    // By lower-case path in the store, the path and the file there.
    let mut taken: HashMap<String, (String, Arc<[u8]>)> = font.files.0.iter().map(|(k, v)| (k.to_lowercase(), (k.clone(), v.clone()))).collect();
    let mut read: HashMap<String, Option<(Arc<[u8]>, Option<Converted>)>> = HashMap::new();
    let mut total = 0usize;
    for i in 0..font.glyphs.len() {
        let Some(glyph) = font.glyphs.as_arcs().get(i).cloned() else { continue };
        if crate::linked::is_linked(&glyph.info.user_data) {
            continue;
        }
        let (mut renames, mut converted) = (HashMap::new(), HashMap::new());
        for layer in glyph.layers.iter().filter(|l| to.only.is_none_or(|only| l.master == only)) {
            for path in crate::assets::images_of(layer).into_iter().filter_map(|im| im.path.as_deref()) {
                if (to.in_ufo && !on_disk(path)) || images::stored_key(font, to.files, &layer.master, path).is_some() {
                    continue;
                }
                if !read.contains_key(path) {
                    let png = (read.len() < MAX_CONVERTED)
                        .then(|| read_png(assets, path, to.decode))
                        .flatten()
                        .filter(|(png, _)| total.saturating_add(png.len()) <= MAX_CARRIED_BYTES);
                    total = total.saturating_add(png.as_ref().map_or(0, |(png, _)| png.len()));
                    read.insert(path.to_string(), png);
                }
                let Some((png, made_from)) = read.get(path).cloned().flatten() else {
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
                if let Some(made_from) = made_from {
                    converted.insert((layer.master.clone(), path.to_string()), made_from);
                }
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
        rename_converted(font, i, &renames, &converted);
    }
    made
}
