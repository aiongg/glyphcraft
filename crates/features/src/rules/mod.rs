//! The rules of the feature code as data: what each rule of the stored entries does, to which
//! letters, beside which others, and where it stands in the text (`featureRules.read`).
//!
//! [`read`] reads the code of one entry as it is stored, through the crate's tokenizer
//! ([`crate::glyph_refs::tokenize`]), not the assembled file fea-rs parses: only the stored text has
//! the places an edit needs, the `$…` tokens, the `condition` statements and the syntax extensions,
//! all of which are gone from what fea-rs reads. Whether the code is right is the compiler's to say;
//! the reader takes any text. [`sets::Sets`] gives the glyphs that stand behind a name, a class or a
//! list. [`edit`] changes one rule and leaves the rest of the text as it is, and [`holds`] sees to it that
//! exceptions keep letters from the rules they are for.
//!
//! What a rule is ([`RuleKind`]):
//!
//! | Kind | Code |
//! |---|---|
//! | `single`, one letter for another | `sub a by b;` |
//! | `ligature`, one for several | `sub f i by f_i;` |
//! | `multiple`, several for one | `sub f_i by f i;` |
//! | `alternates`, a choice | `sub a from [a.alt b];` |
//! | `delete` | `sub a by NULL;`, `delete a;` |
//! | `contextual`, only beside certain letters | `sub a' b by c;`, `sub a' lookup x b;` |
//! | `exception`, not beside certain letters | `ignore sub a b' c;`, `ignore pos …` |
//! | `position`, moving or spacing | `pos …`, `enum pos …` |
//! | `lookup`, runs the rules of a named lookup | `lookup x;` |
//! | `text`, not understood | `include(…);`, `feature smcp;` in `aalt`, anything else |
//!
//! Definitions and settings are not rules and are not listed: classes, `markClass`, `anchorDef`,
//! `valueRecordDef`, `languagesystem`, `subtable`, `parameters`, the blocks of names, tables and
//! condition sets, and anonymous blocks. Script, language, lookup flag and condition are part of the
//! [`Place`] of the rules they hold for. Included files are not read: the `include` statement is a
//! `text` rule.
//!
//! **Ids.** `kind:entry name:hash`, from the words of the rule, its lookup, its language, its lookup
//! flags, its condition and its build. It stays the same when anything else in the code changes, the
//! order of rules and entries included, and is another one when the rule or its place changes, so an edit never hits a rule other than the one
//! that was read. Equal rules in one place are numbered (`.2`), entries of the same name too (`#2`).
//!
//! **Rules made by the app** stand between two comments, [`MARK`] with the name of their maker and
//! [`MARK_END`]. Both must stand in the same block of the code; a mark without its end marks nothing.
//!
//! **Names.** A comment [`NAME`] right above a rule holds its name, for rules by hand too.
//!
//! **Rules that are off** stand in the code as comments and are read like the others ([`off`]). Every range counts in the
//! stored code; [`EntryRules::code`] gives the text to read them from.
//!
//! **The start and end of a word** beside a letter make a rule a lookup of its own, which is read as one rule ([`words`]).
//!
//! Limits: an entry of at most [`MAX_ENTRY_BYTES`], [`MAX_RULES`] rules in one reading.

pub mod edit;
pub mod holds;
pub mod off;
pub mod sets;
pub mod taken;
#[cfg(test)]
mod tests;
pub mod words;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_model::{Features, Snippet};

use crate::MAX_ENTRY_BYTES;
use crate::glyph_refs::{Kind, Tok, close_of, text, tokenize};
use crate::source_map::{EntryKind, EntryRef};
use off::Off;
use words::Edges;

/// Most rules one reading of a font's code keeps; what comes after them is not read.
pub const MAX_RULES: usize = 300_000;
/// Most letters one rule names, those beside it included. A longer one is a `text` rule.
pub const MAX_ITEMS: usize = 256;
/// Longest name of a maker of rules, in characters.
pub const MAX_MAKER: usize = 60;

/// Longest name of a rule, in characters.
pub const MAX_RULE_NAME: usize = 100;

/// The comment above a rule, with its name behind it.
pub const NAME: &str = "# GlyphCraft rule:";
/// The comment before the rules the app made, with the name of the maker behind it.
pub const MARK: &str = "# GlyphCraft rules:";
/// The comment behind them.
pub const MARK_END: &str = "# GlyphCraft rules end";

/// The words that end the languages of a `language` statement.
const LANGUAGE_WORDS: [&str; 5] = ["exclude_dflt", "include_dflt", "excludeDFLT", "includeDFLT", "required"];

/// What a rule does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RuleKind {
    Single,
    Ligature,
    Multiple,
    Alternates,
    Delete,
    Contextual,
    Exception,
    Position,
    Lookup,
    Text,
}

impl RuleKind {
    pub const ALL: [RuleKind; 10] = [
        RuleKind::Single,
        RuleKind::Ligature,
        RuleKind::Multiple,
        RuleKind::Alternates,
        RuleKind::Delete,
        RuleKind::Contextual,
        RuleKind::Exception,
        RuleKind::Position,
        RuleKind::Lookup,
        RuleKind::Text,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RuleKind::Single => "single",
            RuleKind::Ligature => "ligature",
            RuleKind::Multiple => "multiple",
            RuleKind::Alternates => "alternates",
            RuleKind::Delete => "delete",
            RuleKind::Contextual => "contextual",
            RuleKind::Exception => "exception",
            RuleKind::Position => "position",
            RuleKind::Lookup => "lookup",
            RuleKind::Text => "text",
        }
    }
}

