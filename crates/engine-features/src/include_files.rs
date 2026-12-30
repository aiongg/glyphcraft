//! Part of `include_files`: what only this area uses of it.

pub use glyphcraft_engine_base::include_files::*;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_fea::{IncludedFile, Limits};
use serde_json::{Value, json};

use crate::cmd::features_compile::positions;
use crate::feature_state::{FeatureState, SessionFeaturesExt as _};
use crate::io::{self};
use crate::params::Params;
use crate::{DocState, EngineError, Result, Session, file_access, push_undo};

/// The label of the undo step a change makes.
const LABEL: &str = "Edit Included File";

/// A message of the last compile about an included file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub error: bool,
    pub message: String,
    /// From 1.
    pub line: usize,
    /// Bytes of [`File::code`].
    pub range: (usize, usize),
}

/// A file the feature code includes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// Its path from the folder includes are read from.
    pub name: String,
    /// Its path with links followed; `None` when it was not read.
    pub path: Option<PathBuf>,
    /// Its text as an editor shows it: every line ends in `\n`, without a byte order mark.
    pub code: Arc<str>,
    /// The text as the file holds it.
    stored: Arc<str>,
    /// Changed here and not written.
    pub changed: bool,
    /// Changed here, and by something else on disk since: writing it would replace that.
    pub conflict: bool,
    /// Why it cannot be changed.
    pub locked: Option<String>,
    /// Why it was not read.
    pub unread: Option<String>,
}

impl File {
    /// Stands for the file `name`, which the code included when a text was typed in it, and does not any more.
    pub fn gone(name: String) -> File {
        let why = || Some("the feature code does not include it any more".to_string());
        File { name, path: None, code: Arc::from(""), stored: Arc::from(""), changed: false, conflict: false, locked: why(), unread: why() }
    }

    /// Why its text can't be changed.
    pub fn refusal(&self) -> Option<&str> {
        self.unread.as_deref().or(self.locked.as_deref())
    }

    /// Tells this text from a later one, for `version` of `font.features.setIncluded`.
    pub fn version(&self) -> String {
        format!("{:016x}", version(self.stored.as_bytes()))
    }
}

/// The files on disk the active document's feature code includes, in the order it reads them. They are read now.
pub fn files(s: &Session) -> Result<Vec<File>> {
    let doc = s.doc()?;
    Ok(included(doc, folder(doc)).into_iter().map(|file| describe(doc, file)).collect())
}

/// The folder the code of `doc` reads its includes from.
fn folder(doc: &DocState) -> Option<PathBuf> {
    doc.path.as_deref().and_then(crate::cmd::source_feature_dir)
}

/// The files the code of `doc` includes, read from the folder `dir`.
pub fn included(doc: &DocState, dir: Option<PathBuf>) -> Vec<IncludedFile> {
    included_by(&doc.font, dir, doc.changed_includes())
}

fn describe(doc: &DocState, file: IncludedFile) -> File {
    let IncludedFile { name, path, text, lossy, .. } = file;
    let (stored, unread) = match text {
        Ok(text) => (text, None),
        Err(why) => (Arc::from(""), Some(why)),
    };
    let changed = path.as_ref().is_some_and(|p| doc.changed_includes().get(p).is_some());
    let conflict = changed && path.as_ref().is_some_and(|p| moved_on(doc, p, &stored).unwrap_or(true));
    let locked = match &path {
        None => Some("it was not read".to_string()),
        Some(_) if lossy => Some("it is not UTF-8 text".to_string()),
        Some(path) => write_refused(path),
    };
    File { name, path, code: Arc::from(shown(&stored)), stored, changed, conflict, locked, unread }
}

/// Why the file at `path` cannot be written, as far as that can be told before it is.
fn write_refused(path: &Path) -> Option<String> {
    if cfg!(target_arch = "wasm32") {
        return Some("the browser has no file system".into());
    }
    if let Err(why) = file_access::check_write(path) {
        return Some(why);
    }
    if !writable(path, false) {
        return Some("the file is read-only".into());
    }
    path.parent().is_some_and(|folder| !writable(folder, true)).then(|| "its folder is read-only".into())
}

/// Whether the system lets this process write the file, or make files in the `folder`, at `path`. That depends on the
/// user, the rights and the volume, so the system is asked; neither the file nor its time changes. A path where nothing
/// is counts as writable: the write says what is wrong.
#[cfg(unix)]
fn writable(path: &Path, folder: bool) -> bool {
    use rustix::fs::{Access as Right, access};
    let right = if folder { Right::WRITE_OK | Right::EXEC_OK } else { Right::WRITE_OK };
    access(path, right).map_or_else(|e| e == rustix::io::Errno::NOENT, |()| true)
}

