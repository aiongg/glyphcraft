//! Rules that need glyphs the font is made without (`compile.rulesWithoutGlyphs`).
//!
//! The code is written for the whole source, and a font may be made without some of its glyphs
//! ([`GlyphOrder::with_left_out`]). [`cut`] finds what the code loses then, as rewrites of its text:
//!
//! | Code | Without the glyph |
//! |---|---|
//! | a class, by name or in place | loses the glyph; a class left empty goes, and what needs it |
//! | `sub [a b] by [a.sc b.sc];` | loses the pair, so the other pairs stay together |
//! | a rule with an empty place in its sequence or its result | goes |
//! | `<anchor …> mark @TOP` of a mark class left empty | goes; the rule goes with the last one |
//! | a lookup or feature block that has lost a rule and does nothing more | goes, with the class and anchor definitions in it kept |
//! | a call of such a lookup | goes; a contextual rule left without any becomes an `ignore` rule, as its text still keeps the later rules of its lookup from applying |
//! | `lookupflag` with an empty set of marks | `IgnoreMarks`, which skips the same glyphs |
//! | `GlyphClassDef`, `Attach`, ligature carets, `vmtx` values | lose the glyph |
//!
//! A name neither the font nor its source has stays, and is the error it always is, unless the rule
//! goes for another glyph. So text whose glyphs all are in the font at every step of its shaping is
//! shaped as in the font with every glyph.
//!
//! The pass reads tokens, not a parsed tree, and leaves what it cannot read to the compiler. It runs
//! after includes in blocks and CIDs are written out (`splice.rs`) and before anything else.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::lift::{Kind, Tok, anonymous_block, expand, next_token, split_range, word};
use crate::resolve::{Loaded, byte_order_mark, parent, resolve};
use crate::{Diagnostic, GlyphOrder, Limits, VirtualFiles};

/// Most bytes of a rule's text a report quotes.
const MAX_QUOTED: usize = 160;
/// Most missing glyphs a report names for one rule.
const MAX_NEEDS: usize = 8;
/// The comment that marks where generated rules go: its block is never empty.
const MARKER: &str = "# Automatic Code";

/// Words that are glyph names only behind a `\`.
const RESERVED: [&str; 47] = [
    "NULL",
    "anchor",
    "anchorDef",
    "anon",
    "anonymous",
    "base",
    "by",
    "conditionset",
    "contourpoint",
    "cursive",
    "device",
    "enum",
    "enumerate",
    "excludeDFLT",
    "exclude_dflt",
    "feature",
    "flag",
    "from",
    "ignore",
    "include",
    "includeDFLT",
    "include_dflt",
    "language",
    "languagesystem",
    "ligComponent",
    "ligature",
    "location",
    "lookup",
    "lookupflag",
    "mark",
    "markClass",
    "name",
    "nameid",
    "parameters",
    "pos",
    "position",
    "required",
    "reversesub",
    "rsub",
    "script",
    "sub",
    "substitute",
    "subtable",
    "table",
    "useExtension",
    "valueRecordDef",
    "variation",
];

/// A rule the code loses, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOutRule {
    /// Where it is written, as [`crate::Diagnostic`] places it.
    pub file: String,
    pub span: Range<usize>,
    /// The rule as written, on one line, its end cut off when it is long.
    pub text: String,
    /// The glyphs it needs that the font is made without, or the lookups (`lookup name`) it calls
    /// that are gone; the first few.
    pub needs: Vec<String>,
}

/// What code loses without the glyphs left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cut {
    /// By file, in order: what to write in place of ranges of its text.
    pub edits: Vec<(String, Vec<(Range<usize>, String)>)>,
    pub rules: Vec<LeftOutRule>,
    /// The tags of the features of which nothing is left.
    pub features: Vec<String>,
}

/// What `files` lose without the glyphs `order` leaves out ([`GlyphOrder::with_left_out`]), with
/// places in the files as written. A file included in a block is not read.
pub fn left_out_rules(files: &VirtualFiles, order: &GlyphOrder, limits: &Limits) -> Result<Cut, Vec<Diagnostic>> {
    let (root, files) = crate::resolve::load(files, limits)?;
    Ok(cut(&root, &files, order, limits))
}

/// A glyph name as code.
fn plain(name: &str) -> String {
    if RESERVED.contains(&name) { format!("\\{name}") } else { name.to_string() }
}

/// What the code reached from `root` loses without the glyphs `order` leaves out. Nothing for code
/// whose classes hold more than the limit, which the compile refuses.
pub(crate) fn cut(root: &str, files: &Loaded, order: &GlyphOrder, limits: &Limits) -> Cut {
    if !order.leaves_out() {
        return Cut::default();
    }
    let mut pass = Pass {
        files,
        order,
        root_dir: parent(root),
        seen: HashSet::new(),
        texts: Vec::new(),
        edits: Vec::new(),
        blocks: Vec::new(),
        stack: Vec::new(),
        classes: HashMap::new(),
        lookups: HashSet::new(),
        rules: Vec::new(),
        room: limits.class_members,
    };
    pass.file(root, 0);
    if pass.room == 0 { Cut::default() } else { pass.finish() }
}

