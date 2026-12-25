//! Rules that need glyphs the font is made without (`compile.rulesWithoutGlyphs`), found in the text of
//! the code.
//!
//! The code is written for the whole source, and a font may be made without some of its glyphs
//! ([`GlyphOrder::with_left_out`]). [`cut`] finds the rules that go then, and what the text without them is.
//!
//! - An export takes the list of rules alone. The code is compiled as written, with every glyph, and the
//!   finished tables lose the glyphs (`cut.rs`). A mistake here is then a wrong line of a warning.
//! - Glyphs that leave the source take their rules out of its text ([`left_out_rules`]).
//! - A source with more glyphs than glyph ids can number is compiled from the rewritten text.
//!
//! **Every rule that stays acts on the glyphs that stay exactly as in the full font.** So text is shaped as
//! in the full font whenever all its glyphs are in the font at every step of the shaping.
//!
//! | Code | Without the glyph |
//! |---|---|
//! | a class, by name or in place | loses the glyph; a class left empty goes, and what needs it |
//! | `sub [a b] by [a.sc b.sc];` | loses the pair, so the other pairs stay together |
//! | a rule with an empty place in its sequence, or without a context and with one in its result | goes |
//! | `<anchor …> mark @TOP` of a mark class left empty | goes; the rule goes with the last one |
//! | a lookup or feature block that has lost a rule and does nothing more | goes, with the class and anchor definitions in it kept, and what a lookup block set for the rules of its feature behind it: `script`, `language` and `lookupflag` |
//! | a call of such a lookup | goes; a contextual rule left without any becomes an `ignore` rule, as its text still keeps the later rules of its lookup from applying |
//! | `sub a' b by a.sc;`, a contextual rule without its result | `ignore sub a' b;`, for the same reason; when only some glyphs of a class lose theirs, an `ignore` rule for those stands behind it |
//! | `rsub a' b by a.sc;` | `rsub a' b by a;`, which stops the later rules too |
//! | `except … sub …;` whose rule goes | becomes the `ignore` rule it begins with |
//! | `lookupflag` with an empty set of marks | `IgnoreMarks`, which skips the same glyphs |
//! | `GlyphClassDef`, `Attach`, ligature carets, `vmtx` values | lose the glyph |
//!
//! These are written so that what is left acts as it did (`joins.rs`, `records.rs`):
//!
//! - Rules of two lookups that would come to be in one are kept apart by a lookup block without rules
//!   ([`lookup_break`]), in a lookup block by an `ignore` rule of the other kind, which does nothing. Rules
//!   of one lookup that would come apart are held together by `sub [] by NULL;` before them.
//! - The name of a lookup block stands for its last lookup. When that goes, an `ignore` rule that does nothing
//!   takes its place, so that the name does not come to stand for the one before it.
//! - Where kerned classes overlap, the first subtable that has the first glyph settles the pair. A first glyph
//!   that never reached a rule for that reason goes from the rule, or the rule would begin to apply when
//!   the one before it goes; and a pair without a value keeps two subtables apart.
//! - A script or language has a record of its own only by a feature with lookups for it. Where the last one
//!   goes and text of it would then get the features of another record, an `ignore` rule that does nothing
//!   stays in its place, and its feature block with it.
//!
//! A rule that stays keeps its errors: a name neither the font nor its source has, an anchor that is not
//! defined, and classes whose sizes do not fit each other or are not known, which are left as long as they
//! were: in the source with the missing names, which are errors then. A rule that goes for a missing glyph
//! takes its own with it. One that goes because nothing ever reached it does so only when its value is a
//! number, else it stays as a rule for no pair. What the pass cannot read stays, and its block with it.
//!
//! What the classes hold together and what is written are counted against [`Limits::class_members`] and
//! [`Limits::text_bytes`], before it is made.
//!
//! The pass reads tokens, not a parsed tree, and leaves what it cannot read to the compiler. It runs
//! after includes in blocks and CIDs are written out (`splice.rs`) and before anything else.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::joins::{self, Grouping, Insert, Keys, Pairs, RuleKind, Start, Step, What, sorted};
use crate::lift::{Kind, Tok, anonymous_block, expand, next_token, split_range, word};
use crate::records::Records;
use crate::resolve::{Loaded, byte_order_mark, parent, resolve};
use crate::{Diagnostic, GlyphOrder, Limits, Severity, VirtualFiles, lookup_break};

/// Most bytes of a rule's text, and of a glyph's name, a report quotes.
const MAX_QUOTED: usize = 160;
/// Most missing glyphs a report names for one rule.
const MAX_NEEDS: usize = 8;
/// The comment that marks where generated rules go: its block is never empty.
const MARKER: &str = "# Automatic Code";
/// What the names of the lookup blocks without rules begin with, before a number.
pub const LOOKUP_END: &str = "lookup_end_";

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
    /// The rule as written, on one line, its end cut off when it is long. Empty, as `file` and `needs` are,
    /// behind so many rules that their texts would take more than [`Limits::text_bytes`].
    pub text: String,
    /// The glyphs it needs that the font is made without, or the lookups (`lookup name`) it calls
    /// that are gone; the first few.
    pub needs: Vec<String>,
}

/// A file, and what to write in place of ranges of its text.
type FileEdits = (String, Vec<(Range<usize>, String)>);

/// What code loses without the glyphs left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cut {
    /// By file, in order: what to write in place of ranges of its text.
    pub edits: Vec<FileEdits>,
    pub rules: Vec<LeftOutRule>,
    /// The tags of the features of which nothing is left.
    pub features: Vec<String>,
}

/// What `files` lose without the glyphs `order` leaves out ([`GlyphOrder::with_left_out`]), with
/// places in the files as written, for code that is compiled with
/// [`crate::CompileRequest::lookup_per_rule_type`] or without. A file included in a block is not read.
pub fn left_out_rules(
    files: &VirtualFiles,
    order: &GlyphOrder,
    limits: &Limits,
    lookup_per_rule_type: bool,
    code: &SourceCode<'_>,
) -> Result<Cut, Vec<Diagnostic>> {
    let (root, files) = crate::resolve::load(files, limits)?;
    rewrites(&root, &files, order, limits, Purpose { source: true, lookup_per_rule_type }, code)
}

/// What the files given to [`left_out_rules`] are in the source.
#[derive(Clone, Debug, Default)]
pub struct SourceCode<'a> {
    /// The paths of the files that are written anew afterwards: no rule in them is relied on or written to keep a
    /// language's record.
    pub remade: HashSet<&'a str>,
    /// By path, the text of a file as the source has it, where the file has stand-ins of the same length for what
    /// this pass cannot read. What is copied comes from here.
    pub written: HashMap<&'a str, &'a str>,
    /// Names with [`LOOKUP_END`] that code outside the files has: no lookup is called so.
    pub reserved: HashSet<String>,
}