/// As on Unix, for files alone: Windows marks usual folders as read-only, which says nothing about writing in them. The
/// file is opened for writing and closed. One another program holds open counts as writable.
#[cfg(not(unix))]
fn writable(path: &Path, folder: bool) -> bool {
    folder || !std::fs::OpenOptions::new().write(true).open(path).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
}

/// Whether writing `text` into the file at `path` would replace what was not read here (rule 2 of the module). A file that
/// is gone counts as such; `Err` says why it cannot be read. A text can wait for a file that may not be read any more, so
/// that is asked before anything is told of the file.
pub fn moved_on(doc: &DocState, path: &Path, text: &str) -> std::result::Result<bool, String> {
    file_access::check_read(path)?;
    if !path.exists() {
        return Ok(true);
    }
    let now = version(&io::read_file(path).map_err(|e| e.to_string())?);
    let seen = doc.includes.disk.get(path) == Some(&OnDisk::known(now));
    Ok(!seen && now != version(text.as_bytes()))
}

// ── Line ends ───────────────────────────────────────────────────────────────────────────────────

/// The lines of `text`, each with the line end it has.
fn lines(text: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['\n', '\r']) {
        let (line, tail) = rest.split_at(at);
        let end = tail.split_at(if tail.starts_with("\r\n") { 2 } else { 1 });
        out.push((line, end.0));
        rest = end.1;
    }
    out.push((rest, ""));
    out
}

/// `stored` as an editor shows it.
fn shown(stored: &str) -> String {
    let text = stored.strip_prefix('\u{feff}').unwrap_or(stored);
    if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.to_string() }
}

/// Where the byte `at` of `stored` is in [`shown`].
fn shown_at(stored: &str, at: usize) -> usize {
    let mark = stored.len() - stored.strip_prefix('\u{feff}').unwrap_or(stored).len();
    let pairs = stored.as_bytes().iter().zip(stored.as_bytes().iter().skip(1)).take(at).filter(|pair| *pair == (&b'\r', &b'\n')).count();
    at.saturating_sub(mark).saturating_sub(pairs)
}

/// `code`, an edit of [`shown`], as the file holds it: the lines at the start and at the end that stayed keep the ends
/// they had, those between get the end most lines have. A byte order mark stays.
fn stored_as(stored: &str, code: &str) -> String {
    let (mark, text) = match stored.strip_prefix('\u{feff}') {
        Some(text) => ("\u{feff}", text),
        None => ("", stored),
    };
    let (before, now) = (lines(text), lines(code.strip_prefix('\u{feff}').unwrap_or(code)));
    let count = |end: &str| before.iter().filter(|line| line.1 == end).count();
    let usual = ["\n", "\r\n", "\r"].into_iter().rev().max_by_key(|end| count(end)).unwrap_or("\n");
    let head = before.iter().zip(now.iter()).take_while(|(a, b)| a.0 == b.0).count();
    let tail = before.iter().rev().zip(now.iter().rev()).take_while(|(a, b)| a.0 == b.0).count().min(before.len().min(now.len()) - head);
    let mut out = String::with_capacity(stored.len().max(code.len()));
    out.push_str(mark);
    for (i, (line, end)) in now.iter().enumerate() {
        let left = now.len() - i;
        let was = if i < head {
            before.get(i)
        } else if left <= tail {
            before.get(before.len() - left)
        } else {
            None
        };
        out.push_str(line);
        // The last line has no end, and a line that was the last had none.
        out.push_str(match was {
            _ if end.is_empty() => "",
            Some((_, end)) if !end.is_empty() => end,
            _ => usual,
        });
    }
    out
}

// ── Changing and writing ────────────────────────────────────────────────────────────────────────

/// The included file called `name`.
fn named(s: &Session, p: &Params, name: &str) -> Result<File> {
    let found = files(s)?.into_iter().find(|f| f.name == name);
    found.ok_or_else(|| p.bad(format!("the feature code includes no file `{name}` (font.features.includedFiles lists them)")))
}

/// `font.features.setIncluded`, on the document it names, which need not be the active one.
pub(crate) fn set(s: &mut Session, p: &Params) -> Result<Value> {
    crate::cmd::in_document(s, p, |s| set_active(s, p))
}

