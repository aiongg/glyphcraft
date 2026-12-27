//! The files the feature code includes, and the texts of them changed here (rows `features.includedFiles.*`).
//!
//! A document keeps a changed text beside its font ([`IncludeState`]), by the file's path with links followed. Every
//! compile reads it in place of the file ([`DocState::changed_includes`]), so previews, checks and exports follow it
//! before anything is written. A change is one undo step ([`crate::HistoryEntry::includes`]) and unsaved work
//! ([`DocState::modified`]). [`write_command`] writes the files; a save of the font writes them only when told to
//! ([`with_save`]).
//!
//! [`files`] lists what the code includes, within the compiler's limits and the folders that may be read
//! ([`crate::file_access`]). A file that changed on disk since its text was read here is written only when the caller
//! names it. Recovery copies hold the font alone: a crash loses texts that were not written.
//!
//! A changed text can wait for a file that whoever asks may not read ([`Place::Hidden`]). A reply then has the name the
//! code gives it and one fixed sentence, whatever is at its place and wherever a link leads.
//!
//! [`bring_along`] writes the files into another folder the font goes to; a save there uses it ([`with_save`]).
//!
//! # What is remembered of a file
//!
//! Two facts of every file whose text was changed here:
//!
//! - The **text** the document has for it. It belongs to the font's history: undo, redo and a command that fails take it
//!   back with the font.
//! - The **state on disk** the document last read or wrote. It is a fact about the disk, so undo and redo leave it alone,
//!   and a command that fails and leaves the file written keeps the new state ([`IncludeState::keep_writes`]).
//!
//! The rules, whatever the order of edits, writes, undo steps, changes by other programs and saves elsewhere:
//!
//! 1. The file is *changed* while the text differs from the state on disk. Only then the text stands for the file;
//!    otherwise the document reads what the file holds now, also what another program wrote into it.
//! 2. It is in *conflict* while it is changed and the file holds neither the state on disk nor the text, or holds a state
//!    the change did not begin from ([`OnDisk::unseen`]). Then it is written only when the caller names it.
//! 3. A change of an unchanged file makes what the file holds the state on disk, also when it began from an older text, so
//!    undo comes back to an unchanged file. A change of a changed file, undo and redo leave the state as it is. A write
//!    makes the text the state.
//! 4. When the font goes to another folder, both facts go along to the file's new place. A changed text that was written
//!    there is the state there. An unchanged file keeps both facts, so a text that comes back by undo or redo is in
//!    conflict with what another program had written before.

pub use glyphcraft_engine_features::include_files::*;

use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};

use glyphcraft_fea::IncludedFile;
use serde_json::{Map, Value, json};

use crate::feature_state::SessionFeaturesExt as _;
use crate::file_access::{Access, AutomationRoots};
use crate::io::{self, SaveFormat};
use crate::params::Params;
use crate::{DocState, Result, file_access};
use glyphcraft_engine_base::Session;

/// An included file a save asks about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub name: String,
    /// Its text was changed here, and the file by something else on disk since: writing it would replace that. Also said
    /// of every file that may not be read.
    pub conflict: bool,
    /// It goes along into the folder the font is saved into, and a different file has its place there.
    pub taken: bool,
    /// The code does not read it from where the font is now: a changed text that could not go along into the folder the
    /// font was saved into, or one the code stopped including. The name is the whole path, and Write changes that file.
    pub elsewhere: bool,
}

impl Waiting {
    /// As `file.questions` and `ui.inspect` list it.
    pub fn json(&self) -> Value {
        let mut out = json!({ "include": self.name, "conflict": self.conflict });
        if let Some(map) = out.as_object_mut() {
            for (key, _) in [("taken", self.taken), ("elsewhere", self.elsewhere)].into_iter().filter(|(_, is)| *is) {
                map.insert(key.into(), json!(true));
            }
        }
        out
    }
}

/// The included files the save with the parameters `given` asks about: those changed here that it would leave unwritten
/// where they are, and those whose place in the folder it goes to another file has.
pub fn waiting(s: &Session, given: &Value) -> Result<Vec<Waiting>> {
    let doc = s.doc()?;
    let going = going(s, &Params::new("file.saveAs", given)?);
    let mut out = Vec::new();
    for Unwritten { name, path, text, place } in unwritten(s)? {
        if !goes(&going, &path) {
            let conflict = place == Place::Hidden || moved_on(doc, &path, &text).unwrap_or(true);
            out.push(Waiting { name, conflict, taken: false, elsewhere: place == Place::Elsewhere });
        }
    }
    let taken = going.into_iter().filter(|a| matches!(a.fate, Fate::Goes { there: There::Another, .. }));
    out.extend(taken.map(|a| Waiting { name: a.name, conflict: false, taken: true, elsewhere: false }));
    Ok(out)
}

