//! Pictures the app makes itself, such as the scanned letters behind traced glyphs. A font names its image files and does
//! not hold them, so they are written beside it.
//!
//! | The font | Where the files go |
//! |---|---|
//! | is saved | `<name> images/` beside it, or `images/` in it when it is a folder |
//! | was never saved | a folder of the app's own ([`folder`]); a save carries them there ([`carry`]) |
//! | is a folder and is saved as another | the new one's `images/`, as copies ([`carry`]) |
//! | is a UFO | its `images/` ([`crate::image_carry::settle`]) |
//! | is saved as a file without masks and adjustments | beside that one ([`place_finished`]) |
//!
//! Undo takes the layers back and leaves the files, for Redo. The app's own folder is not emptied: steps of Undo and
//! recovered documents name its files.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glyphcraft_model::Font;

use crate::image_carry::{At, at, name_parts, numbered};
use crate::{EngineError, Result, Session, file_access};

/// Image files to write, with their bytes.
pub type Writes = Vec<(PathBuf, Arc<[u8]>)>;

const FOLDER: &str = "pictures";
/// The folder in the system's one for temporary files, where the app has none of its own.
const TEMPORARY: &str = "glyphcraft-pictures";

/// The folder of the app's own for pictures of fonts that were never saved.
pub fn folder() -> PathBuf {
    // The browser has no folders: a picture is an uploaded file by its name.
    if cfg!(target_arch = "wasm32") {
        return PathBuf::from("/").join(FOLDER);
    }
    let own = crate::crash::folder().and_then(|dir| Some(dir.parent()?.join(FOLDER)));
    own.unwrap_or_else(|| std::env::temp_dir().join(TEMPORARY))
}

/// Whether `file` is a picture in [`folder`].
pub fn holds(file: &Path) -> bool {
    file.is_absolute() && !file.components().any(|c| c == Component::ParentDir) && file.starts_with(folder())
}

/// The folder for the images of the font whose image paths start from the folder of `path`
/// ([`crate::DocState::image_base`]).
pub fn beside(path: &Path) -> PathBuf {
    if path.file_name().is_some_and(|name| name == glyphcraft_format::folder::MAIN) {
        return path.with_file_name(glyphcraft_format::folder::IMAGES);
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    path.parent().unwrap_or(Path::new("")).join(format!("{stem} images"))
}

/// `name` as the stem of a file's name that stands apart from that of another glyph also where capitals and small letters
/// count as one.
pub fn file_stem(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c {
            '.' if out.is_empty() => out.push('_'),
            '.' | '-' | '_' => out.push(c),
            c if c.is_alphanumeric() => {
                out.push(c);
                if c.is_uppercase() {
                    out.push('_');
                }
            }
            _ => out.push('_'),
        }
    }
    // Windows has no files of these names.
    let first = out.split('.').next().unwrap_or_default();
    if matches!(first, "aux" | "con" | "nul" | "prn") { format!("_{out}") } else { out }
}

/// Files on their way into one folder. None takes the place of a file with other content.
pub struct Placing {
    folder: PathBuf,
    /// By lower-case name, the bytes there.
    taken: HashMap<String, Arc<[u8]>>,
    pub writes: Writes,
}

impl Placing {
    pub fn new(folder: PathBuf) -> Placing {
        Placing { folder, taken: HashMap::new(), writes: Vec::new() }
    }

    /// Into the folder for images of the font at `to`, where `writes` are on their way already.
    pub fn beside(to: &Path, writes: &Writes) -> Placing {
        let mut placing = Placing::new(beside(to));
        for (file, bytes) in writes {
            if let Some(name) = file.file_name().and_then(|n| n.to_str()) {
                placing.taken.insert(name.to_lowercase(), Arc::clone(bytes));
            }
        }
        placing
    }

    /// Adds what is still to write to `writes`.
    pub fn finish(mut self, writes: &mut Writes) -> Result<()> {
        for (file, _) in &self.writes {
            crate::cmd::file_io::check_write(file)?;
        }
        writes.append(&mut self.writes);
        Ok(())
    }

