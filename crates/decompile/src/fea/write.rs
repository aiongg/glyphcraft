//! Layout tables read into lines of feature code: the one feature-code writer. [`super`] lays
//! the lines out as a document's entries when a compiled font is opened (M8.23), and
//! `glyphcraft_tables::fea_write` lays them out as one feature file (M12.12, `features
//! decompile`).
//!
//! [`Writer::read`] reads `GSUB`, `GPOS`, `GDEF` and `BASE` through any [`TableProvider`] into a
//! [`Layout`]: lines kept apart per lookup, per feature and per block. [`Writer::render`] turns
//! chunks of lines into text and names the glyph sets that repeat.
//!
//! Input is untrusted: every record, glyph and rule read is charged to [`MAX_LAYOUT_WORK`],
//! what the lines hold until they are written to [`MAX_LAYOUT_MEMORY`], the text is capped by the
//! caller ([`super::MAX_TEXT`] on open) and counted before any of it is written, and lookup
//! nesting is followed at most [`super::MAX_NESTING`] deep.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use skrifa::raw::tables::base::{Base, MinMax};
use skrifa::raw::tables::gdef::{CaretValue, Gdef};
use skrifa::raw::tables::gpos::{
    AnchorTable, MarkArray, PairPos, PairPosFormat1, PairPosFormat2, PositionLookup, PositionSubtables, SinglePos, ValueFormat, ValueRecord,
};
use skrifa::raw::tables::gsub::{SingleSubst, SubstitutionLookup, SubstitutionSubtables};
use skrifa::raw::tables::layout::{
    ChainedSequenceContext, ClassDef, CoverageTable, DeviceOrVariationIndex, FeatureList, FeatureParams, LangSys, ScriptList, SequenceContext,
    SequenceLookupRecord,
};
use skrifa::raw::tables::variations::{DeltaSetIndex, ItemVariationStore};
use skrifa::raw::types::{BigEndian, F2Dot14, GlyphId16, Tag};
use skrifa::raw::{FontRef, ReadError, TableProvider};

use super::MAX_NESTING;
use crate::gpos_kern::moves_with_its_advance;
use crate::peaks::DeltaWork;

/// Most units of work (records, glyphs, rules) spent reading one font's layout tables.
pub const MAX_LAYOUT_WORK: usize = 50_000_000;

/// Most glyphs one coverage table can list: one for each glyph id. Only ranges that overlap list more.
const MAX_COVERED: usize = 65_536;

/// Most bytes the lines read from one font may hold, by estimate. A few kilobytes of tables can give
/// millions of rules, as subtables may share one place in the font. A kerning pair takes about 280
/// bytes, so this holds nearly twice the 2,000,000 pairs the kerning reader takes.
pub const MAX_LAYOUT_MEMORY: usize = 1 << 30;

/// The bytes a short piece of text takes besides its characters.
const ALLOCATION: usize = 32;

/// One step of indentation.
const INDENT: &str = "    ";

/// The bytes a rule takes at least.
const STATEMENT: usize = 192;

/// The length of the name [`Writer::glyph_text`] gives a glyph id the font does not have.
const UNNAMED_LEN: usize = 10;

/// A table or feature tag as bytes.
pub type T4 = [u8; 4];

pub const GSUB: T4 = *b"GSUB";
pub const GPOS: T4 = *b"GPOS";
pub const GDEF: T4 = *b"GDEF";
pub const BASE: T4 = *b"BASE";
pub const DFLT_LANG: T4 = *b"dflt";
/// Every layout table the writer reads.
pub const LAYOUT_TABLES: [T4; 4] = [GSUB, GPOS, GDEF, BASE];

/// Why the layout could not be written as feature code.
#[derive(Debug)]
pub enum FeaError {
    /// A table cannot be read.
    Invalid(String),
    /// Reading needs more than [`MAX_LAYOUT_WORK`] units of work.
    TooMuchWork,
    /// The rules read would hold more than [`MAX_LAYOUT_MEMORY`] bytes.
    TooMuchMemory,
    /// The text would be longer than this many bytes.
    TooLong(usize),
}

impl fmt::Display for FeaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FeaError::Invalid(m) => f.write_str(m),
            FeaError::TooMuchWork => write!(f, "the layout tables need more than {MAX_LAYOUT_WORK} units of work to read"),
            FeaError::TooMuchMemory => write!(f, "the rules of the layout tables need more than {} MB of memory", MAX_LAYOUT_MEMORY >> 20),
            FeaError::TooLong(n) => write!(f, "the feature code would be larger than {n} bytes"),
        }
    }
}

pub type R<T> = Result<T, FeaError>;

fn read_err(what: &str, e: ReadError) -> FeaError {
    FeaError::Invalid(format!("the {what} cannot be read: {e}"))
}

/// A tag as feature code writes it: trailing spaces dropped (`TRK ` is `TRK`).
pub fn fea_tag(tag: T4) -> String {
    String::from_utf8_lossy(&tag).trim_end().to_string()
}

/// A tag as part of a name: other characters than a name can hold become `_`.
fn sanitize_tag(tag: T4) -> String {
    sanitize(&fea_tag(tag))
}

fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '.' { c } else { '_' }).collect()
}

/// The work left for one run; every record, glyph and rule read is charged before it is used.
struct Budget {
    left: usize,
    /// The bytes left for what the lines hold.
    room: usize,
    /// A charge was refused: what was read is not all there is.
    exceeded: bool,
    /// There was no room for a line; every charge after it is refused.
    full: bool,
}

impl Budget {
    fn new() -> Self {
        Self { left: MAX_LAYOUT_WORK, room: MAX_LAYOUT_MEMORY, exceeded: false, full: false }
    }

    /// Takes `bytes` of the room for lines.
    fn hold(&mut self, bytes: usize) -> R<()> {
        match self.room.checked_sub(bytes) {
            Some(room) if !self.full => {
                self.room = room;
                Ok(())
            }
            _ => {
                self.full = true;
                Err(FeaError::TooMuchMemory)
            }
        }
    }

    fn charge(&mut self, units: usize) -> R<()> {
        if self.full {
            return Err(FeaError::TooMuchMemory);
        }
        match self.left.checked_sub(units) {
            Some(left) => {
                self.left = left;
                Ok(())
            }
            None => {
                self.left = 0;
                self.exceeded = true;
                Err(FeaError::TooMuchWork)
            }
        }
    }
}

/// Sentences, each once, in the order they first came.
#[derive(Default)]
struct Notes {
    list: Vec<String>,
    seen: HashSet<String>,
}

impl Notes {
    fn push(&mut self, note: String) {
        if !self.seen.contains(&note) {
            self.seen.insert(note.clone());
            self.list.push(note);
        }
    }
}

/// Names the compiler reads as keywords; a glyph with one of these names is written escaped.
const KEYWORDS: &[&str] = &[
    "anchor",
    "anchorDef",
    "anon",
    "anonymous",
    "base",
    "by",
    "contour",
    "contourpoint",
    "cursive",
    "cvParameters",
    "device",
    "enum",
    "enumerate",
    "exclude_dflt",
    "excludeDFLT",
    "feature",
    "featureNames",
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
    "ligature",
    "ligComponent",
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
    "sizemenuname",
    "sub",
    "substitute",
    "subtable",
    "table",
    "useExtension",
    "UseMarkFilteringSet",
    "valueRecordDef",
];

/// The glyph name as feature code writes it, and whether feature syntax can hold it at all.
fn fea_glyph_name(name: &str) -> (String, bool) {
    let start = |c: char| c.is_ascii_alphabetic() || "_+*:.^~!".contains(c);
    let cont = |c: char| c.is_ascii_alphanumeric() || "_.+*:^~!/-".contains(c);
    let mut chars = name.chars();
    let valid = chars.next().is_some_and(start) && chars.all(cont);
    if KEYWORDS.contains(&name) { (format!("\\{name}"), valid) } else { (name.to_string(), valid) }
}

// ── the text being built ─────────────────────────────────────────────────────────────────────

pub enum Piece {
    Text(String),
    Glyph(u16),
    /// A glyph set by id; `true` writes a single glyph in brackets (a class).
    Set(usize, bool),
}

pub struct Line {
    pub indent: usize,
    pub pieces: Vec<Piece>,
    /// Lookups (of the lookup's own table) this rule calls.
    pub refs: Vec<u16>,
}

impl Line {
    pub fn text(indent: usize, s: String) -> Self {
        Self { indent, pieces: vec![Piece::Text(s)], refs: Vec::new() }
    }

    fn new(indent: usize, pieces: Vec<Piece>) -> Self {
        Self { indent, pieces, refs: Vec::new() }
    }

    /// The `subtable;` break between two subtables.
    pub fn is_subtable_break(&self) -> bool {
        matches!(self.pieces.as_slice(), [Piece::Text(t)] if t == "subtable;")
    }

    /// About how many bytes the line holds.
    fn bytes(&self) -> usize {
        let texts = self.pieces.iter().map(|p| if let Piece::Text(t) = p { t.len().saturating_add(ALLOCATION) } else { 0 });
        let refs = self.refs.len().saturating_mul(size_of::<u16>());
        let pieces = self.pieces.len().saturating_mul(size_of::<Piece>());
        texts.fold(size_of::<Self>().saturating_add(pieces).saturating_add(refs), usize::saturating_add)
    }

    /// A rule, not a comment or a subtable break.
    fn is_rule(&self) -> bool {
        !self.is_subtable_break() && !matches!(self.pieces.first(), Some(Piece::Text(t)) if t.starts_with('#'))
    }
}

/// Removes the calls of contextual rules to the lookups of `empty` (lookups without rules). Such
/// a call does nothing, and the feature compiler cannot give the called lookup a type. A rule
/// left without calls still stops the lookup where it matches, which an `ignore` rule does too.
fn drop_empty_calls(lookups: &mut HashMap<u16, LookupOut>, empty: &BTreeSet<u16>, calls: &HashSet<String>) {
    for l in lookups.values_mut() {
        for line in &mut l.body {
            if !line.refs.iter().any(|r| empty.contains(r)) {
                continue;
            }
            line.refs.retain(|r| !empty.contains(r));
            line.pieces.retain(|p| !matches!(p, Piece::Text(t) if calls.contains(t)));
            if line.refs.is_empty()
                && let Some(Piece::Text(kw)) = line.pieces.first_mut()
                && !kw.starts_with("ignore ")
            {
                *kw = format!("ignore {kw}");
            }
        }
    }
}

/// One lookup read into lines.
pub struct LookupOut {
    pub table: T4,
    pub index: u16,
    pub name: String,
    /// The lookup type (extension lookups read through).
    pub kind: u16,
    /// The font stores the lookup through extension lookups.
    pub extension: bool,
    pub flag: Option<Line>,
    /// `markClass` statements the lookup's rules need.
    pub pre: Vec<Line>,
    pub body: Vec<Line>,
    /// Lookups its contextual rules call.
    pub refs: BTreeSet<u16>,
}

/// (not DFLT, script, not dflt, language): sorts `DFLT` and `dflt` first.
pub type SysKey = (bool, T4, bool, T4);

fn sys_key(script: T4, language: T4) -> SysKey {
    (&script != b"DFLT", script, language != DFLT_LANG, language)
}

/// A feature's lookups per language system: (required, lookups by table).
pub type Systems = BTreeMap<SysKey, (bool, Vec<(T4, u16)>)>;

/// Everything read from the layout tables, before it is laid out.
#[derive(Default)]
pub struct Layout {
    /// The language systems the features use, `DFLT dflt` first.
    pub systems: BTreeSet<SysKey>,
    /// Notes on what the tables hold that has no feature syntax.
    pub head: Vec<Line>,
    pub features: BTreeMap<T4, Systems>,
    /// Feature parameters written as statements (`size`), or notes.
    pub params: BTreeMap<T4, Vec<Line>>,
    /// The name ID of a stylistic set's name.
    pub set_names: BTreeMap<T4, u16>,
    /// Every lookup, `GSUB` first, each table in lookup-list order except that a lookup a
    /// contextual rule calls comes before the rule.
    pub lookups: Vec<LookupOut>,
    pub gdef: Vec<Line>,
    pub base: Vec<Line>,
}

/// One class definition read into sets.
struct Classes {
    by: BTreeMap<u16, Vec<u16>>,
    /// Every glyph of the font no class holds (class 0).
    zero: Vec<u16>,
    /// The class of each glyph that has one other than 0.
    of: HashMap<u16, u16>,
}

impl Classes {
    fn glyphs(&self, class: u16) -> Vec<u16> {
        if class == 0 { self.zero.clone() } else { self.by.get(&class).cloned().unwrap_or_default() }
    }

    /// The units of work [`Classes::glyphs`] is charged for.
    fn work(&self, class: u16) -> usize {
        let held = if class == 0 { self.zero.len() } else { self.by.get(&class).map_or(0, Vec::len) };
        held.saturating_add(1)
    }

