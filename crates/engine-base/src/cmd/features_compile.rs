//! Part of `cmd::features_compile`: what more than one area uses of it.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_compile::automatic::{AutomaticCode, Written, written_anew_at};
use glyphcraft_compile::live::{Included, feature_code};
use glyphcraft_fea::{Diagnostic, GlyphOrder, Severity};
use glyphcraft_features::assemble::{Assembly, assemble};
use glyphcraft_features::left_out::with_left_out;
use glyphcraft_features::var_info::StaticLocation;
use glyphcraft_features::{EntryDiagnostic, EntryKind, EntryRef, FeatureError, MasterValues, Target, stored_place};
use glyphcraft_model::cid::CidFont;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Snippet, is_ufo_family};
use serde_json::{Value, json};

use crate::feature_state::{FeatureState, Standing};
use crate::params::Params;
use crate::prelude::*;
use crate::{EngineError, Session};

/// Most included files whose contents key a reused compile; code that includes more
/// is compiled every time.
const MAX_KEYED_INCLUDES: usize = 256;
/// Most bytes of included files read to find the files they include in turn, for the same key.
const MAX_KEYED_INCLUDE_BYTES: usize = 4 << 20;
/// Most bytes after `include` searched for the closing parenthesis of the file name.
const MAX_INCLUDE_NAME_BYTES: usize = 1_024;

// ── Entries ─────────────────────────────────────────────────────────────────────────────────────

pub fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Prefix => "prefix",
        EntryKind::Class => "class",
        EntryKind::Feature => "feature",
    }
}

pub fn group(f: &Features, kind: EntryKind) -> &Vec<Snippet> {
    match kind {
        EntryKind::Prefix => &f.prefixes,
        EntryKind::Class => &f.classes,
        EntryKind::Feature => &f.features,
    }
}

pub fn snippet_of(f: &Features, entry: EntryRef) -> Option<&Snippet> {
    group(f, entry.kind).get(entry.index)
}

pub fn entry_json(f: &Features, entry: EntryRef) -> Value {
    let name = snippet_of(f, entry).map(|e| e.name.clone()).unwrap_or_default();
    json!({ "kind": kind_name(entry.kind), "name": name, "index": entry.index })
}

pub fn feature_error(p: &Params, e: FeatureError) -> EngineError {
    match e {
        FeatureError::NotYetImplemented(what) => EngineError::Unsupported(what.to_string()),
        FeatureError::Unsupported(what) => EngineError::Unsupported(what),
        other => p.bad(other.to_string()),
    }
}

/// The file names `text` includes (`include(name)`), unchecked: a match in a comment only adds a
/// name to the cache key. A name ends at `)` and cannot span a line; the search goes on after the
/// scanned name, so each byte of `text` is scanned a bounded number of times.
fn include_names(text: &str) -> impl Iterator<Item = &str> {
    const WORD: &str = "include";
    let mut from = 0usize;
    std::iter::from_fn(move || {
        loop {
            let at = from + text.get(from..)?.find(WORD)?;
            let after = at + WORD.len();
            from = after;
            let tail = text.get(after..)?;
            let Some(rest) = tail.trim_start().strip_prefix('(') else {
                continue;
            };
            let start = text.len() - rest.len();
            let mut end = None;
            let mut scanned = 0;
            for (i, c) in rest.char_indices().take(MAX_INCLUDE_NAME_BYTES) {
                scanned = i + c.len_utf8();
                if c == ')' {
                    end = Some(i);
                    break;
                }
                if c == '\n' {
                    break;
                }
            }
            from = start + scanned;
            if let Some(name) = end.and_then(|end| rest.get(..end)).map(str::trim).filter(|name| !name.is_empty()) {
                return Some(name);
            }
        }
    })
}

/// Where included files are read from.
pub struct Includes<'a> {
    pub dir: Option<&'a std::path::Path>,
    /// The texts that stand for files changed in the document and not written yet.
    pub texts: &'a glyphcraft_fea::IncludeTexts,
}

