//! What a request of an agent in the open window may not do, whatever command or batch step it names
//! ([`Session::set_for_agent`]): reach a file outside its folders through a link it brought into a font, lose unsaved
//! work without `discard`, or change what is kept for the person.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use serde_json::Value;

use crate::{DocState, EngineError, Result, Session, file_access, include_files};

/// Commands that change what is installed for the person.
const INSTALLS: &[&str] =
    &["plugin.installFromFile", "plugin.setEnabled", "pluginManager.install", "pluginManager.remove", "pluginManager.reloadIndexes"];
/// Commands that give up work no later Undo may bring back.
const GIVES_UP: &[&str] = &["file.revertTo", "file.revertToSaved", "edit.clearHistory"];
/// The entries of the settings store that are the app's own record of what was done, not choices of the person.
const RECORDS: &[&str] = &["file.recentDocuments", "export.keptSettings", "start.chooserPicks", "start.newFont", "filter.last", "filter.lastSteps"];

fn refused(id: &str, message: impl Into<String>) -> EngineError {
    EngineError::BadParams { command: id.to_string(), message: message.into() }
}

fn discards(params: &Value, document: u64) -> bool {
    match params.get("discard") {
        Some(Value::Bool(yes)) => *yes,
        Some(Value::Array(ids)) => ids.iter().any(|v| v.as_u64() == Some(document)),
        _ => false,
    }
}

/// Refuses command `id` by its name, before it runs; also a step of a batch.
pub(crate) fn refuse(s: &Session, id: &str, params: &Value) -> Result<()> {
    if INSTALLS.contains(&id) {
        return Err(refused(id, "only the person changes what is installed"));
    }
    let accepts = id == "file.reviewExternalChanges" && params.get("accept").is_some_and(|a| !a.is_null() && a.as_str() != Some("none"));
    let document = s.active().map_or(0, |doc| doc.id);
    if (accepts || GIVES_UP.contains(&id)) && !discards(params, document) {
        return Err(refused(id, "this can give up unsaved work: pass discard: true to do it"));
    }
    Ok(())
}

/// What stood before a command.
pub(crate) struct Before {
    docs: Vec<DocState>,
    settings: BTreeMap<String, Value>,
    links: HashSet<PathBuf>,
}

impl Before {
    pub(crate) fn of(s: &Session) -> Before {
        Before { docs: s.docs.clone(), settings: choices(s), links: links(s) }
    }

    /// Judges what command `id` did; an error rolls it back.
    pub(crate) fn judge(&self, s: &Session, id: &str, params: &Value) -> Result<()> {
        if choices(s) != self.settings {
            return Err(refused(id, "Settings belong to the person: an agent changes nothing that is kept there"));
        }
        for before in &self.docs {
            if discards(params, before.id) {
                continue;
            }
            // Work that was undone and not brought back is in no file.
            let lost = match s.docs.iter().find(|doc| doc.id == before.id) {
                None => !before.history.redo.is_empty(),
                Some(after) => {
                    before.history.redo.iter().any(|step| !after.history.undo.iter().chain(&after.history.redo).any(|kept| kept.step == step.step))
                }
            };
            if lost {
                return Err(refused(id, format!("`{}` has undone work that this would throw away: pass discard: true", before.title)));
            }
        }
        for link in links(s).difference(&self.links) {
            if file_access::check_read(link).is_err() {
                return Err(refused(id, "a font would link to a file outside the folder agents may read"));
            }
        }
        Ok(())
    }
}

fn choices(s: &Session) -> BTreeMap<String, Value> {
    let mut stored = s.settings().stored().clone();
    stored.retain(|id, _| !RECORDS.contains(&id.as_str()));
    stored
}

/// Every file the open fonts link to: pictures, Import Font and Import Master sources and included feature files. They
/// are read later by whoever draws, exports or saves, so what a request brings in is checked when it comes.
fn links(s: &Session) -> HashSet<PathBuf> {
    let mut links = HashSet::new();
    for doc in &s.docs {
        let path = doc.path.as_deref().and_then(|p| std::path::absolute(p).ok());
        let folder = path.as_deref().and_then(|p| p.parent());
        for glyph in doc.font.glyphs.as_arcs() {
            for image in glyph.layers.iter().flat_map(crate::assets::images_of) {
                let Some(stored) = image.path.as_deref().filter(|p| !p.is_empty() && !crate::assets::is_network_or_device(p)) else { continue };
                let written = std::path::Path::new(stored);
                if written.is_absolute() {
                    links.insert(written.to_path_buf());
                } else if let Some(folder) = folder {
                    links.insert(folder.join(written));
                }
            }
        }
        links.extend(crate::linked::linked_paths(&doc.font, path.as_deref()));
        // Read without the folders, so that a file outside them is seen to be linked.
        let included = file_access::unguarded(|| {
            let dir = path.as_deref().and_then(crate::cmd::source_feature_dir);
            include_files::included_by(&doc.font, dir, doc.changed_includes())
        });
        // A whole path counts also while nothing reads it, as for a font that has no file yet.
        let named = |file: glyphcraft_fea::IncludedFile| file.path.or_else(|| Some(PathBuf::from(file.name)).filter(|name| name.is_absolute()));
        links.extend(included.into_iter().filter_map(named));
    }
    links
}
