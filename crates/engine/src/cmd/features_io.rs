//! Feature files: File › Import › Features… reads a `.fea` file into the font's prefixes, classes
//! and features, and `file.exportFeatures` writes a master's assembled feature code (the `fea`
//! format) or its kerning as `kern` and `vkrn` features (the `fea-kern` format). Rows: `file.importFeatures`,
//! `dialog.importFeatures`, `file.exportFeatures` (`spec/inventory/07-import-export.toml`), the
//! `fea` and `fea-kern` formats (`spec/inventory/30-formats.toml`).
//!
//! Importing:
//! 1. The file is read (at most [`MAX_TEXT_BYTES`], UTF-8) and every `include(…)` is replaced by
//!    the file it names, tried against the imported file's folder and then the including file's
//!    folder, as the feature-file specification resolves them. An included file must lie inside
//!    the imported file's folder; at most [`glyphcraft_fea::MAX_INCLUDE_FILES`] files,
//!    [`glyphcraft_fea::MAX_INCLUDE_DEPTH`] levels and [`MAX_TEXT_BYTES`] of text in all. Text
//!    passed as `text` keeps its includes as written.
//! 2. A text in the form the UFO writer gives (`glyphcraft_io_ufo::features`) splits back into
//!    the entries it was written from, flags and notes included. Any other text is split at the
//!    top level: a class definition (`@Name = [ … ];` or `@Name = @Other;`) becomes a class, a
//!    `feature tag { … } tag;` block a feature, and each run of other statements and comments
//!    between them a prefix named `Prefix`. A `# Prefix: name` comment starts a prefix of that
//!    name. Statements the split does not recognise (a `useExtension` feature, an `anon` block,
//!    a class whose value is not a list) stay in a prefix as written.
//! 3. The entries are added after the font's, as one undo step. A class or prefix whose name the
//!    font already uses gets the first free numeric suffix (`Upper2`), and the imported code's
//!    references to a renamed class follow it. A feature keeps its tag: blocks of one tag add up
//!    in the feature-file language, and a suffix would not be a tag. A font has each
//!    `languagesystem` statement once, `DFLT dflt` before the others, so those the font has
//!    already are left out ([`leave_languages_out`]).
//! 4. What the font has word for word already is left out ([`Sought`]), as its entries hold it or as an export of the
//!    font writes it for any master ([`each_form`]). A feature whose tag the font has with other code ([`same_tags`]) comes in beside the font's,
//!    in its place, or not at all, as `onSameTag` says. Only an entry can be replaced: a block in shared code or in an
//!    included file stays where it is, and so does an entry that is turned off, which counts as none.
//!
//! The `fea` export writes the text of included files in the place of the statements that name them, as the compiler reads
//! them, so the file stands on its own; `includes: "keep"` leaves the statements and says which files have to go along.
//!
//! A text most of whose statements begin with no word of the language is refused before
//! anything else is said of it ([`other_text`]): a font source is text too. Glyphs the code names
//! and the font lacks are listed ([`missing_glyphs`]); `onMissingGlyphs` says whether the code comes
//! in as it is, not at all, or without what needs them ([`leave_glyphs_out`]).
//!
//! The scanner never recurses except through includes, which are bounded by depth; braces only
//! count a depth, capped at [`glyphcraft_io_ufo::features::MAX_DEPTH`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use glyphcraft_features::assemble::MORX_PREFIX;
use glyphcraft_features::edit::STATEMENT_KEYWORDS;
use glyphcraft_features::glyph_refs::{tokenize, undefined_glyphs};
use glyphcraft_features::{EntryKind, EntryRef, MAX_ENTRIES, MAX_ENTRY_BYTES, Target, assemble};
use glyphcraft_io_ufo::features as ufo_features;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Snippet};
use glyphcraft_spacing::fea_kern;
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, facing, group_list, pairs};
use glyphcraft_spacing::{metrics_source, round_half_up};
use serde_json::{Value, json};

use super::features_compile::Includes;
use super::subset_source_fea::Pruner;
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Most bytes of feature text one import reads, included files counted.
pub const MAX_TEXT_BYTES: usize = 16 << 20;
/// Most include statements one import follows (an empty file included from many places costs
/// no text, so the text cap alone does not bound the work).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub const MAX_INCLUDE_STATEMENTS: usize = 100_000;
/// The name an imported prefix gets when no `# Prefix:` comment names it.
pub const PREFIX_NAME: &str = "Prefix";
/// Most names one result lists in each list; the counts are always complete.
const MAX_REPORTED: usize = 1000;
/// Longest file name `fileName` may give, in bytes.
const MAX_FILE_NAME: usize = 200;
/// Bytes that end a word of feature code.
const SEPARATORS: &[u8] = b"{};[]()=,<>'\"#";
/// Words that begin a statement of feature code, beside [`STATEMENT_KEYWORDS`].
const MORE_KEYWORDS: [&str; 3] = ["anon", "anonymous", "condition"];
/// Most work an import puts into the forms of the font's own code ([`each_form`]), in bytes of code read and written.
const MAX_FORM_WORK: usize = 4 * MAX_TEXT_BYTES;
/// What following one include statement counts as in that work: it asks the file system.
const STATEMENT_WORK: usize = 256;
/// What reading one glyph of the font for a master counts as in it.
const GLYPH_WORK: usize = 32;
/// Most times the code is read again for glyphs the font lacks: one reading lists a limited number of them.
const MAX_READINGS: usize = 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.importFeatures",
            "Features…",
            ["File", "Import"],
            None,
            "{file?: path of a .fea file | text?: feature code (exactly one of the two), onMissingGlyphs?: \"keep\" (default) | \"ask\" | \"leaveOut\", onSameTag?: \"add\" (default) | \"ask\" | \"replace\" | \"leaveOut\"} adds the prefixes, classes and features of a feature file after the font's, as one undo step. A file's include statements are replaced by the files they name, which must lie inside the file's folder; text keeps its includes as written. A file in the form UFO features are written in splits back into its entries with their flags; any other file splits at the top level: each class definition is a class, each feature block a feature, and each run of other statements and comments between them a prefix named Prefix (a `# Prefix: name` comment names the prefix that follows it). A class or prefix whose name the font already has gets a numeric suffix (Upper2), and the imported code's references to a renamed class follow it, and a feature keeps its tag. Entries the font has word for word already, as they are or as `file.exportFeatures` writes them, for any master, are left out (`alreadyThere`); `mastersNotCompared` counts the masters that are not looked at when the font's code is very long. Features whose tag the font has with other code are listed in `sameTags`, with where the font has them (`file`: the included file that holds the block, or the first one the entry includes; an entry that is turned off does not count, and stays): `add` puts what the font does not have of them after the font's, so both apply; `replace` puts them in the place of the font's entries with that tag, and beside a block in shared code or an included file, which stays (what of it the file has too is not brought in); `leaveOut` leaves them out (`tagsLeftOut`); `ask` imports nothing when there are any. languagesystem statements the font has already are left out (`languageSystemsLeftOut`). Glyphs that the enabled code names and the font does not have are listed in `missingGlyphs` with the entries that name them, `missingCount` in all: `keep` imports the code as it is, which does not compile then; `ask` imports nothing when there are any; a run that asks gives only source, includes, both lists and `mastersNotCompared`; `leaveOut` takes the glyphs out of classes and leaves out the rules that need them, and the classes and entries nothing is left of (`leftOut`). Refused: text that is not feature code, unbalanced braces, an unclosed string, a missing or outside include, nesting deeper than 64 or includes deeper than 50, more than 16 MB of text, no feature code → {source, prefixes, classes, features (the names added), counts: {prefixes, classes, features}, renamed: [{kind, from, to}], sameTags: [{tag, entry: bool, sharedCode: bool, file?: path}], replaced: [tags], sharedTags (the tags that stand in the font twice now), tagsLeftOut, alreadyThere: {prefixes, classes, features (names; of one that is in `features` too, a part)}, mastersNotCompared?: number, languageSystemsLeftOut: [\"script language\"], missingGlyphs: [{glyph, entries: [{kind, name}]}], missingCount, leftOut?: {rules: number, classes: [names], entries: [names], warnings: [string]}, includes (files read), unresolvedIncludes}",
            has_doc,
            import_features
        ).files(const { &[FileParam::read("file")] }),
        cmd!(
            "file.exportFeatures",
            "Export Features…",
            ["File", "Export"],
            None,
            "{format?: \"fea\" (default) | \"fea-kern\", master?: id (default: the default master), path?: file, destination?: folder, fileName?: name without extension (with destination; default Family-Master, or Family-Master-kern for fea-kern), includes?: \"inline\" (default) | \"keep\" (fea only)} writes a feature file. fea: the font's enabled prefixes, classes and features assembled for the master as export compiles them (classes, then prefixes, then features; tokens expanded, the syntax extensions lowered), without running Update first. The text of included files stands in the place of the include statements, with the changes made to it here (`includes` lists the files); refused when one can't be read. `keep` leaves the statements as they are: `dependsOn` lists the files the written one needs. fea-kern: the master's kerning pairs (those of the master it follows, when linked) as a kern feature and, for vertical pairs, a vkrn feature: the groups the pairs use as classes (@MMK_L_ and @MMK_R_ for right and left groups, @MMK_T_ and @MMK_B_ for bottom and top groups), then a lookup per direction with glyph pairs first, then glyph–group and group–glyph pairs as enum rules, and group pairs last; right-to-left pairs also move the glyph, vertical pairs change the y advance. Values are rounded half up; pairs naming missing glyphs, empty groups or names feature code cannot spell are left out and counted in warnings. With path, or destination, the file is written atomically; with neither, the text is returned → {master, format, bytes, entries?, includes?, dependsOn?, pairs?, classes?, warnings, path?, text?}",
            has_doc,
            export_features
        ).own_text(const { &["text"] }).files(const { &[FileParam::write("path"), FileParam::write("destination")] }).writes_files(),
    ]
}

fn clip(text: &str) -> String {
    text.chars().take(60).collect()
}

/// The 1-based line of byte `offset` in `text`.
fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes().iter().take(offset).filter(|&&b| b == b'\n').count() + 1
}

// ── Scanning ──────────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tok {
    Word,
    Comment,
    Str,
    Sym(u8),
}

/// The tokens of feature code, one at a time: kind, start and end (byte offsets). Every
/// boundary is next to an ASCII byte, so each is a character boundary.
struct Lexer<'a> {
    text: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, pos: 0 }
    }

    fn byte(&self, at: usize) -> Option<u8> {
        self.text.as_bytes().get(at).copied()
    }

    fn next(&mut self) -> std::result::Result<Option<(Tok, usize, usize)>, String> {
        while self.byte(self.pos).is_some_and(|c| c.is_ascii_whitespace()) {
            self.pos += 1;
        }
        let start = self.pos;
        let Some(c) = self.byte(start) else { return Ok(None) };
        let kind = match c {
            b'#' => {
                while self.byte(self.pos).is_some_and(|c| c != b'\n' && c != b'\r') {
                    self.pos += 1;
                }
                Tok::Comment
            }
            b'"' => {
                self.pos += 1;
                while self.byte(self.pos).is_some_and(|c| c != b'"') {
                    self.pos += 1;
                }
                if self.byte(self.pos).is_none() {
                    return Err(format!("the string that starts on line {} is never closed", line_of(self.text, start)));
                }
                self.pos += 1;
                Tok::Str
            }
            c if SEPARATORS.contains(&c) => {
                self.pos += 1;
                Tok::Sym(c)
            }
            _ => {
                while self.byte(self.pos).is_some_and(|c| !c.is_ascii_whitespace() && !SEPARATORS.contains(&c)) {
                    self.pos += 1;
                }
                Tok::Word
            }
        };
        Ok(Some((kind, start, self.pos)))
    }

    /// The next token when it is `sym`, consumed; otherwise nothing is consumed.
    fn take_sym(&mut self, sym: u8) -> std::result::Result<Option<usize>, String> {
        let save = self.pos;
        match self.next()? {
            Some((Tok::Sym(s), _, end)) if s == sym => Ok(Some(end)),
            _ => {
                self.pos = save;
                Ok(None)
            }
        }
    }

    /// After `include`: the file name between the parentheses (start and end of the raw text)
    /// and where the statement ends (after its optional `;`). `None` when no `(` follows.
    fn include_path(&mut self, at: usize) -> std::result::Result<Option<(usize, usize, usize)>, String> {
        if self.take_sym(b'(')?.is_none() {
            return Ok(None);
        }
        let start = self.pos;
        while self.byte(self.pos).is_some_and(|c| c != b')') {
            self.pos += 1;
        }
        if self.byte(self.pos).is_none() {
            return Err(format!("the include on line {} has no closing parenthesis", line_of(self.text, at)));
        }
        let end = self.pos;
        self.pos += 1;
        let stmt_end = self.take_sym(b';')?.unwrap_or(self.pos);
        Ok(Some((start, end, stmt_end)))
    }
}

