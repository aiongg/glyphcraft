//! Project documents: export instances linked to one font file and kept in a file of their own
//! (`project.separateFromFont`). They sit beside the font documents of a [`Session`]; the
//! commands in `cmd/project.rs` act on them.
//!
//! In memory a project holds absolute paths. When it is written, the font link and the export
//! destination are stored relative to the project file's folder where the two share a folder
//! above the file-system root, else absolute ([`stored_path`]); reading resolves them back
//! ([`resolved_path`]).
//!
//! The linked font is never written. It is read from disk when it is linked, when the project
//! opens, when the instances are reverted to the font's and at every export, so it need not be
//! open (`project.linkedFontNeedNotBeOpen`). The copy read last is kept for the axes and masters
//! that new and edited instances need.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use glyphcraft_format::project::Project as StoredProject;
use glyphcraft_model::{Axes, Axis, Font, Instance, PerAxis};
use serde_json::{Map, Value, json};

use crate::{EngineError, Result, Session};

/// Most projects open at once.
pub const MAX_OPEN_PROJECTS: usize = 256;
/// Most `..` segments in a stored relative path; a longer climb is stored absolute.
const MAX_CLIMB: usize = 32;

/// Whether `path` names a project file, by its extension in any case. `file.open` opens such a
/// file as `project.open` does.
pub fn is_project_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(glyphcraft_format::project::PROJECT_EXTENSION))
}

/// A project's contents as edited.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectData {
    /// The linked font file (absolute). `None`: no font linked yet.
    pub font: Option<PathBuf>,
    /// The export folder (absolute). `None`: not chosen yet.
    pub destination: Option<PathBuf>,
    /// The tags of the axes the instances' `location` lists are written for, one per position;
    /// empty while no font has been linked (or the file predates the key): the coordinates are
    /// then by position.
    pub axes: Vec<String>,
    /// The project's own instances, in list order.
    pub instances: Arc<Vec<Instance>>,
    /// Keys of the file this version does not know, written back as read.
    pub extra: Arc<Map<String, Value>>,
}

/// One open project.
#[derive(Clone, Debug)]
pub struct ProjectDoc {
    /// Stable for the session.
    pub id: u64,
    pub title: String,
    /// Where the project is saved (`None`: never saved).
    pub path: Option<PathBuf>,
    pub data: Arc<ProjectData>,
    /// The contents as on disk (for a new project: as it was created).
    pub saved: Arc<ProjectData>,
    /// Set from the process's revision counter by every change, like [`crate::DocState::revision`].
    pub revision: u64,
    /// How often its contents changed. A host that saw it at one number less knows that one edit made what is new.
    pub edits: u64,
    /// The linked font as last read from disk; `None` when no font is linked or it could not be
    /// read.
    pub font: Option<Arc<Font>>,
}

impl ProjectDoc {
    pub fn modified(&self) -> bool {
        !Arc::ptr_eq(&self.data, &self.saved) && *self.data != *self.saved
    }

    /// Whether the linked font was read, as this thread may know it: one outside the automation roots counts as unread,
    /// whatever is there.
    pub fn font_read(&self) -> bool {
        self.font.is_some() && self.data.font.as_deref().is_none_or(|font| crate::file_access::check_read(font).is_ok())
    }

    /// What the project commands return about a project.
    pub fn summary(&self) -> Value {
        let instances: Vec<Value> = self
            .data
            .instances
            .iter()
            .enumerate()
            .map(|(i, inst)| {
                json!({
                    "index": i,
                    "name": glyphcraft_fontinfo::target::instance_name(inst),
                    "type": if inst.kind.as_deref() == Some("variable") { "variable" } else { "static" },
                    "active": inst.exports,
                })
            })
            .collect();
        json!({
            "id": self.id,
            "title": self.title,
            "path": self.path.as_ref().map(|p| p.to_string_lossy()),
            "font": self.data.font.as_ref().map(|p| p.to_string_lossy()),
            "fontRead": self.font_read(),
            "destination": self.data.destination.as_ref().map(|p| p.to_string_lossy()),
            "instances": instances,
            "modified": self.modified(),
        })
    }
}

