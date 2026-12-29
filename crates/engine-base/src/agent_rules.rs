//! What a request of an agent in the open window may not do, whatever command or batch step it names
//! ([`Session::set_for_agent`]): add or re-aim a link of a font, lose unsaved
//! work without `discard`, or change what is kept for the person.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use crate::settings::UserSettings;
use glyphcraft_model::Font;

use serde_json::Value;

use crate::{DocState, EngineError, HistoryEntry, Result, Session, file_access, include_files};

/// Commands that change what is installed for the person.
const INSTALLS: &[&str] =
    &["plugin.installFromFile", "plugin.setEnabled", "pluginManager.install", "pluginManager.remove", "pluginManager.reloadIndexes"];
/// Commands that replace a project's unsaved work, which has no Undo. Every other `project.` command is in
/// [`PROJECT_KEEPS`]; a test holds the two tables against the command list.
pub const PROJECT_REPLACES: &[&str] = &["project.revertInstances"];
/// Commands of projects that edit what they are told to, write files, or ask for `discard` themselves.
pub const PROJECT_KEEPS: &[&str] = &[
    "project.addInstance",
    "project.close",
    "project.describe",
    "project.duplicateInstances",
    "project.editInstance",
    "project.editRow",
    "project.export",
    "project.linkFont",
    "project.list",
    "project.moveInstances",
    "project.open",
    "project.openRecovered",
    "project.removeInstances",
    "project.save",
    "project.setExportDestination",
    "project.vtp",
];
/// The entries of the settings store that are the app's own record of what was done, not choices of the person.
const RECORDS: &[&str] = &["file.recentDocuments", "export.keptSettings", "start.chooserPicks", "start.newFont", "filter.last", "filter.lastSteps"];

fn refused(id: &str, message: impl Into<String>) -> EngineError {
    EngineError::BadParams { command: id.to_string(), message: message.into() }
}

fn discards(params: &Value, id: u64) -> bool {
    match params.get("discard") {
        Some(Value::Bool(yes)) => *yes,
        Some(Value::Array(ids)) => ids.iter().any(|v| v.as_u64() == Some(id)),
        _ => false,
    }
}

/// Refuses command `id` by its name, before it runs; also a step of a batch.
pub(crate) fn refuse(s: &Session, id: &str, params: &Value) -> Result<()> {
    if INSTALLS.contains(&id) {
        return Err(refused(id, "only the person changes what is installed"));
    }
    let accepts = id == "file.reviewExternalChanges" && params.get("accept").is_some_and(|a| !a.is_null() && a.as_str() != Some("none"));
    // The font a review names, else the active one.
    let named = params.get("font").and_then(|font| crate::doc_ref::find(s, font).ok());
    let document = named.or_else(|| s.active().map(|doc| doc.id)).unwrap_or(0);
    let replaces = PROJECT_REPLACES.contains(&id) && s.projects().iter().any(|p| p.modified() && !discards(params, p.id));
    if (accepts && !discards(params, document)) || replaces {
        return Err(refused(id, "this can give up unsaved work: pass discard: true to do it"));
    }
    Ok(())
}

/// The work that stood before a command, or before one step of it: of each font what tells it apart, not its history.
pub(crate) struct Work {
    docs: Vec<Held>,
    projects: Vec<u64>,
    files: u64,
}

/// One font's unsaved and undone work.
struct Held {
    id: u64,
    title: String,
    font: Arc<Font>,
    modified: bool,
    font_modified: bool,
    changed_includes: bool,
    /// The numbers of the steps of its history.
    undo: Vec<u64>,
    redo: Vec<u64>,
    dropped: usize,
}

fn numbers(steps: &[HistoryEntry]) -> Vec<u64> {
    steps.iter().map(|step| step.step).collect()
}

impl Work {
    pub(crate) fn of(s: &Session) -> Work {
        let held = |doc: &DocState| Held {
            id: doc.id,
            title: doc.title.clone(),
            font: Arc::clone(&doc.font),
            modified: doc.modified(),
            font_modified: doc.font_modified(),
            changed_includes: !doc.changed_includes().is_empty(),
            undo: numbers(&doc.history.undo),
            redo: numbers(&doc.history.redo),
            dropped: doc.history.dropped,
        };
        let projects = s.projects().iter().filter(|p| p.modified()).map(|p| p.id).collect();
        Work { docs: s.docs.iter().map(held).collect(), projects, files: glyphcraft_format::written::mark() }
    }

    /// Refuses what left unsaved work nowhere: judged by what is gone, whatever the command.
    pub(crate) fn judge(&self, s: &Session, id: &str, params: &Value) -> Result<()> {
        let wrote = glyphcraft_format::written::mark() != self.files;
        for before in &self.docs {
            if discards(params, before.id) {
                continue;
            }
            let lost = match s.docs.iter().find(|doc| doc.id == before.id) {
                None => !before.redo.is_empty() || (before.modified && !wrote),
                Some(after) => given_up(before, after, wrote),
            };
            if lost {
                return Err(refused(id, format!("this would throw away unsaved or undone work of `{}`: pass discard: true", before.title)));
            }
        }
        if self.projects.iter().any(|&project| !discards(params, project) && !s.projects().iter().any(|p| p.id == project)) && !wrote {
            return Err(refused(id, "this would throw away the unsaved work of a project: pass discard: true"));
        }
        Ok(())
    }
}

