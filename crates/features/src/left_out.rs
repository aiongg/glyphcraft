//! The glyphs of a source that a font is made without. A compile is told of them, and its layout tables
//! lose them ([`with_left_out`]); when they leave the source, the feature code loses the rules that need
//! them ([`take_out`], by [`glyphcraft_fea::left_out_rules`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use glyphcraft_fea::{Cut, Diagnostic, GlyphOrder, LOOKUP_END, LeftOutGlyph, Limits, SourceCode, VirtualFiles};
use glyphcraft_model::cid::CidFont;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Glyph, Snippet, is_ufo_family};

use crate::MAX_ENTRY_BYTES;
use crate::assemble::{MORX_PREFIX, ROOT_FILE, entry_path};
use crate::glyph_refs::{Kind, tokenize};
use crate::params::compatibility_mode;
use crate::source_map::{EntryDiagnostic, EntryKind, EntryRef};

/// Most characters of a rule a report quotes.
const MAX_QUOTED: usize = 160;

/// The production name the code may call `glyph` by, as the compiler takes it: a UFO has only
/// those it states.
pub(crate) fn production_name(font: &Font, data: Option<&GlyphData>, glyph: &Glyph) -> Option<String> {
    let stated = glyph.info.production.clone().filter(|p| !p.is_empty());
    let data = data.filter(|_| !is_ufo_family(font.source.format));
    stated.or_else(|| data.map(|data| data.production_name(&glyph.name, &glyph.unicodes)))
}

/// `order`, a font's glyphs, with the glyphs of its source `font` that are not among them: the code may
/// name them, and the tables made of it have none of them. `renamed` gives the glyphs of `font` that have
/// another name in the font and its code, by the source's name.
pub fn with_left_out(order: GlyphOrder, font: &Font, data: Option<&GlyphData>, renamed: &BTreeMap<String, String>) -> GlyphOrder {
    let called = |g: &Glyph| renamed.get(&g.name).unwrap_or(&g.name).clone();
    let glyphs = font.glyphs.iter().map(|g| &**g);
    let left: Vec<(&Glyph, String)> = glyphs.map(|g| (g, called(g))).filter(|(_, name)| !order.has_name(name)).collect();
    if left.is_empty() {
        return order;
    }
    // A CID map that cannot be read is reported where it is needed.
    let cid = CidFont::read(font).ok().flatten();
    let cids = cid.as_ref().map(CidFont::cid_map).unwrap_or_default();
    let glyphs: Vec<LeftOutGlyph> = left
        .into_iter()
        .map(|(g, name)| {
            // A production name stays with the name.
            let named = if name == g.name { Some(g) } else { font.glyph(&name).map(|g| &**g) };
            LeftOutGlyph { production_name: named.and_then(|g| production_name(font, data, g)), cid: cids.get(g.name.as_str()).copied(), name }
        })
        .collect();
    order.with_left_out(glyphs)
}

/// `found` with one error for each name that no glyph has: at the first place, with the name and
/// how many places use it.
pub fn one_per_name(found: Vec<EntryDiagnostic>) -> Vec<EntryDiagnostic> {
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<EntryDiagnostic> = Vec::with_capacity(found.len());
    let unknown =
        |d: &Diagnostic| d.glyph.clone().filter(|_| d.message == Diagnostic::NO_GLYPH).map(|name| name.trim_start_matches('\\').to_string());
    for d in found {
        if let Some(name) = unknown(&d.diagnostic) {
            let count = places.entry(name).or_default();
            *count = count.saturating_add(1);
            if *count > 1 {
                continue;
            }
        }
        out.push(d);
    }
    for d in &mut out {
        let Some(name) = unknown(&d.diagnostic) else { continue };
        let count = places.get(&name).copied().unwrap_or(1);
        let more = if count > 1 { format!(", in {count} places") } else { String::new() };
        d.diagnostic.message = format!("{}: {name}{more}", Diagnostic::NO_GLYPH);
    }
    out
}

/// The feature code of a font without some glyphs.
#[derive(Clone, Debug, PartialEq)]
pub struct TakenOut {
    pub features: Features,
    /// The rules it no longer has.
    pub rules: Vec<TakenRule>,
}

/// A rule taken out of the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakenRule {
    /// "feature `liga`, line 2".
    pub place: String,
    /// The rule on one line.
    pub rule: String,
}

