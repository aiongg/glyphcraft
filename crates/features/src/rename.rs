//! A rename followed into hand-written feature code: glyphs, classes, features, lookups and number
//! values (the `updateFeatureCode` option of `glyph.rename`, `edit.findAndReplace`,
//! `glyph.updateGlyphInfo`, `font.renameGlyphsByNamelist`, `font.features.rename` and
//! `font.numbers.rename`; `font.renameGlyphs` on sources).
//!
//! | Renamed | Where the code names it |
//! |---|---|
//! | a glyph | glyph names and ranges ([`crate::glyph_refs`]), `${glyph:…}` |
//! | a class | `@Name`, `class(Name)` in a predicate token |
//! | a kerning group | `@MMK_L_Name`, `@MMK_R_Name` ([`Subject::Class`]) |
//! | a feature | `feature tag;` in `aalt` |
//! | a prefix | the lookup of its name, when its code defines one: `lookup Name { … } Name;`, `lookup Name;`, `a' lookup Name` |
//! | a number value | `$name` and the expressions of `${…}` |
//!
//! The code is read as tokens. Rules that are switched off ([`crate::rules::off`]) follow like the others; other comments,
//! quoted text and anonymous blocks stay as they are.
//! Included files follow too where they can be written ([`glyphs_in_file`]). Two places beside the entries hold feature code:
//!
//! - A UFO master's own `features.fea` ([`crate::per_master`]) follows like an entry while it
//!   counts, and goes on counting.
//! - The feature parameters of the instances are only reported.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_model::{Features, Font, GlyphReference, Snippet, shown_name};

use crate::glyph_refs::{Form, Kind, Renamer, Rewritten, Tok, text, tokenize, words};
use crate::per_master::{MasterCode, master_code, set_own};
use crate::source_map::{EntryKind, EntryRef};
use crate::target::GlyphMetric;
use crate::tokens::{TokenName, token_names};
use crate::{MAX_ENTRY_BYTES, params, tokens_predicate};

/// Most line numbers one place lists; the rest are counted.
const MAX_LISTED_LINES: usize = 20;
/// Longest lookup name, in characters: the feature file specification's limit.
const MAX_LOOKUP_NAME: usize = 63;

/// What is renamed.
#[derive(Clone, Copy, Debug)]
pub enum Subject<'a> {
    /// Glyphs, old name → new name, all at once. `known` holds every glyph name before the
    /// rename.
    Glyphs { known: &'a HashSet<&'a str>, map: &'a HashMap<&'a str, &'a str> },
    /// An entry of the font's feature code; [`rename_in_code`] renames the entry too.
    Entry { entry: EntryRef, to: &'a str },
    /// A number value.
    Number { from: &'a str, to: &'a str },
    /// A class the assembler defines because code names it, such as the `MMK_L_A` of a kerning group, without its `@`.
    /// Code that defines the class itself goes on by its own definition and is left alone.
    Class { from: &'a str, to: &'a str },
}

/// Which code is rewritten. Uses found in other code are reported as still using the old name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// None.
    Nothing,
    /// The entries written by hand; Update writes the automatic ones.
    HandWritten,
    /// Every entry. Code too large to rewrite is reported instead of refused.
    All,
}

/// The uses of the old names, each once per name and entry: `name` is the old name, `place` the
/// entry and the lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeUses {
    pub updated: Vec<GlyphReference>,
    pub still_used: Vec<GlyphReference>,
}