// ── Includes ──────────────────────────────────────────────────────────────────────────────────

/// The include paths a text names, as written (at most [`MAX_REPORTED`]).
fn include_paths(text: &str) -> std::result::Result<Vec<String>, String> {
    let mut lex = Lexer::new(text);
    let mut out = Vec::new();
    while let Some((tok, start, end)) = lex.next()? {
        if tok == Tok::Word
            && text.get(start..end) == Some("include")
            && let Some((a, b, _)) = lex.include_path(start)?
            && out.len() < MAX_REPORTED
        {
            out.push(text.get(a..b).unwrap_or_default().trim().to_string());
        }
    }
    Ok(out)
}

fn read_text(path: &std::path::Path, limit: usize) -> std::result::Result<String, String> {
    use std::io::Read;
    let shown = path.display();
    let bytes = match glyphcraft_format::output::held(path) {
        Some(bytes) => bytes,
        None => {
            let meta = std::fs::metadata(path).map_err(|e| format!("cannot open {shown}: {e}"))?;
            if !meta.is_file() {
                return Err(format!("cannot open {shown}: it is not a file"));
            }
            let mut bytes = Vec::new();
            let cap = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
            crate::file_access::open(path).and_then(|f| f.take(cap).read_to_end(&mut bytes)).map_err(|e| format!("cannot read {shown}: {e}"))?;
            bytes
        }
    };
    if bytes.len() > limit {
        return Err(format!("{shown} is larger than the {} MB a feature file may hold", MAX_TEXT_BYTES >> 20));
    }
    let text = String::from_utf8(bytes).map_err(|_| format!("{shown} is not UTF-8 text: a feature file is plain text"))?;
    Ok(text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text))
}

/// `path` with links resolved, as the file system resolves it; a file in the memory store is its
/// own absolute path.
fn canonical(path: &std::path::Path) -> std::io::Result<PathBuf> {
    if glyphcraft_format::output::held(path).is_some() {
        return glyphcraft_format::output::absolute(path);
    }
    std::fs::canonicalize(path)
}

/// Replaces include statements by the files they name.
struct Inliner {
    /// The folder names are looked up in first, canonical.
    root: PathBuf,
    /// Every included file must lie inside `root`. Otherwise it may lie beside it, as for the compiler, which refuses
    /// only names that begin at the top of the file system.
    inside: bool,
    /// Texts that stand for files on disk: those changed in the document and not written yet.
    texts: glyphcraft_fea::IncludeTexts,
    cache: HashMap<PathBuf, std::sync::Arc<str>>,
    /// What each file read is called: its path from `root`, and as it is written where it lies outside, so that no path of
    /// this computer is told.
    names: HashMap<PathBuf, String>,
    statements: usize,
    /// The names of the files read, in the order first read.
    files: Vec<String>,
}

impl Inliner {
    /// For the code of a font, which includes files as `from` has them. [`Inliner::find_root`] comes before the first.
    fn of(from: &Includes<'_>) -> Self {
        Self { inside: false, texts: from.texts.clone(), ..Self::beside(PathBuf::new()) }
    }

    /// For a file in the folder `root`, canonical, which includes only files in there.
    fn beside(root: PathBuf) -> Self {
        let (cache, names) = (HashMap::new(), HashMap::new());
        Self { root, inside: true, texts: Default::default(), cache, names, statements: 0, files: Vec::new() }
    }

    fn find_root(&mut self, dir: Option<&std::path::Path>) -> std::result::Result<(), String> {
        let dir = dir.ok_or("the files its feature code includes can't be read: save the font beside them first")?;
        self.root = canonical(dir).map_err(|e| format!("cannot open {}: {e}", dir.display()))?;
        Ok(())
    }

    fn push(out: &mut String, piece: &str) -> std::result::Result<(), String> {
        if out.len().saturating_add(piece.len()) > MAX_TEXT_BYTES {
            return Err(format!("the file with its includes holds more than the {} MB a feature file may hold", MAX_TEXT_BYTES >> 20));
        }
        out.push_str(piece);
        Ok(())
    }

    /// The canonical path of the file at `file`. One that has a text in `texts` may be gone from the disk.
    fn real(&self, file: &std::path::Path) -> Option<PathBuf> {
        if let Ok(path) = canonical(file) {
            return Some(path);
        }
        let gone = canonical(file.parent()?).ok()?.join(file.file_name()?);
        self.texts.get(&gone).is_some().then_some(gone)
    }

    /// The file `raw` names, from `dir` (the including file's folder): its canonical path and
    /// text.
    /// `line` gives the statement's line number, counted only for an error message.
    fn read(&mut self, raw: &str, dir: &std::path::Path, line: impl Fn() -> usize) -> std::result::Result<(PathBuf, std::sync::Arc<str>), String> {
        if raw.is_empty() {
            return Err(format!("the include on line {} names no file", line()));
        }
        if !self.inside && (raw.starts_with(['/', '\\']) || raw.as_bytes().get(1) == Some(&b':')) {
            return Err(format!("the included file `{}` (line {}) is not named from the folder of the font", clip(raw), line()));
        }
        // What the compiler may not read is not read here either: as there, it is as if it were not there, also in the
        // message, and one that may be read stands in for it.
        let check = crate::file_access::include_check();
        let mut found = None;
        for folder in [self.root.as_path(), dir] {
            let Some(path) = self.real(&crate::include_files::beside(folder, raw)) else { continue };
            if check.as_ref().is_some_and(|check| (check.0)(&path).is_err()) {
                continue;
            }
            if self.inside && !path.starts_with(&self.root) {
                return Err(format!("the included file `{}` lies outside the folder of the imported file", clip(raw)));
            }
            found = Some(path);
            break;
        }
        let Some(path) = found else {
            let why = if check.is_some() { "was not found, or may not be read" } else { "does not exist" };
            return Err(format!("the included file `{}` (line {}) {why}", clip(raw), line()));
        };
        if let Some(text) = self.cache.get(&path) {
            return Ok((path, text.clone()));
        }
        if self.cache.len() >= glyphcraft_fea::MAX_INCLUDE_FILES {
            return Err(format!("the file includes more than {} files", glyphcraft_fea::MAX_INCLUDE_FILES));
        }
        let text: std::sync::Arc<str> = match self.texts.get(&path) {
            Some(text) => text.strip_prefix('\u{feff}').map_or_else(|| text.clone(), Into::into),
            None => read_text(&path, MAX_TEXT_BYTES)?.into(),
        };
        self.cache.insert(path.clone(), text.clone());
        let shown = path.strip_prefix(&self.root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| raw.to_string());
        if self.files.len() < MAX_REPORTED {
            self.files.push(shown.clone());
        }
        self.names.insert(path.clone(), shown);
        Ok((path, text))
    }

    fn inline(&mut self, text: &str, dir: &std::path::Path, depth: usize, out: &mut String) -> std::result::Result<(), String> {
        let mut lex = Lexer::new(text);
        let mut copied = 0;
        while let Some((tok, start, end)) = lex.next()? {
            if tok != Tok::Word || text.get(start..end) != Some("include") {
                continue;
            }
            let Some((a, b, stmt_end)) = lex.include_path(start)? else { continue };
            let line = || line_of(text, start);
            let raw = text.get(a..b).unwrap_or_default().trim();
            if depth >= glyphcraft_fea::MAX_INCLUDE_DEPTH {
                return Err(format!(
                    "includes are nested more than {} deep (line {} includes `{}`): files may include each other",
                    glyphcraft_fea::MAX_INCLUDE_DEPTH,
                    line(),
                    clip(raw)
                ));
            }
            self.statements += 1;
            if self.statements > MAX_INCLUDE_STATEMENTS {
                return Err(format!("the file follows more than {MAX_INCLUDE_STATEMENTS} include statements"));
            }
            let (path, body) = self.read(raw, dir, line)?;
            Self::push(out, text.get(copied..start).unwrap_or_default())?;
            let sub_dir = path.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| self.root.clone());
            self.inline(&body, &sub_dir, depth + 1, out).map_err(|e| format!("in `{}`: {e}", clip(raw)))?;
            Self::push(out, "\n")?;
            copied = stmt_end;
        }
        Self::push(out, text.get(copied..).unwrap_or_default())
    }

    /// The file, of those read, whose own text has a block of the feature `tag`.
    fn file_of(&self, tag: &str) -> Option<String> {
        let path = self.cache.iter().filter(|(_, text)| !blocks_of(text, tag).is_empty()).map(|(path, _)| path).min()?;
        Some(self.shown(path))
    }

    /// What the file at `path`, which was read, is called.
    fn shown(&self, path: &std::path::Path) -> String {
        self.names.get(path).cloned().unwrap_or_default()
    }
}

/// Feature code with the files it includes put in the place of the statements that name them.
pub(super) struct Placed {
    pub features: Features,
    /// The entries that hold text of files: places in them are no places in the stored code.
    pub entries: HashSet<EntryRef>,
    inliner: Inliner,
}

impl Placed {
    /// The files read, in the order first read.
    pub fn files(&self) -> &[String] {
        &self.inliner.files
    }

    pub fn file_of(&self, tag: &str) -> Option<String> {
        self.inliner.file_of(tag)
    }

    /// The blocks of the feature `tag` as written in the shared code and its entries, one after
    /// another: what the compiler adds to them (set names, automatic kerning) is left out.
    pub fn code_of(&self, tag: &str) -> String {
        let prefixes = self.features.prefixes.iter().filter(|e| !e.disabled);
        // A feature entry is compiled as a block of its own name, after the shared code.
        let entries = self.features.features.iter().filter(|e| !e.disabled && e.name == tag);
        let entries = entries.map(|e| format!("feature {tag} {{\n{}\n}} {tag};", e.code.trim_end()));
        prefixes.flat_map(|e| blocks_of(&e.code, tag)).map(str::to_string).chain(entries).collect::<Vec<_>>().join("\n\n")
    }
}

impl Placed {
    /// The tags of the feature blocks that stand in enabled shared code, each with the file its block is in when it is in
    /// one.
    fn tags_in_shared_code(&self) -> BTreeMap<String, Option<String>> {
        let enabled = self.features.prefixes.iter().filter(|e| !e.disabled);
        let mut out: BTreeMap<String, Option<String>> = enabled.flat_map(|e| block_tags(&e.code)).map(|tag| (tag.to_string(), None)).collect();
        let mut files: Vec<_> = self.inliner.cache.iter().collect();
        files.sort_by_key(|(path, _)| *path);
        for (path, text) in files {
            for tag in block_tags(text) {
                if let Some(file @ None) = out.get_mut(tag) {
                    *file = Some(self.inliner.shown(path));
                }
            }
        }
        out
    }
}

/// `features` with the files that its entries include, read as `from` has them. An entry that is turned off stays as it is.
pub(super) fn with_files(features: &Features, from: &Includes<'_>) -> std::result::Result<Placed, String> {
    let mut inliner = Inliner::of(from);
    let mut placed = features.clone();
    let mut entries = HashSet::new();
    let mut total = 0usize;
    for (kind, group) in [(EntryKind::Prefix, &mut placed.prefixes), (EntryKind::Feature, &mut placed.features)] {
        for (index, entry) in group.iter_mut().enumerate().filter(|(_, e)| !e.disabled && e.code.contains("include")) {
            if include_paths(&entry.code)?.is_empty() {
                continue;
            }
            if entries.is_empty() {
                inliner.find_root(from.dir)?;
            }
            let (mut out, root) = (String::new(), inliner.root.clone());
            inliner.inline(&entry.code, &root, 0, &mut out)?;
            total = total.saturating_add(out.len());
            if total > MAX_TEXT_BYTES {
                return Err(format!("the feature code with its included files holds more than {} MB", MAX_TEXT_BYTES >> 20));
            }
            entry.code = out;
            entries.insert(EntryRef { kind, index });
        }
    }
    Ok(Placed { features: placed, entries, inliner })
}