/// The parameters `given` of a save that writes `includes` too, also over what it would replace.
pub fn write_with(given: &Map<String, Value>, includes: &[Waiting]) -> Map<String, Value> {
    let mut out = given.clone();
    out.insert("includedFiles".into(), json!("write"));
    let replace: Vec<&str> = includes.iter().filter(|w| w.conflict || w.taken).map(|w| w.name.as_str()).collect();
    if !replace.is_empty() {
        out.insert("replaceIncluded".into(), json!(replace));
    }
    out
}

/// Saves the font with `save`; `includedFiles` of `p` says what becomes of the included files changed here. When the save
/// makes the code read its includes from another folder, they go along ([`bring_along`]), as they were changed here. The
/// reply names what was written and what was not.
///
/// The files are checked before the font is saved and written after it, so a refusal, of a file or of the font, leaves
/// everything as it was. A write that fails after the font was saved is a warning: the text stays unsaved.
pub(crate) fn with_save(s: &mut Session, p: &Params, save: impl FnOnce(&mut Session) -> Result<Value>) -> Result<Value> {
    // What follows is about the active document.
    crate::cmd::of_active(s, p)?;
    let replace = p.opt_strings("replaceIncluded")?.unwrap_or_default();
    let replaced = |name: &str| replace.contains(&name);
    let writes = match p.opt_str("includedFiles")? {
        Some("write") => s.active().is_some(),
        None | Some("leave") => false,
        Some(other) => return Err(p.bad(format!("`includedFiles` is \"write\" or \"leave\", got \"{other}\""))),
    };
    let places = next_folder(s, p);
    let mut texts = Vec::new();
    if writes {
        // One that goes along is written there alone.
        let going = going(s, p);
        texts = unwritten(s)?;
        texts.retain(|t| !goes(&going, &t.path));
        check(s, p, &texts, "replaceIncluded", &replaced)?;
    }
    let mut reply = save(s)?;
    let (written, mut warnings) = if texts.is_empty() { Default::default() } else { put(s, texts)? };
    let brought = places.map(|(from, to)| follow_font(s, &from, to, &replaced)).unwrap_or_default();
    let unsaved: Vec<String> = unwritten(s).unwrap_or_default().into_iter().map(|t| t.name).collect();
    if let Some(map) = reply.as_object_mut() {
        for (key, names) in [("includedFilesWritten", written), ("includedFilesBrought", brought.names), ("includedFilesUnsaved", unsaved)] {
            if !names.is_empty() {
                map.insert(key.into(), json!(names));
            }
        }
        if !brought.left.is_empty() {
            let left: Vec<Value> = brought.left.iter().map(|(name, why)| json!({ "include": name, "why": why })).collect();
            map.insert("includedFilesLeft".into(), json!(left));
        }
        warnings.extend(brought.left.into_iter().map(|(_, why)| why));
        if !warnings.is_empty() {
            map.insert("warnings".into(), json!([warnings.join("; ")]));
        }
    }
    Ok(reply)
}

/// After a save that took the font from the folder `from` to `to`: the included files go along, and the document and its
/// undo steps go on with them there.
fn follow_font(s: &mut Session, from: &IncludeFolder, to: IncludeFolder, replace: &dyn Fn(&str) -> bool) -> Brought {
    let Ok(doc) = s.doc_mut() else { return Brought::default() };
    // The file says it better than the forecast; a dry run wrote none.
    let to = doc.path.as_deref().and_then(|path| IncludeFolder::at(path, io::feature_dir)).unwrap_or(to);
    if from.same(&to) {
        return Brought::default();
    }
    let brought = bring_along(doc, from, &to, replace);
    let id = doc.id;
    doc.includes.relocate(&brought.moves);
    for step in doc.history.undo.iter_mut().chain(doc.history.redo.iter_mut()).filter(|step| !step.includes.is_empty()) {
        step.includes = relocated(&step.includes, &brought.moves);
    }
    if !brought.moves.is_empty() || !brought.left.is_empty() {
        doc.bump_revision();
    }
    if let Some(batch) = s.batch.as_mut() {
        for b in batch.before.iter_mut().filter(|b| b.doc == id) {
            b.includes = relocated(&b.includes, &brought.moves);
        }
    }
    brought
}