/// What the rewritten code is for.
#[derive(Clone, Copy)]
pub(crate) struct Purpose {
    /// It is to stand in the source, else to be compiled. The source may use classes of code that is not among
    /// the files.
    pub(crate) source: bool,
    /// [`crate::CompileRequest::lookup_per_rule_type`]
    pub(crate) lookup_per_rule_type: bool,
}

/// A glyph name as code.
fn plain(name: &str) -> String {
    if RESERVED.contains(&name) { format!("\\{name}") } else { name.to_string() }
}

/// What the code reached from `root` loses without the glyphs `order` leaves out. Refused: classes that hold
/// more than the limit together, and more rewritten code than the files may hold.
pub(crate) fn cut(root: &str, files: &Loaded, order: &GlyphOrder, limits: &Limits, purpose: Purpose) -> Result<Cut, Vec<Diagnostic>> {
    rewrites(root, files, order, limits, purpose, &SourceCode::default())
}

fn rewrites(
    root: &str,
    files: &Loaded,
    order: &GlyphOrder,
    limits: &Limits,
    purpose: Purpose,
    code: &SourceCode<'_>,
) -> Result<Cut, Vec<Diagnostic>> {
    if !order.leaves_out() {
        return Ok(Cut::default());
    }
    let mut pass = Pass {
        files,
        code,
        order,
        limits,
        purpose,
        root_dir: parent(root),
        seen: HashSet::new(),
        texts: Vec::new(),
        edits: Vec::new(),
        blocks: Vec::new(),
        stack: Vec::new(),
        classes: HashMap::new(),
        lookups: HashSet::new(),
        rules: Vec::new(),
        room: limits.class_members.saturating_add(1),
        written: 0,
        reported: 0,
        others: HashMap::new(),
        anchors: HashSet::new(),
        lookup_names: HashSet::new(),
        grouped: false,
        noted: false,
        grouping: Grouping::default(),
        steps: Vec::new(),
        pairs: Pairs::default(),
        flags: (0, 0),
        flag_ids: HashMap::from([(Flags::default(), 0)]),
        first_system: None,
        system: (String::new(), true),
        marked: HashSet::new(),
        records: Records::default(),
    };
    pass.file(root, 0);
    pass.refused()?;
    pass.finish()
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
    /// It holds a name that neither the font nor its source has, which is an error.
    unknown: bool,
}

impl Class {
    fn one(name: &str, gone: bool) -> Self {
        Self { members: vec![Member { name: name.into(), gone }], gone: usize::from(gone), ..Self::default() }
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
        self.unknown |= other.unknown;
    }

    fn is_gone(&self, at: usize) -> bool {
        self.members.get(at).is_none_or(|m| m.gone)
    }

    /// The names left of the members at `rows`.
    fn names<'c>(&'c self, rows: impl Iterator<Item = usize> + Clone + 'c) -> impl Iterator<Item = &'c str> + Clone + 'c {
        rows.filter_map(move |at| self.members.get(at)).filter(|m| !m.gone).map(|m| &*m.name)
    }

    fn left(&self) -> impl Iterator<Item = usize> + Clone + '_ {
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
    /// Behind its mark, when it has one.
    end: usize,
    class: Rc<Class>,
    /// The pieces, for a class in brackets.
    elements: Vec<Element>,
    /// It is written as a class, if only of one glyph.
    is_class: bool,
    marked: bool,
    /// The lookups called at it, each with the range of its `lookup name`.
    calls: Vec<(String, Range<usize>)>,
}

/// `<anchor …> mark @CLASS` in a rule.
struct Attached {
    range: Range<usize>,
    /// The name of its class.
    name: Range<usize>,
    /// Its anchor has a name that is not defined, which is an error.
    undefined: bool,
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
    /// Where `by` or `from` stands.
    result: Option<usize>,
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

    fn marked(&self) -> bool {
        self.input.iter().any(|item| item.marked)
    }