/// Adds what each file the code includes from `dir` holds, or the text that stands for it, to `hasher`, following the
/// includes of included files. An include is looked up both in `dir` and next to the file that names it, and may climb out
/// of `dir`; an absolute path, and a file the files' [`glyphcraft_fea::IncludeCheck`] refuses, are skipped, as the
/// compiler refuses them. Next to a file is where its name leads, not where a link there leads to: the compiler looks from
/// the name. Deeper than the compiler goes nothing is followed: it stops there with an error whatever the files hold, and a
/// link to a folder it stands in gives ever new names.
/// Returns `false` when there were more files or bytes than [`MAX_KEYED_INCLUDES`] and
/// [`MAX_KEYED_INCLUDE_BYTES`] allow, so the compile is not reused. `texts` gets what stands in the files.
fn hash_included_files(files: &glyphcraft_fea::VirtualFiles, dir: &std::path::Path, hasher: &mut DefaultHasher, texts: &mut Vec<Arc<str>>) -> bool {
    use std::io::Read;
    let Ok(root) = dir.canonicalize() else {
        // No folder, nothing to include: the compile fails the same way each time.
        return true;
    };
    let parent = |p: &std::path::Path| p.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| root.clone());
    let mut pending: VecDeque<(PathBuf, Arc<str>, usize)> = files.iter().map(|(path, text)| (parent(&root.join(path)), Arc::from(text), 0)).collect();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut read_bytes = 0usize;
    // The first in is the first out, so each file is met where the fewest includes lead to it.
    while let Some((from_dir, text, depth)) = pending.pop_front() {
        if depth >= glyphcraft_fea::MAX_INCLUDE_DEPTH {
            continue;
        }
        for name in include_names(&text) {
            if name.starts_with('/') || name.starts_with('\\') || name.as_bytes().get(1) == Some(&b':') {
                continue;
            }
            for candidate in [crate::include_files::beside(&root, name), crate::include_files::beside(&from_dir, name)] {
                if !seen.insert(candidate.clone()) {
                    continue;
                }
                if seen.len() > MAX_KEYED_INCLUDES {
                    return false;
                }
                candidate.hash(hasher);
                let allowed = |real: &std::path::Path| files.include_check().is_none_or(|check| (check.0)(real).is_ok());
                if let Some((_, text)) = files.text_for(&candidate).filter(|(real, _)| allowed(real)) {
                    text.hash(hasher);
                    read_bytes = read_bytes.saturating_add(text.len());
                    if read_bytes > MAX_KEYED_INCLUDE_BYTES {
                        return false;
                    }
                    texts.push(Arc::clone(&text));
                    pending.push_back((parent(&candidate), text, depth + 1));
                    continue;
                }
                let Some(real) = candidate.canonicalize().ok().filter(|real| allowed(real)) else {
                    // A refused file is as if it were not there.
                    false.hash(hasher);
                    continue;
                };
                let Ok(meta) = std::fs::metadata(&real) else {
                    false.hash(hasher);
                    continue;
                };
                meta.is_file().hash(hasher);
                if !meta.is_file() {
                    continue;
                }
                // The length on record can be wrong (special files report zero), so the read
                // itself is capped at what the budget has left.
                let remaining = MAX_KEYED_INCLUDE_BYTES.saturating_sub(read_bytes);
                let limit = u64::try_from(remaining).unwrap_or(u64::MAX).saturating_add(1);
                let mut bytes = Vec::new();
                let Ok(file) = std::fs::File::open(&real) else {
                    false.hash(hasher);
                    continue;
                };
                // A file that cannot be read fails the compile the same way each time.
                let readable = file.take(limit).read_to_end(&mut bytes).is_ok();
                (readable, &bytes).hash(hasher);
                read_bytes = read_bytes.saturating_add(bytes.len());
                if read_bytes > MAX_KEYED_INCLUDE_BYTES {
                    return false;
                }
                if let Some(included) = readable.then(|| String::from_utf8(bytes).ok()).flatten() {
                    let included: Arc<str> = Arc::from(included);
                    texts.push(Arc::clone(&included));
                    pending.push_back((parent(&candidate), included, depth + 1));
                }
            }
        }
    }
    true
}