/// A glyph of a class.
#[derive(Clone)]
struct Member {
    name: Rc<str>,
    gone: bool,
}

/// The glyphs of a class, in order, as the source has them.
#[derive(Clone, Default)]
struct Class {
    members: Vec<Member>,
    gone: usize,
    /// It holds something this pass does not read.
    unread: bool,
}

impl Class {
    fn one(name: &str, gone: bool) -> Self {
        Self { members: vec![Member { name: name.into(), gone }], gone: usize::from(gone), unread: false }
    }

    fn unread() -> Self {
        Self { unread: true, ..Self::default() }
    }

    /// Whether it had glyphs and none is left.
    fn lost(&self) -> bool {
        self.gone > 0 && self.gone == self.members.len() && !self.unread
    }

    fn add(&mut self, other: &Class) {
        self.members.extend(other.members.iter().cloned());
        self.gone = self.gone.saturating_add(other.gone);
        self.unread |= other.unread;
    }

    fn is_gone(&self, at: usize) -> bool {
        self.members.get(at).is_none_or(|m| m.gone)
    }

    /// The names left of the members at `rows`, as code.
    fn names(&self, rows: impl Iterator<Item = usize>) -> String {
        let names: Vec<String> = rows.filter_map(|at| self.members.get(at)).filter(|m| !m.gone).map(|m| plain(&m.name)).collect();
        names.join(" ")
    }

    fn left(&self) -> impl Iterator<Item = usize> + '_ {
        self.members.iter().enumerate().filter(|(_, m)| !m.gone).map(|(at, _)| at)
    }
}

/// A piece of a class in brackets: a glyph, a range or a named class.
struct Element {
    range: Range<usize>,
    class: Rc<Class>,
    /// A named class, which its own definition trims.
    named: bool,
}

/// A place in a sequence: a glyph, a named class or a class in brackets.
struct Item {
    /// Its text, without the mark behind it.
    range: Range<usize>,
    class: Rc<Class>,
    /// The pieces, for a class in brackets.
    elements: Vec<Element>,
    marked: bool,
    /// The lookups called at it, each with the range of its `lookup name`.
    calls: Vec<(String, Range<usize>)>,
}

/// `<anchor …> mark @CLASS` in a rule.
struct Attached {
    range: Range<usize>,
    /// Which component of a ligature it is at.
    component: usize,
    class: Rc<Class>,
}

/// A rule without its first word, as far as this pass reads it.
#[derive(Default)]
struct Rule {
    input: Vec<Item>,
    /// What stands behind `by` or `from`.
    output: Vec<Item>,
    by: bool,
    from: bool,
    /// It has a value, an anchor or a number.
    values: bool,
    ligature: bool,
    attached: Vec<Attached>,
}

impl Rule {
    fn items(&self) -> impl Iterator<Item = &Item> {
        self.input.iter().chain(&self.output)
    }

    fn classes(&self) -> impl Iterator<Item = &Class> {
        self.items().map(|item| &*item.class).chain(self.attached.iter().map(|a| &*a.class))
    }

    /// The missing glyphs it names.
    fn needs(&self) -> Vec<String> {
        needs(self.classes())
    }
}

/// The missing glyphs of `classes`, each once; the first few.
fn needs<'c>(classes: impl Iterator<Item = &'c Class>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for member in classes.filter(|c| c.gone > 0).flat_map(|c| &c.members).filter(|m| m.gone) {
        if out.len() >= MAX_NEEDS {
            break;
        }
        if !out.iter().any(|name| **name == *member.name) {
            out.push(member.name.to_string());
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Feature,
    Variation,
    Lookup,
    Other,
}

struct Block {
    kind: BlockKind,
    /// The tag or the lookup's name.
    name: String,
    file: usize,
    /// From its keyword to behind its last semicolon.
    range: Range<usize>,
    /// The rules, calls and inner lookups in it that still do something.
    effects: usize,
    /// Something of it is left out.
    cut: bool,
    marker: bool,
    /// The definitions in it, which hold behind it too.
    definitions: Vec<Range<usize>>,
    /// The `feature tag;` statements in it.
    features: Vec<(String, Range<usize>)>,
    gone: bool,
}

impl Block {
    /// Whether it did something and does no more.
    fn spent(&self) -> bool {
        self.cut && self.effects == 0 && !self.marker
    }
}

/// The statement being read.
#[derive(Clone)]
struct At<'a> {
    file: usize,
    text: &'a str,
    span: Range<usize>,
}