/// The open projects of a session.
#[derive(Clone, Debug, Default)]
pub struct Projects {
    pub(crate) docs: Vec<ProjectDoc>,
    active: Option<usize>,
    untitled: u32,
    next_id: u64,
}

impl Session {
    /// The open projects, in the order they were opened.
    pub fn projects(&self) -> &[ProjectDoc] {
        &self.projects.docs
    }

    /// The project the project commands act on when they name none: the one opened, created or
    /// named last.
    pub fn active_project(&self) -> Option<&ProjectDoc> {
        self.projects.active.and_then(|i| self.projects.docs.get(i))
    }

    pub fn project_at(&self, i: usize) -> Result<&ProjectDoc> {
        self.projects.docs.get(i).ok_or_else(|| EngineError::Disabled("project".into(), "no project open".into()))
    }

    /// Opens a project as a new, unmodified document and makes it the active one.
    pub fn push_project(&mut self, data: ProjectData, path: Option<PathBuf>, font: Option<Arc<Font>>) -> Result<usize> {
        if self.projects.docs.len() >= MAX_OPEN_PROJECTS {
            return Err(EngineError::Unsupported(format!("more than {MAX_OPEN_PROJECTS} open projects: close one first")));
        }
        let title = match &path {
            Some(p) => p.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|t| !t.is_empty()).unwrap_or_else(|| "Project".into()),
            None => {
                self.projects.untitled += 1;
                if self.projects.untitled == 1 { "Untitled Project".to_string() } else { format!("Untitled Project {}", self.projects.untitled) }
            }
        };
        self.projects.next_id += 1;
        let data = Arc::new(data);
        self.projects.docs.push(ProjectDoc { id: self.projects.next_id, title, path, saved: data.clone(), data, revision: 0, edits: 0, font });
        let i = self.projects.docs.len() - 1;
        self.projects.active = Some(i);
        Ok(i)
    }

    /// Opens recovered work as a project with unsaved changes: `saved` is what its file holds, so it differs from `data`.
    /// `title` names a project that has no file.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn push_recovered_project(
        &mut self,
        data: ProjectData,
        saved: ProjectData,
        path: Option<PathBuf>,
        title: Option<String>,
        font: Option<Arc<Font>>,
    ) -> Result<usize> {
        let unnamed = path.is_none();
        let i = self.push_project(data, path, font)?;
        if let Some(doc) = self.projects.docs.get_mut(i) {
            doc.saved = Arc::new(saved);
            doc.revision = crate::next_revision();
            if let (true, Some(title)) = (unnamed, title) {
                doc.title = title;
            }
        }
        Ok(i)
    }

    /// Replaces project `i`'s contents (and, when given, its copy of the linked font), and makes
    /// it the active project.
    pub fn update_project(&mut self, i: usize, data: ProjectData, font: Option<Option<Arc<Font>>>) -> Result<()> {
        let doc = self.projects.docs.get_mut(i).ok_or_else(|| EngineError::Disabled("project".into(), "no project open".into()))?;
        if *doc.data != data {
            doc.data = Arc::new(data);
            doc.revision = crate::next_revision();
            doc.edits = doc.edits.saturating_add(1);
        }
        if let Some(font) = font {
            doc.font = font;
        }
        self.projects.active = Some(i);
        Ok(())
    }

    /// Marks project `i` as saved to `path`.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn project_saved(&mut self, i: usize, path: PathBuf) -> Result<()> {
        let doc = self.projects.docs.get_mut(i).ok_or_else(|| EngineError::Disabled("project".into(), "no project open".into()))?;
        if let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|t| !t.is_empty()) {
            doc.title = stem;
        }
        doc.path = Some(path);
        doc.saved = doc.data.clone();
        Ok(())
    }

    pub fn close_project(&mut self, i: usize) -> Result<ProjectDoc> {
        if i >= self.projects.docs.len() {
            return Err(EngineError::Disabled("project".into(), "no project open".into()));
        }
        let doc = self.projects.docs.remove(i);
        let n = self.projects.docs.len();
        self.projects.active = match self.projects.active {
            _ if n == 0 => None,
            Some(a) if a > i => Some(a - 1),
            Some(a) if a == i => Some(i.min(n - 1)),
            other => other,
        };
        Ok(doc)
    }

    /// The project a command names: `None` is the active project; a number is a project id; a
    /// text is the path a project was opened from or saved to, or its title.
    pub fn find_project(&self, reference: Option<&Value>) -> std::result::Result<usize, String> {
        let docs = &self.projects.docs;
        match reference {
            None | Some(Value::Null) => self.projects.active.filter(|i| *i < docs.len()).ok_or_else(|| "no project open".to_string()),
            Some(Value::Number(n)) => {
                let id = n.as_u64().ok_or_else(|| format!("`project` is a project id, a path or a title, not {n}"))?;
                docs.iter().position(|d| d.id == id).ok_or_else(|| format!("no open project has the id {id}"))
            }
            Some(Value::String(name)) => {
                let wanted = Path::new(name);
                let want = canonical(wanted);
                let saved = docs.iter().position(|d| d.path.as_deref().is_some_and(|p| p == wanted || (want.is_some() && canonical(p) == want)));
                if let Some(at) = saved {
                    return Ok(at);
                }
                let titled: Vec<usize> = docs.iter().enumerate().filter(|(_, d)| d.title == *name).map(|(i, _)| i).collect();
                match titled.as_slice() {
                    [] => Err(format!("no open project is called or saved as `{name}`")),
                    [at] => Ok(*at),
                    several => {
                        let ids: Vec<String> = several.iter().take(8).filter_map(|i| docs.get(*i)).map(|d| d.id.to_string()).collect();
                        Err(format!("{} open projects are called `{name}`: give the id of one ({})", several.len(), ids.join(", ")))
                    }
                }
            }
            Some(other) => Err(format!("`project` is a project id, a path or a title, not {other}")),
        }
    }

    /// The glyph data for exporting a font read from `path`: the built-in database with the
    /// user's files and the files beside the font on top, as for an open document.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn glyph_data_beside(&self, font: &Font, path: &Path, warnings: &mut Vec<String>) -> Result<Arc<glyphcraft_model::glyphdata::GlyphData>> {
        glyph_data_for(&self.user_glyph_data, font, path, warnings)
    }
}