    /// Whether `class` holds a glyph.
    fn has(&self, class: u16) -> bool {
        if class == 0 { !self.zero.is_empty() } else { self.by.contains_key(&class) }
    }

    /// `glyphs` by class, each class in the order given; glyph ids past the font's `count` glyphs
    /// are in none.
    fn split(&self, glyphs: &[u16], count: usize) -> HashMap<u16, Vec<u16>> {
        let mut out: HashMap<u16, Vec<u16>> = HashMap::new();
        for g in glyphs.iter().filter(|g| usize::from(**g) < count) {
            out.entry(self.of.get(g).copied().unwrap_or(0)).or_default().push(*g);
        }
        out
    }
}

/// A contextual rule with its glyph sets in logical order.
struct CtxRule {
    back: Vec<Vec<u16>>,
    input: Vec<Vec<u16>>,
    look: Vec<Vec<u16>>,
    records: Vec<(u16, u16)>,
}

impl CtxRule {
    /// About how many bytes the rule holds.
    fn bytes(&self) -> usize {
        let set = |s: &Vec<u16>| size_of::<Vec<u16>>().saturating_add(ALLOCATION).saturating_add(s.len().saturating_mul(size_of::<u16>()));
        let sets = self.back.iter().chain(&self.input).chain(&self.look).map(set);
        sets.fold(size_of::<Self>().saturating_add(self.records.len().saturating_mul(size_of::<(u16, u16)>())), usize::saturating_add)
    }
}

/// What [`Writer::render`] gives.
pub struct Rendered {
    /// Named glyph classes: name without `@`, members separated by spaces.
    pub classes: Vec<(String, String)>,
    /// The text of each chunk, in the order given.
    pub texts: Vec<String>,
    /// One sentence per construct without feature syntax.
    pub unsupported: Vec<String>,
    /// Glyph names used in the text that feature syntax cannot hold.
    pub bad_names: Vec<String>,
    /// Glyph ids used in the text that the font does not have (no name can refer to them).
    pub beyond: Vec<u16>,
}

/// What [`Writer::read`] reads.
#[derive(Clone, Copy, Debug)]
pub struct ReadOptions<'o> {
    /// The layout tables to read, of [`LAYOUT_TABLES`]. `GDEF` is used for lookup flags
    /// whether or not it is read as a block.
    pub tables: &'o [T4],
    /// Features left out, with the lookups only they reach.
    pub exclude: &'o [T4],
    /// When not empty, only these features and the lookups they reach.
    pub only: &'o [T4],
    /// A stylistic set's name is kept as its name ID ([`Layout::set_names`]) instead of a note.
    pub set_names: bool,
}

impl ReadOptions<'static> {
    /// Every layout table, every feature.
    pub const ALL: ReadOptions<'static> = ReadOptions { tables: &LAYOUT_TABLES, exclude: &[], only: &[], set_names: false };
}

/// The work left for reading a font's layout tables, when it is read more than once.
pub(crate) struct Work {
    /// Units of [`MAX_LAYOUT_WORK`].
    pub units: usize,
    pub deltas: DeltaWork,
}

impl Default for Work {
    fn default() -> Self {
        Work { units: MAX_LAYOUT_WORK, deltas: DeltaWork::default() }
    }
}

/// Reads layout tables into lines and renders them; see the module notes.
pub struct Writer<'a> {
    raw: &'a [String],
    names: Vec<String>,
    budget: Budget,
    count: usize,
    sets: Vec<Arc<[u16]>>,
    set_ids: HashMap<Arc<[u16]>, usize>,
    unsupported: Notes,
    gdef: Option<Gdef<'a>>,
    /// The glyphs of each mark attachment class of `GDEF`, read when a lookup flag first names one.
    mark_attachment: Option<BTreeMap<u16, Vec<u16>>>,
    /// The glyph set of each mark filtering set a lookup uses (an index into `sets`); `None` for
    /// one `GDEF` does not have.
    filter_sets: HashMap<u16, Option<usize>>,
    lookup_names: HashMap<T4, Vec<String>>,
    used_lookup_names: Taken,
    mark_class_names: HashSet<String>,
    /// The `GDEF` item variation store the variation indices of `GPOS` and `GDEF` point into.
    store: Option<ItemVariationStore<'a>>,
    /// The work left for the deltas of variable values.
    deltas: DeltaWork,
    /// The masters of a variable font: each non-default location as feature code (`wght=1n`) and
    /// as normalized coordinates, in `fvar` order.
    masters: Vec<(String, Vec<F2Dot14>)>,
    /// The axis tags of those locations, in `fvar` order.
    axis_tags: Vec<String>,
    /// `GSUB` lookups reached only through feature variations that open turns into alternate
    /// layers; they are not written ([`Writer::leave_out`]).
    variation_lookups: BTreeSet<u16>,
    /// The glyphs those lookups substitute in and the layer glyphs of colour glyphs, which open
    /// removes: left out of `GDEF`.
    leaving_glyphs: HashSet<u16>,
    /// Every `GSUB` feature variation becomes alternate layers: no note on them.
    variations_done: bool,
}

impl<'a> Writer<'a> {
    /// A writer for a font whose glyphs are named `names`, by glyph id.
    pub fn new(names: &'a [String]) -> Self {
        Self {
            raw: names,
            names: names.iter().map(|n| fea_glyph_name(n).0).collect(),
            budget: Budget::new(),
            count: names.len(),
            sets: Vec::new(),
            set_ids: HashMap::new(),
            unsupported: Notes::default(),
            gdef: None,
            mark_attachment: None,
            filter_sets: HashMap::new(),
            lookup_names: HashMap::new(),
            used_lookup_names: Taken::new(HashSet::new()),
            mark_class_names: HashSet::new(),
            store: None,
            deltas: DeltaWork::default(),
            masters: Vec::new(),
            axis_tags: Vec::new(),
            variation_lookups: BTreeSet::new(),
            leaving_glyphs: HashSet::new(),
            variations_done: false,
        }
    }

    /// Reads with the work `work` instead of a full budget.
    pub(crate) fn set_work(&mut self, work: Work) {
        self.budget.left = work.units;
        self.deltas = work.deltas;
    }

    /// The work reading left.
    pub(crate) fn take_work(&mut self) -> Work {
        Work { units: std::mem::take(&mut self.budget.left), deltas: std::mem::take(&mut self.deltas) }
    }

    /// Names the masters of a variable font, so variation indices are written as variable values
    /// (`(100 wght=1n:140)`). `locations` holds each non-default master as `(axis tag, normalized
    /// coordinate)` pairs in `fvar` order; the axes a master leaves at the default are written out
    /// as 0 and left out of the text.
    pub fn set_masters(&mut self, locations: &[Vec<(String, f64)>]) {
        self.axis_tags = locations.first().map(|l| l.iter().map(|(tag, _)| tag.trim_end().to_string()).collect()).unwrap_or_default();
        self.masters = locations
            .iter()
            .filter(|location| location.iter().any(|(_, v)| *v != 0.0))
            .map(|location| {
                let text: Vec<String> =
                    location.iter().filter(|(_, v)| *v != 0.0 && v.is_finite()).map(|(tag, v)| format!("{}={v}n", tag.trim_end())).collect();
                let coords: Vec<F2Dot14> = location.iter().map(|(_, v)| F2Dot14::from_f32(*v as f32)).collect();
                (text.join(","), coords)
            })
            .collect();
    }

    /// Leaves out the `GSUB` lookups `lookups`, which only feature variations reach, and the
    /// glyphs `glyphs` from the `GDEF` block; `all`: these are every feature variation of `GSUB`,
    /// so no note on them is written. Open turns them into alternate layers
    /// (`crate::feature_variations`). `glyphs` also holds the layer glyphs colour layers replace.
    pub fn leave_out(&mut self, lookups: BTreeSet<u16>, glyphs: HashSet<u16>, all: bool) {
        self.variation_lookups = lookups;
        self.leaving_glyphs = glyphs;
        self.variations_done = all;
    }

    /// Which of `among` the lines of `layout` name, leaving out the lookups `except`.
    pub fn glyphs_named(&self, layout: &Layout, among: &HashSet<u16>, except: &HashSet<(T4, u16)>) -> HashSet<u16> {
        let mut out = HashSet::new();
        if among.is_empty() {
            return out;
        }
        let lookup_lines =
            layout.lookups.iter().filter(|l| !except.contains(&(l.table, l.index))).flat_map(|l| l.flag.iter().chain(&l.pre).chain(&l.body));
        for line in lookup_lines.chain(&layout.gdef).chain(&layout.base) {
            for piece in &line.pieces {
                match piece {
                    Piece::Glyph(g) => {
                        if among.contains(g) {
                            out.insert(*g);
                        }
                    }
                    Piece::Set(id, _) => {
                        for g in self.sets.get(*id).into_iter().flat_map(|s| s.iter()) {
                            if among.contains(g) {
                                out.insert(*g);
                            }
                        }
                    }
                    Piece::Text(_) => {}
                }
            }
        }
        out
    }

    /// Records a construct without feature syntax and returns its comment line.
    pub fn note(&mut self, what: &str) -> Line {
        // Kept in the list and once more to find it again. A refusal shows at the next charge.
        let _ = self.budget.hold(what.len().saturating_add(ALLOCATION).saturating_mul(2));
        self.unsupported.push(what.to_string());
        Line::text(0, format!("# not written: {what}"))
    }

    /// `line`, once there is room for what it holds.
    fn held(&mut self, line: Line) -> R<Line> {
        self.budget.hold(line.bytes())?;
        Ok(line)
    }

    /// `rule`, once there is room for what it holds.
    fn held_rule(&mut self, rule: CtxRule) -> R<CtxRule> {
        self.budget.hold(rule.bytes())?;
        Ok(rule)
    }

    pub fn lookup_name(&self, table: T4, li: u16) -> String {
        self.lookup_names.get(&table).and_then(|v| v.get(usize::from(li))).cloned().unwrap_or_else(|| format!("{}_{li}", fea_tag(table)))
    }