/// The code the instances add or put in place of the font's, in the build of an instance.
fn instance_code(font: &Font) -> impl Iterator<Item = &str> {
    use glyphcraft_features::params::{ADD_CLASS, ADD_FEATURE, ADD_PREFIX, REPLACE_CLASS, REPLACE_FEATURE, REPLACE_PREFIX};
    let code = [ADD_CLASS, ADD_FEATURE, ADD_PREFIX, REPLACE_CLASS, REPLACE_FEATURE, REPLACE_PREFIX];
    let params = font.instances.iter().flat_map(|i| &i.params.0);
    params.filter(move |p| !p.disabled && code.contains(&p.name.as_str())).filter_map(|p| p.value.as_str())
}

/// The files the feature code of `font` includes, read now ([`crate::kept_files`] says when); `None` when there are more
/// of them than [`hash_included_files`] follows.
fn included(font: &Font, from: &Includes<'_>) -> Option<Included> {
    let code: Vec<&str> = feature_code(font).chain(instance_code(font)).filter(|code| include_names(code).next().is_some()).collect();
    if code.is_empty() {
        return Some(Included::default());
    }
    let mut hasher = DefaultHasher::new();
    // With a check the compiler says less of a file it does not read, also without a folder.
    crate::file_access::include_check().is_some().hash(&mut hasher);
    // Without a folder the compiler refuses the code, whatever is on disk.
    let Some(dir) = from.dir else { return Some(Included { key: hasher.finish(), code: Vec::new() }) };
    let mut files = glyphcraft_fea::VirtualFiles::new("features.fea", &code.join("\n")).ok()?;
    if let Some(check) = crate::file_access::include_check() {
        files = files.with_include_check(check);
    }
    files = files.with_include_texts(from.texts.clone());
    let mut texts = Vec::new();
    hash_included_files(&files, dir, &mut hasher, &mut texts).then(|| Included { key: hasher.finish(), code: texts })
}

/// [`included`] for the code of `doc`, from the folder its compile reads.
pub(crate) fn included_of(doc: &crate::DocState) -> Option<Included> {
    let dir = doc.path.as_deref().and_then(super::shared::source_feature_dir);
    included(&doc.font, &Includes { dir: dir.as_deref(), texts: doc.changed_includes() })
}

// ── Compile ─────────────────────────────────────────────────────────────────────────────────────

/// The compiled font's glyphs: `.notdef` first, then the exporting glyphs in the font's order.
pub(super) fn glyph_order(font: &Font) -> Vec<String> {
    let mut names = vec![".notdef".to_string()];
    names.extend(font.glyphs.as_arcs().iter().filter(|g| g.export && g.name != ".notdef").map(|g| g.name.clone()));
    names
}

/// The glyph order a check compiles against: the names of [`glyph_order`], with production names
/// accepted as an export accepts them, and CIDs in a CID-keyed font. The code may name the other glyphs of
/// the font, as in an export.
pub fn compiler_order(font: &Font, data: &GlyphData) -> std::result::Result<GlyphOrder, Diagnostic> {
    let mut names = glyph_order(font);
    if let Some(shaped) = glyphcraft_features::large::shaped_with(font, Some(data), &font.features) {
        names.retain(|name| name == ".notdef" || shaped.contains(name));
    }
    let order = GlyphOrder::new(names)?;
    // An export of UFO sources takes production names from the glyphs only.
    let from_data = !is_ufo_family(font.source.format);
    let production: Vec<(&str, String)> = font
        .glyphs
        .as_arcs()
        .iter()
        .filter(|g| g.export)
        .filter_map(|g| {
            let stored = g.info.production.clone();
            let name = stored.or_else(|| from_data.then(|| data.lookup(&g.name, &g.unicodes).production_name.value))?;
            Some((g.name.as_str(), name))
        })
        .collect();
    let order = order.with_production_names(production.iter().map(|(name, p)| (*name, p.as_str())));
    let order = match CidFont::read(font) {
        Ok(Some(cid)) => order.with_cids(cid.cid_map()),
        // An unreadable CID map leaves CIDs naming no glyph; `check.cid` reports the map.
        _ => order,
    };
    Ok(with_left_out(order, font, Some(data), &BTreeMap::new()))
}

/// A diagnostic about no entry.
pub fn request_diagnostic(message: impl Into<String>) -> EntryDiagnostic {
    EntryDiagnostic { place: None, diagnostic: Diagnostic::request(Severity::Error, message) }
}