struct Pass<'a> {
    files: &'a Loaded,
    order: &'a GlyphOrder,
    root_dir: &'a str,
    seen: HashSet<&'a str>,
    /// The path and text of each file read.
    texts: Vec<(&'a str, &'a str)>,
    /// The rewrites of each file, in no order.
    edits: Vec<Vec<(Range<usize>, String)>>,
    blocks: Vec<Block>,
    /// The blocks open around the statement being read.
    stack: Vec<usize>,
    /// The classes and mark classes by name, `@` included.
    classes: HashMap<String, Rc<Class>>,
    /// The lookups that are gone.
    lookups: HashSet<String>,
    rules: Vec<LeftOutRule>,
    /// How many more class members may be read; none left ends the pass.
    room: usize,
}

impl<'a> Pass<'a> {
    fn file(&mut self, path: &str, depth: usize) {
        let files: &'a Loaded = self.files;
        let Some((path, text)) = files.get_key_value(path) else { return };
        let (path, text): (&'a str, &'a str) = (path.as_str(), &**text);
        if depth > crate::MAX_INCLUDE_DEPTH || !self.seen.insert(path) {
            return;
        }
        let file = self.texts.len();
        self.texts.push((path, text));
        self.edits.push(Vec::new());
        let bytes = text.as_bytes();
        let mut pos = byte_order_mark(text);
        let mut statement: Vec<Tok> = Vec::new();
        // The block whose closing brace was the last of the tokens before the statement.
        let mut closing: Option<usize> = None;
        let around = self.stack.len();
        while let Some(tok) = next_token(bytes, pos) {
            if self.room == 0 {
                return;
            }
            pos = tok.end.max(pos.saturating_add(1));
            match tok.kind {
                Kind::Word if statement.is_empty() && matches!(word(text, tok), "anon" | "anonymous") => match anonymous_block(text, tok.start) {
                    Some(block) => pos = block.end.max(pos),
                    None => statement.push(tok),
                },
                Kind::Punct(b'{') => {
                    self.open(file, text, &statement);
                    statement.clear();
                }
                Kind::Punct(b'}') => {
                    statement.clear();
                    closing = if self.stack.len() > around { self.stack.pop() } else { None };
                }
                Kind::Punct(b';') => {
                    match (closing.take(), statement.first()) {
                        (Some(block), _) => self.close(block, text, tok.end),
                        (None, Some(first)) => self.statement(&At { file, text, span: first.start..tok.end }, &statement),
                        (None, None) => {}
                    }
                    statement.clear();
                }
                // An include statement may go without a semicolon.
                Kind::Punct(b')') if statement.first().is_some_and(|t| word(text, *t) == "include") => {
                    let raw = statement.get(2).and_then(|t| text.get(t.start..tok.start)).unwrap_or_default().trim();
                    if !self.stack.is_empty() {
                        self.effect();
                    } else if let Some(target) = resolve(self.root_dir, path, raw, |p| files.contains_key(p)) {
                        self.file(&target, depth.saturating_add(1));
                    }
                    statement.clear();
                }
                _ => statement.push(tok),
            }
        }
        // No block goes over into another file.
        self.stack.truncate(around);
    }

    // ── Blocks ──

    fn open(&mut self, file: usize, text: &str, head: &[Tok]) {
        let kind = match head.first().map_or("", |t| word(text, *t)) {
            "feature" => BlockKind::Feature,
            "variation" => BlockKind::Variation,
            "lookup" => BlockKind::Lookup,
            _ => BlockKind::Other,
        };
        let name = head.get(1).and_then(|t| text.get(t.start..t.end)).unwrap_or_default().trim_matches('"').to_string();
        let start = head.first().map_or(0, |t| t.start);
        self.stack.push(self.blocks.len());
        self.blocks.push(Block {
            kind,
            name,
            file,
            range: start..start,
            effects: 0,
            cut: false,
            marker: false,
            definitions: Vec::new(),
            features: Vec::new(),
            gone: false,
        });
    }

    /// The block `at`, taken off the stack, ends at `end`. Whether a lookup is gone is known here,
    /// before the code that may call it.
    fn close(&mut self, at: usize, text: &str, end: usize) {
        let Some(block) = self.blocks.get_mut(at) else { return };
        block.range.end = end;
        block.marker = text.get(block.range.clone()).is_some_and(|t| t.contains(MARKER));
        let is_lookup = block.kind == BlockKind::Lookup;
        block.gone = is_lookup && block.spent();
        let (gone, definitions) = (block.gone, block.definitions.clone());
        if gone {
            self.lookups.insert(block.name.clone());
        }
        if let Some(around) = self.around() {
            around.definitions.extend(definitions);
            around.cut |= gone;
            around.effects = around.effects.saturating_add(usize::from(is_lookup && !gone));
        }
    }