/// The `feature tag { … } tag;` blocks at the top level of `text`; those before a statement that can't be read when there
/// is one.
fn blocks_of<'t>(text: &'t str, tag: &str) -> Vec<&'t str> {
    feature_blocks(text).into_iter().filter(|(of, _)| *of == tag).map(|(_, block)| block).collect()
}

/// The tags of the feature blocks at the top level of `text` ([`blocks_of`]).
fn block_tags(text: &str) -> impl Iterator<Item = &str> {
    feature_blocks(text).into_iter().map(|(tag, _)| tag)
}

/// The feature blocks at the top level of `text`, each with its tag ([`blocks_of`]).
fn feature_blocks(text: &str) -> Vec<(&str, &str)> {
    feature_ranges(text).into_iter().map(|(tag, range)| (tag, text.get(range).unwrap_or_default())).collect()
}

/// The tag of each feature block at the top level of `text`, and where the block stands.
fn feature_ranges(text: &str) -> Vec<(&str, std::ops::Range<usize>)> {
    let mut lex = Lexer::new(text);
    let mut out = Vec::new();
    while let Ok(Some((tok, start, end))) = lex.next() {
        if matches!(tok, Tok::Comment | Tok::Sym(_)) {
            continue;
        }
        let Ok(stmt_end) = statement_end(&mut lex, tok, start, end) else { break };
        let stmt = text.get(start..stmt_end).unwrap_or_default();
        let head = stmt.split_once('{').map(|(head, _)| head).unwrap_or_default();
        let mut words = head.split_whitespace();
        if words.next() == Some("feature")
            && let Some(tag) = words.next()
        {
            out.push((tag, start..stmt_end));
        }
    }
    out
}

// ── Splitting ─────────────────────────────────────────────────────────────────────────────────

/// Where the statement that starts with the token at `start..end` ends: after its `;` at depth
/// 0, after an include's file name, after an anonymous block's closing `} tag;`, or at the end
/// of the text.
fn statement_end(lex: &mut Lexer, tok: Tok, start: usize, end: usize) -> std::result::Result<usize, String> {
    let text = lex.text;
    let word = if tok == Tok::Word { text.get(start..end) } else { None };
    if word == Some("include")
        && let Some((_, _, stmt_end)) = lex.include_path(start)?
    {
        return Ok(stmt_end);
    }
    if matches!(word, Some("anon" | "anonymous")) {
        return anon_end(lex, start);
    }
    let mut depth = 0usize;
    let mut last = end;
    let mut current = Some((tok, start, end));
    while let Some((tok, at, to)) = current {
        last = to;
        match tok {
            Tok::Sym(b'{') => {
                depth += 1;
                if depth > ufo_features::MAX_DEPTH {
                    return Err(format!("blocks are nested more than {} deep on line {}", ufo_features::MAX_DEPTH, line_of(text, at)));
                }
            }
            Tok::Sym(b'}') => {
                depth = depth.checked_sub(1).ok_or_else(|| format!("the `}}` on line {} closes no block", line_of(text, at)))?;
            }
            Tok::Sym(b';') if depth == 0 => return Ok(to),
            Tok::Word if text.get(at..to) == Some("include") => {
                if let Some((_, _, stmt_end)) = lex.include_path(at)? {
                    last = stmt_end;
                }
            }
            _ => {}
        }
        current = lex.next()?;
    }
    if depth > 0 {
        return Err(format!("the block that starts on line {} is never closed", line_of(text, start)));
    }
    Ok(last)
}

/// The end of an anonymous block: its content is not feature code, so it runs to the first
/// `}` followed by its tag and `;`.
fn anon_end(lex: &mut Lexer, start: usize) -> std::result::Result<usize, String> {
    let text = lex.text;
    let never = || format!("the anonymous block that starts on line {} is never closed", line_of(text, start));
    let tag = match lex.next()? {
        Some((Tok::Word, a, b)) => text.get(a..b).unwrap_or_default(),
        _ => return Err(never()),
    };
    let Some(open) = lex.take_sym(b'{')? else { return Err(never()) };
    let body = text.get(open..).unwrap_or_default();
    for (i, _) in body.match_indices('}') {
        let rest = body.get(i + 1..).unwrap_or_default().trim_start();
        if let Some(after) = rest.strip_prefix(tag)
            && after.trim_start().starts_with(';')
        {
            let end = text.len() - after.trim_start().len() + 1;
            lex.pos = end;
            return Ok(end);
        }
    }
    Err(never())
}

/// A block's code as an entry stores it: blank lines at the start and whitespace at the end
/// taken off, and the first line's indentation kept only when it stands on a line of its own.
fn block_code(body: &str) -> String {
    let body = body.trim_end();
    let first = body.find(|c: char| !c.is_whitespace()).unwrap_or(body.len());
    let start = match body.get(..first).and_then(|lead| lead.rfind('\n')) {
        Some(i) => i + 1,
        None => first,
    };
    body.get(start..).unwrap_or_default().to_string()
}

/// A class definition as an entry: `@Name = [ … ];` (its code is the list) or `@Name = @Other;`.
fn as_class(stmt: &str) -> Option<Snippet> {
    let (name, value) = stmt.strip_prefix('@')?.split_once('=')?;
    let name = name.trim();
    let bad = |s: &str| s.is_empty() || s.contains(|c: char| c.is_whitespace() || "#[]{};=\"@".contains(c));
    if bad(name) {
        return None;
    }
    let value = value.trim().strip_suffix(';')?.trim_end();
    let code = match value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
        Some(inner) if !inner.contains(['[', ']']) => inner.trim(),
        Some(_) => return None,
        None if value.strip_prefix('@').is_some_and(|v| !bad(v)) => value,
        None => return None,
    };
    Some(Snippet { name: name.to_string(), code: code.to_string(), ..Default::default() })
}

fn is_tag(tag: &str) -> bool {
    (1..=4).contains(&tag.len()) && tag.bytes().all(|b| b.is_ascii_graphic() && !SEPARATORS.contains(&b) && b != b'@' && b != b'\\')
}

/// A `feature tag { … } tag;` block as an entry. A block with `useExtension`, a closing tag
/// that differs, or anything else in its head is not one. One that is turned off, as the UFO writer writes it, stays
/// turned off: read as code it would be a feature of nothing but comments, and would replace one that works.
fn as_feature(stmt: &str) -> Option<Snippet> {
    if stmt.contains("# disabled") {
        let mut written = ufo_features::read(&format!("{}\n", stmt.replace("\r\n", "\n")));
        if let Some(feature) = written.features.pop().filter(|feature| feature.disabled && is_tag(&feature.name)) {
            return Some(feature);
        }
    }
    let open = stmt.find('{')?;
    let close = stmt.rfind('}')?;
    if close < open {
        return None;
    }
    let head: Vec<&str> = stmt.get(..open)?.split_whitespace().collect();
    let ["feature", tag] = head.as_slice() else { return None };
    let tail = stmt.get(close + 1..)?.trim().strip_suffix(';')?.trim_end();
    if tail != *tag || !is_tag(tag) {
        return None;
    }
    Some(Snippet { name: tag.to_string(), code: block_code(stmt.get(open + 1..close)?), ..Default::default() })
}

/// The entries of a feature text split at the top level (see the module doc).
fn split(text: &str) -> std::result::Result<Features, String> {
    let mut out = Features::default();
    // The prefix being collected: its name (from a `# Prefix:` comment) and the text it spans.
    let mut run: Option<(Option<String>, usize, usize)> = None;
    let flush = |out: &mut Features, run: &mut Option<(Option<String>, usize, usize)>| {
        if let Some((name, s, e)) = run.take() {
            let code = block_code(text.get(s..e).unwrap_or_default());
            if name.is_some() || !code.is_empty() {
                out.prefixes.push(Snippet { name: name.unwrap_or_else(|| PREFIX_NAME.to_string()), code, ..Default::default() });
            }
        }
    };
    let extend = |run: &mut Option<(Option<String>, usize, usize)>, start: usize, end: usize| match run {
        Some(r) => r.2 = end,
        None => *run = Some((None, start, end)),
    };
    let mut lex = Lexer::new(text);
    while let Some((tok, start, end)) = lex.next()? {
        if out.prefixes.len() + out.classes.len() + out.features.len() > MAX_ENTRIES {
            return Err(format!("the file holds more than {MAX_ENTRIES} prefixes, classes and features"));
        }
        match tok {
            Tok::Comment => {
                let name = text.get(start..end).and_then(|c| c.strip_prefix("# Prefix:")).map(str::trim).filter(|n| !n.is_empty());
                match name {
                    Some(name) => {
                        flush(&mut out, &mut run);
                        run = Some((Some(name.to_string()), end, end));
                    }
                    None => extend(&mut run, start, end),
                }
            }
            // A lone `;` belongs to the statement before it.
            Tok::Sym(b';') => extend(&mut run, start, end),
            Tok::Sym(b'}') => return Err(format!("the `}}` on line {} closes no block", line_of(text, start))),
            _ => {
                let stmt_end = statement_end(&mut lex, tok, start, end)?;
                let stmt = text.get(start..stmt_end).unwrap_or_default();
                if let Some(class) = as_class(stmt) {
                    flush(&mut out, &mut run);
                    out.classes.push(class);
                } else if let Some(feature) = as_feature(stmt) {
                    flush(&mut out, &mut run);
                    out.features.push(feature);
                } else {
                    extend(&mut run, start, stmt_end);
                }
            }
        }
    }
    flush(&mut out, &mut run);
    Ok(out)
}

/// The entries of a feature file: the UFO writer's form read back exactly, else the top-level
/// split.
pub(super) fn entries_of(text: &str) -> std::result::Result<Features, String> {
    let written = ufo_features::read(text);
    if !written.is_empty() && !ufo_features::is_kept_text(&written) {
        let mut f = written;
        for p in &mut f.prefixes {
            if p.name == ufo_features::ANONYMOUS {
                p.name = PREFIX_NAME.to_string();
            }
        }
        return Ok(f);
    }
    split(text)
}

/// Why `text` is not feature code; `None` when it is, or when there is nothing to tell by. Half of its statements at
/// least have to begin as feature code does, so a slip of the pen does not count against a file.
pub(super) fn other_text(text: &str) -> Option<String> {
    let begins = |word: &str| word.starts_with(['@', '$']) || STATEMENT_KEYWORDS.contains(&word) || MORE_KEYWORDS.contains(&word);
    let mut lex = Lexer::new(text);
    let (mut code, mut other) = (0_usize, 0_usize);
    let mut first = None;
    while let Ok(Some((tok, start, end))) = lex.next() {
        match tok {
            Tok::Comment | Tok::Sym(b';') => continue,
            // The end of a block that has no beginning says nothing about the rest.
            Tok::Sym(b'}') => break,
            _ => {}
        }
        let word = text.get(start..end).unwrap_or_default();
        if tok == Tok::Word && begins(word) {
            code += 1;
        } else {
            other += 1;
            first.get_or_insert((start, word));
        }
        if statement_end(&mut lex, tok, start, end).is_err() {
            break;
        }
    }
    let (start, word) = first.filter(|_| other > code)?;
    Some(format!("this is not feature code: line {} begins with `{}`", line_of(text, start), clip(word)))
}

// ── Glyphs the font lacks ─────────────────────────────────────────────────────────────────────

/// A glyph that feature code names and the font does not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingGlyph {
    pub name: String,
    /// The entries that name it: `prefix`, `class` or `feature`, and the entry's name.
    pub entries: Vec<(&'static str, String)>,
}