/// What a moving or spacing rule moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Single,
    Pair,
    Cursive,
    MarkToBase,
    MarkToLigature,
    MarkToMark,
    Contextual,
}

impl Position {
    pub fn label(self) -> &'static str {
        match self {
            Position::Single => "single",
            Position::Pair => "pair",
            Position::Cursive => "cursive",
            Position::MarkToBase => "markToBase",
            Position::MarkToLigature => "markToLigature",
            Position::MarkToMark => "markToMark",
            Position::Contextual => "contextual",
        }
    }
}

/// The builds a stretch of code is compiled in (`#ifdef VARIABLE`, `#ifndef VARIABLE`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Build {
    #[default]
    Every,
    Variable,
    Static,
}

/// What holds for the rules at a place of the code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// The feature block around it; `None` outside of one, in a prefix.
    pub feature: Option<String>,
    /// The named lookup block around it.
    pub lookup: Option<String>,
    /// The script and languages the rules are for; without a script, every language the font has.
    pub script: Option<String>,
    /// Empty: every language of the script.
    pub languages: Vec<String>,
    /// The `lookupflag` in force, without the keyword; empty for none.
    pub flags: String,
    /// The `condition` in force, or the condition set of the `variation` block, as written.
    pub condition: Option<String>,
    pub build: Build,
}

/// One letter or set of letters of a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Its text, without the `'` of a changed letter: a name, `@Class`, `[…]` or a `$[…]` token.
    pub span: Range<usize>,
    /// The class, without its `@`, when one was written.
    pub class: Option<String>,
    /// The lookups that change it (`a' lookup x`).
    pub lookups: Vec<String>,
    marked: bool,
    /// Where it ends with its `'`.
    end: usize,
}

/// The letters a rule looks at, in text order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pattern {
    pub before: Vec<Item>,
    /// The letters that change; of an exception, those that stay.
    pub input: Vec<Item>,
    pub after: Vec<Item>,
}

/// An amount or a joining point of a moving or spacing rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Amount {
    /// As written: `-20`, `<0 0 -20 0>`, `<anchor 120 0>`.
    pub span: Range<usize>,
    /// The letter it stands behind, as an index into before, input and after together.
    pub item: Option<usize>,
    /// The class of marks that joins there.
    pub mark: Option<String>,
}

/// The name of a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub text: String,
    /// The comment that holds it.
    pub line: Range<usize>,
}

/// One rule, with its places as byte ranges of the entry's stored code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub entry: EntryRef,
    /// The statement with its semicolon.
    pub span: Range<usize>,
    pub kind: RuleKind,
    /// What a contextual rule does with its letters; `None` when it runs lookups or does nothing.
    pub change: Option<RuleKind>,
    /// It is applied from the end of the text to its start (`rsub`).
    pub reverse: bool,
    pub position: Option<Position>,
    /// Classes of a pair stand for each of their pairs (`enum`).
    pub each: bool,
    pub pattern: Pattern,
    /// The further patterns of an exception that lists several.
    pub also: Vec<Pattern>,
    pub results: Vec<Item>,
    pub amounts: Vec<Amount>,
    /// The lookup a `lookup` rule runs.
    pub runs: Option<String>,
    pub place: Arc<Place>,
    /// Who made it, when the app did.
    pub maker: Option<String>,
    pub name: Option<Named>,
    /// It is switched off. Its range begins behind the mark.
    pub off: Option<Off>,
    /// The start and end of a word it holds for, beside its letters.
    pub edges: Edges,
    /// The lookup it is alone in, because of its [`Edges`]; [`Place::lookup`] is the one around that.
    pub own_lookup: Option<String>,
    /// The stretch of code it stands in ([`Section`]), when it stands in no lookup of its own.
    pub(crate) section: usize,
}

impl Rule {
    /// Where it stands with the mark of a rule that is off.
    pub fn whole(&self) -> Range<usize> {
        self.off.as_ref().map_or(self.span.start, |o| o.mark.start)..self.span.end
    }

    pub fn is_off(&self) -> bool {
        self.off.is_some()
    }
}

/// A definition of a class: `@name = […];`, or a `markClass` statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassDef {
    /// Without its `@`.
    pub name: String,
    /// Its members, as written.
    pub body: Range<usize>,
    /// `markClass`: every statement of the name adds members.
    pub mark: bool,
}

/// The code of an entry between two statements that change language or condition, outside of
/// every block in it: where a new rule for that language goes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Section {
    pub(crate) script: Option<String>,
    pub(crate) languages: Vec<String>,
    pub(crate) condition: Option<String>,
    pub(crate) start: usize,
    /// Behind its last statement.
    pub(crate) end: usize,
    /// Its first rule, lookup or [`MARK`], and the flags in force there.
    pub(crate) first: Option<(usize, String)>,
    /// The flags in force at its end.
    pub(crate) flags: String,
}