/// Refuses to close a document with changed texts, which a save of the font does not write.
pub(crate) fn refuse_loss(s: &Session, p: &Params) -> Result<()> {
    let names: Vec<String> = unwritten(s)?.into_iter().map(|t| format!("`{}`", t.name)).collect();
    if names.is_empty() {
        return Ok(());
    }
    Err(p.bad(format!(
        "included files have unsaved changes ({}): write them with `font.features.writeIncluded`, or pass discard: true",
        names.join(", ")
    )))
}

// ── Into another folder ─────────────────────────────────────────────────────────────────────────

/// The folder a font's includes are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IncludeFolder {
    dir: PathBuf,
    /// The folder of the font's file when `dir` lies in it (a designspace with its UFOs in a folder), else `dir`. Nothing
    /// is brought along from outside of it, or written there.
    root: PathBuf,
}

impl IncludeFolder {
    /// That of the source at `path`, which `dir` gives for its absolute path.
    pub(crate) fn at(path: &Path, dir: impl FnOnce(&Path) -> Option<PathBuf>) -> Option<Self> {
        let path = glyphcraft_format::output::absolute(path).ok()?;
        let dir = dir(path.as_path())?;
        let holds = |root: &&Path| dir.strip_prefix(root).is_ok_and(|rest| rest.components().all(|c| matches!(c, Component::Normal(_))));
        let root = path.parent().filter(holds).map_or_else(|| dir.clone(), Path::to_path_buf);
        Some(Self { dir, root })
    }

    /// How many folders `dir` lies below `root`.
    fn depth(&self) -> usize {
        self.dir.strip_prefix(&self.root).map_or(0, |rest| rest.components().count())
    }

    /// Whether the two are one folder. Where a link leads counts only when both may be read.
    fn same(&self, other: &Self) -> bool {
        if [self, other].iter().any(|folder| file_access::check_read(&folder.dir).is_err()) {
            return self.dir == other.dir;
        }
        crate::cmd::file_io::resolved(&self.dir) == crate::cmd::file_io::resolved(&other.dir)
    }

    /// `path` with links followed; `Err` when one leads out of the folder.
    fn inside(&self, path: &Path) -> std::result::Result<PathBuf, String> {
        // A folder still to be made holds no links.
        if !self.root.exists() {
            return Ok(path.to_path_buf());
        }
        let text = path.to_str().ok_or("its path is not UTF-8 text")?;
        let root = AutomationRoots::new(None, Some(&self.root))?.ok_or("the folder cannot be read")?;
        root.resolved(text, Access::Write).map_err(|_| "a link there leads out of the font's folder".to_string())
    }
}

/// What stands at the place a file goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum There {
    Nothing,
    /// A file with the same content.
    Same,
    Another,
}

/// What becomes of an included file when the font goes to another folder.
enum Fate {
    /// The code finds it from there too.
    Found,
    /// It is not written, for the reason this sentence gives.
    Stays(String),
    /// Both paths have links followed.
    Goes { from: PathBuf, to: PathBuf, bytes: Vec<u8>, there: There },
}

struct Along {
    name: String,
    fate: Fate,
}

/// What [`bring_along`] did.
#[derive(Debug, Default)]
pub(crate) struct Brought {
    /// The files that are in the new folder now, and read there.
    pub(crate) names: Vec<String>,
    /// Those that are not and that the code does not find from there, each with a sentence that says why.
    pub(crate) left: Vec<(String, String)>,
    moves: Vec<Move>,
}

