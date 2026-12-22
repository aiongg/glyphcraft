//! Code that fea-rs 1.0.0 refuses, or compiles in another way than feaLib does (`corpus/fonttools`,
//! commit 9d3adb44), written so that 1.0.0 compiles the same. What the text alone cannot say is put
//! right in the tables it builds (`dialect_tables.rs`). fea-rs's later source (`corpus/fontc`, commit
//! 4504578c) agrees with feaLib on all of this but the rows marked with a star. One difference is
//! left: `exclude_dflt` for a declared language whose script's default language is not declared leaves
//! out the rules before any script statement, which feaLib keeps.
//!
//! | Code | What is written |
//! |---|---|
//! | `script X;` where X with the default language is in force already | the lookup flags in force again behind the first one, which 1.0.0 clears; `language dflt;` behind a later one, which 1.0.0 passes over without ending the lookup |
//! | `language L;` before any `script` | the script of the first language system before it, where 1.0.0 takes `DFLT` |
//! | `script` or `language` inside a lookup block of a feature | the block ends before the statement and another begins behind it, each only when it has rules; the last has the block's name |
//! | `language A B exclude_dflt;`, the reference app's several languages in one statement | each language alone, then a tag that stands in for all of them ([`Dialect::languages`]) |
//! | `language L;` a second time in a feature block * | a tag that stands in for it, so that it takes the default lookups there are by then |
//! | `language L;` with `language L exclude_dflt;` later in the block * | `exclude_dflt` for both: the later one takes the default lookups out again |
//! | `sub a by b; language L;` where the script's default language is declared and L is not * | the same; the rules before it are found under a language system declared for that ([`Dialect::bases`]) |
//! | the `variation` blocks of a feature with a `script` or `language` statement in any of its blocks * | under a tag that stands in for the feature ([`Dialect::own`]), of which each language system has a lookup list of its own: 1.0.0 keeps one list in a condition for all language systems with the same lookups outside it |
//! | `language L required;` in a `variation` block * | without the keyword, which 1.0.0 passes over in a feature without other rules ([`Dialect::required`]) |
//! | `lookup L useExtension {` | without the keyword, so that `aalt` and `GDEF` see the rules ([`Dialect::extensions`]) |
//! | `lookup mark {` and `lookup mark;` | the name with a `\` |
//! | a second `# Automatic Code` of a feature, and one in a `variation` block, which does not declare its feature | a comment fea-rs does not know |
//! | `sub a by [b];` | `sub a by b;` |
//! | `sub x a' from [b c];` | `sub x a' by .notdef .notdef b c;`, which [`Dialect::alternates`] says to turn into alternates |
//! | `rsub a by b;` | `rsub a' by b;` |
//! | `sub x [a b]' by c;` where the in-line lookup of an earlier rule makes something else of `b` | `by [c c]`: 1.0.0 looks at the first glyph only when it chooses the lookup, and at every pair of two classes |
//! | the same for a ligature and for several glyphs, and alternates in-line beside several glyphs | `subtable;` before the rule, behind which 1.0.0 begins new in-line lookups; it would put the glyphs into several lookups and apply the last of them only |
//!
//! The code of a file included in a block stands in the statement's place by now (`splice.rs`), so it
//! is read with the block. A class name whose definition is in a file included more than once outside
//! the blocks counts where the file is included last.
//!
//! A `variation` block is written as a feature block is. The lookups that keep its language systems
//! apart are never applied: `dialect_tables.rs` takes them out of the features again, and out of the
//! table where they are its last ones.
//!
//! What this module writes is counted against the size the code may have, before it is written: all
//! but the single characters (a `\`, a `'`, a space), and with it the lists of default lookups that
//! fea-rs keeps for each language.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::iter::once;
use std::ops::Range;
use std::rc::Rc;

use crate::alias::{FileRewrites, Rewrites};
use crate::lift::{Kind, MAX_STATEMENT_TOKENS, Place, Tok, glyph_range, include_places, next_token, word};
use crate::resolve::{Loaded, byte_order_mark, skip_comment};
use crate::splice::written;
use crate::{Diagnostic, GlyphOrder, Limits, Severity, Tag};

/// The comment that marks where a feature's generated lookups go.
const MARKER: &str = "# Automatic Code";
/// The names of the parts a lookup block is written as, a number behind it.
const PART: &str = "script_part_";
/// Most tags that stand in for languages: an `x` and three digits to the base 36.
const MAX_STAND_INS: usize = 36 * 36 * 36;
/// Deepest nesting of named glyph classes that is followed.
const MAX_CLASS_DEPTH: usize = 64;
/// What one `language` statement written here takes at most.
const STATEMENT_BYTES: usize = 48;
/// What fea-rs keeps for one lookup listed under a language system.
const LISTED_BYTES: usize = 16;
/// Most language systems of all features with `variation` blocks that are kept apart: fea-rs makes a
/// feature record of each, and has room for 65,535 of all kinds.
const MAX_KEPT_APART: usize = 32_768;
/// How the names of the lookups that keep them apart begin, a letter for the table and a number behind
/// it, and the most bytes this is made longer to where the code has such names.
const APART: &str = "keeps_apart_";
const MAX_APART: usize = 32;
/// The features in which fea-rs takes a value of one number as a vertical advance.
const VERTICAL: [Tag; 4] = [Tag::new(b"valt"), Tag::new(b"vhal"), Tag::new(b"vkrn"), Tag::new(b"vpal")];

const DFLT_SCRIPT: Tag = Tag::new(b"DFLT");
const DFLT_LANGUAGE: Tag = Tag::new(b"dflt");

/// The words that begin a statement: a language statement that runs into one lacks its semicolon.
const STATEMENTS: [&str; 22] = [
    "anchorDef",
    "cvParameters",
    "enum",
    "enumerate",
    "feature",
    "featureNames",
    "ignore",
    "language",
    "lookup",
    "lookupflag",
    "markClass",
    "parameters",
    "pos",
    "position",
    "reversesub",
    "rsub",
    "script",
    "sizemenuname",
    "sub",
    "substitute",
    "subtable",
    "valueRecordDef",
];

/// What the tables fea-rs builds from the written code still need.
#[derive(Debug, Default)]
pub(crate) struct Dialect {
    /// The languages each stand-in tag is for.
    pub(crate) languages: HashMap<Tag, Vec<Tag>>,
    /// Tags declared as languages, each to hold for one feature block the lookups before any `script`
    /// or `language` statement of it.
    pub(crate) bases: HashSet<Tag>,
    /// What takes those lookups: the feature and script, the tag of [`Self::bases`], the language.
    pub(crate) inherit: Vec<(Tag, Tag, Tag, Tag)>,
    /// The features that tags stand in for in their `variation` blocks. Outside the conditions such a
    /// tag has lookups that are never to be applied, other ones for each language system.
    pub(crate) own: HashMap<Tag, Tag>,
    /// Where the code may have `variation` blocks: the tag each feature of the generated feature
    /// variations gets them under, so that fea-rs does not replace the blocks' lookups with them. Each
    /// is in [`Self::own`] too.
    pub(crate) generated: HashMap<Tag, Tag>,
    /// The feature, language and script of each `required` in a `variation` block.
    pub(crate) required: BTreeSet<(Tag, Tag, Tag)>,
    /// How the names of the lookups that are never applied begin.
    pub(crate) apart: Option<String>,
    /// The language systems the code declares.
    pub(crate) declared: BTreeSet<System>,
    /// The script of the first of them, by script and language; `None` when there are none.
    pub(crate) first_script: Option<Tag>,
    /// The names of the lookup blocks with `useExtension`.
    pub(crate) extensions: HashSet<String>,
    /// The code has in-line alternates: one-to-many substitutions that begin with glyph 0 twice.
    pub(crate) alternates: bool,
    /// The parts of lookup blocks that have a name made here, each with the block's own.
    pub(crate) parts: HashMap<String, String>,
}

/// The rewrites of `files` (reached from `root`), and what is left to do in the tables. `generated`
/// are the features of the generated feature variations.
pub(crate) fn settle(
    root: &str,
    files: &Loaded,
    order: &GlyphOrder,
    limits: &Limits,
    generated: impl IntoIterator<Item = Tag>,
) -> Result<(Rewrites, Dialect), Vec<Diagnostic>> {
    let mut survey = Survey::new(root, files);
    let generated: BTreeSet<Tag> = generated.into_iter().collect();
    survey.tags.extend(generated.iter().copied());
    let size = files.values().fold(0usize, |n, text| n.saturating_add(text.len()));
    let mut pass = Pass {
        order,
        limits,
        survey: &survey,
        classes: HashMap::new(),
        members: limits.class_members,
        sequences: limits.rules,
        room: limits.text_bytes.saturating_sub(size),
        file: 0,
        blocks: Vec::new(),
        bases: Vec::new(),
        lookups: 0,
        next_part: 0,
        next_stand_in: 0,
        variations: BTreeMap::new(),
        with_systems: HashSet::new(),
        errors: Vec::new(),
        out: Dialect::default(),
    };
    let mut rewrites = Vec::new();
    for (path, text) in files.iter() {
        pass.file = rewrites.len();
        let edits = pass.write(path, text);
        rewrites.push((path.clone(), edits));
    }
    let bases: Vec<System> = pass.bases.iter().map(|base| (base.script, base.stand_in)).collect();
    pass.declare(root, &mut rewrites);
    pass.keep_apart(root, &mut rewrites, bases);
    // More than the blocks there are: a comment with the word only makes the tags stand in for nothing.
    if files.values().any(|text| text.contains("variation")) {
        for feature in generated {
            let Some(stand_in) = pass.unused_tag(root, 0..0) else { break };
            pass.out.generated.insert(feature, stand_in);
            pass.out.own.insert(stand_in, feature);
        }
    }
    pass.out.declared = survey.systems.declared.keys().copied().collect();
    pass.out.first_script = pass.out.declared.first().map(|(script, _)| *script);
    rewrites.retain(|(_, edits)| !edits.is_empty());
    if pass.errors.is_empty() { Ok((rewrites, pass.out)) } else { Err(pass.errors) }
}