/// Rules the app made: from the start of [`MARK`] to the end of [`MARK_END`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Made {
    pub(crate) maker: String,
    pub(crate) span: Range<usize>,
    /// Their indexes in [`EntryRules::rules`].
    pub(crate) rules: Range<usize>,
    pub(crate) section: usize,
    /// It stands in no block of the entry's code.
    pub(crate) outside: bool,
}

/// What [`read`] found in one entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntryRules {
    pub rules: Vec<Rule>,
    pub classes: Vec<ClassDef>,
    /// The code holds more rules than there was room for.
    pub truncated: bool,
    pub(crate) sections: Vec<Section>,
    pub(crate) made: Vec<Made>,
    /// The code with the marks of the rules that are off blanked out; `None` when no rule is off.
    shown: Option<String>,
}

impl EntryRules {
    /// The text the ranges of the rules are read from: `stored`, the code that was read, or that code with the
    /// rules that are off laid open. Both are of one length.
    pub fn code<'c>(&'c self, stored: &'c str) -> &'c str {
        self.shown.as_deref().unwrap_or(stored)
    }
}

/// How the ids of an entry's rules begin. `same` counts the entries of that name before it.
pub fn id_prefix(kind: EntryKind, name: &str, same: usize) -> String {
    let kind = match kind {
        EntryKind::Prefix => "prefix",
        EntryKind::Class => "class",
        EntryKind::Feature => "feature",
    };
    if same == 0 { format!("{kind}:{name}:") } else { format!("{kind}:{name}#{}:", same.saturating_add(1)) }
}

/// The id prefixes of the entries of one group, in order.
pub fn id_prefixes(kind: EntryKind, group: &[Snippet]) -> Vec<String> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    group
        .iter()
        .map(|e| {
            let count = seen.entry(e.name.as_str()).or_insert(0);
            let same = *count;
            *count = count.saturating_add(1);
            id_prefix(kind, &e.name, same)
        })
        .collect()
}

/// The rules of the prefixes and features, in the order they are compiled in, at most [`MAX_RULES`].
pub fn read_all(features: &Features) -> Vec<(EntryRef, EntryRules)> {
    let mut room = MAX_RULES;
    let mut out = Vec::with_capacity(features.prefixes.len().saturating_add(features.features.len()));
    for (kind, group) in [(EntryKind::Prefix, &features.prefixes), (EntryKind::Feature, &features.features)] {
        for ((index, snippet), prefix) in group.iter().enumerate().zip(id_prefixes(kind, group)) {
            let entry = EntryRef { kind, index };
            let rules = read(entry, snippet, &prefix, room);
            room = room.saturating_sub(rules.rules.len());
            out.push((entry, rules));
        }
    }
    out
}

/// The rules of the entry that holds the rule `id`, and its index among them.
pub fn find(features: &Features, id: &str) -> Option<(EntryRules, usize)> {
    for (kind, group) in [(EntryKind::Prefix, &features.prefixes), (EntryKind::Feature, &features.features)] {
        for ((index, snippet), prefix) in group.iter().enumerate().zip(id_prefixes(kind, group)) {
            if !id.starts_with(&prefix) {
                continue;
            }
            let rules = read(EntryRef { kind, index }, snippet, &prefix, MAX_RULES);
            if let Some(at) = rules.rules.iter().position(|r| r.id == id) {
                return Some((rules, at));
            }
        }
    }
    None
}

/// The rules of one entry, at most `room` of them. `prefix` is what [`id_prefix`] gives for it.
/// A class entry has none; its glyphs are read by [`sets::Sets`].
pub fn read(entry: EntryRef, snippet: &Snippet, prefix: &str, room: usize) -> EntryRules {
    if entry.kind == EntryKind::Class {
        return EntryRules::default();
    }
    if snippet.code.len() > MAX_ENTRY_BYTES {
        return EntryRules { truncated: true, ..EntryRules::default() };
    }
    let (shown, marks) = off::uncover(&snippet.code).map_or((None, Vec::new()), |(shown, marks)| (Some(shown), marks));
    let code = shown.as_deref().unwrap_or(&snippet.code);
    let toks = tokenize(code);
    let feature = (entry.kind == EntryKind::Feature).then(|| snippet.name.clone());
    let mut reader = Reader {
        code,
        entry,
        prefix,
        room,
        now: Place { feature, ..Place::default() },
        shared: None,
        blocks: Vec::new(),
        ifdef: None,
        opened: None,
        seen: HashMap::new(),
        off: marks.into_iter().map(|o| (o.mark.end, o)).collect(),
        name: None,
        lookup: None,
        out: EntryRules { sections: vec![Section::default()], ..EntryRules::default() },
    };
    let comments = comments(code, &toks);
    let mut waiting = comments.into_iter().peekable();
    // The first token of the statement being read, and what holds there.
    let mut start = 0usize;
    let mut place = reader.place();
    // Behind the `}` of a block, up to the `;` that ends it.
    let mut closing = false;
    for (i, t) in toks.iter().enumerate() {
        while let Some(comment) = waiting.next_if(|c| c.start < t.start) {
            reader.comment(comment, i == start && !closing);
        }
        if i == start {
            place = reader.place();
        }
        let statement = toks.get(start..i).unwrap_or_default();
        match t.kind {
            Kind::Punct(b'{') => {
                reader.open(statement, t);
                closing = false;
                start = i + 1;
            }
            Kind::Punct(b'}') => {
                if !closing && let Some(last) = statement.last() {
                    reader.unread(statement, last.end, &place);
                }
                reader.close(t.end);
                closing = true;
                start = i + 1;
            }
            Kind::Punct(b';') => {
                if closing {
                    reader.closed(t.end);
                } else {
                    reader.statement(statement, t.end, &place);
                }
                closing = false;
                start = i + 1;
            }
            _ => {}
        }
    }
    for comment in waiting {
        reader.comment(comment, false);
    }
    if !closing
        && let Some(rest) = toks.get(start..)
        && let Some(last) = rest.last()
    {
        reader.unread(rest, last.end, &place);
    }
    let mut out = reader.out;
    out.shown = shown;
    out
}

