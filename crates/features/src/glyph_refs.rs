//! The glyph names feature code holds: where they are, which of them a font lacks, and the code
//! with glyphs renamed (`check.layout.undefinedGlyphInFeatures`, `font.renameGlyphs`).
//!
//! The code is read as tokens, not compiled, so code that would not compile is read as far as its
//! tokens allow. A glyph name is:
//! - a member of a `[…]` class, of a class definition or of a class entry of the source, and both
//!   ends of a range there;
//! - a bare word of a rule (substitution, positioning, `ignore`, `markClass`, ligature carets,
//!   `Attach`);
//! - the glyph of a `VertOriginY` or `VertAdvanceY` statement.
//!
//! Tags, lookup names, keywords, numbers, class names, CIDs (`\123`), strings, comments,
//! anonymous blocks and `$…` tokens are not. Included files are not read.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use glyphcraft_model::{Font, Snippet};

use crate::{MAX_ENTRIES, MAX_ENTRY_BYTES};

/// Most glyph names the ranges of one run are expanded to.
pub const MAX_RANGE_NAMES: usize = 1_000_000;
/// Longest word read as a range written without spaces: two names of 63 characters, the most a
/// feature file allows, and room to spare. Trying each hyphen of a longer word costs the square of
/// its length.
const MAX_RANGE_WORD: usize = 256;
/// Most undefined names [`undefined_glyphs`] returns.
pub const MAX_UNDEFINED: usize = 10_000;

/// Statements whose bare words are glyph names.
pub const RULES: [&str; 13] = [
    "sub",
    "substitute",
    "rsub",
    "reversesub",
    "pos",
    "position",
    "enum",
    "enumerate",
    "ignore",
    "markClass",
    "LigatureCaretByPos",
    "LigatureCaretByIndex",
    "Attach",
];

/// Words of a rule that are never glyph names.
pub const KEYWORDS: [&str; 11] = ["by", "from", "NULL", "mark", "base", "ligature", "ligComponent", "cursive", "anchor", "lookup", "useExtension"];

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A glyph name, keyword, number, tag or range; a leading `\` is part of the token.
    Word,
    /// `@name`.
    Class,
    /// `$…`: a glyph or value token the compiler expands.
    Token,
    /// A quoted string.
    Str,
    /// One of `; { } [ ] ( ) < > ' , =`.
    Punct(u8),
}

/// A token and its byte range.
#[derive(Clone, Copy, Debug)]
pub struct Tok {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

/// What a piece of code is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Statements: a prefix or a feature.
    Statements,
    /// The members of a class, without brackets: a class entry of the source.
    Members,
}

/// A place in code that names glyphs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mention {
    /// One name, without its leading `\`.
    Name { name: String, span: Range<usize> },
    /// A range, written `first-last` or (`spaced`) `first - last`.
    Range { first: String, last: String, spaced: bool, span: Range<usize> },
}

/// The text of a token.
pub fn text<'c>(code: &'c str, t: &Tok) -> &'c str {
    code.get(t.start..t.end).unwrap_or_default()
}

/// The index of the `]` that closes the `[` at `open`.
pub fn close_of(toks: &[Tok], open: usize) -> Option<usize> {
    toks.iter().skip(open + 1).position(|t| t.kind == Kind::Punct(b']')).map(|p| open + 1 + p)
}

/// A glyph name as feature code writes it: escaped when it would read as a keyword.
pub fn name_text(n: &str) -> String {
    if KEYWORDS.contains(&n) || RULES.contains(&n) { format!("\\{n}") } else { n.to_string() }
}

/// Bytes that end a word.
fn delimiter(b: u8) -> bool {
    b.is_ascii_whitespace() || b"#\";{}[]()<>',=@$".contains(&b)
}

/// The end of the word that runs from `i`. Every delimiter is ASCII, so the end is on a
/// character boundary.
fn word_end(bytes: &[u8], i: usize) -> usize {
    bytes.iter().skip(i).position(|&c| delimiter(c)).map_or(bytes.len(), |p| i + p)
}