/// A script or language tag as the code writes it.
pub(crate) fn tag(text: &str) -> Option<Tag> {
    Tag::new_checked(text.as_bytes()).ok()
}

// ---------------------------------------------------------------------------------------------
// Reading the code

enum Event<'t> {
    /// A [`MARKER`] comment between statements, at this offset.
    Marker(usize),
    /// The tokens before an opening brace, and its offset.
    Open(&'t [Tok], usize),
    /// A closing brace, at this offset.
    Close(usize),
    /// The tokens between a closing brace and its semicolon, and the offset behind that.
    Label(&'t [Tok], usize),
    /// A statement's tokens, and the offset behind its semicolon. Of a statement with more than
    /// [`MAX_STATEMENT_TOKENS`] only the first.
    Statement(&'t [Tok], usize),
}

/// Reads the blocks and statements of `text`. Anonymous blocks are blank by now.
fn walk(text: &str, mut visit: impl FnMut(Event<'_>)) {
    let bytes = text.as_bytes();
    let mut tokens: Vec<Tok> = Vec::new();
    let mut whole = true;
    let mut label = false;
    let mut pos = byte_order_mark(text);
    while let Some(tok) = next_token(bytes, pos) {
        if tokens.is_empty() {
            markers(text, pos..tok.start, &mut visit);
        }
        pos = tok.end.max(pos.saturating_add(1));
        match tok.kind {
            Kind::Punct(b'{') => {
                visit(Event::Open(&tokens, tok.start));
                tokens.clear();
                (label, whole) = (false, true);
            }
            Kind::Punct(b'}') => {
                visit(Event::Close(tok.start));
                tokens.clear();
                (label, whole) = (true, true);
            }
            Kind::Punct(b';') => {
                if !whole {
                    tokens.truncate(1);
                }
                visit(if label { Event::Label(&tokens, tok.end) } else { Event::Statement(&tokens, tok.end) });
                tokens.clear();
                (label, whole) = (false, true);
            }
            Kind::Word if word(text, tok) == "include" && next_token(bytes, tok.end).is_some_and(|t| t.is(b'(')) => {
                // The path may hold any character.
                let Some(len) = bytes.get(tok.end..).and_then(|rest| rest.iter().position(|b| *b == b')')) else { return };
                pos = tok.end.saturating_add(len).saturating_add(1);
            }
            _ if tokens.len() < MAX_STATEMENT_TOKENS => tokens.push(tok),
            _ => whole = false,
        }
    }
}

/// The marker comments in `gap`, which holds white space and comments only.
fn markers(text: &str, gap: Range<usize>, visit: &mut impl FnMut(Event<'_>)) {
    let bytes = text.as_bytes();
    let mut at = gap.start;
    while let Some(n) = bytes.get(at..gap.end).and_then(|rest| rest.iter().position(|b| *b == b'#')) {
        let start = at.saturating_add(n);
        if text.get(start..).is_some_and(|comment| comment.starts_with(MARKER)) {
            visit(Event::Marker(start));
        }
        at = skip_comment(bytes, start).max(start.saturating_add(1));
    }
}

/// A language system: its script and language.
pub(crate) type System = (Tag, Tag);

/// Where a `languagesystem` statement stands: in the code, and its file with the offset behind it.
struct Declaration {
    place: Place,
    file: Rc<str>,
    end: usize,
}

/// The `languagesystem` statements of the code.
#[derive(Default)]
pub(crate) struct Systems {
    /// In code order, each system that comes before all earlier ones by script and language.
    first: Vec<(Place, System)>,
    /// Where each system is declared first.
    declared: HashMap<System, Declaration>,
}

impl Systems {
    /// Those of `files`, whose texts stand at `places`.
    pub(crate) fn read(files: &Loaded, places: &HashMap<String, Place>) -> Self {
        let mut out = Self::default();
        for (path, text) in files.iter().filter(|(_, text)| text.contains("languagesystem")) {
            let file: Rc<str> = Rc::from(path.as_str());
            let mut depth = 0usize;
            let mut first: Option<System> = None;
            walk(text, |event| match event {
                Event::Open(..) => depth = depth.saturating_add(1),
                Event::Close(_) => depth = depth.saturating_sub(1),
                Event::Statement([keyword, script, language], end) if depth == 0 && word(text, *keyword) == "languagesystem" => {
                    let (Some(script), Some(language)) = (tag(word(text, *script)), tag(word(text, *language))) else { return };
                    let system = (script, language);
                    let lowest = first.is_none_or(|first| system < first);
                    if !lowest && out.declared.get(&system).is_some_and(|known| known.file == file) {
                        return;
                    }
                    let place = place(places, path, keyword.start);
                    if lowest {
                        first = Some(system);
                        out.first.push((place.clone(), system));
                    }
                    if out.declared.get(&system).is_none_or(|known| place < known.place) {
                        out.declared.insert(system, Declaration { place, file: file.clone(), end });
                    }
                }
                _ => {}
            });
        }
        out.first.sort();
        let mut lowest: Option<System> = None;
        out.first.retain(|(_, system)| {
            let keep = lowest.is_none_or(|lowest| *system < lowest);
            if keep {
                lowest = Some(*system);
            }
            keep
        });
        out
    }

    /// The first language system, by script and language, that the code declares before `place`: the
    /// one a feature block starts in.
    pub(crate) fn first_before(&self, place: &Place) -> System {
        let before = self.first.partition_point(|(at, _)| at < place);
        before.checked_sub(1).and_then(|i| self.first.get(i)).map_or((DFLT_SCRIPT, DFLT_LANGUAGE), |(_, system)| *system)
    }

    /// Whether a feature block at `place` is registered under `system`.
    fn declares(&self, system: System, place: &Place) -> bool {
        match self.declared.get(&system) {
            Some(known) => known.place < *place,
            None => self.declared.is_empty() && system == (DFLT_SCRIPT, DFLT_LANGUAGE),
        }
    }
}

/// Where byte `at` of the file `path` stands in the code.
fn place(places: &HashMap<String, Place>, path: &str, at: usize) -> Place {
    let mut place = places.get(path).cloned().unwrap_or_default();
    place.push(at);
    place
}

/// An offset in the file with this number.
type Offset = (usize, usize);

/// The definition of a named glyph class: the number of the file and the bytes of the value.
struct ClassDefinition {
    file: usize,
    value: Range<usize>,
}

impl ClassDefinition {
    fn at(&self) -> Offset {
        (self.file, self.value.start)
    }
}

/// What the rewrites of one file need to know of all of them.
struct Survey<'a> {
    places: HashMap<String, Place>,
    systems: Systems,
    /// The markers behind the first of their feature, by file.
    later_markers: HashMap<&'a str, Vec<usize>>,
    /// The text of each file and where it stands in the code.
    texts: Vec<(&'a str, Place)>,
    /// The definitions of each named glyph class, in code order.
    classes: HashMap<&'a str, Vec<ClassDefinition>>,
    /// The language and feature tags in the code.
    tags: HashSet<Tag>,
    /// The numbers behind [`PART`] in the code.
    parts: HashSet<usize>,
}

impl<'a> Survey<'a> {
    fn new(root: &str, files: &'a Loaded) -> Self {
        let places = include_places(root, files);
        let mut survey = Self {
            systems: Systems::read(files, &places),
            places,
            later_markers: HashMap::new(),
            texts: Vec::new(),
            classes: HashMap::new(),
            tags: HashSet::new(),
            parts: HashSet::new(),
        };
        // The first marker of each feature so far.
        let mut first: HashMap<&str, (Place, &str, usize)> = HashMap::new();
        for (file, (path, text)) in files.iter().enumerate() {
            let path = path.as_str();
            let text: &'a str = text;
            survey.texts.push((text, survey.places.get(path).cloned().unwrap_or_default()));
            let numbers = text.split(PART).skip(1);
            survey.parts.extend(numbers.filter_map(|rest| rest.get(..rest.bytes().take_while(u8::is_ascii_digit).count())?.parse::<usize>().ok()));
            let mut depth = 0usize;
            let mut feature = None;
            walk(text, |event| match event {
                Event::Open(tokens, _) => {
                    if depth == 0 {
                        feature = match tokens {
                            [keyword, name, ..] if word(text, *keyword) == "feature" => Some(word(text, *name)),
                            _ => None,
                        };
                        if let [keyword, name, ..] = tokens
                            && matches!(word(text, *keyword), "feature" | "variation")
                        {
                            survey.tags.extend(tag(word(text, *name)));
                        }
                    }
                    depth = depth.saturating_add(1);
                }
                Event::Close(_) => depth = depth.saturating_sub(1),
                Event::Marker(at) => {
                    let Some(feature) = feature.filter(|_| depth == 1) else { return };
                    let found = (place(&survey.places, path, at), path, at);
                    let later = match first.get_mut(feature) {
                        Some(known) if found < *known => std::mem::replace(known, found),
                        Some(_) => found,
                        None => {
                            first.insert(feature, found);
                            return;
                        }
                    };
                    survey.later_markers.entry(later.1).or_default().push(later.2);
                }
                Event::Statement(tokens, _) => survey.statement(file, text, tokens),
                Event::Label(..) => {}
            });
        }
        let mut classes = std::mem::take(&mut survey.classes);
        for definitions in classes.values_mut().filter(|d| d.len() > 1) {
            definitions.sort_by(|a, b| survey.compare(a.at(), b.at()));
        }
        survey.classes = classes;
        survey
    }

    /// Which of two offsets comes first in the code, a file counting where it is included last.
    fn compare(&self, a: Offset, b: Offset) -> Ordering {
        let steps = |(file, at): Offset| self.texts.get(file).into_iter().flat_map(|(_, place)| place.iter().copied()).chain(once(at));
        steps(a).cmp(steps(b))
    }

    /// The definitions of the class `name`, and which of them holds at `at`: the last before it, as
    /// fea-rs reads the code. With none before it, `at` is in or behind an earlier inclusion of a file.
    fn class(&self, name: &str, at: Offset) -> Option<(&[ClassDefinition], usize)> {
        let definitions = self.classes.get(name)?;
        let first = definitions.first()?;
        let before = match definitions.partition_point(|d| self.compare(d.at(), at).is_lt()) {
            0 => definitions.iter().take_while(|d| d.file == first.file).count(),
            before => before,
        };
        Some((definitions, before.checked_sub(1)?))
    }

    fn statement(&mut self, file: usize, text: &'a str, tokens: &[Tok]) {
        match tokens {
            [keyword, tags @ ..] if matches!(word(text, *keyword), "language" | "languagesystem" | "feature") => {
                self.tags.extend(tags.iter().filter_map(|t| tag(word(text, *t))));
            }
            [name, equals, first, rest @ ..] if equals.is(b'=') && word(text, *name).starts_with('@') => {
                let value = first.start..rest.last().map_or(first.end, |t| t.end);
                self.classes.entry(word(text, *name)).or_default().push(ClassDefinition { file, value });
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Writing it

struct Pass<'a> {
    order: &'a GlyphOrder,
    limits: &'a Limits,
    survey: &'a Survey<'a>,
    /// The glyphs of the class definitions looked up so far, of each class the first ones; `None` for
    /// one that cannot be told.
    classes: HashMap<Offset, Option<Rc<Vec<u16>>>>,
    /// How many more glyphs classes may be expanded to, and how many more glyphs and sequences the
    /// in-line substitutions may be made of. `check.rs` refuses code that needs more of either.
    members: usize,
    sequences: usize,
    /// How many more bytes may be added.
    room: usize,
    /// The number of the file being written.
    file: usize,
    /// The feature blocks with rules before any `script` or `language` statement: the feature, the file
    /// and the offset of the closing brace.
    blocks: Vec<(Option<Tag>, usize, usize)>,
    bases: Vec<Base>,
    /// How many lookups those rules make at most, in all blocks.
    lookups: usize,
    next_part: usize,
    next_stand_in: usize,
    /// The `variation` blocks, by feature.
    variations: BTreeMap<Tag, Conditional>,
    /// The features with a `script` or `language` statement in a block.
    with_systems: HashSet<Tag>,
    errors: Vec<Diagnostic>,
    out: Dialect,
}

/// The `variation` blocks of one feature. Places are the number of the file and the bytes.
#[derive(Default)]
struct Conditional {
    /// Where the blocks and their labels name it.
    tags: Vec<(usize, Range<usize>)>,
    /// The values of one number that mean a vertical advance only in a feature of this name.
    advances: Vec<(usize, Range<usize>)>,
    /// The language systems their statements name.
    systems: BTreeSet<System>,
    /// Whether they may have substitutions, and positioning.
    substitutes: bool,
    positions: bool,
}

/// A language system declared to hold the first lookups of the block with this number.
struct Base {
    block: usize,
    feature: Tag,
    script: Tag,
    stand_in: Tag,
}

/// The file being written.
struct File<'a> {
    path: &'a str,
    text: &'a str,
    edits: Vec<Edit>,
    blocks: Vec<Block>,
    /// The state of the open feature block.
    feature: Option<Feature>,
    /// What becomes of the label of a lookup block that has just closed.
    closed: Option<Closed>,
    /// How many `script` and `language` statements were read.
    systems: usize,
    /// What the in-line lookups of the contextual lookup so far make of each glyph or sequence, both
    /// as hashes; `None` for one of which rules make different things. The lookup may go on behind
    /// `lookupflag` and a reference to a lookup; where it does not, what is
    /// written for a clash changes nothing.
    in_line: HashMap<u64, Option<u64>>,
    /// Whether the in-line substitutions with several glyphs are of alternates.
    alternates: Option<bool>,
}

struct Edit {
    range: Range<usize>,
    with: String,
    order: usize,
}

/// What a text put beside a `script` or `language` statement does, in the order they are written.
#[derive(Clone, Copy)]
enum Beside {
    EndsPart,
    Before,
    After,
    BeginsPart,
}

impl Beside {
    /// The order of such a text among those at the same offset, beside statement `n` of the file;
    /// all other edits come later.
    fn order(self, n: usize) -> usize {
        n.saturating_mul(4).saturating_add(self as usize)
    }
}

enum Block {
    /// A feature or `variation` block.
    Feature,
    Lookup(Lookup),
    /// `rules`: an `aalt` feature, which holds substitutions.
    Other {
        rules: bool,
    },
}

enum Closed {
    /// A `variation` block of this feature.
    Variation(Tag),
    Keep,
    Rename(String),
    Remove,
}

struct Lookup {
    /// `lookup`, the label and `useExtension`.
    header: Vec<Tok>,
    open: usize,
    /// Whether each part between `script` and `language` statements has rules.
    parts: Vec<bool>,
    /// Those statements: the number of each in the file, and its bytes.
    breaks: Vec<(usize, Range<usize>)>,
}

#[derive(Default)]
struct Feature {
    tag: Option<Tag>,
    at: Place,
    /// It is a `variation` block.
    variation: bool,
    /// The script in force, and whether it is with the default language; `None` behind a statement
    /// that cannot be read.
    system: Option<(Tag, bool)>,
    /// A `script` or `language` statement has set them.
    set: bool,
    /// The `lookupflag` statement in force, empty for none; `None` when it is not known.
    flags: Option<String>,
    /// The kind of the rules in a row that were read last.
    run: Option<u64>,
    /// How many lookups the rules before those statements make at most, and the rules in the default
    /// language of each script behind them.
    base: usize,
    defaults: HashMap<Tag, usize>,
    languages: Vec<LanguageStatement>,
}

/// A `language` statement of the open feature block, written once the block is read.
struct LanguageStatement {
    /// Its number among those of the file, and where it starts.
    number: usize,
    start: usize,
    script: Option<Tag>,
    /// The script statement it needs before it.
    script_statement: String,
    words: LanguageWords,
    /// How many default lookups it can take, and whether fea-rs leaves out those before any script.
    defaults: usize,
    lacks_base: bool,
}

struct LanguageWords {
    languages: Vec<Tag>,
    include: bool,
    required: bool,
    /// The bytes of the tags, and of what is behind them up to the semicolon.
    tags: Range<usize>,
    options: Range<usize>,
}

/// The words of a `language` statement; `None` for one that is not written as it should be.
fn language_words(text: &str, tokens: &[Tok]) -> Option<LanguageWords> {
    let at = |i: usize| tokens.get(i).map_or("", |t| word(text, *t));
    let excludes = |w: &str| matches!(w, "exclude_dflt" | "excludeDFLT");
    let includes = |w: &str| matches!(w, "include_dflt" | "includeDFLT");
    let mut languages = Vec::new();
    let mut seen = HashSet::new();
    let mut i = 1usize;
    while i < tokens.len() && !(excludes(at(i)) || includes(at(i)) || at(i) == "required" || STATEMENTS.contains(&at(i))) {
        let language = tag(at(i))?;
        if seen.insert(language) {
            languages.push(language);
        }
        i = i.saturating_add(1);
    }
    let (first, last) = (tokens.get(1)?, tokens.get(i.saturating_sub(1))?);
    let include = !excludes(at(i));
    i = i.saturating_add(usize::from(!include || includes(at(i))));
    let required = at(i) == "required";
    i = i.saturating_add(usize::from(required));
    let end = tokens.last()?.end;
    (i == tokens.len() && !languages.is_empty()).then_some(LanguageWords {
        languages,
        include,
        required,
        tags: first.start..last.end,
        options: last.end..end,
    })
}

fn options(include: bool, required: bool) -> String {
    format!("{}{}", if include { "" } else { " exclude_dflt" }, if required { " required" } else { "" })
}

/// A glyph or glyph class of a rule: its tokens and whether it is marked.
struct Item {
    tokens: Range<usize>,
    marked: bool,
}

/// The glyphs and classes `tokens` consist of; `None` when there is anything else.
fn items(tokens: &[Tok]) -> Option<Vec<Item>> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Some(first) = tokens.get(at) {
        let end = match first.kind {
            Kind::Word => at,
            Kind::Punct(b'[') => at.saturating_add(tokens.get(at..)?.iter().position(|t| t.is(b']'))?),
            _ => return None,
        };
        let end = end.saturating_add(1);
        let marked = tokens.get(end).is_some_and(|t| t.is(b'\''));
        out.push(Item { tokens: at..end, marked });
        at = end.saturating_add(usize::from(marked));
    }
    Some(out)
}

/// The type of an in-line substitution.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum InLine {
    Single,
    Multiple,
    Ligature,
}

/// What tells rules of different lookup types apart: two rules with the same are of one type.
fn rule_kind(text: &str, tokens: &[Tok]) -> Option<u64> {
    let first = tokens.first().map(|t| word(text, *t))?;
    let marked = tokens.iter().any(|t| t.is(b'\''));
    let at = |keyword: &str| tokens.iter().position(|t| word(text, *t) == keyword);
    if first.contains("sub") {
        let by = at("by");
        let result = by.and_then(|by| tokens.get(by.saturating_add(1)..));
        let deletes = result.and_then(|result| result.first()).is_none_or(|t| word(text, *t) == "NULL");
        // Each side of the rule: one glyph or class, or several.
        let side = |tokens: Option<&[Tok]>| tokens.and_then(items).map(|items| items.len().min(2));
        let sides = (side(tokens.get(1..by.unwrap_or(tokens.len()))), side(result));
        return Some(hash((first, marked, at("from").is_some(), deletes, sides)));
    }
    let attaches = ["base", "ligature", "mark", "cursive"].iter().position(|keyword| tokens.get(1).is_some_and(|t| word(text, *t) == *keyword));
    // The glyphs and classes, without the numbers and what is in brackets.
    let mut depth = 0usize;
    let mut glyphs = 0usize;
    for tok in tokens {
        match tok.kind {
            Kind::Punct(b'[' | b'<' | b'(') => {
                glyphs = glyphs.saturating_add(usize::from(depth == 0 && tok.is(b'[')));
                depth = depth.saturating_add(1);
            }
            Kind::Punct(b']' | b'>' | b')') => depth = depth.saturating_sub(1),
            Kind::Word if depth == 0 && word(text, *tok).parse::<f64>().is_err() => glyphs = glyphs.saturating_add(1),
            _ => {}
        }
    }
    Some(hash((first, marked, attaches, glyphs)))
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// The values of one number in a positioning rule: numbers and variable values outside brackets.
fn advances(text: &str, tokens: &[Tok]) -> Vec<Range<usize>> {
    let number = |w: &str| w.starts_with('$') || w.trim_start_matches('-').starts_with(|c: char| c.is_ascii_digit());
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut open = None;
    for tok in tokens {
        match tok.kind {
            Kind::Punct(b'[' | b'<' | b'(') => {
                if depth == 0 {
                    open = tok.is(b'(').then_some(tok.start);
                }
                depth = depth.saturating_add(1);
            }
            Kind::Punct(b']' | b'>' | b')') => {
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some(start) = open.take()
                {
                    out.push(start..tok.end);
                }
            }
            Kind::Word if depth == 0 && number(word(text, *tok)) => out.push(tok.start..tok.end),
            _ => {}
        }
    }
    out
}

impl File<'_> {
    fn edit(&mut self, range: Range<usize>, with: impl Into<String>) {
        self.edits.push(Edit { range, with: with.into(), order: usize::MAX });
    }

    /// Puts `with` at `at`, beside the file's statement `number`.
    fn beside(&mut self, at: usize, with: String, beside: Beside, number: usize) {
        if !with.is_empty() {
            self.edits.push(Edit { range: at..at, with, order: beside.order(number) });
        }
    }

    /// The next in-line substitution goes to a new lookup.
    fn end_in_line(&mut self) {
        self.in_line.clear();
        self.alternates = None;
    }

    /// Notes a rule in the blocks it is in, or without `kind` a reference to a lookup. Rules of one
    /// kind in a row are of one lookup.
    fn note_rule(&mut self, kind: Option<u64>) {
        if let Some(Block::Lookup(lookup)) = self.blocks.last_mut()
            && let Some(rules) = lookup.parts.last_mut()
        {
            *rules = true;
        }
        if let Some(feature) = &mut self.feature {
            if kind.is_some() && feature.run == kind {
                return;
            }
            feature.run = kind;
            match feature.system {
                _ if !feature.set => feature.base = feature.base.saturating_add(1),
                Some((script, true)) => {
                    let known = feature.defaults.entry(script).or_default();
                    *known = known.saturating_add(1);
                }
                _ => {}
            }
        }
    }
}

impl Pass<'_> {
    fn error(&mut self, path: &str, span: Range<usize>, message: impl Into<String>) {
        if self.errors.len() < self.limits.diagnostics.max(1) {
            self.errors.push(Diagnostic::at(path, span, Severity::Error, message));
        }
    }

    /// Whether `bytes` more fit; an error when they do not. Asked before they are written.
    fn takes(&mut self, path: &str, span: Range<usize>, bytes: usize) -> bool {
        let Some(room) = self.room.checked_sub(bytes) else {
            self.error(path, span, "the feature code grows too large when its language systems, lookup blocks and in-line rules are written out");
            return false;
        };
        self.room = room;
        true
    }

    /// The edits of one file, in order.
    fn write(&mut self, path: &str, text: &str) -> Vec<(Range<usize>, String)> {
        let mut file = File {
            path,
            text,
            edits: Vec::new(),
            blocks: Vec::new(),
            feature: None,
            closed: None,
            systems: 0,
            in_line: HashMap::new(),
            alternates: None,
        };
        let unmark = |file: &mut File<'_>, at: usize| file.edit(at.saturating_add(1)..at.saturating_add(1), " ");
        for at in self.survey.later_markers.get(path).into_iter().flatten() {
            unmark(&mut file, *at);
        }
        walk(text, |event| match event {
            // In a lookup block a marker has no meaning, which it would get if the block is taken away.
            Event::Marker(at)
                if matches!(file.blocks.as_slice(), [Block::Feature, Block::Lookup(_)]) || file.feature.as_ref().is_some_and(|f| f.variation) =>
            {
                unmark(&mut file, at)
            }
            Event::Marker(_) => {}
            Event::Open(tokens, at) => self.open(&mut file, tokens, at),
            Event::Close(at) => {
                file.end_in_line();
                if let Some(feature) = &mut file.feature {
                    feature.run = None;
                }
                file.closed = match file.blocks.pop() {
                    Some(Block::Lookup(lookup)) => Some(self.finish_lookup(&mut file, lookup, at)),
                    Some(Block::Feature) => {
                        let feature = file.feature.take();
                        let conditional = feature.as_ref().filter(|f| f.variation).and_then(|f| f.tag);
                        if let Some(feature) = feature {
                            self.finish_feature(&mut file, feature, at);
                        }
                        conditional.map(Closed::Variation)
                    }
                    _ => None,
                };
            }
            Event::Label(tokens, end) => {
                let start = tokens.first().map_or(end.saturating_sub(1), |t| t.start);
                match (file.closed.take(), tokens.first()) {
                    (Some(Closed::Rename(name)), Some(label)) => file.edit(label.start..label.end, name),
                    (Some(Closed::Remove), _) => file.edit(start..end, ""),
                    (Some(Closed::Keep), Some(label)) => escape(&mut file, *label),
                    (Some(Closed::Variation(tag)), Some(label)) => {
                        self.variations.entry(tag).or_default().tags.push((self.file, label.start..label.end));
                    }
                    _ => {}
                }
            }
            Event::Statement(tokens, end) => self.statement(&mut file, tokens, end),
        });
        let mut edits = file.edits;
        edits.sort_by_key(|e| (e.range.start, e.order));
        edits.into_iter().map(|e| (e.range, e.with)).collect()
    }

    fn open(&mut self, file: &mut File<'_>, tokens: &[Tok], at: usize) {
        let text = file.text;
        let name = |i: usize| tokens.get(i).map_or("", |t| word(text, *t));
        file.end_in_line();
        let block = match (name(0), name(1)) {
            ("feature", "aalt") if file.blocks.is_empty() => Block::Other { rules: true },
            ("feature", "size") if file.blocks.is_empty() => Block::Other { rules: false },
            (keyword @ ("feature" | "variation"), name) if file.blocks.is_empty() => {
                let at = place(&self.survey.places, file.path, tokens.first().map_or(0, |t| t.start));
                let (script, language) = self.survey.systems.first_before(&at);
                let system = Some((script, language == DFLT_LANGUAGE));
                let variation = keyword == "variation";
                if let (true, Some(tag), Some(name)) = (variation, tag(name), tokens.get(1)) {
                    self.variations.entry(tag).or_default().tags.push((self.file, name.start..name.end));
                }
                file.feature = Some(Feature { tag: tag(name), at, variation, system, flags: Some(String::new()), ..Feature::default() });
                Block::Feature
            }
            ("lookup", _) => {
                if let Some(feature) = &mut file.feature {
                    feature.run = None;
                }
                Block::Lookup(Lookup { header: tokens.iter().take(3).copied().collect(), open: at, parts: vec![false], breaks: Vec::new() })
            }
            _ => Block::Other { rules: false },
        };
        file.blocks.push(block);
    }

    fn statement(&mut self, file: &mut File<'_>, tokens: &[Tok], end: usize) {
        let text = file.text;
        let Some(first) = tokens.first() else { return };
        for pair in tokens.windows(2) {
            if let [keyword, label] = pair
                && word(text, *keyword) == "lookup"
            {
                escape(file, *label);
            }
        }
        self.conditional_rule(file, tokens, first.start..end);
        match word(text, *first) {
            "script" if file.feature.is_some() => self.script(file, tokens, first.start..end),
            "language" if file.feature.is_some() => self.language(file, tokens, first.start..end),
            "lookupflag" => {
                if let Some(feature) = &mut file.feature {
                    feature.run = None;
                    let words = tokens.iter().map(|t| text.get(t.start..t.end).unwrap_or(""));
                    // Of a statement too long to be read only the keyword is there.
                    feature.flags = (tokens.len() > 1).then(|| words.collect::<Vec<_>>().join(" "));
                }
            }
            "sub" | "substitute" | "rsub" | "reversesub" => {
                file.note_rule(rule_kind(text, tokens));
                if !matches!(file.blocks.last(), None | Some(Block::Other { rules: false })) {
                    self.substitution(file, tokens);
                }
            }
            "ignore" => file.note_rule(rule_kind(text, tokens)),
            "lookup" => file.note_rule(None),
            "pos" | "position" | "enum" | "enumerate" => {
                file.note_rule(rule_kind(text, tokens));
                file.end_in_line();
            }
            "subtable" => file.end_in_line(),
            _ => {}
        }
    }

    /// Notes what a statement of a `variation` block asks of [`Self::keep_apart`].
    fn conditional_rule(&mut self, file: &File<'_>, tokens: &[Tok], span: Range<usize>) {
        let Some(Feature { variation: true, tag: Some(tag), .. }) = &file.feature else { return };
        let at = |i: usize| tokens.get(i).map_or("", |t| word(file.text, *t));
        let positioning = matches!(at(0), "pos" | "position" | "enum" | "enumerate");
        let (substitutes, positions) = match at(0) {
            "sub" | "substitute" | "rsub" | "reversesub" => (true, false),
            "ignore" => (at(1).starts_with("sub"), !at(1).starts_with("sub")),
            "lookup" => (true, true),
            _ if positioning => (false, true),
            _ => return,
        };
        // In a lookup block one number is a horizontal advance in every feature.
        let vertical = positioning && VERTICAL.contains(tag) && matches!(file.blocks.as_slice(), [Block::Feature]);
        if vertical && tokens.len() < 2 {
            return self.error(file.path, span, format!("this rule of a `variation {tag}` block is too long; divide it into several"));
        }
        let number = self.file;
        let conditional = self.variations.entry(*tag).or_default();
        conditional.substitutes |= substitutes;
        conditional.positions |= positions;
        if vertical {
            conditional.advances.extend(advances(file.text, tokens).into_iter().map(|range| (number, range)));
        }
    }

    // ---- Language systems ----

    /// The `lookupflag` statement in force, to be stated again.
    fn flags_again(&mut self, file: &File<'_>, span: Range<usize>) -> String {
        let flags = file.feature.as_ref().and_then(|f| f.flags.as_deref()).filter(|f| !f.is_empty());
        match flags {
            Some(flags) if self.takes(file.path, span, flags.len().saturating_add(2)) => format!(" {flags};"),
            _ => String::new(),
        }
    }

    fn script(&mut self, file: &mut File<'_>, tokens: &[Tok], span: Range<usize>) {
        let script = tokens.get(1).and_then(|t| tag(word(file.text, *t)));
        let Some(feature) = &mut file.feature else { return };
        let current = feature.system.map(|system| Some(system) == script.map(|script| (script, true)));
        let set = feature.set;
        if current == Some(false) {
            feature.flags = Some(String::new());
        }
        feature.system = script.map(|script| (script, true));
        feature.set = true;
        if let (true, Some(tag), Some(script)) = (feature.variation, feature.tag, script) {
            self.variations.entry(tag).or_default().systems.insert((script, DFLT_LANGUAGE));
        }
        let after = match current {
            Some(false) => String::new(),
            Some(true) if !set => self.flags_again(file, span.clone()),
            // Where the system is not known this changes nothing when it is another one.
            Some(true) | None => " language dflt;".to_string(),
        };
        if !self.takes(file.path, span.clone(), STATEMENT_BYTES) {
            return;
        }
        let number = system_statement(file, span.clone());
        file.beside(span.end, after, Beside::After, number);
    }

    fn language(&mut self, file: &mut File<'_>, tokens: &[Tok], span: Range<usize>) {
        let words = language_words(file.text, tokens);
        let script_statement = match &file.feature {
            Some(Feature { system: Some((script, _)), set: false, .. }) if *script != DFLT_SCRIPT => {
                let script = *script;
                format!("script {script};{} ", self.flags_again(file, span.clone()))
            }
            _ => String::new(),
        };
        if words.as_ref().is_some_and(|w| w.languages.len() > 1 && w.languages.contains(&DFLT_LANGUAGE)) {
            return self.error(file.path, span, "`dflt` stands alone in a language statement");
        }
        if !self.takes(file.path, span.clone(), STATEMENT_BYTES) {
            return;
        }
        let number = system_statement(file, span.clone());
        let Some(feature) = &mut file.feature else { return };
        feature.set = true;
        let script = feature.system.map(|(script, _)| script);
        let Some(words) = words else {
            // fea-rs says what is wrong with it.
            feature.system = None;
            return;
        };
        feature.system = script.map(|script| (script, words.languages == [DFLT_LANGUAGE]));
        let own = script.and_then(|script| feature.defaults.get(&script)).copied().unwrap_or(0);
        let under_script = script.is_some_and(|script| self.survey.systems.declares((script, DFLT_LANGUAGE), &feature.at));
        let statement = LanguageStatement {
            number,
            start: span.start,
            script,
            script_statement,
            words,
            defaults: own.saturating_add(feature.base),
            // fea-rs gives them to a language that is not declared once the script has rules of its own.
            lacks_base: under_script && feature.base > 0 && own == 0,
        };
        feature.languages.push(statement);
    }

    /// Writes the language statements of a feature block that closes at `close`.
    fn finish_feature(&mut self, file: &mut File<'_>, mut feature: Feature, close: usize) {
        if feature.set {
            self.with_systems.extend(feature.tag);
        }
        let statements = std::mem::take(&mut feature.languages);
        if feature.base > 0 {
            self.blocks.push((feature.tag, self.file, close));
            self.lookups = self.lookups.saturating_add(feature.base);
        }
        // Whether each statement includes the default lookups for each language in the end.
        let mut excluded: HashSet<System> = HashSet::new();
        let mut includes: Vec<Vec<bool>> = Vec::with_capacity(statements.len());
        for statement in statements.iter().rev() {
            let system = |language: &Tag| statement.script.map(|script| (script, *language));
            let languages = &statement.words.languages;
            includes.push(languages.iter().map(|l| statement.words.include && !system(l).is_some_and(|s| excluded.contains(&s))).collect());
            if !statement.words.include {
                excluded.extend(languages.iter().filter_map(system));
            }
        }
        let mut named: HashSet<System> = HashSet::new();
        for (statement, includes) in statements.into_iter().zip(includes.into_iter().rev()) {
            if !self.write_language(file, &feature, &statement, &includes, &mut named) {
                return;
            }
        }
    }

    /// Writes one language statement; `includes` says for each language whether it takes the default
    /// lookups, `named` holds the languages the block has named before. `false` when it cannot.
    fn write_language(
        &mut self,
        file: &mut File<'_>,
        feature: &Feature,
        statement: &LanguageStatement,
        includes: &[bool],
        named: &mut HashSet<System>,
    ) -> bool {
        let LanguageStatement { number, start, script, script_statement, words, defaults, lacks_base } = statement;
        let span = *start..words.options.end;
        let system = |language: Tag| script.map(|script| (script, language));
        let repeated: Vec<bool> = words.languages.iter().map(|l| system(*l).is_some_and(|s| named.contains(&s))).collect();
        let every = includes.iter().all(|include| *include);
        let stands_in = words.languages != [DFLT_LANGUAGE] && (words.languages.len() > 1 || (every && repeated.first() == Some(&true)));
        let mut before = script_statement.clone();
        // In a `variation` block the tables get what the keyword asks for.
        let required = words.required && !feature.variation;
        // The tags fea-rs reads as languages.
        let mut written: Vec<Tag> = Vec::new();
        // Each language that includes them, and each stand-in, gets a list of the default lookups.
        let lists = if stands_in { words.languages.len().saturating_add(2) } else { 1 };
        let listed = if includes.contains(&true) && words.languages != [DFLT_LANGUAGE] { defaults.saturating_mul(LISTED_BYTES) } else { 0 };
        if !self.takes(file.path, span.clone(), lists.saturating_mul(listed.saturating_add(STATEMENT_BYTES))) {
            return false;
        }
        if stands_in {
            let mut again = Vec::new();
            for ((language, include), repeated) in words.languages.iter().zip(includes).zip(&repeated) {
                if !repeated {
                    // Named alone, a language takes what goes to it because it is declared.
                    before.push_str(&format!("language {language}{}; ", options(*include, required)));
                    written.push(*language);
                } else if *include && !every {
                    again.push(*language);
                }
            }
            if !again.is_empty() {
                let Some(stand_in) = self.stand_in(file.path, span.clone(), again) else { return false };
                before.push_str(&format!("language {stand_in}; "));
                written.push(stand_in);
            }
            let Some(stand_in) = self.stand_in(file.path, span, words.languages.clone()) else { return false };
            file.edit(words.tags.clone(), stand_in.to_string());
            written.push(stand_in);
        } else if let [language] = words.languages.as_slice() {
            written.push(*language);
            // A tag stated twice is there once.
            if file.text.get(words.tags.clone()).is_some_and(|tags| tags.trim_end().len() > 4) {
                file.edit(words.tags.clone(), language.to_string());
            }
        }
        let include = if words.languages == [DFLT_LANGUAGE] { words.include } else { every };
        if (include, required) != (words.include, words.required) {
            file.edit(words.options.clone(), options(include, required));
        }
        if let (true, Some(tag), Some(script)) = (feature.variation, feature.tag, *script) {
            self.variations.entry(tag).or_default().systems.extend(written.into_iter().map(|language| (script, language)));
            if words.required {
                self.out.required.extend(words.languages.iter().map(|language| (tag, *language, script)));
            }
        }
        file.beside(*start, before, Beside::Before, *number);

        for ((language, include), repeated) in words.languages.iter().zip(includes).zip(repeated) {
            let Some(system) = system(*language).filter(|(_, language)| *language != DFLT_LANGUAGE) else { continue };
            named.insert(system);
            let declared = !repeated && self.survey.systems.declares(system, &feature.at);
            if let (true, true, false, Some(feature)) = (*lacks_base, *include, declared, feature.tag) {
                let (script, language) = system;
                // The block is the last that was read.
                let block = self.blocks.len().saturating_sub(1);
                let known = self.bases.iter().rev().take_while(|b| b.block == block).find(|b| b.script == script).map(|b| b.stand_in);
                let stand_in = match known {
                    Some(stand_in) => stand_in,
                    None => {
                        let Some(stand_in) = self.unused_tag(file.path, *start..words.options.end) else { return false };
                        self.out.bases.insert(stand_in);
                        self.bases.push(Base { block, feature, script, stand_in });
                        stand_in
                    }
                };
                self.out.inherit.push((feature, script, stand_in, language));
            }
        }
        true
    }

    /// Declares the language systems of [`Dialect::bases`], each behind the one it is like, and keeps
    /// the other blocks of the same feature out of it.
    fn declare(&mut self, root: &str, rewrites: &mut [FileRewrites]) {
        let bases = std::mem::take(&mut self.bases);
        let mut of_feature: HashMap<Tag, Vec<usize>> = HashMap::new();
        for (i, (feature, ..)) in self.blocks.iter().enumerate() {
            if let Some(feature) = feature {
                of_feature.entry(*feature).or_default().push(i);
            }
        }
        // Code without any has `DFLT dflt`.
        let mut implied = self.survey.systems.declared.is_empty();
        for Base { block, feature, script, stand_in } in &bases {
            let known = self.survey.systems.declared.get(&(*script, DFLT_LANGUAGE));
            let (path, at) = known.map_or((root, 0), |known| (&*known.file, known.end));
            let others: Vec<usize> = of_feature.get(feature).into_iter().flatten().copied().filter(|i| i != block).collect();
            // Every feature gets a list of its first lookups under the declared language.
            let size = others.len().saturating_add(2).saturating_mul(STATEMENT_BYTES.saturating_mul(2));
            if !self.takes(path, at..at, size.saturating_add(self.lookups.saturating_mul(LISTED_BYTES))) {
                return;
            }
            if let Some((_, edits)) = rewrites.iter_mut().find(|(file, _)| file == path) {
                let first = if implied { " languagesystem DFLT dflt;" } else { "" };
                implied = false;
                edits.push((at..at, format!("{first} languagesystem {script} {stand_in}; ")));
            }
            for other in others {
                let Some((_, file, close)) = self.blocks.get(other) else { continue };
                if let Some((_, edits)) = rewrites.get_mut(*file) {
                    edits.push((*close..*close, format!(" script {script}; language {stand_in} exclude_dflt; ")));
                }
            }
        }
        if !bases.is_empty() {
            rewrites.iter_mut().for_each(|(_, edits)| edits.sort_by_key(|(range, _)| range.start));
        }
    }

    /// Writes the `variation` blocks of each feature with a `script` or `language` statement under a tag
    /// of their own ([`Dialect::own`]), and behind the code a block of that tag that gives each language
    /// system other lookups: those whose places in the binary number of the system hold a one. `bases`
    /// are the language systems [`Self::declare`] has added.
    fn keep_apart(&mut self, root: &str, rewrites: &mut [FileRewrites], bases: Vec<System>) {
        let mut variations = std::mem::take(&mut self.variations);
        variations.retain(|feature, _| self.with_systems.contains(feature));
        let Some((first, (file, span))) = variations.iter().find_map(|(feature, found)| Some((*feature, found.tags.first()?.clone()))) else {
            return;
        };
        let path = rewrites.get(file).map_or(root, |(path, _)| path.as_str()).to_string();
        let mut declared: BTreeSet<System> = self.survey.systems.declared.keys().copied().chain(bases).collect();
        if self.survey.systems.declared.is_empty() {
            declared.insert((DFLT_SCRIPT, DFLT_LANGUAGE));
        }
        let counts: Vec<usize> = variations.values().map(|found| found.systems.union(&declared).count()).collect();
        let systems = counts.iter().copied().fold(0usize, usize::saturating_add);
        if systems > MAX_KEPT_APART {
            let message = format!("the `variation {first}` blocks and those of other features have more than {MAX_KEPT_APART} language systems");
            return self.error(&path, span, message);
        }
        let mut name = String::from(APART);
        while self.survey.texts.iter().any(|(text, _)| text.contains(name.as_str())) {
            if name.len() >= MAX_APART {
                let message = format!("the code uses every lookup name tried to keep the language systems of the `variation {first}` blocks apart");
                return self.error(&path, span, message);
            }
            name.push('_');
        }
        let plain = |name: &&String| {
            let mut bytes = name.bytes();
            bytes.next().is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'.' | b'_'))
                && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
        };
        let Some(glyph) = self.order.names().iter().find(plain).map(|glyph| written(glyph)) else {
            let message = format!("the language systems of the `variation {first}` blocks need a glyph with a name of letters and digits");
            return self.error(&path, span, message);
        };
        let digits = usize::BITS.saturating_sub(counts.iter().max().map_or(usize::BITS, |most| most.leading_zeros()));
        let edits: usize = variations.values().map(|found| found.tags.len().saturating_add(found.advances.len())).fold(0, usize::saturating_add);
        // One lookup of each table for a digit, and what a language system lists of them.
        let lookups = usize::try_from(digits).unwrap_or(usize::MAX).saturating_mul(2);
        let block = name.len().saturating_add(glyph.len()).saturating_mul(2).saturating_add(STATEMENT_BYTES);
        let listed = lookups.saturating_mul(name.len().saturating_add(LISTED_BYTES.saturating_mul(2)));
        let size = lookups
            .saturating_mul(block)
            .saturating_add(systems.saturating_mul(listed.saturating_add(STATEMENT_BYTES)))
            .saturating_add(variations.len().saturating_mul(STATEMENT_BYTES.saturating_mul(2)))
            .saturating_add(edits.saturating_mul(LISTED_BYTES));
        if !self.takes(&path, span.clone(), size) {
            return;
        }

        let mut out = String::from("\n");
        for n in 0..digits {
            if variations.values().any(|found| found.substitutes) {
                out.push_str(&format!("lookup {name}s{n} {{ sub{glyph}by{glyph}; }} {name}s{n};\n"));
            }
            if variations.values().any(|found| found.positions) {
                out.push_str(&format!("lookup {name}p{n} {{ pos{glyph}1; }} {name}p{n};\n"));
            }
        }
        for (feature, found) in &variations {
            let Some(stand_in) = self.unused_tag(&path, span.clone()) else { return };
            self.out.own.insert(stand_in, *feature);
            let mut scripts: BTreeMap<Tag, BTreeSet<Tag>> = BTreeMap::new();
            for (script, language) in found.systems.union(&declared) {
                scripts.entry(*script).or_default().insert(*language);
            }
            out.push_str(&format!("feature {stand_in} {{\n"));
            let mut number = 0usize;
            for (script, mut languages) in scripts {
                out.push_str(&format!("script {script};"));
                // The default language is in force behind the script statement.
                let default = languages.remove(&DFLT_LANGUAGE).then_some(None);
                for language in default.into_iter().chain(languages.into_iter().map(Some)) {
                    if let Some(language) = language {
                        out.push_str(&format!(" language {language} exclude_dflt;"));
                    }
                    number = number.saturating_add(1);
                    for n in (0..digits).filter(|n| number.checked_shr(*n).is_some_and(|rest| rest & 1 == 1)) {
                        if found.substitutes {
                            out.push_str(&format!(" lookup {name}s{n};"));
                        }
                        if found.positions {
                            out.push_str(&format!(" lookup {name}p{n};"));
                        }
                    }
                }
                out.push('\n');
            }
            out.push_str(&format!("}} {stand_in};\n"));
            // A stylistic set or character variant has its names in records under its own tag, and
            // there may be no rule outside the conditions to make one. The lookup is taken out again.
            let name_of = feature.to_string();
            if digits > 0 && (name_of.starts_with("ss") || name_of.starts_with("cv")) {
                let table = if found.substitutes { 's' } else { 'p' };
                out.push_str(&format!("feature {feature} {{ lookup {name}{table}0; }} {feature};\n"));
            }
            for (file, range) in &found.tags {
                if let Some((_, edits)) = rewrites.get_mut(*file) {
                    edits.push((range.clone(), stand_in.to_string()));
                }
            }
            for (file, range) in &found.advances {
                if let Some((_, edits)) = rewrites.get_mut(*file) {
                    edits.push((range.start..range.start, "<0 0 0 ".to_string()));
                    edits.push((range.end..range.end, ">".to_string()));
                }
            }
        }
        let number = rewrites.iter().position(|(file, _)| file == root);
        let end = number.and_then(|number| self.survey.texts.get(number)).map(|(text, _)| text.len());
        if let (Some(end), Some((_, edits))) = (end, number.and_then(|number| rewrites.get_mut(number))) {
            edits.push((end..end, out));
        }
        self.out.apart = Some(name);
        rewrites.iter_mut().for_each(|(_, edits)| edits.sort_by_key(|(range, _)| range.start));
    }

    /// A stand-in tag for `languages`.
    fn stand_in(&mut self, path: &str, span: Range<usize>, languages: Vec<Tag>) -> Option<Tag> {
        let stand_in = self.unused_tag(path, span)?;
        self.out.languages.insert(stand_in, languages);
        Some(stand_in)
    }

    /// A tag no language or feature of the code has; an error when there is none left.
    fn unused_tag(&mut self, path: &str, span: Range<usize>) -> Option<Tag> {
        let digit = |n: usize| char::from_digit(u32::try_from(n % 36).unwrap_or(0), 36).unwrap_or('0');
        while self.next_stand_in < MAX_STAND_INS {
            let n = self.next_stand_in;
            self.next_stand_in = n.saturating_add(1);
            let text: String = ['x', digit(n / 1_296), digit(n / 36), digit(n)].into_iter().collect();
            if let Some(found) = tag(&text).filter(|found| !self.survey.tags.contains(found)) {
                return Some(found);
            }
        }
        self.error(path, span, "the feature code has too many language statements that name a language again or several at once");
        None
    }

    /// Writes a lookup block, which closes at `close`: its keyword and name, and with `script` or
    /// `language` statements in it one block for each part between them that has rules.
    fn finish_lookup(&mut self, file: &mut File<'_>, lookup: Lookup, close: usize) -> Closed {
        let Lookup { header, open, parts, breaks } = lookup;
        let Some(label) = header.get(1).copied() else { return Closed::Keep };
        let own = word(file.text, label).trim_start_matches('\\').to_string();
        let extension = header.get(2).copied().filter(|t| word(file.text, *t) == "useExtension");
        // fea-rs hands what it notes of a block without rules to the next lookup.
        if extension.is_some() && parts.contains(&true) {
            self.out.extensions.insert(own.clone());
        }
        let last = parts.len().saturating_sub(1);
        // A rule that applies the lookup by its name gets its last rules.
        let named = parts.iter().rposition(|rules| *rules).unwrap_or(last);
        let size = own.len().saturating_mul(2).saturating_add(STATEMENT_BYTES.saturating_mul(2));
        if !self.takes(file.path, label.start..label.end, size.saturating_mul(breaks.len())) {
            return Closed::Keep;
        }
        let own_text = if own == "mark" { format!("\\{own}") } else { own.clone() };
        let names: Vec<Option<String>> = parts
            .iter()
            .enumerate()
            .map(|(i, rules)| if i == named { Some(own_text.clone()) } else { rules.then(|| self.part(&own, extension.is_some())) })
            .collect();
        let name = |i: usize| names.get(i).and_then(|name| name.as_deref());
        match name(0) {
            Some(first) => {
                if named != 0 {
                    file.edit(label.start..label.end, first);
                } else {
                    escape(file, label);
                }
                if let Some(keyword) = extension {
                    file.edit(keyword.start..keyword.end, "");
                }
            }
            None => {
                header.iter().for_each(|t| file.edit(t.start..t.end, ""));
                file.edit(open..open.saturating_add(1), "");
            }
        }
        for (i, (number, span)) in breaks.into_iter().enumerate() {
            if let Some(name) = name(i) {
                file.beside(span.start, format!("}} {name}; "), Beside::EndsPart, number);
            }
            if let Some(name) = name(i.saturating_add(1)) {
                file.beside(span.end, format!(" lookup {name} {{"), Beside::BeginsPart, number);
            }
        }
        match name(last) {
            _ if named == last => Closed::Keep,
            Some(name) => Closed::Rename(name.to_string()),
            None => {
                file.edit(close..close.saturating_add(1), "");
                Closed::Remove
            }
        }
    }

    /// A new name for a part of the lookup block `own`.
    fn part(&mut self, own: &str, extension: bool) -> String {
        while self.survey.parts.contains(&self.next_part) {
            self.next_part = self.next_part.saturating_add(1);
        }
        let name = format!("{PART}{}", self.next_part);
        self.next_part = self.next_part.saturating_add(1);
        if extension {
            self.out.extensions.insert(name.clone());
        }
        self.out.parts.insert(name.clone(), own.to_string());
        name
    }

    // ---- Substitutions ----

    fn substitution(&mut self, file: &mut File<'_>, tokens: &[Tok]) {
        let text = file.text;
        let at = |keyword: &str| tokens.iter().position(|t| word(text, *t) == keyword);
        let marked = tokens.iter().any(|t| t.is(b'\''));
        let reverse = tokens.first().is_some_and(|t| matches!(word(text, *t), "rsub" | "reversesub"));
        let by = at("by");
        if reverse || !marked {
            file.end_in_line();
        }
        if reverse && !marked {
            // fea-rs asks for the mark where the rule has no context.
            let target = by.and_then(|by| tokens.get(1..by));
            if let (Some(1), Some(last)) = (target.and_then(items).map(|i| i.len()), target.and_then(|t| t.last())) {
                file.edit(last.end..last.end, "'");
            }
        }
        if marked && !reverse && at("lookup").is_none() {
            let from = at("from");
            let made = by.and_then(|by| tokens.get(by.saturating_add(1)..));
            let several = tokens.iter().filter(|t| t.is(b'\'')).count() == 1
                && made.is_some_and(|made| matches!(made, [one] if word(text, *one) == "NULL") || items(made).is_some_and(|items| items.len() > 1));
            if from.is_some() || several {
                // Both are one-to-many substitutions for fea-rs, but not of one lookup.
                if file.alternates.is_some_and(|known| known != from.is_some()) {
                    self.begin_lookups(file, tokens);
                }
                file.alternates = Some(from.is_some());
            }
            if let Some(from) = from {
                return self.alternates(file, tokens, from);
            }
            if let Some(by) = by
                && self.in_line(file, tokens, by)
            {
                return;
            }
        }
        if let Some(by) = by {
            self.single_replacement(file, tokens, by);
        }
    }

    /// The glyph's name as code.
    fn name(&self, glyph: u16) -> &str {
        self.order.names().get(usize::from(glyph)).map_or("", String::as_str)
    }

    /// `glyphs` as code, when it fits.
    fn names(&mut self, path: &str, span: Range<usize>, glyphs: &[u16]) -> Option<String> {
        // Each with the `\` and the spaces around it.
        let size = glyphs.iter().fold(0usize, |n, glyph| n.saturating_add(self.name(*glyph).len()).saturating_add(3));
        if !self.takes(path, span, size) {
            return None;
        }
        let mut out = String::with_capacity(size);
        glyphs.iter().for_each(|glyph| out.push_str(&written(self.name(*glyph))));
        Some(out)
    }

    /// `by [b]` as `by b`, for fea-rs replaces a glyph by a glyph only.
    fn single_replacement(&mut self, file: &mut File<'_>, tokens: &[Tok], by: usize) {
        let Some(replacement) = tokens.get(by.saturating_add(1)..) else { return };
        let (Some(first), Some(last)) = (replacement.first(), replacement.last()) else { return };
        let one = items(replacement).is_some_and(|items| items.len() == 1);
        if !one || !(first.is(b'[') || word(file.text, *first).starts_with('@')) {
            return;
        }
        let span = first.start..last.end;
        if let Some([glyph]) = self.members(file.text, replacement).as_deref()
            && let Some(name) = self.names(file.path, span.clone(), &[*glyph])
        {
            file.edit(span, name);
        }
    }

    /// An in-line alternate substitution, of one glyph as feaLib has it, as a one-to-many one.
    fn alternates(&mut self, file: &mut File<'_>, tokens: &[Tok], from: usize) {
        let (Some(keyword), Some(set)) = (tokens.get(from), tokens.get(from.saturating_add(1)..)) else { return };
        let (Some(first), Some(last)) = (set.first(), set.last()) else { return };
        let target = tokens.iter().position(|t| t.is(b'\'')).and_then(|mark| tokens.get(mark.checked_sub(1)?));
        if !target.is_some_and(|t| t.kind == Kind::Word && !word(file.text, *t).starts_with('@')) {
            return;
        }
        let Some(glyphs) = self.members(file.text, set).filter(|glyphs| !glyphs.is_empty()) else { return };
        let mut written = vec![0, 0];
        written.extend(glyphs);
        if let Some(names) = self.names(file.path, keyword.start..last.end, &written) {
            file.edit(keyword.start..keyword.end, "by");
            file.edit(first.start..last.end, names);
            self.out.alternates = true;
        }
    }

    /// Sees to it that fea-rs puts the in-line substitution of a contextual rule into one lookup:
    /// where an earlier rule makes something else of one of its glyphs or ligatures, it would take
    /// a lookup that does not fit, or several. Whether the replacement is written.
    fn in_line(&mut self, file: &mut File<'_>, tokens: &[Tok], by: usize) -> bool {
        let Some((kind, made, result)) = self.substituted(file.text, tokens, by) else { return false };
        let differs = |(from, to): &(u64, u64)| file.in_line.get(from).is_some_and(|known| *known != Some(*to));
        let clashes = made.len() > 1 && made.iter().any(differs);
        if clashes && kind != InLine::Single {
            let alternates = file.alternates;
            self.begin_lookups(file, tokens);
            file.alternates = alternates;
        }
        let count = made.len();
        for (from, to) in made {
            let known = file.in_line.entry(from).or_insert(Some(to));
            if *known != Some(to) {
                *known = None;
            }
        }
        // Of two classes fea-rs looks at every pair.
        let (true, InLine::Single, Some(glyph)) = (clashes, kind, result) else { return false };
        let (Some(first), Some(last)) = (tokens.get(by.saturating_add(1)), tokens.last()) else { return false };
        let span = first.start..last.end;
        if let Some(names) = self.names(file.path, span.clone(), &vec![glyph; count]) {
            file.edit(span, format!("[{names}]"));
        }
        true
    }

    /// Makes fea-rs begin new in-line lookups with this rule.
    fn begin_lookups(&mut self, file: &mut File<'_>, rule: &[Tok]) {
        const BREAK: &str = "subtable; ";
        file.end_in_line();
        if let Some(first) = rule.first()
            && self.takes(file.path, first.start..first.end, BREAK.len())
        {
            file.edit(first.start..first.start, BREAK);
        }
    }

    /// The glyphs of each marked glyph or class of `sequence`; `None` when they cannot be told, or
    /// stand for more sequences than `check.rs` lets a rule have.
    fn targets(&mut self, text: &str, sequence: &[Tok]) -> Option<Vec<Vec<u16>>> {
        let items = items(sequence)?;
        let (from, to) = (items.iter().position(|i| i.marked)?, items.iter().rposition(|i| i.marked)?);
        let marked = items.get(from..=to)?;
        // fea-rs refuses an unmarked glyph between marked ones.
        if marked.len() > self.limits.ligature_components || !marked.iter().all(|i| i.marked) {
            return None;
        }
        let mut targets: Vec<Vec<u16>> = Vec::new();
        for item in marked {
            targets.push(self.members(text, sequence.get(item.tokens.clone())?)?);
        }
        let sequences = targets.iter().fold(1usize, |n, glyphs| n.saturating_mul(glyphs.len()));
        self.sequences = self.sequences.checked_sub(sequences).filter(|_| sequences <= self.limits.rule_sequences)?;
        Some(targets)
    }

    /// What the in-line substitution of a contextual rule makes of each glyph, or of each sequence of
    /// glyphs for a ligature, both as hashes, and the one glyph it makes of all of them.
    #[allow(clippy::type_complexity)]
    fn substituted(&mut self, text: &str, tokens: &[Tok], by: usize) -> Option<(InLine, Vec<(u64, u64)>, Option<u16>)> {
        let output = tokens.get(by.saturating_add(1)..)?;
        let targets = self.targets(text, tokens.get(1..by)?)?;
        let mut results: Vec<Vec<u16>> = Vec::new();
        let null = matches!(output, [one] if word(text, *one) == "NULL");
        for item in items(output)?.into_iter().filter(|_| !null) {
            results.push(self.members(text, output.get(item.tokens)?)?);
        }
        let one = match results.as_slice() {
            [result] if result.len() == 1 => result.first().copied(),
            _ => None,
        };
        if let [glyphs] = targets.as_slice() {
            if !results.iter().all(|r| r.len() == 1 || r.len() == glyphs.len()) {
                return None;
            }
            let kind = if results.len() == 1 { InLine::Single } else { InLine::Multiple };
            // A replacement too long to be read again for each glyph never equals another rule's.
            let short = results.len().saturating_mul(glyphs.len()) <= self.limits.rule_sequences;
            let replacement = |i: usize| results.iter().map(|r| r.get(i).or(r.first()).copied()).collect::<Vec<_>>();
            let result = |i: usize| if short { hash((kind, replacement(i))) } else { hash((kind, by, tokens.first().map(|t| t.start), i)) };
            let made = glyphs.iter().enumerate().map(|(i, glyph)| (hash((kind, [*glyph].as_slice())), result(i)));
            return Some((kind, made.collect(), one));
        }
        let result = hash((InLine::Ligature, one?));
        let count = targets.iter().fold(1usize, |n, glyphs| n.saturating_mul(glyphs.len()));
        let mut made = Vec::with_capacity(count);
        let mut sequence: Vec<u16> = Vec::with_capacity(targets.len());
        for n in 0..count {
            sequence.clear();
            let mut rest = n;
            for glyphs in &targets {
                sequence.push(*glyphs.get(rest.checked_rem(glyphs.len())?)?);
                rest = rest.checked_div(glyphs.len())?;
            }
            made.push((hash((InLine::Ligature, sequence.as_slice())), result));
        }
        Some((InLine::Ligature, made, one))
    }

    // ---- Glyph classes ----

    /// The glyphs a glyph, class or class name stands for, in order; `None` when it cannot be told
    /// (a predicate, a glyph the font lacks, a class that is not defined). `tokens` are of the file
    /// being written.
    fn members(&mut self, text: &str, tokens: &[Tok]) -> Option<Vec<u16>> {
        let mut out = Vec::new();
        self.collect(text, tokens, (self.file, tokens.first()?.start), 0, &mut out)?;
        Some(out)
    }

    /// Adds those glyphs to `out`, the class names being those in force at `from`.
    fn collect(&mut self, text: &str, tokens: &[Tok], from: Offset, depth: usize, out: &mut Vec<u16>) -> Option<()> {
        let order = self.order;
        let id = |name: &str| order.id(name).map(|id| id.to_u16());
        let mut at = 0usize;
        while let Some(tok) = tokens.get(at).copied() {
            at = at.saturating_add(1);
            if tok.is(b'[') || tok.is(b']') {
                continue;
            }
            let name = word(text, tok);
            if name.starts_with('@') {
                let class = self.class(name, from, depth)?;
                self.members = self.members.checked_sub(class.len())?;
                out.extend(class.iter());
                continue;
            }
            let bare = name.strip_prefix('\\').unwrap_or(name);
            let next = |i: usize| tokens.get(i).map_or("", |t| word(text, *t));
            let ends = match next(at) {
                "-" => {
                    at = at.saturating_add(2);
                    Some((bare, next(at.saturating_sub(1)).trim_start_matches('\\')))
                }
                to if to.len() > 1 && to.starts_with('-') && !order.has_name(to) => {
                    at = at.saturating_add(1);
                    Some((bare, to.trim_start_matches('-')))
                }
                _ if id(bare).is_none() => {
                    // A range between two glyphs of the font, or one it cannot be told from.
                    let mut splits = bare.match_indices('-').filter_map(|(i, _)| Some((bare.get(..i)?, bare.get(i.saturating_add(1)..)?)));
                    Some(splits.find(|(from, to)| order.has_name(from) && order.has_name(to))?)
                }
                _ => None,
            };
            let Some((from, to)) = ends else {
                self.members = self.members.checked_sub(1)?;
                out.push(id(bare)?);
                continue;
            };
            let range = glyph_range(from, to)?;
            self.members = self.members.checked_sub(range.len())?;
            for name in range {
                out.push(id(&name)?);
            }
        }
        Some(())
    }

    /// The glyphs of the class `name` at `from`.
    fn class(&mut self, name: &str, from: Offset, depth: usize) -> Option<Rc<Vec<u16>>> {
        let survey = self.survey;
        let (definitions, wanted) = survey.class(name, from)?;
        let wanted = definitions.get(..=wanted)?;
        if let Some(known) = self.classes.get(&wanted.last()?.at()) {
            return known.clone();
        }
        if depth >= MAX_CLASS_DEPTH {
            return None;
        }
        // The earlier ones first, for each may be made of the one before it.
        let known = wanted.iter().rposition(|d| self.classes.contains_key(&d.at())).map_or(0, |i| i.saturating_add(1));
        for definition in wanted.iter().skip(known) {
            let (text, _) = survey.texts.get(definition.file)?;
            let mut tokens = Vec::new();
            let mut pos = definition.value.start;
            while let Some(tok) = next_token(text.as_bytes(), pos).filter(|t| t.end <= definition.value.end && tokens.len() < MAX_STATEMENT_TOKENS) {
                pos = tok.end.max(pos.saturating_add(1));
                tokens.push(tok);
            }
            let mut glyphs = Vec::new();
            let found = self.collect(text, &tokens, definition.at(), depth.saturating_add(1), &mut glyphs);
            self.classes.insert(definition.at(), found.map(|()| Rc::new(glyphs)));
        }
        self.classes.get(&wanted.last()?.at()).cloned().flatten()
    }
}

/// Writes the lookup name `label` so that fea-rs does not take it for the keyword.
fn escape(file: &mut File<'_>, label: Tok) {
    if word(file.text, label) == "mark" {
        file.edit(label.start..label.start, "\\");
    }
}

/// Counts a `script` or `language` statement, which ends the part of the lookup block it is in. Its
/// number.
fn system_statement(file: &mut File<'_>, span: Range<usize>) -> usize {
    file.end_in_line();
    if let Some(feature) = &mut file.feature {
        feature.run = None;
    }
    let number = file.systems;
    file.systems = number.saturating_add(1);
    if let [Block::Feature, Block::Lookup(lookup)] = file.blocks.as_mut_slice() {
        lookup.breaks.push((number, span));
        lookup.parts.push(false);
    }
    number
}
