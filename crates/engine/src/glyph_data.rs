//! The glyph data a document's commands read (`docs/spec/05-font-view.md` § 4.6).
//!
//! Layers, later ones winning per record: the built-in database; the user's custom files
//! (`GlyphData*.xml` in the `Info` folder of the settings folder, which the desktop app has read by
//! [`crate::Session::load_user_info`]); the files beside the document's source, unless the
//! font's *Ignore custom GlyphData file* parameter is on. A malformed file is skipped and
//! reported; the others still apply.
//!
//! Also here: the list of languages every place uses ([`Session::languages`]), which Font View's
//! Languages section lists as sets ([`Session::language_sets`]), and the user's `Groups*.plist` files with extra Categories and Languages
//! entries ([`crate::Session::set_user_groups`]). A system-wide `Info` folder holds the same two
//! kinds of file and gives way to the user's. The `CustomFilter*.plist` files beside a source are
//! read here too.

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use glyphcraft_glyphquery::{self as gq, GroupEntry, Groups, LanguageIndex, LanguageSet};
use glyphcraft_model::glyphdata::{GlyphData, MAX_CUSTOM_FILES, Record, sets, xml};
use glyphcraft_model::{Font, param_flag};

use crate::language_list::{self, Coverage, Entry};
use crate::settings::Reserved;
use crate::{EngineError, Result, Session};

/// The parameter that turns off the files beside the source.
pub const IGNORE_PARAM: &str = "Ignore custom GlyphData file";
/// Most custom files of one kind (the user's, or one document's); together they stay within
/// what the database merges.
pub const MAX_FILES: usize = MAX_CUSTOM_FILES / 2;

/// Largest `Groups*.plist` file read, in bytes.
pub const MAX_GROUPS_FILE_BYTES: usize = gq::MAX_GROUPS_BYTES;

/// The built-in database, shared.
pub(crate) fn builtin() -> Result<Arc<GlyphData>> {
    static BUILTIN: OnceLock<std::result::Result<Arc<GlyphData>, String>> = OnceLock::new();
    match BUILTIN.get_or_init(|| GlyphData::new().map(Arc::new).map_err(|e| e.to_string())) {
        Ok(d) => Ok(d.clone()),
        Err(e) => Err(EngineError::Internal(e.clone())),
    }
}

/// Parsed custom files and, when there are any, the database merged with them.
#[derive(Clone, Default)]
pub(crate) struct CustomData {
    pub(crate) files: Arc<Vec<Vec<Record>>>,
    pub(crate) merged: Option<Arc<GlyphData>>,
}

impl fmt::Debug for CustomData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CustomData").field("files", &self.files.len()).field("merged", &self.merged.is_some()).finish()
    }
}

/// Parses `files` (name, bytes), skipping and reporting the malformed ones and those past
/// [`MAX_FILES`].
pub(crate) fn parse_files(files: &[(&str, &[u8])], problems: &mut Vec<String>) -> Vec<Vec<Record>> {
    let mut out = Vec::new();
    for (i, (name, bytes)) in files.iter().enumerate() {
        if i >= MAX_FILES {
            problems.push(format!("glyph data file {name}: skipped, more than {MAX_FILES} files"));
            continue;
        }
        match xml::parse(bytes) {
            Ok(parsed) => {
                problems.extend(parsed.warnings.into_iter().map(|w| format!("glyph data file {name}: {w}")));
                out.push(parsed.records);
            }
            Err(e) => problems.push(format!("glyph data file {name} is ignored: {e}")),
        }
    }
    out
}

/// The database with `layers` on top; `None` without layers or when merging fails (reported).
pub(crate) fn merge(layers: &[&[Vec<Record>]], problems: &mut Vec<String>) -> Option<Arc<GlyphData>> {
    let all: Vec<Vec<Record>> = layers.iter().flat_map(|l| l.iter().cloned()).collect();
    if all.is_empty() {
        return None;
    }
    match GlyphData::with_custom(all) {
        Ok(d) => Some(Arc::new(d)),
        Err(e) => {
            problems.push(format!("custom glyph data is ignored: {e}"));
            None
        }
    }
}

/// Whether the font turns off the glyph data files beside its source.
pub fn ignores_source_files(font: &Font) -> bool {
    font.info.params.get(IGNORE_PARAM).and_then(param_flag) == Some(true)
}