/// The tokens of `code`; spaces, comments and anonymous blocks are left out.
pub fn tokenize(code: &str) -> Vec<Tok> {
    let bytes = code.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let start = i;
        let kind = match b {
            b if b.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'#' => {
                i = bytes.iter().skip(i).position(|&c| c == b'\n').map_or(bytes.len(), |p| i + p);
                continue;
            }
            b'"' => {
                i = bytes.iter().skip(i + 1).position(|&c| c == b'"').map_or(bytes.len(), |p| i + 1 + p + 1);
                Kind::Str
            }
            b'$' => {
                i += 1;
                match bytes.get(i) {
                    Some(&open @ (b'[' | b'{')) => {
                        let close = if open == b'[' { b']' } else { b'}' };
                        let mut depth = 0usize;
                        while let Some(&c) = bytes.get(i) {
                            i += 1;
                            if c == open {
                                depth += 1;
                            } else if c == close {
                                depth = depth.saturating_sub(1);
                                if depth == 0 {
                                    break;
                                }
                            }
                        }
                    }
                    _ => i = word_end(bytes, i),
                }
                Kind::Token
            }
            b'@' => {
                i = word_end(bytes, i + 1);
                Kind::Class
            }
            b';' | b'{' | b'}' | b'[' | b']' | b'(' | b')' | b'<' | b'>' | b'\'' | b',' | b'=' => {
                i += 1;
                Kind::Punct(b)
            }
            _ => {
                i = word_end(bytes, i + 1);
                if matches!(code.get(start..i), Some("anon" | "anonymous"))
                    && let Some(block) = glyphcraft_fea::anonymous_block(code, start)
                {
                    i = block.end.max(i);
                    continue;
                }
                Kind::Word
            }
        };
        toks.push(Tok { kind, start, end: i.min(bytes.len()) });
    }
    toks
}

/// Every place of `code` that names glyphs, in code order. `known` says whether the font has a
/// glyph of that name: it tells a name with a hyphen from a range.
pub fn mentions(code: &str, form: Form, known: &dyn Fn(&str) -> bool) -> Vec<Mention> {
    let toks = tokenize(code);
    let mut out = Vec::new();
    match form {
        Form::Members => {
            let mut i = 0;
            while i < toks.len() {
                i += member(code, &toks, i, known, &mut out);
            }
        }
        Form::Statements => {
            for stmt in toks.split(|t| matches!(t.kind, Kind::Punct(b';' | b'{' | b'}'))) {
                statement(code, stmt, known, &mut out);
            }
        }
    }
    out
}