    /// Whether it has a place without a glyph.
    fn lost(&self) -> bool {
        self.classes().any(Class::lost)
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
        let name = quoted(&member.name);
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// `text`, its end cut off when it is long.
fn quoted(text: &str) -> String {
    if text.len() <= MAX_QUOTED {
        return text.to_string();
    }
    let end = (0..=MAX_QUOTED).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    format!("{}…", text.get(..end).unwrap_or_default())
}

/// What a `lookupflag` statement sets: the keywords' bits, and the glyphs of its two classes.
#[derive(Default, PartialEq, Eq, Hash)]
struct Flags {
    bits: u16,
    attachment: Option<Vec<u32>>,
    filter: Option<Vec<u32>>,
}

/// The bits that are read of a number; the others say nothing here.
const FLAG_BITS: u16 = 0x1F;
const IGNORE_MARKS: u16 = 8;

/// What becomes of the patterns of an `ignore` rule.
struct Patterns {
    /// None is left, for want of these glyphs. Nothing is changed then.
    lost: Option<Vec<String>>,
    /// Behind the first glyph of each that is left and has no mark.
    unmarked: Vec<usize>,
}

/// Where a rule stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Excepted {
    /// By itself.
    No,
    /// Behind `except`, whose patterns stay or go. Without a mark every glyph of a `by` rule is marked.
    Kept,
    Lost,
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
    /// The `script`, `language` and `lookupflag` statements of a lookup block, in order, with whether each is
    /// a `lookupflag`: in a feature they hold behind the block.
    states: Vec<(Range<usize>, bool)>,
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
    code: &'a SourceCode<'a>,
    order: &'a GlyphOrder,
    root_dir: &'a str,
    limits: &'a Limits,
    purpose: Purpose,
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
    /// How many more class members may be read; none left ends the pass, as does more text than fits.
    room: usize,
    /// The bytes written in place of others, and those of the reports.
    written: usize,
    reported: usize,
    /// The numbers of the names that are no glyph of the font.
    others: HashMap<Rc<str>, u32>,
    /// The names of the anchors defined so far.
    anchors: HashSet<String>,
    /// The names of all lookup blocks.
    lookup_names: HashSet<String>,
    /// The rules being read are put into lookups; those of `aalt` are not.
    grouped: bool,
    /// The last step is a rule of the statement being read.
    noted: bool,
    grouping: Grouping,
    steps: Vec<Step>,
    /// The subtables of the last pair lookup.
    pairs: Pairs,
    /// The numbers of the lookup flags in force in the full font and in the smaller one.
    flags: (usize, usize),
    flag_ids: HashMap<Flags, usize>,
    /// The script of the first `languagesystem`, and whether its language is the default one.
    first_system: Option<(String, bool)>,
    /// The same of the language system in force.
    system: (String, bool),
    /// The features whose `# Automatic Code` has been read: a second one is a comment like any other.
    marked: HashSet<String>,
    records: Records,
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
            if self.stopped() {
                return;
            }
            if text.get(pos..tok.start).is_some_and(|gap| gap.contains(MARKER)) {
                self.marker(file, pos);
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
                        self.included(file, statement.first().map_or(tok.start, |t| t.start));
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

    /// Whether the limits have ended the pass.
    fn stopped(&self) -> bool {
        self.room == 0 || self.written > self.limits.text_bytes
    }

    fn refused(&self) -> Result<(), Vec<Diagnostic>> {
        let message = if self.room == 0 {
            format!("glyph classes expand to more than {} glyphs in all", self.limits.class_members)
        } else if self.stopped() {
            format!("the feature code is larger than {} bytes", self.limits.text_bytes)
        } else {
            return Ok(());
        };
        Err(vec![Diagnostic::request(Severity::Error, message)])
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
        let number = self.blocks.len();
        if self.stack.is_empty() {
            self.grouped = match kind {
                BlockKind::Feature => !matches!(name.as_str(), "aalt" | "size"),
                BlockKind::Variation | BlockKind::Lookup => true,
                BlockKind::Other => false,
            };
            self.flags = (0, 0);
            self.system = self.first_system.clone().unwrap_or_else(|| ("DFLT".into(), true));
            self.ends(file, start, What::Root(number));
            self.records.begin((self.grouped && kind != BlockKind::Lookup).then_some(number));
        } else if kind == BlockKind::Lookup {
            self.ends(file, start, What::Open(number));
            self.records.at((file, start));
        }
        if kind == BlockKind::Lookup {
            self.lookup_names.insert(name.trim_start_matches('\\').to_string());
        }
        self.stack.push(number);
        self.blocks.push(Block {
            kind,
            name,
            file,
            range: start..start,
            effects: 0,
            cut: false,
            marker: false,
            definitions: Vec::new(),
            states: Vec::new(),
            features: Vec::new(),
            gone: false,
        });
    }

    /// The block `at`, taken off the stack, ends at `end`. Whether a lookup is gone is known here,
    /// before the code that may call it.
    fn close(&mut self, at: usize, text: &str, end: usize) {
        let in_block = !self.stack.is_empty();
        let Some(block) = self.blocks.get_mut(at) else { return };
        block.range.end = end;
        block.marker = text.get(block.range.clone()).is_some_and(|t| t.contains(MARKER));
        let is_lookup = block.kind == BlockKind::Lookup;
        block.gone = is_lookup && block.spent();
        let (file, gone, definitions) = (block.file, block.gone, block.definitions.clone());
        if gone && in_block {
            let last = |i: usize| !block.states.get(i.saturating_add(1)).is_some_and(|(_, flags)| *flags);
            let states = block.states.iter().enumerate().filter(|(i, (_, flags))| !flags || last(*i));
            block.definitions.extend(states.map(|(_, (range, _))| range.clone()));
        }
        if gone {
            self.lookups.insert(block.name.clone());
        } else if is_lookup {
            self.lookups.remove(&block.name);
        }
        if is_lookup {
            self.records.define(&block.name, at);
            self.ends(file, end, What::Close(at));
        }
        if let Some(around) = self.around() {
            around.definitions.extend(definitions);
            around.cut |= gone;
            around.effects = around.effects.saturating_add(usize::from(is_lookup && !gone));
        }
    }

    /// `# Automatic Code` in the text from `at` on, where the rules made for the font go.
    fn marker(&mut self, file: usize, at: usize) {
        let [block] = self.stack.as_slice() else { return };
        let Some(block) = self.blocks.get(*block).filter(|b| b.kind == BlockKind::Feature) else { return };
        if self.marked.insert(block.name.clone()) {
            self.ends(file, at, What::Ends);
        }
    }

    // ── Lookups ──

    /// The lookup before the place `at` ends there in the full font, for `what`.
    fn ends(&mut self, file: usize, at: usize, what: What) {
        self.grouping.end();
        self.steps.push(Step { file, at, what });
    }

    /// Notes a rule that stands from `start` on.
    fn note(&mut self, file: usize, start: usize, kind: RuleKind) {
        self.noted = self.grouped;
        if !self.grouped {
            return;
        }
        let inside = self.in_lookup();
        // `split.rs` keeps the types apart that stand in a feature block itself.
        let apart = self.purpose.lookup_per_rule_type && self.around().is_some_and(|block| block.kind == BlockKind::Feature);
        let (group, begins) = self.grouping.rule(kind, self.flags.0, apart);
        if begins && kind == RuleKind::PosPair {
            self.pairs = Pairs::default();
        }
        self.steps.push(Step { file, at: start, what: What::Rule { kind, kept: true, group, flags: self.flags.1, apart, inside } });
        let lookup = self.stack.last().copied().filter(|_| inside);
        self.records.rule(kind.positions(), (file, start), lookup);
    }

    /// Whether the statement being read is in a lookup block.
    fn in_lookup(&mut self) -> bool {
        self.around().is_some_and(|block| block.kind == BlockKind::Lookup)
    }

    /// An include statement in a block, at `start`. Its file is not read, so what is in it stays unknown.
    fn included(&mut self, file: usize, start: usize) {
        self.effect();
        if self.grouped {
            let (group, inside) = (self.grouping.other(), self.in_lookup());
            self.ends(file, start, What::Included { group, inside });
        }
    }

    /// `lookup NAME;` at `at`, whose lookup is there or gone.
    fn call(&mut self, at: &At<'_>, kept: bool) {
        if self.grouped && self.in_lookup() && !self.grouping.is_open() {
            let group = self.grouping.other();
            self.steps.push(Step { file: at.file, at: at.span.start, what: What::Calls { group, kept } });
        }
    }

    /// The rule noted last goes.
    fn leaves(&mut self) {
        if let Some(Step { what: What::Rule { kept, .. }, .. }) = self.steps.last_mut().filter(|_| self.noted) {
            *kept = false;
            self.records.leaves();
        }
    }

    /// `script TAG;` or `language TAG …;`, `rest` from the tag on.
    fn language_system(&mut self, at: &At<'_>, is_script: bool, rest: &[Tok]) {
        let tag = rest.first().and_then(|t| at.text.get(t.start..t.end)).unwrap_or_default().trim_matches('"').to_string();
        if is_script {
            // The script in force with the default language keeps the lookup flags.
            let system = (tag.clone(), true);
            if self.system != system {
                self.flags = (0, 0);
            }
            self.system = system;
        } else {
            self.system.1 = tag == "dflt";
        }
        self.state(at, false);
        self.ends(at.file, at.span.start, What::Ends);
        let excludes = rest.iter().any(|t| matches!(word(at.text, *t), "exclude_dflt" | "excludeDFLT"));
        self.records.system(&tag, is_script, excludes);
    }

    /// The statement at `at` holds for the rules behind it.
    fn state(&mut self, at: &At<'_>, is_flags: bool) {
        if let Some(block) = self.around().filter(|block| block.kind == BlockKind::Lookup) {
            block.states.push((at.span.clone(), is_flags));
        }
    }

    fn flags_number(&mut self, flags: Flags) -> usize {
        let next = self.flag_ids.len();
        *self.flag_ids.entry(flags).or_insert(next)
    }

    /// The members of `class` by number: a glyph of the font by its place in it.
    fn keys(&mut self, class: &Class) -> Keys {
        let mut out = Vec::with_capacity(class.members.len());
        for member in &class.members {
            let key = match self.order.id(&member.name).filter(|_| !member.gone) {
                Some(id) => u32::from(id.to_u16()),
                None => {
                    let next = u32::try_from(self.others.len()).unwrap_or(u32::MAX).saturating_add(1 << 16);
                    *self.others.entry(Rc::clone(&member.name)).or_insert(next)
                }
            };
            out.push((key, member.gone));
        }
        out
    }

    /// The members of the first class of the pair rule at `at` that it still kerns; `None` when it
    /// says of them what it did.
    fn pair(&mut self, at: &At<'_>, rule: &Rule, enumerated: bool) -> Option<Vec<usize>> {
        let [first, second] = rule.input.as_slice() else { return None };
        self.pairs.unread |= [first, second].iter().any(|item| item.class.unread || item.class.unknown);
        if self.pairs.unread {
            return None;
        }
        let classes = !enumerated && (first.is_class || second.is_class);
        let (one, two) = (self.keys(&first.class), self.keys(&second.class));
        let start = |rows: &[usize]| Start {
            file: at.file,
            at: at.span.start,
            first: rows.iter().filter_map(|row| first.class.members.get(*row)).map(|m| Rc::clone(&m.name)).collect(),
        };
        let reached = self.pairs.rule(&one, &two, classes, start);
        if let Some(start) = reached.split {
            // A pair of the very classes of this rule has its value, where that is a number.
            let value = |range: Range<usize>| {
                let is_number = at.text.get(range.clone()).is_some_and(|text| !text.contains(['<', '(']));
                is_number.then(|| self.written(at.file, range))
            };
            let rows = reached.rows.iter().flatten().filter_map(|row| first.class.members.get(*row));
            let same = rows.map(|m| &m.name).eq(&start.first);
            let (between, behind) = match (value(first.range.end..second.range.start), value(second.range.end..at.span.end)) {
                (Some(between), Some(behind)) if same => (between, behind),
                _ => (" ", " 0;"),
            };
            let left = self.list(start.first.iter().map(|name| &**name));
            let right = self.list(second.class.names(second.class.left()));
            self.edit(start.file, start.at..start.at, format!("pos [{left}]{between}[{right}]{behind} "));
        }
        reached.rows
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

    /// What the source has at `range` of a file: all that is copied comes from here, for the text that is read may
    /// have stand-ins.
    fn written(&self, file: usize, range: Range<usize>) -> &'a str {
        let Some((path, text)) = self.texts.get(file) else { return "" };
        self.code.written.get(path).copied().unwrap_or(*text).get(range).unwrap_or_default()
    }

    fn edit(&mut self, file: usize, range: Range<usize>, with: impl Into<String>) {
        let with = with.into();
        self.written = self.written.saturating_add(with.len());
        if let Some(edits) = self.edits.get_mut(file).filter(|_| self.written <= self.limits.text_bytes) {
            edits.push((range, with));
        }
    }

    /// Reports the rule at `at` as left out, for want of `needs`.
    fn report(&mut self, at: &At<'_>, needs: Vec<String>) {
        if let Some(block) = self.around() {
            block.cut = true;
        }
        let span = at.span.clone();
        if self.reported > self.limits.text_bytes {
            self.rules.push(LeftOutRule { file: String::new(), span, text: String::new(), needs: Vec::new() });
            return;
        }
        let words = self.written(at.file, at.span.clone()).split_whitespace();
        let text = quoted(&words.collect::<Vec<_>>().join(" "));
        let file = self.texts.get(at.file).map(|(path, _)| path.to_string()).unwrap_or_default();
        self.reported =
            needs.iter().fold(self.reported.saturating_add(file.len()).saturating_add(text.len()), |n, need| n.saturating_add(need.len()));
        self.rules.push(LeftOutRule { file, span, text, needs });
    }

    /// Takes out the rule at `at`.
    fn goes(&mut self, at: &At<'_>, needs: Vec<String>) {
        self.leaves();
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
            "anchorDef" | "valueRecordDef" | "locationDef" => {
                if let Some(name) = rest.last().filter(|_| word(at.text, *first) == "anchorDef") {
                    self.anchors.insert(word(at.text, *name).to_string());
                }
                self.define(at.span.clone());
            }
            "languagesystem" => {
                let tag = |i: usize| rest.get(i).and_then(|t| at.text.get(t.start..t.end)).unwrap_or_default().trim_matches('"');
                self.first_system.get_or_insert_with(|| (tag(0).to_string(), tag(1) == "dflt"));
                self.records.declare(tag(0), tag(1));
            }
            "script" => self.language_system(at, true, rest),
            "language" => self.language_system(at, false, rest),
            "subtable" => self.pairs.subtable(),
            "lookup" => {
                let name = rest.first().map_or("", |t| word(at.text, *t));
                let gone = self.lookups.contains(name);
                self.call(at, !gone);
                if self.grouped {
                    let inside = self.in_lookup();
                    let lookup = self.stack.last().copied().filter(|_| inside);
                    self.records.call(name, (at.file, at.span.start), lookup);
                }
                if gone {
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
                // Only `aalt` names features; elsewhere this is an error.
                match self.around().filter(|block| block.name == "aalt") {
                    Some(block) => block.features.push((tag, at.span.clone())),
                    None => self.effect(),
                }
            }
            "sub" | "substitute" | "rsub" | "reversesub" => self.substitution(at, *first, rest, Excepted::No),
            "pos" | "position" => self.position(at, *first, rest, false),
            "enum" | "enumerate" if is_second(&["pos", "position"]) => {
                if let Some((head, rest)) = rest.split_first() {
                    self.position(at, *head, rest, true);
                }
            }
            "ignore" => {
                self.note(at.file, at.span.start, if is_second(&["pos", "position"]) { RuleKind::PosContext } else { RuleKind::Context });
                if let Some(needs) = self.patterns(at, rest.get(1..).unwrap_or_default()).lost {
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
            // Nothing is known of it, and it may be an error: it stays, and its block with it.
            _ => self.effect(),
        }
    }

    /// `@NAME = …;`, `rest` from its `=` on.
    fn class_definition(&mut self, at: &At<'_>, name: &str, rest: &[Tok]) {
        let Some((_, value)) = rest.split_first().filter(|(t, _)| t.is(b'=')) else { return self.effect() };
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
        let Some((item, _)) = self.item(at.text, rest, 0) else { return self.effect() };
        let Some(name) = rest.last().map(|t| word(at.text, *t)).filter(|name| name.starts_with('@')) else { return self.effect() };
        if item.class.lost() {
            self.edit(at.file, at.span.clone(), " ");
        } else {
            self.trim(at.file, &item);
            self.define(at.span.clone());
        }
        Rc::make_mut(self.classes.entry(name.to_string()).or_default()).add(&item.class);
    }

    fn lookup_flag(&mut self, at: &At<'_>, rest: &[Tok]) {
        self.state(at, true);
        let (mut full, mut left) = (Flags::default(), Flags::default());
        if let [number] = rest
            && let Ok(number) = word(at.text, *number).parse::<u16>()
        {
            full.bits = number & FLAG_BITS;
        }
        // Marks outside an empty set are all marks.
        let mut ignored = rest.iter().any(|t| word(at.text, *t) == "IgnoreMarks");
        for (i, tok) in rest.iter().enumerate() {
            let keyword = word(at.text, *tok);
            full.bits |= match keyword {
                "RightToLeft" => 1,
                "IgnoreBaseGlyphs" => 2,
                "IgnoreLigatures" => 4,
                "IgnoreMarks" => IGNORE_MARKS,
                _ => 0,
            };
            let is_attachment = match keyword {
                "MarkAttachmentType" => true,
                "UseMarkFilteringSet" => false,
                _ => continue,
            };
            let Some((item, _)) = self.item(at.text, rest, i.saturating_add(1)) else {
                self.effect();
                continue;
            };
            if item.class.unknown {
                self.effect();
            }
            let keys = self.keys(&item.class);
            let lost = item.class.lost();
            if lost {
                self.edit(at.file, tok.start..item.range.end, if ignored { " " } else { "IgnoreMarks" });
                ignored = true;
                left.bits |= IGNORE_MARKS;
            } else {
                self.trim(at.file, &item);
            }
            let kept = (!lost).then(|| sorted(&keys, false));
            if is_attachment {
                (full.attachment, left.attachment) = (Some(sorted(&keys, true)), kept);
            } else {
                (full.filter, left.filter) = (Some(sorted(&keys, true)), kept);
            }
        }
        left.bits |= full.bits;
        self.flags = (self.flags_number(full), self.flags_number(left));
    }

    // ── Rules ──

    /// The substitution at `at`, which `head` begins and `rest` goes on.
    fn substitution(&mut self, at: &At<'_>, head: Tok, rest: &[Tok], excepted: Excepted) {
        let Some(rule) = self.rule(at.text, rest, false) else { return self.effect() };
        let reverse = matches!(word(at.text, head), "rsub" | "reversesub");
        // As `lift.rs` marks the glyphs.
        let marks = excepted != Excepted::No && rule.by && !reverse && !rule.marked();
        let kind = match (rule.input.len(), rule.output.len()) {
            _ if reverse => RuleKind::Reverse,
            _ if marks || rule.marked() => RuleKind::Context,
            _ if rule.from => RuleKind::Alternate,
            (0 | 1, 0) => RuleKind::Delete,
            (0 | 1, 1) => RuleKind::Single,
            (0 | 1, _) => RuleKind::Multiple,
            _ => RuleKind::Ligature,
        };
        self.note(at.file, at.span.start, kind);
        let in_context = kind == RuleKind::Context;
        if rule.lost() {
            return match rule.input.iter().any(|item| item.class.lost()) {
                false if in_context => self.stops(at, head, &rule, marks),
                false if reverse => self.stays_itself(at, &rule),
                _ => self.goes(at, rule.needs()),
            };
        }
        match pairing(&rule) {
            Pairing::None => {
                for item in rule.items() {
                    self.trim(at.file, item);
                }
                self.calls(at, head, &rule);
            }
            Pairing::Rows(paired, rows) => {
                // The glyphs replaced that stay but lose what replaces them.
                let target = paired.first().copied();
                let without: Vec<usize> =
                    target.into_iter().flat_map(|item| item.class.left()).filter(|row| rows.binary_search(row).is_err()).collect();
                if reverse && !without.is_empty() {
                    return self.stays_itself(at, &rule);
                }
                if rows.is_empty() {
                    return if in_context && !without.is_empty() { self.stops(at, head, &rule, marks) } else { self.goes(at, rule.needs()) };
                }
                if let Some(target) = target.filter(|_| in_context && !without.is_empty()) {
                    let pattern = self.pattern(at.file, &rule, target, &without, marks);
                    self.edit(at.file, at.span.end.saturating_sub(1)..at.span.end, format!("; ignore sub {pattern};"));
                }
                for item in rule.items() {
                    if paired.iter().any(|p| std::ptr::eq(*p, item)) {
                        self.pick(at.file, item, &rows);
                    } else {
                        self.trim(at.file, item);
                    }
                }
                self.effect();
            }
            Pairing::Uneven(held) => {
                for item in rule.items() {
                    if held.iter().any(|p| std::ptr::eq(*p, item)) {
                        self.hold(at.file, item);
                    } else {
                        self.trim(at.file, item);
                    }
                }
                self.effect();
            }
        }
        if marks && excepted == Excepted::Lost {
            for item in &rule.input {
                self.edit(at.file, item.range.end..item.range.end, "'");
            }
        }
    }

    /// The contextual rule at `at` has lost its result. Its context still keeps the later rules of the lookup from
    /// applying, so it becomes an `ignore` rule. With `marks` all its glyphs are marked, which the text does not say.
    fn stops(&mut self, at: &At<'_>, head: Tok, rule: &Rule, marks: bool) {
        let Some(result) = rule.result else { return self.goes(at, rule.needs()) };
        self.report(at, rule.needs());
        self.edit(at.file, head.start..head.start, "ignore ");
        for item in &rule.input {
            self.trim(at.file, item);
            if marks {
                self.edit(at.file, item.range.end..item.range.end, "'");
            }
        }
        self.edit(at.file, result..at.span.end.saturating_sub(1), " ");
    }

    /// The reverse chaining rule at `at` has lost its result, for some of its glyphs or all. Those become themselves,
    /// which keeps the later rules of the lookup from them.
    fn stays_itself(&mut self, at: &At<'_>, rule: &Rule) {
        let marked = rule.marked();
        let targets: Vec<&Item> = rule.input.iter().filter(|item| item.marked == marked).collect();
        let ([target], [result]) = (targets.as_slice(), rule.output.as_slice()) else { return self.goes(at, rule.needs()) };
        if result.class.lost() {
            // The target itself, whether it can be read or not.
            let itself = self.remains(at.file, target);
            self.edit(at.file, result.range.clone(), itself);
            for item in &rule.input {
                self.trim(at.file, item);
            }
            return self.report(at, rule.needs());
        }
        // One glyph is the result for all; else the two classes go in pairs.
        let one = result.class.members.len() == 1;
        let mut replaced = false;
        let names: Vec<Rc<str>> = target
            .class
            .left()
            .filter_map(|row| {
                let to = result.class.members.get(if one { 0 } else { row }).filter(|m| !m.gone);
                replaced |= to.is_some();
                to.or_else(|| target.class.members.get(row)).map(|m| Rc::clone(&m.name))
            })
            .collect();
        let list = self.list(names.iter().map(|name| &**name));
        self.edit(at.file, result.range.clone(), if target.is_class { format!("[{list}]") } else { list });
        for item in &rule.input {
            self.trim(at.file, item);
        }
        if replaced { self.effect() } else { self.report(at, rule.needs()) }
    }

    /// The text of `item` without the missing glyphs.
    fn remains(&mut self, file: usize, item: &Item) -> String {
        if item.class.gone == 0 || item.elements.is_empty() {
            return self.written(file, item.range.clone()).to_string();
        }
        let mut left: Vec<String> = Vec::with_capacity(item.elements.len());
        for element in item.elements.iter().filter(|e| !e.class.lost()) {
            left.push(match element.named || element.class.gone == 0 {
                true => self.written(file, element.range.clone()).to_string(),
                false => self.list(element.class.names(element.class.left())),
            });
        }
        format!("[{}]", left.join(" "))
    }

    /// The input of `rule` as a pattern, with the glyphs of `target` at `rows` alone; `marks` as for [`Self::stops`].
    fn pattern(&mut self, file: usize, rule: &Rule, target: &Item, rows: &[usize], marks: bool) -> String {
        let mut out: Vec<String> = Vec::with_capacity(rule.input.len());
        for item in &rule.input {
            let mut glyphs = if std::ptr::eq(item, target) {
                let names = self.list(item.class.names(rows.iter().copied()));
                if rows.len() == 1 { names } else { format!("[{names}]") }
            } else {
                self.remains(file, item)
            };
            if marks || item.marked {
                glyphs.push('\'');
            }
            out.push(glyphs);
        }
        out.join(" ")
    }

    fn position(&mut self, at: &At<'_>, head: Tok, rest: &[Tok], enumerated: bool) {
        let Some(rule) = self.rule(at.text, rest, true) else { return self.effect() };
        let kind = match rest.first().map_or("", |t| word(at.text, *t)) {
            _ if rule.marked() => RuleKind::PosContext,
            "cursive" => RuleKind::Cursive,
            "base" => RuleKind::MarkToBase,
            "ligature" => RuleKind::MarkToLigature,
            "mark" => RuleKind::MarkToMark,
            _ if rule.input.len() == 1 => RuleKind::PosSingle,
            _ => RuleKind::PosPair,
        };
        self.note(at.file, at.span.start, kind);
        let kerned = if kind == RuleKind::PosPair && self.grouped { self.pair(at, &rule, enumerated) } else { None };
        let marks_lost = !rule.attached.is_empty() && rule.attached.iter().all(|a| a.class.lost());
        if marks_lost || rule.items().any(|item| item.class.lost()) {
            return self.goes(at, rule.needs());
        }
        if kerned.as_ref().is_some_and(Vec::is_empty)
            && let [first, second] = rule.input.as_slice()
        {
            // No glyph reaches it in the full font either. A value that is more than a number may be an error,
            // which a rule for no pair keeps.
            let value = at.text.get(second.range.end..at.span.end).unwrap_or_default().trim_end_matches(';').trim();
            let between = at.text.get(first.range.end..second.range.start).unwrap_or_default().trim();
            if value.parse::<i16>().is_ok() && between.is_empty() {
                self.leaves();
                self.edit(at.file, at.span.clone(), " ");
                if let Some(block) = self.around() {
                    block.cut = true;
                }
                return;
            }
            if !enumerated {
                self.edit(at.file, head.start..head.start, "enum ");
            }
            self.edit(at.file, first.range.clone(), "[]");
            self.trim(at.file, second);
            return self.effect();
        }
        for (i, item) in rule.items().enumerate() {
            match &kerned {
                Some(rows) if i == 0 => self.pick(at.file, item, rows),
                _ => self.trim(at.file, item),
            }
        }
        let mut emptied: HashSet<usize> = HashSet::new();
        let left = rule.attached.iter().find(|a| !a.class.lost()).map(|a| self.written(at.file, a.name.clone()));
        for lost in rule.attached.iter().filter(|a| a.class.lost()) {
            if let Some(left) = left.filter(|_| lost.undefined) {
                // The rule stays, and its error with it.
                self.edit(at.file, lost.name.clone(), left);
                continue;
            }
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
    /// left nothing is changed, and the missing glyphs come back. One with a name that no glyph has loses only
    /// what is missing, for the rule stays and the name is an error.
    fn patterns(&mut self, at: &At<'_>, tokens: &[Tok]) -> Patterns {
        let read: Vec<(Range<usize>, Option<Rule>)> =
            tokens.split(|t| t.is(b',')).filter_map(|p| Some((p.first()?.start..p.last()?.end, self.rule(at.text, p, false)))).collect();
        if read.iter().any(|(_, rule)| rule.is_none()) {
            self.effect();
        }
        let lost = |rule: &Option<Rule>| rule.as_ref().is_some_and(Rule::lost);
        let Some(kept) = read.iter().position(|(_, rule)| !lost(rule)) else {
            let missing = (!read.is_empty()).then(|| needs(read.iter().flat_map(|(_, rule)| rule).flat_map(Rule::classes)));
            return Patterns { lost: missing, unmarked: Vec::new() };
        };
        let mut unmarked: Vec<usize> = Vec::new();
        for (i, (range, rule)) in read.iter().enumerate() {
            let is_lost = lost(rule);
            if !is_lost || rule.as_ref().is_some_and(|r| r.classes().any(|c| c.unknown)) {
                for item in rule.iter().flat_map(Rule::items) {
                    if item.class.lost() {
                        self.edit(at.file, item.range.start..item.end, " ");
                    } else {
                        self.trim(at.file, item);
                    }
                }
                let first = rule.as_ref().filter(|r| !is_lost && !r.marked()).and_then(|r| r.input.first());
                unmarked.extend(first.map(|item| item.range.end));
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
        Patterns { lost: None, unmarked }
    }

    /// `except patterns sub …;`: an `ignore` rule of the patterns, then the rule.
    fn except(&mut self, at: &At<'_>, head: Tok, rest: &[Tok]) {
        let Some(verb) = rest.iter().position(|t| matches!(word(at.text, *t), "sub" | "substitute" | "rsub" | "reversesub")) else {
            return self.effect();
        };
        let (patterns, rule) = rest.split_at(verb);
        let Some((verb, body)) = rule.split_first() else { return self.effect() };
        self.note(at.file, head.start, RuleKind::Context);
        let ignored = self.patterns(at, patterns);
        if ignored.lost.is_some() {
            self.leaves();
        }
        let reported = self.rules.len();
        let excepted = if ignored.lost.is_some() { Excepted::Lost } else { Excepted::Kept };
        self.substitution(&At { span: verb.start..at.span.end, ..at.clone() }, *verb, body, excepted);
        if ignored.lost.is_some() {
            self.edit(at.file, head.start..verb.start, " ");
        } else if self.rules.len() > reported {
            // The rule is gone, or an `ignore` rule by now; the patterns still keep the later rules of
            // the lookup from applying.
            self.edit(at.file, head.start..head.end, "ignore sub");
            for end in ignored.unmarked {
                self.edit(at.file, end..end, "'");
            }
            if let Some(last) = patterns.last() {
                self.edit(at.file, last.end..last.end, ";");
            }
        }
    }

    // ── Reading ──

    /// The rule in `tokens`, its first word not among them; `None` when a bracket is not closed.
    fn rule(&mut self, text: &str, tokens: &[Tok], positions: bool) -> Option<Rule> {
        let mut rule = Rule::default();
        let mut anchor: Option<usize> = None;
        let mut undefined = false;
        let mut component = 0usize;
        let mut i = 0usize;
        while let Some(tok) = tokens.get(i).copied() {
            let behind = i.saturating_add(1);
            match tok.kind {
                Kind::Punct(open @ (b'<' | b'(')) => {
                    rule.values = true;
                    anchor = Some(tok.start);
                    let end = group_end(tokens, i, open)?;
                    undefined = match tokens.get(behind..end).unwrap_or_default() {
                        [keyword, name, _] if word(text, *keyword) == "anchor" => {
                            let name = word(text, *name);
                            !self.purpose.source && name != "NULL" && !self.anchors.contains(name)
                        }
                        _ => false,
                    };
                    i = end;
                }
                Kind::Punct(b'\'') => {
                    if let Some(item) = rule.input.last_mut().filter(|_| !(rule.by || rule.from)) {
                        item.marked = true;
                        item.end = tok.end;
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
                        "by" | "from" => {
                            rule.by |= name == "by";
                            rule.from |= name == "from";
                            rule.result.get_or_insert(tok.start);
                        }
                        "NULL" => rule.values |= positions,
                        "lookup" => {
                            if let (Some(next), Some(item)) = (next, rule.input.last_mut()) {
                                item.calls.push((next_word.to_string(), tok.start..next.end));
                                i = behind.saturating_add(1);
                            }
                        }
                        "mark" if positions && anchor.is_some() && next_word.starts_with('@') => {
                            let class = self.named(next_word);
                            self.charge(class.members.len());
                            let range = anchor.take().unwrap_or(tok.start)..next.map_or(tok.end, |t| t.end);
                            rule.attached.push(Attached {
                                range,
                                name: next.map_or(tok.start..tok.end, |t| t.start..t.end),
                                undefined,
                                component,
                                class,
                            });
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
        let item = |range: Range<usize>, class, elements, is_class| Item {
            end: range.end,
            range,
            class,
            elements,
            is_class,
            marked: false,
            calls: Vec::new(),
        };
        if first.is(b'[') {
            let close = tokens.iter().enumerate().skip(at).find(|(_, t)| t.is(b']')).map(|(i, _)| i)?;
            let elements = self.elements(text, tokens.get(at.saturating_add(1)..close)?);
            let class = self.join(&elements);
            return Some((item(first.start..tokens.get(close)?.end, class, elements, true), close.saturating_add(1)));
        }
        if first.kind != Kind::Word {
            return None;
        }
        let name = word(text, first);
        let named = name.starts_with('@');
        let class = if named { self.named(name) } else { Rc::new(self.glyph(name)) };
        if named {
            self.charge(class.members.len());
        }
        Some((item(first.start..first.end, class, Vec::new(), named), at.saturating_add(1)))
    }

    /// So many more members of classes are read: what `check.rs` counts too, each class once where it
    /// is defined and once for each use.
    fn charge(&mut self, members: usize) {
        self.room = self.room.saturating_sub(members);
    }

    /// The class called `name`; one that is not defined is left to the compiler.
    fn named(&self, name: &str) -> Rc<Class> {
        let undefined = || Rc::new(Class { unknown: !self.purpose.source, ..Class::unread() });
        self.classes.get(name).cloned().unwrap_or_else(undefined)
    }

    /// The class of the one glyph a word names.
    fn glyph(&self, name: &str) -> Class {
        let bare = name.strip_prefix('\\').unwrap_or(name);
        // A CID the font has none of, or a token of another syntax, which in the source may be part of a name.
        if name.starts_with('$')
            || (self.purpose.source && name.contains('$'))
            || (bare.len() < name.len() && bare.starts_with(|c: char| c.is_ascii_digit()))
        {
            return Class::unread();
        }
        let gone = self.order.is_left_out(bare);
        Class { unknown: !gone && self.order.id(bare).is_none(), ..Class::one(bare, gone) }
    }

    /// The pieces of a class, from the tokens in its brackets.
    fn elements(&mut self, text: &str, tokens: &[Tok]) -> Vec<Element> {
        let mut out = Vec::new();
        let mut i = 0usize;
        while let Some(tok) = tokens.get(i).copied() {
            if self.stopped() {
                break;
            }
            let first = i;
            i = i.saturating_add(1);
            let name = word(text, tok);
            if name.is_empty() {
                continue;
            }
            if name.starts_with('@') {
                let class = self.named(name);
                self.charge(class.members.len());
                out.push(Element { range: tok.start..tok.end, class, named: true });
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
                    self.charge(1);
                    out.push(Element { range: tok.start..tok.end, class: Rc::new(self.glyph(name)), named: false });
                    continue;
                }
            };
            let end = tokens.get(last).map_or(tok.end, |t| t.end);
            i = last.saturating_add(1);
            let class = match range {
                Some(range) => {
                    self.charge(range.names.len());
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
            if self.stopped() {
                break;
            }
            class.add(&element.class);
        }
        Rc::new(class)
    }

    // ── Writing ──

    /// `names` as code, with a space between two. Nothing, and the end of the pass, when they are more
    /// than the code may hold: their length is counted before they are written.
    fn list<'n>(&mut self, names: impl Iterator<Item = &'n str> + Clone) -> String {
        let size = names.clone().fold(0usize, |n, name| n.saturating_add(name.len()).saturating_add(1));
        if self.written.saturating_add(size.saturating_sub(1)) > self.limits.text_bytes {
            self.written = usize::MAX;
            return String::new();
        }
        let mut out = String::with_capacity(size);
        for name in names {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&plain(name));
        }
        out
    }

    /// Takes the missing glyphs out of a class written in place.
    fn trim(&mut self, file: usize, item: &Item) {
        self.trim_elements(file, &item.elements);
    }

    fn trim_elements(&mut self, file: usize, elements: &[Element]) {
        for element in elements.iter().filter(|e| e.class.gone > 0) {
            if element.class.lost() {
                self.edit(file, element.range.clone(), " ");
            } else if !element.named {
                let left = self.list(element.class.names(element.class.left()));
                self.edit(file, element.range.clone(), left);
            }
        }
    }

    /// Writes `item` with the glyphs at `rows` alone.
    fn pick(&mut self, file: usize, item: &Item, rows: &[usize]) {
        if item.class.left().eq(rows.iter().copied()) {
            self.trim(file, item);
        } else {
            let names = self.list(item.class.names(rows.iter().copied()));
            self.edit(file, item.range.clone(), format!("[{names}]"));
        }
    }

    /// Writes `item` as long as it was, so that the compiler finds the error in it: with a glyph of the
    /// font for each missing one, or in the source with the missing ones. A named class that holds something this
    /// pass cannot read keeps its name, and what its definition loses stands behind it.
    fn hold(&mut self, file: usize, item: &Item) {
        if item.class.gone == 0 {
            return;
        }
        if item.elements.is_empty() {
            let names = self.held(file, &item.range, &item.class);
            return self.edit(file, item.range.clone(), format!("[{names}]"));
        }
        for element in item.elements.iter().filter(|e| e.class.gone > 0) {
            let names = self.held(file, &element.range, &element.class);
            self.edit(file, element.range.clone(), names);
        }
    }

    /// The glyphs of `class`, which stands at `range`, for [`Self::hold`].
    fn held(&mut self, file: usize, range: &Range<usize>, class: &Class) -> String {
        let stand_in = self.order.names().first().map(String::as_str).filter(|_| !self.purpose.source);
        let unread = class.unread;
        let members = class.members.iter().filter(move |m| m.gone || !unread);
        let names = self.list(members.map(move |m| stand_in.filter(|_| m.gone).unwrap_or(&m.name)));
        if unread { format!("{} {names}", self.written(file, range.clone())) } else { names }
    }

    /// The text of what `joins.rs` asks for, `ends` lookup blocks without rules having been written.
    fn inserted(&self, insert: Insert, ends: &mut usize) -> String {
        match insert {
            Insert::End => loop {
                *ends = ends.saturating_add(1);
                let name = format!("{LOOKUP_END}{ends}");
                if !self.lookup_names.contains(&name) && !self.code.reserved.contains(&name) {
                    break lookup_break(&name);
                }
            },
            Insert::Ignore { positioning, parted } => {
                // The glyph that text has least; a font without `.notdef` has a first one.
                let notdef = ".notdef";
                let first = self.order.names().first().map(String::as_str).filter(|_| !self.order.has_name(notdef));
                let glyph = plain(first.unwrap_or(notdef));
                let rule = |positioning: bool| format!("ignore {} {glyph}'; ", if positioning { "pos" } else { "sub" });
                if parted { rule(!positioning) + &rule(positioning) } else { rule(positioning) }
            }
            Insert::OneToMany => "sub [] by NULL; ".into(),
        }
    }

    /// Which features go, and every rewrite in order.
    fn finish(mut self) -> Result<Cut, Vec<Diagnostic>> {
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

        let mut inserts: BTreeMap<(usize, usize), String> = BTreeMap::new();
        let records = std::mem::take(&mut self.records);
        let is_remade = |block: usize| {
            let file = self.blocks.get(block).and_then(|b| self.texts.get(b.file));
            file.is_some_and(|(path, _)| self.code.remade.contains(*path))
        };
        for lost in records.lost(|block| self.blocks.get(block).is_some_and(|b| b.gone), is_remade) {
            let text = self.inserted(Insert::Ignore { positioning: lost.positioning, parted: false }, &mut 0);
            self.written = self.written.saturating_add(text.len());
            self.refused()?;
            inserts.entry(lost.place).or_default().push_str(&text);
            if let Some(block) = self.blocks.get_mut(lost.block) {
                block.gone = false;
                if block.kind == BlockKind::Feature {
                    features.remove(&block.name);
                }
            }
        }

        let mut steps = std::mem::take(&mut self.steps);
        let mut ends = 0usize;
        for (place, insert) in joins::inserts(&mut steps, |block| self.blocks.get(block).is_some_and(|b| b.gone)) {
            let text = self.inserted(insert, &mut ends);
            self.written = self.written.saturating_add(text.len());
            self.refused()?;
            inserts.entry(place).or_default().push_str(&text);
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
            // In place of what goes there, else before all that is written at the place.
            let mut inserted: BTreeMap<usize, String> = BTreeMap::new();
            for ((_, at), text) in inserts.range((file, 0)..=(file, usize::MAX)) {
                let before = taken.partition_point(|t| t.start <= *at);
                let around = before.checked_sub(1).and_then(|i| taken.get(i)).filter(|t| *at < t.end);
                inserted.entry(around.map_or(*at, |t| t.start)).or_default().push_str(text);
            }
            edits.extend(taken.into_iter().map(|t| (t, " ".to_string())));
            for (range, with) in edits.iter_mut().filter(|(_, with)| with == " ") {
                if let Some(text) = inserted.remove(&range.start) {
                    *with = text;
                }
            }
            let mut edits: Vec<(Range<usize>, String)> = inserted.into_iter().map(|(at, text)| (at..at, text)).chain(edits).collect();
            edits.sort_by_key(|(range, _)| (range.start, range.end));
            if !edits.is_empty() {
                out.edits.push((path.to_string(), edits));
            }
        }
        Ok(out)
    }
}

/// How the glyphs a substitution replaces go with those it makes of them.
enum Pairing<'r> {
    /// All become the same, or it replaces nothing itself.
    None,
    /// One for one: the place replaced and the classes of the result, and the rows of them that keep
    /// every glyph.
    Rows(Vec<&'r Item>, Vec<usize>),
    /// The sizes of these do not fit each other, or are not known.
    Uneven(Vec<&'r Item>),
}

fn pairing(rule: &Rule) -> Pairing<'_> {
    // One place that holds one glyph is the same for all; beside other places a class is one also then.
    let several = rule.output.len() > 1;
    let is_class = |item: &&Item| item.class.members.len() != 1 || item.class.unread || several && item.is_class;
    if !rule.by || !rule.output.iter().any(|item| is_class(&item)) {
        return Pairing::None;
    }
    let marked = rule.marked();
    let mut paired: Vec<&Item> = rule.input.iter().filter(|item| item.marked == marked).collect();
    let count = match paired.as_slice() {
        [target] => Some(target.class.members.len()),
        _ => None,
    };
    paired.extend(rule.output.iter().filter(is_class));
    if paired.iter().any(|item| item.class.unread || item.class.unknown || Some(item.class.members.len()) != count) {
        return Pairing::Uneven(paired);
    }
    let rows = (0..count.unwrap_or(0)).filter(|row| paired.iter().all(|item| !item.class.is_gone(*row))).collect();
    Pairing::Rows(paired, rows)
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
