//! Part of `cmd::features_io`: what more than one area uses of it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use glyphcraft_features::{EntryKind, EntryRef};
use glyphcraft_io_ufo::features as ufo_features;
use glyphcraft_model::Features;

use super::features_compile::Includes;

/// Most bytes of feature text one import reads, included files counted.
pub const MAX_TEXT_BYTES: usize = 16 << 20;
/// Most include statements one import follows (an empty file included from many places costs
/// no text, so the text cap alone does not bound the work).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub const MAX_INCLUDE_STATEMENTS: usize = 100_000;

/// Most names one result lists in each list; the counts are always complete.
pub const MAX_REPORTED: usize = 1000;

/// Bytes that end a word of feature code.
pub const SEPARATORS: &[u8] = b"{};[]()=,<>'\"#";

pub fn clip(text: &str) -> String {
    text.chars().take(60).collect()
}

/// The 1-based line of byte `offset` in `text`.
pub fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes().iter().take(offset).filter(|&&b| b == b'\n').count() + 1
}

// ── Scanning ──────────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    Word,
    Comment,
    Str,
    Sym(u8),
}

/// The tokens of feature code, one at a time: kind, start and end (byte offsets). Every
/// boundary is next to an ASCII byte, so each is a character boundary.
pub struct Lexer<'a> {
    text: &'a str,
    pub pos: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, pos: 0 }
    }

    fn byte(&self, at: usize) -> Option<u8> {
        self.text.as_bytes().get(at).copied()
    }

    pub fn next(&mut self) -> std::result::Result<Option<(Tok, usize, usize)>, String> {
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
    pub fn take_sym(&mut self, sym: u8) -> std::result::Result<Option<usize>, String> {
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
pub fn include_paths(text: &str) -> std::result::Result<Vec<String>, String> {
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

pub fn read_text(path: &std::path::Path, limit: usize) -> std::result::Result<String, String> {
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
pub fn canonical(path: &std::path::Path) -> std::io::Result<PathBuf> {
    if glyphcraft_format::output::held(path).is_some() {
        return glyphcraft_format::output::absolute(path);
    }
    std::fs::canonicalize(path)
}

/// Replaces include statements by the files they name.
pub struct Inliner {
    /// The folder names are looked up in first, canonical.
    pub root: PathBuf,
    /// Every included file must lie inside `root`. Otherwise it may lie beside it, as for the compiler, which refuses
    /// only names that begin at the top of the file system.
    inside: bool,
    /// Texts that stand for files on disk: those changed in the document and not written yet.
    texts: glyphcraft_fea::IncludeTexts,
    pub cache: HashMap<PathBuf, std::sync::Arc<str>>,
    /// What each file read is called: its path from `root`, and as it is written where it lies outside, so that no path of
    /// this computer is told.
    names: HashMap<PathBuf, String>,
    pub statements: usize,
    /// The names of the files read, in the order first read.
    pub files: Vec<String>,
    /// Which line of which file each stretch of the text written begins at, for a caller that asks for it.
    pub stretches: Option<Vec<Stretch>>,
    /// What the file being written is called; empty: the one the others are included from.
    current: String,
}

/// A stretch of text that comes from one file.
pub struct Stretch {
    /// Where it begins in the text written.
    pub start: usize,
    /// What the file is called ([`Inliner::files`]); empty: the one the others are included from.
    pub file: String,
    /// The line of the file it begins on.
    pub line: usize,
}

/// The file and the line of the place `offset` in `text`, which `stretches` describe.
pub fn place_in_files<'s>(stretches: &'s [Stretch], text: &str, offset: usize) -> (&'s str, usize) {
    let behind = stretches.partition_point(|stretch| stretch.start <= offset);
    let Some(stretch) = behind.checked_sub(1).and_then(|at| stretches.get(at)) else { return ("", line_of(text, offset)) };
    let before = text.as_bytes().get(stretch.start..offset).unwrap_or_default();
    (&stretch.file, stretch.line.saturating_add(before.iter().filter(|&&b| b == b'\n').count()))
}

impl Inliner {
    /// For the code of a font, which includes files as `from` has them. [`Inliner::find_root`] comes before the first.
    pub fn of(from: &Includes<'_>) -> Self {
        Self { inside: false, texts: from.texts.clone(), ..Self::beside(PathBuf::new()) }
    }

    /// For a file in the folder `root`, canonical, which includes only files in there.
    pub fn beside(root: PathBuf) -> Self {
        let (cache, names) = (HashMap::new(), HashMap::new());
        Self {
            root,
            inside: true,
            texts: Default::default(),
            cache,
            names,
            statements: 0,
            files: Vec::new(),
            stretches: None,
            current: String::new(),
        }
    }

    pub fn find_root(&mut self, dir: Option<&std::path::Path>) -> std::result::Result<(), String> {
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

    pub fn inline(&mut self, text: &str, dir: &std::path::Path, depth: usize, out: &mut String) -> std::result::Result<(), String> {
        let mut lex = Lexer::new(text);
        let (mut copied, mut at_line) = (0, 1_usize);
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
            self.stretch(out.len(), at_line);
            Self::push(out, text.get(copied..start).unwrap_or_default())?;
            let sub_dir = path.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| self.root.clone());
            let file = self.shown(&path);
            let includer = std::mem::replace(&mut self.current, file);
            self.inline(&body, &sub_dir, depth + 1, out).map_err(|e| format!("in `{}`: {e}", clip(raw)))?;
            self.current = includer;
            Self::push(out, "\n")?;
            let read = text.as_bytes().get(copied..stmt_end).unwrap_or_default();
            at_line = at_line.saturating_add(read.iter().filter(|&&b| b == b'\n').count());
            copied = stmt_end;
        }
        self.stretch(out.len(), at_line);
        Self::push(out, text.get(copied..).unwrap_or_default())
    }

    fn stretch(&mut self, start: usize, line: usize) {
        if let Some(stretches) = &mut self.stretches {
            stretches.push(Stretch { start, file: self.current.clone(), line });
        }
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
pub struct Placed {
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
    pub fn tags_in_shared_code(&self) -> BTreeMap<String, Option<String>> {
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
pub fn with_files(features: &Features, from: &Includes<'_>) -> std::result::Result<Placed, String> {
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
pub fn block_tags(text: &str) -> impl Iterator<Item = &str> {
    feature_blocks(text).into_iter().map(|(tag, _)| tag)
}

/// The feature blocks at the top level of `text`, each with its tag ([`blocks_of`]).
pub fn feature_blocks(text: &str) -> Vec<(&str, &str)> {
    feature_ranges(text).into_iter().map(|(tag, range)| (tag, text.get(range).unwrap_or_default())).collect()
}

/// The tag of each feature block at the top level of `text`, and where the block stands.
pub fn feature_ranges(text: &str) -> Vec<(&str, std::ops::Range<usize>)> {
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
pub fn statement_end(lex: &mut Lexer, tok: Tok, start: usize, end: usize) -> std::result::Result<usize, String> {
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