    /// Reads the layout tables `options` names from `font`.
    pub fn read<P: TableProvider<'a>>(&mut self, font: &P, options: &ReadOptions) -> R<Layout> {
        let mut out = Layout::default();
        self.gdef = font.gdef().ok();
        self.store = self.gdef.as_ref().and_then(|g| g.item_var_store()).and_then(Result::ok);
        for table in [GSUB, GPOS] {
            if !options.tables.contains(&table) {
                continue;
            }
            let Some((scripts, features)) = layout_lists(font, table)? else { continue };
            if has_feature_variations(font, table) && !(table == GSUB && self.variations_done) {
                let line = self.note(&format!("the {} feature variations (alternate lookups chosen by axis location)", fea_tag(table)));
                out.head.push(line);
            }
            let systems = language_systems(&scripts, &mut self.budget)?;
            let count = lookup_count(font, table)?;
            let mut names: Vec<Option<String>> = vec![None; count];
            let mut roots: Vec<u16> = Vec::new();
            for (script, language, required, indices) in &systems {
                let indices: Vec<(u16, bool)> = required.map(|r| (r, true)).into_iter().chain(indices.iter().map(|f| (*f, false))).collect();
                for (index, required) in indices {
                    let (tag, ids) = feature_at(&features, index, &mut self.budget)?;
                    if options.exclude.contains(&tag) || !(options.only.is_empty() || options.only.contains(&tag)) {
                        continue;
                    }
                    let params = features
                        .feature_records()
                        .get(usize::from(index))
                        .and_then(|r| r.feature(features.offset_data()).ok())
                        .and_then(|f| f.feature_params())
                        .and_then(Result::ok);
                    if let Some(p) = params
                        && !out.params.contains_key(&tag)
                        && !out.set_names.contains_key(&tag)
                    {
                        match &p {
                            FeatureParams::StylisticSet(s) if options.set_names && tag.starts_with(b"ss") => {
                                out.set_names.insert(tag, s.ui_name_id().to_u16());
                            }
                            _ => {
                                let lines = self.feature_params(tag, &p);
                                out.params.insert(tag, lines);
                            }
                        }
                    }
                    out.systems.insert(sys_key(*script, *language));
                    let entry = out.features.entry(tag).or_default().entry(sys_key(*script, *language)).or_insert((false, Vec::new()));
                    entry.0 |= required;
                    for li in ids {
                        let Some(slot) = names.get_mut(usize::from(li)) else {
                            let line = self.note(&format!(
                                "feature '{}' names {} lookup {li}, which the lookup list does not have",
                                fea_tag(tag),
                                fea_tag(table)
                            ));
                            out.head.push(self.held(line)?);
                            continue;
                        };
                        if slot.is_none() {
                            *slot = Some(format!("{}_{}_{}_{li}", sanitize_tag(tag), sanitize_tag(*script), sanitize_tag(*language)));
                        }
                        // A statement of the feature calls it in each language system.
                        self.budget.hold(STATEMENT)?;
                        roots.push(li);
                        entry.1.push((table, li));
                    }
                }
            }
            let names: Vec<String> = names
                .into_iter()
                .enumerate()
                .map(|(i, n)| n.unwrap_or_else(|| format!("{}_{i}", fea_tag(table))))
                .map(|n| self.used_lookup_names.claim(n))
                .collect();
            self.lookup_names.insert(table, names);
            let every = options.exclude.is_empty() && options.only.is_empty();
            let mut candidates: Vec<u16> = if every { (0..count).filter_map(|i| u16::try_from(i).ok()).collect() } else { roots };
            if table == GSUB && !self.variation_lookups.is_empty() {
                candidates.retain(|li| !self.variation_lookups.contains(li));
            }
            let mut outs: HashMap<u16, LookupOut> = HashMap::new();
            let mut queue = candidates;
            while let Some(li) = queue.pop() {
                if outs.contains_key(&li) {
                    continue;
                }
                let lookup = self.lookup(font, table, li)?;
                queue.extend(lookup.refs.iter().copied().filter(|r| usize::from(*r) < count));
                outs.insert(li, lookup);
            }
            let empty: BTreeSet<u16> = outs.iter().filter(|(_, l)| !l.body.iter().any(Line::is_rule)).map(|(li, _)| *li).collect();
            if !empty.is_empty() {
                let calls: HashSet<String> = empty.iter().map(|li| format!(" lookup {}", self.lookup_name(table, *li))).collect();
                drop_empty_calls(&mut outs, &empty, &calls);
            }
            let mut order = Vec::new();
            let mut state: HashMap<u16, bool> = HashMap::new();
            let mut sorted: Vec<u16> = outs.keys().copied().collect();
            sorted.sort_unstable();
            for li in sorted {
                visit(li, &outs, &mut state, &mut order, 0);
            }
            for li in order {
                if let Some(lookup) = outs.remove(&li) {
                    out.lookups.push(lookup);
                }
            }
        }
        if options.tables.contains(&GDEF)
            && let Some(g) = self.gdef.clone()
        {
            out.gdef = self.gdef_block(&g)?;
        }
        if options.tables.contains(&BASE)
            && let Ok(base) = font.base()
        {
            out.base = self.base_block(&base)?;
        }
        // Lookup flags and variable values are read on past the limit.
        if self.budget.full {
            Err(FeaError::TooMuchMemory)
        } else if self.budget.exceeded {
            Err(FeaError::TooMuchWork)
        } else {
            Ok(out)
        }
    }

    fn set(&mut self, mut glyphs: Vec<u16>) -> usize {
        glyphs.sort_unstable();
        glyphs.dedup();
        if let Some(id) = self.set_ids.get(glyphs.as_slice()) {
            return *id;
        }
        let id = self.sets.len();
        let glyphs: Arc<[u16]> = glyphs.into();
        self.sets.push(Arc::clone(&glyphs));
        self.set_ids.insert(glyphs, id);
        id
    }

    /// A glyph set as one piece: a single glyph plain unless `class` asks for brackets.
    fn set_piece(&mut self, glyphs: Vec<u16>, class: bool) -> Piece {
        if !class
            && glyphs.len() == 1
            && let Some(g) = glyphs.first()
        {
            return Piece::Glyph(*g);
        }
        Piece::Set(self.set(glyphs), class)
    }

    fn coverage(&mut self, cov: Result<CoverageTable, ReadError>, what: &str) -> R<Vec<u16>> {
        self.budget.charge(1)?;
        let cov = cov.map_err(|e| read_err(what, e))?;
        let mut out = Vec::new();
        for g in cov.iter() {
            self.budget.charge(1)?;
            if out.len() >= MAX_COVERED {
                return Err(FeaError::Invalid(format!("the {what} cannot be read: it covers more glyphs than there are glyph ids")));
            }
            out.push(g.to_u16());
        }
        Ok(out)
    }

    fn classes(&mut self, cd: Result<ClassDef, ReadError>, what: &str) -> R<Classes> {
        let cd = cd.map_err(|e| read_err(what, e))?;
        let mut of: HashMap<u16, u16> = HashMap::new();
        let mut by: BTreeMap<u16, Vec<u16>> = BTreeMap::new();
        for (g, class) in cd.iter() {
            self.budget.charge(1)?;
            let g = g.to_u16();
            // A class can list glyph ids past the font's glyphs; no glyph run holds them.
            if class != 0
                && usize::from(g) < self.count
                && let Entry::Vacant(slot) = of.entry(g)
            {
                slot.insert(class);
                by.entry(class).or_default().push(g);
            }
        }
        self.budget.charge(self.count)?;
        let zero = (0..self.count).filter_map(|g| u16::try_from(g).ok()).filter(|g| !of.contains_key(g)).collect();
        Ok(Classes { by, zero, of })
    }

    // ── lookups ──────────────────────────────────────────────────────────────────────────────

    fn lookup<P: TableProvider<'a>>(&mut self, font: &P, table: T4, li: u16) -> R<LookupOut> {
        let name = self.lookup_name(table, li);
        let mut out =
            LookupOut { table, index: li, name, kind: 0, extension: false, flag: None, pre: Vec::new(), body: Vec::new(), refs: BTreeSet::new() };
        let what = format!("{} lookup {li}", fea_tag(table));
        if table == GSUB {
            let list = font.gsub().and_then(|t| t.lookup_list()).map_err(|e| read_err("GSUB lookup list", e))?;
            let lookup: SubstitutionLookup = list.lookups().get(usize::from(li)).map_err(|e| read_err(&what, e))?;
            out.flag = self.flag_line(lookup.lookup_flag().to_bits(), lookup.mark_filtering_set());
            let subtables = lookup.subtables().map_err(|e| read_err(&what, e))?;
            out.kind = gsub_kind(&subtables);
            out.extension = lookup.lookup_type() == 7;
            self.gsub_body(&subtables, &mut out)?;
        } else {
            let list = font.gpos().and_then(|t| t.lookup_list()).map_err(|e| read_err("GPOS lookup list", e))?;
            let lookup: PositionLookup = list.lookups().get(usize::from(li)).map_err(|e| read_err(&what, e))?;
            out.flag = self.flag_line(lookup.lookup_flag().to_bits(), lookup.mark_filtering_set());
            let subtables = lookup.subtables().map_err(|e| read_err(&what, e))?;
            out.kind = gpos_kind(&subtables);
            out.extension = lookup.lookup_type() == 9;
            self.gpos_body(&subtables, &mut out)?;
        }
        for line in &out.body {
            out.refs.extend(line.refs.iter().copied());
        }
        Ok(out)
    }

    /// The glyphs of mark attachment class `class` in `GDEF`; `None` when it has none. Every lookup
    /// of the font can name a class, so the classes are read once.
    fn mark_attachment_class(&mut self, class: u16) -> Option<Vec<u16>> {
        if self.mark_attachment.is_none() {
            let mut classes: BTreeMap<u16, Vec<u16>> = BTreeMap::new();
            if let Some(Ok(cd)) = self.gdef.as_ref().and_then(|g| g.mark_attach_class_def()) {
                for (g, class) in cd.iter() {
                    if self.budget.charge(1).is_err() {
                        break;
                    }
                    classes.entry(class).or_default().push(g.to_u16());
                }
            }
            self.mark_attachment = Some(classes);
        }
        let glyphs = self.mark_attachment.as_ref()?.get(&class)?.clone();
        self.budget.charge(glyphs.len()).is_ok().then_some(glyphs)
    }

    /// The glyph set of mark filtering set `index` in `GDEF`; `None` when it has none or an empty
    /// one. Every lookup of the font can use one set, so each is read once.
    fn mark_filter_set(&mut self, index: u16) -> Option<usize> {
        if let Some(set) = self.filter_sets.get(&index) {
            return *set;
        }
        let cov = self
            .gdef
            .as_ref()
            .and_then(|g| g.mark_glyph_sets_def())
            .and_then(Result::ok)
            .and_then(|sets| sets.coverages().get(usize::from(index)).ok());
        let glyphs = cov.and_then(|cov| self.coverage(Ok(cov), "mark filtering set").ok()).filter(|g| !g.is_empty());
        let set = glyphs.map(|glyphs| self.set(glyphs));
        self.filter_sets.insert(index, set);
        set
    }

    fn flag_line(&mut self, flag: u16, filter: Option<u16>) -> Option<Line> {
        if flag == 0 {
            return None;
        }
        let mut pieces = vec![Piece::Text("lookupflag".into())];
        for (bit, name) in [(1, "RightToLeft"), (2, "IgnoreBaseGlyphs"), (4, "IgnoreLigatures"), (8, "IgnoreMarks")] {
            if flag & bit != 0 {
                pieces.push(Piece::Text(format!(" {name}")));
            }
        }
        let attach = flag >> 8;
        if attach != 0 {
            match self.mark_attachment_class(attach) {
                Some(glyphs) => {
                    pieces.push(Piece::Text(" MarkAttachmentType ".into()));
                    let piece = self.set_piece(glyphs, true);
                    pieces.push(piece);
                }
                None => self.unsupported.push(format!("mark attachment type {attach}, which the GDEF table does not define")),
            }
        }
        if flag & 0x10 != 0 {
            match filter.and_then(|index| self.mark_filter_set(index)) {
                Some(set) => {
                    pieces.push(Piece::Text(" UseMarkFilteringSet ".into()));
                    pieces.push(Piece::Set(set, true));
                }
                None => self.unsupported.push("a mark filtering set the GDEF table does not define".into()),
            }
        }
        if flag & 0x00E0 != 0 {
            self.unsupported.push(format!("reserved lookup flag bits 0x{:04X}", flag & 0x00E0));
        }
        if pieces.len() == 1 {
            pieces.push(Piece::Text(" 0".into()));
        }
        pieces.push(Piece::Text(";".into()));
        Some(Line::new(1, pieces))
    }

    /// Starts subtable `i` of a lookup. Subtables may share one place in the font, so each is
    /// charged, also one that covers nothing.
    fn next_subtable(&mut self, out: &mut LookupOut, i: usize) -> R<()> {
        self.budget.charge(1)?;
        if i > 0 {
            out.body.push(self.held(Line::text(1, "subtable;".into()))?);
        }
        Ok(())
    }

    fn gsub_body(&mut self, subtables: &SubstitutionSubtables<'a>, out: &mut LookupOut) -> R<()> {
        let what = format!("{} subtable", out.name);
        match subtables {
            SubstitutionSubtables::Single(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let pairs: Vec<(u16, u16)> = match st.map_err(|e| read_err(&what, e))? {
                        SingleSubst::Format1(f) => {
                            let delta = i32::from(f.delta_glyph_id());
                            let cov = self.coverage(f.coverage(), &what)?;
                            cov.into_iter().map(|g| (g, u16::try_from((i32::from(g) + delta).rem_euclid(65_536)).unwrap_or(0))).collect()
                        }
                        SingleSubst::Format2(f) => {
                            let cov = self.coverage(f.coverage(), &what)?;
                            cov.into_iter().zip(f.substitute_glyph_ids().iter().map(|g| g.get().to_u16())).collect()
                        }
                    };
                    for (from, to) in pairs {
                        let pieces = vec![
                            Piece::Text("sub ".into()),
                            Piece::Glyph(from),
                            Piece::Text(" by ".into()),
                            Piece::Glyph(to),
                            Piece::Text(";".into()),
                        ];
                        out.body.push(self.held(Line::new(1, pieces))?);
                    }
                }
            }
            SubstitutionSubtables::Multiple(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let cov = self.coverage(st.coverage(), &what)?;
                    for (g, seq) in cov.into_iter().zip(st.sequences().iter()) {
                        let seq = seq.map_err(|e| read_err(&what, e))?;
                        let ids = seq.substitute_glyph_ids();
                        self.budget.charge(ids.len())?;
                        let mut pieces = vec![Piece::Text("sub ".into()), Piece::Glyph(g), Piece::Text(" by".into())];
                        if ids.is_empty() {
                            pieces.push(Piece::Text(" NULL".into()));
                        }
                        for id in ids {
                            pieces.push(Piece::Text(" ".into()));
                            pieces.push(Piece::Glyph(id.get().to_u16()));
                        }
                        pieces.push(Piece::Text(";".into()));
                        out.body.push(self.held(Line::new(1, pieces))?);
                    }
                }
            }
            SubstitutionSubtables::Alternate(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let cov = self.coverage(st.coverage(), &what)?;
                    for (g, set) in cov.into_iter().zip(st.alternate_sets().iter()) {
                        let set = set.map_err(|e| read_err(&what, e))?;
                        let ids = set.alternate_glyph_ids();
                        self.budget.charge(ids.len())?;
                        if ids.is_empty() {
                            continue;
                        }
                        // The order of alternates matters, so they are written as given.
                        let mut pieces = vec![Piece::Text("sub ".into()), Piece::Glyph(g), Piece::Text(" from [".into())];
                        for (k, id) in ids.iter().enumerate() {
                            if k > 0 {
                                pieces.push(Piece::Text(" ".into()));
                            }
                            pieces.push(Piece::Glyph(id.get().to_u16()));
                        }
                        pieces.push(Piece::Text("];".into()));
                        out.body.push(self.held(Line::new(1, pieces))?);
                    }
                }
            }
            SubstitutionSubtables::Ligature(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let cov = self.coverage(st.coverage(), &what)?;
                    for (g, set) in cov.into_iter().zip(st.ligature_sets().iter()) {
                        let set = set.map_err(|e| read_err(&what, e))?;
                        // A shaper takes the first ligature of a set that matches, so a later one
                        // with the same components never applies; the feature compiler refuses it.
                        let mut seen: HashSet<Vec<u16>> = HashSet::new();
                        for lig in set.ligatures().iter() {
                            let lig = lig.map_err(|e| read_err(&what, e))?;
                            let comps = lig.component_glyph_ids();
                            self.budget.charge(comps.len().saturating_add(1))?;
                            if !seen.insert(comps.iter().map(|c| c.get().to_u16()).collect()) {
                                continue;
                            }
                            let mut pieces = vec![Piece::Text("sub ".into()), Piece::Glyph(g)];
                            for c in comps {
                                pieces.push(Piece::Text(" ".into()));
                                pieces.push(Piece::Glyph(c.get().to_u16()));
                            }
                            pieces.extend([Piece::Text(" by ".into()), Piece::Glyph(lig.ligature_glyph().to_u16()), Piece::Text(";".into())]);
                            out.body.push(self.held(Line::new(1, pieces))?);
                        }
                    }
                }
            }
            SubstitutionSubtables::Contextual(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let rules = self.sequence_rules(&st, &what)?;
                    self.ctx_lines("sub", rules, out)?;
                }
            }
            SubstitutionSubtables::ChainContextual(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let rules = self.chain_rules(&st, &what)?;
                    self.ctx_lines("sub", rules, out)?;
                }
            }
            SubstitutionSubtables::Reverse(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let cov = self.coverage(st.coverage(), &what)?;
                    let subs: Vec<u16> = st.substitute_glyph_ids().iter().map(|g| g.get().to_u16()).collect();
                    let mut back = Vec::new();
                    for c in st.backtrack_coverages().iter() {
                        back.push(self.coverage(c, &what)?);
                    }
                    back.reverse();
                    let mut look = Vec::new();
                    for c in st.lookahead_coverages().iter() {
                        look.push(self.coverage(c, &what)?);
                    }
                    if cov.is_empty() || back.iter().chain(&look).any(Vec::is_empty) {
                        continue;
                    }
                    let mut pieces = vec![Piece::Text("rsub".into())];
                    for set in back {
                        pieces.push(Piece::Text(" ".into()));
                        pieces.push(self.set_piece(set, false));
                    }
                    // Input and replacement in coverage order, pairwise.
                    let pairs: Vec<(u16, u16)> = cov.iter().copied().zip(subs.iter().copied()).collect();
                    pieces.push(Piece::Text(" [".into()));
                    for (k, (g, _)) in pairs.iter().enumerate() {
                        if k > 0 {
                            pieces.push(Piece::Text(" ".into()));
                        }
                        pieces.push(Piece::Glyph(*g));
                    }
                    pieces.push(Piece::Text("]'".into()));
                    for set in look {
                        pieces.push(Piece::Text(" ".into()));
                        pieces.push(self.set_piece(set, false));
                    }
                    pieces.push(Piece::Text(" by [".into()));
                    for (k, (_, s)) in pairs.iter().enumerate() {
                        if k > 0 {
                            pieces.push(Piece::Text(" ".into()));
                        }
                        pieces.push(Piece::Glyph(*s));
                    }
                    pieces.push(Piece::Text("];".into()));
                    out.body.push(self.held(Line::new(1, pieces))?);
                }
            }
            SubstitutionSubtables::EmptyExtension => {
                let mut line = self.note(&format!("lookup {} is an extension lookup without subtables", out.name));
                line.indent = 1;
                out.body.push(line);
            }
        }
        Ok(())
    }

    fn gpos_body(&mut self, subtables: &PositionSubtables<'a>, out: &mut LookupOut) -> R<()> {
        let what = format!("{} subtable", out.name);
        match subtables {
            PositionSubtables::Single(s) => {
                for st in s.iter() {
                    self.budget.charge(1)?;
                    match st.map_err(|e| read_err(&what, e))? {
                        SinglePos::Format1(f) => {
                            let cov = self.coverage(f.coverage(), &what)?;
                            if cov.is_empty() {
                                continue;
                            }
                            let v = self.value(&f.value_record(), true);
                            let set = self.set_piece(cov, false);
                            out.body.push(self.held(Line::new(1, vec![Piece::Text("pos ".into()), set, Piece::Text(format!(" {v};"))]))?);
                        }
                        SinglePos::Format2(f) => {
                            let cov = self.coverage(f.coverage(), &what)?;
                            for (g, vr) in cov.into_iter().zip(f.value_records().iter()) {
                                let vr = vr.map_err(|e| read_err(&what, e))?;
                                let v = self.value(&vr, true);
                                let pieces = vec![Piece::Text("pos ".into()), Piece::Glyph(g), Piece::Text(format!(" {v};"))];
                                out.body.push(self.held(Line::new(1, pieces))?);
                            }
                        }
                    }
                }
            }
            PositionSubtables::Pair(s) => {
                let many = s.len() > 1;
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    match st.map_err(|e| read_err(&what, e))? {
                        PairPos::Format1(f) => {
                            let cov = self.coverage(f.coverage(), &what)?;
                            for (g, set) in cov.into_iter().zip(f.pair_sets().iter()) {
                                let set = set.map_err(|e| read_err(&what, e))?;
                                for rec in set.pair_value_records().iter() {
                                    self.budget.charge(1)?;
                                    let rec = rec.map_err(|e| read_err(&what, e))?;
                                    let line = self.pair_line(
                                        Piece::Glyph(g),
                                        Piece::Glyph(rec.second_glyph().to_u16()),
                                        rec.value_record1(),
                                        rec.value_record2(),
                                    );
                                    out.body.push(self.held(line)?);
                                }
                            }
                        }
                        PairPos::Format2(f) => {
                            let cov = self.coverage(f.coverage(), &what)?;
                            let cd1 = self.classes(f.class_def1(), &what)?;
                            let cd2 = self.classes(f.class_def2(), &what)?;
                            let n1 = usize::from(f.class1_count());
                            let n2 = usize::from(f.class2_count());
                            self.budget.charge(n1.saturating_mul(n2.max(1)))?;
                            let firsts = cd1.split(&cov, self.count);
                            // The glyph set of each second class, made where the first pair needs it:
                            // a class of many glyphs may be in as many pairs as there are first classes.
                            let mut seconds: HashMap<u16, usize> = HashMap::new();
                            // The first class of `cd2` other than 0 that has glyphs.
                            let filled = cd2.by.keys().next().copied().filter(|c| usize::from(*c) < n2);
                            for (c1, rec1) in f.class1_records().iter().enumerate().take(n1) {
                                let rec1 = rec1.map_err(|e| read_err(&what, e))?;
                                let Some(first) = u16::try_from(c1).ok().and_then(|c| firsts.get(&c)) else { continue };
                                let mut first_set: Option<usize> = None;
                                for (c2, rec2) in rec1.class2_records().iter().enumerate().take(n2) {
                                    let rec2 = rec2.map_err(|e| read_err(&what, e))?;
                                    if is_zero(rec2.value_record1()) && is_zero(rec2.value_record2()) {
                                        continue;
                                    }
                                    let Some(c2) = u16::try_from(c2).ok().filter(|c| cd2.has(*c)) else { continue };
                                    let a = *first_set.get_or_insert_with(|| self.set(first.clone()));
                                    let b = *seconds.entry(c2).or_insert_with(|| self.set(cd2.glyphs(c2)));
                                    let line = self.pair_line(Piece::Set(a, true), Piece::Set(b, true), rec2.value_record1(), rec2.value_record2());
                                    out.body.push(self.held(line)?);
                                }
                                // A covered first glyph stops later subtables even with a zero value.
                                if first_set.is_none()
                                    && many
                                    && let Some(c2) = filled
                                {
                                    let a = self.set(first.clone());
                                    let b = *seconds.entry(c2).or_insert_with(|| self.set(cd2.glyphs(c2)));
                                    let pieces = vec![
                                        Piece::Text("pos ".into()),
                                        Piece::Set(a, true),
                                        Piece::Text(" ".into()),
                                        Piece::Set(b, true),
                                        Piece::Text(" 0;".into()),
                                    ];
                                    out.body.push(self.held(Line::new(1, pieces))?);
                                }
                            }
                        }
                    }
                }
            }
            PositionSubtables::Cursive(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let cov = self.coverage(st.coverage(), &what)?;
                    let data = st.offset_data();
                    for (g, rec) in cov.into_iter().zip(st.entry_exit_record().iter()) {
                        let entry = self.anchor(rec.entry_anchor(data));
                        let exit = self.anchor(rec.exit_anchor(data));
                        out.body
                            .push(Line::new(1, vec![Piece::Text("pos cursive ".into()), Piece::Glyph(g), Piece::Text(format!(" {entry} {exit};"))]));
                    }
                }
            }
            PositionSubtables::MarkToBase(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let classes = self.mark_classes(out, i, st.mark_coverage(), st.mark_array(), st.mark_class_count(), &what)?;
                    let bases = self.coverage(st.base_coverage(), &what)?;
                    let array = st.base_array().map_err(|e| read_err(&what, e))?;
                    let data = array.offset_data();
                    let mut rows: Vec<(u16, Vec<String>)> = Vec::new();
                    for (g, rec) in bases.into_iter().zip(array.base_records().iter()) {
                        let rec = rec.map_err(|e| read_err(&what, e))?;
                        let anchors = rec.base_anchors(data);
                        let parts = self.attach_parts(&classes, |c| anchors.get(c))?;
                        if !parts.is_empty() {
                            rows.push((g, parts));
                        }
                    }
                    self.group_attach(out, "pos base ", rows);
                }
            }
            PositionSubtables::MarkToMark(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let classes = self.mark_classes(out, i, st.mark1_coverage(), st.mark1_array(), st.mark_class_count(), &what)?;
                    let bases = self.coverage(st.mark2_coverage(), &what)?;
                    let array = st.mark2_array().map_err(|e| read_err(&what, e))?;
                    let data = array.offset_data();
                    let mut rows: Vec<(u16, Vec<String>)> = Vec::new();
                    for (g, rec) in bases.into_iter().zip(array.mark2_records().iter()) {
                        let rec = rec.map_err(|e| read_err(&what, e))?;
                        let anchors = rec.mark2_anchors(data);
                        let parts = self.attach_parts(&classes, |c| anchors.get(c))?;
                        if !parts.is_empty() {
                            rows.push((g, parts));
                        }
                    }
                    self.group_attach(out, "pos mark ", rows);
                }
            }
            PositionSubtables::MarkToLig(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let classes = self.mark_classes(out, i, st.mark_coverage(), st.mark_array(), st.mark_class_count(), &what)?;
                    let ligs = self.coverage(st.ligature_coverage(), &what)?;
                    let array = st.ligature_array().map_err(|e| read_err(&what, e))?;
                    for (g, attach) in ligs.into_iter().zip(array.ligature_attaches().iter()) {
                        let attach = attach.map_err(|e| read_err(&what, e))?;
                        let data = attach.offset_data();
                        let mut comps = Vec::new();
                        for rec in attach.component_records().iter() {
                            let rec = rec.map_err(|e| read_err(&what, e))?;
                            let anchors = rec.ligature_anchors(data);
                            let parts = self.attach_parts(&classes, |c| anchors.get(c))?;
                            comps.push(if parts.is_empty() { "<anchor NULL>".to_string() } else { parts.join(" ") });
                        }
                        if comps.is_empty() {
                            continue;
                        }
                        let pieces =
                            vec![Piece::Text("pos ligature ".into()), Piece::Glyph(g), Piece::Text(format!(" {};", comps.join(" ligComponent ")))];
                        out.body.push(self.held(Line::new(1, pieces))?);
                    }
                }
            }
            PositionSubtables::Contextual(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let rules = self.sequence_rules(&st, &what)?;
                    self.ctx_lines("pos", rules, out)?;
                }
            }
            PositionSubtables::ChainContextual(s) => {
                for (i, st) in s.iter().enumerate() {
                    self.next_subtable(out, i)?;
                    let st = st.map_err(|e| read_err(&what, e))?;
                    let rules = self.chain_rules(&st, &what)?;
                    self.ctx_lines("pos", rules, out)?;
                }
            }
            PositionSubtables::EmptyExtension => {
                let mut line = self.note(&format!("lookup {} is an extension lookup without subtables", out.name));
                line.indent = 1;
                out.body.push(line);
            }
        }
        Ok(())
    }

    fn pair_line(&mut self, a: Piece, b: Piece, v1: &ValueRecord, v2: &ValueRecord) -> Line {
        let mut pieces = vec![Piece::Text("pos ".into()), a];
        if v2.format().is_empty() {
            let v = self.value(v1, true);
            pieces.extend([Piece::Text(" ".into()), b, Piece::Text(format!(" {v};"))]);
        } else {
            let first = if v1.format().is_empty() { "<NULL>".to_string() } else { self.value(v1, false) };
            let second = self.value(v2, false);
            pieces.extend([Piece::Text(format!(" {first} ")), b, Piece::Text(format!(" {second};"))]);
        }
        Line::new(1, pieces)
    }

    /// A value record: a bare number when it holds only an x advance and `short` allows it. A
    /// metric with a variation index is written as a variable value.
    fn value(&mut self, vr: &ValueRecord, short: bool) -> String {
        let (xp, yp, xa, ya) = (vr.x_placement(), vr.y_placement(), vr.x_advance(), vr.y_advance());
        let devices = [vr.x_placement_device(), vr.y_placement_device(), vr.x_advance_device(), vr.y_advance_device()];
        let mut numbers: Vec<String> = Vec::with_capacity(4);
        let mut devs: Vec<Option<String>> = Vec::with_capacity(4);
        let mut variable = false;
        for (n, d) in [xp, yp, xa, ya].into_iter().zip(devices) {
            let (number, dev) = self.metric(n.unwrap_or(0), d);
            variable |= number.starts_with('(');
            numbers.push(number);
            devs.push(dev);
        }
        let has_device = devs.iter().any(Option::is_some);
        if short && !has_device && !variable && xp.is_none() && yp.is_none() && ya.is_none() {
            return xa.unwrap_or(0).to_string();
        }
        let nums = numbers.join(" ");
        if !has_device {
            return format!("<{nums}>");
        }
        let devs: Vec<String> = devs.into_iter().map(|d| d.unwrap_or_else(|| "<device NULL>".into())).collect();
        format!("<{nums} {}>", devs.join(" "))
    }

    /// One metric and its device: the number as feature code (a variable value when `device` is a
    /// variation index the masters can resolve) and the device table's code when it is a static one.
    fn metric(&mut self, base: i16, device: Option<Result<DeviceOrVariationIndex, ReadError>>) -> (String, Option<String>) {
        if let Some(Ok(DeviceOrVariationIndex::VariationIndex(v))) = &device
            && let Some(text) = self.variable_number(base, v.delta_set_outer_index(), v.delta_set_inner_index())
        {
            return (text, None);
        }
        let has = device.is_some();
        let text = self.device(device);
        (base.to_string(), has.then_some(text))
    }

    /// A number that varies with the axes, `(default wght=1n:value …)`, from the variation index
    /// `outer`, `inner` of the `GDEF` store, with the value at every master and at every other place
    /// where one of its regions peaks; the plain number when none differs. `None` when the font has no store or masters to write it with.
    fn variable_number(&mut self, base: i16, outer: u16, inner: u16) -> Option<String> {
        if self.masters.is_empty() {
            return None;
        }
        self.budget.charge(self.masters.len()).ok()?;
        let store = self.store.as_ref()?;
        let index = DeltaSetIndex { outer, inner };
        let mut out = format!("({base}");
        let mut varies = false;
        for (location, coords) in &self.masters {
            let Some(delta) = self.deltas.delta(store, index, coords).map(f64::round) else {
                self.budget.exceeded |= self.deltas.cut;
                return None;
            };
            varies |= delta != 0.0;
            out.push_str(&format!(" {location}:{}", i64::from(base) + delta as i64));
        }
        self.budget.charge(crate::peaks::work(store, index)).ok()?;
        for coords in crate::peaks::between(store, index, self.masters.iter().map(|(_, c)| c.as_slice())) {
            let Some(delta) = self.deltas.delta(store, index, &coords).map(f64::round) else {
                self.budget.exceeded |= self.deltas.cut;
                return None;
            };
            varies = true;
            let location: Vec<String> = self
                .axis_tags
                .iter()
                .zip(&coords)
                .filter(|(_, c)| c.to_bits() != 0)
                .map(|(tag, c)| format!("{tag}={}n", f64::from(c.to_bits()) / 16384.0))
                .collect();
            out.push_str(&format!(" {}:{}", location.join(","), i64::from(base) + delta as i64));
        }
        out.push(')');
        self.budget.hold(out.len()).ok()?;
        Some(if varies { out } else { base.to_string() })
    }

    fn device(&mut self, d: Option<Result<DeviceOrVariationIndex, ReadError>>) -> String {
        match d {
            None => "<device NULL>".into(),
            Some(Err(e)) => {
                self.unsupported.push(format!("an unreadable device table ({e})"));
                "<device NULL>".into()
            }
            Some(Ok(DeviceOrVariationIndex::VariationIndex(_))) => {
                self.unsupported.push("a variation index (a value that changes with the axes); the default value is written".into());
                "<device NULL>".into()
            }
            Some(Ok(DeviceOrVariationIndex::Device(dev))) => {
                let start = dev.start_size();
                // Any number of values may share one device table.
                if self.budget.charge(usize::from(dev.end_size().saturating_sub(start))).is_err() {
                    return "<device NULL>".into();
                }
                let deltas: Vec<String> =
                    (start..=dev.end_size()).zip(dev.iter()).filter(|(_, d)| *d != 0).map(|(size, d)| format!("{size} {d}")).collect();
                let text = if deltas.is_empty() { "<device NULL>".into() } else { format!("<device {}>", deltas.join(", ")) };
                if self.budget.hold(text.len()).is_err() { "<device NULL>".into() } else { text }
            }
        }
    }

    /// An anchor as feature code. Each may become a statement of its own, so there has to be room
    /// for one; a refusal shows at the next charge.
    fn anchor(&mut self, a: Option<Result<AnchorTable, ReadError>>) -> String {
        if a.is_some() && self.budget.hold(STATEMENT).is_err() {
            return "<anchor NULL>".into();
        }
        match a {
            None => "<anchor NULL>".into(),
            Some(Err(e)) => {
                self.unsupported.push(format!("an unreadable anchor ({e})"));
                "<anchor NULL>".into()
            }
            Some(Ok(AnchorTable::Format1(f))) => format!("<anchor {} {}>", f.x_coordinate(), f.y_coordinate()),
            Some(Ok(AnchorTable::Format2(f))) => format!("<anchor {} {} contourpoint {}>", f.x_coordinate(), f.y_coordinate(), f.anchor_point()),
            Some(Ok(AnchorTable::Format3(f))) => {
                let (x, y) = (f.x_coordinate(), f.y_coordinate());
                let (dx, dy) = (f.x_device(), f.y_device());
                let ((x, dx), (y, dy)) = (self.metric(x, dx), self.metric(y, dy));
                if dx.is_none() && dy.is_none() {
                    format!("<anchor {x} {y}>")
                } else {
                    let null = || "<device NULL>".to_string();
                    format!("<anchor {x} {y} {} {}>", dx.unwrap_or_else(null), dy.unwrap_or_else(null))
                }
            }
        }
    }

    /// Writes the `markClass` statements of one subtable and returns the class names by class. A mark
    /// of a class past the subtable's `count` attaches to nothing, so it is left out. A class without
    /// marks has no name: feature code cannot declare one, and nothing attaches to its anchors.
    fn mark_classes(
        &mut self,
        out: &mut LookupOut,
        subtable: usize,
        cov: Result<CoverageTable, ReadError>,
        array: Result<MarkArray, ReadError>,
        count: u16,
        what: &str,
    ) -> R<Vec<Option<String>>> {
        let marks = self.coverage(cov, what)?;
        let array = array.map_err(|e| read_err(what, e))?;
        let data = array.offset_data();
        // (class, anchor) → glyphs, in first-seen order.
        let mut groups: Vec<((u16, String), Vec<u16>)> = Vec::new();
        let mut index: HashMap<(u16, String), usize> = HashMap::new();
        let mut max_class = 0u16;
        let mut left_out = false;
        for (g, rec) in marks.into_iter().zip(array.mark_records().iter()) {
            self.budget.charge(1)?;
            let class = rec.mark_class();
            if class >= count {
                left_out = true;
                continue;
            }
            max_class = max_class.max(class);
            let key = (class, self.anchor(Some(rec.mark_anchor(data))));
            match index.get(&key).and_then(|&i| groups.get_mut(i)) {
                Some((_, glyphs)) => glyphs.push(g),
                None => {
                    index.insert(key.clone(), groups.len());
                    groups.push((key, vec![g]));
                }
            }
        }
        self.budget.charge(usize::from(max_class).saturating_add(1))?;
        if left_out {
            let mut line = self.note(&format!("the marks of lookup {} in classes past the {count} its subtable {subtable} has", out.name));
            line.indent = 1;
            out.body.push(line);
        }
        let mut names: Vec<Option<String>> = vec![None; usize::from(count.min(max_class.saturating_add(1)))];
        for ((class, anchor), glyphs) in groups {
            let Some(slot) = names.get_mut(usize::from(class)) else { continue };
            let name = slot.get_or_insert_with(|| format!("@MC_{}_{subtable}_{class}", out.name)).clone();
            self.mark_class_names.insert(name.trim_start_matches('@').to_string());
            let set = self.set_piece(glyphs, true);
            out.pre.push(Line::new(0, vec![Piece::Text("markClass ".into()), set, Piece::Text(format!(" {anchor} {name};"))]));
        }
        Ok(names)
    }

    /// `<anchor …> mark @class` for each class with marks and an anchor.
    fn attach_parts<'b>(
        &mut self,
        classes: &[Option<String>],
        anchor_of: impl Fn(usize) -> Option<Result<AnchorTable<'b>, ReadError>>,
    ) -> R<Vec<String>> {
        let mut parts = Vec::new();
        for (c, name) in classes.iter().enumerate() {
            self.budget.charge(1)?;
            if let Some(name) = name
                && let Some(a) = anchor_of(c)
            {
                let a = self.anchor(Some(a));
                parts.push(format!("{a} mark {name}"));
            }
        }
        Ok(parts)
    }

    /// One rule per distinct anchor list, with every glyph that has it.
    fn group_attach(&mut self, out: &mut LookupOut, keyword: &str, rows: Vec<(u16, Vec<String>)>) {
        let mut groups: Vec<(Vec<String>, Vec<u16>)> = Vec::new();
        let mut index: HashMap<Vec<String>, usize> = HashMap::new();
        for (g, parts) in rows {
            match index.get(&parts).and_then(|&i| groups.get_mut(i)) {
                Some((_, glyphs)) => glyphs.push(g),
                None => {
                    index.insert(parts.clone(), groups.len());
                    groups.push((parts, vec![g]));
                }
            }
        }
        for (parts, glyphs) in groups {
            let set = self.set_piece(glyphs, false);
            out.body.push(Line::new(1, vec![Piece::Text(keyword.into()), set, Piece::Text(format!(" {};", parts.join(" ")))]));
        }
    }

    // ── contextual rules ─────────────────────────────────────────────────────────────────────

    fn records(&mut self, recs: &[SequenceLookupRecord]) -> R<Vec<(u16, u16)>> {
        self.budget.charge(recs.len())?;
        Ok(recs.iter().map(|r| (r.sequence_index(), r.lookup_list_index())).collect())
    }

    fn sequence_rules(&mut self, st: &SequenceContext<'a>, what: &str) -> R<Vec<CtxRule>> {
        let mut rules = Vec::new();
        match st {
            SequenceContext::Format1(f) => {
                let cov = self.coverage(f.coverage(), what)?;
                for (g, set) in cov.into_iter().zip(f.seq_rule_sets().iter()) {
                    let Some(set) = set else { continue };
                    for rule in set.map_err(|e| read_err(what, e))?.seq_rules().iter() {
                        let rule = rule.map_err(|e| read_err(what, e))?;
                        let mut input = vec![vec![g]];
                        input.extend(rule.input_sequence().iter().map(|x| vec![x.get().to_u16()]));
                        self.budget.charge(input.len())?;
                        let records = self.records(rule.seq_lookup_records())?;
                        rules.push(self.held_rule(CtxRule { back: Vec::new(), input, look: Vec::new(), records })?);
                    }
                }
            }
            SequenceContext::Format2(f) => {
                let cov = self.coverage(f.coverage(), what)?;
                let cd = self.classes(f.class_def(), what)?;
                let mut firsts = cd.split(&cov, self.count);
                self.budget.charge(f.class_seq_rule_sets().len())?;
                for (c, set) in f.class_seq_rule_sets().iter().enumerate() {
                    let Some(set) = set else { continue };
                    let first = u16::try_from(c).ok().and_then(|c| firsts.remove(&c)).unwrap_or_default();
                    for rule in set.map_err(|e| read_err(what, e))?.class_seq_rules().iter() {
                        let rule = rule.map_err(|e| read_err(what, e))?;
                        self.budget.charge(first.len().max(1))?;
                        let mut input = vec![first.clone()];
                        for k in rule.input_sequence() {
                            self.budget.charge(cd.work(k.get()))?;
                            input.push(cd.glyphs(k.get()));
                        }
                        let records = self.records(rule.seq_lookup_records())?;
                        rules.push(self.held_rule(CtxRule { back: Vec::new(), input, look: Vec::new(), records })?);
                    }
                }
            }
            SequenceContext::Format3(f) => {
                let mut input = Vec::new();
                for c in f.coverages().iter() {
                    input.push(self.coverage(c, what)?);
                }
                let records = self.records(f.seq_lookup_records())?;
                rules.push(self.held_rule(CtxRule { back: Vec::new(), input, look: Vec::new(), records })?);
            }
        }
        Ok(rules)
    }

    fn chain_rules(&mut self, st: &ChainedSequenceContext<'a>, what: &str) -> R<Vec<CtxRule>> {
        let mut rules = Vec::new();
        let singles = |ids: &[BigEndian<GlyphId16>]| ids.iter().map(|x| vec![x.get().to_u16()]).collect::<Vec<_>>();
        match st {
            ChainedSequenceContext::Format1(f) => {
                let cov = self.coverage(f.coverage(), what)?;
                for (g, set) in cov.into_iter().zip(f.chained_seq_rule_sets().iter()) {
                    let Some(set) = set else { continue };
                    for rule in set.map_err(|e| read_err(what, e))?.chained_seq_rules().iter() {
                        let rule = rule.map_err(|e| read_err(what, e))?;
                        let mut back = singles(rule.backtrack_sequence());
                        back.reverse();
                        let mut input = vec![vec![g]];
                        input.extend(singles(rule.input_sequence()));
                        let look = singles(rule.lookahead_sequence());
                        self.budget.charge(back.len() + input.len() + look.len())?;
                        let records = self.records(rule.seq_lookup_records())?;
                        rules.push(self.held_rule(CtxRule { back, input, look, records })?);
                    }
                }
            }
            ChainedSequenceContext::Format2(f) => {
                let cov = self.coverage(f.coverage(), what)?;
                let bcd = self.classes(f.backtrack_class_def(), what)?;
                let icd = self.classes(f.input_class_def(), what)?;
                let lcd = self.classes(f.lookahead_class_def(), what)?;
                let mut firsts = icd.split(&cov, self.count);
                self.budget.charge(f.chained_class_seq_rule_sets().len())?;
                for (c, set) in f.chained_class_seq_rule_sets().iter().enumerate() {
                    let Some(set) = set else { continue };
                    let first = u16::try_from(c).ok().and_then(|c| firsts.remove(&c)).unwrap_or_default();
                    for rule in set.map_err(|e| read_err(what, e))?.chained_class_seq_rules().iter() {
                        let rule = rule.map_err(|e| read_err(what, e))?;
                        let work = |classes: &Classes, sequence: &[BigEndian<u16>]| {
                            sequence.iter().map(|k| classes.work(k.get())).fold(0, usize::saturating_add)
                        };
                        let units = [work(&bcd, rule.backtrack_sequence()), work(&icd, rule.input_sequence()), work(&lcd, rule.lookahead_sequence())];
                        self.budget.charge(units.into_iter().fold(first.len().max(1), usize::saturating_add))?;
                        let mut back: Vec<Vec<u16>> = rule.backtrack_sequence().iter().map(|k| bcd.glyphs(k.get())).collect();
                        back.reverse();
                        let mut input = vec![first.clone()];
                        input.extend(rule.input_sequence().iter().map(|k| icd.glyphs(k.get())));
                        let look = rule.lookahead_sequence().iter().map(|k| lcd.glyphs(k.get())).collect();
                        let records = self.records(rule.seq_lookup_records())?;
                        rules.push(self.held_rule(CtxRule { back, input, look, records })?);
                    }
                }
            }
            ChainedSequenceContext::Format3(f) => {
                let mut back = Vec::new();
                for c in f.backtrack_coverages().iter() {
                    back.push(self.coverage(c, what)?);
                }
                back.reverse();
                let mut input = Vec::new();
                for c in f.input_coverages().iter() {
                    input.push(self.coverage(c, what)?);
                }
                let mut look = Vec::new();
                for c in f.lookahead_coverages().iter() {
                    look.push(self.coverage(c, what)?);
                }
                let records = self.records(f.seq_lookup_records())?;
                rules.push(self.held_rule(CtxRule { back, input, look, records })?);
            }
        }
        Ok(rules)
    }

    /// Writes contextual rules; a rule that can never match (an empty glyph set) is left out.
    fn ctx_lines(&mut self, kw: &str, rules: Vec<CtxRule>, out: &mut LookupOut) -> R<()> {
        let count = self.lookup_names.get(&out.table).map_or(0, Vec::len);
        for rule in rules {
            if rule.input.is_empty() || rule.back.iter().chain(&rule.input).chain(&rule.look).any(Vec::is_empty) {
                continue;
            }
            let mut calls: BTreeMap<u16, Vec<u16>> = BTreeMap::new();
            for (pos, li) in &rule.records {
                if usize::from(*pos) >= rule.input.len() || usize::from(*li) >= count {
                    let mut line = self.note(&format!("a rule of lookup {} calls lookup {li} at position {pos}, which does not exist", out.name));
                    line.indent = 1;
                    out.body.push(self.held(line)?);
                    continue;
                }
                calls.entry(*pos).or_default().push(*li);
            }
            // A rule left with no call (its records named nothing that exists) does what `ignore` says.
            let ignore = calls.is_empty();
            let mut line = Line::new(1, vec![Piece::Text(if ignore { format!("ignore {kw}") } else { kw.to_string() })]);
            for set in rule.back {
                line.pieces.push(Piece::Text(" ".into()));
                let piece = self.set_piece(set, false);
                line.pieces.push(piece);
            }
            for (pos, set) in rule.input.into_iter().enumerate() {
                line.pieces.push(Piece::Text(" ".into()));
                let piece = self.set_piece(set, false);
                line.pieces.push(piece);
                line.pieces.push(Piece::Text("'".into()));
                if let Some(lis) = u16::try_from(pos).ok().and_then(|p| calls.get(&p)) {
                    for li in lis {
                        line.pieces.push(Piece::Text(format!(" lookup {}", self.lookup_name(out.table, *li))));
                        line.refs.push(*li);
                    }
                }
            }
            for set in rule.look {
                line.pieces.push(Piece::Text(" ".into()));
                let piece = self.set_piece(set, false);
                line.pieces.push(piece);
            }
            line.pieces.push(Piece::Text(";".into()));
            out.body.push(self.held(line)?);
        }
        Ok(())
    }

    // ── GDEF, BASE, feature parameters ───────────────────────────────────────────────────────

    fn gdef_block(&mut self, g: &Gdef<'a>) -> R<Vec<Line>> {
        let mut lines = vec![Line::text(0, "table GDEF {".into())];
        if let Some(cd) = g.glyph_class_def() {
            let classes = self.classes(cd, "GDEF glyph classes")?;
            let mut pieces = vec![Piece::Text("GlyphClassDef ".into())];
            for class in 1..=4u16 {
                if class > 1 {
                    pieces.push(Piece::Text(", ".into()));
                }
                let mut glyphs = classes.glyphs(class);
                glyphs.retain(|g| !self.leaving_glyphs.contains(g));
                if !glyphs.is_empty() {
                    pieces.push(self.set_piece(glyphs, true));
                }
            }
            pieces.push(Piece::Text(";".into()));
            lines.push(Line::new(1, pieces));
        }
        if let Some(list) = g.attach_list() {
            let list = list.map_err(|e| read_err("GDEF attachment list", e))?;
            let cov = self.coverage(list.coverage(), "GDEF attachment list")?;
            for (glyph, point) in cov.into_iter().zip(list.attach_points().iter()) {
                let point = point.map_err(|e| read_err("GDEF attachment list", e))?;
                let ids = point.point_indices();
                self.budget.charge(ids.len())?;
                if ids.is_empty() || self.leaving_glyphs.contains(&glyph) {
                    continue;
                }
                let nums: Vec<String> = ids.iter().map(|i| i.get().to_string()).collect();
                let pieces = vec![Piece::Text("Attach ".into()), Piece::Glyph(glyph), Piece::Text(format!(" {};", nums.join(" ")))];
                lines.push(self.held(Line::new(1, pieces))?);
            }
        }
        if let Some(list) = g.lig_caret_list() {
            let list = list.map_err(|e| read_err("GDEF ligature caret list", e))?;
            let cov = self.coverage(list.coverage(), "GDEF ligature caret list")?;
            for (glyph, lig) in cov.into_iter().zip(list.lig_glyphs().iter()) {
                let lig = lig.map_err(|e| read_err("GDEF ligature caret list", e))?;
                if self.leaving_glyphs.contains(&glyph) {
                    continue;
                }
                let mut by_pos = Vec::new();
                let mut by_index = Vec::new();
                for caret in lig.caret_values().iter() {
                    self.budget.charge(1)?;
                    match caret.map_err(|e| read_err("GDEF caret", e))? {
                        CaretValue::Format1(c) => by_pos.push(c.coordinate().to_string()),
                        CaretValue::Format2(c) => by_index.push(c.caret_value_point_index().to_string()),
                        CaretValue::Format3(c) => {
                            let coordinate = c.coordinate();
                            let variable = match c.device() {
                                Ok(DeviceOrVariationIndex::VariationIndex(v)) => {
                                    self.variable_number(coordinate, v.delta_set_outer_index(), v.delta_set_inner_index())
                                }
                                _ => None,
                            };
                            match variable {
                                Some(text) => by_pos.push(text),
                                None => {
                                    self.unsupported.push("a ligature caret's device table".into());
                                    by_pos.push(coordinate.to_string());
                                }
                            }
                        }
                    }
                }
                if !by_pos.is_empty() {
                    let pieces = vec![Piece::Text("LigatureCaretByPos ".into()), Piece::Glyph(glyph), Piece::Text(format!(" {};", by_pos.join(" ")))];
                    lines.push(self.held(Line::new(1, pieces))?);
                }
                if !by_index.is_empty() {
                    let pieces =
                        vec![Piece::Text("LigatureCaretByIndex ".into()), Piece::Glyph(glyph), Piece::Text(format!(" {};", by_index.join(" ")))];
                    lines.push(self.held(Line::new(1, pieces))?);
                }
            }
        }
        lines.push(Line::text(0, "} GDEF;".into()));
        Ok(lines)
    }

    fn base_block(&mut self, base: &Base<'a>) -> R<Vec<Line>> {
        let mut lines = vec![Line::text(0, "table BASE {".into())];
        for (prefix, axis) in [("HorizAxis", base.horiz_axis()), ("VertAxis", base.vert_axis())] {
            let Some(axis) = axis else { continue };
            let axis = axis.map_err(|e| read_err("BASE axis", e))?;
            let Some(Ok(tags)) = axis.base_tag_list() else {
                let mut line = self.note(&format!("the BASE {prefix} script list without a baseline tag list"));
                line.indent = 1;
                lines.push(line);
                continue;
            };
            let tags: Vec<T4> = tags.baseline_tags().iter().map(|t| t.get().into_bytes()).collect();
            self.budget.charge(tags.len())?;
            let tag_text: Vec<String> = tags.iter().map(|t| fea_tag(*t)).collect();
            lines.push(Line::text(1, format!("{prefix}.BaseTagList {};", tag_text.join(" "))));
            let scripts = axis.base_script_list().map_err(|e| read_err("BASE script list", e))?;
            let data = scripts.offset_data();
            let mut records = Vec::new();
            let mut minmax = Vec::new();
            for rec in scripts.base_script_records() {
                // Each record is written with a value for every tag.
                self.budget.charge(tags.len().saturating_add(1))?;
                let script = rec.base_script_tag().into_bytes();
                let bs = rec.base_script(data).map_err(|e| read_err("BASE script", e))?;
                match bs.base_values() {
                    Some(Ok(values)) => {
                        let default = tags.get(usize::from(values.default_baseline_index())).copied().unwrap_or(*b"romn");
                        let mut coords = Vec::new();
                        for c in values.base_coords().iter() {
                            self.budget.charge(1)?;
                            coords.push(c.map(|c| c.coordinate()).unwrap_or(0).to_string());
                        }
                        coords.resize(tags.len(), "0".into());
                        let record = format!("{} {} {}", fea_tag(script), fea_tag(default), coords.join(" "));
                        // Once here and once in the statement.
                        self.budget.hold(record.len().saturating_add(ALLOCATION).saturating_mul(2))?;
                        records.push(record);
                    }
                    _ => self.unsupported.push(format!("BASE script '{}' without baseline values", fea_tag(script))),
                }
                if let Some(Ok(mm)) = bs.default_min_max()
                    && let Some(line) = self.min_max(prefix, script, DFLT_LANG, &mm)
                {
                    minmax.push(line);
                }
                for lang in bs.base_lang_sys_records() {
                    self.budget.charge(1)?;
                    if let Ok(mm) = lang.min_max(bs.offset_data())
                        && let Some(line) = self.min_max(prefix, script, lang.base_lang_sys_tag().into_bytes(), &mm)
                    {
                        minmax.push(line);
                    }
                }
            }
            if !records.is_empty() {
                lines.push(Line::text(1, format!("{prefix}.BaseScriptList {};", records.join(", "))));
            }
            lines.extend(minmax);
        }
        lines.push(Line::text(0, "} BASE;".into()));
        Ok(lines)
    }

    fn min_max(&mut self, prefix: &str, script: T4, lang: T4, mm: &MinMax) -> Option<Line> {
        if mm.feat_min_max_count() > 0 {
            self.unsupported.push(format!("BASE feature extents of '{}'", fea_tag(script)));
        }
        match (mm.min_coord(), mm.max_coord()) {
            (Some(Ok(min)), Some(Ok(max))) => {
                Some(Line::text(1, format!("{prefix}.MinMax {} {} {}, {};", fea_tag(script), fea_tag(lang), min.coordinate(), max.coordinate())))
            }
            _ => None,
        }
    }

    fn feature_params(&mut self, tag: T4, p: &FeatureParams) -> Vec<Line> {
        match p {
            FeatureParams::Size(s) if &tag == b"size" => {
                let pt = |v: u16| format!("{:.1}", f64::from(v) / 10.0);
                let mut line = format!("parameters {} {}", pt(s.design_size()), s.identifier());
                if s.range_start() != 0 || s.range_end() != 0 {
                    line.push_str(&format!(" {} {}", pt(s.range_start()), pt(s.range_end())));
                }
                line.push(';');
                let mut lines = vec![Line::text(0, line)];
                if s.name_entry() != 0 {
                    lines.push(self.note("the size feature's menu name"));
                }
                lines
            }
            _ => vec![self.note(&format!("the parameters of feature '{}' (names it shows in menus)", fea_tag(tag)))],
        }
    }

    // ── rendering ────────────────────────────────────────────────────────────────────────────

    fn glyph_text(&mut self, g: u16) -> String {
        #[cfg(test)]
        tests::NAMES_WRITTEN.with(|n| n.set(n.get() + 1));
        match self.names.get(usize::from(g)) {
            Some(n) => n.clone(),
            None => {
                self.unsupported.push(format!("glyph {g}, beyond the font's glyph count"));
                format!("glyph{g:05}")
            }
        }
    }

    /// How many bytes [`Writer::render`] writes for `chunks` and the classes `class_names`, by set.
    /// `uses` says how often each set is used.
    fn text_len(&self, chunks: &[Vec<Line>], uses: &[usize], class_names: &HashMap<usize, String>) -> usize {
        fn sum(lens: impl Iterator<Item = usize>) -> usize {
            lens.fold(0, usize::saturating_add)
        }
        // The names of each set with a space between two.
        let members: Vec<usize> = self
            .sets
            .iter()
            .zip(uses)
            .map(|(glyphs, uses)| {
                if *uses == 0 {
                    return 0;
                }
                let names = glyphs.iter().map(|g| self.names.get(usize::from(*g)).map_or(UNNAMED_LEN, String::len));
                sum(names.map(|n| n.saturating_add(1))).saturating_sub(1)
            })
            .collect();
        let set_len = |id: &usize| members.get(*id).copied().unwrap_or(0);
        let piece_len = |piece: &Piece| match piece {
            Piece::Text(s) => s.len(),
            Piece::Glyph(g) => self.names.get(usize::from(*g)).map_or(UNNAMED_LEN, String::len),
            Piece::Set(id, class) => match class_names.get(id) {
                Some(name) => name.len().saturating_add(1),
                None if !*class && self.sets.get(*id).is_some_and(|s| s.len() == 1) => set_len(id),
                None => set_len(id).saturating_add(2),
            },
        };
        let lines = chunks.iter().flatten().map(|line| {
            let indent = INDENT.len().saturating_mul(line.indent.min(MAX_NESTING));
            sum(line.pieces.iter().map(piece_len)).saturating_add(indent).saturating_add(1)
        });
        let classes = class_names.iter().map(|(id, name)| set_len(id).saturating_add(name.len()));
        sum(lines.chain(classes))
    }

    /// Turns each chunk of lines into text. With `named`, glyph sets of two or more glyphs used
    /// more than once become named classes, listed in [`Rendered::classes`]. Fails when the
    /// classes and texts together would hold more than `max_text` bytes.
    pub fn render(mut self, chunks: &[Vec<Line>], named: bool, max_text: usize) -> R<Rendered> {
        let mut uses = vec![0usize; self.sets.len()];
        for line in chunks.iter().flatten() {
            for piece in &line.pieces {
                if let Piece::Set(id, _) = piece
                    && let Some(u) = uses.get_mut(*id)
                {
                    *u += 1;
                }
            }
        }
        let mut taken = Taken::new(self.mark_class_names.clone());
        let mut class_names: HashMap<usize, String> = HashMap::new();
        if named {
            for (id, glyphs) in self.sets.iter().enumerate() {
                if glyphs.len() < 2 || uses.get(id).copied().unwrap_or(0) < 2 {
                    continue;
                }
                let name = class_name(glyphs, self.raw, &mut taken);
                class_names.insert(id, name);
            }
        }
        // Counted before any of it is written: one rule may name millions of glyphs.
        if self.text_len(chunks, &uses, &class_names) > max_text {
            return Err(FeaError::TooLong(max_text));
        }
        let mut used_glyphs: BTreeSet<u16> = BTreeSet::new();
        let push_line = |w: &mut Self, line: &Line, text: &mut String, used: &mut BTreeSet<u16>| {
            for _ in 0..line.indent.min(MAX_NESTING) {
                text.push_str(INDENT);
            }
            for piece in &line.pieces {
                match piece {
                    Piece::Text(s) => text.push_str(s),
                    Piece::Glyph(g) => {
                        used.insert(*g);
                        let n = w.glyph_text(*g);
                        text.push_str(&n);
                    }
                    Piece::Set(id, class) => {
                        if let Some(name) = class_names.get(id) {
                            text.push('@');
                            text.push_str(name);
                        } else {
                            let glyphs = w.sets.get(*id).cloned().unwrap_or_default();
                            used.extend(glyphs.iter().copied());
                            if glyphs.len() == 1 && !*class {
                                let n = glyphs.first().map(|g| w.glyph_text(*g)).unwrap_or_default();
                                text.push_str(&n);
                            } else {
                                text.push('[');
                                for (k, g) in glyphs.iter().enumerate() {
                                    if k > 0 {
                                        text.push(' ');
                                    }
                                    let n = w.glyph_text(*g);
                                    text.push_str(&n);
                                }
                                text.push(']');
                            }
                        }
                    }
                }
            }
            text.push('\n');
        };
        let mut sorted: Vec<(&usize, &String)> = class_names.iter().collect();
        sorted.sort_by_key(|(id, _)| **id);
        let mut classes = Vec::new();
        for (id, name) in sorted {
            let glyphs = self.sets.get(*id).cloned().unwrap_or_default();
            used_glyphs.extend(glyphs.iter().copied());
            let members: Vec<String> = glyphs.iter().map(|g| self.glyph_text(*g)).collect();
            let members = members.join(" ");
            classes.push((name.clone(), members));
        }
        let mut texts = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            let mut text = String::new();
            for line in chunk {
                push_line(&mut self, line, &mut text, &mut used_glyphs);
            }
            texts.push(text);
        }
        let mut bad_names = Vec::new();
        let beyond: Vec<u16> = used_glyphs.iter().copied().filter(|g| usize::from(*g) >= self.count).collect();
        for g in used_glyphs {
            if let Some(raw) = self.raw.get(usize::from(g))
                && !fea_glyph_name(raw).1
            {
                bad_names.push(raw.clone());
            }
        }
        Ok(Rendered { classes, texts, unsupported: self.unsupported.list, bad_names, beyond })
    }
}