    /// Where `bytes` go: under `name`, or with a number.
    pub fn put(&mut self, name: &str, bytes: &Arc<[u8]>) -> Result<PathBuf> {
        let (stem, ext) = name_parts(name);
        for name in numbered(&stem, ext.as_deref()) {
            let (lower, file) = (name.to_lowercase(), self.folder.join(&name));
            if let Some(held) = self.taken.get(&lower) {
                if held == bytes {
                    return Ok(file);
                }
                continue;
            }
            match at(&file, bytes) {
                At::Other => continue,
                At::Same => {}
                At::Nothing => self.writes.push((file.clone(), Arc::clone(bytes))),
            }
            self.taken.insert(lower, Arc::clone(bytes));
            return Ok(file);
        }
        Err(EngineError::Io(format!("no free name for {name} in {}", self.folder.display())))
    }
}

impl Session {
    /// Where new pictures of the active document go, by the names of their glyphs, with the path its font names each by.
    /// Nothing is written yet: [`Session::write_pictures`].
    pub fn place_pictures<'p>(&self, pictures: impl IntoIterator<Item = (&'p str, &'p Arc<[u8]>)>) -> Result<(Writes, Vec<String>)> {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let folder = match self.active().and_then(|doc| doc.image_base()) {
            Some(path) => beside(&std::path::absolute(&path).unwrap_or(path)),
            None if cfg!(target_arch = "wasm32") => PathBuf::new(),
            None => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                folder().join(format!("{now}-{}", NUMBER.fetch_add(1, Ordering::Relaxed)))
            }
        };
        let mut placing = Placing::new(folder);
        let mut paths = Vec::new();
        for (glyph, bytes) in pictures {
            let file = placing.put(&format!("{}.png", file_stem(glyph)), bytes)?;
            let stored = file.to_str().and_then(|file| self.stored_image_path(file));
            paths.push(stored.ok_or_else(|| EngineError::Io(format!("{} cannot be named in a font", file.display())))?);
        }
        for (file, _) in placing.writes.iter().filter(|(file, _)| !holds(file)) {
            crate::cmd::file_io::check_write(file)?;
        }
        Ok((placing.writes, paths))
    }

    /// Writes all of them or none.
    pub fn write_pictures(&mut self, writes: Writes) -> Result<()> {
        #[cfg(target_arch = "wasm32")]
        for (file, bytes) in writes {
            self.assets.memory.insert(file.to_string_lossy().into_owned(), bytes);
        }
        #[cfg(not(target_arch = "wasm32"))]
        for (n, (file, bytes)) in writes.iter().enumerate() {
            let write = || -> Result<()> {
                if let Some(folder) = file.parent() {
                    std::fs::create_dir_all(folder).map_err(|e| EngineError::Io(format!("cannot make {}: {e}", folder.display())))?;
                }
                Ok(glyphcraft_format::write_new(file, bytes)?)
            };
            // The app's own folder is at a place no parameter names; the others were checked when they were placed.
            if let Err(why) = if holds(file) { file_access::unguarded(write) } else { write() } {
                take_back(writes.get(..n).unwrap_or_default());
                return Err(why);
            }
        }
        Ok(())
    }
}