fn set_active(s: &mut Session, p: &Params) -> Result<Value> {
    let code = p.str("code")?;
    let most = Limits::default().text_bytes;
    if code.len() > most {
        return Err(p.bad(format!("`code` holds more than the {most} bytes feature code may have")));
    }
    let read = match p.opt_str("version")? {
        Some(v) => Some(u64::from_str_radix(v, 16).map_err(|_| p.bad("`version` is one font.features.includedFiles gave"))?),
        None => None,
    };
    // A drag starts over from the font it began with, which holds no texts of files.
    if s.interaction().is_some() {
        return Err(EngineError::Interaction("an included file cannot be changed during a drag or a preview".into()));
    }
    let file = named(s, p, p.str("include")?)?;
    let refuse = |why: &str| p.bad(format!("`{}` cannot be changed: {why}", file.name));
    if let Some(why) = file.refusal() {
        return Err(refuse(why));
    }
    let Some(path) = file.path.clone() else { return Err(refuse("it was not read")) };
    let text: Arc<str> = Arc::from(stored_as(&file.stored, code));
    if text == file.stored {
        return Ok(json!({ "include": file.name, "changed": file.changed }));
    }
    let i = s.active.filter(|i| *i < s.docs.len()).ok_or(EngineError::NoDocument)?;
    let budget = s.undo_budget();
    let doc = s.docs.get_mut(i).ok_or(EngineError::NoDocument)?;
    let there = version(file.stored.as_bytes());
    let disk = match doc.includes.disk.get(&path) {
        Some(disk) if file.changed => *disk,
        _ => OnDisk { version: there, unseen: read.is_some_and(|read| read != there) },
    };
    let before: IncludeTexts = std::iter::once((path.clone(), Arc::clone(&file.stored))).collect();
    let (font, revision) = (Arc::clone(&doc.font), doc.revision);
    let mut dropped = None;
    match &mut s.batch {
        Some(batch) => {
            batch.changed(doc.id, font, revision, &[]);
            if let Some(of) = batch.before.iter_mut().find(|b| b.doc == doc.id) {
                keep_first(&mut of.includes, &before);
            }
        }
        None => {
            dropped = push_undo(doc, LABEL.into(), font, revision, Arc::default(), budget);
            note(doc, before);
        }
    }
    doc.includes.set(path.clone(), file.name.clone(), text, disk);
    doc.bump_revision();
    let changed = doc.includes.changed.get(&path).is_some();
    if let Some(dropped) = dropped {
        s.note_dropped(dropped);
    }
    Ok(json!({ "include": file.name, "changed": changed }))
}

/// A changed text not written yet.
pub struct Unwritten {
    /// What replies call its file.
    pub name: String,
    pub path: PathBuf,
    pub text: Arc<str>,
    pub place: Place,
}

/// Where the file of a changed text is, to whoever asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The code reads it.
    Read,
    /// The code does not read it: it stopped including the file, or was saved into another folder. Its name is the whole
    /// path.
    Elsewhere,
    /// It may not be read, so nothing is told of it: neither where it is, nor whether it is there or changed.
    Hidden,
}

/// What a hidden file is called when the code that may be read does not name it.
const UNNAMED: &str = "an included file that may not be read";
/// Why a hidden file is not written.
const HIDDEN: &str = "it may not be read here, so it is not written either";