/// Depth-first: the lookups `li` calls come before it. A call back into a lookup being written
/// (a cycle), or nesting past the limit, leaves the order as it is; the rule is commented out
/// when it is written.
fn visit(li: u16, outs: &HashMap<u16, LookupOut>, state: &mut HashMap<u16, bool>, order: &mut Vec<u16>, depth: usize) {
    if state.contains_key(&li) {
        return;
    }
    state.insert(li, false);
    if depth < MAX_NESTING
        && let Some(out) = outs.get(&li)
    {
        for r in &out.refs {
            if *r != li {
                visit(*r, outs, state, order, depth + 1);
            }
        }
    }
    state.insert(li, true);
    if outs.contains_key(&li) {
        order.push(li);
    }
}

fn has_feature_variations<'a>(font: &impl TableProvider<'a>, table: T4) -> bool {
    if table == GSUB {
        font.gsub().ok().and_then(|t| t.feature_variations()).is_some()
    } else {
        font.gpos().ok().and_then(|t| t.feature_variations()).is_some()
    }
}

fn lookup_count<'a>(font: &impl TableProvider<'a>, table: T4) -> R<usize> {
    let n = if table == GSUB {
        font.gsub().and_then(|t| t.lookup_list()).map(|l| l.lookup_count())
    } else {
        font.gpos().and_then(|t| t.lookup_list()).map(|l| l.lookup_count())
    };
    n.map(usize::from).map_err(|e| read_err(&format!("{} lookup list", fea_tag(table)), e))
}