/// Whether a step of the history `before` is gone from the one `after`, in one pass over both.
fn steps_lost(before: &Held, after: &DocState) -> bool {
    let same = |held: &[u64], now: &[HistoryEntry]| held.iter().copied().eq(now.iter().map(|step| step.step));
    if same(&before.undo, &after.history.undo) && same(&before.redo, &after.history.redo) {
        return false;
    }
    let kept: HashSet<u64> = after.history.undo.iter().chain(&after.history.redo).map(|step| step.step).collect();
    let gone = |held: &[u64]| held.iter().any(|step| !kept.contains(step));
    // What was undone is in no file. The oldest steps make room for new ones, which `dropped` counts.
    gone(&before.redo) || (after.history.dropped <= before.dropped && gone(&before.undo))
}

fn given_up(before: &Held, after: &DocState, wrote: bool) -> bool {
    if steps_lost(before, after) {
        return true;
    }
    // Back at what the file holds with nothing written: a close asks nothing of such a font. An Undo leaves the work
    // among the steps to redo, which a close does ask about.
    let font = before.font_modified
        && !after.font_modified()
        && !Arc::ptr_eq(&after.font, &before.font)
        && !after.history.redo.iter().any(|step| Arc::ptr_eq(&step.font, &before.font));
    let includes = before.changed_includes && after.changed_includes().is_empty();
    !wrote && (font || includes)
}

/// What stood before a request's command.
pub(crate) struct Before {
    work: Work,
    settings: UserSettings,
    /// What each open font linked to, by the font's id.
    links: HashMap<u64, HashSet<PathBuf>>,
}

impl Before {
    pub(crate) fn of(s: &Session) -> Before {
        Before { work: Work::of(s), settings: s.settings().clone(), links: s.docs.iter().map(|doc| (doc.id, links(doc))).collect() }
    }

    /// Judges what command `id` did; an error rolls it back.
    pub(crate) fn judge(&self, s: &Session, id: &str, params: &Value) -> Result<()> {
        if choices(s.settings()) != choices(&self.settings) {
            return Err(refused(id, "Settings belong to the person: an agent changes nothing that is kept there"));
        }
        // The steps of a batch were judged one by one, each with its own `discard`.
        if id != "command.batch" {
            self.work.judge(s, id, params)?;
        }
        let wrote = glyphcraft_format::written::mark() != self.work.files;
        for (doc, mut now) in s.docs.iter().map(|doc| (doc.id, links(doc))) {
            // A font the request opened counts from when it was opened, also inside a batch.
            let opened = s.opened_links.iter().find(|(id, _)| *id == doc).map(|(_, links)| links);
            let allowed = |link: &PathBuf| link.is_absolute() && file_access::check_read(link).is_ok();
            if let Some(had) = self.links.get(&doc).or(opened) {
                now.retain(|link| !had.contains(link));
                if !now.is_empty() {
                    let stays = if wrote { " (files it wrote stay)" } else { "" };
                    return Err(refused(id, format!("an agent adds no link to a file and changes none: the person does{stays}")));
                }
            }
            if !self.links.contains_key(&doc) && !opened.unwrap_or(&now).iter().all(allowed) {
                return Err(refused(id, "a font would link to a file outside the folder agents may read"));
            }
        }
        Ok(())
    }

    /// Puts back the app's records that hold choices of the person, after a command that passed: what an agent exports
    /// with is not what the person's dialog proposes next.
    pub(crate) fn put_back(&self, s: &mut Session) {
        for &record in RECORDS.iter().filter(|&&record| record != "file.recentDocuments") {
            s.settings_mut().put_back(record, &self.settings);
        }
    }
}

fn choices(settings: &UserSettings) -> BTreeMap<String, Value> {
    let mut stored = settings.stored().clone();
    stored.retain(|id, _| !RECORDS.contains(&id.as_str()));
    stored
}

/// Every file a font links to, found or not: pictures, Import Font and Import Master sources and included feature files,
/// each by where it leads, links followed. A relative link of a font with no file stays relative: it has no folder yet.
pub(crate) fn links(doc: &DocState) -> HashSet<PathBuf> {
    let path = doc.path.as_deref().and_then(|p| std::path::absolute(p).ok());
    let folder = path.as_deref().and_then(|p| p.parent());
    let placed = |written: &std::path::Path| match folder {
        Some(folder) => folder.join(written),
        None => written.to_path_buf(),
    };
    let mut links = HashSet::new();
    for glyph in doc.font.glyphs.as_arcs() {
        for image in glyph.layers.iter().flat_map(crate::assets::images_of) {
            let Some(stored) = image.path.as_deref().filter(|p| !p.is_empty() && !crate::assets::is_network_or_device(p)) else { continue };
            links.insert(placed(std::path::Path::new(stored)));
        }
    }
    links.extend(crate::linked::written_links(&doc.font).map(|written| placed(std::path::Path::new(written))));
    // Read without the folders, so that a file outside them is seen to be linked.
    let dir = path.as_deref().and_then(crate::cmd::source_feature_dir);
    let included = file_access::unguarded(|| include_files::included_by(&doc.font, dir.clone(), doc.changed_includes()));
    links.extend(
        included
            .into_iter()
            .map(|file| file.path.unwrap_or_else(|| dir.as_ref().map_or_else(|| PathBuf::from(&file.name), |dir| dir.join(&file.name)))),
    );
    links.into_iter().map(followed).collect()
}

/// `link` with the links of the file system followed, as far as what it names is there.
fn followed(link: PathBuf) -> PathBuf {
    if !link.is_absolute() {
        return link;
    }
    std::fs::canonicalize(&link).ok().or_else(|| Some(std::fs::canonicalize(link.parent()?).ok()?.join(link.file_name()?))).unwrap_or(link)
}