/// The folders the code reads its includes from now and after the save `p` describes, when they are two.
fn next_folder(s: &Session, p: &Params) -> Option<(IncludeFolder, IncludeFolder)> {
    // The browser reads no includes.
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    let text = |key: &str| p.opt_str(key).ok().flatten();
    let doc = s.active()?;
    let (path, target) = (doc.path.as_deref()?, Path::new(text("path")?));
    // In place, and the disk may not be asked for the folder. `masterDir` and `normalize` can move the sources all the same.
    let moves = text("masterDir").is_some() || p.get("normalize") == Some(&Value::Bool(true));
    if !moves && file_access::check_read(path).is_err() && glyphcraft_format::output::absolute(target).is_ok_and(|target| target == path) {
        return None;
    }
    // Also a folder that may not be read: the code included files from there, and each says that it was not read. The source
    // that lies there is not asked for the folder.
    let now =
        IncludeFolder::at(
            path,
            |path| {
                if file_access::check_read(path).is_ok() { io::feature_dir(path) } else { path.parent().map(Path::to_path_buf) }
            },
        )?;
    let next = IncludeFolder::at(target, |path| {
        let folder = path.parent()?;
        if text("format").map_or_else(|| SaveFormat::of_path(path), SaveFormat::parse) != Some(SaveFormat::Designspace) {
            return Some(folder.to_path_buf());
        }
        let first = match text("masterDir") {
            Some(masters) => return Some(folder.join(masters)),
            None if p.get("normalize") == Some(&Value::Bool(true)) => None,
            None => glyphcraft_io_ufo::designspace::master_files(&doc.font).into_iter().next(),
        };
        first.and_then(|ufo| folder.join(ufo).parent().map(Path::to_path_buf)).or_else(|| Some(folder.to_path_buf()))
    })?;
    (!now.same(&next)).then_some((now, next))
}

/// What becomes of the included files with the save `p` describes; none when they stay where they are.
fn going(s: &Session, p: &Params) -> Vec<Along> {
    match (s.active(), next_folder(s, p)) {
        (Some(doc), Some((from, to))) => along(doc, &from, &to),
        _ => Vec::new(),
    }
}

/// Whether the file at `path` is one of `going` that goes to the new folder.
fn goes(going: &[Along], path: &Path) -> bool {
    going.iter().any(|a| matches!(&a.fate, Fate::Goes { from, .. } if from == path))
}

/// What becomes of each file the code of `doc` includes when the font goes from the folder `from` to `to`.
fn along(doc: &DocState, from: &IncludeFolder, to: &IncludeFolder) -> Vec<Along> {
    let up = from.depth().min(to.depth());
    let decide = |file: IncludedFile| {
        let fate = fate(&file, to, up).unwrap_or_else(Fate::Stays);
        Along { name: file.name, fate }
    };
    // A name with `..` finds a file inside through a folder outside only if that is there.
    let dir = Some(from.dir.clone()).filter(|dir| file_access::check_read(dir).is_ok());
    included(doc, dir).into_iter().map(decide).collect()
}

/// What becomes of `file`, whose name may climb `up` folders above the one includes are read from.
fn fate(file: &IncludedFile, to: &IncludeFolder, up: usize) -> std::result::Result<Fate, String> {
    let name = &file.name;
    if name.starts_with(['/', '\\']) || Path::new(name).is_absolute() {
        return Err(format!("`{name}` is an absolute path, which feature code cannot include"));
    }
    let (Some(from), Ok(text)) = (&file.path, &file.text) else {
        let place = beside(&crate::cmd::file_io::resolved(&to.dir), name);
        let why = file.text.as_ref().err().cloned().unwrap_or_else(|| format!("`{name}` was not read"));
        return if file_access::check_read(&place).is_ok() && place.is_file() { Ok(Fate::Found) } else { Err(why) };
    };
    let place = to.dir.join(name);
    if place.canonicalize().is_ok_and(|there| there == *from) {
        return Ok(Fate::Found);
    }
    if name.split('/').take_while(|part| *part == "..").count() > up {
        return Err(format!("`{name}` lies outside the font's folder and stays where it is"));
    }
    let refused = |why: String| format!("`{name}` was not brought along: {why}");
    let path = to.inside(&place).map_err(refused)?;
    file_access::check_write(&path).map_err(refused)?;
    // The text of one that is not UTF-8 is not what stands in it.
    let bytes = if file.lossy { io::read_file(from).map_err(|e| refused(e.to_string()))? } else { text.as_bytes().to_vec() };
    let there = there(&path, &bytes).map_err(refused)?;
    Ok(Fate::Goes { from: from.clone(), to: path, bytes, there })
}

/// What stands at `path`, where a file with `bytes` goes. Whether a file has these bytes is told only to who may read it.
fn there(path: &Path, bytes: &[u8]) -> std::result::Result<There, String> {
    if !glyphcraft_format::output::exists(path) {
        return Ok(There::Nothing);
    }
    let same = file_access::check_read(path).is_ok() && io::read_file(path).map_err(|e| e.to_string())? == bytes;
    Ok(if same { There::Same } else { There::Another })
}