/// The glyphs the enabled entries of `new` name and the font of `s` does not have, in the order the code names them.
fn missing_glyphs(s: &Session, new: &Features) -> Result<std::result::Result<Vec<MissingGlyph>, String>> {
    let data = s.glyph_data()?;
    let font = Font { features: std::sync::Arc::new(new.clone()), ..s.font()?.clone() };
    let found = match undefined_glyphs(&font, &data) {
        Ok(found) => found,
        Err(why) => return Ok(Err(why)),
    };
    let mut out: Vec<MissingGlyph> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for one in found {
        let place = *at.entry(one.name.clone()).or_insert(out.len());
        if place == out.len() {
            out.push(MissingGlyph { name: one.name, entries: Vec::new() });
        }
        let entry = (one.kind, one.entry);
        if let Some(missing) = out.get_mut(place).filter(|missing| !missing.entries.contains(&entry)) {
            missing.entries.push(entry);
        }
    }
    Ok(Ok(out))
}

/// What `file.importFeatures` has to ask before it runs.
pub struct ImportQuestions {
    /// The glyphs the code names and the font does not have.
    pub missing: Vec<MissingGlyph>,
    pub same: Vec<SameTag>,
    /// The masters whose form of the font's code was too much to compare: what an export wrote for one of them may be among `same`.
    pub masters_skipped: usize,
}

/// What a run of `file.importFeatures` with the parameters `v` meets in the font. `onMissingGlyphs` or `onSameTag` in them
/// answers its question; without it the question is asked.
pub fn import_questions(s: &Session, v: &Value) -> Result<ImportQuestions> {
    let p = Params::new("file.importFeatures", v)?;
    let (on_missing, on_same) = (on_missing_glyphs(&p, "ask")?, on_same_tag(&p, OnSameTag::Ask)?);
    let (text, ..) = import_text(&p)?;
    let met = meet(s, entries_of(&text).map_err(|e| p.bad(e))?, on_same)?;
    let missing = if on_missing == "ask" { met.missing.map_err(|why| p.bad(why))? } else { Vec::new() };
    Ok(ImportQuestions { missing, same: if on_same == OnSameTag::Ask { met.same } else { Vec::new() }, masters_skipped: met.masters_skipped })
}

/// What was left out of an import because the font lacks the glyphs.
#[derive(Default)]
struct LeftOut {
    rules: usize,
    classes: Vec<String>,
    entries: Vec<String>,
    warnings: Vec<String>,
}

/// Takes the glyphs `missing` out of the enabled entries of `new`, and the rules, classes and entries that are nothing
/// without them.
fn leave_glyphs_out(s: &Session, new: &mut Features, missing: &[MissingGlyph]) -> Result<LeftOut> {
    let mut out = LeftOut::default();
    let mut missing: HashSet<String> = missing.iter().map(|m| m.name.clone()).collect();
    let mut known: HashSet<String> = s.font()?.glyphs.iter().map(|g| g.name.to_string()).collect();
    for _ in 0..MAX_READINGS {
        if missing.is_empty() {
            return Ok(out);
        }
        known.extend(missing.iter().cloned());
        let mut pruner = Pruner::new(&known, &missing);
        new.classes.retain_mut(|class| {
            let kept = if class.disabled { Some(class.code.clone()) } else { pruner.class_entry(&class.name, &class.code) };
            let stays = kept.is_some();
            class.code = kept.unwrap_or_default();
            stays
        });
        for list in [&mut new.prefixes, &mut new.features] {
            list.retain_mut(|entry| {
                let code = if entry.disabled { entry.code.clone() } else { pruner.code(&entry.code) };
                let emptied = code != entry.code && tokenize(&code).is_empty();
                if emptied {
                    report(&mut out.entries, &entry.name);
                }
                entry.code = code;
                !emptied
            });
        }
        out.rules += pruner.rules_removed;
        pruner.classes_removed.iter().for_each(|name| report(&mut out.classes, name));
        pruner.warnings.iter().for_each(|warning| report(&mut out.warnings, warning));
        let left: HashSet<String> = match missing_glyphs(s, new)? {
            Ok(left) => left.into_iter().map(|m| m.name).collect(),
            Err(_) => return Ok(out),
        };
        if left == missing {
            break;
        }
        missing = left;
    }
    if !missing.is_empty() {
        report(
            &mut out.warnings,
            &format!(
                "the code still names {} {glyphs} the font does not have",
                missing.len(),
                glyphs = glyphcraft_model::noun(missing.len(), "glyph", "glyphs")
            ),
        );
    }
    Ok(out)
}

// ── Language systems ──────────────────────────────────────────────────────────────────────────

/// The `languagesystem` statements of `code` outside blocks: the script and the language, and where each stands.
fn language_systems(code: &str) -> Vec<(String, std::ops::Range<usize>)> {
    let mut lex = Lexer::new(code);
    let (mut out, mut depth) = (Vec::new(), 0_usize);
    while let Ok(Some((tok, start, end))) = lex.next() {
        match tok {
            Tok::Sym(b'{') => depth += 1,
            Tok::Sym(b'}') => depth = depth.saturating_sub(1),
            Tok::Word if depth == 0 && code.get(start..end) == Some("languagesystem") => {
                let after = lex.pos;
                let mut word = || match lex.next() {
                    Ok(Some((Tok::Word, a, b))) => code.get(a..b),
                    _ => None,
                };
                let (script, language) = (word(), word());
                match (script, language, lex.take_sym(b';')) {
                    (Some(script), Some(language), Ok(Some(end))) => out.push((format!("{script} {language}"), start..end)),
                    _ => lex.pos = after,
                }
            }
            _ => {}
        }
    }
    out
}

/// The language systems that code added after the enabled prefixes `have` must not state: those they state, and
/// `DFLT dflt` where they state any, since it has to be the first of all.
fn languages_of(have: &[Snippet]) -> HashSet<String> {
    let stated = have.iter().filter(|p| !p.disabled).flat_map(|p| language_systems(&p.code));
    let mut out: HashSet<String> = stated.map(|(system, _)| system).collect();
    if !out.is_empty() {
        out.insert("DFLT dflt".to_string());
    }
    out
}

/// `code` without its `languagesystem` statements for `systems`, and those it had; `None` when it has none of them.
fn without_languages(code: &str, systems: &HashSet<String>) -> Option<(String, Vec<String>)> {
    if systems.is_empty() {
        return None;
    }
    let (mut out, mut at, mut taken) = (String::with_capacity(code.len()), 0, Vec::new());
    for (system, range) in language_systems(code).into_iter().filter(|(system, _)| systems.contains(system)) {
        out.push_str(code.get(at..range.start).unwrap_or_default());
        at = range.end;
        // Its line goes too when nothing else stands on it.
        if out.is_empty() || out.ends_with('\n') {
            at += code.get(at..).map_or(0, |rest| usize::from(rest.starts_with('\n')));
        }
        taken.push(system);
    }
    if taken.is_empty() {
        return None;
    }
    out.push_str(code.get(at..).unwrap_or_default());
    Some((out, taken))
}

/// Takes the `languagesystem` statements out of `new` that can't stand after the prefixes `have` ([`languages_of`]). A prefix
/// of nothing else goes with them.
fn leave_languages_out(have: &[Snippet], new: &mut Vec<Snippet>, left_out: &mut Vec<String>) {
    let have = languages_of(have);
    new.retain_mut(|prefix| {
        let Some((code, taken)) = without_languages(&prefix.code, &have).filter(|_| !prefix.disabled) else { return true };
        taken.iter().for_each(|system| report(left_out, system));
        prefix.code = code;
        !plain_code(&prefix.code).is_empty()
    });
}

// ── What the font has already ─────────────────────────────────────────────────────────────────

/// What of a file the font has word for word: the names of the entries.
#[derive(Default)]
struct Known {
    prefixes: Vec<String>,
    classes: Vec<String>,
    features: Vec<String>,
    languages: Vec<String>,
}

/// `code` without the way it is laid out: its tokens, comments included. Code the scanner cannot read stands for itself.
fn plain_code(code: &str) -> String {
    let mut lex = Lexer::new(code);
    let mut out = String::with_capacity(code.len());
    loop {
        match lex.next() {
            Ok(Some((_, start, end))) => {
                out.push_str(code.get(start..end).unwrap_or_default().trim_end());
                out.push('\n');
            }
            Ok(None) => return out,
            Err(_) => return code.to_string(),
        }
    }
}

/// The classes `code` refers to, without the `@`.
fn class_names(code: &str) -> Vec<&str> {
    let mut lex = Lexer::new(code);
    let mut out = Vec::new();
    while let Ok(Some((tok, start, end))) = lex.next() {
        if tok == Tok::Word
            && let Some(name) = code.get(start..end).and_then(|word| word.strip_prefix('@'))
        {
            out.push(name);
        }
    }
    out
}

/// The classes of `list` by name, each as whether it is turned off and its code; `None` for a name that stands in it twice.
fn classes_by_name(list: &[Snippet]) -> HashMap<&str, Option<(bool, String)>> {
    let mut found = HashMap::new();
    for class in list {
        found.entry(class.name.as_str()).and_modify(|one| *one = None).or_insert_with(|| Some((class.disabled, plain_code(&class.code))));
    }
    found
}

/// One piece of a feature: an entry, or a block in enabled shared code.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Part {
    block: bool,
    disabled: bool,
    code: String,
    /// The names of a stylistic set that stand beside the code and not in it, each with its language.
    names: Vec<(String, String)>,
}

impl Part {
    fn of_entry(entry: &Snippet) -> Self {
        let names = entry.labels.iter().map(|label| (label.language.clone(), label.value.clone())).collect();
        Self { block: false, disabled: entry.disabled, code: plain_code(&entry.code), names }
    }

    fn of_block(block: &str) -> Self {
        Self { block: true, disabled: false, code: plain_code(block), names: Vec::new() }
    }
}

/// The features of `f` by tag: the parts of each, its entries and after them its blocks.
fn features_by_tag(f: &Features) -> HashMap<&str, Vec<Part>> {
    let mut out: HashMap<&str, Vec<Part>> = HashMap::new();
    for entry in &f.features {
        out.entry(&entry.name).or_default().push(Part::of_entry(entry));
    }
    for (tag, block) in f.prefixes.iter().filter(|entry| !entry.disabled).flat_map(|entry| feature_blocks(&entry.code)) {
        out.entry(tag).or_default().push(Part::of_block(block));
    }
    // Where the ones that are turned off stand makes no difference.
    out.values_mut().for_each(|parts| parts.sort_by_key(|part| part.disabled));
    out
}

/// What the shared code `entry` says without its feature blocks, which belong to their features. One that is turned off has none.
fn shared_code(entry: &Snippet) -> String {
    let mut rest = entry.clone();
    if !rest.disabled {
        cut(&mut rest, false, |_, _| true);
    }
    rest.code
}

/// Takes the feature blocks for which `goes` holds, given the tag and the block, out of the shared code `entry`, and with `rest`
/// everything that is no feature block. False when something was taken and nothing is left.
fn cut(entry: &mut Snippet, rest: bool, goes: impl Fn(&str, &str) -> bool) -> bool {
    let (mut out, mut at, mut taken) = (String::with_capacity(entry.code.len()), 0, rest);
    for (tag, range) in feature_ranges(&entry.code) {
        let block = entry.code.get(range.clone()).unwrap_or_default();
        if !rest {
            out.push_str(entry.code.get(at..range.start).unwrap_or_default());
        }
        if goes(tag, block) {
            taken = true;
        } else {
            out.push_str(block);
            out.push_str(if rest { "\n" } else { "" });
        }
        at = range.end;
    }
    if !taken {
        return true;
    }
    if !rest {
        out.push_str(entry.code.get(at..).unwrap_or_default());
    }
    entry.code = out;
    // An `anon` block and comments are something too.
    !plain_code(&entry.code).is_empty()
}

/// What of a file no form of the font had yet ([`each_form`]).
struct Sought {
    /// `None` for a name that the file defines twice: it is never found.
    classes: HashMap<String, Option<(bool, String)>>,
    /// Shared code ([`Sought::said`]), and whether it is turned off.
    prefixes: HashSet<(bool, String)>,
    /// The language systems of the font ([`languages_of`]).
    languages: HashSet<String>,
    /// Features as a whole, and the single parts of them.
    features: HashMap<String, Vec<Part>>,
    parts: HashSet<(String, Part)>,
    /// The names of the font's classes, whatever is in them.
    font_classes: HashSet<String>,
}