/// The entries a check compiles: as the font stores them, which diagnostics are placed in, and as an export compiles
/// them, with the automatic ones written anew (`glyphcraft_compile::automatic`).
pub struct Entries<'a> {
    stored: &'a Features,
    /// `None`: an export compiles them as stored.
    pub written: Option<Arc<Features>>,
}

impl<'a> Entries<'a> {
    /// The entries of `font` as an export of `target` compiles them, before the parameters of an instance apply.
    pub fn exported(font: &'a Font, target: &glyphcraft_model::Target, data: &Arc<GlyphData>, automatic: &AutomaticCode) -> Self {
        let written = if written_anew_at(font, target) { automatic.written(font, data, None) } else { None };
        Self::with(&font.features, written)
    }

    /// [`Entries::exported`] from the automatic code that is kept; `None` when it would have to be written.
    fn known(font: &'a Font, target: &glyphcraft_model::Target, data: &Arc<GlyphData>, automatic: &AutomaticCode) -> Option<Self> {
        let written = if written_anew_at(font, target) { automatic.known(font, data, None)? } else { None };
        Some(Self::with(&font.features, written))
    }

    fn with(stored: &'a Features, written: Option<Arc<Written>>) -> Self {
        Entries { stored, written: written.map(|w| Arc::clone(&w.features)) }
    }

    /// `stored` compiled as `made`.
    pub fn compiled_as(stored: &'a Features, made: Arc<Features>) -> Self {
        Entries { stored, written: Some(made) }
    }

    /// `features` compiled as they are.
    pub fn as_stored(features: &'a Features) -> Self {
        Entries { stored: features, written: None }
    }

    /// The entries as they are compiled.
    pub fn made(&self) -> &Features {
        self.written.as_deref().unwrap_or(self.stored)
    }

    /// `d`, placed in the entries as they are compiled, placed in the stored ones.
    pub fn place(&self, d: EntryDiagnostic) -> EntryDiagnostic {
        if self.written.is_some() { stored_place(self.stored, self.made(), d) } else { d }
    }
}

/// The assembled code of one master, ready for the compiler, and the hash of the compiler's input.
pub struct Prepared {
    /// Its map places the compiler's diagnostics in the entries as they are compiled ([`Entries::place`]).
    pub assembly: Arc<Assembly>,
    pub files: glyphcraft_fea::VirtualFiles,
    /// [`FeatureState::source_hash`]: the assembled files, the glyph order with the code points, the master, the include
    /// folder and the included files. Never zero.
    pub hash: u64,
    /// [`FeatureState::code_hash`]: the stored code of every entry.
    pub code_hash: u64,
    /// Every included file is in `hash`.
    pub keyed: bool,
}

/// Assembles `entries` for `master` and hashes what the compiler reads, and apart from it the stored code: the
/// diagnostics' places are ranges of the stored code, which can change where the assembled code does not (a token
/// written out as its value).
pub fn prepare(
    font: &Font,
    entries: &Entries<'_>,
    master: &str,
    from: &Includes<'_>,
    values: &MasterValues,
) -> std::result::Result<Prepared, FeatureError> {
    let assembly = assemble(font, entries.made(), &Target::Master(master.to_string()), values)?;
    let mut files = assembly.files.clone();
    let include_dir = from.dir;
    if let Some(dir) = include_dir {
        files = files.with_include_dir(dir.to_path_buf());
    }
    if let Some(check) = crate::file_access::include_check() {
        files = files.with_include_check(check);
    }
    files = files.with_include_texts(from.texts.clone());
    let mut hasher = DefaultHasher::new();
    master.hash(&mut hasher);
    include_dir.hash(&mut hasher);
    for (path, text) in files.iter() {
        path.hash(&mut hasher);
        text.hash(&mut hasher);
    }
    for g in font.glyphs.as_arcs().iter().filter(|g| g.export) {
        g.name.hash(&mut hasher);
        g.unicodes.hash(&mut hasher);
    }
    // Code may name glyphs by production name or CID, and the tables lose the rules of those that do not export. A
    // production name that the glyph does not state comes from its name and code points, but in a UFO.
    is_ufo_family(font.source.format).hash(&mut hasher);
    for g in font.glyphs.as_arcs().iter() {
        g.info.production.hash(&mut hasher);
        if !g.export {
            g.name.hash(&mut hasher);
            g.unicodes.hash(&mut hasher);
        }
    }
    if let Ok(Some(cid)) = CidFont::read(font) {
        cid.cids.hash(&mut hasher);
    }
    // The code's variable values and condition sets are read at the master's location.
    if let Some(at) = StaticLocation::of_target(values) {
        at.hash(&mut hasher);
    }
    // The entries are virtual files the assembly includes; only other files count.
    let includes = includes_others(&files);
    // With a check the compiler says less of a file it does not read, whatever the reason and also without a folder, so
    // a compile with one and a compile without one don't stand for each other.
    if includes {
        files.include_check().is_some().hash(&mut hasher);
    }
    let keyed = include_dir.is_none_or(|dir| hash_included_files(&files, dir, &mut hasher, &mut Vec::new()));
    // Zero marks a state that compiled nothing.
    let hash = hasher.finish().max(1);
    let mut stored = DefaultHasher::new();
    for entry in entries.stored.prefixes.iter().chain(&entries.stored.classes).chain(&entries.stored.features) {
        entry.code.hash(&mut stored);
    }
    Ok(Prepared { assembly: Arc::new(assembly), files, hash, code_hash: stored.finish(), keyed })
}

