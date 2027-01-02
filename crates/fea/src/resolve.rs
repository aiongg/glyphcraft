//! Include statements, resolved before fea-rs runs.
//!
//! fea-rs loads every included file before it checks for cycles and depth, and it copies a
//! file's tree once for each statement that includes it, so a file included twice by a file
//! included twice, fifty levels down, grows without bound. This pass therefore follows the
//! include statements itself: it reads each file once, refuses cycles, chains deeper than the
//! limit, and code whose expanded size (each file counted once per inclusion) is over the
//! limit, and checks every file's nesting depth. fea-rs then reads only the files this pass
//! loaded. [`recheck`] applies the same limits to the code as the lift pass leaves it, which is
//! what fea-rs reads.
//!
//! A relative path is looked up against the root file's folder first, then against the
//! including file's folder; the first that names a file the [`crate::IncludeCheck`] allows wins. Paths are `/`-separated; an
//! absolute path is refused. A path may climb above the top of the file set: it then names a
//! file on disk outside the include folder, which is read when the [`crate::IncludeCheck`]
//! allows it (every file, without one).
//!
//! With an [`crate::IncludeCheck`], a file it refuses is as if it were not there, in every message
//! too ([`missing`]): whether it exists, and where a link leads, is not told.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fea_rs::parse::{SourceLoadError, SourceResolver};

use crate::{Diagnostic, Limits, MAX_PATH_BYTES, Severity, VirtualFiles};

/// The files one compile reads, by normalised path.
pub(crate) type Loaded = Arc<BTreeMap<String, Arc<str>>>;

/// Why an included file has no text: the one answer for a file that is not there and one the
/// include check of `files` refuses.
pub(crate) fn missing(files: &VirtualFiles) -> &'static str {
    if files.include_check().is_some() { "not found, or may not be read" } else { "not found" }
}

/// Follows the include statements from the root file and loads every file they reach.
pub(crate) fn load(files: &VirtualFiles, limits: &Limits) -> Result<(String, Loaded), Vec<Diagnostic>> {
    load_as(files, limits, View::Written)
}

/// Checks the code fea-rs is given (`files`, from `root`) against the limits of [`load`], its
/// tokens cut as fea-rs cuts them.
pub(crate) fn recheck(root: &str, files: &Loaded, limits: &Limits) -> Result<(), Vec<Diagnostic>> {
    let text = files.get(root).map_or("", |t| &**t);
    let mut set = VirtualFiles::new(root, text).map_err(|d| vec![d])?;
    for (path, text) in files.iter() {
        set.insert(path, text).map_err(|d| vec![d])?;
    }
    load_as(&set, limits, View::Parsed).map(|_| ())
}

fn load_as(files: &VirtualFiles, limits: &Limits, view: View) -> Result<(String, Loaded), Vec<Diagnostic>> {
    let root = normalize("", files.root())
        .ok_or_else(|| vec![Diagnostic::request(Severity::Error, format!("the root feature file path `{}` cannot be used", files.root()))])?;
    let mut loader = Loader::new(files, limits, view, &root);
    loader.loaded.insert(root.clone(), Arc::from(files.root_text()));
    let text = Arc::from(files.root_text());
    loader.visit(&root, &text).map_err(|d| vec![d])?;
    Ok((root, Arc::new(loader.loaded)))
}

/// A file on disk that feature code includes, directly or through another file ([`included_files`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncludedFile {
    /// Its path from the include folder, as diagnostics name it; as written when no file was found
    /// that may be read.
    pub name: String,
    /// Its path with links followed; `None` when it was not read.
    pub path: Option<PathBuf>,
    /// What stands in it, or why it was not read.
    pub text: Result<Arc<str>, String>,
    /// The file is not UTF-8: `text` has U+FFFD where it could not be read.
    pub lossy: bool,
    /// Where it was looked for when no file was found that may be read: paths from the include
    /// folder, as `name` is for a file that was found. Empty otherwise.
    pub tried: BTreeSet<String>,
}