impl Sought {
    /// What is sought of the file `new` in a font with the shared code `have`.
    fn new(new: &Features, have: &[Snippet]) -> Self {
        let languages = languages_of(have);
        let features: HashMap<String, Vec<Part>> = features_by_tag(new).into_iter().map(|(tag, parts)| (tag.to_string(), parts)).collect();
        Self {
            classes: classes_by_name(&new.classes).into_iter().map(|(name, class)| (name.to_string(), class)).collect(),
            prefixes: new.prefixes.iter().map(|p| (p.disabled, Self::said(p, &languages))).collect(),
            languages,
            parts: features.iter().flat_map(|(tag, parts)| parts.iter().map(|part| (tag.clone(), part.clone()))).collect(),
            features,
            font_classes: HashSet::new(),
        }
    }

    /// What `entry` says as shared code ([`shared_code`]), without the language systems `languages`: those the font has are left
    /// out of a file one by one, so what stood beside them stands alone in the font after an import.
    fn said(entry: &Snippet, languages: &HashSet<String>) -> String {
        let code = shared_code(entry);
        let rest = if entry.disabled { None } else { without_languages(&code, languages) };
        plain_code(&rest.map_or(code, |(rest, _)| rest))
    }

    /// Strikes off what `form` has: classes of the same name and list, shared code that says the same, under any name, and
    /// features, as a whole where all their parts are the same in both, and part by part. An export writes the shared code of a
    /// font as one run, so that counts as well. Gives whether anything is left to look for.
    fn look(&mut self, form: &Features) -> bool {
        for (name, class) in classes_by_name(&form.classes) {
            if class.is_some() && self.classes.get(name) == Some(&class) {
                self.classes.remove(name);
            }
            self.font_classes.insert(name.to_string());
        }
        let mut run = String::new();
        for prefix in &form.prefixes {
            let code = Self::said(prefix, &self.languages);
            if !prefix.disabled && prefix.name != MORX_PREFIX {
                run.push_str(&code);
            }
            self.prefixes.remove(&(prefix.disabled, code));
        }
        if !run.is_empty() {
            self.prefixes.remove(&(false, run));
        }
        for (tag, parts) in features_by_tag(form) {
            if self.features.get(tag) == Some(&parts) {
                self.features.remove(tag);
            }
            for part in parts {
                self.parts.remove(&(tag.to_string(), part));
            }
        }
        // A prefix that is one feature block says nothing beside it, and neither do language systems the font has.
        let shared = self.prefixes.iter().any(|(_, code)| !code.is_empty());
        shared || !(self.classes.is_empty() && self.features.is_empty())
    }

    /// The names of the classes that `new` and the font both have, but not with the same glyphs: another list than in any form
    /// of the font, or a list with such a class in it.
    fn other_classes(&self, new: &[Snippet]) -> HashSet<String> {
        let mut other: HashSet<String> = HashSet::new();
        let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
        for class in new.iter().filter(|class| self.font_classes.contains(&class.name)) {
            if self.classes.contains_key(&class.name) {
                other.insert(class.name.clone());
            } else {
                class_names(&class.code).into_iter().for_each(|used| users.entry(used).or_default().push(&class.name));
            }
        }
        let mut todo: Vec<String> = other.iter().cloned().collect();
        while let Some(name) = todo.pop() {
            for user in users.remove(name.as_str()).into_iter().flatten() {
                if other.insert(user.to_string()) {
                    todo.push(user.to_string());
                }
            }
        }
        other
    }

    /// Takes out of `new` what was found: classes, shared code, and features the font has with all their parts. Code that refers to
    /// a class the font has with other glyphs ([`Sought::other_classes`]) is not the same.
    fn leave_known_out(&self, new: &mut Features) -> Known {
        let mut known = Known::default();
        let other = self.other_classes(&new.classes);
        let own = |code: &str| class_names(code).into_iter().any(|name| other.contains(name));

        new.classes.retain(|class| {
            let stays = other.contains(&class.name) || !self.font_classes.contains(&class.name);
            if !stays {
                report(&mut known.classes, &class.name);
            }
            stays
        });

        let mut found: HashSet<String> =
            features_by_tag(new).into_keys().filter(|tag| !self.features.contains_key(*tag)).map(str::to_string).collect();
        new.features.iter().filter(|entry| own(&entry.code)).for_each(|entry| {
            found.remove(&entry.name);
        });
        for (tag, block) in new.prefixes.iter().filter(|p| !p.disabled).flat_map(|p| feature_blocks(&p.code)) {
            if own(block) {
                found.remove(tag);
            }
        }
        let blocks = new.prefixes.iter().filter(|p| !p.disabled).flat_map(|p| block_tags(&p.code));
        let mut seen = HashSet::new();
        for tag in new.features.iter().map(|entry| entry.name.as_str()).chain(blocks) {
            if found.contains(tag) && seen.insert(tag) {
                report(&mut known.features, tag);
            }
        }
        new.features.retain(|entry| !found.contains(&entry.name));

        new.prefixes.retain_mut(|prefix| {
            let rest = shared_code(prefix);
            let said = Self::said(prefix, &self.languages);
            let only_languages = said.is_empty() && !rest.trim().is_empty();
            let rest_known = !own(&rest) && (only_languages || !self.prefixes.contains(&(prefix.disabled, said)));
            if rest_known && !rest.trim().is_empty() {
                report(&mut known.prefixes, &prefix.name);
                language_systems(&rest).iter().for_each(|(system, _)| report(&mut known.languages, system));
            }
            if prefix.disabled { !rest_known } else { cut(prefix, rest_known, |tag, _| found.contains(tag)) }
        });
        known
    }

    /// Takes the single parts that were found out of the features of `new`: beside those of the font they would stand in it twice.
    /// Comes after [`Sought::leave_known_out`]. Gives the tags of what it took out that is turned on.
    fn leave_parts_out(&self, new: &mut Features, known: &mut Known) -> Vec<String> {
        let other = self.other_classes(&new.classes);
        let own = |code: &str| class_names(code).into_iter().any(|name| other.contains(name));
        let there = |tag: &str, code: &str, part: Part| !own(code) && !self.parts.contains(&(tag.to_string(), part));
        let (mut off, mut on): (Vec<String>, Vec<String>) = Default::default();
        new.features.retain(|entry| {
            let stays = !there(&entry.name, &entry.code, Part::of_entry(entry));
            if !stays {
                let tags = if entry.disabled { &mut off } else { &mut on };
                tags.push(entry.name.clone());
            }
            stays
        });
        new.prefixes.retain_mut(|prefix| {
            if prefix.disabled {
                return true;
            }
            let found = feature_blocks(&prefix.code).into_iter().filter(|(tag, block)| there(tag, block, Part::of_block(block)));
            on.extend(found.map(|(tag, _)| tag.to_string()));
            cut(prefix, false, |tag, block| there(tag, block, Part::of_block(block)))
        });
        for tag in on.iter().chain(&off) {
            if !known.features.contains(tag) {
                report(&mut known.features, tag);
            }
        }
        on
    }
}

/// Shows feature code as text in the forms that a file with it can have, and counts the work.
struct Forms<F> {
    /// Gives whether to go on.
    look: F,
    /// One for all texts, so that every file is read once. `None` when the folder of the font can't be read.
    inliner: Option<Inliner>,
    seen: HashSet<u64>,
    work: usize,
}

impl<F: FnMut(&Features) -> bool> Forms<F> {
    /// Shows `text` as it is and with the files it includes, unless it was shown before.
    fn show(&mut self, text: &str) -> bool {
        use std::hash::{Hash, Hasher};
        self.work = self.work.saturating_add(text.len());
        let mut hasher = std::hash::DefaultHasher::new();
        text.hash(&mut hasher);
        if !self.seen.insert(hasher.finish()) {
            return true;
        }
        if entries_of(text).is_ok_and(|form| !(self.look)(&form)) {
            return false;
        }
        self.placed(text).and_then(|text| entries_of(&text).ok()).is_none_or(|form| (self.look)(&form))
    }

    /// `text` with the files it includes; `None` when it includes none, or one that can't be read.
    fn placed(&mut self, text: &str) -> Option<String> {
        if include_paths(text).ok()?.is_empty() {
            return None;
        }
        let inliner = self.inliner.as_mut()?;
        inliner.statements = 0;
        let (mut out, root) = (String::new(), inliner.root.clone());
        let read = inliner.inline(text, &root, 0, &mut out);
        let files: usize = inliner.cache.values().map(|text| text.len()).sum();
        let work = out.len().saturating_add(files).saturating_add(inliner.statements.saturating_mul(STATEMENT_WORK));
        self.work = self.work.saturating_add(work);
        read.ok().map(|()| out)
    }
}

/// Shows `look` the code `all`, that of the font of `s` or some of it, in every form a file can hold it, one at a time, until it
/// gives false: as it is and without the entries that are turned off; as a UFO holds it; and as `file.exportFeatures` writes it for
/// each master. Forms that are text come with and without the text of the files they include. No master stands for another:
/// tokens, conditions and variable values are written for the one the file is of. Gives the number of masters left out because
/// the forms before them took more than `limit` of work.
fn each_form(s: &Session, all: &Features, limit: usize, mut look: impl FnMut(&Features) -> bool) -> Result<usize> {
    let doc = s.doc()?;
    if all.is_empty() {
        return Ok(0);
    }
    let mut on = all.clone();
    for list in [&mut on.prefixes, &mut on.classes, &mut on.features] {
        list.retain(|entry| !entry.disabled);
    }
    if !look(all) || !look(&on) {
        return Ok(0);
    }
    let mut forms = Forms { look, inliner: inliner_of(doc).ok(), seen: HashSet::new(), work: 0 };
    if !forms.show(&ufo_features::write(all)) || !forms.show(&ufo_features::write(&on)) {
        return Ok(0);
    }
    let data = s.glyph_data()?;
    // The glyph names are read for every master, and a predicate token tests every glyph.
    let glyphs = doc.font.glyphs.len();
    let entries = on.prefixes.iter().chain(&on.classes).chain(&on.features);
    let each = entries.fold(glyphs.saturating_mul(GLYPH_WORK), |sum, entry| {
        let tests = entry.code.matches("$[").count().saturating_mul(glyphs);
        sum.saturating_add(entry.code.len()).saturating_add(tests)
    });
    let masters = &doc.font.masters;
    for (done, master) in masters.iter().enumerate() {
        if forms.work > limit {
            return Ok(masters.len().saturating_sub(done));
        }
        forms.work = forms.work.saturating_add(each);
        let Ok(text) = assembled(&doc.font, &on, &data, &master.id) else { continue };
        if !forms.show(&text) {
            return Ok(0);
        }
    }
    Ok(0)
}

/// The tags of the enabled features of `new`, each once: those of its entries, and after them those of blocks that stay in
/// shared code ([`split`]).
fn tags_of(new: &Features) -> Vec<String> {
    let entries = new.features.iter().filter(|entry| !entry.disabled).map(|entry| entry.name.as_str());
    let blocks = new.prefixes.iter().filter(|entry| !entry.disabled).flat_map(|entry| block_tags(&entry.code));
    let mut seen = HashSet::new();
    entries.chain(blocks).filter(|tag| seen.insert(*tag)).map(str::to_string).collect()
}

/// A feature of a file whose tag the font has already, with other code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SameTag {
    pub tag: String,
    /// The font has an entry with the tag that is turned on.
    pub entry: bool,
    /// A block with the tag stands in the font's shared code, or in a file it includes.
    pub shared_code: bool,
    /// That file, or else the first one the entry includes.
    pub file: Option<String>,
}

impl SameTag {
    fn json(&self) -> Value {
        let mut out = json!({"tag": self.tag, "entry": self.entry, "sharedCode": self.shared_code});
        if let Some((out, file)) = out.as_object_mut().zip(self.file.as_ref()) {
            out.insert("file".into(), json!(file));
        }
        out
    }
}

