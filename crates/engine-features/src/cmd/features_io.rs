//! Feature files: File › Import › Features… reads a `.fea` file into the font's prefixes, classes
//! and features, and `file.exportFeatures` writes a master's assembled feature code (the `fea`
//! format) or its kerning as `kern` and `vkrn` features (the `fea-kern` format). Commands: `file.importFeatures`,
//! `dialog.importFeatures`, `file.exportFeatures`. Formats: `fea` and `fea-kern`.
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
//!    in the feature-file language, and a suffix would not be a tag. `onSameClass` can take the file's class into the
//!    place of the font's instead, or leave it out ([`same_classes`]). A class with the same glyphs is the font's own
//!    class, however its list is written ([`Sought::same_lists`]). A font has each
//!    `languagesystem` statement once, `DFLT dflt` before the others, so those the font has
//!    already are left out ([`leave_languages_out`]).
//! 4. What the font has word for word already is left out ([`Sought`]), as its entries hold it or as an export of the
//!    font writes it for any master ([`each_form`]). A feature whose tag the font has with other code ([`same_tags`]) comes in beside the font's,
//!    in its place, or not at all, as `onSameTag` says. Only an entry can be replaced: a block in shared code or in an
//!    included file stays where it is, and so does an entry that is turned off beside one that is on. A feature that is
//!    turned off altogether is there as well: the file's code takes the place of its entries.
//! 5. What the compiler can't read of the file comes in as it is written, and is listed with its line ([`unread`]).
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

pub use glyphcraft_engine_base::cmd::features_io::*;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use glyphcraft_fea::{CompileRequest, GlyphOrder, Severity};
use glyphcraft_features::assemble::MORX_PREFIX;
use glyphcraft_features::edit::STATEMENT_KEYWORDS;
use glyphcraft_features::glyph_refs::{tokenize, undefined_glyphs};
use glyphcraft_features::var_info::StaticLocation;
use glyphcraft_features::{EntryKind, EntryRef, FeatureError, MAX_ENTRIES, MAX_ENTRY_BYTES, Target, assemble};
use glyphcraft_io_ufo::features as ufo_features;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Snippet};
use glyphcraft_spacing::fea_kern;
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, facing, group_list, pairs};
use glyphcraft_spacing::{metrics_source, round_half_up};
use serde_json::{Value, json};

use super::features_compile::{Includes, compiler_order, group, kind_name};
use super::subset_source_fea::Pruner;
use super::*;
use crate::EngineError;
use crate::params::Params;

/// The name an imported prefix gets when no `# Prefix:` comment names it.
pub const PREFIX_NAME: &str = "Prefix";

/// Longest file name `fileName` may give, in bytes.
const MAX_FILE_NAME: usize = 200;