/// The `GlyphData*.xml` files beside a source and in the `Info` folder beside it, by name, in
/// that order. Unreadable files are reported, not fatal.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn source_files(path: &std::path::Path, problems: &mut Vec<String>) -> Vec<(String, Vec<u8>)> {
    let Some(dir) = path.parent() else { return Vec::new() };
    let mut out = Vec::new();
    for folder in [dir.to_path_buf(), dir.join(INFO_FOLDER)] {
        out.extend(named_files(&folder, "GlyphData", ".xml", xml::MAX_FILE_BYTES, true, problems));
    }
    out
}

/// The `CustomFilter*.plist` files beside a source, by name. Unreadable files are reported.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn filter_files_beside(path: &std::path::Path, problems: &mut Vec<String>) -> Vec<(String, Vec<u8>)> {
    let Some(dir) = path.parent() else { return Vec::new() };
    // A bare file name has the empty path as its parent.
    let dir = if dir.as_os_str().is_empty() { std::path::Path::new(".") } else { dir };
    named_files(dir, FILTER_PREFIX, ".plist", gq::MAX_FILTER_FILE_BYTES, true, problems)
}

/// The browser hands such files in with [`crate::Session::set_source_filters`].
#[cfg(target_arch = "wasm32")]
pub(crate) fn filter_files_beside(_: &std::path::Path, _: &mut Vec<String>) -> Vec<(String, Vec<u8>)> {
    Vec::new()
}

/// What a filter file's name starts with; the rest of its stem is the section's title.
const FILTER_PREFIX: &str = "CustomFilter";
/// The title of a file named `CustomFilter.plist`.
const UNTITLED_FILTERS: &str = "CustomFilter";

/// The section title a filter file's name (or path) gives.
fn filter_title(name: &str) -> String {
    let file = std::path::Path::new(name).file_name().and_then(|n| n.to_str()).unwrap_or(name);
    let stem = file.strip_suffix(".plist").unwrap_or(file);
    let title = stem.strip_prefix(FILTER_PREFIX).unwrap_or(stem).trim();
    if title.is_empty() { UNTITLED_FILTERS.to_string() } else { title.to_string() }
}

/// Parses filter files (name, bytes) in order. A file that cannot be read, one past
/// [`MAX_FILES`] and one repeating a title are skipped and reported; so are unusable entries.
/// All files together hold at most as many filters as the Filters section.
pub(crate) fn parse_filter_files(files: &[(&str, &[u8])], problems: &mut Vec<String>) -> Vec<gq::FilterFile> {
    let mut out: Vec<gq::FilterFile> = Vec::new();
    let mut room = gq::MAX_FILTERS;
    for (i, (name, bytes)) in files.iter().enumerate() {
        if i >= MAX_FILES {
            problems.push(format!("filter file {name}: skipped, more than {MAX_FILES} files"));
            continue;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            problems.push(format!("filter file {name} is ignored: it is not UTF-8 text"));
            continue;
        };
        match gq::parse_filter_file(&filter_title(name), text, room) {
            Ok((file, found)) => {
                problems.extend(found.into_iter().map(|p| format!("filter file {name}: {p}")));
                if out.iter().any(|f| f.title == file.title) {
                    problems.push(format!("filter file {name} is ignored: another file has its title"));
                    continue;
                }
                room = room.saturating_sub(file.filters.len());
                out.push(file);
            }
            Err(e) => problems.push(format!("filter file {name} is ignored: {e}")),
        }
    }
    out
}

/// `user`'s entries after those of `system` that they do not replace by name.
fn over_system(user: Option<Arc<Groups>>, system: Option<Arc<Groups>>, problems: &mut Vec<String>) -> Option<Arc<Groups>> {
    let (Some(u), Some(s)) = (&user, &system) else { return user.or(system) };
    let keep = |system: &[GroupEntry], user: &[GroupEntry]| -> Vec<GroupEntry> {
        system.iter().filter(|e| !user.iter().any(|x| x.name == e.name)).cloned().collect()
    };
    let mut all = Groups { categories: keep(&s.categories, &u.categories), languages: keep(&s.languages, &u.languages) };
    let n = [&all.categories, &all.languages, &u.categories, &u.languages].iter().fold(0usize, |n, e| n.saturating_add(count_entries(e)));
    if n > gq::MAX_GROUP_ENTRIES {
        problems.push(format!("the system-wide groups files are ignored: with the user's they define more than {} entries", gq::MAX_GROUP_ENTRIES));
        return user;
    }
    all.categories.extend(u.categories.iter().cloned());
    all.languages.extend(u.languages.iter().cloned());
    Some(Arc::new(all))
}