/// The features of `new` whose tags the font of `s` has ([`tags_of`]). An entry that is turned off does nothing, so the font
/// does not have it. Included files that can't be read hold none.
fn same_tags(s: &Session, new: &Features) -> Result<Vec<SameTag>> {
    let doc = s.doc()?;
    let have = &doc.font.features;
    let mut entries: HashMap<&str, Option<String>> = HashMap::new();
    for entry in have.features.iter().filter(|entry| !entry.disabled) {
        let file = entries.entry(&entry.name).or_default();
        if file.is_none() && entry.code.contains("include") {
            *file = include_paths(&entry.code).ok().and_then(|files| files.into_iter().next());
        }
    }
    let dir = doc.path.as_deref().and_then(super::shared::source_feature_dir);
    let from = Includes { dir: dir.as_deref(), texts: doc.changed_includes() };
    let shared = match with_files(have, &from) {
        Ok(placed) => placed.tags_in_shared_code(),
        Err(_) => {
            let enabled = have.prefixes.iter().filter(|p| !p.disabled);
            enabled.flat_map(|p| block_tags(&p.code)).map(|tag| (tag.to_string(), None)).collect()
        }
    };
    let found = tags_of(new).into_iter().map(|tag| {
        let (entry, place) = (entries.get(tag.as_str()), shared.get(&tag));
        let file = place.cloned().unwrap_or_else(|| entry.cloned().flatten());
        SameTag { entry: entry.is_some(), shared_code: place.is_some(), file, tag }
    });
    Ok(found.filter(|same| same.entry || same.shared_code).collect())
}

/// What an import does with the features of [`same_tags`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum OnSameTag {
    Add,
    Ask,
    Replace,
    LeaveOut,
}

/// The value of `onSameTag`, or `default` without one.
fn on_same_tag(p: &Params, default: OnSameTag) -> Result<OnSameTag> {
    Ok(match p.opt_str("onSameTag")? {
        None => default,
        Some("add") => OnSameTag::Add,
        Some("ask") => OnSameTag::Ask,
        Some("replace") => OnSameTag::Replace,
        Some("leaveOut") => OnSameTag::LeaveOut,
        Some(other) => return Err(p.bad(format!("`onSameTag` must be add, ask, replace or leaveOut, got `{}`", clip(other)))),
    })
}

/// The value of `onMissingGlyphs`, or `default` without one.
fn on_missing_glyphs<'p>(p: &'p Params, default: &'p str) -> Result<&'p str> {
    let how = p.opt_str("onMissingGlyphs")?.unwrap_or(default);
    if !["keep", "ask", "leaveOut"].contains(&how) {
        return Err(p.bad(format!("`onMissingGlyphs` must be keep, ask or leaveOut, got `{}`", clip(how))));
    }
    Ok(how)
}

/// The code of a file as it meets the font.
struct Met {
    /// What is left of it to import.
    new: Features,
    known: Known,
    /// The masters whose form of the font's code was not compared ([`each_form`]).
    masters_skipped: usize,
    same: Vec<SameTag>,
    /// The tags of features of the file that the font has in shared code, which can't be replaced: they stay out, and their tags
    /// count among those the file brings.
    shared_there: Vec<String>,
    /// The features that stay out because the font has them.
    left_out: Vec<String>,
    /// The glyphs `new` names and the font lacks, or why the code can't be read.
    missing: std::result::Result<Vec<MissingGlyph>, String>,
}

/// Takes out of `new` what the font of `s` has, and with [`OnSameTag::LeaveOut`] the features it has with other code.
fn meet(s: &Session, mut new: Features, on_same: OnSameTag) -> Result<Met> {
    let have = &s.font()?.features;
    let mut sought = Sought::new(&new, &have.prefixes);
    let masters_skipped = each_form(s, have, MAX_FORM_WORK, |form| sought.look(form))?;
    let mut known = sought.leave_known_out(&mut new);
    let same = same_tags(s, &new)?;
    let mut left_out = Vec::new();
    if on_same == OnSameTag::LeaveOut && !same.is_empty() {
        let tags: HashSet<&str> = same.iter().map(|one| one.tag.as_str()).collect();
        new.features.retain(|entry| !tags.contains(entry.name.as_str()));
        new.prefixes.retain_mut(|entry| entry.disabled || cut(entry, false, |tag, _| tags.contains(tag)));
        same.iter().for_each(|one| report(&mut left_out, &one.tag));
    }
    let mut shared_there = Vec::new();
    if on_same == OnSameTag::Replace {
        // Shared code and what is turned off can't be replaced: that of the file comes in only where the font has other.
        let mut stays = (**have).clone();
        stays.features.retain(|entry| entry.disabled);
        let mut sought = Sought::new(&new, &have.prefixes);
        each_form(s, &stays, MAX_FORM_WORK, |form| sought.look(form))?;
        shared_there = sought.leave_parts_out(&mut new, &mut known);
    } else if on_same != OnSameTag::Ask || same.is_empty() {
        sought.leave_parts_out(&mut new, &mut known);
    }
    let missing = missing_glyphs(s, &new)?;
    Ok(Met { new, known, masters_skipped, same, shared_there, left_out, missing })
}

/// Puts the entries of `list` from `had` on, which an import added, in the place of the first entry before them with the same
/// tag that is turned on, and takes the others with that tag out. The tags `blocks` are those of the file whose code stands in
/// shared code: their entries go too. What is turned off stays, and says nothing of a tag. Gives the tags; the entries of other
/// tags stay at the end.
fn put_in_place(list: &mut Vec<Snippet>, had: usize, blocks: &[String]) -> Vec<String> {
    let added = list.split_off(had.min(list.len()));
    let mut left: HashSet<String> = list.iter().filter(|entry| !entry.disabled).map(|entry| entry.name.clone()).collect();
    let coming = added.iter().filter(|entry| !entry.disabled).map(|entry| &entry.name).chain(blocks);
    let order: Vec<String> = coming.filter(|tag| left.remove(*tag)).cloned().collect();
    let replaced: HashSet<&String> = order.iter().collect();
    let (instead, new): (Vec<Snippet>, Vec<Snippet>) = added.into_iter().partition(|entry| replaced.contains(&entry.name));
    let mut by_tag: HashMap<String, Vec<Snippet>> = HashMap::new();
    for entry in instead {
        by_tag.entry(entry.name.clone()).or_default().push(entry);
    }
    let mut out = Vec::with_capacity(list.len() + new.len());
    for entry in list.drain(..) {
        if entry.disabled || !replaced.contains(&entry.name) {
            out.push(entry);
        } else if let Some(entries) = by_tag.remove(&entry.name) {
            out.extend(entries);
        }
    }
    out.extend(new);
    *list = out;
    order
}

// ── Adding the entries ────────────────────────────────────────────────────────────────────────

/// `name`, or `name` with the first numeric suffix from 2 that `taken` does not hold. `next` remembers for each name the
/// suffix to try next (names are only ever added to `taken`), so a file that repeats one name takes one try per entry.
fn unique(name: &str, taken: &HashSet<String>, next: &mut HashMap<String, usize>) -> String {
    if !taken.contains(name) {
        return name.to_string();
    }
    let n = next.entry(name.to_string()).or_insert(2);
    loop {
        let candidate = format!("{name}{n}");
        *n = n.saturating_add(1);
        if !taken.contains(&candidate) {
            return candidate;
        }
    }
}

/// `code` with each class reference `@old` that `renames` holds written as `@new`. Comments
/// and strings are left alone; code the scanner cannot read comes back unchanged.
fn rename_classes(code: &str, renames: &HashMap<String, String>) -> String {
    if renames.is_empty() {
        return code.to_string();
    }
    let mut lex = Lexer::new(code);
    let mut out = String::with_capacity(code.len());
    let mut copied = 0;
    loop {
        match lex.next() {
            Ok(Some((Tok::Word, start, end))) => {
                let Some(new) = code.get(start..end).and_then(|w| w.strip_prefix('@')).and_then(|n| renames.get(n)) else { continue };
                out.push_str(code.get(copied..start).unwrap_or_default());
                out.push('@');
                out.push_str(new);
                copied = end;
            }
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(_) => return code.to_string(),
        }
    }
    out.push_str(code.get(copied..).unwrap_or_default());
    out
}

/// What one import added.
#[derive(Default)]
pub(super) struct Added {
    pub(super) prefixes: Vec<String>,
    pub(super) classes: Vec<String>,
    pub(super) features: Vec<String>,
    pub(super) counts: [usize; 3],
    pub(super) renamed: Vec<Value>,
    pub(super) shared_tags: Vec<String>,
    /// The language systems the font had already.
    pub(super) languages: Vec<String>,
}

fn report(list: &mut Vec<String>, name: &str) {
    if list.len() < MAX_REPORTED {
        list.push(name.to_string());
    }
}

/// Adds `new` after the entries of `into` (see the module doc).
pub(super) fn add_entries(into: &mut Features, mut new: Features) -> Added {
    let mut added = Added::default();
    leave_languages_out(&into.prefixes, &mut new.prefixes, &mut added.languages);
    let mut class_names: HashSet<String> = into.classes.iter().map(|c| c.name.clone()).collect();
    let font_classes = class_names.clone();
    let mut renames: HashMap<String, String> = HashMap::new();
    let mut next = HashMap::new();
    for c in &mut new.classes {
        let name = unique(&c.name, &class_names, &mut next);
        if name != c.name {
            if added.renamed.len() < MAX_REPORTED {
                added.renamed.push(json!({"kind": "class", "from": c.name, "to": name}));
            }
            // References follow a class the font already had a class of the same name for; a
            // name the file itself repeats keeps its references as written.
            if font_classes.contains(&c.name) {
                renames.entry(c.name.clone()).or_insert_with(|| name.clone());
            }
            c.name = name;
        }
        class_names.insert(c.name.clone());
    }
    let mut prefix_names: HashSet<String> = into.prefixes.iter().map(|p| p.name.clone()).collect();
    let mut next = HashMap::new();
    for p in &mut new.prefixes {
        let name = unique(&p.name, &prefix_names, &mut next);
        if name != p.name {
            if added.renamed.len() < MAX_REPORTED {
                added.renamed.push(json!({"kind": "prefix", "from": p.name, "to": name}));
            }
            p.name = name;
        }
        prefix_names.insert(p.name.clone());
    }
    let tags: HashSet<&str> = into.features.iter().map(|f| f.name.as_str()).collect();
    let mut shared = HashSet::new();
    for f in &new.features {
        if tags.contains(f.name.as_str()) && shared.insert(f.name.clone()) {
            report(&mut added.shared_tags, &f.name);
        }
    }
    for s in new.prefixes.iter_mut().chain(&mut new.classes).chain(&mut new.features) {
        s.code = rename_classes(&s.code, &renames);
    }
    for p in &new.prefixes {
        report(&mut added.prefixes, &p.name);
    }
    for c in &new.classes {
        report(&mut added.classes, &c.name);
    }
    for f in &new.features {
        report(&mut added.features, &f.name);
    }
    added.counts = [new.prefixes.len(), new.classes.len(), new.features.len()];
    into.prefixes.extend(new.prefixes);
    into.classes.extend(new.classes);
    into.features.extend(new.features);
    added
}

// ── file.importFeatures ───────────────────────────────────────────────────────────────────────

/// The text to import: a file's, with its includes inlined, or `text` as given; the files read
/// and the includes left as written.
fn import_text(p: &Params) -> Result<(String, &'static str, Vec<String>, Vec<String>)> {
    match (p.opt_str("file")?, p.opt_str("text")?) {
        (Some(file), None) => {
            if file.trim().is_empty() {
                return Err(p.bad("`file` is empty: choose a feature file"));
            }
            let (text, files) = read_file(p, file)?;
            Ok((text, "file", files, Vec::new()))
        }
        (None, Some(text)) => {
            if text.len() > MAX_TEXT_BYTES {
                return Err(p.bad(format!("`text` is {} bytes long; at most {MAX_TEXT_BYTES} are allowed", text.len())));
            }
            let text = text.strip_prefix('\u{feff}').unwrap_or(text);
            if let Some(why) = other_text(text) {
                return Err(p.bad(why));
            }
            let unresolved = include_paths(text).map_err(|e| p.bad(e))?;
            Ok((text.to_string(), "text", Vec::new(), unresolved))
        }
        (None, None) => Err(p.bad("give `file` or `text`")),
        _ => Err(p.bad("give `file` or `text`, not both")),
    }
}