    /// The innermost open block.
    fn around(&mut self) -> Option<&mut Block> {
        self.stack.last().and_then(|at| self.blocks.get_mut(*at))
    }

    /// The statement being read still does something.
    fn effect(&mut self) {
        if let Some(block) = self.around() {
            block.effects = block.effects.saturating_add(1);
        }
    }

    fn define(&mut self, span: Range<usize>) {
        if let Some(block) = self.around() {
            block.definitions.push(span);
        }
    }

    fn edit(&mut self, file: usize, range: Range<usize>, with: impl Into<String>) {
        if let Some(edits) = self.edits.get_mut(file) {
            edits.push((range, with.into()));
        }
    }

    /// Reports the rule at `at` as left out, for want of `needs`.
    fn report(&mut self, at: &At<'_>, needs: Vec<String>) {
        let words = at.text.get(at.span.clone()).unwrap_or_default().split_whitespace();
        let mut text = words.collect::<Vec<_>>().join(" ");
        if text.len() > MAX_QUOTED {
            let end = (0..=MAX_QUOTED).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
            text.truncate(end);
            text.push('…');
        }
        let file = self.texts.get(at.file).map(|(path, _)| path.to_string()).unwrap_or_default();
        self.rules.push(LeftOutRule { file, span: at.span.clone(), text, needs });
        if let Some(block) = self.around() {
            block.cut = true;
        }
    }

    /// Takes out the rule at `at`.
    fn goes(&mut self, at: &At<'_>, needs: Vec<String>) {
        self.report(at, needs);
        self.edit(at.file, at.span.clone(), " ");
    }

    // ── Statements ──

    fn statement(&mut self, at: &At<'_>, tokens: &[Tok]) {
        let Some((first, rest)) = tokens.split_first() else { return };
        let is_second = |words: &[&str]| rest.first().is_some_and(|t| words.contains(&word(at.text, *t)));
        match word(at.text, *first) {
            name if name.starts_with('@') => self.class_definition(at, name, rest),
            "markClass" => self.mark_class(at, rest),
            "anchorDef" | "valueRecordDef" => self.define(at.span.clone()),
            "lookup" => {
                let name = rest.first().map_or("", |t| word(at.text, *t));
                if self.lookups.contains(name) {
                    self.edit(at.file, at.span.clone(), " ");
                    if let Some(block) = self.around() {
                        block.cut = true;
                    }
                } else {
                    self.effect();
                }
            }
            "feature" => {
                let tag = rest.first().map_or("", |t| word(at.text, *t)).to_string();
                if let Some(block) = self.around() {
                    block.features.push((tag, at.span.clone()));
                }
            }
            "parameters" => self.effect(),
            "sub" | "substitute" | "rsub" | "reversesub" => self.substitution(at, *first, rest),
            "pos" | "position" => self.position(at, *first, rest),
            "enum" | "enumerate" if is_second(&["pos", "position"]) => {
                if let Some((head, rest)) = rest.split_first() {
                    self.position(at, *head, rest);
                }
            }
            "ignore" => {
                let patterns = rest.get(1..).unwrap_or_default();
                if let Some(needs) = self.patterns(at, patterns) {
                    self.goes(at, needs);
                }
            }
            "except" => self.except(at, *first, rest),
            "lookupflag" => self.lookup_flag(at, rest),
            "GlyphClassDef" => {
                for slot in rest.split(|t| t.is(b',')) {
                    let Some((item, _)) = self.item(at.text, slot, 0) else { continue };
                    if item.class.lost() {
                        self.edit(at.file, item.range, " ");
                    } else {
                        self.trim(at.file, &item);
                    }
                }
            }
            "Attach" | "LigatureCaretByPos" | "LigatureCaretByIndex" | "LigatureCaretByDev" | "VertOriginY" | "VertAdvanceY" => {
                if let Some((item, _)) = self.item(at.text, rest, 0) {
                    if item.class.lost() {
                        self.edit(at.file, at.span.clone(), " ");
                    } else {
                        self.trim(at.file, &item);
                    }
                }
            }
            _ => {}
        }
    }

    /// `@NAME = …;`, `rest` from its `=` on.
    fn class_definition(&mut self, at: &At<'_>, name: &str, rest: &[Tok]) {
        let Some((_, value)) = rest.split_first().filter(|(t, _)| t.is(b'=')) else { return };
        let value = match value.first() {
            Some(open) if open.is(b'[') => value.get(1..).unwrap_or_default(),
            _ => value,
        };
        let value = value.split(|t| t.is(b']')).next().unwrap_or_default();
        let elements = self.elements(at.text, value);
        let class = self.join(&elements);
        if class.lost() {
            self.edit(at.file, at.span.clone(), " ");
        } else {
            self.trim_elements(at.file, &elements);
            self.define(at.span.clone());
        }
        self.classes.insert(name.to_string(), class);
    }