/// Whether the code includes files that are not in `files`.
pub(super) fn includes_others(files: &glyphcraft_fea::VirtualFiles) -> bool {
    files.iter().any(|(_, text)| include_names(text).any(|name| files.get(name).is_none()))
}

/// Whether `state` describes the document as it is now, by the hashes [`prepare`] gives: `Outdated` also when the code
/// does not assemble or an included file is not in the hash. Automatic code is not written for it, since that takes
/// longer than a question of the window may.
pub(crate) fn standing(s: &Session, doc: &crate::DocState, state: &FeatureState) -> Standing {
    let include_dir = doc.path.as_deref().and_then(super::shared::source_feature_dir);
    let Ok(data) = s.glyph_data_of(doc) else { return Standing::Outdated };
    let font = doc.font.as_ref();
    let Ok(values) = glyphcraft_compile::token_values(font, &data, &state.master) else { return Standing::Outdated };
    let from = Includes { dir: include_dir.as_deref(), texts: doc.changed_includes() };
    let hashes = |entries: &Entries<'_>| {
        let prepared = prepare(font, entries, &state.master, &from, &values).ok()?;
        prepared.keyed.then_some((prepared.hash, prepared.code_hash))
    };
    let target = glyphcraft_model::Target::Master(state.master.clone());
    match Entries::known(font, &target, &data, &s.automatic_code_of(doc)) {
        Some(entries) if hashes(&entries) == Some((state.source_hash, state.code_hash)) => Standing::Current,
        None if hashes(&Entries::as_stored(&font.features)) == Some((state.stored_hash, state.code_hash)) => Standing::Unsure,
        _ => Standing::Outdated,
    }
}

// ── Diagnostics as data ─────────────────────────────────────────────────────────────────────────

/// (line, column) from 1 of each of `offsets` in `code`, columns in characters, in one pass.
pub fn positions(code: &str, offsets: &[usize]) -> Vec<(usize, usize)> {
    let mut order: Vec<usize> = (0..offsets.len()).collect();
    order.sort_by_key(|&k| offsets.get(k).copied().unwrap_or(0));
    let mut out = vec![(1usize, 1usize); offsets.len()];
    let (mut line, mut column) = (1usize, 1usize);
    let mut chars = code.char_indices().peekable();
    for k in order {
        let target = offsets.get(k).copied().unwrap_or(0);
        while let Some(&(at, c)) = chars.peek() {
            if at >= target {
                break;
            }
            if c == '\n' {
                line += 1;
                column = 1;
            } else {
                column += 1;
            }
            chars.next();
        }
        if let Some(slot) = out.get_mut(k) {
            *slot = (line, column);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn include_names_end_at_a_parenthesis_on_the_same_line_and_scan_in_linear_time() {
        let names: Vec<&str> = include_names("include(a.fea); include ( b.fea );\ninclude(c\n.fea);").collect();
        assert_eq!(names, ["a.fea", "b.fea"]);
        let hostile = "include(".repeat(2_000_000);
        let started = std::time::Instant::now();
        assert_eq!(include_names(&hostile).count(), 0);
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "took {:?}", started.elapsed());
    }
}