/// [`Session::glyph_data_beside`] with the user's files `user_data`.
pub fn glyph_data_for(
    user_data: &crate::glyph_data::CustomData,
    font: &Font,
    path: &Path,
    warnings: &mut Vec<String>,
) -> Result<Arc<glyphcraft_model::glyphdata::GlyphData>> {
    let base = || user_data.merged.clone().map_or_else(crate::glyph_data::builtin, Ok);
    if crate::glyph_data::ignores_source_files(font) {
        return base();
    }
    let files = crate::glyph_data::source_files(path, warnings);
    if files.is_empty() {
        return base();
    }
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let user = user_data.files.clone();
    let own = Arc::new(crate::glyph_data::parse_files(&refs, warnings));
    match crate::glyph_data::merge(&[&user, &own], warnings) {
        Some(merged) => Ok(merged),
        None => base(),
    }
}

fn canonical(path: &Path) -> Option<PathBuf> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::canonicalize(path).ok()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = path;
        None
    }
}

// ---------- paths ----------

/// `path` made absolute against the working folder, with `.` and `..` worked out by name.
pub(crate) fn absolute(path: &Path) -> PathBuf {
    let full = if path.is_absolute() { path.to_path_buf() } else { std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()) };
    normalized(&full)
}

/// `path` with `.` dropped and `..` taking off the segment before it (none above the root).
fn normalized(path: &Path) -> PathBuf {
    let mut out: Vec<Component<'_>> = Vec::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(c),
            },
            other => out.push(other),
        }
    }
    out.iter().collect()
}

/// How a path is written into the project file at `project`: relative to the project's folder
/// (segments joined by `/`) when the two share a folder below the root, else absolute.
pub fn stored_path(project: Option<&Path>, target: &Path) -> String {
    let target = absolute(target);
    let relative = project.and_then(|p| absolute(p).parent().map(Path::to_path_buf)).and_then(|dir| relative_to(&dir, &target));
    match relative {
        Some(segments) => segments.join("/"),
        None => target.to_string_lossy().into_owned(),
    }
}