/// The files on disk `files` includes, each once: those of a file in the order it names them,
/// before the ones they include in turn. It goes on past what [`load`] refuses (a file that is
/// missing, refused or too large, a cycle) within the same limits.
pub fn included_files(files: &VirtualFiles, limits: &Limits) -> Vec<IncludedFile> {
    let Some(root) = normalize("", files.root()) else { return Vec::new() };
    let mut loader = Loader::new(files, limits, View::Written, &root);
    let depth = limits.include_depth.min(crate::MAX_INCLUDE_DEPTH);
    let most = limits.include_files.min(crate::MAX_INCLUDE_FILES);
    let mut out = Vec::new();
    let mut seen = BTreeSet::from([root.clone()]);
    // Where in `out` the files are that were not found, by what the code calls them.
    let mut unread: HashMap<String, usize> = HashMap::new();
    // The files to look into with how deep they lie, the next one last.
    let mut pending: Vec<(String, Arc<str>, usize)> = vec![(root, Arc::from(files.root_text()), 1)];
    while let Some((from, text, at)) = pending.pop() {
        if at >= depth {
            continue;
        }
        let mut inside = Vec::new();
        for (raw, _) in include_statements(&text, View::Written) {
            if seen.len() >= most || raw.trim().is_empty() || raw.len() > MAX_PATH_BYTES {
                continue;
            }
            let Some(name) = loader.target(&from, raw) else {
                if seen.insert(raw.to_string()) {
                    unread.insert(raw.to_string(), out.len());
                    let text = Err(loader.not_found(raw));
                    out.push(IncludedFile { name: raw.to_string(), path: None, text, lossy: false, tried: BTreeSet::new() });
                }
                // Another file that names it so is looked in from its own folder.
                if let Some(file) = unread.get(raw).and_then(|i| out.get_mut(*i)) {
                    file.tried.extend(candidates(&loader.root_dir, &from, raw));
                }
                continue;
            };
            if !seen.insert(name.clone()) {
                continue;
            }
            if let Some(text) = files.get(&name) {
                inside.push((name, Arc::from(text), at + 1));
                continue;
            }
            let file = match loader.read_disk(&name) {
                Err(why) => IncludedFile { name, path: None, text: Err(why), lossy: false, tried: BTreeSet::new() },
                Ok((real, Contents::Text(text))) => IncludedFile { name, path: Some(real), text: Ok(text), lossy: false, tried: BTreeSet::new() },
                Ok((real, Contents::Bytes(bytes))) => {
                    let text = String::from_utf8_lossy(&bytes);
                    let lossy = matches!(text, std::borrow::Cow::Owned(_));
                    IncludedFile { name, path: Some(real), text: Ok(Arc::from(&*text)), lossy, tried: BTreeSet::new() }
                }
            };
            if let Ok(text) = &file.text {
                inside.push((file.name.clone(), Arc::clone(text), at + 1));
            }
            out.push(file);
        }
        pending.extend(inside.into_iter().rev());
    }
    out
}

/// What stands for an included file.
enum Contents {
    /// The text an editor holds for it.
    Text(Arc<str>),
    /// The file's own bytes.
    Bytes(Vec<u8>),
}

struct Loader<'a> {
    files: &'a VirtualFiles,
    limits: &'a Limits,
    view: View,
    loaded: BTreeMap<String, Arc<str>>,
    /// The expanded size of each file already followed, and how many files deep its includes go,
    /// itself counted.
    expanded: HashMap<String, (usize, usize)>,
    disk_bytes: usize,
    /// The include chain being followed, for cycles and depth.
    stack: Vec<String>,
    root_dir: String,
}

impl<'a> Loader<'a> {
    fn new(files: &'a VirtualFiles, limits: &'a Limits, view: View, root: &str) -> Self {
        Self {
            files,
            limits,
            view,
            loaded: BTreeMap::new(),
            expanded: HashMap::new(),
            disk_bytes: 0,
            stack: Vec::new(),
            root_dir: parent(root).to_string(),
        }
    }