/// The browser has no folder to list beside a source; the host hands such files in with
/// [`crate::Session::set_source_glyph_data`].
#[cfg(target_arch = "wasm32")]
pub(crate) fn source_files(_: &std::path::Path, _: &mut Vec<String>) -> Vec<(String, Vec<u8>)> {
    Vec::new()
}

/// The folder of custom glyph data and groups files, beside a source and in the settings folder.
#[cfg(not(target_arch = "wasm32"))]
const INFO_FOLDER: &str = "Info";

/// The files of `folder` whose name starts with `prefix` and ends with `suffix`, by name, each read
/// up to a byte past `limit`, so one that is too large is seen to be. `checked`: the automation
/// read root decides which may be read.
#[cfg(not(target_arch = "wasm32"))]
fn named_files(
    folder: &std::path::Path,
    prefix: &str,
    suffix: &str,
    limit: usize,
    checked: bool,
    problems: &mut Vec<String>,
) -> Vec<(String, Vec<u8>)> {
    use std::io::Read;
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else { return out };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(prefix) && n.ends_with(suffix))
        .take(MAX_FILES + 1)
        .collect();
    names.sort();
    for name in names {
        let file = folder.join(&name);
        if checked && let Err(e) = crate::file_access::check_read(&file) {
            problems.push(format!("{} is not read: {e}", file.display()));
            continue;
        }
        if !std::fs::metadata(&file).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let mut bytes = Vec::new();
        let most = (limit as u64).saturating_add(1);
        match std::fs::File::open(&file).and_then(|f| f.take(most).read_to_end(&mut bytes)) {
            Ok(_) => out.push((file.display().to_string(), bytes)),
            Err(e) => problems.push(format!("{} cannot be read: {e}", file.display())),
        }
    }
    out
}

// ── Languages and groups ────────────────────────────────────────────────────────────────────────

/// The list of languages, and the same as the sidebar takes them.
#[derive(Clone)]
struct Languages {
    entries: Arc<Vec<Entry>>,
    sets: Arc<Vec<LanguageSet>>,
}

impl Languages {
    fn new(entries: Vec<Entry>) -> Languages {
        let set = |l: &Entry| LanguageSet { id: l.id.clone(), name: l.name.clone(), script: l.script.clone(), characters: l.characters.clone() };
        Languages { sets: Arc::new(entries.iter().map(set).collect()), entries: Arc::new(entries) }
    }

    /// The built-in languages; decoded once and shared.
    fn built_in() -> Result<Languages> {
        static LANGUAGES: OnceLock<std::result::Result<Languages, String>> = OnceLock::new();
        let built = LANGUAGES.get_or_init(|| {
            sets::builtin().map_err(|e| e.to_string())?;
            let data = builtin().map_err(|e| e.to_string())?;
            Ok(Languages::new(language_list::all(&language_list::Changes::default(), &data)))
        });
        built.clone().map_err(EngineError::Internal)
    }
}

/// A session's list of languages, kept until the user changes it.
#[derive(Default)]
pub(crate) struct KnownLanguages {
    /// What the settings held when the list was made, and the list.
    kept: Mutex<Option<(serde_json::Value, Languages)>>,
}

/// The built-in language sets (grouped by script), as the sidebar takes them.
pub fn language_sets() -> Result<Arc<Vec<LanguageSet>>> {
    Languages::built_in().map(|l| l.sets)
}

/// The files that are UTF-8 text, as (name, text); the others are reported.
#[cfg(not(target_arch = "wasm32"))]
fn utf8_texts<'a>(files: &'a [(String, Vec<u8>)], problems: &mut Vec<String>) -> Vec<(&'a str, &'a str)> {
    let mut out = Vec::new();
    for (name, bytes) in files {
        match std::str::from_utf8(bytes) {
            Ok(text) => out.push((name.as_str(), text)),
            Err(_) => problems.push(format!("groups file {name} is ignored: it is not UTF-8 text")),
        }
    }
    out
}

/// How many entries `entries` define at all levels.
fn count_entries(entries: &[GroupEntry]) -> usize {
    let mut n = 0usize;
    let mut stack: Vec<&GroupEntry> = entries.iter().collect();
    while let Some(e) = stack.pop() {
        n = n.saturating_add(1);
        stack.extend(e.children.iter());
    }
    n
}