/// The segments leading from folder `dir` to `target`, both absolute and normalized; `None` when
/// they share no folder below the root or the climb is too long.
fn relative_to(dir: &Path, target: &Path) -> Option<Vec<String>> {
    let a: Vec<Component<'_>> = dir.components().collect();
    let b: Vec<Component<'_>> = target.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if !a.iter().take(common).any(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let climb = a.len().saturating_sub(common);
    if climb > MAX_CLIMB {
        return None;
    }
    let mut out: Vec<String> = std::iter::repeat_n("..".to_string(), climb).collect();
    out.extend(b.iter().skip(common).map(|c| c.as_os_str().to_string_lossy().into_owned()));
    if out.is_empty() {
        out.push(".".into());
    }
    Some(out)
}

/// The absolute path a stored path names, for a project saved at `project`.
pub fn resolved_path(project: Option<&Path>, stored: &str) -> PathBuf {
    let path = Path::new(stored);
    if path.is_absolute() {
        return normalized(path);
    }
    match project.and_then(|p| absolute(p).parent().map(Path::to_path_buf)) {
        Some(dir) => normalized(&dir.join(path)),
        None => absolute(path),
    }
}

/// The contents as written to a project file at `path`.
pub fn to_stored(data: &ProjectData, path: Option<&Path>) -> StoredProject {
    StoredProject {
        font: data.font.as_deref().map(|f| stored_path(path, f)),
        destination: data.destination.as_deref().map(|d| stored_path(path, d)),
        axes: data.axes.clone(),
        instances: data.instances.as_ref().clone(),
        extra: data.extra.as_ref().clone(),
    }
}

/// The contents of a project file read from `path`.
pub fn from_stored(stored: StoredProject, path: Option<&Path>) -> ProjectData {
    ProjectData {
        font: stored.font.as_deref().map(|f| resolved_path(path, f)),
        destination: stored.destination.as_deref().map(|d| resolved_path(path, d)),
        axes: stored.axes,
        instances: Arc::new(stored.instances),
        extra: Arc::new(stored.extra),
    }
}

// ---------- axis coordinates by tag ----------

/// The tags `instances` are written for once moved onto `font`: the font's axes in its order,
/// then the tags of `from` the font lacks, so coordinates on an axis the font lost are kept
/// (and not used) and come back if the axis does.
fn target_tags(font: &Font, from: &[String]) -> Vec<String> {
    let mut to: Vec<String> = font.axes.iter().map(|a| a.tag.clone()).collect();
    to.extend(from.iter().filter(|t| !font.axes.iter().any(|a| &a.tag == *t)).cloned());
    to
}

/// Moves `data`'s coordinates onto the axes of `font` by tag and records the tags they are now
/// written for. An axis the instances have no coordinate for takes the first master's; one the
/// font lacks keeps its coordinate after the font's axes. Called whenever the linked font is
/// read. Returns the warning for new axes, if any. Data without recorded tags is by position.
pub fn adopt_axes(data: &mut ProjectData, font: &Font) -> Option<String> {
    if data.axes.is_empty() {
        data.axes = target_tags(font, &[]);
        return None;
    }
    let to = target_tags(font, &data.axes);
    if to == data.axes {
        return None;
    }
    let from = std::mem::take(&mut data.axes);
    let written_for: Axes = from.iter().map(|tag| Axis { tag: tag.clone(), ..Axis::default() }).collect();
    let base = |k: usize| font.masters.first().and_then(|m| m.location.in_order(&font.axes).get(k).copied()).unwrap_or(0.0);
    let source: Vec<Option<usize>> = to.iter().map(|tag| from.iter().position(|t| t == tag)).collect();
    let moved: Vec<Instance> = data
        .instances
        .iter()
        .map(|inst| {
            let mut inst = inst.clone();
            // An instance with no coordinates has none on any axis: it stays so.
            if !inst.location.is_empty() {
                let old = inst.location.in_order(&written_for);
                let new = source.iter().enumerate().map(|(k, at)| at.and_then(|f| old.get(f)).copied().unwrap_or_else(|| base(k)));
                inst.location = PerAxis::as_read(new.collect());
            }
            inst
        })
        .collect();
    let added: Vec<String> = to.iter().filter(|t| !from.contains(t)).map(|t| format!("`{t}`")).collect();
    data.instances = Arc::new(moved);
    data.axes = to;
    if added.is_empty() {
        return None;
    }
    Some(format!("the linked font has new axes {}: the instances take the first master's coordinate on them", added.join(", ")))
}