    /// The file the statement `include(raw)` in the file `from` names. A candidate the include
    /// check refuses is passed over like one that is not there.
    fn target(&self, from: &str, raw: &str) -> Option<String> {
        resolve(&self.root_dir, from, raw, |p| self.exists(p))
    }

    fn not_found(&self, name: &str) -> String {
        format!("`{name}` was {}", missing(self.files))
    }

    /// The expanded size of `path` and how many files deep its includes go.
    fn visit(&mut self, path: &str, text: &Arc<str>) -> Result<(usize, usize), Diagnostic> {
        if let Some(&known) = self.expanded.get(path) {
            return Ok(known);
        }
        check_nesting(path, text, self.view, self.limits.nesting_depth.min(crate::MAX_NESTING_DEPTH))?;
        self.stack.push(path.to_string());
        let mut size = text.len();
        let mut height = 1usize;
        for (raw, span) in include_statements(text, self.view) {
            let Some(target) = self.target(path, raw) else {
                // fea-rs reports the missing file at the statement.
                continue;
            };
            if self.stack.contains(&target) {
                return Err(Diagnostic::at(path, span, Severity::Error, format!("`{target}` includes itself through this statement")));
            }
            let depth = self.limits.include_depth.min(crate::MAX_INCLUDE_DEPTH);
            let too_deep = || Diagnostic::at(path, span.clone(), Severity::Error, format!("includes may be nested at most {depth} deep"));
            if self.stack.len() >= depth {
                return Err(too_deep());
            }
            let child = match self.loaded.get(&target) {
                Some(text) => text.clone(),
                None => {
                    let text = self.read(&target).map_err(|m| Diagnostic::at(path, span.clone(), Severity::Error, m))?;
                    self.loaded.insert(target.clone(), text.clone());
                    text
                }
            };
            let (child_size, child_height) = self.visit(&target, &child)?;
            // A file followed before may lie deeper here than where it was first included.
            if self.stack.len().saturating_add(child_height) > depth {
                return Err(too_deep());
            }
            height = height.max(child_height.saturating_add(1));
            size = size.saturating_add(child_size);
            if size > self.limits.text_bytes {
                return Err(Diagnostic::at(
                    path,
                    span,
                    Severity::Error,
                    format!("the feature code with its includes comes to more than {} bytes", self.limits.text_bytes),
                ));
            }
        }
        self.stack.pop();
        self.expanded.insert(path.to_string(), (size, height));
        Ok((size, height))
    }

    /// Whether `path` names a file in the set, or one on disk that the include check allows.
    fn exists(&self, path: &str) -> bool {
        if self.files.get(path).is_some() {
            return true;
        }
        let Some(file) = self.disk_path(path) else {
            return false;
        };
        let check = self.files.include_check();
        if let Some((real, _)) = self.files.text_for(&file) {
            return check.is_none_or(|check| check.check(&real).is_ok());
        }
        if !file.is_file() {
            return false;
        }
        match check {
            Some(check) => file.canonicalize().is_ok_and(|real| check.check(&real).is_ok()),
            None => true,
        }
    }

    fn read(&mut self, path: &str) -> Result<Arc<str>, String> {
        let limit = self.limits.include_files.min(crate::MAX_INCLUDE_FILES);
        if self.loaded.len() >= limit {
            return Err(format!("feature code may read at most {limit} files"));
        }
        if let Some(text) = self.files.get(path) {
            return Ok(Arc::from(text));
        }
        match self.read_disk(path)?.1 {
            Contents::Text(text) => Ok(text),
            Contents::Bytes(bytes) => String::from_utf8(bytes).map(Arc::from).map_err(|_| format!("`{path}` is not UTF-8 text")),
        }
    }