    /// `markClass glyphs <anchor …> @NAME;`: adds to the class.
    fn mark_class(&mut self, at: &At<'_>, rest: &[Tok]) {
        let Some((item, _)) = self.item(at.text, rest, 0) else { return };
        let Some(name) = rest.last().map(|t| word(at.text, *t)).filter(|name| name.starts_with('@')) else { return };
        if item.class.lost() {
            self.edit(at.file, at.span.clone(), " ");
        } else {
            self.trim(at.file, &item);
            self.define(at.span.clone());
        }
        self.room = self.room.saturating_sub(item.class.members.len());
        Rc::make_mut(self.classes.entry(name.to_string()).or_default()).add(&item.class);
    }

    fn lookup_flag(&mut self, at: &At<'_>, rest: &[Tok]) {
        // Marks outside an empty set are all marks.
        let mut ignored = rest.iter().any(|t| word(at.text, *t) == "IgnoreMarks");
        for (i, tok) in rest.iter().enumerate() {
            if !matches!(word(at.text, *tok), "MarkAttachmentType" | "UseMarkFilteringSet") {
                continue;
            }
            let Some((item, _)) = self.item(at.text, rest, i.saturating_add(1)) else { continue };
            if item.class.lost() {
                self.edit(at.file, tok.start..item.range.end, if ignored { " " } else { "IgnoreMarks" });
                ignored = true;
            } else {
                self.trim(at.file, &item);
            }
        }
    }

    // ── Rules ──

    /// The substitution at `at`, which `head` begins and `rest` goes on.
    fn substitution(&mut self, at: &At<'_>, head: Tok, rest: &[Tok]) {
        let Some(rule) = self.rule(at.text, rest, false) else { return self.effect() };
        if rule.classes().any(Class::lost) {
            return self.goes(at, rule.needs());
        }
        if let Some((paired, rows)) = pairs(&rule) {
            if rows.is_empty() {
                return self.goes(at, rule.needs());
            }
            for item in rule.items() {
                if paired.iter().any(|p| std::ptr::eq(*p, item)) {
                    self.pick(at.file, item, &rows);
                } else {
                    self.trim(at.file, item);
                }
            }
            return self.effect();
        }
        for item in rule.items() {
            self.trim(at.file, item);
        }
        self.calls(at, head, &rule);
    }

    fn position(&mut self, at: &At<'_>, head: Tok, rest: &[Tok]) {
        let Some(rule) = self.rule(at.text, rest, true) else { return self.effect() };
        let marks_lost = !rule.attached.is_empty() && rule.attached.iter().all(|a| a.class.lost());
        if marks_lost || rule.items().any(|item| item.class.lost()) {
            return self.goes(at, rule.needs());
        }
        for item in rule.items() {
            self.trim(at.file, item);
        }
        let mut emptied: HashSet<usize> = HashSet::new();
        for lost in rule.attached.iter().filter(|a| a.class.lost()) {
            // A component of a ligature keeps its place.
            let held = rule.attached.iter().any(|a| a.component == lost.component && !a.class.lost());
            let null = rule.ligature && !held && emptied.insert(lost.component);
            self.edit(at.file, lost.range.clone(), if null { "<anchor NULL>" } else { " " });
        }
        self.calls(at, head, &rule);
    }

    /// Takes out the calls of lookups that are gone. A rule left with nothing to do becomes an
    /// `ignore` rule.
    fn calls(&mut self, at: &At<'_>, head: Tok, rule: &Rule) {
        let (gone, held): (Vec<_>, Vec<_>) = rule.input.iter().flat_map(|item| &item.calls).partition(|(name, _)| self.lookups.contains(name));
        for (_, range) in &gone {
            self.edit(at.file, range.clone(), " ");
        }
        if gone.is_empty() || !held.is_empty() || rule.values {
            return self.effect();
        }
        self.edit(at.file, head.start..head.start, "ignore ");
        let mut needs: Vec<String> = Vec::new();
        for (name, _) in gone {
            let need = format!("lookup {name}");
            if needs.len() < MAX_NEEDS && !needs.contains(&need) {
                needs.push(need);
            }
        }
        self.report(at, needs);
    }