/// The feature code of `font` without what needs one of `gone`, in the entries written by hand, those
/// that are off among them. An entry of which nothing is left goes. What the glyphs' names do inside
/// `$…` tokens, included files and instance parameters stays. The rules left keep to the lookups that a font
/// of the default master puts them in ([`compatibility_mode`]). `Err` says why the code cannot be read.
pub fn take_out(font: &Font, data: Option<&GlyphData>, gone: &HashSet<&str>) -> Result<TakenOut, String> {
    let shaped = crate::large::shaped_with(font, data, &font.features);
    let holds = |g: &Glyph| !gone.contains(g.name.as_str()) && shaped.as_ref().is_none_or(|names| names.contains(&g.name));
    let kept: Vec<&Glyph> = font.glyphs.iter().map(|g| &**g).filter(|g| holds(g)).collect();
    let mut names: Vec<String> = kept.iter().map(|g| g.name.clone()).collect();
    if !names.iter().any(|name| name == ".notdef") {
        names.insert(0, ".notdef".into());
    }
    let productions: Vec<(&str, String)> = kept.iter().filter_map(|g| Some((g.name.as_str(), production_name(font, data, g)?))).collect();
    let order = GlyphOrder::new(names).map_err(|d| d.message)?.with_production_names(productions.iter().map(|(name, p)| (*name, p.as_str())));
    let order = with_left_out(order, font, data, &BTreeMap::new());

    let bare = Font { glyphs: Default::default(), ..font.clone() };
    let apart = bare.default_target().and_then(|target| bare.resolve(&target)).is_ok_and(|font| compatibility_mode(&font.params));
    let code = &font.features;
    let on = pieces(code, false)?;
    let off = pieces(code, true)?;
    // The entries that are on are read as they are compiled, without the others: one that is off keeps no
    // language, no feature `aalt` names and no class. Those that are off are read behind them, for themselves
    // alone, so that a class of theirs stands in for no other's.
    // The names of lookups that are written are new among all entries, also those of the other reading.
    let mut reserved: HashSet<String> = on.iter().chain(&off).flat_map(|piece| lookup_ends(&piece.entry.code)).collect();
    let mut cut = cut_of(&[&on], &order, apart, &reserved)?;
    if !off.is_empty() {
        let paths: HashSet<&str> = off.iter().map(|piece| piece.path.as_str()).collect();
        reserved.extend(cut.edits.iter().flat_map(|(_, edits)| edits).flat_map(|(_, with)| lookup_ends(with)));
        let behind = cut_of(&[&on, &off], &order, apart, &reserved)?;
        cut.edits.extend(behind.edits.into_iter().filter(|(path, _)| paths.contains(path.as_str())));
        cut.rules.extend(behind.rules.into_iter().filter(|rule| paths.contains(rule.file.as_str())));
    }

    // Automatic entries are written anew without the glyphs.
    let by_hand: HashMap<&str, &Piece<'_>> = on.iter().chain(&off).filter(|p| !p.entry.automatic).map(|p| (p.path.as_str(), p)).collect();
    let rules = cut.rules.iter().filter_map(|rule| Some(by_hand.get(rule.file.as_str())?.rule(rule.span.clone()))).collect();
    let mut features: Features = (**code).clone();
    let mut empty: HashSet<EntryRef> = HashSet::new();
    for (path, edits) in &cut.edits {
        let Some(piece) = by_hand.get(path.as_str()) else { continue };
        let code = rewritten(&piece.entry.code, piece.head, edits);
        if tokenize(&code).is_empty() {
            empty.insert(piece.at);
        } else if let Some(entry) = group(&mut features, piece.at.kind).get_mut(piece.at.index) {
            entry.code = code;
        }
    }
    for kind in [EntryKind::Class, EntryKind::Prefix, EntryKind::Feature] {
        let mut index = 0usize;
        group(&mut features, kind).retain(|_| {
            let at = EntryRef { kind, index };
            index = index.saturating_add(1);
            !empty.contains(&at)
        });
    }
    Ok(TakenOut { features, rules })
}

/// The entries of `code` that are on, or off, in the order they are compiled in.
fn pieces(code: &Features, off: bool) -> Result<Vec<Piece<'_>>, String> {
    let groups = [(EntryKind::Class, &code.classes), (EntryKind::Prefix, &code.prefixes), (EntryKind::Feature, &code.features)];
    let mut out = Vec::new();
    for (kind, list) in groups {
        for (index, entry) in list.iter().enumerate().filter(|(_, e)| e.disabled == off && !(kind == EntryKind::Prefix && e.name == MORX_PREFIX)) {
            if entry.code.len() > MAX_ENTRY_BYTES {
                return Err(format!("the code of `{}` is too long", entry.name));
            }
            out.push(Piece::new(EntryRef { kind, index }, entry));
        }
    }
    Ok(out)
}

/// The words of `code` that may be the names of lookup blocks an earlier removal wrote.
fn lookup_ends(code: &str) -> impl Iterator<Item = String> + '_ {
    let words = code.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')));
    words.filter(|word| word.starts_with(LOOKUP_END)).map(String::from)
}