    /// What stands for the file on disk that `path` names, and its path with links followed.
    fn read_disk(&mut self, path: &str) -> Result<(PathBuf, Contents), String> {
        let Some(file) = self.disk_path(path) else {
            return Err(self.not_found(path));
        };
        let check = self.files.include_check();
        let (real, changed) = match self.files.text_for(&file) {
            Some((real, text)) => (real, Some(text)),
            None => match file.canonicalize() {
                Ok(real) => (real, None),
                Err(_) if check.is_some() => return Err(self.not_found(path)),
                Err(e) => return Err(format!("`{path}` could not be read: {e}")),
            },
        };
        if check.is_some_and(|check| check.check(&real).is_err()) {
            return Err(self.not_found(path));
        }
        let budget = self.limits.text_bytes.saturating_sub(self.files.total_bytes()).saturating_sub(self.disk_bytes);
        let too_much = format!("the feature code with its includes comes to more than {} bytes", self.limits.text_bytes);
        if let Some(text) = changed {
            self.disk_bytes = self.disk_bytes.saturating_add(text.len());
            return if text.len() > budget { Err(too_much) } else { Ok((real, Contents::Text(text))) };
        }
        // Opening a named pipe would wait for a writer.
        if !std::fs::metadata(&real).is_ok_and(|m| m.is_file()) {
            return Err(format!("`{path}` is not a file"));
        }
        // The length on record can be wrong (special files report zero, a file can grow), so the
        // read itself stops one byte past the budget, and what was read is what counts.
        let mut bytes = Vec::new();
        let limit = u64::try_from(budget).unwrap_or(u64::MAX).saturating_add(1);
        std::fs::File::open(&real)
            .and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, limit), &mut bytes))
            .map_err(|e| format!("`{path}` could not be read: {e}"))?;
        self.disk_bytes = self.disk_bytes.saturating_add(bytes.len());
        if bytes.len() > budget {
            return Err(too_much);
        }
        Ok((real, Contents::Bytes(bytes)))
    }

    fn disk_path(&self, path: &str) -> Option<PathBuf> {
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        self.files.include_dir().map(|d| d.join(path))
    }
}

/// The first of the candidate paths for `raw`, included from `from`, that `exists`; `None`
/// when the path is refused or names no file.
pub(crate) fn resolve(root_dir: &str, from: &str, raw: &str, exists: impl Fn(&str) -> bool) -> Option<String> {
    candidates(root_dir, from, raw).find(|p| exists(p))
}

/// Where `raw`, included from `from`, is looked for, the first place first.
fn candidates(root_dir: &str, from: &str, raw: &str) -> impl Iterator<Item = String> {
    [normalize(root_dir, raw), normalize(parent(from), raw)].into_iter().flatten()
}

pub(crate) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// `raw` joined to `dir`, with `.` and `..` resolved; a path that climbs above the top keeps
/// its leading `..` parts. `None` for an absolute path, an empty one or one longer than
/// [`MAX_PATH_BYTES`].
pub(crate) fn normalize(dir: &str, raw: &str) -> Option<String> {
    let absolute = raw.starts_with('/') || raw.starts_with('\\') || raw.as_bytes().get(1) == Some(&b':');
    if absolute || raw.len() > MAX_PATH_BYTES {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in dir.split('/').chain(raw.split('/')) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|p| *p != "..") => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    let path = parts.join("/");
    (!path.is_empty() && path.len() <= MAX_PATH_BYTES).then_some(path)
}

/// How a piece of code is cut into tokens.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    /// As written: a `#` or a quote starts a comment or a string wherever it stands.
    Written,
    /// As fea-rs 1.0.0 cuts it (`parse/lexer.rs`): a name runs on through `#` and quotes. The
    /// lift pass puts a space before them, so both views of its text are the same; the checks of
    /// that text do not rely on it.
    Parsed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lexeme {
    Punct(u8),
    /// A name or keyword.
    Name,
    /// The path of an include statement, from behind the opening parenthesis.
    Path,
    Other,
}

/// The tokens of feature code, as far as includes and nesting need them.
struct Lexemes<'a> {
    bytes: &'a [u8],
    at: usize,
    view: View,
    /// The last token was a backslash, or a decimal number (which may take a unit).
    after_backslash: bool,
    after_number: bool,
    /// The last tokens were the keyword `include` and white space, then the parenthesis too.
    after_include: bool,
    in_path: bool,
}