    /// Takes out the patterns, separated by commas, that can match nothing any more. When none is
    /// left nothing is changed, and the missing glyphs come back.
    fn patterns(&mut self, at: &At<'_>, tokens: &[Tok]) -> Option<Vec<String>> {
        let read: Vec<(Range<usize>, Option<Rule>)> =
            tokens.split(|t| t.is(b',')).filter_map(|p| Some((p.first()?.start..p.last()?.end, self.rule(at.text, p, false)))).collect();
        let lost = |rule: &Option<Rule>| rule.as_ref().is_some_and(|r| r.classes().any(Class::lost));
        let Some(kept) = read.iter().position(|(_, rule)| !lost(rule)) else {
            return (!read.is_empty()).then(|| needs(read.iter().flat_map(|(_, rule)| rule).flat_map(Rule::classes)));
        };
        for (i, (range, rule)) in read.iter().enumerate() {
            if !lost(rule) {
                for item in rule.iter().flat_map(Rule::items) {
                    self.trim(at.file, item);
                }
                continue;
            }
            // With the comma on the side of a pattern that stays.
            let range = if i < kept {
                range.start..read.get(i.saturating_add(1)).map_or(range.end, |(next, _)| next.start)
            } else {
                i.checked_sub(1).and_then(|before| read.get(before)).map_or(range.start, |(before, _)| before.end)..range.end
            };
            self.edit(at.file, range, " ");
        }
        None
    }

    /// `except patterns sub …;`: patterns, then a rule.
    fn except(&mut self, at: &At<'_>, head: Tok, rest: &[Tok]) {
        let verbs = ["sub", "substitute", "rsub", "reversesub", "pos", "position", "enum", "enumerate"];
        let Some(verb) = rest.iter().position(|t| verbs.contains(&word(at.text, *t))) else { return };
        let (patterns, rule) = rest.split_at(verb);
        let Some(start) = rule.first().map(|t| t.start) else { return };
        let reported = self.rules.len();
        self.statement(&At { span: start..at.span.end, ..at.clone() }, rule);
        // Without its rule an exception has nothing to except.
        let range = if self.rules.len() > reported || self.patterns(at, patterns).is_some() { head.start..start } else { return };
        self.edit(at.file, range, " ");
    }

    // ── Reading ──

    /// The rule in `tokens`, its first word not among them; `None` when a bracket is not closed.
    fn rule(&mut self, text: &str, tokens: &[Tok], positions: bool) -> Option<Rule> {
        let mut rule = Rule::default();
        let mut anchor: Option<usize> = None;
        let mut component = 0usize;
        let mut i = 0usize;
        while let Some(tok) = tokens.get(i).copied() {
            let behind = i.saturating_add(1);
            match tok.kind {
                Kind::Punct(open @ (b'<' | b'(')) => {
                    rule.values = true;
                    anchor = Some(tok.start);
                    i = group_end(tokens, i, open)?;
                }
                Kind::Punct(b'\'') => {
                    if let Some(item) = rule.input.last_mut().filter(|_| !(rule.by || rule.from)) {
                        item.marked = true;
                    }
                    i = behind;
                }
                Kind::Punct(b'[') => self.push(text, tokens, &mut i, &mut rule)?,
                Kind::Punct(_) | Kind::Str => i = behind,
                Kind::Word => {
                    let name = word(text, tok);
                    let next = tokens.get(behind).copied();
                    let next_word = next.map_or("", |t| word(text, t));
                    i = behind;
                    match name {
                        "by" => rule.by = true,
                        "from" => rule.from = true,
                        "NULL" => rule.values |= positions,
                        "lookup" => {
                            if let (Some(next), Some(item)) = (next, rule.input.last_mut()) {
                                item.calls.push((next_word.to_string(), tok.start..next.end));
                                i = behind.saturating_add(1);
                            }
                        }
                        "mark" if positions && anchor.is_some() && next_word.starts_with('@') => {
                            let class = self.named(next_word);
                            let range = anchor.take().unwrap_or(tok.start)..next.map_or(tok.end, |t| t.end);
                            rule.attached.push(Attached { range, component, class });
                            i = behind.saturating_add(1);
                        }
                        "ligComponent" if positions => component = component.saturating_add(1),
                        "ligature" if positions => rule.ligature = true,
                        "base" | "mark" | "cursive" if positions => {}
                        _ if is_number(name) && !self.order.knows(name) => rule.values = true,
                        _ => {
                            i = i.saturating_sub(1);
                            self.push(text, tokens, &mut i, &mut rule)?;
                        }
                    }
                }
            }
        }
        Some(rule)
    }

    /// Adds the place at `tokens[*i]` to `rule` and goes on behind it.
    fn push(&mut self, text: &str, tokens: &[Tok], i: &mut usize, rule: &mut Rule) -> Option<()> {
        let (item, end) = self.item(text, tokens, *i)?;
        *i = end;
        if rule.by || rule.from {
            rule.output.push(item)
        } else {
            rule.input.push(item)
        }
        Some(())
    }