/// Follows a rename into the feature code of `font`. `Err` says why it cannot be followed; `font`
/// is then unchanged. That happens only where code would be rewritten:
///
/// - hand-written code longer than [`MAX_ENTRY_BYTES`], before or after ([`Scope::HandWritten`]);
/// - code that defines a class or lookup of the new name itself.
///
/// While another entry keeps the old name, or an entry's code holds a block of the old feature, the
/// uses of the name are left alone and reported.
pub fn rename_in_code(font: &mut Font, subject: &Subject, mut scope: Scope) -> Result<CodeUses, String> {
    let before = Arc::clone(&font.features);
    let own: Vec<(usize, String)> = font
        .masters
        .iter()
        .enumerate()
        .filter_map(|(i, m)| match master_code(font, m) {
            MasterCode::Own(code) => Some((i, code.to_string())),
            MasterCode::Shared | MasterCode::Outdated => None,
        })
        .collect();

    // A prefix's name stands for nothing in the code unless it is the name of a lookup in it.
    let mut named = true;
    // Why the new name of a class can't be written into the code; it counts only where the code names the class.
    let mut taken: Option<String> = None;
    let mut rewriter = match *subject {
        Subject::Glyphs { map, .. } if map.is_empty() => return Ok(CodeUses::default()),
        Subject::Glyphs { known, map } => Rewriter::Glyphs(Renamer::new(known, map)),
        Subject::Number { from, to } if from == to => return Ok(CodeUses::default()),
        Subject::Number { from, to } => Rewriter::Label(Label { what: What::Number, from, to }),
        Subject::Class { from, to } if from == to => return Ok(CodeUses::default()),
        Subject::Class { from, to } => {
            let label = Label { what: What::Class, from, to };
            let names = |name: &str| before.classes.iter().any(|c| !c.disabled && c.name.strip_prefix('@').unwrap_or(&c.name) == name);
            if names(from) || label.defined_in(from, &before, &own, font).is_some() {
                return Ok(CodeUses::default());
            }
            if scope != Scope::Nothing {
                taken = if names(to) {
                    Some(format!("the font already has {} of its own", label.written(to)))
                } else {
                    label.defined_in(to, &before, &own, font).map(|place| format!("the code already defines {} in {place}", label.written(to)))
                };
            }
            Rewriter::Label(label)
        }
        Subject::Entry { entry, to } => {
            let Some(renamed) = group(&before, entry.kind).get(entry.index) else { return Err("the entry is gone".into()) };
            if renamed.name == to {
                return Ok(CodeUses::default());
            }
            let what = match entry.kind {
                EntryKind::Prefix => What::Lookup,
                EntryKind::Class => What::Class,
                EntryKind::Feature => What::Feature,
            };
            let from = if what == What::Class { renamed.name.strip_prefix('@').unwrap_or(&renamed.name) } else { renamed.name.as_str() };
            let label = Label { what, from, to };
            named = what != What::Lookup || label.defines(from, &renamed.code);
            if named && scope != Scope::Nothing {
                if let Some(place) = label.defined_in(to, &before, &own, font) {
                    return Err(format!("the code already defines {} in {place}", label.written(to)));
                }
                let kept = group(&before, entry.kind).iter().enumerate().any(|(i, e)| i != entry.index && e.name == renamed.name)
                    || (what == What::Feature && label.defined_in(from, &before, &[], font).is_some());
                if kept {
                    scope = Scope::Nothing;
                }
            }
            Rewriter::Label(label)
        }
    };
    let mut uses = CodeUses::default();
    let mut features = Features::clone(&before);
    let mut files = Vec::new();
    if named {
        for kind in [EntryKind::Prefix, EntryKind::Class, EntryKind::Feature] {
            let form = if kind == EntryKind::Class { Form::Members } else { Form::Statements };
            for s in group_mut(&mut features, kind) {
                let place = format!("{} `{}`", kind_name(kind), shown_name(&s.name));
                let rewrite = match scope {
                    Scope::Nothing => false,
                    Scope::HandWritten => !s.automatic,
                    Scope::All => true,
                };
                let result = rewriter.rewrite(&s.code, form, false);
                if let Some(code) = uses.take(result, &s.code, &place, rewrite, scope)? {
                    s.code = code;
                }
            }
        }
        for (index, code) in &own {
            let name = font.masters.get(*index).map(|m| font.master_label(m)).unwrap_or_default();
            let place = format!("the features.fea of master `{name}`");
            let result = rewriter.rewrite(code, Form::Statements, true);
            let new = uses.take(result, code, &place, scope != Scope::Nothing, scope)?;
            files.push((*index, new.unwrap_or_else(|| code.clone())));
        }
    } else {
        // Only the entry's label changes, which no code goes by: each master's file counts as before.
        files = own;
    }
    if let Some(why) = taken.filter(|_| !uses.updated.is_empty()) {
        return Err(why);
    }
    if let Rewriter::Label(label) = &rewriter {
        label.used_in_params(font, subject, named, &mut uses.still_used);
    }

    if let Subject::Entry { entry, to } = *subject
        && let Some(e) = group_mut(&mut features, entry.kind).get_mut(entry.index)
    {
        e.name = to.to_string();
    }
    if features != *before {
        // Without the option a master's own file is left to the check that finds it outdated.
        if (scope != Scope::Nothing || !named) && !files.is_empty() {
            let masters = Arc::make_mut(&mut font.masters);
            for (index, code) in &files {
                if let Some(master) = masters.get_mut(*index) {
                    set_own(master, &features, code);
                }
            }
        }
        font.features = Arc::new(features);
    }
    Ok(uses)
}