fn read_file(p: &Params, file: &str) -> Result<(String, Vec<String>)> {
    let path = std::path::Path::new(file);
    let text = read_text(path, MAX_TEXT_BYTES).map_err(|e| p.bad(e))?;
    if let Some(why) = other_text(&text) {
        return Err(p.bad(why));
    }
    let canonical = canonical(path).map_err(|e| p.bad(format!("cannot open {}: {e}", path.display())))?;
    let root = canonical.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let mut inliner = Inliner::beside(root.clone());
    let mut out = String::new();
    inliner.inline(&text, &root, 0, &mut out).map_err(|e| p.bad(e))?;
    Ok((out, inliner.files))
}

/// Says in `reply` how many masters the file was not compared with, when there are any.
fn tell_skipped(reply: &mut Value, masters: usize) {
    if let Some(out) = reply.as_object_mut().filter(|_| masters > 0) {
        out.insert("mastersNotCompared".into(), json!(masters));
    }
}

fn import_features(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.importFeatures", v)?;
    s.font()?;
    let (text, source, files, unresolved) = import_text(&p)?;
    let (on_missing, on_same) = (on_missing_glyphs(&p, "keep")?, on_same_tag(&p, OnSameTag::Add)?);
    let new = entries_of(&text).map_err(|e| p.bad(e))?;
    if new.is_empty() {
        return Err(p.bad("the file holds no feature code"));
    }
    let Met { mut new, known, masters_skipped, same, shared_there, left_out: tags_left_out, missing } = meet(s, new, on_same)?;
    let same_listed: Vec<Value> = same.iter().take(MAX_REPORTED).map(SameTag::json).collect();
    let missing = match missing {
        Ok(missing) => missing,
        Err(_) if on_missing == "keep" => Vec::new(),
        Err(why) => return Err(p.bad(why)),
    };
    let listed: Vec<Value> = missing
        .iter()
        .take(MAX_REPORTED)
        .map(|m| {
            let entries: Vec<Value> = m.entries.iter().take(MAX_REPORTED).map(|(kind, name)| json!({"kind": kind, "name": name})).collect();
            json!({"glyph": m.name, "entries": entries})
        })
        .collect();
    if (on_missing == "ask" && !missing.is_empty()) || (on_same == OnSameTag::Ask && !same.is_empty()) {
        let mut reply = json!({
            "source": source,
            "includes": files,
            "missingGlyphs": listed,
            "missingCount": missing.len(),
            "sameTags": same_listed,
        });
        tell_skipped(&mut reply, masters_skipped);
        return Ok(reply);
    }
    let had_code = !new.is_empty();
    let left_out = if on_missing == "leaveOut" { Some(leave_glyphs_out(s, &mut new, &missing)?) } else { None };
    if had_code && new.is_empty() {
        return Err(p.bad("nothing is left to import: every rule needs glyphs the font does not have"));
    }
    if let Some(big) = new.prefixes.iter().chain(&new.classes).chain(&new.features).find(|e| e.code.len() > MAX_ENTRY_BYTES) {
        return Err(p.bad(format!("`{}` holds more than the {} MB of code one entry may hold", clip(&big.name), MAX_ENTRY_BYTES >> 20)));
    }
    let count = new.prefixes.len() + new.classes.len() + new.features.len();
    let coming: HashSet<String> = tags_of(&new).into_iter().collect();
    let shared = new.prefixes.iter().filter(|entry| !entry.disabled).flat_map(|entry| block_tags(&entry.code));
    let blocks: Vec<String> = shared.map(str::to_string).chain(shared_there).collect();
    let (mut added, replaced) = s.edit("Import Features", |font| {
        let features = std::sync::Arc::make_mut(&mut font.features);
        let have = features.prefixes.len() + features.classes.len() + features.features.len();
        if have.saturating_add(count) > MAX_ENTRIES {
            return Err(p.bad(format!("the font would hold more than {MAX_ENTRIES} prefixes, classes and features")));
        }
        let had = features.features.len();
        let added = add_entries(features, new);
        let replaced = if on_same == OnSameTag::Replace { put_in_place(&mut features.features, had, &blocks) } else { Vec::new() };
        Ok((added, replaced))
    })?;
    let twice = same.iter().filter(|one| coming.contains(&one.tag) && (one.shared_code || on_same != OnSameTag::Replace));
    added.shared_tags = twice.take(MAX_REPORTED).map(|one| one.tag.clone()).collect();
    let languages: Vec<String> = known.languages.into_iter().chain(added.languages).take(MAX_REPORTED).collect();
    let [prefixes, classes, features] = added.counts;
    let mut reply = json!({
        "source": source,
        "prefixes": added.prefixes,
        "classes": added.classes,
        "features": added.features,
        "counts": {"prefixes": prefixes, "classes": classes, "features": features},
        "renamed": added.renamed,
        "sameTags": same_listed,
        "replaced": replaced.iter().take(MAX_REPORTED).collect::<Vec<_>>(),
        "sharedTags": added.shared_tags,
        "tagsLeftOut": tags_left_out,
        "alreadyThere": {"prefixes": known.prefixes, "classes": known.classes, "features": known.features},
        "languageSystemsLeftOut": languages,
        "missingGlyphs": listed,
        "missingCount": missing.len(),
        "includes": files,
        "unresolvedIncludes": unresolved,
    });
    tell_skipped(&mut reply, masters_skipped);
    if let Some((out, left)) = reply.as_object_mut().zip(left_out) {
        let left = json!({"rules": left.rules, "classes": left.classes, "entries": left.entries, "warnings": left.warnings});
        out.insert("leftOut".into(), left);
    }
    Ok(reply)
}

// ── file.exportFeatures ───────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Fea,
    FeaKern,
}

impl Format {
    fn name(self) -> &'static str {
        match self {
            Format::Fea => "fea",
            Format::FeaKern => "fea-kern",
        }
    }
}

/// Feature-file keywords a glyph name must be escaped with `\` to stand for itself.
const KEYWORDS: &[&str] = &[
    "anchor",
    "anchorDef",
    "anon",
    "anonymous",
    "by",
    "contour",
    "cursive",
    "device",
    "enum",
    "enumerate",
    "exclude_dflt",
    "excludeDFLT",
    "feature",
    "from",
    "ignore",
    "IgnoreBaseGlyphs",
    "IgnoreLigatures",
    "IgnoreMarks",
    "include",
    "include_dflt",
    "includeDFLT",
    "language",
    "languagesystem",
    "lookup",
    "lookupflag",
    "mark",
    "MarkAttachmentType",
    "markClass",
    "nameid",
    "NULL",
    "parameters",
    "pos",
    "position",
    "required",
    "reversesub",
    "RightToLeft",
    "rsub",
    "script",
    "sub",
    "substitute",
    "subtable",
    "table",
    "useExtension",
    "UseMarkFilteringSet",
    "valueRecordDef",
];

/// A glyph name as feature code spells it, or `None` for a name it cannot spell.
fn fea_glyph(name: &str) -> Option<String> {
    let ok = |c: char| c.is_ascii_alphanumeric() || "._-*+:^|~".contains(c);
    if name.is_empty() || !name.chars().all(ok) || name.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
        return None;
    }
    Some(if KEYWORDS.contains(&name) { format!("\\{name}") } else { name.to_string() })
}

/// One side of a rule as written: a glyph, or a class with its definition.
enum RuleSide {
    Glyph(String),
    Class(String),
}

/// How many pairs are left out of the kern feature, by reason.
#[derive(Default)]
struct LeftOutPairs {
    missing: usize,
    unspellable: usize,
    empty_groups: usize,
    values: usize,
}

/// The master's kerning as a `kern` feature, and a `vkrn` feature for its vertical pairs: the text,
/// the rules and the classes written, and the warnings.
fn kern_feature_text(font: &Font, master: &str) -> (String, usize, usize, Vec<String>) {
    let source = metrics_source(font, master).map_or_else(|| master.to_string(), |m| m.id.clone());
    let members: HashMap<GroupSide, HashMap<&str, Vec<&str>>> =
        GroupSide::ALL.into_iter().map(|side| (side, group_list(font, side).into_iter().collect())).collect();
    let mut classes: Vec<String> = Vec::new();
    let mut defined: HashSet<String> = HashSet::new();
    let mut left_out = LeftOutPairs::default();
    let (mut horizontal, mut vertical): (Vec<String>, Vec<String>) = Default::default();
    let mut rules = 0usize;
    for direction in Direction::ALL {
        // In lookup order: where two rules cover one pair of glyphs, the first one written applies.
        let mut tiers: [Vec<String>; 4] = Default::default();
        for pair in pairs::stored_pairs(font, direction, &source) {
            let value = round_half_up(pair.value);
            if !(-32768.0..=32767.0).contains(&value) {
                left_out.values += 1;
                continue;
            }
            // Within the i16 range just checked.
            let value = value as i32;
            let mut side = |s: Side, position: Position| -> Option<RuleSide> {
                match s {
                    Side::Glyph(name) => {
                        if font.glyph(&name).is_none() {
                            left_out.missing += 1;
                            return None;
                        }
                        let Some(spelled) = fea_glyph(&name) else {
                            left_out.unspellable += 1;
                            return None;
                        };
                        Some(RuleSide::Glyph(spelled))
                    }
                    Side::Group(group) => {
                        let group_side = facing(direction, position);
                        let glyphs: Vec<String> = members
                            .get(&group_side)
                            .and_then(|m| m.get(group.as_str()))
                            .map(|g| g.iter().filter_map(|n| fea_glyph(n)).collect())
                            .unwrap_or_default();
                        if glyphs.is_empty() {
                            left_out.empty_groups += 1;
                            return None;
                        }
                        if group.is_empty() || !group.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
                            left_out.unspellable += 1;
                            return None;
                        }
                        let class = format!("@{}", fea_kern::class_name(group_side, &group));
                        if defined.insert(class.clone()) {
                            classes.push(format!("{class} = [{}];", glyphs.join(" ")));
                        }
                        Some(RuleSide::Class(class))
                    }
                }
            };
            let Some(left) = side(pair.left(), Position::First) else { continue };
            let Some(right) = side(pair.right(), Position::Second) else { continue };
            let record = match direction {
                Direction::Ltr => value.to_string(),
                Direction::Rtl => format!("<{value} 0 {value} 0>"),
                Direction::Vertical => format!("<0 0 0 {value}>"),
            };
            let (tier, text) = match (&left, &right) {
                (RuleSide::Glyph(l), RuleSide::Glyph(r)) => (0, format!("pos {l} {r} {record};")),
                (RuleSide::Glyph(l), RuleSide::Class(r)) => (1, format!("enum pos {l} {r} {record};")),
                (RuleSide::Class(l), RuleSide::Glyph(r)) => (2, format!("enum pos {l} {r} {record};")),
                (RuleSide::Class(l), RuleSide::Class(r)) => (3, format!("pos {l} {r} {record};")),
            };
            if let Some(t) = tiers.get_mut(tier) {
                t.push(text);
                rules += 1;
            }
        }
        if tiers.iter().all(Vec::is_empty) {
            continue;
        }
        let (name, lookups) = match direction {
            Direction::Ltr => ("kern_ltr", &mut horizontal),
            Direction::Rtl => ("kern_rtl", &mut horizontal),
            Direction::Vertical => ("kern_vertical", &mut vertical),
        };
        let body: Vec<String> = tiers.concat().into_iter().map(|r| format!("    {r}")).collect();
        lookups.push(format!("lookup {name} {{\n{}\n}} {name};", body.join("\n")));
    }
    let mut warnings = Vec::new();
    if left_out.missing > 0 {
        warnings.push(format!(
            "{n} kerning {pairs}",
            n = left_out.missing,
            pairs = glyphcraft_model::noun(
                left_out.missing,
                "pair was left out: it names a glyph the font does not have",
                "pairs were left out: they name glyphs the font does not have"
            )
        ));
    }
    if left_out.empty_groups > 0 {
        warnings.push(format!(
            "{n} kerning {pairs}",
            n = left_out.empty_groups,
            pairs = glyphcraft_model::noun(
                left_out.empty_groups,
                "pair was left out: it names a kerning group without members",
                "pairs were left out: they name kerning groups without members"
            )
        ));
    }
    if left_out.unspellable > 0 {
        warnings.push(format!(
            "{n} kerning {pairs}",
            n = left_out.unspellable,
            pairs = glyphcraft_model::noun(
                left_out.unspellable,
                "pair was left out: it names a glyph or group that feature code cannot spell",
                "pairs were left out: they name glyphs or groups that feature code cannot spell"
            )
        ));
    }
    if left_out.values > 0 {
        warnings.push(format!(
            "{n} kerning {pairs}",
            n = left_out.values,
            pairs = glyphcraft_model::noun(
                left_out.values,
                "pair was left out: its value is outside -32768 to 32767",
                "pairs were left out: they have values outside -32768 to 32767"
            )
        ));
    }
    if horizontal.is_empty() && vertical.is_empty() {
        return (String::new(), 0, 0, warnings);
    }
    let mut text = String::new();
    if !classes.is_empty() {
        text.push_str(&classes.join("\n"));
        text.push_str("\n\n");
    }
    let features: Vec<String> = [("kern", horizontal), ("vkrn", vertical)]
        .into_iter()
        .filter(|(_, lookups)| !lookups.is_empty())
        .map(|(tag, lookups)| format!("feature {tag} {{\n{}\n}} {tag};\n", lookups.join("\n\n")))
        .collect();
    text.push_str(&features.join("\n"));
    (text, rules, classes.len(), warnings)
}

