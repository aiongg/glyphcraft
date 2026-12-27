//! Part of `cmd::format_module`: what no area uses of it.

pub use glyphcraft_engine_automation::cmd::format_module::*;

use glyphcraft_plugins::Mode;
use glyphcraft_plugins::{Kind, format};
use serde_json::{Value, json};

use super::*;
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
