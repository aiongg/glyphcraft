//! The glyph names feature code holds: where they are, which of them a font lacks, and the code
//! with glyphs renamed (`check.layout.undefinedGlyphInFeatures`; [`crate::rename`] for the rename
//! commands).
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
//! anonymous blocks and `$…` tokens are not; [`Renamer`] also renames the glyph of a
//! `${glyph:…}` token. Included files are not read.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Snippet, is_ufo_family};

use crate::tokens::{TokenName, token_names};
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
                i = bytes.iter().skip(i).position(|&c| crate::tokens::is_line_end(c)).map_or(bytes.len(), |p| i + p);
                continue;
            }
            b'"' => {
                i = bytes.iter().skip(i + 1).position(|&c| c == b'"').map_or(bytes.len(), |p| i + 1 + p + 1);
                Kind::Str
            }
            b'$' => {
                i = crate::tokens::token_end(code, start).max(start + 1);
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
pub(crate) fn member(code: &str, toks: &[Tok], i: usize, known: &dyn Fn(&str) -> bool, out: &mut Vec<Mention>) -> usize {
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
pub(crate) enum Expanded {
    Names(Vec<String>),
    /// The two ends make no range.
    NoRange,
    /// The run's ranges hold more than [`MAX_RANGE_NAMES`] names.
    OverBudget,
}

/// The names of the range from `first` to `last`. Once the budget is spent nothing more is
/// expanded.
pub(crate) fn expand(first: &str, last: &str, budget: &mut usize) -> Expanded {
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
    /// The entry's name, and its place in its group.
    pub entry: String,
    pub index: usize,
    /// Where the entry first names it, in bytes of its code.
    pub span: Range<usize>,
    /// The line of the entry's code, from 1: where the entry first names it.
    pub line: usize,
    /// The source has the glyph, but it does not export.
    pub not_exported: bool,
    /// The entry holds automatic code, which an export writes anew.
    pub automatic: bool,
}

/// The production names of the exported glyphs, by which the code may name them too, as the compiler takes them
/// (`Resolved::apply_glyph_data`): a UFO has only those it states.
fn production_names(font: &Font, data: &GlyphData) -> HashSet<String> {
    let known = !is_ufo_family(font.source.format);
    let of = |g: &glyphcraft_model::Glyph| match g.info.production.as_deref().filter(|p| !p.is_empty()) {
        Some(stated) => Some(stated.to_string()),
        None => known.then(|| data.production_name(&g.name, &g.unicodes)),
    };
    font.glyphs.iter().filter(|g| g.export).filter_map(|g| of(g)).collect()
}

/// The entries of the source's feature code, with their kind, form and place in their group.
fn entries(font: &Font) -> impl Iterator<Item = (&'static str, Form, usize, &Snippet)> {
    let f = &font.features;
    let prefixes = f.prefixes.iter().enumerate().map(|(i, s)| ("prefix", Form::Statements, i, s));
    let classes = f.classes.iter().enumerate().map(|(i, s)| ("class", Form::Members, i, s));
    let features = f.features.iter().enumerate().map(|(i, s)| ("feature", Form::Statements, i, s));
    prefixes.chain(classes).chain(features)
}

/// The glyphs the enabled feature code names that the compiler refuses, because the font lacks or does not export them,
/// once for each name and entry, at most [`MAX_UNDEFINED`]. The rest it takes: `.notdef`, which it adds; a glyph's
/// production name; and the members of a range the font does not have, which it leaves out.
/// `Err` says why part of the code was not read.
pub fn undefined_glyphs(font: &Font, data: &GlyphData) -> Result<Vec<Undefined>, String> {
    let export: HashMap<&str, bool> = font.glyphs.iter().map(|g| (g.name.as_str(), g.export)).collect();
    let known = |n: &str| export.contains_key(n);
    let production = std::cell::OnceCell::new();
    let mut budget = MAX_RANGE_NAMES;
    let mut out: Vec<Undefined> = Vec::new();
    for (count, (kind, form, index, s)) in entries(font).enumerate() {
        if s.disabled {
            continue;
        }
        if count >= MAX_ENTRIES || s.code.len() > MAX_ENTRY_BYTES {
            return Err(format!("the feature code is too large to read ({kind} `{}`)", s.name));
        }
        let mut seen: HashSet<String> = HashSet::new();
        let (mut at, mut line) = (0, 1);
        for m in mentions(&s.code, form, &known) {
            let (names, span) = match m {
                Mention::Name { name, span } => (vec![name], span),
                Mention::Range { first, last, span, .. } => match expand(&first, &last, &mut budget) {
                    Expanded::Names(_) => continue,
                    Expanded::NoRange => (vec![first, last], span),
                    Expanded::OverBudget => return Err(format!("the ranges of the feature code hold more than {MAX_RANGE_NAMES} names")),
                },
            };
            line += s.code.get(at..span.start).map_or(0, |c| c.matches('\n').count());
            at = span.start;
            for name in names {
                let found = export.get(name.as_str()).copied();
                if found == Some(true) || name == ".notdef" || !seen.insert(name.clone()) {
                    continue;
                }
                if production.get_or_init(|| production_names(font, data)).contains(&name) {
                    continue;
                }
                if out.len() >= MAX_UNDEFINED {
                    return Ok(out);
                }
                out.push(Undefined {
                    name,
                    kind,
                    entry: s.name.clone(),
                    index,
                    span: span.clone(),
                    line,
                    not_exported: found.is_some(),
                    automatic: s.automatic,
                });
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
    /// Each place written anew: the old name and its byte offset in the old code, in code order.
    pub renamed: Vec<(String, usize)>,
    /// Old names the code may still use: in the words of a `$[…]` token or of one that is not
    /// closed, in code too large to read or whose ranges are too large to expand, or where the
    /// new name cannot be written. Each once.
    pub still_used: Vec<String>,
    /// The code is longer than [`MAX_ENTRY_BYTES`], or would be with the new names; it is left
    /// as it was.
    pub too_large: bool,
}

impl Rewritten {
    /// `code` with `edits` made: each range replaced by its text.
    pub(crate) fn from_edits(
        code: &str,
        mut edits: Vec<(Range<usize>, String)>,
        mut renamed: Vec<(String, usize)>,
        mut still_used: Vec<String>,
    ) -> Self {
        edits.sort_by_key(|(span, _)| span.start);
        renamed.sort_by_key(|(_, at)| *at);
        let mut out = String::with_capacity(code.len());
        let mut copied = 0;
        for (span, text) in &edits {
            if span.start < copied {
                continue;
            }
            out.push_str(code.get(copied..span.start).unwrap_or_default());
            out.push_str(text);
            copied = span.end;
        }
        out.push_str(code.get(copied..).unwrap_or_default());
        let too_large = out.len() > MAX_ENTRY_BYTES;
        if too_large {
            still_used.extend(std::mem::take(&mut renamed).into_iter().map(|(name, _)| name));
        }
        let mut seen = HashSet::new();
        still_used.retain(|name| seen.insert(name.clone()));
        Self { code: (!too_large && out != code).then_some(out), renamed, still_used, too_large }
    }
}

/// Renames glyphs in pieces of code. `known` holds every glyph name before the rename.
pub struct Renamer<'a> {
    known: &'a HashSet<&'a str>,
    /// Old name → new name, applied all at once, so names may swap.
    map: &'a HashMap<&'a str, &'a str>,
    budget: usize,
}

/// Whether feature code can write `name` as one word.
pub(crate) fn writable(name: &str) -> bool {
    !name.is_empty() && !name.bytes().any(delimiter) && !name.starts_with(['\\', '-']) && !name.starts_with(|c: char| c.is_ascii_digit())
}

/// The words of `text` that could be names.
pub(crate) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))).filter(|w| !w.is_empty())
}

