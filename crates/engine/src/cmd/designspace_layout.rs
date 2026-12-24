//! How `file.saveAs` lays out a designspace on disk: the folders of the master and instance UFOs,
//! the family name and the canonical form (`convert --to designspace`, M12.101).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_fontinfo::target::instance_name;
use glyphcraft_model::plist::Value;
use glyphcraft_model::{Family, FileStore, Font, Instance};

use super::style_links::StyleLinks;
use super::*;
use crate::io::SaveFormat;
use crate::params::Params;

/// The parameter an instance names its UFO file with.
const UFO_FILENAME: &str = "UFO Filename";
/// The other parameters that name it: a full file name, and one without its extension.
const FULL_FILENAME: &str = "com.schriftgestaltung.Glyphs.fullFilename";
const FILE_NAME: &str = "fileName";
/// Longest folder or family name, in bytes.
const MAX_NAME: usize = 255;
/// The keys only a designspace takes.
pub(super) const KEYS: [&str; 4] = ["masterDir", "instanceDir", "familyName", "normalize"];

/// A folder name relative to the designspace: no root, no `..`, no control characters.
fn folder<'a>(p: &Params<'_>, key: &str, value: &'a str) -> Result<&'a str> {
    let trimmed = value.trim_end_matches('/');
    let parts_ok = trimmed.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
    if trimmed.is_empty()
        || trimmed.len() > MAX_NAME
        || trimmed.starts_with('/')
        || trimmed.contains('\\')
        || !parts_ok
        || trimmed.chars().any(char::is_control)
    {
        return Err(p.bad(format!("`{key}` must be a folder beside the designspace, written with `/` and without `..`")));
    }
    Ok(trimmed)
}

fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The file names given out in one folder, each once.
#[derive(Default)]
struct Names {
    taken: HashSet<String>,
    /// The number the next repeat of a name gets.
    next: HashMap<String, usize>,
}

impl Names {
    /// `name`, or with `-2`, `-3`… before its extension while it is taken.
    fn free(&mut self, name: String) -> String {
        if self.taken.insert(name.clone()) {
            return name;
        }
        let (stem, extension) = name.rsplit_once('.').unwrap_or((name.as_str(), "ufo"));
        let n = self.next.entry(name.clone()).or_insert(2);
        loop {
            let new = format!("{stem}-{n}.{extension}");
            *n = n.saturating_add(1);
            if self.taken.insert(new.clone()) {
                return new;
            }
        }
    }
}

/// The UFO file name of an instance without its folder: the one a parameter states, else made of
/// its family (`family` when it has none of its own) and its style.
fn instance_file(inst: &Instance, family: &str) -> String {
    let text = |key: &str| inst.params.get(key).and_then(Value::as_str);
    if let Some(stated) = text(UFO_FILENAME).or_else(|| text(FULL_FILENAME)) {
        return base_name(stated).to_string();
    }
    if let Some(stated) = text(FILE_NAME) {
        return format!("{}.ufo", base_name(stated));
    }
    let clean = |name: &str| name.replace(' ', "").replace(['/', '\\'], "-");
    let family = inst.properties.value("familyNames").or_else(|| text("familyName")).unwrap_or(family);
    format!("{}-{}.ufo", clean(family), clean(instance_name(inst)))
}

/// Moves the files of each renamed UFO (`renamed`: old and new file name) to its new name: a
/// designspace's [`Font::files`] are kept under the file name of the UFO they belong to.
fn move_files(font: &mut Font, renamed: &[(String, String)]) {
    if font.files.is_empty() || renamed.iter().all(|(from, to)| from == to) {
        return;
    }
    let files = std::mem::take(Arc::make_mut(&mut font.files));
    let moved = files.0.into_iter().map(|(path, bytes)| {
        let new = renamed.iter().find_map(|(from, to)| {
            let rest = path.strip_prefix(from.as_str())?.strip_prefix('/')?;
            Some(format!("{to}/{rest}"))
        });
        (new.unwrap_or(path), bytes)
    });
    font.files = Arc::new(FileStore(moved.collect()));
}

/// Applies `masterDir`, `instanceDir`, `familyName` and `normalize` of `p` to `font`, the copy a
/// designspace save writes. Returns what to tell the user about its styles.
pub(super) fn apply(p: &Params<'_>, font: &mut Font, format: SaveFormat) -> Result<Vec<String>> {
    if format != SaveFormat::Designspace {
        if let Some(key) = KEYS.into_iter().find(|k| p.get(k).is_some()) {
            return Err(p.bad(format!("`{key}` applies to a designspace")));
        }
        return Ok(Vec::new());
    }
    let mut warnings = Vec::new();
    if let Some(name) = p.opt_str("familyName")? {
        if name.is_empty() || name.len() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(p.bad("`familyName` must be a name of 1 to 255 characters without control characters"));
        }
        let links = StyleLinks::of(font);
        font.family_name = name.to_string();
        warnings = links.follow(font, &[]);
    }
    let normalize = p.bool_or("normalize", false)?;
    let master_dir = p.opt_str("masterDir")?.map(|d| folder(p, "masterDir", d)).transpose()?;
    let instance_dir = p.opt_str("instanceDir")?.map(|d| folder(p, "instanceDir", d)).transpose()?;
    if normalize {
        // The document is written from the model alone, not patched into the text it was read from.
        Arc::make_mut(&mut font.extra).remove(Family::Designspace, "document");
    }
    if normalize || master_dir.is_some() {
        let mut taken: Vec<String> = Vec::new();
        let mut names = Names::default();
        let mut assigned: Vec<(String, String)> = Vec::new();
        let masters: Vec<_> = font.masters.iter().cloned().collect();
        let mut named: Vec<Option<String>> = Vec::with_capacity(masters.len());
        for m in &masters {
            // A layer source goes with the UFO it is a layer of, however it spells its name.
            let old = glyphcraft_io_ufo::designspace::ufo_of(font, m).map(str::to_string);
            // Masters that share a UFO share the new name too.
            let known = old.as_ref().and_then(|o| assigned.iter().find(|(from, _)| from == o)).map(|(_, to)| to.clone());
            let new = match (known, &old) {
                (Some(to), _) => to,
                (None, _) if m.extra.get(Family::Designspace, "layer").is_some() && old.is_none() => {
                    named.push(None);
                    continue;
                }
                (None, Some(o)) if !normalize => {
                    let base = names.free(base_name(o).to_string());
                    match master_dir {
                        Some(dir) => format!("{dir}/{base}"),
                        None => o.clone(),
                    }
                }
                (None, _) => {
                    let base = names.free(glyphcraft_io_ufo::designspace::ufo_file_name(font, m, &taken));
                    match master_dir {
                        Some(dir) => format!("{dir}/{base}"),
                        None => base,
                    }
                }
            };
            taken.push(base_name(&new).to_string());
            if let Some(o) = old {
                assigned.push((o, new.clone()));
            }
            named.push(Some(new));
        }
        move_files(font, &assigned);
        let list = Arc::make_mut(&mut font.masters);
        for (m, new) in list.iter_mut().zip(named) {
            if let Some(new) = new {
                m.extra.insert(Family::Designspace, "filename", Value::String(new.into()));
            }
        }
    }
    if let Some(dir) = instance_dir {
        let family = font.family_name.clone();
        let mut names = Names::default();
        let list = Arc::make_mut(&mut font.instances);
        for inst in list.iter_mut() {
            let base = names.free(instance_file(inst, &family));
            inst.params.set(UFO_FILENAME, Value::String(format!("{dir}/{base}").into()));
        }
    }
    Ok(warnings)
}