impl<'a> Lexemes<'a> {
    fn new(text: &'a str, view: View) -> Self {
        let at = byte_order_mark(text);
        Self { bytes: text.as_bytes(), at, view, after_backslash: false, after_number: false, after_include: false, in_path: false }
    }

    fn byte(&self, at: usize) -> u8 {
        self.bytes.get(at).copied().unwrap_or(0)
    }

    /// The end of the run of bytes from `at` on that `holds` accepts.
    fn run(&self, at: usize, holds: impl Fn(u8) -> bool) -> usize {
        self.bytes.get(at..).and_then(|rest| rest.iter().position(|b| !holds(*b))).map_or(self.bytes.len(), |n| at + n)
    }

    fn name_end(&self, at: usize) -> usize {
        let glued = self.view == View::Written;
        self.run(at, |b| {
            let special = matches!(b, b'\''..=b',' | b';'..=b'@' | b'['..=b']' | b'{' | b'}' | b'!');
            !(special || is_space(b) || (glued && matches!(b, b'#' | b'"')))
        })
    }

    /// The end of the number whose first digit is at `at`, and whether it is a decimal one.
    fn number_end(&self, at: usize) -> (usize, bool) {
        let digit = |b: u8| b.is_ascii_digit();
        if self.byte(at) == b'0' && self.byte(at + 1) != b'.' {
            return match self.byte(at + 1) {
                b'x' | b'X' => (self.run(at + 2, |b| b.is_ascii_hexdigit()), false),
                b'0'..=b'9' => (self.run(at + 1, |b| matches!(b, b'0'..=b'7')), false),
                _ => (at + 1, true),
            };
        }
        let end = self.run(at + 1, digit);
        (if self.byte(end) == b'.' { self.run(end + 1, digit) } else { end }, true)
    }
}

impl Iterator for Lexemes<'_> {
    type Item = (Lexeme, Range<usize>);

    fn next(&mut self) -> Option<Self::Item> {
        let start = self.at;
        let first = *self.bytes.get(start)?;
        let (after_backslash, after_number) = (std::mem::take(&mut self.after_backslash), std::mem::take(&mut self.after_number));
        let (after_include, in_path) = (std::mem::take(&mut self.after_include), std::mem::take(&mut self.in_path));
        let mut lexeme = Lexeme::Other;
        self.at = match first {
            // The path's first byte belongs to it whatever it is.
            _ if in_path => {
                lexeme = Lexeme::Path;
                self.run(start + 1, |b| b != b')')
            }
            b if is_space(b) => {
                self.after_include = after_include;
                self.run(start, is_space)
            }
            b'#' => skip_comment(self.bytes, start),
            b'"' => skip_string(self.bytes, start).min(self.bytes.len()),
            b'0'..=b'9' if after_backslash => self.run(start, |b| b.is_ascii_digit()),
            b'0'..=b'9' => {
                let (end, decimal) = self.number_end(start);
                self.after_number = decimal;
                end
            }
            // `-01` and `-0x1` are a hyphen and a number.
            b'-' if self.byte(start + 1).is_ascii_digit()
                && !(self.byte(start + 1) == b'0' && matches!(self.byte(start + 2), b'0'..=b'9' | b'x' | b'X')) =>
            {
                self.after_number = true;
                self.number_end(start + 1).0
            }
            b'n' | b'u' | b'd' if after_number => start + 1,
            b'@' => self.name_end(start + 1),
            b'\\' => {
                self.after_backslash = true;
                start + 1
            }
            b'(' => {
                self.in_path = after_include;
                lexeme = Lexeme::Punct(b'(');
                start + 1
            }
            b'{' | b'}' | b'[' | b']' | b')' => {
                lexeme = Lexeme::Punct(first);
                start + 1
            }
            b';' | b':' | b',' | b'-' | b'=' | b'!' | b'<' | b'>' | b'\'' | b'$' | b'*' | b'+' | b'/' => start + 1,
            _ => {
                lexeme = Lexeme::Name;
                let end = self.name_end(start + 1);
                self.after_include = !after_backslash && self.bytes.get(start..end).is_some_and(|name| name == b"include");
                end
            }
        };
        Some((lexeme, start..self.at))
    }
}