/// The last part of a file's name.
fn base(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// Writes the files the code of `doc` includes, also those a file includes, into the folder `to`, where the font went from
/// the folder `from`: each at the place it has beside the font, with its text as changed here. The limits are those of the
/// compiler, and a file that includes itself is written once. The document itself stays as it is.
///
/// Not written, and named in [`Brought::left`]: a file outside the font's folder, one that cannot be read or written, and
/// one whose place a different file has, unless `replace` says yes to its name. A place another included file went to in
/// this run is never replaced: a link, or a file system that ignores case, can give two of them one place. A file the code
/// finds from the new folder too is neither written nor named. One that went along although the code reads another file
/// in its stead there is named too.
pub(crate) fn bring_along(doc: &DocState, from: &IncludeFolder, to: &IncludeFolder, replace: &dyn Fn(&str) -> bool) -> Brought {
    let mut out = Brought::default();
    let mut created = io::Created::default();
    // Where the files of this run are now.
    let mut places: Vec<PathBuf> = Vec::new();
    let place = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let folder = to;
    let all = along(doc, from, to);
    let names: Vec<String> = all.iter().map(|a| a.name.clone()).collect();
    for Along { name, fate } in all {
        let (from, to, bytes, mut there) = match fate {
            Fate::Found => continue,
            Fate::Stays(why) => {
                out.left.push((name, why));
                continue;
            }
            Fate::Goes { from, to, bytes, there } => (from, to, bytes, there),
        };
        let shared = places.contains(&place(&to));
        if shared {
            there = self::there(&to, &bytes).unwrap_or(There::Another);
        }
        if there == There::Another && (shared || !replace(&name)) {
            let what = if shared { "another included file went to its place" } else { "a different file is there" };
            let why = format!("`{name}` was not brought along: {what}");
            out.left.push((name, why));
            // Two files at one place would be one text: the second keeps its own, with its old path.
            if !shared {
                out.moves.push(Move { from, to, written: None });
            }
            continue;
        }
        if there != There::Same {
            let folder = to.parent().map_or(Ok(()), |folder| created.folder(folder));
            if let Err(e) = folder.and_then(|()| created.file(&to, &bytes)) {
                let why = format!("`{name}` was not brought along: {e}");
                out.left.push((name, why));
                continue;
            }
        }
        places.push(place(&to));
        out.moves.push(Move { from, to, written: Some(version(&bytes)) });
        out.names.push(name);
    }
    // An include is looked for from the font's folder before the folder of the file that holds it, so a file that stood in
    // the new folder already can hide one that went along.
    let now = if out.names.is_empty() { Vec::new() } else { included(doc, Some(folder.dir.clone())) };
    let hides = |name: &str| now.iter().find(|f| f.path.is_some() && base(&f.name) == base(name) && !names.contains(&f.name));
    let (hidden, read): (Vec<String>, Vec<String>) =
        std::mem::take(&mut out.names).into_iter().partition(|name| !now.iter().any(|f| f.name == *name) && hides(name).is_some());
    out.names = read;
    for name in hidden {
        let other = hides(&name).map(|f| f.name.clone()).unwrap_or_default();
        out.left.push((name.clone(), format!("the code reads `{other}` in the new folder and not `{name}`, which went along")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_keeps_the_line_ends_and_the_byte_order_mark() {
        let edit = |stored: &str, change: &dyn Fn(&str) -> String| stored_as(stored, &change(&shown(stored)));
        assert_eq!(edit("\u{feff}a\r\nb\r\n", &|t| t.replace('b', "b2\nc")), "\u{feff}a\r\nb2\r\nc\r\n");
        assert_eq!(edit("a\nb\r\nc\n", &|t| t.replace('c', "d")), "a\nb\r\nd\n");
        assert_eq!(edit("a\r\nb", &|t| format!("{t}\nc")), "a\r\nb\r\nc");
        assert_eq!(edit("", &|_| "a\n".into()), "a\n");
        for text in ["", "a", "a\r\nb\n\rc\r", "\u{feff}\r\n"] {
            assert_eq!(edit(text, &str::to_string), text);
        }
        assert_eq!(shown_at("\u{feff}a\r\nb", 6), 2);
    }
}