impl<'a> Renamer<'a> {
    pub fn new(known: &'a HashSet<&'a str>, map: &'a HashMap<&'a str, &'a str>) -> Self {
        Self { known, map, budget: MAX_RANGE_NAMES }
    }

    /// `code` with the renamed glyphs under their new names. A range whose new ends no longer
    /// stand for the same glyphs is written out as its members.
    pub fn rewrite(&mut self, code: &str, form: Form) -> Rewritten {
        let map = self.map;
        let old_words = |text: &str| -> Vec<String> {
            let mut seen = HashSet::new();
            words(text).filter(|w| map.contains_key(*w) && seen.insert(*w)).map(str::to_string).collect()
        };
        if code.len() > MAX_ENTRY_BYTES {
            return Rewritten { still_used: old_words(code), too_large: true, ..Rewritten::default() };
        }
        let known = self.known;
        let mut edits: Vec<(Range<usize>, String)> = Vec::new();
        let mut renamed: Vec<(String, usize)> = Vec::new();
        let mut still: Vec<String> = Vec::new();
        let mut unread = false;
        for m in mentions(code, form, &|n| known.contains(n)) {
            match m {
                Mention::Name { name, span } => {
                    let Some(&new) = map.get(name.as_str()) else { continue };
                    if !writable(new) {
                        still.push(name);
                        continue;
                    }
                    let escaped = code.get(span.clone()).is_some_and(|w| w.starts_with('\\'));
                    renamed.push((name, span.start));
                    edits.push((span, if escaped { format!("\\{new}") } else { name_text(new) }));
                }
                Mention::Range { first, last, spaced, span } => {
                    let members = match expand(&first, &last, &mut self.budget) {
                        Expanded::Names(members) => members,
                        Expanded::NoRange => {
                            still.extend([first, last].into_iter().filter(|n| map.contains_key(n.as_str())));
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
                    let text = new.iter().all(|n| writable(n)).then(|| range_text(&new, spaced));
                    let old = members.iter().filter(|n| map.contains_key(n.as_str())).cloned();
                    match text {
                        Some(text) => {
                            renamed.extend(old.map(|n| (n, span.start)));
                            edits.push((span, text));
                        }
                        None => still.extend(old),
                    }
                }
            }
        }
        let (names, beyond) = token_names(code);
        for (what, span) in names {
            let Some((&old, &new)) = code.get(span.clone()).and_then(|n| map.get_key_value(n)) else { continue };
            if what != TokenName::Glyph {
                continue;
            }
            // The token reads the glyph's name up to the first `:`, without the white space around it.
            if new.is_empty() || new.contains([':', '$', '{', '}', ';']) || new.contains(char::is_whitespace) {
                still.push(old.to_string());
                continue;
            }
            renamed.push((old.to_string(), span.start));
            edits.push((span, new.to_string()));
        }
        for t in tokenize(code).iter().filter(|t| t.kind == Kind::Token) {
            let token = text(code, t);
            if token.starts_with("$[") || (token.starts_with("${") && !token.ends_with('}')) {
                still.extend(old_words(token));
            }
        }
        if let Some(at) = beyond {
            still.extend(old_words(code.get(at..).unwrap_or_default()));
        }
        let mut out = Rewritten::from_edits(code, edits, renamed, still);
        // Which names an unexpanded range holds is unknown: whatever the code still spells is listed.
        if unread {
            let left = old_words(out.code.as_deref().unwrap_or(code));
            let new: Vec<String> = left.into_iter().filter(|n| !out.still_used.contains(n)).collect();
            out.still_used.extend(new);
        }
        out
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