/// White space as fea-rs's lexer has it.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | 0x09..=0x0D)
}

/// The length of the byte order mark `text` starts with, 0 without one.
pub(crate) fn byte_order_mark(text: &str) -> usize {
    if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 }
}

/// Most bytes the paths of one text may have together in [`included_paths`]: one that is not closed goes on to the next `)`,
/// so many of them have much of the text each.
const MAX_PATH_TEXT: usize = 1 << 20;

/// The path of every `include( )` in `text`, for one who has to judge a text without knowing what will be made of it: in
/// comments and strings too, and where a line's leading `#` is taken off. Also those that are there only once a text is
/// prepared for a compile: the names of glyphs come in the place of each `$[…]`, so that one can give the word or its
/// beginning, and a block up to an `#endif` can go. `None` when there are more than [`MAX_PATH_TEXT`] bytes of them.
pub fn included_paths(text: &str) -> Option<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    if !text.contains("include") && !text.contains("$[") {
        return Some(found);
    }
    add_paths(text, &mut found)?;
    if text.contains('#') {
        let bare: Vec<&str> = text.split(['\n', '\r']).map(|line| line.strip_prefix('#').unwrap_or(line)).collect();
        add_paths(&bare.join("\n"), &mut found)?;
    }
    Some(found)
}

fn add_paths(text: &str, found: &mut BTreeSet<String>) -> Option<()> {
    let mut left = MAX_PATH_TEXT;
    for open in path_starts(text.as_bytes()) {
        let path = text.get(open + 1..).and_then(|rest| rest.split(')').next()).unwrap_or_default();
        left = left.checked_sub(path.len())?;
        if !path.trim().is_empty() {
            found.insert(path.trim().to_string());
        }
    }
    Some(())
}

/// Where the parentheses of [`included_paths`] open. From the end to the start: what follows each place is known then, and
/// the time taken grows only with the length of the text.
fn path_starts(bytes: &[u8]) -> BTreeSet<usize> {
    let mut found = BTreeSet::new();
    let mut add = |at: usize| {
        if bytes.get(at) == Some(&b'(') {
            found.insert(at);
        }
    };
    // What comes next but for white space and comments: after this byte, after the end of its line, after the next `e`.
    let (mut next, mut line, mut word) = (bytes.len(), bytes.len(), bytes.len());
    // Each `]`: what comes next after it, and the `]` of the brackets around it. `end` is the one that closes brackets
    // opened here; `double` and `single` are what `end` is after the next quote of each kind.
    let mut closed: Vec<(usize, Option<usize>)> = Vec::new();
    let (mut end, mut double, mut single) = (None, None, None);
    for (at, &b) in bytes.iter().enumerate().rev() {
        let before = bytes.get(..at).unwrap_or_default();
        let after = bytes.get(at + 1..).unwrap_or_default();
        match b {
            b'e' => {
                if before.ends_with(b"includ") {
                    add(next);
                }
                word = next;
            }
            b'f' => {
                let sign = before.strip_suffix(b"endi").and_then(|rest| rest.iter().rfind(|&&b| !is_space(b)));
                if sign == Some(&b'#') {
                    add(line);
                }
            }
            b']' => {
                let rest_of_word = (1..b"include".len()).any(|from| b"include".get(from..).is_some_and(|rest| after.starts_with(rest)));
                closed.push((if rest_of_word { word } else { next }, end));
                end = Some(closed.len() - 1);
            }
            b'[' => {
                let token = end.and_then(|n| closed.get(n)).copied();
                if let Some((follows, _)) = token.filter(|_| before.ends_with(b"$")) {
                    add(follows);
                }
                end = token.and_then(|(_, around)| around);
            }
            b'"' | b'\'' => {
                let quote = if b == b'"' { &mut double } else { &mut single };
                let unquoted = std::mem::replace(&mut end, *quote);
                // An escaped one opens a quote, but closes none.
                if before.iter().rev().take_while(|&&b| b == b'\\').count() % 2 == 0 {
                    *quote = unquoted;
                }
            }
            _ => {}
        }
        match b {
            b'\n' | b'\r' => line = next,
            b'#' => next = line,
            _ if is_space(b) => {}
            _ => next = at,
        }
    }
    found
}