/// Words that begin a statement of feature code, beside [`STATEMENT_KEYWORDS`].
const MORE_KEYWORDS: [&str; 3] = ["anon", "anonymous", "condition"];
/// Most work an import puts into the forms of the font's own code ([`each_form`]), in bytes of code read and written.
const MAX_FORM_WORK: usize = 4 * MAX_TEXT_BYTES;
/// What following one include statement counts as in that work: it asks the file system.
const STATEMENT_WORK: usize = 256;
/// What reading one glyph of the font for a master counts as in it.
const GLYPH_WORK: usize = 32;
/// Deepest classes in classes that are followed to compare lists, and most work that goes into it.
const MAX_CLASS_DEPTH: usize = 16;
const MAX_LIST_WORK: usize = 4_000_000;
/// Most times the code is read again for glyphs the font lacks: one reading lists a limited number of them.
const MAX_READINGS: usize = 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.importFeatures",
            "Features…",
            ["File", "Import"],
            None,
            "{file?: path of a .fea file | text?: feature code (exactly one of the two), onMissingGlyphs?: \"keep\" (default) | \"ask\" | \"leaveOut\", onSameTag?: \"add\" (default) | \"ask\" | \"replace\" | \"leaveOut\", onSameClass?: the same four} adds the prefixes, classes and features of a feature file after the font's, as one undo step. A file's include statements are replaced by the files they name, which must lie inside the file's folder; text keeps its includes as written. A file in the form UFO features are written in splits back into its entries with their flags; any other file splits at the top level: each class definition is a class, each feature block a feature, and each run of other statements and comments between them a prefix named Prefix (a `# Prefix: name` comment names the prefix that follows it). A prefix whose name the font already has gets a numeric suffix (Prefix2), and a feature keeps its tag. A class with the same glyphs as the font's class of that name is that class and does not come in again; the order of the glyphs counts where the file's rules go by it. Classes the font has with other glyphs are listed in `sameClasses`: `add` gives the file's a numeric suffix (Upper2), which the imported code follows; `replace` puts it in the place of the font's (`classesReplaced`), so the font's own code uses it too; `leaveOut` leaves it out (`classesLeftOut`), so the imported code uses the font's, but for one that is turned off in the font: the file's comes in with a suffix; `ask` imports nothing when there are any. Entries the font has word for word already, as they are or as `file.exportFeatures` writes them, for any master, are left out (`alreadyThere`); `mastersNotCompared` counts the masters that are not looked at when the font's code is very long. Features whose tag the font has with other code are listed in `sameTags`, with where the font has them (`file`: the included file that holds the block, or the first one the entry includes; `off`: the feature is turned off in the font): `add` puts what the font does not have of them after the font's, so both apply; `replace` puts them in the place of the font's entries with that tag, and beside a block in shared code or an included file, which stays (what of it the file has too is not brought in); an entry that is turned off stays beside one that is on, and is replaced where the whole feature is off; `leaveOut` leaves them out (`tagsLeftOut`); `ask` imports nothing when there are any. languagesystem statements the font has already are left out (`languageSystemsLeftOut`). Glyphs that the enabled code names and the font does not have are listed in `missingGlyphs` with the entries that name them, `missingCount` in all: `keep` imports the code as it is, which does not compile then; `ask` imports nothing when there are any; a run that asks gives only source, includes, the lists of what it asks about, `unread` and `mastersNotCompared`; `leaveOut` takes the glyphs out of classes and leaves out the rules that need them, and the classes and entries nothing is left of (`leftOut`). Lines of the file that are not feature code come in as they are written, and are listed in `unread` (`line` is the line of the file, or of the included `file`; `name` is the entry it went into; what is turned off is not read). Refused: text that is not feature code, unbalanced braces, an unclosed string, a missing or outside include, nesting deeper than 64 or includes deeper than 50, more than 16 MB of text, no feature code → {source, prefixes, classes, features (the names added), counts: {prefixes, classes, features}, renamed: [{kind, from, to}], sameTags: [{tag, entry: bool, sharedCode: bool, file?: path, off?: true}], sameClasses: [{name, off?: true, onlyInFont?: [glyphs], onlyInFile?: [glyphs] (both empty: another order; left out where a list can't be written out, as with a token)}], classesReplaced: [names], classesLeftOut: [names], unread: [{line?: number, file?: path, kind, name, text, message}], unreadCount, replaced: [tags], sharedTags (the tags that are on in the font twice now), tagsLeftOut, alreadyThere: {prefixes, classes, features (names; of one that is in `features` too, a part)}, mastersNotCompared?: number, languageSystemsLeftOut: [\"script language\"], missingGlyphs: [{glyph, entries: [{kind, name}]}], missingCount, leftOut?: {rules: number, classes: [names], entries: [names], warnings: [string]}, includes (files read), unresolvedIncludes}",
            has_doc,
            import_features
        ).files(const { &[FileParam::read("file")] }),
        cmd!(
            "file.exportFeatures",
            "Export Features…",
            ["File", "Export"],
            None,
            "{format?: \"fea\" (default) | \"fea-kern\", master?: id (default: the default master), path?: file, destination?: folder, fileName?: name without extension (with destination; default Family-Master, or Family-Master-kern for fea-kern), includes?: \"inline\" (default) | \"keep\" (fea only), kerning?: bool = false (fea only: with the master's kerning as in fea-kern, unless the font has a kern or vkrn feature of its own)} writes a feature file. fea: the font's enabled prefixes, classes and features assembled for the master as export compiles them (classes, then prefixes, then features; tokens expanded, the syntax extensions lowered), without running Update first. The text of included files stands in the place of the include statements, with the changes made to it here (`includes` lists the files); refused when one can't be read. `keep` leaves the statements as they are: `dependsOn` lists the files the written one needs. fea-kern: the master's kerning pairs (those of the master it follows, when linked) as a kern feature and, for vertical pairs, a vkrn feature: the groups the pairs use as classes (@MMK_L_ and @MMK_R_ for right and left groups, @MMK_T_ and @MMK_B_ for bottom and top groups), then a lookup per direction with glyph pairs first, then glyph–group and group–glyph pairs as enum rules, and group pairs last; right-to-left pairs also move the glyph, vertical pairs change the y advance. Values are rounded half up; pairs naming missing glyphs, empty groups or names feature code cannot spell are left out and counted in warnings. With path, or destination, the file is written atomically; with neither, the text is returned → {master, format, bytes, entries?, includes?, dependsOn?, pairs?, classes?, warnings, path?, text?}",
            has_doc,
            export_features
        ).own_text(const { &["text"] }).files(const { &[FileParam::write("path"), FileParam::write("destination")] }).writes_files(),
    ]
}

/// A block's code as an entry stores it: blank lines at the start and whitespace at the end
/// taken off, and the first line's indentation kept only when it stands on a line of its own.
fn block_code(body: &str) -> &str {
    let body = body.trim_end();
    let first = body.find(|c: char| !c.is_whitespace()).unwrap_or(body.len());
    let start = match body.get(..first).and_then(|lead| lead.rfind('\n')) {
        Some(i) => i + 1,
        None => first,
    };
    body.get(start..).unwrap_or_default()
}

/// Where `part`, a slice of `whole`, begins in it.
fn offset_in(whole: &str, part: &str) -> usize {
    part.as_ptr().addr().saturating_sub(whole.as_ptr().addr())
}

/// The name and the code of a class definition: `@Name = [ … ];` (its code is the list) or `@Name = @Other;`.
fn as_class(stmt: &str) -> Option<(&str, &str)> {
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
    Some((name, code))
}

fn is_tag(tag: &str) -> bool {
    (1..=4).contains(&tag.len()) && tag.bytes().all(|b| b.is_ascii_graphic() && !SEPARATORS.contains(&b) && b != b'@' && b != b'\\')
}

