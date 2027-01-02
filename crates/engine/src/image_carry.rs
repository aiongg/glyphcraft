//! Part of `image_carry`: what no area uses of it.

pub use glyphcraft_engine_masters::image_carry::*;

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use glyphcraft_format::output;
use glyphcraft_io_ufo::images::MAX_CONVERTED;
use glyphcraft_model::Font;

pub(crate) use crate::own_pictures::Writes;
use crate::{EngineError, Result};

/// What [`out_of_font`] did.
#[derive(Default)]
pub(crate) struct Carried {
    /// The files to write beside the new file.
    pub writes: Writes,
    /// The paths in [`Font::files`] of the images that leave the font.
    pub keys: BTreeSet<String>,
}

/// Writes the images `font` holds, of its UFO's `images/` folder or packed, into the folder for images that goes with `to`
/// ([`crate::own_pictures::beside`]), and names them there, told from the folder of `told_from`: the changes to `font`, and the
/// files still to write ([`write`]). Only those go that `which` says by their path in [`Font::files`] and their bytes. Without
/// `to`, only says which files would leave. An error when a file would
/// be written outside the automation write root; nothing is written here.
pub(crate) fn out_of_font(font: &mut Font, to: Option<&Path>, told_from: Option<&Path>, which: &dyn Fn(&str, &[u8]) -> bool) -> Result<Carried> {
    let base = told_from.and_then(|path| std::path::absolute(path).ok()).and_then(|path| path.parent().map(Path::to_path_buf));
    let mut out = Carried::default();
    let folder = to.map(|to| {
        let dir = crate::own_pictures::beside(to);
        let name = dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        (dir, name)
    });
    // By the file's path in the store, its new path; by lower-case name, the file taking it.
    let mut placed: HashMap<String, String> = HashMap::new();
    let mut names: HashMap<String, (String, Arc<[u8]>)> = HashMap::new();
    let mut total = 0usize;
    let files = Arc::clone(&font.files);
    // The new path of the file `key`, which the font names by `path`.
    let mut place = |path: &str, key: String| -> Result<Option<String>> {
        if let Some(new) = placed.get(&key) {
            return Ok(Some(new.clone()));
        }
        let Some(bytes) = files.0.get(&key).filter(|bytes| which(&key, bytes)).cloned() else { return Ok(None) };
        if placed.len() >= MAX_CONVERTED || total.saturating_add(bytes.len()) > MAX_CARRIED_BYTES {
            return Ok(None);
        }
        let Some((dir, dir_name)) = &folder else {
            out.keys.insert(key);
            return Ok(None);
        };
        let (stem, ext) = name_parts(path);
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
                    crate::file_access::check_write(&target).map_err(|e| EngineError::Io(format!("refusing to write {}: {e}", target.display())))?;
                    total = total.saturating_add(bytes.len());
                    out.writes.push((target, bytes.clone()));
                }
            }
            names.insert(lower, (name.clone(), bytes.clone()));
            chosen = Some(name);
            break;
        }
        let Some(name) = chosen else { return Ok(None) };
        let new = if told_from == to {
            format!("{dir_name}/{name}")
        } else {
            // Beside another file than its paths are told from until the save tells them anew.
            let file = std::path::absolute(dir.join(&name)).unwrap_or_else(|_| dir.join(&name));
            let Some(file) = file.to_str() else { return Ok(None) };
            base.as_deref().and_then(|base| crate::assets::relative_to(file, None, base)).unwrap_or_else(|| file.to_owned())
        };
        placed.insert(key.clone(), new.clone());
        out.keys.insert(key);
        Ok(Some(new))
    };
    for i in 0..font.glyphs.len() {
        let Some(glyph) = font.glyphs.as_arcs().get(i) else { continue };
        let mut renames = HashMap::new();
        for ((master, path), key) in stored(font, glyph) {
            if let Some(new) = place(&path, key)? {
                renames.insert((master, path), new);
            }
        }
        rename(font, i, &renames);
    }
    let mut moved: HashMap<String, String> = HashMap::new();
    for path in font.scans.iter().filter_map(|page| page.file.as_deref()).filter(|path| crate::links::is_packed(&font.files, path)) {
        moved.extend(place(path, path.to_owned())?.map(|new| (path.to_owned(), new)));
    }
    crate::kept_pages::rewrite_files(font, |path| moved.get(path).cloned());
    if let Some((dir, _)) = folder
        && !out.writes.is_empty()
        && (output::held_file(&dir) || (dir.exists() && !dir.is_dir()))
    {
        return Err(EngineError::Io(format!("cannot write images to {}: it is a file", dir.display())));
    }
    Ok(out)
}

/// Writes the files [`out_of_font`] planned; `created` takes them back when the save fails.
pub(crate) fn write(writes: &Writes, created: &mut crate::io::Created) -> Result<()> {
    for (path, bytes) in writes {
        if let Some(parent) = path.parent() {
            created.folder(parent)?;
        }
        created.new_file(path, bytes)?;
    }
    Ok(())
}