/// The include statements of `text`: the path with surrounding white space trimmed, and the
/// statement's byte range. Comments, strings and the paths themselves are skipped. `include`
/// counts wherever fea-rs reads it as the keyword, whatever stands before it: its error recovery
/// follows `-include(…)`, `1include(…)` and the like, and every statement it follows must be
/// counted here. A name that ends in `include` counts too, and so do statements inside anonymous
/// blocks, which only makes the checks stricter.
pub(crate) fn include_statements(text: &str, view: View) -> Vec<(&str, Range<usize>)> {
    let mut out = Vec::new();
    if !text.contains("include") {
        return out;
    }
    let mut push = |start: usize, path: Range<usize>| {
        if let Some(path_text) = text.get(path.clone()) {
            let trimmed = path_text.trim_matches(|c: char| c.is_ascii_whitespace());
            out.push((if trimmed.is_empty() { path_text } else { trimmed }, start..(path.end + 1).min(text.len())));
        }
    };
    // Where the last name that ends in `include` has that word.
    let mut keyword: Option<usize> = None;
    // The first `)` behind the last parenthesis that was no keyword's.
    let mut close = 0;
    let mut lexemes = Lexemes::new(text, view);
    while let Some((lexeme, range)) = lexemes.next() {
        match lexeme {
            Lexeme::Name => {
                let ends = text.as_bytes().get(range.clone()).is_some_and(|name| name.ends_with(b"include"));
                keyword = ends.then(|| range.end - b"include".len());
            }
            // The path comes next.
            Lexeme::Punct(b'(') if lexemes.in_path => {}
            // Not the keyword to fea-rs: what follows is read as code, not as a path.
            Lexeme::Punct(b'(') => {
                if let Some(start) = keyword.take() {
                    if close < range.end {
                        close = lexemes.run(range.end, |b| b != b')');
                    }
                    push(start, range.end..close);
                }
            }
            Lexeme::Path => {
                if let Some(start) = keyword.take() {
                    push(start, range);
                }
            }
            Lexeme::Other if text.as_bytes().get(range.start).copied().is_some_and(is_space) => {}
            _ => keyword = None,
        }
    }
    out
}

pub(crate) fn skip_comment(bytes: &[u8], i: usize) -> usize {
    bytes.get(i..).and_then(|rest| rest.iter().position(|&c| c == b'\n' || c == b'\r')).map_or(bytes.len(), |n| i + n)
}

pub(crate) fn skip_string(bytes: &[u8], i: usize) -> usize {
    bytes.get(i + 1..).and_then(|rest| rest.iter().position(|&c| c == b'"')).map_or(bytes.len(), |n| i + n + 2)
}

