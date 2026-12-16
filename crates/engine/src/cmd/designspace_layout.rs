//! How `file.saveAs` lays out a designspace on disk: the folders of the master and instance UFOs,
//! the family name and the canonical form (`convert --to designspace`, M12.101).

use std::sync::Arc;

use glyphcraft_model::plist::Value;
use glyphcraft_model::{Family, Font};

use super::*;
use crate::io::SaveFormat;
use crate::params::Params;

/// The parameter an instance names its UFO file with.
const UFO_FILENAME: &str = "UFO Filename";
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

/// Applies `masterDir`, `instanceDir`, `familyName` and `normalize` of `p` to `font`, the copy a
/// designspace save writes.
pub(super) fn apply(p: &Params<'_>, font: &mut Font, format: SaveFormat) -> Result<()> {
    if format != SaveFormat::Designspace {
        if let Some(key) = KEYS.into_iter().find(|k| p.get(k).is_some()) {
            return Err(p.bad(format!("`{key}` applies to a designspace")));
        }
        return Ok(());
    }
    if let Some(name) = p.opt_str("familyName")? {
        if name.is_empty() || name.len() > MAX_NAME || name.chars().any(char::is_control) {
            return Err(p.bad("`familyName` must be a name of 1 to 255 characters without control characters"));
        }
        font.family_name = name.to_string();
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
        let mut assigned: Vec<(String, String)> = Vec::new();
        let masters: Vec<_> = font.masters.iter().cloned().collect();
        let mut named: Vec<Option<String>> = Vec::with_capacity(masters.len());
        for m in &masters {
            let old = m.extra.get(Family::Designspace, "filename").and_then(Value::as_str).map(str::to_string);
            // Masters that share a UFO share the new name too.
            let known = old.as_ref().and_then(|o| assigned.iter().find(|(from, _)| from == o)).map(|(_, to)| to.clone());
            let new = match (known, &old) {
                (Some(to), _) => to,
                (None, _) if m.extra.get(Family::Designspace, "layer").is_some() && old.is_none() => {
                    named.push(None);
                    continue;
                }
                (None, Some(o)) if !normalize => {
                    let base = base_name(o).to_string();
                    match master_dir {
                        Some(dir) => format!("{dir}/{base}"),
                        None => o.clone(),
                    }
                }
                (None, _) => {
                    let base = glyphcraft_io_ufo::designspace::ufo_file_name(font, m, &taken);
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
        let list = Arc::make_mut(&mut font.masters);
        for (m, new) in list.iter_mut().zip(named) {
            if let Some(new) = new {
                m.extra.insert(Family::Designspace, "filename", Value::String(new.into()));
            }
        }
    }
    if let Some(dir) = instance_dir {
        let family = font.family_name.replace(' ', "");
        let list = Arc::make_mut(&mut font.instances);
        for inst in list.iter_mut() {
            let named = inst.params.get(UFO_FILENAME).and_then(Value::as_str).map(base_name).map(str::to_string);
            let base = named.unwrap_or_else(|| format!("{family}-{}.ufo", inst.name.replace(' ', "")));
            inst.params.set(UFO_FILENAME, Value::String(format!("{dir}/{base}").into()));
        }
    }
    Ok(())
}