/// The comments of `code`, which stand between its tokens.
fn comments(code: &str, toks: &[Tok]) -> Vec<Range<usize>> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut from = 0usize;
    for to in toks.iter().map(|t| (t.start, t.end)).chain(std::iter::once((bytes.len(), bytes.len()))) {
        let mut i = from;
        while i < to.0 {
            match bytes.get(i) {
                Some(b'#') => {
                    let end = bytes.iter().skip(i).position(|&c| crate::tokens::is_line_end(c)).map_or(bytes.len(), |n| i + n);
                    out.push(i..end);
                    i = end.max(i + 1);
                }
                Some(b) if b.is_ascii_whitespace() => i += 1,
                // An anonymous block, which the tokenizer leaves out: nothing in it is a comment.
                Some(_) => i = glyphcraft_fea::anonymous_block(code, i).map_or(to.0, |block| block.end.max(i + 1)),
                None => break,
            }
        }
        from = to.1;
    }
    out
}

/// An open block of the code.
enum Block {
    /// A named lookup.
    Lookup(Lookup),
    /// A feature or variation block, with what held before it.
    Around(Place),
    /// A block that holds no rules (tables, names, condition sets), or stands in one.
    Skipped,
    /// A block the reader does not know: the index of the `text` rule that stands for it.
    Unknown(Option<usize>),
}

/// Where a named lookup begins, and what was read before it.
struct Lookup {
    start: usize,
    /// The number of rules and of blocks the app made.
    rules: usize,
    made: usize,
    name: Option<Named>,
    flags: String,
}

struct Reader<'a> {
    code: &'a str,
    entry: EntryRef,
    prefix: &'a str,
    room: usize,
    now: Place,
    /// `now` as the rules read since its last change share it.
    shared: Option<Arc<Place>>,
    blocks: Vec<Block>,
    /// Where the open `#ifdef` or `#ifndef` starts.
    ifdef: Option<usize>,
    /// The open [`MARK`]: its maker, its start, the number of rules before it and the blocks around it.
    opened: Option<(String, usize, usize, usize)>,
    /// How often each hash occurred.
    seen: HashMap<u64, usize>,
    /// The marks of rules that are off, by where they end.
    off: HashMap<usize, Off>,
    /// The name the next rule has.
    name: Option<Named>,
    /// The lookup that was closed, up to the semicolon behind its name.
    lookup: Option<Lookup>,
    out: EntryRules,
}