// ---------- disk ----------

/// Reads the linked font at `path` with its linked sources resolved, as File › Open reads it.
/// A missing, moved or unreadable file is refused with a message that asks for the link again
/// (`project.exportPreconditions`).
pub fn read_font(path: &Path) -> Result<(Font, Vec<String>)> {
    let broken = |e: EngineError| EngineError::Io(format!("the linked font {} cannot be read ({e}); choose the font again", path.display()));
    crate::file_access::check_read(path).map_err(|e| EngineError::Io(format!("the linked font {} cannot be read: {e}", path.display())))?;
    let (font, mut warnings) = crate::io::open(path, None).map_err(broken)?;
    let data = glyph_data_for(&Default::default(), &font, path, &mut Vec::new()).map_err(broken)?;
    let font = crate::linked::resolve(&font, Some(path), &data, &mut warnings).map_err(broken)?.unwrap_or(font);
    Ok((font, warnings))
}

/// The font at `path` as opening it would give it: composites of an imported source keep their place, so that comparing
/// an open font with its own unchanged file finds nothing.
pub fn read_font_as_opened(s: &crate::Session, path: &Path) -> Result<Font> {
    crate::file_access::check_read(path).map_err(|e| EngineError::Input(format!("cannot read {}: {e}", path.display())))?;
    let mut native = false;
    let (font, mut warnings) = crate::io::open_source(path, None, &mut native)?;
    let data = glyph_data_for(&s.user_glyph_data, &font, path, &mut Vec::new())?;
    let font = crate::linked::resolve(&font, Some(path), &data, &mut warnings)?.unwrap_or(font);
    Ok(if native { font } else { crate::cmd::shared::keep_placement(s, &data, font).0 })
}

/// The linked font the project file at `path` names, resolved against the project's folder as
/// `project.open` resolves it; `None` when it names none. For surfaces that check the files a
/// command reads before running it.
#[cfg(not(target_arch = "wasm32"))]
pub fn linked_font(path: &Path) -> Result<Option<PathBuf>> {
    Ok(from_stored(read_file(path)?, Some(path)).font)
}

/// Reads a project file, at most [`glyphcraft_format::project::MAX_PROJECT_BYTES`].
#[cfg(not(target_arch = "wasm32"))]
pub fn read_file(path: &Path) -> Result<StoredProject> {
    use std::io::Read as _;
    let io = |what: &str, e: std::io::Error| EngineError::Input(format!("cannot {what} {}: {e}", path.display()));
    let meta = std::fs::metadata(path).map_err(|e| io("open", e))?;
    if !meta.is_file() {
        return Err(EngineError::Input(format!("cannot open {}: it is not a regular file", path.display())));
    }
    let limit = glyphcraft_format::project::MAX_PROJECT_BYTES;
    let mut bytes = Vec::new();
    crate::file_access::open(path).map_err(|e| io("open", e))?.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(|e| io("read", e))?;
    glyphcraft_format::project::load_project(&bytes).map_err(|e| EngineError::from(e).reading())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn links_are_stored_relative_within_a_shared_folder_and_absolute_otherwise() {
        let project = Path::new("/work/family/projects/web.glyphcraftproject");
        assert_eq!(stored_path(Some(project), Path::new("/work/family/Family.glyphs")), "../Family.glyphs");
        assert_eq!(stored_path(Some(project), Path::new("/work/family/projects/out")), "out");
        assert_eq!(stored_path(Some(project), Path::new("/other/Family.glyphs")), "/other/Family.glyphs");
        assert_eq!(stored_path(None, Path::new("/work/Family.glyphs")), "/work/Family.glyphs");
        assert_eq!(resolved_path(Some(project), "../Family.glyphs"), PathBuf::from("/work/family/Family.glyphs"));
        assert_eq!(resolved_path(Some(project), "/other/./a/../Family.glyphs"), PathBuf::from("/other/Family.glyphs"));
        assert_eq!(resolved_path(Some(project), "../../../../../../x"), PathBuf::from("/x"));
    }
}