/// The texts not written yet, by name: the order of their paths would tell something of a hidden one.
pub fn unwritten(s: &Session) -> Result<Vec<Unwritten>> {
    let doc = s.doc()?;
    if doc.changed_includes().is_empty() {
        return Ok(Vec::new());
    }
    let known = included(doc, folder(doc));
    let called = |path: &Path| {
        if !file_access::may_name(path) {
            // Only what the code says and what the file was called when its text was changed: the disk is not asked.
            let was = doc.includes.names.get(path);
            let says = was.and_then(|was| known.iter().find(|f| f.tried.contains(was)));
            return (says.map_or_else(|| UNNAMED.to_string(), |f| f.name.clone()), Place::Hidden);
        }
        let read = known.iter().find(|f| f.path.as_deref() == Some(path));
        read.map_or_else(|| (path.display().to_string(), Place::Elsewhere), |f| (f.name.clone(), Place::Read))
    };
    let mut out: Vec<Unwritten> = Vec::new();
    for (path, text) in doc.changed_includes().iter() {
        let (name, place) = called(path);
        out.push(Unwritten { name, path: path.clone(), text: Arc::clone(text), place });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Refuses to write `texts` when one of the files cannot be written, or changed on disk since it was read here and
/// `replace` does not say yes to its name. `key` is the parameter that names those.
pub fn check(s: &Session, p: &Params, texts: &[Unwritten], key: &str, replace: &dyn Fn(&str) -> bool) -> Result<()> {
    let doc = s.doc()?;
    for Unwritten { name, path, text, place } in texts {
        if *place == Place::Hidden {
            return Err(p.bad(format!("`{name}` cannot be written: {HIDDEN}")));
        }
        if let Some(why) = write_refused(path) {
            return Err(p.bad(format!("`{name}` cannot be written: {why}")));
        }
        if moved_on(doc, path, text).map_err(|why| p.bad(why))? && !replace(name) {
            return Err(p.bad(format!("`{name}` changed on disk since it was read; name it in `{key}` to replace it")));
        }
    }
    Ok(())
}

/// Writes `texts` into their files, which [`check`] let pass. One that cannot be written does not keep the others from
/// it. Returns the names of those written, and a sentence for each of the others.
pub fn put(s: &mut Session, texts: Vec<Unwritten>) -> Result<(Vec<String>, Vec<String>)> {
    let doc = s.doc_mut()?;
    let (mut written, mut failed) = (Vec::new(), Vec::new());
    for Unwritten { name, path, text, .. } in texts {
        let before = io::read_file(&path).ok().and_then(|bytes| String::from_utf8(bytes).ok()).map(Arc::from);
        match glyphcraft_format::write_atomic(&path, text.as_bytes()) {
            Ok(()) => {
                doc.includes.written(path, &text, before);
                doc.bump_revision();
                written.push(name);
            }
            Err(e) => failed.push(format!("`{name}` was not written: {e}")),
        }
    }
    Ok((written, failed))
}

/// `font.features.writeIncluded`.
pub(crate) fn write_command(s: &mut Session, p: &Params) -> Result<Value> {
    let only = p.opt_strings("includes")?;
    let forced: Vec<&str> = match p.get("force") {
        Some(Value::Bool(_)) | None => Vec::new(),
        Some(_) => p.opt_strings("force")?.unwrap_or_default(),
    };
    let every = p.get("force") == Some(&Value::Bool(true));
    let mut texts = unwritten(s)?;
    if let Some(only) = &only {
        if let Some(unknown) = only.iter().find(|name| !texts.iter().any(|t| t.name == **name)) {
            return Err(p.bad(format!("`{unknown}` is no included file with changes that are not written")));
        }
        texts.retain(|t| only.contains(&t.name.as_str()));
    }
    check(s, p, &texts, "force", &|name| every || forced.contains(&name))?;
    let (written, failed) = put(s, texts)?;
    if !failed.is_empty() {
        let mut why = failed.join("; ");
        if !written.is_empty() {
            let names: Vec<String> = written.iter().map(|name| format!("`{name}`")).collect();
            why.push_str(&format!("; written all the same: {}", names.join(", ")));
        }
        return Err(p.bad(why));
    }
    let left: Vec<String> = unwritten(s)?.into_iter().map(|t| t.name).collect();
    Ok(json!({ "written": written, "unwritten": left }))
}

// ── Problems ────────────────────────────────────────────────────────────────────────────────────

/// What the last compile says about `file`, and whether it read the code as it is now.
pub fn problems(s: &Session, file: &File) -> (Vec<Problem>, bool) {
    let Some(doc) = s.active() else { return (Vec::new(), false) };
    let Some(state) = s.feature_state_of(doc.id) else { return (Vec::new(), false) };
    if !state.is_current(s, doc) {
        return (Vec::new(), false);
    }
    let about: Vec<_> = state.diagnostics.iter().filter(|d| d.place.is_none() && d.diagnostic.file == file.name).map(|d| &d.diagnostic).collect();
    let most = file.code.len();
    let ranges: Vec<(usize, usize)> =
        about.iter().map(|d| (shown_at(&file.stored, d.span.start).min(most), shown_at(&file.stored, d.span.end).min(most))).collect();
    let starts: Vec<usize> = ranges.iter().map(|(start, _)| *start).collect();
    let places = positions(&file.code, &starts);
    let problems = about.iter().zip(ranges).zip(places);
    let problems = problems.map(|((d, range), (line, _))| Problem { error: d.is_error(), message: d.message.clone(), line, range });
    (problems.collect(), true)
}

/// Adds to each of `list`, diagnostics of `state` as data, that is about an included file the name of that `file`, and while
/// the compile is `current` its `line` and `column` there, as an editor shows the text.
pub(crate) fn add_places(s: &Session, state: &FeatureState, current: bool, list: &mut [Value]) {
    let about = |value: &Value| {
        let id = usize::try_from(value.get("id")?.as_u64()?).ok()?;
        state.diagnostics.get(id).filter(|d| d.place.is_none() && !d.diagnostic.file.is_empty()).map(|d| &d.diagnostic)
    };
    if !list.iter().any(|value| about(value).is_some()) {
        return;
    }
    let files = files(s).unwrap_or_default();
    for value in list {
        let Some(d) = about(value) else { continue };
        let Some(file) = files.iter().find(|file| file.name == d.file) else { continue };
        let Some(object) = value.as_object_mut() else { continue };
        object.insert("file".into(), json!(file.name));
        if current && let Some((line, column)) = positions(&file.code, &[shown_at(&file.stored, d.span.start).min(file.code.len())]).first() {
            object.insert("line".into(), json!(line));
            object.insert("column".into(), json!(column));
        }
    }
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