/// One file the code includes, under its `name`, as a rename of the glyphs of `map` (old name → new name) finds it: with
/// `write`, the text to give it, when it changes, and `report` lists what was written anew; else, and for what cannot be
/// written, `report` lists where it names a glyph, as [`CodeUses::still_used`] says it. `known` holds every glyph name
/// before the rename.
pub fn glyphs_in_file(
    name: &str,
    code: &str,
    known: &HashSet<&str>,
    map: &HashMap<&str, &str>,
    write: bool,
    report: &mut CodeUses,
) -> Option<String> {
    let body = code.strip_prefix('\u{feff}').unwrap_or(code);
    let found = Renamer::new(known, map).rewrite(body, Form::Statements);
    let new = found.code.filter(|_| write);
    report.note(found.renamed, found.still_used, body, &format!("included file `{}`", shown_name(name)), new.is_some());
    new.map(|new| if body.len() < code.len() { format!("\u{feff}{new}") } else { new })
}

/// Whether `place`, out of a list of the places that still use an old name, is an entry that Update writes, which then has
/// the new one.
pub fn is_automatic(features: &Features, place: &str) -> bool {
    let mut automatic = None;
    for kind in [EntryKind::Prefix, EntryKind::Class, EntryKind::Feature] {
        let Some(rest) = place.strip_prefix(kind_name(kind)).and_then(|rest| rest.strip_prefix(" `")) else { continue };
        let of_place = |s: &&Snippet| {
            rest.strip_prefix(shown_name(&s.name))
                .and_then(|rest| rest.strip_prefix('`'))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(", line"))
        };
        for entry in group(features, kind).iter().filter(of_place) {
            automatic = Some(automatic.unwrap_or(true) && entry.automatic);
        }
    }
    automatic == Some(true)
}

fn group(f: &Features, kind: EntryKind) -> &[Snippet] {
    match kind {
        EntryKind::Prefix => &f.prefixes,
        EntryKind::Class => &f.classes,
        EntryKind::Feature => &f.features,
    }
}

fn group_mut(f: &mut Features, kind: EntryKind) -> &mut [Snippet] {
    match kind {
        EntryKind::Prefix => &mut f.prefixes,
        EntryKind::Class => &mut f.classes,
        EntryKind::Feature => &mut f.features,
    }
}

fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Prefix => "prefix",
        EntryKind::Class => "class",
        EntryKind::Feature => "feature",
    }
}

impl CodeUses {
    /// Reports what `result` found in `code`, and gives the new code when it is to be written.
    fn take(&mut self, result: Rewritten, code: &str, place: &str, rewrite: bool, scope: Scope) -> Result<Option<String>, String> {
        if result.too_large && rewrite && scope == Scope::HandWritten {
            return Err(format!("{place}: the code is longer than {MAX_ENTRY_BYTES} bytes, or would be with the new name"));
        }
        self.note(result.renamed, result.still_used, code, place, rewrite);
        Ok(if rewrite { result.code } else { None })
    }

    /// Lists the names found in `code`: those `renamed`, each with its byte offset, which are written anew when `rewritten`,
    /// and those it may `still` use.
    fn note(&mut self, renamed: Vec<(String, usize)>, still: Vec<String>, code: &str, place: &str, rewritten: bool) {
        let found = if rewritten { &mut self.updated } else { &mut self.still_used };
        let mut listed: HashSet<String> = HashSet::new();
        for (name, lines) in lines_of(code, renamed) {
            found.push(GlyphReference { name: name.clone(), place: format!("{place}, {lines}") });
            listed.insert(name);
        }
        let left = still.into_iter().filter(|n| rewritten || !listed.contains(n));
        self.still_used.extend(left.map(|name| GlyphReference { name, place: place.to_string() }));
    }
}

/// The lines each name stands on, as `line 3` or `lines 3, 7 and 2 more`. `found` is in code
/// order.
fn lines_of(code: &str, found: Vec<(String, usize)>) -> Vec<(String, String)> {
    struct Lines {
        name: String,
        listed: Vec<usize>,
        last: usize,
        more: usize,
    }
    let mut out: Vec<Lines> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let (mut at, mut line) = (0, 1);
    for (name, start) in found {
        line += code.get(at..start).map_or(0, |c| c.matches('\n').count());
        at = start;
        match index.get(&name).and_then(|i| out.get_mut(*i)) {
            Some(l) if l.last == line => {}
            Some(l) => {
                l.last = line;
                if l.listed.len() < MAX_LISTED_LINES {
                    l.listed.push(line);
                } else {
                    l.more += 1;
                }
            }
            None => {
                index.insert(name.clone(), out.len());
                out.push(Lines { name, listed: vec![line], last: line, more: 0 });
            }
        }
    }
    out.into_iter()
        .map(|l| {
            let numbers: Vec<String> = l.listed.iter().map(usize::to_string).collect();
            let word = if numbers.len() == 1 { "line" } else { "lines" };
            let more = if l.more > 0 { format!(" and {} more", l.more) } else { String::new() };
            (l.name, format!("{word} {}{more}", numbers.join(", ")))
        })
        .collect()
}