/// The script and feature lists of `GSUB` or `GPOS`; `None` when the font lacks the table.
fn layout_lists<'a>(font: &impl TableProvider<'a>, table: T4) -> R<Option<(ScriptList<'a>, FeatureList<'a>)>> {
    let name = fea_tag(table);
    if font.data_for_tag(Tag::new(&table)).is_none() {
        return Ok(None);
    }
    let lists = if table == GSUB {
        let t = font.gsub().map_err(|e| read_err(&name, e))?;
        (t.script_list(), t.feature_list())
    } else {
        let t = font.gpos().map_err(|e| read_err(&name, e))?;
        (t.script_list(), t.feature_list())
    };
    let scripts = lists.0.map_err(|e| read_err(&format!("{name} script list"), e))?;
    let features = lists.1.map_err(|e| read_err(&format!("{name} feature list"), e))?;
    Ok(Some((scripts, features)))
}

/// A language system: script, language, required feature, other feature indices.
type LanguageSystem = (T4, T4, Option<u16>, Vec<u16>);

/// Every language system, per script in stored order, the default one (as `dflt`) first.
fn language_systems(scripts: &ScriptList, budget: &mut Budget) -> R<Vec<LanguageSystem>> {
    let data = scripts.offset_data();
    let mut out = Vec::new();
    for record in scripts.script_records() {
        budget.charge(1)?;
        let script_tag = record.script_tag().into_bytes();
        let script = record.script(data).map_err(|e| read_err(&format!("script '{}'", fea_tag(script_tag)), e))?;
        let mut push = |language: T4, sys: LangSys, budget: &mut Budget| -> R<()> {
            let indices = sys.feature_indices();
            budget.charge(indices.len().saturating_add(1))?;
            let required = Some(sys.required_feature_index()).filter(|i| *i != 0xFFFF);
            out.push((script_tag, language, required, indices.iter().map(|i| i.get()).collect()));
            Ok(())
        };
        if let Some(sys) = script.default_lang_sys() {
            let sys = sys.map_err(|e| read_err(&format!("default language system of '{}'", fea_tag(script_tag)), e))?;
            push(DFLT_LANG, sys, budget)?;
        }
        let sdata = script.offset_data();
        for lang in script.lang_sys_records() {
            budget.charge(1)?;
            let language = lang.lang_sys_tag().into_bytes();
            let sys =
                lang.lang_sys(sdata).map_err(|e| read_err(&format!("language system '{}' of '{}'", fea_tag(language), fea_tag(script_tag)), e))?;
            push(language, sys, budget)?;
        }
    }
    Ok(out)
}

