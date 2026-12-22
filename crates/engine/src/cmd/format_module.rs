//! Format modules (`glyphcraft_plugins::format`): `file.open` reads a file through one, and
//! `file.exportWithModule` writes the font through one. Row: `plugin.kind.fileFormat`.
//!
//! The host reads and writes the files. A module sees the bytes of the one file being opened, or
//! the font being exported, and nothing else. The font it returns is read as a native file is, so
//! it passes the same checks; its document is view-only, since Save cannot write the format.

use std::path::Path;
use std::sync::Arc;

use glyphcraft_model::{Font, SourceFormat};
use glyphcraft_plugins::Mode;
use glyphcraft_plugins::{Installed, Kind, Plugin, format};
use serde_json::{Map, Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.exportWithModule",
            "(format module name)",
            [],
            None,
            "{module: id, path: string, params?: object (the module's parameters; missing ones take their defaults)} write the font to path through an installed, turned-on format module. The path ends in one of the module's extensions; a file there is replaced. The document keeps its own file. Linked glyphs and masters are left out, as in a save. A module that fails writes nothing → {path, module, bytes}",
            has_doc,
            export
        )
        .files(const { &[FileParam::write("path")] })
        .writes_files(),
    ]
}

/// The lower-case extension of a file name or path.
pub(super) fn extension_of(name: &str) -> Option<String> {
    Path::new(name).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase)
}

/// The installed format modules that open files, whether or not they can run now.
fn openers(s: &Session) -> impl Iterator<Item = &Installed> {
    s.extensions().registry.list().iter().filter(|m| m.plugin.manifest().supports(Mode::Open))
}

/// The extensions the format modules that can run now open, sorted, each once.
pub(super) fn open_extensions(s: &Session) -> Vec<String> {
    let ext = s.extensions();
    let mut out: Vec<String> = openers(s)
        .filter(|m| ext.runnable(m.plugin.id(), Kind::Format).is_ok())
        .flat_map(|m| m.plugin.manifest().extensions.iter().cloned())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The module that opens `path` by its extension, `None` when no installed module claims it. An
/// error when the modules that claim it cannot run, or more than one can.
pub(super) fn claimed(s: &Session, path: &Path) -> Result<Option<String>> {
    let Some(extension) = path.to_str().and_then(extension_of) else { return Ok(None) };
    let claiming: Vec<&str> = openers(s).filter(|m| m.plugin.manifest().extensions.contains(&extension)).map(|m| m.plugin.id()).collect();
    let ext = s.extensions();
    let ready: Vec<&str> = claiming.iter().copied().filter(|id| ext.runnable(id, Kind::Format).is_ok()).collect();
    let refused = |message: String| EngineError::Input(format!("cannot open {}: {message}", path.display()));
    match (ready.as_slice(), claiming.first()) {
        ([id], _) => Ok(Some((*id).to_string())),
        ([], None) => Ok(None),
        ([], Some(id)) => Err(refused(ext.runnable(id, Kind::Format).err().unwrap_or_default())),
        (several, _) => Err(refused(format!("several format modules open .{extension}: name one in `module` ({})", several.join(", ")))),
    }
}

/// The module `file.open` reads `path` through: the one `module` names, else by extension.
pub(super) fn for_open(s: &Session, p: &Params, path: &Path) -> Result<Option<String>> {
    match p.opt_str("module")? {
        Some(id) => Ok(Some(id.to_string())),
        None if p.get("params").is_some_and(|v| !v.is_null()) && claimed(s, path)?.is_none() => {
            Err(p.bad("`params` are a format module's: no module opens this file"))
        }
        None => claimed(s, path),
    }
}

/// The module `id`, runnable and able to `mode`, and its resolved parameters.
fn module(s: &Session, id: &str, mode: Mode, given: &Value) -> std::result::Result<(Arc<Plugin>, Map<String, Value>), String> {
    let plugin = s.extensions().runnable(id, Kind::Format)?;
    if !plugin.manifest().supports(mode) {
        let what = if mode == Mode::Open { "open" } else { "export" };
        return Err(format!("module {id:?} does not {what} files"));
    }
    let params = plugin.manifest().validate_params(given).map_err(|e| e.to_string())?;
    Ok((plugin, params))
}

fn file_name(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or_default()
}

/// What reading a file through a module takes: the module, its parameters and the file's bytes.
type ModuleInput = (Arc<Plugin>, Map<String, Value>, Vec<u8>);

fn input(s: &Session, id: &str, path: &Path, given: &Map<String, Value>) -> Result<ModuleInput> {
    let (plugin, params) = module(s, id, Mode::Open, &Value::Object(given.clone())).map_err(|e| cannot_open(path, id, &e))?;
    Ok((plugin, params, crate::io::read_file(path)?))
}

fn cannot_open(path: &Path, id: &str, message: &str) -> EngineError {
    EngineError::Input(format!("cannot open {} with {id}: {message}", path.display()))
}

/// The font the module makes of `bytes`, with the reader's warnings; what went wrong is the module's doing.
fn convert(plugin: &Plugin, params: &Map<String, Value>, path: &Path, bytes: &[u8]) -> std::result::Result<(Font, Vec<String>), String> {
    let out = format::open(plugin, plugin.limits(), file_name(path), params, bytes).map_err(|e| e.to_string())?;
    let (mut font, warnings) = glyphcraft_format::load_reporting(&out).map_err(|e| e.to_string())?;
    // Save has no writer for the module's format, and must not put another one in its file.
    font.source.format = SourceFormat::Binary;
    font.source.compressed = false;
    Ok((font, warnings))
}

/// The font in the file at `path` as the module `id` reads it with the parameters `given`.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn read(s: &Session, id: &str, path: &Path, given: &Map<String, Value>) -> Result<(Font, Vec<String>)> {
    let (plugin, params, bytes) = input(s, id, path, given)?;
    convert(&plugin, &params, path, &bytes).map_err(|e| cannot_open(path, id, &e))
}