enum Rewriter<'a> {
    Glyphs(Renamer<'a>),
    Label(Label<'a>),
}

impl Rewriter<'_> {
    /// `code` under the new name. `file`: it is a whole feature file, which holds the blocks of
    /// the features themselves.
    fn rewrite(&mut self, code: &str, form: Form, file: bool) -> Rewritten {
        match self {
            Rewriter::Glyphs(renamer) => renamer.rewrite(code, form),
            Rewriter::Label(label) => label.rewrite(code, file),
        }
    }
}

/// The kinds of names that are not glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Class,
    Feature,
    Lookup,
    Number,
}

struct Label<'a> {
    what: What,
    from: &'a str,
    to: &'a str,
}

fn is_punct(t: Option<&Tok>, any: &[u8]) -> bool {
    t.is_some_and(|t| matches!(t.kind, Kind::Punct(b) if any.contains(&b)))
}

fn is_word(code: &str, t: Option<&Tok>, word: &str) -> bool {
    t.is_some_and(|t| t.kind == Kind::Word && text(code, t) == word)
}

/// The places a block name stands after its keyword (`feature`, `lookup`) and after the `}` that
/// closes its block.
struct BlockNames {
    /// `lookup Name;`, `a' lookup Name`, `feature name;`.
    uses: Vec<Range<usize>>,
    /// Both names of `lookup Name { … } Name;`.
    definitions: Vec<Range<usize>>,
}

fn block_names(code: &str, keyword: &str, name: &str) -> BlockNames {
    let toks = tokenize(code);
    let mut out = BlockNames { uses: Vec::new(), definitions: Vec::new() };
    // Whether each open block carries the name; whether the next `{` opens one that does; and
    // whether the last `}` closed one.
    let mut open: Vec<bool> = Vec::new();
    let mut opening = false;
    let mut closed = false;
    for (i, t) in toks.iter().enumerate() {
        let back = |n: usize| i.checked_sub(n).and_then(|p| toks.get(p));
        match t.kind {
            Kind::Punct(b'{') => {
                open.push(opening);
                opening = false;
            }
            Kind::Punct(b'}') => closed = open.pop().unwrap_or(false),
            Kind::Word if text(code, t) == name => {
                if is_word(code, back(1), keyword) {
                    let next = toks.get(i + 1);
                    let defines = is_punct(next, b"{") || (is_word(code, next, "useExtension") && is_punct(toks.get(i + 2), b"{"));
                    // A feature is named by a statement of its own; a lookup also inside a rule.
                    let statement = i < 2 || is_punct(back(2), b";{}");
                    if defines {
                        opening = true;
                        out.definitions.push(t.start..t.end);
                    } else if keyword == "lookup" || (statement && is_punct(next, b";")) {
                        out.uses.push(t.start..t.end);
                    }
                } else if closed && is_punct(back(1), b"}") {
                    out.definitions.push(t.start..t.end);
                }
            }
            _ => {}
        }
    }
    out
}

