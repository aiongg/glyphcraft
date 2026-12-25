//! The files one compile reads: a closed set of texts by path, and optionally a folder that
//! include statements may also read from.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{Diagnostic, MAX_INCLUDE_FILES, MAX_PATH_BYTES, Severity};

/// The root file and the files it may include, by path. Paths are `/`-separated and relative;
/// an include statement names them as written here (`classes/Uppercase.fea`). The assembler in
/// `glyphcraft-features` makes one file per prefix, class and feature and a root file that
/// includes them in order.
///
/// Includes that name no file here are read from [`VirtualFiles::include_dir`] when it is set
/// (native targets only): each path is normalised against that folder and may climb out of it,
/// as the reference compilers read it; each file is read once, must be a regular file, must pass
/// the [`IncludeCheck`] when one is set, and counts towards [`crate::Limits::include_files`] and
/// [`crate::Limits::text_bytes`]. A file with a text of its own in [`VirtualFiles::include_texts`]
/// is not read: that text stands for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VirtualFiles {
    root: String,
    files: BTreeMap<String, Arc<str>>,
    include_dir: Option<PathBuf>,
    include_check: Option<IncludeCheck>,
    include_texts: IncludeTexts,
}

/// Texts that stand for files on disk, by path with links followed: what an editor changed in an
/// included file and has not written yet. A clone is cheap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IncludeTexts(Arc<BTreeMap<PathBuf, Arc<str>>>);

impl IncludeTexts {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, path: &Path) -> Option<&Arc<str>> {
        self.0.get(path)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&PathBuf, &Arc<str>)> {
        self.0.iter()
    }

    /// Puts `text` for `path`; returns the one before.
    pub fn insert(&mut self, path: PathBuf, text: Arc<str>) -> Option<Arc<str>> {
        Arc::make_mut(&mut self.0).insert(path, text)
    }
}

impl FromIterator<(PathBuf, Arc<str>)> for IncludeTexts {
    fn from_iter<I: IntoIterator<Item = (PathBuf, Arc<str>)>>(texts: I) -> Self {
        Self(Arc::new(texts.into_iter().collect()))
    }
}

/// Decides whether an included file on disk may be read: given its path with links followed, an
/// `Err` refuses it, with a message for the caller of the check. The compiler doesn't pass that on:
/// what it says of a refused file is what it says of one that is not there. Two are equal when they
/// are the same check.
#[derive(Clone)]
pub struct IncludeCheck(pub Arc<IncludeCheckFn>);

/// The function of an [`IncludeCheck`].
pub type IncludeCheckFn = dyn Fn(&Path) -> Result<(), String> + Send + Sync;

impl IncludeCheck {
    pub(crate) fn check(&self, path: &Path) -> Result<(), String> {
        (self.0)(path)
    }
}

impl PartialEq for IncludeCheck {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for IncludeCheck {}

impl std::fmt::Debug for IncludeCheck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IncludeCheck")
    }
}

impl VirtualFiles {
    /// The files of one compile, starting with the root file. Refused: an empty path or one
    /// longer than [`MAX_PATH_BYTES`].
    pub fn new(root_path: &str, root_text: &str) -> Result<Self, Diagnostic> {
        check_path(root_path)?;
        let mut files = BTreeMap::new();
        files.insert(root_path.to_string(), Arc::from(root_text));
        Ok(Self { root: root_path.to_string(), files, include_dir: None, include_check: None, include_texts: IncludeTexts::default() })
    }

    /// Adds or replaces a file. Refused: a bad path (as for [`VirtualFiles::new`]) or more than
    /// [`MAX_INCLUDE_FILES`] files. The total size is checked by the compile, against its limits.
    pub fn insert(&mut self, path: &str, text: &str) -> Result<(), Diagnostic> {
        check_path(path)?;
        if !self.files.contains_key(path) && self.files.len() >= MAX_INCLUDE_FILES {
            return Err(Diagnostic::request(Severity::Error, format!("feature code may use at most {MAX_INCLUDE_FILES} files")));
        }
        self.files.insert(path.to_string(), Arc::from(text));
        Ok(())
    }

    /// Lets include statements read files from `dir` (the source's folder) that are not in the
    /// set.
    pub fn with_include_dir(mut self, dir: PathBuf) -> Self {
        self.include_dir = Some(dir);
        self
    }

    /// Reads an included file on disk only when `check` allows it; any other is as if it were not there.
    pub fn with_include_check(mut self, check: IncludeCheck) -> Self {
        self.include_check = Some(check);
        self
    }

    pub fn include_check(&self) -> Option<&IncludeCheck> {
        self.include_check.as_ref()
    }

    /// Reads `texts` in place of the files on disk they stand for.
    pub fn with_include_texts(mut self, texts: IncludeTexts) -> Self {
        self.include_texts = texts;
        self
    }

    pub fn include_texts(&self) -> &IncludeTexts {
        &self.include_texts
    }

    /// The text that stands for the file on disk at `file`, with the file's path with links
    /// followed. The file itself may be gone.
    pub fn text_for(&self, file: &Path) -> Option<(PathBuf, Arc<str>)> {
        if self.include_texts.is_empty() {
            return None;
        }
        let real = match file.canonicalize() {
            Ok(real) => real,
            Err(_) => file.parent()?.canonicalize().ok()?.join(file.file_name()?),
        };
        let text = Arc::clone(self.include_texts.get(&real)?);
        Some((real, text))
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    pub fn get(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(|t| &**t)
    }

    /// The root file's text.
    pub fn root_text(&self) -> &str {
        self.get(&self.root).unwrap_or_default()
    }

    /// Every file, by path, in path order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.files.iter().map(|(p, t)| (p.as_str(), &**t))
    }

    pub fn include_dir(&self) -> Option<&std::path::Path> {
        self.include_dir.as_deref()
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The bytes of all files together, saturating.
    pub fn total_bytes(&self) -> usize {
        self.files.values().fold(0usize, |n, t| n.saturating_add(t.len()))
    }
}

fn check_path(path: &str) -> Result<(), Diagnostic> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES {
        return Err(Diagnostic::request(Severity::Error, format!("a feature file path must have 1 to {MAX_PATH_BYTES} bytes")));
    }
    Ok(())
}