/// SHA-256 of the installed module `id`, lowercase hex; empty when it is not installed or its file is not known.
pub(super) fn installed_sha256(s: &Session, id: &str) -> String {
    s.extensions().registry.get(id).map(|m| m.sha256.clone()).unwrap_or_default()
}

/// The font for `file.open`, with its `params`, the reader's warnings, and what reads the file the same way again. A
/// failure of the module is noted against it.
pub(super) fn open(s: &mut Session, p: &Params, id: &str, path: &Path) -> Result<(Font, Vec<String>, crate::OpenedThrough)> {
    let given = p.opt_object("params")?.cloned().unwrap_or_default();
    let (plugin, params, bytes) = input(s, id, path, &given)?;
    let (font, warnings) = convert(&plugin, &params, path, &bytes).map_err(|message| {
        s.extensions_mut().note_module_error(id, &message);
        cannot_open(path, id, &message)
    })?;
    let through = crate::OpenedThrough { module: id.to_string(), params, sha256: installed_sha256(s, id) };
    Ok((font, warnings, through))
}

fn export(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.exportWithModule", v)?;
    let id = p.str("module")?;
    let path = std::path::PathBuf::from(p.str("path")?);
    let given = p.get("params").cloned().unwrap_or(Value::Null);
    let (plugin, params) = module(s, id, Mode::Export, &given).map_err(|e| p.bad(e))?;
    let extensions = &plugin.manifest().extensions;
    // Only the module's own kind of file is ever replaced: never a source in another format.
    if !path.to_str().and_then(extension_of).is_some_and(|e| extensions.contains(&e)) {
        return Err(p.bad(format!("`path` must end in .{}", extensions.join(" or ."))));
    }
    let mut font = crate::linked::unlinked(s.font()?).into_owned();
    font.source.compressed = false;
    let native = glyphcraft_format::save(&font)?;
    let bytes = match format::export(&plugin, plugin.limits(), file_name(&path), &params, &native) {
        Ok(bytes) => bytes,
        Err(e) => {
            let message = e.to_string();
            s.extensions_mut().note_module_error(id, &message);
            return Err(p.bad(message));
        }
    };
    crate::work::seal()?;
    glyphcraft_format::write_atomic(&path, &bytes)?;
    Ok(json!({"path": path.to_string_lossy(), "module": id, "bytes": bytes.len()}))
}