/// The tag and lookup indices of feature `index`.
fn feature_at(features: &FeatureList, index: u16, budget: &mut Budget) -> R<(T4, Vec<u16>)> {
    let record = features
        .feature_records()
        .get(usize::from(index))
        .ok_or_else(|| FeaError::Invalid(format!("a language system names feature {index}, which the feature list does not have")))?;
    let tag = record.feature_tag().into_bytes();
    let feature = record.feature(features.offset_data()).map_err(|e| read_err(&format!("feature '{}'", fea_tag(tag)), e))?;
    let lookups = feature.lookup_list_indices();
    budget.charge(lookups.len().saturating_add(1))?;
    Ok((tag, lookups.iter().map(|i| i.get()).collect()))
}

fn gsub_kind(s: &SubstitutionSubtables) -> u16 {
    match s {
        SubstitutionSubtables::Single(_) => 1,
        SubstitutionSubtables::Multiple(_) => 2,
        SubstitutionSubtables::Alternate(_) => 3,
        SubstitutionSubtables::Ligature(_) => 4,
        SubstitutionSubtables::Contextual(_) => 5,
        SubstitutionSubtables::ChainContextual(_) => 6,
        SubstitutionSubtables::EmptyExtension => 7,
        SubstitutionSubtables::Reverse(_) => 8,
    }
}

