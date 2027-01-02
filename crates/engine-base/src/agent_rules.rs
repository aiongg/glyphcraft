//! What a request of an agent in the open window may not do, whatever command or batch step it names
//! ([`Session::set_for_agent`]): add or re-aim a link of a font, lose unsaved
//! work without `discard`, or change what is kept for the person.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::settings::UserSettings;
use glyphcraft_compile::live::feature_code;
use glyphcraft_format::includes::{Includes, refusal};
use glyphcraft_model::{Font, Params};

use serde_json::Value;

use crate::project::{ProjectData, ProjectDoc};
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
/// The custom parameters whose value is a name, `;` and feature code.
const CODE_PARAMS: [&str; 6] = ["Add Class", "Add Prefix", "Add Feature", "Replace Class", "Replace Prefix", "Replace Feature"];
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
    if s.agent_refused {
        return Err(refused(id, "a step before this one was refused"));
    }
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

    /// Refuses what a step of a request did: the links it added, and the work it gave up. The steps to redo go when the
    /// whole request ends, so a step that edits a font counts as giving them up.
    pub(crate) fn judge_step(&self, s: &mut Session, id: &str, params: &Value) -> Result<()> {
        if let Some(had) = s.agent_had.clone() {
            judge_links(s, &had, id, "")?;
        }
        self.judge(s, id, params)?;
        for before in self.docs.iter().filter(|before| !before.redo.is_empty()) {
            let edits = s.batch.as_ref().is_some_and(|batch| batch.before.iter().any(|doc| doc.doc == before.id));
            if !edits || s.redo_given_up.contains(&before.id) {
                continue;
            }
            if !discards(params, before.id) && !discards(&s.request_discard, before.id) {
                return Err(refused(id, format!("this would throw away unsaved or undone work of `{}`: pass discard: true", before.title)));
            }
            s.redo_given_up.push(before.id);
        }
        Ok(())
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
    links: Arc<Links>,
}

impl Before {
    pub(crate) fn of(s: &Session) -> Before {
        Before { work: Work::of(s), settings: s.settings().clone(), links: Arc::new(links(s, |_| true)) }
    }