    /// The glyph or class at `tokens[at]`, and the index behind it.
    fn item(&mut self, text: &str, tokens: &[Tok], at: usize) -> Option<(Item, usize)> {
        let first = tokens.get(at).copied()?;
        let item = |range, class, elements| Item { range, class, elements, marked: false, calls: Vec::new() };
        if first.is(b'[') {
            let close = tokens.iter().enumerate().skip(at).find(|(_, t)| t.is(b']')).map(|(i, _)| i)?;
            let elements = self.elements(text, tokens.get(at.saturating_add(1)..close)?);
            let class = self.join(&elements);
            return Some((item(first.start..tokens.get(close)?.end, class, elements), close.saturating_add(1)));
        }
        if first.kind != Kind::Word {
            return None;
        }
        let name = word(text, first);
        let class = if name.starts_with('@') { self.named(name) } else { Rc::new(self.glyph(name)) };
        Some((item(first.start..first.end, class, Vec::new()), at.saturating_add(1)))
    }

    /// The class called `name`; one that is not defined is left to the compiler.
    fn named(&self, name: &str) -> Rc<Class> {
        self.classes.get(name).cloned().unwrap_or_else(|| Rc::new(Class::unread()))
    }

    /// The class of the one glyph a word names.
    fn glyph(&self, name: &str) -> Class {
        let bare = name.strip_prefix('\\').unwrap_or(name);
        // A CID the font has none of, or a token of another syntax.
        if name.starts_with('$') || (bare.len() < name.len() && bare.starts_with(|c: char| c.is_ascii_digit())) {
            return Class::unread();
        }
        Class::one(bare, self.order.is_left_out(bare))
    }

    /// The pieces of a class, from the tokens in its brackets.
    fn elements(&mut self, text: &str, tokens: &[Tok]) -> Vec<Element> {
        let mut out = Vec::new();
        let mut i = 0usize;
        while let Some(tok) = tokens.get(i).copied() {
            if self.room == 0 {
                break;
            }
            let first = i;
            i = i.saturating_add(1);
            let name = word(text, tok);
            if name.is_empty() {
                continue;
            }
            if name.starts_with('@') {
                out.push(Element { range: tok.start..tok.end, class: self.named(name), named: true });
                continue;
            }
            let bare = name.strip_prefix('\\').unwrap_or(name);
            let next = |at: usize| tokens.get(at).map_or("", |t| word(text, *t));
            // As `lift.rs` reads a range.
            let (range, last) = match next(i) {
                "-" => (expand(bare, next(i.saturating_add(1)).trim_start_matches('\\')), i.saturating_add(1)),
                to if to.len() > 1 && to.starts_with('-') && !self.order.knows(to) => (expand(bare, to.trim_start_matches('-')), i),
                _ if bare.contains('-') && !self.order.knows(bare) && !name.starts_with('$') => (split_range(self.order, bare), first),
                _ => {
                    self.room = self.room.saturating_sub(1);
                    out.push(Element { range: tok.start..tok.end, class: Rc::new(self.glyph(name)), named: false });
                    continue;
                }
            };
            let end = tokens.get(last).map_or(tok.end, |t| t.end);
            i = last.saturating_add(1);
            let class = match range {
                Some(range) => {
                    self.room = self.room.saturating_sub(range.names.len());
                    // A range stands for the glyphs of it that the source has.
                    let mut class = Class::default();
                    for name in range.names.iter().filter(|name| self.order.knows(name)) {
                        class.add(&Class::one(name, self.order.is_left_out(name)));
                    }
                    class.unread = class.members.is_empty();
                    class
                }
                None => Class::unread(),
            };
            out.push(Element { range: tok.start..end, class: Rc::new(class), named: false });
        }
        out
    }

    fn join(&mut self, elements: &[Element]) -> Rc<Class> {
        if let [one] = elements {
            return Rc::clone(&one.class);
        }
        let mut class = Class::default();
        for element in elements {
            self.room = self.room.saturating_sub(element.class.members.len());
            if self.room == 0 {
                break;
            }
            class.add(&element.class);
        }
        Rc::new(class)
    }

    // ── Writing ──

    /// Takes the missing glyphs out of a class written in place.
    fn trim(&mut self, file: usize, item: &Item) {
        self.trim_elements(file, &item.elements);
    }

    fn trim_elements(&mut self, file: usize, elements: &[Element]) {
        for element in elements.iter().filter(|e| e.class.gone > 0) {
            if element.class.lost() {
                self.edit(file, element.range.clone(), " ");
            } else if !element.named {
                self.edit(file, element.range.clone(), element.class.names(element.class.left()));
            }
        }
    }

    /// Writes `item` with the glyphs at `rows` alone.
    fn pick(&mut self, file: usize, item: &Item, rows: &[usize]) {
        if item.class.left().eq(rows.iter().copied()) {
            self.trim(file, item);
        } else {
            self.edit(file, item.range.clone(), format!("[{}]", item.class.names(rows.iter().copied())));
        }
    }