fn gpos_kind(s: &PositionSubtables) -> u16 {
    match s {
        PositionSubtables::Single(_) => 1,
        PositionSubtables::Pair(_) => 2,
        PositionSubtables::Cursive(_) => 3,
        PositionSubtables::MarkToBase(_) => 4,
        PositionSubtables::MarkToLig(_) => 5,
        PositionSubtables::MarkToMark(_) => 6,
        PositionSubtables::Contextual(_) => 7,
        PositionSubtables::ChainContextual(_) => 8,
        PositionSubtables::EmptyExtension => 9,
    }
}

/// Whether GPOS lookup `li` is pair kerning the document's kerning gives back in full: pair
/// subtables whose values are the first glyph's x advance only (with variations in a variable
/// font, whose default the kerning keeps), a lookup flag of at most right-to-left and
/// ignore-marks, and class tables small enough for the kerning reader. The values of a lookup
/// only right-to-left scripts use (`rtl`) may also move the glyph by as much as its advance
/// changes, as export writes them. `work` is the number of records left to look at for that; with
/// none left the answer is no.
pub(crate) fn plain_pair(font: &FontRef, li: u16, variable: bool, max_class_records: usize, rtl: bool, work: &mut usize) -> bool {
    let Ok(list) = font.gpos().and_then(|g| g.lookup_list()) else { return false };
    let Ok(lookup) = list.lookups().get(usize::from(li)) else { return false };
    if lookup.lookup_flag().to_bits() & !0x0009 != 0 {
        return false;
    }
    let Ok(PositionSubtables::Pair(subtables)) = lookup.subtables() else { return false };
    let mut allowed = ValueFormat::X_ADVANCE.bits();
    let mut placement = ValueFormat::X_PLACEMENT.bits();
    if variable {
        allowed |= ValueFormat::X_ADVANCE_DEVICE.bits();
        placement |= ValueFormat::X_PLACEMENT_DEVICE.bits();
    }
    if rtl {
        allowed |= placement;
    }
    subtables.iter().all(|st| match st {
        Ok(PairPos::Format1(t)) => {
            let format = t.value_format1().bits();
            format & !allowed == 0 && t.value_format2().is_empty() && (format & placement == 0 || pairs_move_with_their_advance(&t, work))
        }
        Ok(PairPos::Format2(t)) => {
            let format = t.value_format1().bits();
            format & !allowed == 0
                && t.value_format2().is_empty()
                && usize::from(t.class1_count()).saturating_mul(usize::from(t.class2_count())) <= max_class_records
                && (format & placement == 0 || classes_move_with_their_advance(&t, work))
        }
        Err(_) => false,
    })
}