fn export_features(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.exportFeatures", v)?;
    let format = match p.opt_str("format")? {
        None | Some("fea") => Format::Fea,
        Some("fea-kern") => Format::FeaKern,
        Some(other) => return Err(p.bad(format!("`format` must be fea or fea-kern, got `{}`", clip(other)))),
    };
    let inline = match p.opt_str("includes")? {
        None | Some("inline") => true,
        Some("keep") => false,
        Some(other) => return Err(p.bad(format!("`includes` must be inline or keep, got `{}`", clip(other)))),
    };
    let data = s.glyph_data()?;
    let font = s.font()?;
    let master = super::shared::master(&p, font)?;
    let mut out = json!({"master": master, "format": format.name()});
    let text = match format {
        Format::Fea => {
            let entries = [&font.features.prefixes, &font.features.classes, &font.features.features]
                .iter()
                .map(|list| list.iter().filter(|e| !e.disabled).count())
                .sum::<usize>();
            // The compiler reads included files as they are, so their text goes in after the tokens and the extensions of the
            // syntax are expanded.
            let mut text = assembled(font, &font.features, &data, &master).map_err(|e| p.bad(e))?;
            let (mut files, mut needs, mut warnings) = (Vec::new(), Vec::new(), Vec::new());
            match include_paths(&text) {
                // Code with a mistake in it is written all the same.
                Err(why) if text.contains("include") => warnings.push(format!("the include statements stay as they are: {why}")),
                Err(_) => {}
                Ok(named) if named.is_empty() => {}
                Ok(_) if inline => {
                    let or = "the file can also be written with its include statements (`includes: \"keep\"`)";
                    (text, files) = inlined(s.doc()?, &text).map_err(|e| p.bad(format!("{e}; {or}")))?;
                }
                Ok(named) => {
                    let mut seen = HashSet::new();
                    needs = named.into_iter().filter(|name| seen.insert(name.clone())).collect();
                }
            }
            if let Some(first) = needs.first() {
                warnings.push(match needs.len() {
                    1 => format!("the file includes {}, which has to go along with it", clip(first)),
                    n => format!("the file includes {n} files that have to go along with it, {} first", clip(first)),
                });
            }
            if let Some(o) = out.as_object_mut() {
                o.insert("entries".into(), json!(entries));
                o.insert("includes".into(), json!(files));
                o.insert("dependsOn".into(), json!(needs));
                o.insert("warnings".into(), json!(warnings));
            }
            text
        }
        Format::FeaKern => {
            let (text, rules, classes, warnings) = kern_feature_text(font, &master);
            if text.is_empty() {
                let why = warnings.first().map(|w| format!(" ({w})")).unwrap_or_default();
                return Err(p.bad(format!("the master has no kerning pairs to write{why}")));
            }
            if let Some(o) = out.as_object_mut() {
                o.insert("pairs".into(), json!(rules));
                o.insert("classes".into(), json!(classes));
                o.insert("warnings".into(), json!(warnings));
            }
            text
        }
    };
    let Some(o) = out.as_object_mut() else { return Ok(out) };
    o.insert("bytes".into(), json!(text.len()));
    match output_path(&p, font, &master, format)? {
        None => {
            o.insert("text".into(), json!(text));
        }
        Some(path) => {
            write_text(&path, &text)?;
            o.insert("path".into(), json!(path.to_string_lossy()));
        }
    }
    Ok(out)
}

/// The feature code `code` of `font` for `master` as the compiler gets it, with the statements that include files.
fn assembled(font: &Font, code: &Features, data: &GlyphData, master: &str) -> std::result::Result<String, String> {
    let values = glyphcraft_compile::token_values(font, data, master).map_err(|e| e.to_string())?;
    let assembly = assemble(font, code, &Target::Master(master.to_string()), &values).map_err(|e| e.to_string())?;
    Ok(assembly.expanded_text())
}

/// What reads the files that feature code of `doc` includes, as the compiler reads them.
fn inliner_of(doc: &crate::DocState) -> std::result::Result<Inliner, String> {
    let dir = doc.path.as_deref().and_then(super::shared::source_feature_dir);
    if doc.path.is_some() && dir.is_none() {
        return Err("the files its feature code includes can't be read: the folder of the font may not be read here".into());
    }
    let mut inliner = Inliner::of(&Includes { dir: dir.as_deref(), texts: doc.changed_includes() });
    inliner.find_root(dir.as_deref())?;
    Ok(inliner)
}

/// `text`, feature code of `doc`, with the files it includes in the place of the statements that name them, and those files.
fn inlined(doc: &crate::DocState, text: &str) -> std::result::Result<(String, Vec<String>), String> {
    let mut inliner = inliner_of(doc)?;
    let (mut out, root) = (String::new(), inliner.root.clone());
    inliner.inline(text, &root, 0, &mut out)?;
    Ok((out, inliner.files))
}

/// Whether the feature code that `file.exportFeatures` writes for the font of `s` includes files.
pub fn includes_files(s: &Session) -> bool {
    let Ok(font) = s.font() else { return false };
    let mut entries = font.features.prefixes.iter().chain(&font.features.features).filter(|entry| !entry.disabled);
    entries.any(|entry| entry.code.contains("include") && include_paths(&entry.code).is_ok_and(|names| !names.is_empty()))
}

/// Where the export goes: `path`, or `destination` joined with `fileName` and `.fea`; `None`
/// returns the text.
fn output_path(p: &Params, font: &Font, master: &str, format: Format) -> Result<Option<PathBuf>> {
    let name = p.opt_str("fileName")?;
    match (p.opt_str("path")?, p.opt_str("destination")?) {
        (Some(_), Some(_)) => Err(p.bad("give `path` or `destination`, not both")),
        (Some(path), None) => {
            if name.is_some() {
                return Err(p.bad("`fileName` goes with `destination`; `path` names the file itself"));
            }
            if path.trim().is_empty() {
                return Err(p.bad("`path` is empty"));
            }
            Ok(Some(PathBuf::from(path)))
        }
        (None, Some(dir)) => {
            let name = match name.map(str::trim).filter(|n| !n.is_empty()) {
                Some(n) => {
                    if n.len() > MAX_FILE_NAME || n.chars().any(|c| c.is_control() || matches!(c, '/' | '\\')) || n == "." || n == ".." {
                        return Err(p.bad(format!("`fileName` must be a file name of at most {MAX_FILE_NAME} bytes without / or \\")));
                    }
                    n.to_string()
                }
                None => default_file_name(font, master, format),
            };
            Ok(Some(PathBuf::from(dir).join(format!("{name}.fea"))))
        }
        (None, None) => {
            if name.is_some() {
                return Err(p.bad("`fileName` goes with `destination`"));
            }
            Ok(None)
        }
    }
}

/// `Family-Master` (`Family-Master-kern` for the kerning), with characters file systems refuse
/// replaced by `-`.
fn default_file_name(font: &Font, master: &str, format: Format) -> String {
    let style = font.masters.iter().find(|m| m.id == master).map(|m| m.name.trim()).unwrap_or_default();
    let joined = [font.family_name.trim(), style].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("-");
    let clean: String = joined
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c })
        .take(MAX_FILE_NAME / 4)
        .collect();
    let base = if clean.trim().is_empty() || clean.starts_with('.') { "Features".to_string() } else { clean };
    match format {
        Format::Fea => base,
        Format::FeaKern => format!("{base}-kern"),
    }
}

fn write_text(path: &std::path::Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        glyphcraft_format::output::create_dir_all(dir).map_err(|e| EngineError::Io(format!("cannot create {}: {e}", dir.display())))?;
    }
    glyphcraft_format::write_atomic(path, text.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_split_keeps_unrecognised_statements_in_prefixes() {
        let text = "languagesystem DFLT dflt;\n\n@Upper = [A B\n  C];\n@Alias = @Upper;\n@Bad = [a] [b];\n\nlookup L1 {\n  sub a by b;\n} L1;\n\nfeature liga { sub f i by f_i; } liga;\nfeature calt useExtension {\n  sub a by b;\n} calt;\n# Prefix: Tail\nanon TEST {\n } } x ;\n} TEST;\nfeature ss01 {\n  featureNames { name \"Alt\"; };\n  sub a by a.ss01;\n} ss01;\n";
        let f = split(text).unwrap();
        let names = |l: &[Snippet]| l.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&f.classes), ["Upper", "Alias"]);
        assert_eq!(f.classes[0].code, "A B\n  C");
        assert_eq!(f.classes[1].code, "@Upper");
        assert_eq!(names(&f.features), ["liga", "ss01"]);
        assert_eq!(f.features[0].code, "sub f i by f_i;");
        assert_eq!(f.features[1].code, "  featureNames { name \"Alt\"; };\n  sub a by a.ss01;");
        assert_eq!(names(&f.prefixes), ["Prefix", "Prefix", "Prefix", "Tail"]);
        assert_eq!(f.prefixes[0].code, "languagesystem DFLT dflt;");
        assert_eq!(f.prefixes[1].code, "@Bad = [a] [b];\n\nlookup L1 {\n  sub a by b;\n} L1;");
        assert!(f.prefixes[2].code.starts_with("feature calt useExtension {"));
        assert_eq!(f.prefixes[3].code, "anon TEST {\n } } x ;\n} TEST;");
    }

    #[test]
    fn the_forms_of_the_code_stop_when_all_is_found_or_the_work_is_done() {
        let mut font = Font::new("Forms");
        let feature = Snippet { name: "liga".into(), code: "sub f i by fi;".into(), ..Default::default() };
        std::sync::Arc::make_mut(&mut font.features).features.push(feature);
        let masters = std::sync::Arc::make_mut(&mut font.masters);
        let mut second = masters[0].clone();
        second.id = "m02".into();
        masters.push(second);
        let mut s = Session::new();
        s.add_document(font, None).unwrap();
        let shown = |limit: usize, enough: usize| {
            let mut count = 0;
            let skipped = each_form(&s, &s.font().unwrap().features, limit, |_| {
                count += 1;
                count < enough
            });
            (skipped.unwrap(), count)
        };
        assert_eq!(shown(MAX_FORM_WORK, usize::MAX).0, 0);
        assert_eq!(shown(0, usize::MAX).0, 2, "both masters are left out, and counted");
        assert_eq!(shown(MAX_FORM_WORK, 1), (0, 1));
    }

    #[test]
    fn renamed_classes_are_followed_in_code_but_not_in_comments() {
        let renames = HashMap::from([("Upper".to_string(), "Upper2".to_string())]);
        let code = "sub [@Upper @UpperX] by @Upper.sc; # @Upper\n";
        assert_eq!(rename_classes(code, &renames), "sub [@Upper2 @UpperX] by @Upper.sc; # @Upper\n");
        let taken: HashSet<String> = ["A".to_string(), "A2".to_string()].into();
        let mut next = HashMap::new();
        assert_eq!(unique("A", &taken, &mut next), "A3");
        assert_eq!(unique("B", &taken, &mut next), "B");
    }
}