    /// Which features go, and every rewrite in order.
    fn finish(mut self) -> Cut {
        let is = |block: &Block, kind: BlockKind| block.kind == kind;
        for block in self.blocks.iter_mut().filter(|b| is(b, BlockKind::Feature) && b.features.is_empty()) {
            block.gone = block.spent();
        }
        let standing: HashSet<&str> = self.blocks.iter().filter(|b| is(b, BlockKind::Feature) && !b.gone).map(|b| b.name.as_str()).collect();
        let mut features: BTreeSet<String> = self.blocks.iter().filter(|b| is(b, BlockKind::Feature) && b.gone).map(|b| b.name.clone()).collect();
        features.retain(|tag| !standing.contains(tag.as_str()));
        // `aalt` names features written behind it.
        for block in self.blocks.iter_mut().filter(|b| is(b, BlockKind::Feature) && !b.features.is_empty()) {
            for (tag, range) in std::mem::take(&mut block.features) {
                if !features.contains(&tag) {
                    block.effects = block.effects.saturating_add(1);
                    continue;
                }
                block.cut = true;
                if let Some(edits) = self.edits.get_mut(block.file) {
                    edits.push((range, " ".into()));
                }
            }
            block.gone = block.spent();
        }
        let aalt: Vec<&Block> = self.blocks.iter().filter(|b| is(b, BlockKind::Feature) && b.name == "aalt").collect();
        if !aalt.is_empty() && aalt.iter().all(|b| b.gone) {
            features.insert("aalt".into());
        }
        // Of the `variation` blocks of a feature the first whose conditions hold applies, so an
        // empty one keeps its place while another of them does something.
        let varied: HashSet<String> = self.blocks.iter().filter(|b| is(b, BlockKind::Variation) && !b.spent()).map(|b| b.name.clone()).collect();
        for block in self.blocks.iter_mut().filter(|b| is(b, BlockKind::Variation)) {
            block.gone = !varied.contains(&block.name);
        }

        let mut out = Cut { rules: self.rules, features: features.into_iter().collect(), edits: Vec::new() };
        for (file, ((path, _), mut edits)) in self.texts.iter().zip(self.edits).enumerate() {
            let mut taken: Vec<Range<usize>> = Vec::new();
            for block in self.blocks.iter_mut().filter(|b| b.gone && b.file == file) {
                block.definitions.sort_by_key(|d| d.start);
                let mut from = block.range.start;
                for definition in &block.definitions {
                    taken.push(from..definition.start.max(from));
                    from = definition.end.max(from);
                }
                taken.push(from..block.range.end.max(from));
            }
            taken.sort_by_key(|t| (t.start, Reverse(t.end)));
            // A block in a block that goes too.
            let mut end = 0usize;
            taken.retain(|t| {
                let outside = t.end > end;
                end = end.max(t.end);
                outside
            });
            edits.retain(|(range, _)| {
                let before = taken.partition_point(|t| t.start <= range.start);
                before.checked_sub(1).and_then(|i| taken.get(i)).is_none_or(|t| range.end > t.end)
            });
            edits.extend(taken.into_iter().map(|t| (t, " ".to_string())));
            edits.sort_by_key(|(range, _)| (range.start, range.end));
            if !edits.is_empty() {
                out.edits.push((path.to_string(), edits));
            }
        }
        out
    }
}

/// Of a `by` rule with one place to replace: that place and those of the result with as many
/// glyphs, which go in pairs, and the rows of them that keep every glyph. `None` for another rule,
/// and for classes that cannot be paired, which the compiler reports.
fn pairs(rule: &Rule) -> Option<(Vec<&Item>, Vec<usize>)> {
    if !rule.by || rule.output.is_empty() || rule.items().any(|item| item.class.unread) {
        return None;
    }
    let marked = rule.input.iter().any(|item| item.marked);
    let mut targets = rule.input.iter().filter(|item| item.marked == marked);
    let (target, None) = (targets.next()?, targets.next()) else { return None };
    let count = target.class.members.len();
    let mut paired = vec![target];
    for item in rule.output.iter().filter(|item| item.class.members.len() != 1) {
        if item.class.members.len() != count {
            return None;
        }
        paired.push(item);
    }
    let rows = (0..count).filter(|row| paired.iter().all(|item| !item.class.is_gone(*row))).collect();
    Some((paired, rows))
}

/// The index behind the group that `open` (`<` or `(`) opens at `tokens[at]`.
fn group_end(tokens: &[Tok], at: usize, open: u8) -> Option<usize> {
    let close = if open == b'<' { b'>' } else { b')' };
    let mut depth = 0usize;
    for (i, tok) in tokens.iter().enumerate().skip(at) {
        if tok.is(open) {
            depth = depth.saturating_add(1);
        } else if tok.is(close) {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(i.saturating_add(1));
            }
        }
    }
    None
}

fn is_number(name: &str) -> bool {
    name.trim_start_matches(['-', '+']).starts_with(|c: char| c.is_ascii_digit())
}

#[cfg(test)]
#[path = "left_out_tests.rs"]
mod tests;