/// Removes the files `written`, where nothing could be finished. One that another program changed since stays.
#[cfg(not(target_arch = "wasm32"))]
pub fn take_back(written: &[(PathBuf, Arc<[u8]>)]) {
    for (file, bytes) in written {
        if std::fs::read(file).is_ok_and(|now| now.as_slice() == bytes.as_ref()) {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Before `font` is written with its image paths told from the folder of `to`: its pictures and scans in [`folder`] go to its own
/// folder for images ([`beside`]), in `writes`, and it names them there. So do those in the font's folder when it is one, its
/// paths were told from `from`, and it goes to another folder.
pub fn carry(font: &mut Font, from: Option<&Path>, to: &Path, writes: &mut Writes) -> Result<()> {
    let main = |path: &Path| path.file_name().is_some_and(|name| name == glyphcraft_format::folder::MAIN);
    let images = |path: &Path| std::path::absolute(beside(path)).ok().and_then(|path| crate::assets::normalize(&path));
    let old = from.filter(|from| main(from) && main(to)).and_then(images).filter(|old| images(to).as_ref() != Some(old));
    let in_old = |file: &Path| old.as_ref().is_some_and(|old| file.starts_with(old));
    let base = std::path::absolute(to).ok().and_then(|p| p.parent().map(Path::to_path_buf));
    let Some(base) = base else { return Ok(()) };
    let mut placing = Placing::beside(to, writes);
    let mut placed: HashMap<PathBuf, String> = HashMap::new();
    let mut place = |path: &str| -> Result<Option<String>> {
        let Some(file) = crate::assets::normalize(&base.join(path)).filter(|file| holds(file) || in_old(file)) else { return Ok(None) };
        if !placed.contains_key(&file) {
            // One that is gone stays a path that leads nowhere, which the font shows as missing.
            let read = || crate::io::read_file(&file);
            let Ok(bytes) = (if holds(&file) { file_access::unguarded(read) } else { read() }) else { return Ok(None) };
            let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("image.png");
            let new = placing.put(name, &Arc::from(bytes))?;
            let new = std::path::absolute(&new).ok().and_then(|new| crate::assets::relative_to(new.to_str()?, None, &base));
            placed.extend(new.map(|new| (file.clone(), new)));
        }
        Ok(placed.get(&file).cloned())
    };
    for i in 0..font.glyphs.len() {
        let Some(glyph) = font.glyphs.as_arcs().get(i).cloned() else { continue };
        let mut renames = HashMap::new();
        for layer in &glyph.layers {
            for path in crate::assets::images_of(layer).into_iter().filter_map(|image| image.path.as_deref()) {
                if let Some(new) = place(path)? {
                    renames.insert((layer.master.clone(), path.to_owned()), new);
                }
            }
        }
        drop(glyph);
        crate::image_carry::rename(font, i, &renames);
    }
    let mut moved: HashMap<String, String> = HashMap::new();
    for path in font.scans.iter().filter_map(|page| page.file.as_deref()) {
        moved.extend(place(path)?.map(|new| (path.to_owned(), new)));
    }
    crate::kept_pages::rewrite_paths(font, |path| moved.get(path).cloned());
    placing.finish(writes)
}

/// Gives the finished pictures of `font`, which is on its way to `to`, their places in its folder for images: in `writes` what is
/// still to write. A picture that lies there already is used again. No save removes one: whether another font names it cannot be
/// told.
pub fn place_finished(font: &mut Font, finished: &crate::scan_view::Finished, to: &Path, writes: &mut Writes) -> Result<()> {
    let base = std::path::absolute(to).ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let mut placing = Placing::beside(to, writes);
    finished.settle(font, &mut |name, bytes| {
        let file = placing.put(name, bytes)?;
        let told = std::path::absolute(&file).ok().and_then(|file| crate::assets::relative_to(file.to_str()?, None, &base));
        told.ok_or_else(|| EngineError::Io(format!("{} cannot be named in a font", file.display())))
    })?;
    placing.finish(writes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_in_the_folder_itself_are_the_apps_own() {
        let dir = folder();
        assert!(holds(&dir.join("1/a.png")));
        assert!(!holds(&dir.join("../secret.png")));
        assert!(!holds(Path::new("pictures/a.png")));
    }

    #[test]
    fn capitals_and_small_letters_get_names_that_differ_without_case() {
        assert_eq!(file_stem("A.ss01"), "A_.ss01");
        assert_eq!(file_stem("a.ss01"), "a.ss01");
        assert_eq!(file_stem(".notdef"), "_notdef");
        assert_eq!(file_stem("con"), "_con");
    }
}