/// A `feature tag { … } tag;` block as an entry. A block with `useExtension`, a closing tag
/// that differs, or anything else in its head is not one. One that is turned off, as the UFO writer writes it, stays
/// turned off: read as code it would be a feature of nothing but comments, and would replace one that works. Gives where its
/// code begins in `stmt` too.
fn as_feature(stmt: &str) -> Option<(Snippet, usize)> {
    if stmt.contains("# disabled") {
        let mut written = ufo_features::read(&format!("{}\n", stmt.replace("\r\n", "\n")));
        if let Some(feature) = written.features.pop().filter(|feature| feature.disabled && is_tag(&feature.name)) {
            return Some((feature, 0));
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
    let code = block_code(stmt.get(open + 1..close)?);
    Some((Snippet { name: tag.to_string(), code: code.to_string(), ..Default::default() }, offset_in(stmt, code)))
}

/// Where the code of each prefix, class and feature begins in the text it was split from.
#[derive(Default)]
struct Starts {
    prefixes: Vec<usize>,
    classes: Vec<usize>,
    features: Vec<usize>,
}

/// The entries of a feature text split at the top level (see the module doc).
fn split(text: &str) -> std::result::Result<(Features, Starts), String> {
    let (mut out, mut starts) = (Features::default(), Starts::default());
    // The prefix being collected: its name (from a `# Prefix:` comment) and the text it spans.
    let mut run: Option<(Option<String>, usize, usize)> = None;
    let flush = |out: &mut Features, starts: &mut Starts, run: &mut Option<(Option<String>, usize, usize)>| {
        if let Some((name, s, e)) = run.take() {
            let code = block_code(text.get(s..e).unwrap_or_default());
            if name.is_some() || !code.is_empty() {
                starts.prefixes.push(offset_in(text, code));
                out.prefixes.push(Snippet { name: name.unwrap_or_else(|| PREFIX_NAME.to_string()), code: code.to_string(), ..Default::default() });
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
                        flush(&mut out, &mut starts, &mut run);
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
                if let Some((name, code)) = as_class(stmt) {
                    flush(&mut out, &mut starts, &mut run);
                    starts.classes.push(offset_in(text, code));
                    out.classes.push(Snippet { name: name.to_string(), code: code.to_string(), ..Default::default() });
                } else if let Some((feature, code)) = as_feature(stmt) {
                    flush(&mut out, &mut starts, &mut run);
                    starts.features.push(start.saturating_add(code));
                    out.features.push(feature);
                } else {
                    extend(&mut run, start, stmt_end);
                }
            }
        }
    }
    flush(&mut out, &mut starts, &mut run);
    Ok((out, starts))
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
    split(text).map(|(entries, _)| entries)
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

// ── What can't be read ────────────────────────────────────────────────────────────────────────

/// A line of a file that is not feature code, or that the compiler stops at because of what stands before it.
pub struct UnreadLine {
    /// The entry that holds it, as the file names it.
    pub kind: EntryKind,
    pub name: String,
    /// The line as it is written, without the space around it.
    pub text: String,
    pub message: String,
    /// The included file it is in; empty: the file itself.
    pub file: String,
    pub line: Option<usize>,
}

impl UnreadLine {
    fn json(&self) -> Value {
        let mut out = json!({"kind": kind_name(self.kind), "name": self.name, "text": clip(&self.text), "message": self.message});
        if let Some(out) = out.as_object_mut() {
            if let Some(line) = self.line {
                out.insert("line".into(), json!(line));
            }
            if !self.file.is_empty() {
                out.insert("file".into(), json!(self.file));
            }
        }
        out
    }
}

/// The lines of `text`, split into `new`, that the compiler can't read, each once, in the order of the file. Only what is turned
/// on is read, and only its form: what the code names need not be there.
fn unread(s: &Session, text: &str, new: &Features, stretches: &[Stretch]) -> Result<Vec<UnreadLine>> {
    let (font, data) = (s.font()?, s.glyph_data()?);
    let Some(master) = font.masters.first() else { return Ok(Vec::new()) };
    // A token can ask for a class of the font. Behind those of the file they leave its entries at their places.
    let mut code = new.clone();
    let named: HashSet<&str> = new.classes.iter().map(|class| class.name.as_str()).collect();
    code.classes.extend(font.features.classes.iter().filter(|class| !class.disabled && !named.contains(class.name.as_str())).cloned());
    let Ok(values) = glyphcraft_compile::token_values(font, &data, &master.id) else { return Ok(Vec::new()) };
    let found = match assemble(font, &code, &Target::Master(master.id.clone()), &values) {
        Ok(assembly) => {
            let order = if font.glyphs.is_empty() { GlyphOrder::new(vec![".notdef".to_string()]) } else { compiler_order(font, &data) };
            let Ok(order) = order else { return Ok(Vec::new()) };
            let at = StaticLocation::of_target(&values);
            let mut request = CompileRequest::new(&assembly.files, &order);
            request.instance = at.as_ref().map(StaticLocation::instance);
            let found = glyphcraft_fea::unreadable(&request);
            found.into_iter().map(|one| assembly.map.map(one)).collect()
        }
        Err(FeatureError::Code(found)) => found,
        // Code past a limit of the compiler. It says so when the font is compiled.
        Err(_) => return Ok(Vec::new()),
    };
    let mut starts: Option<(Features, Starts)> = None;
    let mut out: Vec<(usize, UnreadLine)> = Vec::new();
    let mut seen: HashMap<EntryRef, HashSet<usize>> = HashMap::new();
    // The compiler reports the end of a block after the line that kept it from finding it.
    let (ends, lines): (Vec<_>, Vec<_>) =
        found.into_iter().filter(|one| one.severity() == Severity::Error).partition(|one| one.message().contains("EOF"));
    let broken: HashSet<EntryRef> = lines.iter().filter_map(|one| Some(one.place.as_ref()?.entry)).collect();
    let ends = ends.into_iter().filter(|one| one.place.as_ref().is_some_and(|place| !broken.contains(&place.entry)));
    for one in lines.into_iter().chain(ends) {
        let Some(place) = &one.place else { continue };
        let Some(entry) = group(new, place.entry.kind).get(place.entry.index) else { continue };
        let at = place.range.start.min(entry.code.len());
        let from = entry.code.as_bytes().iter().take(at).rposition(|&b| b == b'\n').map_or(0, |i| i.saturating_add(1));
        let line = entry.code.get(from..).and_then(|rest| rest.lines().next()).unwrap_or_default().trim();
        // An include statement that is left as it is has a list of its own.
        if line.starts_with("include") || !seen.entry(place.entry).or_default().insert(from) {
            continue;
        }
        if starts.is_none() {
            starts = Some(split(text).unwrap_or_default());
        }
        let offset =
            starts.as_ref().and_then(|(entries, starts)| offset_of(entries, starts, place.entry.kind, entry)).map(|start| start.saturating_add(at));
        let (file, number) = offset.map_or(("", None), |offset| {
            let (file, line) = place_in_files(stretches, text, offset);
            (file, Some(line))
        });
        let unread = UnreadLine {
            kind: place.entry.kind,
            name: entry.name.clone(),
            text: line.to_string(),
            message: one.message().to_string(),
            file: file.to_string(),
            line: number,
        };
        out.push((offset.unwrap_or(usize::MAX), unread));
    }
    out.sort_by_key(|(offset, _)| *offset);
    Ok(out.into_iter().map(|(_, line)| line).collect())
}

/// Where the code of `entry` begins in the text that was split into `entries`. An entry of a file in the form of a UFO can hold
/// other space around its code than the split gives.
fn offset_of(entries: &Features, starts: &Starts, kind: EntryKind, entry: &Snippet) -> Option<usize> {
    let starts = match kind {
        EntryKind::Prefix => &starts.prefixes,
        EntryKind::Class => &starts.classes,
        EntryKind::Feature => &starts.features,
    };
    let lead = |code: &str| code.len().saturating_sub(code.trim_start().len());
    let mut found = group(entries, kind).iter().zip(starts).filter(|(one, _)| one.name == entry.name && one.code.trim() == entry.code.trim());
    let (one, start) = found.next()?;
    start.saturating_add(lead(&one.code)).checked_sub(lead(&entry.code))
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
    /// The classes the font has with other glyphs; asked about where `onSameClass` is `ask`.
    pub classes: Vec<SameClass>,
    /// The masters whose form of the font's code was too much to compare: what an export wrote for one of them may be among `same`.
    pub masters_skipped: usize,
}

/// What a run of `file.importFeatures` with the parameters `v` meets in the font. `onMissingGlyphs` or `onSameTag` in them
/// answers its question; without it the question is asked.
pub fn import_questions(s: &Session, v: &Value) -> Result<ImportQuestions> {
    let p = Params::new("file.importFeatures", v)?;
    let (on_missing, on_same) = (on_missing_glyphs(&p, "ask")?, on_same(&p, "onSameTag", OnSame::Ask)?);
    let on_class = self::on_same(&p, "onSameClass", OnSame::Add)?;
    let text = import_text(&p)?.text;
    let met = meet(s, entries_of(&text).map_err(|e| p.bad(e))?, on_same, on_class)?;
    let classes = if on_class == OnSame::Ask { met.same_classes } else { Vec::new() };
    let missing = if on_missing == "ask" { met.missing.map_err(|why| p.bad(why))? } else { Vec::new() };
    let same = if on_same == OnSame::Ask { met.same } else { Vec::new() };
    Ok(ImportQuestions { missing, same, classes, masters_skipped: met.masters_skipped })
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
    /// One of two classes with the same name goes, so a name in the code means the same class after the import.
    one_class: bool,
    /// Classes of the file that come in though the font has their glyphs: a class of the font that is replaced stands in the
    /// font's list ([`Sought::changed_by_others`]).
    changed: HashSet<String>,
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
            one_class: false,
            changed: HashSet::new(),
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

    /// Strikes off the classes that have the same glyphs in the font `have` as in the file `new`, with both lists written
    /// out. The order of the glyphs counts where the code of the file goes by it ([`classes_in_order`]).
    fn same_lists(&mut self, new: &Features, have: &Features) {
        let theirs = classes_on(&have.classes);
        let mine = classes_after_import(&new.classes, &theirs);
        let (mut work, mut in_order) = (MAX_LIST_WORK, None);
        self.classes.retain(|name, _| {
            let lists = (glyph_list(name, &mine, &mut work), glyph_list(name, &theirs, &mut work));
            let (Some(mine), Some(theirs)) = lists else { return true };
            if mine == theirs {
                return false;
            }
            let set = |list: &[String]| list.iter().cloned().collect::<HashSet<String>>();
            set(&mine) != set(&theirs) || in_order.get_or_insert_with(|| classes_in_order(new)).contains(name)
        });
    }

    /// Finds the classes that the font `have` has with the glyphs of the file `new`, and would not have any more once the others
    /// are replaced: the font's list names one of those. A list that can't be written out counts as changed then.
    fn changed_by_others(&mut self, new: &Features, have: &Features) {
        let theirs = classes_on(&have.classes);
        let mine = classes_after_import(&new.classes, &theirs);
        let file = classes_on(&new.classes);
        let mut replaced: HashSet<&str> =
            file.keys().copied().filter(|name| self.classes.contains_key(*name) && self.font_classes.contains(*name)).collect();
        let mut work = MAX_LIST_WORK;
        // A list nested deeper can't be written out.
        for _ in 0..=MAX_CLASS_DEPTH {
            let mut after = theirs.clone();
            replaced.iter().for_each(|name| {
                after.insert(*name, file.get(name).copied().flatten());
            });
            let touched = |name: &str| match theirs.get(name) {
                Some(Some(class)) => class_names(&class.code).into_iter().any(|used| replaced.contains(used)),
                _ => false,
            };
            let mut found: Vec<&str> = Vec::new();
            for name in file.keys().copied().filter(|name| !replaced.contains(name) && self.font_classes.contains(*name)) {
                let lists = glyph_list(name, &mine, &mut work).zip(glyph_list(name, &after, &mut work));
                let set = |list: Vec<String>| list.into_iter().collect::<HashSet<String>>();
                if lists.map_or_else(|| touched(name), |(mine, after)| set(mine) != set(after)) {
                    found.push(name);
                }
            }
            if found.is_empty() {
                break;
            }
            self.changed.extend(found.iter().map(|name| (*name).to_string()));
            replaced.extend(found);
        }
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
        if self.one_class {
            other.extend(self.changed.iter().cloned());
            return other;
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
        let own = |code: &str| !self.one_class && class_names(code).into_iter().any(|name| other.contains(name));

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
        let own = |code: &str| !self.one_class && class_names(code).into_iter().any(|name| other.contains(name));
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

/// The classes of `list` that are turned on, by name; `None` for a name that stands in it twice.
fn classes_on(list: &[Snippet]) -> HashMap<&str, Option<&Snippet>> {
    let mut found = HashMap::new();
    for class in list.iter().filter(|class| !class.disabled) {
        found.entry(class.name.as_str()).and_modify(|one| *one = None).or_insert(Some(class));
    }
    found
}

/// The classes that the code of a file with the classes `new` can name in a font with the classes `theirs`.
fn classes_after_import<'a>(new: &'a [Snippet], theirs: &HashMap<&'a str, Option<&'a Snippet>>) -> HashMap<&'a str, Option<&'a Snippet>> {
    let mut found = classes_on(new);
    theirs.iter().for_each(|(name, class)| {
        found.entry(name).or_insert(*class);
    });
    found
}

/// The glyphs of the class `name` as its list names them, with the classes in it written out. `None` for a class that is not
/// in `classes` or has something else than names in it: a token stands for other glyphs in another font.
fn glyph_list(name: &str, classes: &HashMap<&str, Option<&Snippet>>, work: &mut usize) -> Option<Vec<String>> {
    let mut out = Vec::new();
    put_glyphs(name, classes, 0, work, &mut out)?;
    Some(out)
}

fn put_glyphs(name: &str, classes: &HashMap<&str, Option<&Snippet>>, depth: usize, work: &mut usize, out: &mut Vec<String>) -> Option<()> {
    let class = (*classes.get(name)?)?;
    if depth >= MAX_CLASS_DEPTH || class.code.contains('$') {
        return None;
    }
    let mut lex = Lexer::new(&class.code);
    while let Some((tok, start, end)) = lex.next().ok()? {
        *work = work.checked_sub(1)?;
        let word = class.code.get(start..end)?;
        match tok {
            Tok::Word => match word.strip_prefix('@') {
                Some(inner) => put_glyphs(inner, classes, depth.saturating_add(1), work, out)?,
                None => out.push(word.to_string()),
            },
            Tok::Comment | Tok::Sym(b'[' | b']') => {}
            _ => return None,
        }
    }
    Some(())
}

/// The classes of `new` whose glyphs its rules take one by one: `sub @Lower by @Small;` pairs the glyphs of both lists, and
/// `sub a from @Forms;` gives them in their order. A class in such a class is one of them.
fn classes_in_order(new: &Features) -> HashSet<String> {
    let mut out: HashSet<String> = HashSet::new();
    // What each class names, by all its definitions: a feature may define classes of its own.
    let mut lists: HashMap<&str, Vec<&str>> = HashMap::new();
    for class in &new.classes {
        lists.entry(class.name.as_str()).or_default().extend(class_names(&class.code));
    }
    for entry in new.prefixes.iter().chain(&new.features) {
        let mut lex = Lexer::new(&entry.code);
        // Of the statement being read: whether it replaces glyphs, and whether a list stands behind its `by` or `from`.
        let (mut first, mut replaces, mut behind, mut by_list) = (true, false, false, false);
        let mut named: Vec<&str> = Vec::new();
        let mut defines: Option<&str> = None;
        while let Ok(Some((tok, start, end))) = lex.next() {
            match tok {
                Tok::Sym(b';' | b'{' | b'}') => {
                    if replaces && by_list {
                        out.extend(named.iter().map(|name| (*name).to_string()));
                    }
                    if let Some(class) = defines.take() {
                        lists.entry(class).or_default().append(&mut named);
                    }
                    named.clear();
                    (first, replaces, behind, by_list) = (true, false, false, false);
                }
                Tok::Sym(b'[') => by_list |= behind,
                Tok::Word => {
                    let word = entry.code.get(start..end).unwrap_or_default();
                    if first {
                        replaces = matches!(word, "sub" | "substitute" | "rsub" | "reversesub");
                        defines = word.strip_prefix('@');
                        first = false;
                    } else if matches!(word, "by" | "from") {
                        behind = true;
                    } else if let Some(name) = word.strip_prefix('@') {
                        named.push(name);
                        by_list |= behind;
                    }
                }
                _ => {}
            }
        }
    }
    let mut todo: Vec<String> = out.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        for inner in lists.get(name.as_str()).into_iter().flatten() {
            if out.insert((*inner).to_string()) {
                todo.push((*inner).to_string());
            }
        }
    }
    out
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
    /// The font has an entry with the tag.
    pub entry: bool,
    /// The feature is turned off in the font: no entry with the tag is on, and no block has it.
    pub off: bool,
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
        if let Some(out) = out.as_object_mut().filter(|_| self.off) {
            out.insert("off".into(), json!(true));
        }
        out
    }
}

/// A class of a file whose name the font has already, with other glyphs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SameClass {
    pub name: String,
    /// The class is turned off in the font.
    pub off: bool,
    /// The glyphs only the font's class has, and those only the file's has: none of both when only their order differs. `None`
    /// where one of the lists can't be written out ([`glyph_list`]).
    pub glyphs: Option<(Vec<String>, Vec<String>)>,
}

impl SameClass {
    fn json(&self) -> Value {
        let mut out = json!({"name": self.name});
        if let Some(out) = out.as_object_mut() {
            if self.off {
                out.insert("off".into(), json!(true));
            }
            if let Some((font, file)) = &self.glyphs {
                out.insert("onlyInFont".into(), json!(font.iter().take(MAX_REPORTED).collect::<Vec<_>>()));
                out.insert("onlyInFile".into(), json!(file.iter().take(MAX_REPORTED).collect::<Vec<_>>()));
            }
        }
        out
    }
}

/// The classes `left` of a file with the classes `file` whose names the font `have` has.
fn same_classes(have: &Features, file: &[Snippet], left: &[Snippet]) -> Vec<SameClass> {
    let names: HashSet<&str> = have.classes.iter().map(|class| class.name.as_str()).collect();
    let theirs = classes_on(&have.classes);
    let mine = classes_after_import(file, &theirs);
    let (mut work, mut seen) = (MAX_LIST_WORK, HashSet::new());
    let same = left.iter().map(|class| class.name.as_str()).filter(|name| names.contains(name) && seen.insert(*name));
    same.map(|name| {
        let lists = glyph_list(name, &theirs, &mut work).zip(glyph_list(name, &mine, &mut work));
        let glyphs = lists.map(|(font, file)| {
            let without = |list: &[String], other: &[String]| {
                let other: HashSet<&String> = other.iter().collect();
                let mut said = HashSet::new();
                list.iter().filter(|glyph| !other.contains(glyph) && said.insert(*glyph)).cloned().collect::<Vec<_>>()
            };
            (without(&font, &file), without(&file, &font))
        });
        SameClass { name: name.to_string(), off: !theirs.contains_key(name), glyphs }
    })
    .collect()
}

/// The features of `new` whose tags the font of `s` has ([`tags_of`]). One that is turned off in the font is there as well; one that is
/// turned off in the file only beside another that is turned off. Included files that can't be read hold none.
fn same_tags(s: &Session, new: &Features) -> Result<Vec<SameTag>> {
    let doc = s.doc()?;
    let have = &doc.font.features;
    let on: HashSet<&str> = have.features.iter().filter(|entry| !entry.disabled).map(|entry| entry.name.as_str()).collect();
    let mut entries: HashMap<&str, Option<String>> = HashMap::new();
    for entry in have.features.iter().filter(|entry| !entry.disabled || !on.contains(entry.name.as_str())) {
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
    let mut tags = tags_of(new);
    let coming: HashSet<String> = tags.iter().cloned().collect();
    let mut seen = HashSet::new();
    let off = new.features.iter().map(|entry| entry.name.as_str()).filter(|tag| !coming.contains(*tag) && seen.insert(*tag));
    tags.extend(off.map(str::to_string));
    let found = tags.into_iter().map(|tag| {
        let (entry, place) = (entries.get(tag.as_str()), shared.get(&tag));
        let file = place.cloned().unwrap_or_else(|| entry.cloned().flatten());
        let off = entry.is_some() && place.is_none() && !on.contains(tag.as_str());
        SameTag { entry: entry.is_some(), off, shared_code: place.is_some(), file, tag }
    });
    Ok(found.filter(|same| if coming.contains(&same.tag) { same.entry || same.shared_code } else { same.off }).collect())
}

/// What an import does with the features of [`same_tags`], and with the classes of [`same_classes`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum OnSame {
    Add,
    Ask,
    Replace,
    LeaveOut,
}

/// The value of `key`, or `default` without one.
fn on_same(p: &Params, key: &str, default: OnSame) -> Result<OnSame> {
    Ok(match p.opt_str(key)? {
        None => default,
        Some("add") => OnSame::Add,
        Some("ask") => OnSame::Ask,
        Some("replace") => OnSame::Replace,
        Some("leaveOut") => OnSame::LeaveOut,
        Some(other) => return Err(p.bad(format!("`{key}` must be add, ask, replace or leaveOut, got `{}`", clip(other)))),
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
    same_classes: Vec<SameClass>,
    /// The tags of features of the file that the font has in shared code, which can't be replaced: they stay out, and their tags
    /// count among those the file brings.
    shared_there: Vec<String>,
    /// The features that stay out because the font has them.
    left_out: Vec<String>,
    /// The glyphs `new` names and the font lacks, or why the code can't be read.
    missing: std::result::Result<Vec<MissingGlyph>, String>,
}

/// Takes out of `new` what the font of `s` has, and with [`OnSame::LeaveOut`] the features it has with other code, and the classes
/// it has with other glyphs.
fn meet(s: &Session, mut new: Features, on_same: OnSame, on_class: OnSame) -> Result<Met> {
    let have = &s.font()?.features;
    let mut sought = Sought::new(&new, &have.prefixes);
    sought.one_class = matches!(on_class, OnSame::Replace | OnSame::LeaveOut);
    let masters_skipped = each_form(s, have, MAX_FORM_WORK, |form| sought.look(form))?;
    sought.same_lists(&new, have);
    if on_class == OnSame::Replace {
        sought.changed_by_others(&new, have);
    }
    let file_classes = new.classes.clone();
    let mut known = sought.leave_known_out(&mut new);
    let same_classes = same_classes(have, &file_classes, &new.classes);
    if on_class == OnSame::LeaveOut {
        // One that is turned off in the font gives the rules of the file nothing.
        let names: HashSet<&str> = same_classes.iter().filter(|one| !one.off).map(|one| one.name.as_str()).collect();
        new.classes.retain(|class| !names.contains(class.name.as_str()));
    }
    let same = same_tags(s, &new)?;
    let mut left_out = Vec::new();
    if on_same == OnSame::LeaveOut && !same.is_empty() {
        let tags: HashSet<&str> = same.iter().map(|one| one.tag.as_str()).collect();
        new.features.retain(|entry| !tags.contains(entry.name.as_str()));
        new.prefixes.retain_mut(|entry| entry.disabled || cut(entry, false, |tag, _| tags.contains(tag)));
        same.iter().for_each(|one| report(&mut left_out, &one.tag));
    }
    let mut shared_there = Vec::new();
    if on_same == OnSame::Replace {
        // Shared code can't be replaced, and what is turned off stays beside what is on: that of the file comes in only where the
        // font has other.
        let mut stays = (**have).clone();
        let off = switched_off(&same);
        stays.features.retain(|entry| entry.disabled && !off.contains(&entry.name));
        let Sought { classes, font_classes, one_class, changed, .. } = sought;
        let mut sought = Sought { classes, font_classes, one_class, changed, ..Sought::new(&new, &have.prefixes) };
        each_form(s, &stays, MAX_FORM_WORK, |form| sought.look(form))?;
        shared_there = sought.leave_parts_out(&mut new, &mut known);
    } else if on_same != OnSame::Ask || same.is_empty() {
        sought.leave_parts_out(&mut new, &mut known);
    }
    let missing = missing_glyphs(s, &new)?;
    Ok(Met { new, known, masters_skipped, same, same_classes, shared_there, left_out, missing })
}

/// The tags of the features that are turned off in the font.
fn switched_off(same: &[SameTag]) -> HashSet<String> {
    same.iter().filter(|one| one.off).map(|one| one.tag.clone()).collect()
}

/// Puts the entries of `list` from `had` on, which an import added, in the place of the first entry before them with the same
/// tag that is turned on, and takes the others with that tag out. The tags `blocks` are those of the file whose code stands in
/// shared code: their entries go too. What is turned off stays, and says nothing of a tag, but for the tags `off`, which the
/// font has turned off altogether: there it goes. Gives the tags; the entries of other tags stay at the end.
fn put_in_place(list: &mut Vec<Snippet>, had: usize, blocks: &[String], off: &HashSet<String>) -> Vec<String> {
    let added = list.split_off(had.min(list.len()));
    let counts = |entry: &Snippet| !entry.disabled || off.contains(&entry.name);
    let mut left: HashSet<String> = list.iter().filter(|entry| counts(entry)).map(|entry| entry.name.clone()).collect();
    let coming = added.iter().filter(|entry| counts(entry)).map(|entry| &entry.name).chain(blocks);
    let order: Vec<String> = coming.filter(|tag| left.remove(*tag)).cloned().collect();
    let replaced: HashSet<&String> = order.iter().collect();
    let (instead, new): (Vec<Snippet>, Vec<Snippet>) = added.into_iter().partition(|entry| replaced.contains(&entry.name));
    let mut by_tag: HashMap<String, Vec<Snippet>> = HashMap::new();
    for entry in instead {
        by_tag.entry(entry.name.clone()).or_default().push(entry);
    }
    let mut out = Vec::with_capacity(list.len() + new.len());
    for entry in list.drain(..) {
        if !counts(&entry) || !replaced.contains(&entry.name) {
            out.push(entry);
        } else if let Some(entries) = by_tag.remove(&entry.name) {
            out.extend(entries);
        }
    }
    out.extend(new);
    *list = out;
    order
}

/// Puts each class of `new` that is one of `names` in the place of the font's class of that name in `list`. One that the file
/// has again gets a number, as elsewhere. Gives the names, and the classes that got a number.
fn put_classes_in_place(list: &mut Vec<Snippet>, new: &mut Vec<Snippet>, names: &HashSet<&str>) -> (Vec<String>, Vec<Value>) {
    let mut taken: HashSet<String> = list.iter().chain(new.iter()).map(|class| class.name.clone()).collect();
    let (mut placed, mut renamed, mut next) = (Vec::new(), Vec::new(), HashMap::new());
    let mut instead: HashMap<String, Snippet> = HashMap::new();
    let mut rest = Vec::with_capacity(new.len());
    for mut class in new.drain(..) {
        if !names.contains(class.name.as_str()) {
            rest.push(class);
        } else if instead.contains_key(&class.name) {
            let name = unique(&class.name, &taken, &mut next);
            if renamed.len() < MAX_REPORTED {
                renamed.push(json!({"kind": "class", "from": class.name, "to": name}));
            }
            taken.insert(name.clone());
            class.name = name;
            rest.push(class);
        } else {
            placed.push(class.name.clone());
            instead.insert(class.name.clone(), class);
        }
    }
    *new = rest;
    let mut there = HashSet::new();
    list.retain_mut(|class| {
        let Some(other) = instead.get(&class.name) else { return true };
        let first = there.insert(class.name.clone());
        *class = other.clone();
        first
    });
    (placed, renamed)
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

/// The text to import: a file's, with its includes inlined, or `text` as given.
struct ImportText {
    text: String,
    source: &'static str,
    /// The files read, and which stretch of the text is from which.
    files: Vec<String>,
    stretches: Vec<Stretch>,
    /// The includes left as written.
    unresolved: Vec<String>,
}

fn import_text(p: &Params) -> Result<ImportText> {
    match (p.opt_str("file")?, p.opt_str("text")?) {
        (Some(file), None) => {
            if file.trim().is_empty() {
                return Err(p.bad("`file` is empty: choose a feature file"));
            }
            let (text, files, stretches) = read_file(p, file)?;
            Ok(ImportText { text, source: "file", files, stretches, unresolved: Vec::new() })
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
            Ok(ImportText { text: text.to_string(), source: "text", files: Vec::new(), stretches: Vec::new(), unresolved })
        }
        (None, None) => Err(p.bad("give `file` or `text`")),
        _ => Err(p.bad("give `file` or `text`, not both")),
    }
}

fn read_file(p: &Params, file: &str) -> Result<(String, Vec<String>, Vec<Stretch>)> {
    let path = std::path::Path::new(file);
    let text = read_text(path, MAX_TEXT_BYTES).map_err(|e| p.bad(e))?;
    if let Some(why) = other_text(&text) {
        return Err(p.bad(why));
    }
    let canonical = canonical(path).map_err(|e| p.bad(format!("cannot open {}: {e}", path.display())))?;
    let root = canonical.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let mut inliner = Inliner::beside(root.clone());
    inliner.stretches = Some(Vec::new());
    let mut out = String::new();
    inliner.inline(&text, &root, 0, &mut out).map_err(|e| p.bad(e))?;
    Ok((out, inliner.files, inliner.stretches.unwrap_or_default()))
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
    let ImportText { text, source, files, stretches, unresolved } = import_text(&p)?;
    let (on_missing, on_same) = (on_missing_glyphs(&p, "keep")?, on_same(&p, "onSameTag", OnSame::Add)?);
    let on_class = self::on_same(&p, "onSameClass", OnSame::Add)?;
    let new = entries_of(&text).map_err(|e| p.bad(e))?;
    if new.is_empty() {
        return Err(p.bad("the file holds no feature code"));
    }
    let unread = unread(s, &text, &new, &stretches)?;
    let unread_listed: Vec<Value> = unread.iter().take(MAX_REPORTED).map(UnreadLine::json).collect();
    let met = meet(s, new, on_same, on_class)?;
    let Met { mut new, known, masters_skipped, same, same_classes, shared_there, left_out: tags_left_out, missing } = met;
    let classes_listed: Vec<Value> = same_classes.iter().take(MAX_REPORTED).map(SameClass::json).collect();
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
    let asks = [(on_same, same.is_empty()), (on_class, same_classes.is_empty())].contains(&(OnSame::Ask, false));
    if asks || (on_missing == "ask" && !missing.is_empty()) {
        let mut reply = json!({
            "source": source,
            "includes": files,
            "missingGlyphs": listed,
            "missingCount": missing.len(),
            "sameTags": same_listed,
            "sameClasses": classes_listed,
            "unread": unread_listed,
            "unreadCount": unread.len(),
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
    let off = switched_off(&same);
    let (mut added, replaced, placed) = s.edit("Import Features", |font| {
        let features = std::sync::Arc::make_mut(&mut font.features);
        let have = features.prefixes.len() + features.classes.len() + features.features.len();
        if have.saturating_add(count) > MAX_ENTRIES {
            return Err(p.bad(format!("the font would hold more than {MAX_ENTRIES} prefixes, classes and features")));
        }
        let had = features.features.len();
        let (placed, numbered) = if on_class == OnSame::Replace {
            let names = same_classes.iter().map(|one| one.name.as_str()).collect();
            put_classes_in_place(&mut features.classes, &mut new.classes, &names)
        } else {
            Default::default()
        };
        let mut added = add_entries(features, new);
        added.renamed.splice(..0, numbered);
        let replaced = if on_same == OnSame::Replace { put_in_place(&mut features.features, had, &blocks, &off) } else { Vec::new() };
        Ok((added, replaced, placed))
    })?;
    let twice = same.iter().filter(|one| coming.contains(&one.tag) && !one.off && (one.shared_code || on_same != OnSame::Replace));
    added.shared_tags = twice.take(MAX_REPORTED).map(|one| one.tag.clone()).collect();
    let languages: Vec<String> = known.languages.into_iter().chain(added.languages).take(MAX_REPORTED).collect();
    let [prefixes, classes, features] = added.counts;
    let classes = classes.saturating_add(placed.len());
    let class_names: Vec<&String> = placed.iter().chain(&added.classes).take(MAX_REPORTED).collect();
    let classes_left_out: Vec<&String> =
        same_classes.iter().filter(|one| on_class == OnSame::LeaveOut && !one.off).take(MAX_REPORTED).map(|one| &one.name).collect();
    let mut reply = json!({
        "source": source,
        "prefixes": added.prefixes,
        "classes": class_names,
        "features": added.features,
        "counts": {"prefixes": prefixes, "classes": classes, "features": features},
        "renamed": added.renamed,
        "sameTags": same_listed,
        "replaced": replaced.iter().take(MAX_REPORTED).collect::<Vec<_>>(),
        "sharedTags": added.shared_tags,
        "tagsLeftOut": tags_left_out,
        "sameClasses": classes_listed,
        "classesReplaced": placed.iter().take(MAX_REPORTED).collect::<Vec<_>>(),
        "classesLeftOut": classes_left_out,
        "unread": unread_listed,
        "unreadCount": unread.len(),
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
            if p.bool_or("kerning", false)? {
                let own = font.features.features.iter().any(|e| !e.disabled && matches!(e.name.as_str(), "kern" | "vkrn"));
                let (kern, _, _, left_out) = kern_feature_text(font, &master);
                let mut classes = kern.lines().filter(|line| line.starts_with('@')).filter_map(|line| line.split_once(" = "));
                if own {
                    warnings.push("the font has a kern feature of its own, so the pairs of its kerning were not added".into());
                } else if let Some((class, _)) = classes.find(|(class, _)| text.contains(&format!("{class} = "))) {
                    warnings.push(format!("the pairs of the kerning were not added: the code has a class {class} of its own"));
                } else {
                    text = [text.trim_end(), kern.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n");
                    warnings.extend(left_out);
                }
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
    use glyphcraft_engine::Session;

    #[test]
    fn the_split_keeps_unrecognised_statements_in_prefixes() {
        let text = "languagesystem DFLT dflt;\n\n@Upper = [A B\n  C];\n@Alias = @Upper;\n@Bad = [a] [b];\n\nlookup L1 {\n  sub a by b;\n} L1;\n\nfeature liga { sub f i by f_i; } liga;\nfeature calt useExtension {\n  sub a by b;\n} calt;\n# Prefix: Tail\nanon TEST {\n } } x ;\n} TEST;\nfeature ss01 {\n  featureNames { name \"Alt\"; };\n  sub a by a.ss01;\n} ss01;\n";
        let (f, _) = split(text).unwrap();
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