    /// What the steps of the request are judged against.
    pub(crate) fn had(&self) -> Arc<Links> {
        Arc::clone(&self.links)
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
        if s.agent_refused {
            return Err(refused(id, "a step of it was refused"));
        }
        let wrote = glyphcraft_format::written::mark() != self.work.files;
        judge_links(s, &self.links, id, if wrote { " (files it wrote stay)" } else { "" })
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

/// Every place of a font or project that can name a file: a path, or feature code that may include one. A new place is
/// added here and both checks of links see it.
#[derive(Default)]
struct Places<'a> {
    /// The pictures, which have a folder of their own to start from.
    images: Vec<&'a str>,
    paths: Vec<&'a str>,
    code: Vec<&'a str>,
    /// Everything that is or becomes feature code, whole: what it is part of, the name of that, and the text.
    texts: Vec<(&'static str, &'a str, &'a str)>,
}

impl<'a> Places<'a> {
    fn of_font(font: &'a Font) -> Places<'a> {
        let mut places = Places::default();
        for glyph in font.glyphs.as_arcs() {
            let images = glyph.layers.iter().flat_map(crate::assets::images_of);
            places.images.extend(images.filter_map(|image| image.path.as_deref()).filter(|p| !crate::assets::is_network_or_device(p)));
        }
        places.images.extend(font.scans.iter().filter_map(|page| page.file.as_deref()).filter(|p| !crate::assets::is_network_or_device(p)));
        // Prefixes, classes, features and the masters' own code.
        places.code.extend(feature_code(font));
        let entries = &font.features;
        for (kind, entries) in [("prefix", &entries.prefixes), ("class", &entries.classes), ("feature", &entries.features)] {
            for entry in entries {
                // The notes of a feature can give its names, as code.
                let labels = entry.labels.iter().map(|label| label.value.as_str());
                let texts = [entry.code.as_str(), &entry.name, &entry.notes].into_iter().chain(labels);
                places.texts.extend(texts.map(|text| (kind, entry.name.as_str(), text)));
            }
        }
        let count = entries.prefixes.len().saturating_add(entries.classes.len()).saturating_add(entries.features.len());
        places.texts.extend(feature_code(font).skip(count).map(|code| ("feature code", "of a master", code)));
        places.params(&font.info.params);
        font.masters.iter().for_each(|master| places.params(&master.params));
        font.instances.iter().for_each(|instance| places.params(&instance.params));
        places
    }

    /// A project's own places; its font's are the font's.
    fn of_project(project: &'a ProjectData) -> Places<'a> {
        let mut places = Places::default();
        project.instances.iter().for_each(|instance| places.params(&instance.params));
        places
    }

    /// Rows that are off count too: the person ticks them without reading a path.
    fn params(&mut self, params: &'a Params) {
        for param in &params.0 {
            if CODE_PARAMS.contains(&param.name.as_str()) {
                self.texts.extend(param.value.as_str().map(|value| ("custom parameter", param.name.as_str(), value)));
                self.code.extend(param.value.as_str().map(|v| v.split_once(';').map_or(v, |(_, code)| code)));
            } else {
                self.paths.extend(crate::linked::source_path(&param.name, &param.value));
            }
        }
    }

    /// The files named, each by where it leads. A relative path stays relative where there is no `folder` yet, or no `pictures`,
    /// the folder of the images. Included files are read from `dir`.
    fn files(&self, folder: Option<&Path>, pictures: Option<&Path>, dir: Option<PathBuf>, changed: &include_files::IncludeTexts) -> HashSet<PathBuf> {
        let placed = |written: &str, folder: Option<&Path>| folder.map_or_else(|| PathBuf::from(written), |folder| folder.join(written));
        let mut files: HashSet<PathBuf> = self.paths.iter().filter(|p| !p.is_empty()).map(|p| placed(p, folder)).collect();
        files.extend(self.images.iter().filter(|p| !p.is_empty()).map(|p| placed(p, pictures)));
        // Read without the folders, so that a file outside them is seen to be linked. Piece by piece: one that does not
        // read hides nothing of the others.
        for code in &self.code {
            let found = file_access::unguarded(|| include_files::included_from(std::iter::once(*code), dir.clone(), changed));
            files.extend(
                found
                    .into_iter()
                    .map(|file| file.path.unwrap_or_else(|| dir.as_ref().map_or_else(|| PathBuf::from(&file.name), |dir| dir.join(&file.name)))),
            );
        }
        files.into_iter().map(followed).collect()
    }

    /// The includes in the texts, by what is written: two can lead to one file. A text with too much in its includes to
    /// tell them apart counts whole.
    fn includes(&self) -> Includes {
        let mut found = Includes::new();
        for (kind, name, text) in &self.texts {
            for path in glyphcraft_fea::included_paths(text).unwrap_or_else(|| BTreeSet::from([text.to_string()])) {
                found.entry(path).or_insert_with(|| format!("the {kind} {name}"));
            }
        }
        found
    }
}

/// A font or a project, by its id.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Owner {
    Font(u64),
    Project(u64),
}

/// What a font or a project links to.
pub(crate) struct Linked {
    files: HashSet<PathBuf>,
    includes: Includes,
}

/// What each of them links to.
pub(crate) type Links = HashMap<Owner, Linked>;

fn font_links(doc: &DocState) -> Linked {
    let path = doc.path.as_deref().and_then(|p| std::path::absolute(p).ok());
    let base = doc.image_base().and_then(|p| std::path::absolute(p).ok());
    let folder = path.as_deref().and_then(Path::parent);
    let pictures = base.as_deref().and_then(Path::parent);
    let dir = path.as_deref().and_then(crate::cmd::source_feature_dir);
    let places = Places::of_font(&doc.font);
    Linked { files: places.files(folder, pictures, dir, doc.changed_includes()), includes: places.includes() }
}

fn project_links(project: &ProjectDoc) -> Linked {
    let file = project.data.font.as_deref().or(project.path.as_deref());
    let dir = project.data.font.as_deref().and_then(crate::cmd::source_feature_dir);
    let places = Places::of_project(&project.data);
    Linked { files: places.files(file.and_then(Path::parent), None, dir, &Default::default()), includes: places.includes() }
}

/// The links of every open font and project that `of` picks.
pub(crate) fn links(s: &Session, of: impl Fn(Owner) -> bool) -> Links {
    let fonts = s.docs.iter().filter(|doc| of(Owner::Font(doc.id))).map(|doc| (Owner::Font(doc.id), font_links(doc)));
    let projects = s.projects().iter().filter(|p| of(Owner::Project(p.id))).map(|p| (Owner::Project(p.id), project_links(p)));
    fonts.chain(projects).collect()
}

/// Refuses a link or an include added or re-aimed since `had`, and one outside the folders in what the request opened.
pub(crate) fn judge_links(s: &Session, had: &Links, id: &str, stays: &str) -> Result<()> {
    for (owner, now) in links(s, |_| true) {
        // What the request opened counts from when it was opened, also inside a batch.
        let opened = s.opened_links.get(&owner);
        let allowed = |link: &PathBuf| link.is_absolute() && file_access::check_read(link).is_ok();
        if let Some(had) = had.get(&owner).or(opened) {
            if let Some((path, place)) = now.includes.iter().find(|(path, _)| !had.includes.contains_key(*path)) {
                return Err(refused(id, format!("{}{stays}", refusal(path, place))));
            }
            if !now.files.is_subset(&had.files) {
                return Err(refused(id, format!("an agent adds no link to a file and changes none: the person does{stays}")));
            }
        }
        if !had.contains_key(&owner) && !opened.unwrap_or(&now).files.iter().all(allowed) {
            return Err(refused(id, "a font would link to a file outside the folder agents may read"));
        }
    }
    Ok(())
}

/// `link` with the links of the file system followed, as far as what it names is there.
fn followed(link: PathBuf) -> PathBuf {
    if !link.is_absolute() {
        return link;
    }
    for folder in link.ancestors() {
        if let Ok(real) = std::fs::canonicalize(folder) {
            return link.strip_prefix(folder).map_or_else(|_| link.clone(), |rest| if rest.as_os_str().is_empty() { real } else { real.join(rest) });
        }
    }
    link
}
