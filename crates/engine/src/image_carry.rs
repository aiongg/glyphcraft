//! Part of `image_carry`: what no area uses of it.

pub use glyphcraft_engine_masters::image_carry::*;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_format::output;
use glyphcraft_io_ufo::images::{self, MAX_CONVERTED};
use glyphcraft_model::Font;

use crate::{EngineError, Result};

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

/// Writes the files [`out_of_ufo`] planned; `created` takes them back when the save fails.
pub(crate) fn write(writes: &Writes, created: &mut crate::io::Created) -> Result<()> {
    for (path, bytes) in writes {
        if let Some(parent) = path.parent() {
            created.folder(parent)?;
        }
        created.file(path, bytes)?;
    }
    Ok(())
}