/// Refuses braces, brackets and parentheses nested deeper than `limit`, outside comments and
/// strings. fea-rs's parser recurses on them.
pub(crate) fn check_nesting(path: &str, text: &str, view: View, limit: usize) -> Result<(), Diagnostic> {
    let mut depth = 0usize;
    for (lexeme, range) in Lexemes::new(text, view) {
        match lexeme {
            Lexeme::Punct(b'{' | b'[' | b'(') => {
                depth += 1;
                if depth > limit {
                    return Err(Diagnostic::at(path, range, Severity::Error, format!("braces and brackets may be nested at most {limit} deep")));
                }
            }
            Lexeme::Punct(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

/// What fea-rs reads through: the files [`load`] found, nothing else.
pub(crate) struct MapResolver {
    pub files: Loaded,
    pub root_dir: String,
    /// What it says of any other file ([`missing`]).
    pub missing: &'static str,
}

impl SourceResolver for MapResolver {
    fn get_contents(&self, path: &Path) -> Result<Arc<str>, SourceLoadError> {
        let key = path.to_string_lossy();
        self.files.get(key.as_ref()).cloned().ok_or_else(|| SourceLoadError::new(path.to_path_buf(), format!("file {}", self.missing)))
    }

    fn resolve_raw_path(&self, path: &Path, included_from: Option<&Path>) -> PathBuf {
        let raw = path.to_string_lossy();
        let from = included_from.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        if included_from.is_none() {
            return path.to_path_buf();
        }
        let found = resolve(&self.root_dir, &from, &raw, |p| self.files.contains_key(p));
        PathBuf::from(found.unwrap_or_else(|| raw.into_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_normalised_and_may_climb_out() {
        assert_eq!(normalize("a/b", "../c.fea").as_deref(), Some("a/c.fea"));
        assert_eq!(normalize("", "./x/./y.fea").as_deref(), Some("x/y.fea"));
        assert_eq!(normalize("", "../c.fea").as_deref(), Some("../c.fea"));
        assert_eq!(normalize("a", "../../b/../c.fea").as_deref(), Some("../c.fea"));
        assert_eq!(normalize("", "/etc/passwd"), None);
        assert_eq!(normalize("", "C:/x.fea"), None);
    }

    #[test]
    fn include_statements_skip_comments_and_strings() {
        let text = "# include(a.fea)\ninclude(b.fea);\nname \"include(c)\"; -include(d); include ( e f.fea )";
        let paths: Vec<&str> = include_statements(text, View::Written).into_iter().map(|(p, _)| p).collect();
        assert_eq!(paths, ["b.fea", "d", "e f.fea"]);
        // Any white space may stand before the path; a name's `include` hides nothing behind it.
        let text = "include\u{b}(a.fea); xinclude( include(b.fea) ); 0xinclude(c.fea) 1ninclude(d.fea)";
        let paths: Vec<&str> = include_statements(text, View::Parsed).into_iter().map(|(p, _)| p).collect();
        assert_eq!(paths, ["a.fea", "include(b.fea", "b.fea", "c.fea", "d.fea"]);
        // To fea-rs a name runs on through `#` and quotes.
        let text = "a# include(b.fea) \n c\" include(d.fea)";
        assert_eq!(include_statements(text, View::Parsed).len(), 2);
        assert_eq!(include_statements(text, View::Written).len(), 0);
    }

    /// Red when an agent kept to a folder can hide an include from the check of what it writes.
    #[test]
    fn included_paths_count_wherever_they_stand() {
        let paths = |text: &str| included_paths(text).map(Vec::from_iter);
        let hidden = [
            "# include(a.fea)",
            "name \"include(a.fea)\";",
            "include #\n(a.fea)",
            "include\u{b}\n# one\n  # two (b.fea)\r\n( a.fea )",
            "#include\n#(a.fea)",
            "# disabled\r\n#include\r\n#(a.fea);",
            "include\n#ifdef VARIABLE\nx\n#endif\n(a.fea);",
            "$[x] #ifdef VARIABLE\nx\n#endif\n(a.fea);",
            "[$[name == \"include\"](a.fea)]",
            "[$[name == \"inc\"]lude(a.fea)]",
            "[in$[name == \"clude\"] (a.fea)]",
            "[$[name == \"]\\\"]\" and class in [a b]]e # x\n(a.fea)]",
            "# it's $[ one \"\n[$[name == 'include'](a.fea)]",
        ];
        for text in hidden {
            assert_eq!(paths(text), Some(vec!["a.fea".to_string()]), "{text}");
        }
        assert_eq!(paths("pos [a b] (wght=400:10) [$[a] b] (wght=400:1) $[a] $[b]; included (x) # ifdef\n(y)"), Some(Vec::new()));
        // Each in time that grows with the text alone.
        assert_eq!(included_paths(&"xinclude(".repeat(1 << 18)), None);
        for text in ["include#", "include#\n#", "$[", "]lude", "$[\"\\'", "#\n", "# endif"] {
            assert_eq!(paths(&format!("{}include", text.repeat(1 << 18))), Some(Vec::new()), "{text}");
        }
    }
}
