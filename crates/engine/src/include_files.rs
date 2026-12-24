//! The files the feature code includes, and the texts of them changed here (rows `features.includedFiles.*`).
//!
//! A document keeps a changed text beside its font ([`IncludeState`]), by the file's path with links followed. Every
//! compile reads it in place of the file ([`DocState::changed_includes`]), so previews, checks and exports follow it
//! before anything is written. A change is one undo step ([`crate::HistoryEntry::includes`]) and unsaved work
//! ([`DocState::modified`]). [`write`] writes the files; a save of the font writes them only when told to.
//!
//! [`files`] lists what the code includes, within the compiler's limits and the folders that may be read
//! ([`crate::file_access`]). A file that changed on disk since its text was read here is written only when the caller
//! names it. Recovery copies hold the font alone: a crash loses texts that were not written.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_compile::live::feature_code;
pub use glyphcraft_fea::IncludeTexts;
use glyphcraft_fea::{IncludedFile, Limits, VirtualFiles, included_files};
use serde_json::{Map, Value, json};

use crate::cmd::features_compile::positions;
use crate::feature_state::SessionFeaturesExt as _;
use crate::params::Params;
use crate::{DocState, EngineError, Result, Session, file_access, push_undo};

/// The label of the undo step a change makes.
const LABEL: &str = "Edit Included File";
/// What the root of the code is called; no file on disk is looked for under it.
const ROOT: &str = "features.fea";

/// The included files a document changed.
#[derive(Clone, Debug, Default)]
pub struct IncludeState {
    /// The text of every file changed here, also of one written or put back since.
    texts: IncludeTexts,
    /// What each of these files was when its text was read or written here ([`version`]).
    disk: Arc<BTreeMap<PathBuf, u64>>,
    /// Those of `texts` that differ from it.
    changed: IncludeTexts,
}

/// Tells two states of a file apart.
fn version(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl IncludeState {
    pub fn changed(&self) -> &IncludeTexts {
        &self.changed
    }

    fn compare(&mut self) {
        let differs = |path: &Path, text: &str| self.disk.get(path) != Some(&version(text.as_bytes()));
        self.changed = self.texts.iter().filter(|(path, text)| differs(path, text)).map(|(path, text)| (path.clone(), Arc::clone(text))).collect();
    }

    /// Puts the texts of an undo or redo step back; returns those they replace.
    pub(crate) fn swap(&mut self, step: &IncludeTexts) -> IncludeTexts {
        if step.is_empty() {
            return IncludeTexts::default();
        }
        let mut before = IncludeTexts::default();
        for (path, text) in step.iter() {
            if let Some(was) = self.texts.insert(path.clone(), Arc::clone(text)) {
                before.insert(path.clone(), was);
            }
        }
        self.compare();
        before
    }

    fn set(&mut self, path: PathBuf, text: Arc<str>, disk: u64) {
        Arc::make_mut(&mut self.disk).insert(path.clone(), disk);
        self.texts.insert(path, text);
        self.compare();
    }

    fn written(&mut self, path: PathBuf, disk: u64) {
        Arc::make_mut(&mut self.disk).insert(path, disk);
        self.compare();
    }
}

/// The bytes `texts` hold.
pub(crate) fn bytes(texts: &IncludeTexts) -> usize {
    texts.iter().fold(0, |sum, (_, text)| sum.saturating_add(text.len()))
}

/// Adds the texts of `more` for files `into` has none of.
pub(crate) fn keep_first(into: &mut IncludeTexts, more: &IncludeTexts) {
    for (path, text) in more.iter() {
        if into.get(path).is_none() {
            into.insert(path.clone(), Arc::clone(text));
        }
    }
}

/// Gives the newest undo step the texts it puts back.
pub(crate) fn note(doc: &mut DocState, before: IncludeTexts) {
    if let Some(step) = doc.history.undo.last_mut() {
        step.approx_bytes = step.approx_bytes.saturating_add(bytes(&before));
        step.includes = before;
    }
}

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
    /// Tells this text from a later one, for `version` of `font.features.setIncluded`.
    pub fn version(&self) -> String {
        format!("{:016x}", version(self.stored.as_bytes()))
    }
}