impl Label<'_> {
    /// `name` as an error message writes it.
    fn written(&self, name: &str) -> String {
        match self.what {
            What::Class => format!("the class `@{name}`"),
            What::Feature => format!("the feature `{name}`"),
            What::Lookup => format!("the lookup `{name}`"),
            What::Number => format!("the number value `{name}`"),
        }
    }

    /// Whether `code` defines `name`: `@Name =`, `lookup Name {`, `feature name {`.
    fn defines(&self, name: &str, code: &str) -> bool {
        if code.len() > MAX_ENTRY_BYTES {
            return false;
        }
        match self.what {
            What::Class => {
                let toks = tokenize(code);
                toks.iter()
                    .zip(toks.iter().skip(1))
                    .any(|(t, next)| t.kind == Kind::Class && text(code, t).strip_prefix('@') == Some(name) && next.kind == Kind::Punct(b'='))
            }
            What::Feature => !block_names(code, "feature", name).definitions.is_empty(),
            What::Lookup => !block_names(code, "lookup", name).definitions.is_empty(),
            What::Number => false,
        }
    }

    /// The first place whose code defines `name`, for a class or a lookup; for a feature only the
    /// entries count, as its own block is the entry.
    fn defined_in(&self, name: &str, features: &Features, own: &[(usize, String)], font: &Font) -> Option<String> {
        if self.what == What::Feature && name == self.to {
            return None;
        }
        for kind in [EntryKind::Prefix, EntryKind::Class, EntryKind::Feature] {
            if let Some(e) = group(features, kind).iter().find(|e| self.defines(name, &e.code)) {
                return Some(format!("the {} `{}`", kind_name(kind), shown_name(&e.name)));
            }
        }
        let (index, _) = own.iter().find(|(_, code)| self.defines(name, code))?;
        Some(format!("the features.fea of master `{}`", font.masters.get(*index).map(|m| font.master_label(m)).unwrap_or_default()))
    }

    /// Whether `to` can name a lookup in feature code.
    fn lookup_is_writable(&self) -> bool {
        let first = self.to.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        let rest = self.to.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
        first && rest && self.to.len() <= MAX_LOOKUP_NAME && !crate::edit::is_keyword(self.to)
    }

    fn rewrite(&self, code: &str, file: bool) -> Rewritten {
        let mentioned = |part: &str| words(part).any(|w| w == self.from);
        if code.len() > MAX_ENTRY_BYTES {
            let still_used = if mentioned(code) { vec![self.from.to_string()] } else { Vec::new() };
            return Rewritten { still_used, too_large: true, ..Rewritten::default() };
        }
        let (stored, shown) = (code, crate::rules::off::shown(code));
        let code = shown.as_ref();
        // Each place, and whether the new name can stand there.
        let mut places: Vec<(Range<usize>, bool)> = Vec::new();
        let mut unread = false;
        match self.what {
            What::Class => {
                let toks = tokenize(code);
                let classes = toks.iter().filter(|t| t.kind == Kind::Class && text(code, t).strip_prefix('@') == Some(self.from));
                places.extend(classes.map(|t| (t.start + 1..t.end, true)));
            }
            What::Lookup | What::Feature => {
                let lookup = self.what == What::Lookup;
                let names = block_names(code, if lookup { "lookup" } else { "feature" }, self.from);
                let writable = !lookup || self.lookup_is_writable();
                places.extend(names.uses.into_iter().map(|r| (r, writable)));
                if lookup || file {
                    places.extend(names.definitions.into_iter().map(|r| (r, writable)));
                }
            }
            What::Number => {}
        }
        if matches!(self.what, What::Class | What::Number) {
            let (names, beyond) = token_names(code);
            let in_predicate = self.what == What::Class && tokens_predicate::class_is_readable(self.to);
            for (what, span) in names.into_iter().filter(|(_, span)| code.get(span.clone()) == Some(self.from)) {
                match (self.what, what) {
                    (What::Class, TokenName::Class) => places.push((span, in_predicate)),
                    (What::Number, TokenName::Number { beside_glyph }) => {
                        // No token reads a setting (`.monospace`), and a glyph's property comes first.
                        let hidden = self.to.starts_with('.') || (beside_glyph && GlyphMetric::from_name(self.to).is_some());
                        places.push((span, !hidden));
                    }
                    _ => {}
                }
            }
            unread = beyond.is_some_and(|at| mentioned(code.get(at..).unwrap_or_default()));
        }
        let mut edits = Vec::new();
        let mut renamed = Vec::new();
        let mut still_used = Vec::new();
        for (span, writable) in places {
            if writable {
                renamed.push((self.from.to_string(), span.start));
                edits.push((span, self.to.to_string()));
            } else {
                still_used.push(self.from.to_string());
            }
        }
        if unread {
            still_used.push(self.from.to_string());
        }
        Rewritten::from_edits(stored, edits, renamed, still_used)
    }

    /// The instance parameters that use the old name: the entry they replace or leave out and,
    /// with `in_code`, the code they bring.
    fn used_in_params(&self, font: &Font, subject: &Subject, in_code: bool, out: &mut Vec<GlyphReference>) {
        let renamed = match subject {
            Subject::Entry { entry, .. } => Some(entry.kind),
            Subject::Glyphs { .. } | Subject::Number { .. } | Subject::Class { .. } => None,
        };
        for i in font.instances.iter() {
            for p in &i.params.0 {
                let Some((kind, names, code)) = params::entry_param(p) else { continue };
                let by_name = renamed == Some(kind) && names.iter().any(|n| n == self.from);
                let in_code = || {
                    let found = self.rewrite(code, false);
                    in_code && (!found.renamed.is_empty() || !found.still_used.is_empty())
                };
                if by_name || in_code() {
                    out.push(GlyphReference {
                        name: self.from.to_string(),
                        place: format!("parameter `{}` of instance `{}`", shown_name(&p.name), shown_name(&i.name)),
                    });
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "rename_tests.rs"]
mod tests;