/// The names of one statement, without its `;`.
fn statement(code: &str, stmt: &[Tok], known: &dyn Fn(&str) -> bool, out: &mut Vec<Mention>) {
    let Some(first) = stmt.first() else { return };
    let head = text(code, first);
    let definition = first.kind == Kind::Class && stmt.get(1).is_some_and(|t| t.kind == Kind::Punct(b'='));
    let rule = first.kind == Kind::Word && (RULES.contains(&head) || head == "LigatureCaretByDev");
    let vertical = first.kind == Kind::Word && matches!(head, "VertOriginY" | "VertAdvanceY");
    let mut brackets = 0usize;
    let mut nesting = 0usize;
    let mut after_lookup = false;
    let mut i = 1;
    while let Some(t) = stmt.get(i) {
        match t.kind {
            Kind::Punct(b'<' | b'(') => nesting += 1,
            Kind::Punct(b'>' | b')') => nesting = nesting.saturating_sub(1),
            _ if nesting > 0 => {}
            Kind::Punct(b'[') => brackets += 1,
            Kind::Punct(b']') => brackets = brackets.saturating_sub(1),
            Kind::Word if brackets > 0 || (definition && i >= 2) => {
                i += member(code, stmt, i, known, out);
                continue;
            }
            Kind::Word if vertical && i == 1 => name(code, t, known, out),
            Kind::Word if rule => {
                let word = text(code, t);
                // `enum pos …`, `ignore sub …`.
                let second = i == 1 && matches!(head, "enum" | "enumerate" | "ignore") && matches!(word, "sub" | "substitute" | "pos" | "position");
                if after_lookup {
                    after_lookup = false;
                } else if word == "lookup" {
                    after_lookup = true;
                } else if !second && !KEYWORDS.contains(&word) {
                    name(code, t, known, out);
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Whether a word can be a glyph name: not a number, a CID or a lone sign.
fn is_name(word: &str, known: &dyn Fn(&str) -> bool) -> bool {
    match word.strip_prefix('\\') {
        Some(rest) => rest.starts_with(|c: char| !c.is_ascii_digit()),
        None => word.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '.') || known(word),
    }
}

/// A word that stands for one glyph.
fn name(code: &str, t: &Tok, known: &dyn Fn(&str) -> bool, out: &mut Vec<Mention>) {
    let word = text(code, t);
    if is_name(word, known) {
        out.push(Mention::Name { name: word.trim_start_matches('\\').to_string(), span: t.start..t.end });
    }
}

/// The class member at `toks[i]`; returns how many tokens it took.
fn member(code: &str, toks: &[Tok], i: usize, known: &dyn Fn(&str) -> bool, out: &mut Vec<Mention>) -> usize {
    let Some(t) = toks.get(i).filter(|t| t.kind == Kind::Word) else { return 1 };
    let word = text(code, t);
    if !is_name(word, known) {
        return 1;
    }
    let bare = word.trim_start_matches('\\');
    // `a - z`: a range written with spaces.
    if let (Some(dash), Some(end)) = (toks.get(i + 1), toks.get(i + 2))
        && dash.kind == Kind::Word
        && text(code, dash) == "-"
        && end.kind == Kind::Word
    {
        let last = text(code, end).trim_start_matches('\\');
        out.push(Mention::Range { first: bare.to_string(), last: last.to_string(), spaced: true, span: t.start..end.end });
        return 3;
    }
    if !known(bare) && bare.len() <= MAX_RANGE_WORD {
        let splits = || bare.match_indices('-').filter_map(|(at, _)| Some((bare.get(..at)?, bare.get(at + 1..)?)));
        let split = splits().find(|(a, b)| known(a) && known(b)).or_else(|| splits().find(|(a, b)| glyphcraft_fea::glyph_range(a, b).is_some()));
        if let Some((a, b)) = split {
            out.push(Mention::Range { first: a.to_string(), last: b.to_string(), spaced: false, span: t.start..t.end });
            return 1;
        }
    }
    name(code, t, known, out);
    1
}

/// A range as far as the budget lets it be read.
enum Expanded {
    Names(Vec<String>),
    /// The two ends make no range.
    NoRange,
    /// The run's ranges hold more than [`MAX_RANGE_NAMES`] names.
    OverBudget,
}

/// The names of the range from `first` to `last`. Once the budget is spent nothing more is
/// expanded.
fn expand(first: &str, last: &str, budget: &mut usize) -> Expanded {
    if *budget == 0 {
        return Expanded::OverBudget;
    }
    let Some(names) = glyphcraft_fea::glyph_range(first, last) else { return Expanded::NoRange };
    match budget.checked_sub(names.len()) {
        Some(left) => {
            *budget = left;
            Expanded::Names(names.collect())
        }
        None => {
            *budget = 0;
            Expanded::OverBudget
        }
    }
}

/// A name the feature code uses that the compiled font will not have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undefined {
    pub name: String,
    /// `prefix`, `class` or `feature`.
    pub kind: &'static str,
    /// The entry's name.
    pub entry: String,
    /// The line of the entry's code, from 1: where the entry first names it.
    pub line: usize,
    /// The source has the glyph, but it does not export.
    pub not_exported: bool,
}

/// The enabled entries of the source's feature code, with their kind and form.
fn entries(font: &Font) -> impl Iterator<Item = (&'static str, Form, &Snippet)> {
    let f = &font.features;
    let prefixes = f.prefixes.iter().map(|s| ("prefix", Form::Statements, s));
    let classes = f.classes.iter().map(|s| ("class", Form::Members, s));
    let features = f.features.iter().map(|s| ("feature", Form::Statements, s));
    prefixes.chain(classes).chain(features)
}

/// The glyphs the enabled feature code names that the font lacks or does not export, once for
/// each name and entry, at most [`MAX_UNDEFINED`]. `.notdef` is never one: the compiler adds it.
/// `Err` says why part of the code was not read.
pub fn undefined_glyphs(font: &Font) -> Result<Vec<Undefined>, String> {
    let export: HashMap<&str, bool> = font.glyphs.iter().map(|g| (g.name.as_str(), g.export)).collect();
    let known = |n: &str| export.contains_key(n);
    let mut budget = MAX_RANGE_NAMES;
    let mut out: Vec<Undefined> = Vec::new();
    for (index, (kind, form, s)) in entries(font).enumerate() {
        if s.disabled {
            continue;
        }
        if index >= MAX_ENTRIES || s.code.len() > MAX_ENTRY_BYTES {
            return Err(format!("the feature code is too large to read ({kind} `{}`)", s.name));
        }
        let mut seen: HashSet<String> = HashSet::new();
        let (mut at, mut line) = (0, 1);
        for m in mentions(&s.code, form, &known) {
            let (names, start) = match m {
                Mention::Name { name, span } => (vec![name], span.start),
                Mention::Range { first, last, span, .. } => match expand(&first, &last, &mut budget) {
                    Expanded::Names(names) => (names, span.start),
                    Expanded::NoRange => (vec![first, last], span.start),
                    Expanded::OverBudget => return Err(format!("the ranges of the feature code hold more than {MAX_RANGE_NAMES} names")),
                },
            };
            line += s.code.get(at..start).map_or(0, |c| c.matches('\n').count());
            at = start;
            for name in names {
                let found = export.get(name.as_str()).copied();
                if found == Some(true) || name == ".notdef" || !seen.insert(name.clone()) {
                    continue;
                }
                if out.len() >= MAX_UNDEFINED {
                    return Ok(out);
                }
                out.push(Undefined { name, kind, entry: s.name.clone(), line, not_exported: found.is_some() });
            }
        }
    }
    Ok(out)
}

/// Feature code after a rename.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rewritten {
    /// The new code; `None` when nothing changed.
    pub code: Option<String>,
    /// Old names the code may still use: in a `${…}` or `$[…]` token, in code too large to read
    /// or whose ranges are too large to expand, or where the new name cannot be written in feature
    /// code. Each once.
    pub still_used: Vec<String>,
}

/// Renames glyphs in pieces of code. `known` holds every glyph name before the rename.
pub struct Renamer<'a> {
    known: &'a HashSet<&'a str>,
    /// Old name → new name, applied all at once, so names may swap.
    map: &'a HashMap<&'a str, &'a str>,
    budget: usize,
}

/// Whether feature code can write `name` as one word.
fn writable(name: &str) -> bool {
    !name.is_empty() && !name.bytes().any(delimiter) && !name.starts_with(['\\', '-']) && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// The words of `text` that could be glyph names.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))).filter(|w| !w.is_empty())
}

impl<'a> Renamer<'a> {
    pub fn new(known: &'a HashSet<&'a str>, map: &'a HashMap<&'a str, &'a str>) -> Self {
        Self { known, map, budget: MAX_RANGE_NAMES }
    }

    /// `code` with the renamed glyphs under their new names. A range whose new ends no longer
    /// stand for the same glyphs is written out as its members.
    pub fn rewrite(&mut self, code: &str, form: Form) -> Rewritten {
        let mut still: Vec<String> = Vec::new();
        let mut listed: HashSet<String> = HashSet::new();
        let map = self.map;
        let mut keep = |name: &str| {
            if map.contains_key(name) && listed.insert(name.to_string()) {
                still.push(name.to_string());
            }
        };
        if code.len() > MAX_ENTRY_BYTES {
            words(code).for_each(&mut keep);
            return Rewritten { code: None, still_used: still };
        }
        let known = self.known;
        let mut out = String::with_capacity(code.len());
        let mut copied = 0;
        let mut unread = false;
        for m in mentions(code, form, &|n| known.contains(n)) {
            let (span, replacement) = match m {
                Mention::Name { name, span } => {
                    let Some(&new) = map.get(name.as_str()) else { continue };
                    if !writable(new) {
                        keep(&name);
                        continue;
                    }
                    let escaped = code.get(span.clone()).is_some_and(|w| w.starts_with('\\'));
                    (span, if escaped { format!("\\{new}") } else { name_text(new) })
                }
                Mention::Range { first, last, spaced, span } => {
                    let members = match expand(&first, &last, &mut self.budget) {
                        Expanded::Names(members) => members,
                        Expanded::NoRange => {
                            keep(&first);
                            keep(&last);
                            continue;
                        }
                        Expanded::OverBudget => {
                            unread = true;
                            continue;
                        }
                    };
                    if !members.iter().any(|n| map.contains_key(n.as_str())) {
                        continue;
                    }
                    let new: Vec<&str> = members.iter().map(|n| map.get(n.as_str()).copied().unwrap_or(n)).collect();
                    if !new.iter().all(|n| writable(n)) {
                        members.iter().for_each(|n| keep(n));
                        continue;
                    }
                    (span, range_text(&new, spaced))
                }
            };
            out.push_str(code.get(copied..span.start).unwrap_or_default());
            out.push_str(&replacement);
            copied = span.end;
        }
        for t in tokenize(code).iter().filter(|t| t.kind == Kind::Token) {
            let token = text(code, t);
            if token.starts_with("${") || token.starts_with("$[") {
                words(token).for_each(&mut keep);
            }
        }
        out.push_str(code.get(copied..).unwrap_or_default());
        // Which names an unexpanded range holds is unknown: whatever the code still spells is listed.
        if unread {
            words(&out).for_each(&mut keep);
        }
        Rewritten { code: (out != code).then_some(out), still_used: still }
    }
}

/// `members` as a range when its two ends still stand for them, else one after another.
fn range_text(members: &[&str], spaced: bool) -> String {
    if let (Some(&first), Some(&last)) = (members.first(), members.last())
        && glyphcraft_fea::glyph_range(first, last).is_some_and(|names| names.len() == members.len() && names.zip(members).all(|(a, b)| a == *b))
    {
        let dash = if spaced || first.contains('-') || last.contains('-') { " - " } else { "-" };
        return format!("{}{dash}{}", name_text(first), name_text(last));
    }
    members.iter().map(|n| name_text(n)).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
#[path = "glyph_refs_tests.rs"]
mod tests;