impl<'a> Reader<'a> {
    fn word(&self, toks: &[Tok], at: usize) -> &'a str {
        toks.get(at).map_or("", |t| text(self.code, t))
    }

    /// The words behind the first of `toks`.
    fn words(&self, toks: &[Tok]) -> Vec<&'a str> {
        toks.iter().skip(1).map(|t| text(self.code, t)).collect()
    }

    /// What holds at this place of the code.
    fn place(&mut self) -> Arc<Place> {
        let now = &self.now;
        Arc::clone(self.shared.get_or_insert_with(|| Arc::new(now.clone())))
    }

    fn change(&mut self, with: impl FnOnce(&mut Place)) {
        with(&mut self.now);
        self.shared = None;
    }

    /// Whether the place is in a block without rules.
    fn skipping(&self) -> bool {
        matches!(self.blocks.last(), Some(Block::Skipped | Block::Unknown(_)))
    }

    /// `between`: it stands between two statements.
    fn comment(&mut self, span: Range<usize>, between: bool) {
        let line = self.code.get(span.clone()).unwrap_or_default().trim_end();
        if line == MARK_END {
            if let Some((maker, start, rules, depth)) = self.opened.take().filter(|(_, _, _, depth)| *depth == self.blocks.len()) {
                let made = rules..self.out.rules.len();
                for rule in self.out.rules.get_mut(made.clone()).unwrap_or_default() {
                    rule.maker = Some(maker.clone());
                }
                let section = self.out.sections.len().saturating_sub(1);
                self.out.made.push(Made { maker, span: start..span.end, rules: made, section, outside: depth == 0 });
            }
            self.passed(span.end);
        } else if let Some(name) = line.strip_prefix(NAME) {
            let text = name.trim();
            self.name = (between && !text.is_empty()).then(|| Named { text: text.to_string(), line: span });
        } else if let Some(maker) = line.strip_prefix(MARK) {
            self.rule_at(span.start);
            self.opened = Some((maker.trim().to_string(), span.start, self.out.rules.len(), self.blocks.len()));
        } else if line == "#ifdef VARIABLE" || line == "#ifndef VARIABLE" {
            self.ifdef = Some(span.start);
            let build = if line == "#ifdef VARIABLE" { Build::Variable } else { Build::Static };
            self.change(|p| p.build = build);
        } else if line == "#endif" {
            self.ifdef = None;
            self.change(|p| p.build = Build::Every);
            self.passed(span.end);
        }
    }

    /// A statement or block of the entry ended at `end`.
    fn passed(&mut self, end: usize) {
        if self.blocks.is_empty()
            && self.ifdef.is_none()
            && let Some(section) = self.out.sections.last_mut()
        {
            section.end = end;
            section.flags.clone_from(&self.now.flags);
        }
    }

    /// A rule or lookup starts at `start`.
    fn rule_at(&mut self, start: usize) {
        let start = self.off.get(&start).map_or(start, |o| o.mark.start);
        if self.blocks.is_empty()
            && let Some(section) = self.out.sections.last_mut()
            && section.first.is_none()
        {
            section.first = Some((self.ifdef.unwrap_or(start), self.now.flags.clone()));
        }
    }

    /// The language or the condition changed with the statement that ends at `end`.
    fn new_section(&mut self, end: usize) {
        if self.blocks.is_empty() {
            let Place { script, languages, condition, flags, .. } = self.now.clone();
            self.out.sections.push(Section { script, languages, condition, start: end, end, first: None, flags });
        }
    }

    /// A block opens at `brace`, behind the words `head`.
    fn open(&mut self, head: &[Tok], brace: &Tok) {
        let start = head.first().map_or(brace.start, |t| t.start);
        let named = self.name.take();
        if self.skipping() {
            self.blocks.push(Block::Skipped);
            return;
        }
        let at = usize::from(self.word(head, 0) == "standalone");
        let name = self.word(head, at + 1).to_string();
        let block = match self.word(head, at) {
            "lookup" => {
                self.rule_at(start);
                let (rules, made, flags) = (self.out.rules.len(), self.out.made.len(), self.now.flags.clone());
                self.change(|p| {
                    p.lookup = Some(name);
                    if p.feature.is_none() {
                        p.flags.clear();
                    }
                });
                Block::Lookup(Lookup { start, rules, made, name: named, flags })
            }
            "feature" => {
                let before = self.now.clone();
                let build = before.build;
                self.change(|p| *p = Place { feature: Some(name), build, ..Place::default() });
                Block::Around(before)
            }
            "variation" => {
                let before = self.now.clone();
                let build = before.build;
                let set = self.word(head, at + 2).to_string();
                self.change(|p| *p = Place { feature: Some(name), condition: Some(set), build, ..Place::default() });
                Block::Around(before)
            }
            "table" | "featureNames" | "cvParameters" | "conditionset" => Block::Skipped,
            _ => {
                let place = self.place();
                let index = self.unread(head, brace.end, &place);
                Block::Unknown(index)
            }
        };
        self.blocks.push(block);
    }

    /// The block that is open last closes with the `}` that ends at `end`.
    fn close(&mut self, end: usize) {
        self.name = None;
        self.lookup = None;
        match self.blocks.pop() {
            Some(Block::Lookup(lookup)) => {
                let off = self.off.contains_key(&lookup.start);
                self.change(|p| {
                    p.lookup = None;
                    if p.feature.is_none() {
                        p.flags.clear();
                    } else if off {
                        p.flags.clone_from(&lookup.flags);
                    }
                });
                self.lookup = Some(lookup);
            }
            Some(Block::Around(before)) => self.change(|p| {
                let build = p.build;
                *p = Place { build, ..before };
            }),
            Some(Block::Unknown(Some(index))) => {
                if let Some(rule) = self.out.rules.get_mut(index) {
                    rule.span.end = end;
                }
            }
            _ => {}
        }
        self.passed(end);
    }

    /// The name and semicolon behind a block end at `end`.
    fn closed(&mut self, end: usize) {
        if let Some(lookup) = self.lookup.take() {
            self.fold(lookup, end);
        }
        self.passed(end);
    }

    /// Makes the rules of `lookup`, which ends at `end`, one rule when they say one with the start or end of a word.
    fn fold(&mut self, lookup: Lookup, end: usize) {
        let off = self.off.contains_key(&lookup.start);
        let inner = self.out.rules.get(lookup.rules..).unwrap_or_default();
        // A name or a maker inside of it, or a rule that is off there, belongs to one of its lines.
        let inside = |r: &Rule| r.name.is_some() || (r.is_off() && !off);
        let own = self.out.made.len() == lookup.made && !inner.iter().any(inside);
        let folded = own.then(|| words::fold(self.code, lookup.start..end, inner)).flatten();
        if folded.is_some() || off {
            self.out.rules.truncate(lookup.rules);
        }
        let Some(folded) = folded else { return };
        let place = self.place();
        let mut rule = self.blank(lookup.start..end, &place, RuleKind::Contextual);
        rule.change = folded.change;
        rule.pattern = folded.pattern;
        rule.results = folded.results;
        rule.edges = folded.edges;
        rule.own_lookup = Some(folded.lookup);
        self.name = lookup.name;
        self.push(rule);
    }

    /// Reads the statement `toks`, whose semicolon ends at `end`.
    fn statement(&mut self, toks: &[Tok], end: usize, place: &Arc<Place>) {
        let Some(first) = toks.first() else {
            self.passed(end);
            return;
        };
        if self.skipping() {
            return;
        }
        // Only the statement right below a name has it.
        let named = self.name.take();
        if first.kind == Kind::Class && toks.get(1).is_some_and(|t| t.kind == Kind::Punct(b'=')) {
            if let (Some(from), Some(last)) = (toks.get(2), toks.last()) {
                let name = text(self.code, first).trim_start_matches('@').to_string();
                self.out.classes.push(ClassDef { name, body: from.start..last.end, mark: false });
            }
            self.passed(end);
            return;
        }
        match text(self.code, first) {
            "script" => {
                let tag = self.word(toks, 1).to_string();
                // The script in force, without a language, is not started again.
                if self.now.script.as_deref() != Some(tag.as_str()) || !self.now.languages.is_empty() {
                    self.change(|p| {
                        p.script = Some(tag);
                        p.languages.clear();
                        p.flags.clear();
                    });
                    self.new_section(end);
                }
            }
            "language" => {
                let mut tags: Vec<String> = self.words(toks).into_iter().take_while(|w| !LANGUAGE_WORDS.contains(w)).map(str::to_string).collect();
                if tags.iter().all(|t| t == "dflt") {
                    tags.clear();
                }
                self.change(|p| p.languages = tags);
                self.new_section(end);
            }
            "lookupflag" => {
                let flags = self.words(toks).join(" ");
                self.change(|p| p.flags = if flags == "0" { String::new() } else { flags });
            }
            "condition" => {
                let condition = match (toks.get(1), toks.last()) {
                    (Some(from), Some(last)) => self.code.get(from.start..last.end).map(str::to_string),
                    _ => None,
                };
                self.change(|p| p.condition = condition);
                self.new_section(end);
            }
            "markClass" => {
                let anchor = toks.iter().position(|t| t.kind == Kind::Punct(b'<'));
                if let (Some(from), Some(to), Some(class)) =
                    (toks.get(1), anchor.and_then(|at| toks.get(at)), toks.last().filter(|t| t.kind == Kind::Class))
                {
                    let name = text(self.code, class).trim_start_matches('@').to_string();
                    self.out.classes.push(ClassDef { name, body: from.start..to.start, mark: true });
                }
            }
            "subtable" | "languagesystem" | "anchorDef" | "valueRecordDef" | "parameters" | "sizemenuname" => {}
            "lookup" => {
                self.rule_at(first.start);
                self.name = named;
                let mut rule = self.blank(first.start..end, place, RuleKind::Lookup);
                rule.runs = Some(self.word(toks, 1).to_string());
                self.push(rule);
            }
            _ => {
                self.rule_at(first.start);
                self.name = named;
                let mut rule = self.blank(first.start..end, place, RuleKind::Text);
                if self.rule(toks, &mut rule).is_none() {
                    rule = self.blank(first.start..end, place, RuleKind::Text);
                }
                self.push(rule);
            }
        }
        self.passed(end);
    }

    /// Keeps a stretch of code the reader does not understand as a `text` rule; its index.
    fn unread(&mut self, toks: &[Tok], end: usize, place: &Arc<Place>) -> Option<usize> {
        let first = toks.first().filter(|_| !self.skipping())?;
        self.rule_at(first.start);
        let rule = self.blank(first.start..end, place, RuleKind::Text);
        self.push(rule)
    }

    fn blank(&self, span: Range<usize>, place: &Arc<Place>, kind: RuleKind) -> Rule {
        Rule {
            id: String::new(),
            entry: self.entry,
            span,
            kind,
            change: None,
            reverse: false,
            position: None,
            each: false,
            pattern: Pattern::default(),
            also: Vec::new(),
            results: Vec::new(),
            amounts: Vec::new(),
            runs: None,
            place: Arc::clone(place),
            maker: None,
            name: None,
            off: None,
            edges: Edges::default(),
            own_lookup: None,
            section: self.out.sections.len().saturating_sub(1),
        }
    }

    /// Adds a rule under its id; its index, or `None` when there is no room.
    fn push(&mut self, mut rule: Rule) -> Option<usize> {
        rule.name = self.name.take();
        rule.off = self.off.get(&rule.span.start).cloned();
        if self.out.rules.len() >= self.room {
            self.out.truncated = true;
            return None;
        }
        let hash = self.hash(&rule);
        let count = self.seen.entry(hash).or_insert(0);
        *count = count.saturating_add(1);
        rule.id = if *count == 1 { format!("{}{hash:016x}", self.prefix) } else { format!("{}{hash:016x}.{count}", self.prefix) };
        self.out.rules.push(rule);
        self.out.rules.len().checked_sub(1)
    }

    /// FNV-1a of the rule's words and its place: the same in every version of the app.
    fn hash(&self, rule: &Rule) -> u64 {
        let place = &rule.place;
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        let mut add = |part: &str| {
            for byte in part.bytes().chain(std::iter::once(0)) {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        for around in [&place.feature, &place.lookup, &place.script, &place.condition] {
            add(around.as_deref().unwrap_or_default());
        }
        for language in &place.languages {
            add(language);
        }
        add("");
        let code = self.code.get(rule.span.clone()).unwrap_or_default();
        for t in tokenize(code) {
            add(text(code, &t));
        }
        // Only where there are some: a rule without them keeps the id it had before they counted.
        let build = match place.build {
            Build::Every => "",
            Build::Variable => "variable",
            Build::Static => "static",
        };
        if !place.flags.is_empty() || !build.is_empty() {
            add("");
            add(&place.flags);
            add(build);
        }
        hash
    }

    /// Fills `rule` from a statement that changes or moves letters; `None` when it is not one.
    fn rule(&self, toks: &[Tok], rule: &mut Rule) -> Option<()> {
        let head = self.word(toks, 0);
        let second = self.word(toks, 1);
        match head {
            "sub" | "substitute" => self.substitution(toks.get(1..)?, rule),
            "rsub" | "reversesub" => {
                rule.reverse = true;
                self.substitution(toks.get(1..)?, rule)
            }
            "delete" | "del" => {
                let (items, rest) = self.items(toks.get(1..)?)?;
                if !rest.is_empty() || items.is_empty() {
                    return None;
                }
                self.changed(items, rule, Some(RuleKind::Delete))
            }
            "pos" | "position" => self.positioning(toks.get(1..)?, rule),
            "enum" | "enumerate" if matches!(second, "pos" | "position") => {
                rule.each = true;
                self.positioning(toks.get(2..)?, rule)
            }
            "ignore" if matches!(second, "sub" | "substitute" | "rsub" | "reversesub" | "pos" | "position") => {
                rule.reverse = matches!(second, "rsub" | "reversesub");
                let mut patterns = Vec::new();
                for part in toks.get(2..)?.split(|t| t.kind == Kind::Punct(b',')) {
                    let (items, rest) = self.items(part)?;
                    if !rest.is_empty() || items.is_empty() {
                        return None;
                    }
                    patterns.push(pattern(items)?.0);
                }
                let mut patterns = patterns.into_iter();
                rule.pattern = patterns.next()?;
                rule.also = patterns.collect();
                rule.kind = RuleKind::Exception;
                rule.position = matches!(second, "pos" | "position").then_some(Position::Contextual);
                Some(())
            }
            _ => None,
        }
    }

    /// `toks` behind `sub`.
    fn substitution(&self, toks: &[Tok], rule: &mut Rule) -> Option<()> {
        let (items, rest) = self.items(toks)?;
        if items.is_empty() {
            return None;
        }
        let Some(by) = rest.first() else {
            // Without results: the letters run lookups, or stay as they are where the rule matches.
            return items.iter().any(|i| i.marked).then(|| self.changed(items, rule, None)).flatten();
        };
        let choice = match text(self.code, by) {
            "by" => false,
            "from" => true,
            _ => return None,
        };
        let results = rest.get(1..)?;
        if !choice && results.len() == 1 && self.word(results, 0) == "NULL" {
            return self.changed(items, rule, Some(RuleKind::Delete));
        }
        let (results, rest) = self.items(results)?;
        if results.is_empty() || !rest.is_empty() || results.iter().any(|r| r.marked || !r.lookups.is_empty()) {
            return None;
        }
        let several = results.len() > 1;
        rule.results = results;
        let changed = items.iter().filter(|i| i.marked).count();
        let input = if changed == 0 { items.len() } else { changed };
        let kind = match (choice, input, several) {
            (true, ..) => RuleKind::Alternates,
            (false, _, true) => RuleKind::Multiple,
            (false, 2.., false) => RuleKind::Ligature,
            _ => RuleKind::Single,
        };
        self.changed(items, rule, Some(kind))
    }

    /// The letters of a substitution that does `kind`, contextual when some of them are marked.
    fn changed(&self, items: Vec<Item>, rule: &mut Rule, kind: Option<RuleKind>) -> Option<()> {
        let (letters, contextual) = pattern(items)?;
        rule.pattern = letters;
        if contextual {
            rule.kind = RuleKind::Contextual;
            rule.change = kind;
        } else {
            rule.kind = kind?;
        }
        Some(())
    }

    /// The letters `toks` starts with, and what comes behind them. `None` for letters that are not
    /// closed or not written as feature code writes them, or too many of them.
    fn items<'t>(&self, toks: &'t [Tok]) -> Option<(Vec<Item>, &'t [Tok])> {
        let mut out: Vec<Item> = Vec::new();
        let mut i = 0usize;
        while let Some(t) = toks.get(i) {
            if out.len() >= MAX_ITEMS {
                return None;
            }
            let word = text(self.code, t);
            match t.kind {
                Kind::Punct(b'\'') => {
                    let item = out.last_mut()?;
                    item.marked = true;
                    item.end = t.end;
                }
                Kind::Word if matches!(word, "by" | "from") => break,
                Kind::Word if word == "lookup" => {
                    let name = toks.get(i + 1).filter(|n| n.kind == Kind::Word)?;
                    let item = out.last_mut()?;
                    item.lookups.push(text(self.code, name).to_string());
                    i += 1;
                }
                _ => {
                    let (item, taken) = self.item(toks, i)?;
                    out.push(item);
                    i += taken;
                    continue;
                }
            }
            i += 1;
        }
        Some((out, toks.get(i..).unwrap_or_default()))
    }

    /// The letter or set at `toks[at]`, and how many tokens it takes.
    fn item(&self, toks: &[Tok], at: usize) -> Option<(Item, usize)> {
        let t = toks.get(at)?;
        let item = |span: Range<usize>, class: Option<String>| Item { end: span.end, span, class, lookups: Vec::new(), marked: false };
        match t.kind {
            Kind::Word | Kind::Token => Some((item(t.start..t.end, None), 1)),
            Kind::Class => Some((item(t.start..t.end, Some(text(self.code, t).trim_start_matches('@').to_string())), 1)),
            Kind::Punct(b'[') => {
                let close = close_of(toks, at)?;
                let end = toks.get(close)?.end;
                Some((item(t.start..end, None), close.checked_sub(at)?.checked_add(1)?))
            }
            _ => None,
        }
    }

    /// `toks` behind `pos`: letters, each with the amounts and points behind it.
    fn positioning(&self, toks: &[Tok], rule: &mut Rule) -> Option<()> {
        let mut items: Vec<Item> = Vec::new();
        let mut amounts: Vec<Amount> = Vec::new();
        let kind = match self.word(toks, 0) {
            "cursive" => Some(Position::Cursive),
            "base" => Some(Position::MarkToBase),
            "ligature" => Some(Position::MarkToLigature),
            "mark" => Some(Position::MarkToMark),
            _ => None,
        };
        let mut i = usize::from(kind.is_some());
        while let Some(t) = toks.get(i) {
            if items.len() >= MAX_ITEMS || amounts.len() >= MAX_ITEMS {
                return None;
            }
            let word = text(self.code, t);
            let item = items.len().checked_sub(1);
            match t.kind {
                Kind::Punct(open @ (b'<' | b'(')) => {
                    let end = closing(toks, i, open)?;
                    amounts.push(Amount { span: t.start..toks.get(end)?.end, item, mark: None });
                    i = end;
                }
                Kind::Punct(b'\'') => {
                    let item = items.last_mut()?;
                    item.marked = true;
                    item.end = t.end;
                }
                Kind::Word if word == "ligComponent" => {}
                Kind::Word if word == "mark" => {
                    let class = toks.get(i + 1).filter(|c| c.kind == Kind::Class)?;
                    amounts.last_mut()?.mark = Some(text(self.code, class).trim_start_matches('@').to_string());
                    i += 1;
                }
                Kind::Word if word == "lookup" => {
                    let name = toks.get(i + 1).filter(|n| n.kind == Kind::Word)?;
                    items.last_mut()?.lookups.push(text(self.code, name).to_string());
                    i += 1;
                }
                Kind::Word if word.parse::<f64>().is_ok_and(f64::is_finite) => amounts.push(Amount { span: t.start..t.end, item, mark: None }),
                // A number value or a property of a glyph; `$[…]` stands for glyphs.
                Kind::Token if !word.starts_with("$[") => amounts.push(Amount { span: t.start..t.end, item, mark: None }),
                _ => {
                    let (item, taken) = self.item(toks, i)?;
                    items.push(item);
                    i += taken;
                    continue;
                }
            }
            i += 1;
        }
        if items.is_empty() {
            return None;
        }
        let count = items.len();
        let (letters, contextual) = pattern(items)?;
        rule.pattern = letters;
        rule.amounts = amounts;
        rule.kind = RuleKind::Position;
        rule.position = Some(match kind {
            Some(kind) => kind,
            None if contextual => Position::Contextual,
            None if count == 1 => Position::Single,
            None => Position::Pair,
        });
        Some(())
    }
}

/// The index of the `>` or `)` that closes the bracket at `toks[at]`.
fn closing(toks: &[Tok], at: usize, open: u8) -> Option<usize> {
    let close = if open == b'<' { b'>' } else { b')' };
    let mut depth = 0usize;
    for (n, t) in toks.iter().enumerate().skip(at) {
        if t.kind == Kind::Punct(open) {
            depth += 1;
        } else if t.kind == Kind::Punct(close) {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(n);
            }
        }
    }
    None
}

/// `items` as the letters before, changed and after, and whether some were marked with a `'`.
/// Without a mark all of them are changed. `None` when other letters stand between marked ones.
fn pattern(items: Vec<Item>) -> Option<(Pattern, bool)> {
    let Some(first) = items.iter().position(|i| i.marked) else {
        return items.iter().all(|i| i.lookups.is_empty()).then(|| (Pattern { input: items, ..Pattern::default() }, false));
    };
    let mut out = Pattern::default();
    for (n, item) in items.into_iter().enumerate() {
        if n < first {
            out.before.push(item);
        } else if item.marked {
            if !out.after.is_empty() {
                return None;
            }
            out.input.push(item);
        } else {
            out.after.push(item);
        }
    }
    Some((out, true))
}