/// What the code of the entries in `lists` loses, read as one file; `apart` with a lookup for each type of rule.
/// No lookup gets one of the names `reserved`.
fn cut_of(lists: &[&[Piece<'_>]], order: &GlyphOrder, apart: bool, reserved: &HashSet<String>) -> Result<Cut, String> {
    let pieces = || lists.iter().copied().flatten();
    let root: Vec<String> = pieces().map(|piece| format!("include({});", piece.path)).collect();
    let mut files = VirtualFiles::new(ROOT_FILE, &root.join("\n")).map_err(|d| d.message)?;
    for piece in pieces() {
        files.insert(&piece.path, &piece.text).map_err(|d| d.message)?;
    }
    let code = SourceCode {
        remade: pieces().filter(|piece| piece.entry.automatic).map(|piece| piece.path.as_str()).collect(),
        written: pieces().map(|piece| (piece.path.as_str(), piece.written.as_str())).collect(),
        reserved: reserved.clone(),
    };
    glyphcraft_fea::left_out_rules(&files, order, &Limits::default(), apart, &code)
        .map_err(|found| found.into_iter().next().map(|d| d.message).unwrap_or_default())
}

fn group(features: &mut Features, kind: EntryKind) -> &mut Vec<Snippet> {
    match kind {
        EntryKind::Prefix => &mut features.prefixes,
        EntryKind::Class => &mut features.classes,
        EntryKind::Feature => &mut features.features,
    }
}

/// An entry as a statement of its own.
struct Piece<'a> {
    at: EntryRef,
    entry: &'a Snippet,
    path: String,
    /// The entry's code between its head and tail, its tokens masked.
    text: String,
    /// The same with the tokens, which are as long.
    written: String,
    /// The bytes of `text` before the entry's code.
    head: usize,
}

impl<'a> Piece<'a> {
    fn new(at: EntryRef, entry: &'a Snippet) -> Self {
        let name = entry.name.strip_prefix('@').unwrap_or(&entry.name);
        let (head, tail) = match at.kind {
            EntryKind::Class => (format!("@{name} = [ "), "\n];".to_string()),
            EntryKind::Prefix => (String::new(), String::new()),
            EntryKind::Feature => (format!("feature {name} {{\n"), format!("\n}} {name};")),
        };
        let whole = |code: &str| format!("{head}{code}{tail}");
        Self { at, entry, path: entry_path(at), text: whole(&masked(&entry.code)), written: whole(&entry.code), head: head.len() }
    }

    fn rule(&self, span: Range<usize>) -> TakenRule {
        let code = &self.entry.code;
        let (start, end) = (span.start.saturating_sub(self.head), span.end.saturating_sub(self.head));
        let line = code.get(..start).map_or(1, |before| before.matches('\n').count().saturating_add(1));
        let rule = code.get(start..end).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let kind = match self.at.kind {
            EntryKind::Prefix => "prefix",
            EntryKind::Class => "class",
            EntryKind::Feature => "feature",
        };
        TakenRule { place: format!("{kind} `{}`, line {line}", self.entry.name), rule: rule.chars().take(MAX_QUOTED).collect() }
    }
}

/// `code` with each `$…` token as one word of the same length, which the pass over the rules leaves
/// alone.
fn masked(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut copied = 0usize;
    for token in tokenize(code).iter().filter(|t| t.kind == Kind::Token) {
        out.push_str(code.get(copied..token.start).unwrap_or_default());
        out.push('$');
        out.push_str(&"_".repeat(token.end.saturating_sub(token.start).saturating_sub(1)));
        copied = token.end;
    }
    out.push_str(code.get(copied..).unwrap_or_default());
    out
}

/// `code` with `edits` made, whose places count from `head` bytes before it.
fn rewritten(code: &str, head: usize, edits: &[(Range<usize>, String)]) -> String {
    let mut out = String::with_capacity(code.len());
    let mut copied = 0usize;
    for (range, with) in edits {
        let at = |pos: usize| pos.saturating_sub(head).min(code.len());
        let range = at(range.start)..at(range.end);
        let (range, with) = if with.trim().is_empty() { tidy(code, range) } else { (range, with.as_str()) };
        let start = range.start.max(copied);
        out.push_str(code.get(copied..start).unwrap_or_default());
        out.push_str(with);
        copied = range.end.max(start);
    }
    out.push_str(code.get(copied..).unwrap_or_default());
    out
}

/// What to take out with `range` so that no empty line and no double space is left, and what to
/// write there.
fn tidy(code: &str, range: Range<usize>) -> (Range<usize>, &'static str) {
    let blank = [' ', '\t'];
    let before = code.get(..range.start).unwrap_or_default().trim_end_matches(blank);
    let rest = code.get(range.end..).unwrap_or_default();
    let behind = rest.trim_start_matches(blank);
    let end = code.len().saturating_sub(behind.len());
    let line_break = ["\r\n", "\n", "\r"].into_iter().find(|b| behind.starts_with(b));
    let ends_line = behind.is_empty() || line_break.is_some();
    match (before.is_empty() || before.ends_with(['\n', '\r']), ends_line) {
        (true, true) => match line_break {
            Some(line_break) => (before.len()..end.saturating_add(line_break.len()), ""),
            // The last line goes with the line break before it.
            None => (before.strip_suffix('\n').map_or(before, |b| b.strip_suffix('\r').unwrap_or(b)).len()..end, ""),
        },
        (true, false) => (range.start..end, ""),
        (false, true) => (before.len()..end, ""),
        (false, false) if before.ends_with('[') || behind.starts_with([']', ';', ',']) => (before.len()..end, ""),
        (false, false) => (before.len()..end, " "),
    }
}

#[cfg(test)]
#[path = "left_out_tests.rs"]
mod tests;