/// Reads `Groups*.plist` files (name, text) into one set of entries, in file order. A file that
/// cannot be read, one past [`MAX_FILES`], and one that would take the entries of all files past
/// the limit of one file are skipped and reported; so are unusable entries.
pub(crate) fn parse_groups_files(files: &[(&str, &str)], data: &GlyphData, problems: &mut Vec<String>) -> Option<Arc<Groups>> {
    let mut all = Groups::default();
    let mut total = 0usize;
    for (i, (name, text)) in files.iter().enumerate() {
        if i >= MAX_FILES {
            problems.push(format!("groups file {name}: skipped, more than {MAX_FILES} files"));
            continue;
        }
        match gq::parse_groups(text, data) {
            Ok((groups, found)) => {
                problems.extend(found.into_iter().map(|p| format!("groups file {name}: {p}")));
                let n = count_entries(&groups.categories).saturating_add(count_entries(&groups.languages));
                if total.saturating_add(n) > gq::MAX_GROUP_ENTRIES {
                    problems
                        .push(format!("groups file {name} is ignored: the groups files together define more than {} entries", gq::MAX_GROUP_ENTRIES));
                    continue;
                }
                total += n;
                all.categories.extend(groups.categories);
                all.languages.extend(groups.languages);
            }
            Err(e) => problems.push(format!("groups file {name} is ignored: {e}")),
        }
    }
    if all.categories.is_empty() && all.languages.is_empty() { None } else { Some(Arc::new(all)) }
}

impl Session {
    /// The glyph data of a document that has no source folder (a new one): the built-in database
    /// with the user's custom files on top.
    pub fn glyph_data_without_document(&self) -> Result<Arc<GlyphData>> {
        self.user_glyph_data.merged.clone().map_or_else(builtin, Ok)
    }

    /// The list of languages with the user's changes, the same `Arc` until those change.
    fn known_languages(&self) -> Result<Languages> {
        let stored = self.settings().get(Reserved::Languages.id()).unwrap_or_default();
        if stored.is_null() {
            return Languages::built_in();
        }
        let mut kept = self.languages.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((of, languages)) = kept.as_ref()
            && *of == stored
        {
            return Ok(languages.clone());
        }
        // Damaged built-in data is an error here too, not an empty list.
        Languages::built_in()?;
        let data = self.glyph_data_without_document()?;
        let languages = Languages::new(language_list::all(&language_list::changes(self.settings()), &data));
        *kept = Some((stored, languages.clone()));
        Ok(languages)
    }

    /// The languages every place lists: those built in, with the user's corrections, and the user's own, by script,
    /// then name.
    pub fn languages(&self) -> Result<Arc<Vec<Entry>>> {
        self.known_languages().map(|l| l.entries)
    }

    /// What the active document's font has of each of [`Session::languages`]: the language it has the largest share
    /// of first, then by name.
    pub fn language_coverage(&self) -> Result<Vec<Coverage>> {
        let languages = self.languages()?;
        let has: HashSet<u32> = self.font()?.glyphs.iter().flat_map(|g| g.unicodes.iter().copied()).collect();
        Ok(language_list::coverage(&languages, &has))
    }

    /// [`Session::languages`] as the sidebar's Languages section lists them and its badges count them.
    pub fn language_sets(&self) -> Result<Arc<Vec<LanguageSet>>> {
        self.known_languages().map(|l| l.sets)
    }

    /// The language sets named through the active document's glyph data, for the sidebar's
    /// Languages section and badges. Built once for each glyph data.
    pub fn language_index(&mut self) -> Result<Arc<LanguageIndex>> {
        let data = self.glyph_data()?;
        let languages = self.language_sets()?;
        if let Some(index) = self.language_index.as_ref().filter(|i| i.is_for(&languages, &data)) {
            return Ok(index.clone());
        }
        let index = Arc::new(LanguageIndex::new(languages, data).map_err(|e| EngineError::Internal(e.to_string()))?);
        self.language_index = Some(index.clone());
        Ok(index)
    }