/// The files on disk the active document's feature code includes, in the order it reads them. They are read now.
pub fn files(s: &Session) -> Result<Vec<File>> {
    let doc = s.doc()?;
    let code: Vec<&str> = feature_code(&doc.font).filter(|code| code.contains("include")).collect();
    if code.is_empty() {
        return Ok(Vec::new());
    }
    let Ok(mut code) = VirtualFiles::new(ROOT, &code.join("\n")) else { return Ok(Vec::new()) };
    if let Some(dir) = doc.path.as_deref().and_then(crate::cmd::source_feature_dir) {
        code = code.with_include_dir(dir);
    }
    if let Some(check) = file_access::include_check() {
        code = code.with_include_check(check);
    }
    code = code.with_include_texts(doc.changed_includes().clone());
    Ok(included_files(&code, &Limits::default()).into_iter().map(|file| describe(doc, file)).collect())
}

fn describe(doc: &DocState, file: IncludedFile) -> File {
    let IncludedFile { name, path, text, lossy } = file;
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
    let read_only = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.permissions().readonly());
    if read_only(path) {
        return Some("the file is read-only".into());
    }
    path.parent().is_some_and(read_only).then(|| "its folder is read-only".into())
}

/// Whether the file at `path` is neither what it was when its text was read here nor `text` already. A file that is
/// gone counts as changed; `Err` says why it cannot be read.
fn moved_on(doc: &DocState, path: &Path, text: &str) -> std::result::Result<bool, String> {
    let now = match std::fs::read(path) {
        Ok(bytes) => version(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(format!("{} could not be read: {e}", path.display())),
    };
    Ok(doc.includes.disk.get(path) != Some(&now) && now != version(text.as_bytes()))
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
            Some((_, end)) if !end.is_empty() => *end,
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

/// `font.features.setIncluded`.
pub(crate) fn set(s: &mut Session, p: &Params) -> Result<Value> {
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
    if let Some(why) = file.unread.as_ref().or(file.locked.as_ref()) {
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
    // A text begun from another state of the file than the one there now would replace what changed in between.
    let disk = match doc.includes.disk.get(&path) {
        Some(disk) if file.changed => *disk,
        _ => read.unwrap_or_else(|| version(file.stored.as_bytes())),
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
    doc.includes.set(path, text, disk);
    doc.bump_revision();
    let changed = !doc.includes.changed.is_empty();
    if let Some(dropped) = dropped {
        s.note_dropped(dropped);
    }
    Ok(json!({ "include": file.name, "changed": changed }))
}

/// The texts not written yet, by path, with the names of the files.
fn unwritten(s: &Session) -> Result<Vec<(String, PathBuf, Arc<str>)>> {
    let doc = s.doc()?;
    if doc.changed_includes().is_empty() {
        return Ok(Vec::new());
    }
    let known = files(s)?;
    // The code may have stopped including one, or was saved into another folder.
    let name = |path: &Path| known.iter().find(|f| f.path.as_deref() == Some(path)).map_or_else(|| path.display().to_string(), |f| f.name.clone());
    Ok(doc.changed_includes().iter().map(|(path, text)| (name(path), path.clone(), Arc::clone(text))).collect())
}

/// The included files with changes that are not written, by name, and whether each changed on disk too: writing it would
/// replace that.
pub fn waiting(s: &Session) -> Result<Vec<(String, bool)>> {
    let doc = s.doc()?;
    Ok(unwritten(s)?.into_iter().map(|(name, path, text)| (name, moved_on(doc, &path, &text).unwrap_or(true))).collect())
}

/// The parameters `given` of a save that writes `includes` too, those that changed on disk among them.
pub fn write_with(given: &Map<String, Value>, includes: &[(String, bool)]) -> Map<String, Value> {
    let mut out = given.clone();
    out.insert("includedFiles".into(), json!("write"));
    let replace: Vec<&str> = includes.iter().filter(|(_, conflict)| *conflict).map(|(name, _)| name.as_str()).collect();
    if !replace.is_empty() {
        out.insert("replaceIncluded".into(), json!(replace));
    }
    out
}

/// Writes the changed texts into their files: those named in `only`, or all. Every file is checked before the first
/// is written. A file that changed on disk since it was read here is replaced only when `force` names it.
fn write(s: &mut Session, p: &Params, only: Option<&[&str]>, force: &dyn Fn(&str) -> bool) -> Result<Vec<String>> {
    let all = unwritten(s)?;
    if let Some(unknown) = only.unwrap_or_default().iter().find(|name| !all.iter().any(|(n, ..)| n == *name)) {
        return Err(p.bad(format!("`{unknown}` is no included file with changes that are not written")));
    }
    let wanted: Vec<_> = all.into_iter().filter(|(name, ..)| only.is_none_or(|only| only.contains(&name.as_str()))).collect();
    let doc = s.doc()?;
    for (name, path, text) in &wanted {
        if let Some(why) = write_refused(path) {
            return Err(p.bad(format!("`{name}` cannot be written: {why}")));
        }
        if moved_on(doc, path, text).map_err(|why| p.bad(why))? && !force(name) {
            return Err(p.bad(format!("`{name}` changed on disk since it was read; name it in `force` to replace it")));
        }
    }
    let mut written = Vec::new();
    for (name, path, text) in wanted {
        glyphcraft_format::write_atomic(&path, text.as_bytes()).map_err(|e| p.bad(format!("`{name}` was not written: {e}")))?;
        let doc = s.doc_mut()?;
        doc.includes.written(path, version(text.as_bytes()));
        doc.bump_revision();
        written.push(name);
    }
    Ok(written)
}

/// `font.features.writeIncluded`.
pub(crate) fn write_command(s: &mut Session, p: &Params) -> Result<Value> {
    let only = p.opt_strings("includes")?;
    let forced: Vec<&str> = match p.get("force") {
        Some(Value::Bool(_)) | None => Vec::new(),
        Some(_) => p.opt_strings("force")?.unwrap_or_default(),
    };
    let all = p.get("force") == Some(&Value::Bool(true));
    let written = write(s, p, only.as_deref(), &|name| all || forced.contains(&name))?;
    let left: Vec<String> = unwritten(s)?.into_iter().map(|(name, ..)| name).collect();
    Ok(json!({ "written": written, "unwritten": left }))
}

/// Saves the font with `save`; `includedFiles` of `p` says what becomes of the included files changed here, and the
/// reply names them.
pub(crate) fn with_save(s: &mut Session, p: &Params, save: impl FnOnce(&mut Session) -> Result<Value>) -> Result<Value> {
    // First, so that a file that is refused leaves the font as it is too.
    let replace = p.opt_strings("replaceIncluded")?.unwrap_or_default();
    let written = match p.opt_str("includedFiles")? {
        Some("write") if s.active().is_some() => write(s, p, None, &|name| replace.contains(&name))?,
        None | Some("write" | "leave") => Vec::new(),
        Some(other) => return Err(p.bad(format!("`includedFiles` is \"write\" or \"leave\", got \"{other}\""))),
    };
    let mut left: Vec<String> = unwritten(s).unwrap_or_default().into_iter().map(|(name, ..)| name).collect();
    left.sort();
    let mut reply = save(s)?;
    if let Some(map) = reply.as_object_mut() {
        for (key, names) in [("includedFilesWritten", written), ("includedFilesUnsaved", left)] {
            if !names.is_empty() {
                map.insert(key.into(), json!(names));
            }
        }
    }
    Ok(reply)
}

/// Refuses to close a document with changed texts, which a save of the font does not write.
pub(crate) fn refuse_loss(s: &Session, p: &Params) -> Result<()> {
    let names: Vec<String> = unwritten(s)?.into_iter().map(|(name, ..)| format!("`{name}`")).collect();
    if names.is_empty() {
        return Ok(());
    }
    Err(p.bad(format!(
        "included files have unsaved changes ({}): write them with font.features.writeIncluded, or pass discard: true",
        names.join(", ")
    )))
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
    let problem = |((d, range), (line, _)): ((&&glyphcraft_fea::Diagnostic, (usize, usize)), (usize, usize))| Problem {
        error: d.is_error(),
        message: d.message.clone(),
        line,
        range,
    };
    (about.iter().zip(ranges).zip(places).map(problem).collect(), true)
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