/// Takes one from `work`; false when none is left.
fn spend_one(work: &mut usize) -> bool {
    let left = work.checked_sub(1);
    *work = left.unwrap_or(0);
    left.is_some()
}

fn pairs_move_with_their_advance(t: &PairPosFormat1, work: &mut usize) -> bool {
    for set in t.pair_sets().iter() {
        let Ok(set) = set else { return false };
        if !spend_one(work) {
            return false;
        }
        for record in set.pair_value_records().iter() {
            if !spend_one(work) || !record.is_ok_and(|r| moves_with_its_advance(r.value_record1())) {
                return false;
            }
        }
    }
    true
}

fn classes_move_with_their_advance(t: &PairPosFormat2, work: &mut usize) -> bool {
    let records = t.class_value_records();
    for c1 in 0..t.class1_count() {
        for c2 in 0..t.class2_count() {
            if !spend_one(work) || !records.get(c1, c2).is_some_and(|[v, _]| moves_with_its_advance(&v)) {
                return false;
            }
        }
    }
    true
}

/// Names in use, with the next number to try after each base name, so a run of names on one
/// base costs one step each instead of a scan from 2.
struct Taken {
    names: HashSet<String>,
    next: HashMap<String, usize>,
}

impl Taken {
    fn new(names: HashSet<String>) -> Self {
        Taken { names, next: HashMap::new() }
    }

    fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// `base` when it is free, otherwise `base_N` with the smallest free N from 2 on; the name
    /// returned is taken from then on.
    fn claim(&mut self, base: String) -> String {
        if self.names.insert(base.clone()) {
            return base;
        }
        // Names are only ever added, so every number below the stored one is still taken.
        let mut n = self.next.get(&base).copied().unwrap_or(2);
        let mut candidate = format!("{base}_{n}");
        while !self.names.insert(candidate.clone()) {
            n += 1;
            candidate = format!("{base}_{n}");
        }
        self.next.insert(base, n + 1);
        candidate
    }
}

/// `first_last`, members added from the second one on while the name is taken, then a number.
fn class_name(glyphs: &[u16], raw: &[String], taken: &mut Taken) -> String {
    let part = |g: &u16| sanitize(raw.get(usize::from(*g)).map(String::as_str).unwrap_or("glyph"));
    let first = glyphs.first().map(part).unwrap_or_default();
    let last = glyphs.last().map(part).unwrap_or_default();
    let fix = |s: String| if s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') { s } else { format!("c_{s}") };
    let mut middle: Vec<String> = Vec::new();
    let mut candidate = fix(format!("{first}_{last}"));
    let mut k = 1;
    while (taken.contains(&candidate) || candidate.len() > 60) && k + 1 < glyphs.len() && k <= 3 {
        if let Some(g) = glyphs.get(k) {
            middle.push(part(g));
        }
        candidate = fix(format!("{first}_{}_{last}", middle.join("_")));
        k += 1;
    }
    if candidate.len() > 60 {
        candidate = "class".into();
    }
    taken.claim(candidate)
}

fn is_zero(vr: &ValueRecord) -> bool {
    let devices = [vr.x_placement_device(), vr.y_placement_device(), vr.x_advance_device(), vr.y_advance_device()];
    [vr.x_placement(), vr.y_placement(), vr.x_advance(), vr.y_advance()].iter().all(|v| v.unwrap_or(0) == 0) && devices.iter().all(Option::is_none)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
pub(super) mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        /// How many glyph names the writers of this thread wrote.
        pub(super) static NAMES_WRITTEN: Cell<usize> = const { Cell::new(0) };
    }

    fn words(list: &[u16]) -> Vec<u8> {
        list.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    /// A font of nothing but a `GSUB` without features, whose lookups are `lookups`: the type, how
    /// many subtables it has, and the one subtable all of them are.
    pub(in crate::fea) fn gsub(lookups: &[(u16, u16, Vec<u16>)]) -> Vec<u8> {
        let mut list = vec![1, 0, 10, 12, 14, 0, 0];
        let count = lookups.len() as u16;
        list.push(count);
        let mut at = 2 + 2 * count;
        for (_, subtables, body) in lookups {
            list.push(at);
            at += 6 + 2 * subtables + 2 * body.len() as u16;
        }
        for (kind, subtables, body) in lookups {
            list.extend([*kind, 0, *subtables]);
            list.extend((0..*subtables).map(|_| 6 + 2 * subtables));
            list.extend(body);
        }
        let mut b = write_fonts::FontBuilder::new();
        b.add_raw(write_fonts::types::Tag::new(b"GSUB"), words(&list));
        b.build()
    }

    fn names(count: usize) -> Vec<String> {
        (0..count).map(|i| format!("g{i}")).collect()
    }

    /// The text of one rule is counted before it is written: 1,000 places that hold any of 2,000 glyphs.
    #[test]
    fn a_rule_too_long_for_the_text_is_refused_before_it_is_written() {
        let names = names(2_000);
        let line = |w: &mut Writer, places: usize| {
            let set = w.set((0..2_000).collect());
            Line::new(1, (0..places).map(|_| Piece::Set(set, true)).collect())
        };
        let mut w = Writer::new(&names);
        let chunk = vec![line(&mut w, 1_000)];
        let before = NAMES_WRITTEN.get();
        assert!(matches!(w.render(&[chunk], false, 1_000_000), Err(FeaError::TooLong(1_000_000))));
        assert_eq!(NAMES_WRITTEN.get(), before);
    }

    /// The length counted is that of the text, with and without named classes.
    #[test]
    fn the_text_fits_when_the_limit_is_its_length() {
        let names = names(20);
        let made = |named: bool, max: usize| {
            let mut w = Writer::new(&names);
            let (many, other, one) = (w.set(vec![1, 2, 13]), w.set(vec![4, 15]), w.set(vec![7]));
            // Glyph 30 is past the font's glyphs.
            let past = w.set(vec![3, 30]);
            let pieces = vec![
                Piece::Text("sub ".into()),
                Piece::Set(many, false),
                Piece::Set(many, true),
                Piece::Set(other, false),
                Piece::Set(one, false),
                Piece::Set(one, true),
                Piece::Set(past, true),
                Piece::Glyph(11),
                Piece::Glyph(31),
            ];
            w.render(&[vec![Line::new(2, pieces)], vec![Line::text(0, "é".into()), Line::text(0, String::new())]], named, max)
        };
        for named in [false, true] {
            let r = made(named, usize::MAX).unwrap();
            assert_eq!(r.classes.len(), usize::from(named));
            let len =
                r.texts.iter().map(String::len).sum::<usize>() + r.classes.iter().map(|(name, members)| name.len() + members.len()).sum::<usize>();
            assert_eq!(made(named, len).unwrap().texts, r.texts);
            assert!(matches!(made(named, len - 1), Err(FeaError::TooLong(_))), "{named}");
        }
    }

    /// Subtables that share one place in the font give their rules again each time: reading stops
    /// where there is no room for more, long before the work runs out.
    #[test]
    fn rules_from_shared_subtables_stop_where_there_is_no_room() {
        let all = [2, 1, 0, 0xFFFE, 0]; // a coverage of one range
        let single = [vec![1, 6, 1], all.to_vec()].concat(); // each glyph by the next
        // A rule of one place that holds any glyph and calls lookup 9, which is not there.
        let calls = [vec![3, 1, 1, 12, 0, 9], all.to_vec()].concat();
        let names = names(10);
        for (what, kind, subtables, body) in [("single", 1, 700, single), ("calls", 5, 700, calls), ("empty", 1, 9_000, vec![1, 6, 1, 1, 0])] {
            let bytes = gsub(&[(kind, subtables, body)]);
            let font = FontRef::new(&bytes).unwrap();
            let read = |room: usize| {
                let mut w = Writer::new(&names);
                w.budget.room = room;
                let failed = w.read(&font, &ReadOptions::ALL).err();
                (failed, MAX_LAYOUT_WORK - w.budget.left)
            };
            let (failed, units) = read(1_000_000);
            assert!(matches!(failed, Some(FeaError::TooMuchMemory)), "{what}: {failed:?}");
            assert!(units < 1_000_000, "{what}: {units}");
        }
        // One subtable has room.
        let bytes = gsub(&[(1, 1, vec![1, 6, 1, 1, 1, 5])]);
        assert_eq!(Writer::new(&names).read(&FontRef::new(&bytes).unwrap(), &ReadOptions::ALL).unwrap().lookups[0].body.len(), 1);
    }

    #[test]
    fn taken_names_get_the_next_free_number() {
        let mut taken = Taken::new(["a_3".to_string()].into_iter().collect());
        let got: Vec<String> = (0..4).map(|_| taken.claim("a".into())).collect();
        assert_eq!(got, ["a", "a_2", "a_4", "a_5"]);
        assert_eq!(taken.claim("b".into()), "b");
        // Many names on one base cost one step each.
        let mut many = Taken::new(Default::default());
        for _ in 0..100_000 {
            many.claim("class".into());
        }
        assert_eq!(many.claim("class".into()), "class_100001");
    }
}