    /// Sets the user's `Groups*.plist` files (name, text), in order: the app reads them from the
    /// `Info` folder of its settings folder. A character in a `list` is named through the built-in
    /// glyph data and the user's glyph data files, so the app sets those first
    /// ([`Session::set_user_glyph_data`]). Files that cannot be used are skipped; the problems are
    /// returned.
    pub fn set_user_groups(&mut self, files: &[(&str, &str)]) -> Vec<String> {
        self.set_groups(&[], files)
    }

    /// Sets the groups of the system-wide files and the user's, whose entries win.
    fn set_groups(&mut self, system: &[(&str, &str)], user: &[(&str, &str)]) -> Vec<String> {
        let mut problems = Vec::new();
        self.user_groups = None;
        self.glyph_data_revision += 1;
        let data = match self.glyph_data_without_document() {
            Ok(d) => d,
            Err(e) => {
                problems.push(format!("groups files are ignored: {e}"));
                return problems;
            }
        };
        let user = parse_groups_files(user, &data, &mut problems);
        let system = parse_groups_files(system, &data, &mut problems);
        self.user_groups = over_system(user, system, &mut problems);
        problems
    }

    /// Reads the user's glyph data (`GlyphData*.xml`) and groups (`Groups*.plist`) from the `Info`
    /// folder of the app's settings folder `settings` and sets them ([`Session::set_user_glyph_data`],
    /// [`Session::set_user_groups`]). Files that cannot be used are skipped; the problems are returned.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_user_info(&mut self, settings: &std::path::Path) -> Vec<String> {
        self.load_info(None, settings)
    }

    /// [`Session::load_user_info`] with the system-wide `Info` folder `system` read before the
    /// user's: a user's record or entry replaces the system's of the same name. Of more than
    /// [`MAX_FILES`] files of one kind, system-wide ones are left out first.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load_info(&mut self, system: Option<&std::path::Path>, settings: &std::path::Path) -> Vec<String> {
        let folder = settings.join(INFO_FOLDER);
        let mut problems = Vec::new();
        let read = |prefix: &str, suffix: &str, limit: usize, problems: &mut Vec<String>| {
            let user = named_files(&folder, prefix, suffix, limit, false, problems);
            let mut shared = system.map(|d| named_files(d, prefix, suffix, limit, false, problems)).unwrap_or_default();
            let room = MAX_FILES.saturating_sub(user.len());
            if shared.len() > room {
                problems.push(format!(
                    "only {room} system-wide {prefix} {files} read, {MAX_FILES} files in all",
                    files = glyphcraft_model::noun(room, "file is", "files are")
                ));
                shared.truncate(room);
            }
            (shared, user)
        };
        let (shared, user) = read("GlyphData", ".xml", xml::MAX_FILE_BYTES, &mut problems);
        let files: Vec<(&str, &[u8])> = shared.iter().chain(&user).map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
        if !files.is_empty() {
            problems.extend(self.set_user_glyph_data(&files));
        }
        let (shared, user) = read("Groups", ".plist", MAX_GROUPS_FILE_BYTES, &mut problems);
        let shared = utf8_texts(&shared, &mut problems);
        let user = utf8_texts(&user, &mut problems);
        if !shared.is_empty() || !user.is_empty() {
            problems.extend(self.set_groups(&shared, &user));
        }
        problems
    }

    /// Sets the `CustomFilter*.plist` files that sit beside the active document's source (name,
    /// bytes). `file.open` reads them from disk; tests and the browser build hand them in.
    /// Unusable files and entries are reported.
    pub fn set_source_filters(&mut self, files: &[(&str, &[u8])]) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        let parsed = parse_filter_files(files, &mut problems);
        self.doc_mut()?.filter_files = Arc::new(parsed);
        self.glyph_data_revision += 1;
        Ok(problems)
    }

    /// Reads the filter files beside `path` into the active document.
    pub(crate) fn load_source_filters(&mut self, path: &std::path::Path, warnings: &mut Vec<String>) -> Result<()> {
        let files = filter_files_beside(path, warnings);
        if !files.is_empty() {
            let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
            warnings.extend(self.set_source_filters(&refs)?);
        }
        Ok(())
    }

    /// The Categories and Languages entries of the user's `Groups*.plist` files, if there are any.
    pub fn user_groups(&self) -> Option<Arc<Groups>> {
        self.user_groups.clone()
    }

    /// Goes up each time the user's glyph data, a document's source glyph data or the user's
    /// groups are set, so a view built from them knows to read them again.
    pub fn glyph_data_revision(&self) -> u64 {
        self.glyph_data_revision
    }
}
