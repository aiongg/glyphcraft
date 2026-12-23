//! The contextual, chaining and reverse chaining `GSUB` rules of a font, written by what they do
//! to glyphs, so that two fonts compare alike whatever subtable format, class numbers and lookup
//! indices they use.
//!
//! A rule is listed under each glyph it can start at:
//! `calt: [x y] c' [d e]' f -> 1: c -> c.alt`. The glyphs of the input carry a `'`, the context
//! stands before and after them, and each action names the input position it applies to and what
//! the called lookup does to the glyphs that can be there. A rule that changes nothing ends in
//! `-> no change`: it keeps later rules of its lookup from applying. The glyphs a lookup passes
//! over follow in braces, and a reverse chaining rule starts with `reverse`.
//!
//! A set of at most [`SHOWN`] glyphs is written in full, sorted by name. A longer one is written
//! as its first names, its size and a hash of all its names, and one that holds more than half
//! of the font's glyphs by the glyphs it leaves out: class 0 stays the same text when the other
//! font has more glyphs.
//!
//! What cannot match is not listed: a first glyph the lookup passes over, a position no glyph
//! can stand at, a called ligature whose glyphs the rule has no place for or that an earlier
//! ligature of its lookup always comes before. As in a shaping engine, a called reverse chaining lookup does nothing. Once a
//! called lookup may have changed the number of glyphs, the actions after it are taken to meet
//! any glyph of the input or of the results so far.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use read_fonts::tables::gdef::Gdef;
use read_fonts::tables::gsub::{ReverseChainSingleSubstFormat1, SingleSubst, SubstitutionLookup, SubstitutionLookupList, SubstitutionSubtables};
use read_fonts::tables::layout::{ChainedSequenceContext, ClassDef, CoverageTable, LookupFlag, SequenceContext, SequenceLookupRecord};
use read_fonts::types::{BigEndian, GlyphId16};
use read_fonts::{ReadError, TableProvider};

use super::{MAX_FEATURE_LOOKUPS, Provider, bad};
use crate::sfnt::{SfntFont, tag_str};
use crate::{Result, TablesError};

/// Most units of work listing contextual rules may take, over every call that shares one
/// [`super::LayoutWork`]: about one for each glyph, rule and subtable visited. A small table can
/// describe billions of them.
pub const MAX_CONTEXT_WORK: usize = 200_000_000;
/// Most bytes the contextual rules of one font may take.
pub const MAX_CONTEXT_TEXT: usize = 100_000_000;
/// What one kept rule costs beside its text, in bytes.
const RULE_OVERHEAD: usize = 64;
/// Deepest nesting of contextual lookups listed; deeper ones are [`TablesError::TooLarge`]. A shaping
/// engine goes deeper; fonts call one or two.
const MAX_LISTED_NESTING: usize = 16;
/// Most glyphs or replacements written in full.
const SHOWN: usize = 8;
/// How many stand for a longer list.
const SAMPLE: usize = 4;

/// Per glyph name, the contextual rules that can start at the glyph: one list for each lookup
/// that has some, by feature tag and then in the order the lookups are applied, its rules in the
/// order they are tried.
pub type ContextRules = BTreeMap<String, Vec<Vec<String>>>;

/// The contextual rules of the `GSUB` lookups the font's features use, once per feature tag and
/// lookup. Takes what it does from `work`, and fails with [`TablesError::TooLarge`] when that
/// runs out or the rules pass [`MAX_CONTEXT_TEXT`].
pub(super) fn context_rules(font: &SfntFont, names: &[String], work: &mut usize) -> Result<ContextRules> {
    let mut rules = ContextRules::new();
    if font.get(*b"GSUB").is_none() {
        return Ok(rules);
    }
    let provider = Provider(font);
    let gsub = provider.gsub().map_err(|e| bad("table", e))?;
    let features = gsub.feature_list().map_err(|e| bad("feature list", e))?;
    let lookups = gsub.lookup_list().map_err(|e| bad("lookup list", e))?;
    // By tag and lookup index: the order in which one feature's lookups are applied, whatever
    // the order of the feature records.
    let mut used: BTreeMap<[u8; 4], BTreeSet<u16>> = BTreeMap::new();
    let mut steps = 0usize;
    for record in features.feature_records() {
        let feature = record.feature(features.offset_data()).map_err(|e| bad("feature", e))?;
        let indices = feature.lookup_list_indices();
        steps = steps.saturating_add(indices.len());
        if steps > MAX_FEATURE_LOOKUPS {
            return Err(TablesError::TooLarge { what: "the feature lookup references of a font", limit: MAX_FEATURE_LOOKUPS });
        }
        used.entry(record.feature_tag().into_bytes()).or_default().extend(indices.iter().map(|i| i.get()));
    }
    let mut walk =
        Walk { names, lookups, gdef: provider.gdef().ok(), work, text: 0, singles: HashMap::new(), nesting: Vec::new(), reached: Vec::new() };
    for (tag, indices) in used {
        let feat = tag_str(tag);
        for index in indices {
            let mut found = Vec::new();
            walk.reached.clear();
            walk.contextual(index, None, &mut found)?;
            let mut seen: HashSet<(u16, &str)> = HashSet::new();
            let mut by_glyph: BTreeMap<u16, Vec<String>> = BTreeMap::new();
            for (glyph, text) in &found {
                // A rule repeated in its lookup is never reached.
                if seen.insert((*glyph, text.as_str())) {
                    by_glyph.entry(*glyph).or_default().push(format!("{feat}: {text}"));
                }
            }
            for (glyph, list) in by_glyph {
                rules.entry(walk.name(glyph)?).or_default().push(list);
            }
        }
    }
    Ok(rules)
}

/// Glyphs that can stand at one position, sorted by id, and how they are written.
struct Set {
    glyphs: Vec<u16>,
    text: String,
}

/// The glyph sets of a class definition, each made when a rule asks for it.
struct Classes<'a> {
    def: ClassDef<'a>,
    members: HashMap<u16, Vec<u16>>,
    sets: HashMap<u16, Rc<Set>>,
}

/// The glyphs a lookup passes over.
#[derive(Default)]
struct Passes {
    bases: bool,
    ligatures: bool,
    marks: bool,
    /// The only marks it does not pass over, sorted.
    kept_marks: Option<Vec<u16>>,
    /// ` {…}`, or nothing when it passes over none.
    text: String,
}

/// One rule beyond its first glyph. `back` is nearest first, as the font stores it.
struct Shape<'r> {
    back: Vec<Rc<Set>>,
    rest: Vec<Rc<Set>>,
    ahead: Vec<Rc<Set>>,
    records: &'r [SequenceLookupRecord],
}

/// What a called lookup does to the glyphs that can be at a position.
struct Effect {
    text: String,
    /// The glyphs that can be there afterwards.
    after: Vec<u16>,
    /// Whether the number of glyphs may have changed.
    moves: bool,
}

struct Walk<'a, 'w> {
    names: &'w [String],
    lookups: SubstitutionLookupList<'a>,
    gdef: Option<Gdef<'a>>,
    work: &'w mut usize,
    /// Bytes of rules kept so far.
    text: usize,
    singles: HashMap<u16, Rc<Set>>,
    /// The contextual lookups being described, outermost first.
    nesting: Vec<u16>,
    /// The glyphs that the rules of called contextual lookups can leave, over one top lookup.
    reached: Vec<u16>,
}

fn rule_err(e: ReadError) -> TablesError {
    bad("contextual rule", e)
}

/// `items` in the order given: all of them, or the first few, their number and a hash of all.
fn abridge(items: &[String], separator: &str) -> String {
    if items.len() <= SHOWN {
        return items.join(separator);
    }
    // FNV-1a, with a zero byte after each item.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for item in items {
        for byte in item.bytes().chain([0]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    let shown: Vec<&str> = items.iter().take(SAMPLE).map(String::as_str).collect();
    format!("{}{separator}… {} in all, {hash:016x}", shown.join(separator), items.len())
}

/// The starting glyphs by the class the input definition gives them.
fn by_class(starts: Vec<(usize, u16)>, input: &Classes<'_>) -> BTreeMap<u16, Vec<u16>> {
    let mut by_class: BTreeMap<u16, Vec<u16>> = BTreeMap::new();
    for (_, glyph) in starts {
        by_class.entry(input.def.get(GlyphId16::new(glyph))).or_default().push(glyph);
    }
    by_class
}

fn abridge_sorted(mut items: Vec<String>, separator: &str) -> String {
    items.sort_unstable();
    abridge(&items, separator)
}

/// What `subtable` makes of `glyph`; `None` when it does not cover it.
fn single_to(subtable: &SingleSubst<'_>, glyph: u16) -> Option<u16> {
    let glyph16 = GlyphId16::new(glyph);
    match subtable {
        SingleSubst::Format1(t) => {
            t.coverage().ok()?.get(glyph16)?;
            Some(glyph.wrapping_add_signed(t.delta_glyph_id()))
        }
        SingleSubst::Format2(t) => {
            let i = t.coverage().ok()?.get(glyph16)?;
            Some(t.substitute_glyph_ids().get(usize::from(i))?.get().to_u16())
        }
    }
}

impl<'a> Walk<'a, '_> {
    fn charge(&mut self, units: usize) -> Result<()> {
        match self.work.checked_sub(units) {
            Some(left) => {
                *self.work = left;
                Ok(())
            }
            None => {
                *self.work = 0;
                Err(TablesError::TooLarge { what: "the work of listing the contextual rules of a font", limit: MAX_CONTEXT_WORK })
            }
        }
    }

    /// The glyph's name. A name can be long and used by many rules, so its length counts.
    fn name(&mut self, glyph: u16) -> Result<String> {
        let names = self.names;
        let Some(name) = names.get(usize::from(glyph)) else { return Ok(format!("glyph{glyph}")) };
        self.charge(1 + name.len() / 16)?;
        Ok(name.clone())
    }

    fn names_of(&mut self, glyphs: impl IntoIterator<Item = u16>) -> Result<Vec<String>> {
        glyphs.into_iter().map(|g| self.name(g)).collect()
    }

    /// The glyph ids the font has, as far as a layout table can name them.
    fn glyph_ids(&self) -> impl Iterator<Item = u16> + use<> {
        let last = u16::try_from(self.names.len()).unwrap_or(u16::MAX);
        let all = self.names.len() > usize::from(u16::MAX);
        (0..last).chain(all.then_some(u16::MAX))
    }

    fn set(&mut self, mut glyphs: Vec<u16>) -> Result<Rc<Set>> {
        self.charge(1 + glyphs.len())?;
        glyphs.sort_unstable();
        glyphs.dedup();
        let text = if let [one] = glyphs.as_slice() {
            self.name(*one)?
        } else if glyphs.len() > SHOWN && glyphs.len().saturating_mul(2) > self.names.len() {
            self.charge(self.names.len())?;
            let left_out: Vec<u16> = self.glyph_ids().filter(|g| glyphs.binary_search(g).is_err()).collect();
            if left_out.is_empty() { "<any glyph>".to_string() } else { format!("<any but {}>", abridge_sorted(self.names_of(left_out)?, " ")) }
        } else {
            format!("[{}]", abridge_sorted(self.names_of(glyphs.iter().copied())?, " "))
        };
        Ok(Rc::new(Set { glyphs, text }))
    }

    fn single(&mut self, glyph: u16) -> Result<Rc<Set>> {
        self.charge(1)?;
        if let Some(set) = self.singles.get(&glyph) {
            return Ok(set.clone());
        }
        let set = self.set(vec![glyph])?;
        self.singles.insert(glyph, set.clone());
        Ok(set)
    }

    fn singles(&mut self, glyphs: &[BigEndian<GlyphId16>]) -> Result<Vec<Rc<Set>>> {
        glyphs.iter().map(|g| self.single(g.get().to_u16())).collect()
    }

    fn covered(&mut self, coverage: &CoverageTable<'_>) -> Result<Vec<u16>> {
        self.charge(1 + coverage.population())?;
        Ok(coverage.iter().map(|g| g.to_u16()).collect())
    }

    fn coverages(&mut self, list: impl Iterator<Item = std::result::Result<CoverageTable<'a>, ReadError>>) -> Result<Vec<Rc<Set>>> {
        let mut sets = Vec::new();
        for coverage in list {
            let glyphs = self.covered(&coverage.map_err(rule_err)?)?;
            sets.push(self.set(glyphs)?);
        }
        Ok(sets)
    }

    fn classes(&mut self, def: ClassDef<'a>) -> Result<Classes<'a>> {
        self.charge(1 + def.population())?;
        let mut members: HashMap<u16, Vec<u16>> = HashMap::new();
        for (glyph, class) in def.iter() {
            members.entry(class).or_default().push(glyph.to_u16());
        }
        Ok(Classes { def, members, sets: HashMap::new() })
    }

    fn class(&mut self, classes: &mut Classes<'a>, class: u16) -> Result<Rc<Set>> {
        self.charge(1)?;
        if let Some(set) = classes.sets.get(&class) {
            return Ok(set.clone());
        }
        let glyphs = if class == 0 {
            // Every glyph the definition gives no class.
            self.charge(self.names.len())?;
            self.glyph_ids().filter(|g| classes.def.get(GlyphId16::new(*g)) == 0).collect()
        } else {
            classes.members.remove(&class).unwrap_or_default()
        };
        let set = self.set(glyphs)?;
        classes.sets.insert(class, set.clone());
        Ok(set)
    }

    fn class_list(&mut self, classes: &mut Classes<'a>, list: &[BigEndian<u16>]) -> Result<Vec<Rc<Set>>> {
        list.iter().map(|c| self.class(classes, c.get())).collect()
    }

    /// The glyphs `lookup` passes over, from its flag and the glyph classes and sets of `GDEF`.
    fn passes(&mut self, lookup: &SubstitutionLookup<'a>) -> Result<Passes> {
        let flag = lookup.lookup_flag();
        let mut out = Passes {
            bases: flag.contains(LookupFlag::IGNORE_BASE_GLYPHS),
            ligatures: flag.contains(LookupFlag::IGNORE_LIGATURES),
            marks: flag.contains(LookupFlag::IGNORE_MARKS),
            ..Passes::default()
        };
        if !out.marks && flag.contains(LookupFlag::USE_MARK_FILTERING_SET) {
            let sets = self.gdef.as_ref().and_then(|g| g.mark_glyph_sets_def()).and_then(|r| r.ok());
            let coverage = sets.zip(lookup.mark_filtering_set()).and_then(|(sets, i)| sets.coverages().get(usize::from(i)).ok());
            out.kept_marks = Some(match coverage {
                Some(coverage) => self.covered(&coverage)?,
                None => Vec::new(),
            });
        } else if !out.marks
            && let Some(class) = lookup.lookup_flag().mark_attachment_class()
        {
            let def = self.gdef.as_ref().and_then(|g| g.mark_attach_class_def()).and_then(|r| r.ok());
            out.kept_marks = Some(match def {
                Some(def) => {
                    self.charge(1 + def.population())?;
                    def.iter().filter(|(_, c)| *c == class).map(|(g, _)| g.to_u16()).collect()
                }
                None => Vec::new(),
            });
        }
        let mut parts: Vec<String> = Vec::new();
        for (passed, what) in [(out.bases, "bases"), (out.ligatures, "ligatures"), (out.marks, "marks")] {
            if passed {
                parts.push(what.to_string());
            }
        }
        if let Some(kept) = &mut out.kept_marks {
            kept.sort_unstable();
            kept.dedup();
            let kept = self.names_of(kept.iter().copied())?;
            parts.push(if kept.is_empty() { "marks".to_string() } else { format!("marks but [{}]", abridge_sorted(kept, " ")) });
        }
        if !parts.is_empty() {
            out.text = format!(" {{passing over {}}}", parts.join(", "));
        }
        Ok(out)
    }

    fn passed_over(&self, passes: &Passes, glyph: u16) -> bool {
        if passes.text.is_empty() {
            return false;
        }
        let Some(Ok(classes)) = self.gdef.as_ref().and_then(|g| g.glyph_class_def()) else { return false };
        match classes.get(GlyphId16::new(glyph)) {
            1 => passes.bases,
            2 => passes.ligatures,
            3 => passes.marks || passes.kept_marks.as_ref().is_some_and(|kept| kept.binary_search(&glyph).is_err()),
            _ => false,
        }
    }

    /// The covered glyphs a rule can start at, each with its coverage index: those of `only` when
    /// it is given, without the ones the lookup passes over.
    fn starts(&mut self, coverage: &CoverageTable<'a>, passes: &Passes, only: Option<&[u16]>) -> Result<Vec<(usize, u16)>> {
        let mut starts: Vec<(usize, u16)> = match only {
            Some(only) => {
                self.charge(1 + only.len())?;
                only.iter().filter_map(|g| Some((usize::from(coverage.get(GlyphId16::new(*g))?), *g))).collect()
            }
            None => self.covered(coverage)?.into_iter().enumerate().collect(),
        };
        starts.retain(|(_, g)| !self.passed_over(passes, *g));
        Ok(starts)
    }

    /// Adds the rules of lookup `index` to `out`, each under the glyph it starts at: one of
    /// `only`, when that is given. A lookup of another kind adds nothing.
    fn contextual(&mut self, index: u16, only: Option<&[u16]>, out: &mut Vec<(u16, String)>) -> Result<()> {
        let lookup = self.lookups.lookups().get(usize::from(index)).map_err(|e| bad("lookup", e))?;
        let subtables = lookup.subtables().map_err(|e| bad("lookup", e))?;
        self.nesting.push(index);
        match subtables {
            SubstitutionSubtables::Contextual(list) => {
                let passes = self.passes(&lookup)?;
                for subtable in list.iter() {
                    self.charge(1)?;
                    self.sequence(&subtable.map_err(|e| bad("subtable", e))?, &passes, only, out)?;
                }
            }
            SubstitutionSubtables::ChainContextual(list) => {
                let passes = self.passes(&lookup)?;
                for subtable in list.iter() {
                    self.charge(1)?;
                    self.chain(&subtable.map_err(|e| bad("subtable", e))?, &passes, only, out)?;
                }
            }
            SubstitutionSubtables::Reverse(list) => {
                let passes = self.passes(&lookup)?;
                for subtable in list.iter() {
                    self.charge(1)?;
                    self.reverse(&subtable.map_err(|e| bad("subtable", e))?, &passes, only, out)?;
                }
            }
            _ => {}
        }
        self.nesting.pop();
        Ok(())
    }

    fn sequence(&mut self, subtable: &SequenceContext<'a>, passes: &Passes, only: Option<&[u16]>, out: &mut Vec<(u16, String)>) -> Result<()> {
        match subtable {
            SequenceContext::Format1(t) => {
                let starts = self.starts(&t.coverage().map_err(rule_err)?, passes, only)?;
                let sets = t.seq_rule_sets();
                for (i, glyph) in starts {
                    let Some(set) = sets.get(i).filter(|_| i < sets.len()) else { continue };
                    for rule in set.map_err(rule_err)?.seq_rules().iter() {
                        let rule = rule.map_err(rule_err)?;
                        let rest = self.singles(rule.input_sequence())?;
                        let shape = Shape { back: Vec::new(), rest, ahead: Vec::new(), records: rule.seq_lookup_records() };
                        self.rule(&[glyph], &shape, passes, out)?;
                    }
                }
            }
            SequenceContext::Format2(t) => {
                let starts = self.starts(&t.coverage().map_err(rule_err)?, passes, only)?;
                let mut input = self.classes(t.class_def().map_err(rule_err)?)?;
                let sets = t.class_seq_rule_sets();
                for (class, glyphs) in by_class(starts, &input) {
                    let class = usize::from(class);
                    let Some(set) = sets.get(class).filter(|_| class < sets.len()) else { continue };
                    for rule in set.map_err(rule_err)?.class_seq_rules().iter() {
                        let rule = rule.map_err(rule_err)?;
                        let rest = self.class_list(&mut input, rule.input_sequence())?;
                        let shape = Shape { back: Vec::new(), rest, ahead: Vec::new(), records: rule.seq_lookup_records() };
                        self.rule(&glyphs, &shape, passes, out)?;
                    }
                }
            }
            SequenceContext::Format3(t) => {
                let coverages = t.coverages();
                if coverages.is_empty() {
                    return Ok(());
                }
                let starts = self.starts(&coverages.get(0).map_err(rule_err)?, passes, only)?;
                let rest = self.coverages(coverages.iter().skip(1))?;
                let shape = Shape { back: Vec::new(), rest, ahead: Vec::new(), records: t.seq_lookup_records() };
                let glyphs: Vec<u16> = starts.into_iter().map(|(_, g)| g).collect();
                self.rule(&glyphs, &shape, passes, out)?;
            }
        }
        Ok(())
    }

    fn chain(&mut self, subtable: &ChainedSequenceContext<'a>, passes: &Passes, only: Option<&[u16]>, out: &mut Vec<(u16, String)>) -> Result<()> {
        match subtable {
            ChainedSequenceContext::Format1(t) => {
                let starts = self.starts(&t.coverage().map_err(rule_err)?, passes, only)?;
                let sets = t.chained_seq_rule_sets();
                for (i, glyph) in starts {
                    let Some(set) = sets.get(i).filter(|_| i < sets.len()) else { continue };
                    for rule in set.map_err(rule_err)?.chained_seq_rules().iter() {
                        let rule = rule.map_err(rule_err)?;
                        let shape = Shape {
                            back: self.singles(rule.backtrack_sequence())?,
                            rest: self.singles(rule.input_sequence())?,
                            ahead: self.singles(rule.lookahead_sequence())?,
                            records: rule.seq_lookup_records(),
                        };
                        self.rule(&[glyph], &shape, passes, out)?;
                    }
                }
            }
            ChainedSequenceContext::Format2(t) => {
                let starts = self.starts(&t.coverage().map_err(rule_err)?, passes, only)?;
                let mut back = self.classes(t.backtrack_class_def().map_err(rule_err)?)?;
                let mut input = self.classes(t.input_class_def().map_err(rule_err)?)?;
                let mut ahead = self.classes(t.lookahead_class_def().map_err(rule_err)?)?;
                let sets = t.chained_class_seq_rule_sets();
                for (class, glyphs) in by_class(starts, &input) {
                    let class = usize::from(class);
                    let Some(set) = sets.get(class).filter(|_| class < sets.len()) else { continue };
                    for rule in set.map_err(rule_err)?.chained_class_seq_rules().iter() {
                        let rule = rule.map_err(rule_err)?;
                        let shape = Shape {
                            back: self.class_list(&mut back, rule.backtrack_sequence())?,
                            rest: self.class_list(&mut input, rule.input_sequence())?,
                            ahead: self.class_list(&mut ahead, rule.lookahead_sequence())?,
                            records: rule.seq_lookup_records(),
                        };
                        self.rule(&glyphs, &shape, passes, out)?;
                    }
                }
            }
            ChainedSequenceContext::Format3(t) => {
                let input = t.input_coverages();
                if input.is_empty() {
                    return Ok(());
                }
                let starts = self.starts(&input.get(0).map_err(rule_err)?, passes, only)?;
                let shape = Shape {
                    back: self.coverages(t.backtrack_coverages().iter())?,
                    rest: self.coverages(input.iter().skip(1))?,
                    ahead: self.coverages(t.lookahead_coverages().iter())?,
                    records: t.seq_lookup_records(),
                };
                let glyphs: Vec<u16> = starts.into_iter().map(|(_, g)| g).collect();
                self.rule(&glyphs, &shape, passes, out)?;
            }
        }
        Ok(())
    }

    fn reverse(&mut self, t: &ReverseChainSingleSubstFormat1<'a>, passes: &Passes, only: Option<&[u16]>, out: &mut Vec<(u16, String)>) -> Result<()> {
        let starts = self.starts(&t.coverage().map_err(rule_err)?, passes, only)?;
        let back = self.coverages(t.backtrack_coverages().iter())?;
        let ahead = self.coverages(t.lookahead_coverages().iter())?;
        let shape = Shape { back, rest: Vec::new(), ahead, records: &[] };
        let Some((before, after)) = context_text(&shape, passes) else { return Ok(()) };
        for (i, glyph) in starts {
            let Some(to) = t.substitute_glyph_ids().get(i).map(|g| g.get().to_u16()) else { continue };
            let from = self.name(glyph)?;
            let action = if to == glyph { "no change".to_string() } else { format!("1: {from} -> {}", self.name(to)?) };
            self.keep(glyph, format!("reverse {before}{from}'{after} -> {action}"), out)?;
        }
        Ok(())
    }

    /// Adds one rule under each of `glyphs`, the glyphs it can start at.
    fn rule(&mut self, glyphs: &[u16], shape: &Shape<'_>, passes: &Passes, out: &mut Vec<(u16, String)>) -> Result<()> {
        self.charge(1 + shape.records.len())?;
        let Some((before, after)) = context_text(shape, passes) else { return Ok(()) };
        // Actions that neither touch the first glyph nor move the others are the same for every
        // first glyph.
        let mut shared = !shape.records.is_empty();
        for record in shape.records {
            shared = shared && record.sequence_index() != 0 && self.keeps_places(record.lookup_list_index())?;
        }
        let shared = match glyphs.first() {
            Some(first) if shared => Some(self.actions(*first, shape, passes)?),
            _ => None,
        };
        for &glyph in glyphs {
            let action = match &shared {
                Some(action) => action.clone(),
                None => self.actions(glyph, shape, passes)?,
            };
            let first = self.name(glyph)?;
            self.keep(glyph, format!("{before}{first}'{after} -> {action}"), out)?;
        }
        Ok(())
    }

    fn keep(&mut self, glyph: u16, text: String, out: &mut Vec<(u16, String)>) -> Result<()> {
        self.charge(1 + text.len() / 16)?;
        self.text = self.text.saturating_add(text.len() + RULE_OVERHEAD);
        if self.text > MAX_CONTEXT_TEXT {
            return Err(TablesError::TooLarge { what: "the contextual rules of a font, in bytes,", limit: MAX_CONTEXT_TEXT });
        }
        out.push((glyph, text));
        Ok(())
    }

    /// Whether lookup `index` replaces glyphs one for one.
    fn keeps_places(&mut self, index: u16) -> Result<bool> {
        self.charge(1)?;
        Ok(match self.called(index)? {
            None => true,
            Some(lookup) => matches!(
                lookup.subtables().map_err(|e| bad("lookup", e))?,
                SubstitutionSubtables::Single(_)
                    | SubstitutionSubtables::Alternate(_)
                    | SubstitutionSubtables::Reverse(_)
                    | SubstitutionSubtables::EmptyExtension
            ),
        })
    }

    /// The lookup a rule calls; `None` when the font has no lookup of that index, which a shaping
    /// engine passes by.
    fn called(&self, index: u16) -> Result<Option<SubstitutionLookup<'a>>> {
        if index >= self.lookups.lookup_count() {
            return Ok(None);
        }
        self.lookups.lookups().get(usize::from(index)).map(Some).map_err(|e| bad("lookup", e))
    }

    /// What the records of a rule that starts at `first` do, in their order. `passes` is what the
    /// rule's lookup passes over.
    fn actions(&mut self, first: u16, shape: &Shape<'_>, passes: &Passes) -> Result<String> {
        if shape.records.is_empty() {
            return Ok("no change".to_string());
        }
        self.charge(shape.records.len() + shape.rest.len())?;
        let first = [first];
        let mut places: Vec<Cow<'_, [u16]>> = vec![Cow::Borrowed(first.as_slice())];
        places.extend(shape.rest.iter().map(|set| Cow::Borrowed(set.glyphs.as_slice())));
        // Every glyph a position can hold once the positions may have moved.
        let mut anywhere: Option<Vec<u16>> = None;
        let mut parts: Vec<String> = Vec::new();
        for record in shape.records {
            let place = usize::from(record.sequence_index());
            let effect = match (&anywhere, places.get(place)) {
                (Some(glyphs), _) => self.effect(record.lookup_list_index(), glyphs, None)?,
                (None, Some(glyphs)) => {
                    let next = places.iter().skip(place + 1).map(|p| &**p).chain(shape.ahead.iter().map(|set| set.glyphs.as_slice()));
                    let next: Vec<&[u16]> = next.collect();
                    self.charge(next.len())?;
                    self.effect(record.lookup_list_index(), glyphs, Some((next.as_slice(), passes)))?
                }
                (None, None) => None,
            };
            let Some(effect) = effect else { continue };
            parts.push(format!("{}: {}", place + 1, effect.text));
            self.charge(effect.after.len())?;
            // Read by `nested`, for the rules of a called lookup.
            if self.nesting.len() > 1 {
                self.reached.extend_from_slice(&effect.after);
            }
            if effect.moves || anywhere.is_some() {
                let mut all = anywhere.take().unwrap_or_else(|| places.iter().flat_map(|p| p.iter().copied()).collect());
                all.extend(effect.after);
                self.charge(all.len())?;
                all.sort_unstable();
                all.dedup();
                anywhere = Some(all);
            } else if let Some(glyphs) = places.get_mut(place) {
                *glyphs = Cow::Owned(effect.after);
            }
        }
        Ok(if parts.is_empty() { "no change".to_string() } else { parts.join("; ") })
    }

    /// What lookup `index` does to `glyphs`, sorted; `None` when it changes none of them. `next` is
    /// what can stand at each position after them, as far as the rule says, and what the rule's
    /// lookup passes over between those positions.
    fn effect(&mut self, index: u16, glyphs: &[u16], next: Option<(&[&[u16]], &Passes)>) -> Result<Option<Effect>> {
        let Some(lookup) = self.called(index)? else { return Ok(None) };
        let subtables = lookup.subtables().map_err(|e| bad("lookup", e))?;
        let mut changes: Vec<String> = Vec::new();
        let mut after: Vec<u16> = Vec::new();
        let mut moves = false;
        let mut flags = String::new();
        match subtables {
            SubstitutionSubtables::Single(list) => {
                let list = self.read(list.iter())?;
                for &glyph in glyphs {
                    self.charge(1 + list.len())?;
                    let to = list.iter().find_map(|t| single_to(t, glyph)).unwrap_or(glyph);
                    if to != glyph {
                        changes.push(format!("{} -> {}", self.name(glyph)?, self.name(to)?));
                    }
                    after.push(to);
                }
            }
            SubstitutionSubtables::Multiple(list) => {
                let list = self.read(list.iter())?;
                for &glyph in glyphs {
                    self.charge(1 + list.len())?;
                    let found = list.iter().find_map(|t| Some((t, t.coverage().ok()?.get(GlyphId16::new(glyph))?)));
                    let sequence = found.and_then(|(t, i)| t.sequences().get(usize::from(i)).ok());
                    let Some(sequence) = sequence else {
                        after.push(glyph);
                        continue;
                    };
                    let to: Vec<u16> = sequence.substitute_glyph_ids().iter().map(|g| g.get().to_u16()).collect();
                    self.charge(to.len())?;
                    if to.as_slice() != [glyph] {
                        let result = if to.is_empty() { "nothing".to_string() } else { self.names_of(to.iter().copied())?.join(" ") };
                        changes.push(format!("{} -> {result}", self.name(glyph)?));
                    }
                    moves = moves || to.len() != 1;
                    after.extend(to);
                }
            }
            SubstitutionSubtables::Alternate(list) => {
                let list = self.read(list.iter())?;
                for &glyph in glyphs {
                    self.charge(1 + list.len())?;
                    after.push(glyph);
                    let found = list.iter().find_map(|t| Some((t, t.coverage().ok()?.get(GlyphId16::new(glyph))?)));
                    let Some(set) = found.and_then(|(t, i)| t.alternate_sets().get(usize::from(i)).ok()) else { continue };
                    let to: Vec<u16> = set.alternate_glyph_ids().iter().map(|g| g.get().to_u16()).collect();
                    self.charge(to.len())?;
                    if !to.is_empty() {
                        changes.push(format!("{} -> [{}]", self.name(glyph)?, self.names_of(to.iter().copied())?.join(" ")));
                    }
                    after.extend(to);
                }
            }
            SubstitutionSubtables::Ligature(list) => {
                let list = self.read(list.iter())?;
                let passed = self.passes(&lookup)?.text;
                // Lookups that pass over the same glyphs count the same positions.
                let next = next.filter(|(_, outer)| outer.text == passed).map_or(&[][..], |(next, _)| next);
                for &glyph in glyphs {
                    self.charge(1 + list.len())?;
                    after.push(glyph);
                    // The glyphs after the first of each ligature so far, in the order they are tried.
                    let mut tried: HashSet<Vec<u16>> = HashSet::new();
                    for t in &list {
                        let Some(i) = t.coverage().ok().and_then(|c| c.get(GlyphId16::new(glyph))) else { continue };
                        let Ok(set) = t.ligature_sets().get(usize::from(i)) else { continue };
                        for ligature in set.ligatures().iter() {
                            self.charge(1)?;
                            let ligature = ligature.map_err(|e| bad("ligature", e))?;
                            let rest: Vec<u16> = ligature.component_glyph_ids().iter().map(|g| g.get().to_u16()).collect();
                            self.charge(rest.len().saturating_add(rest.len().saturating_mul(rest.len()) / 64))?;
                            let fits = rest.iter().zip(next).all(|(g, set)| set.binary_search(g).is_ok());
                            if !fits || (0..=rest.len()).any(|n| rest.get(..n).is_some_and(|start| tried.contains(start))) {
                                continue;
                            }
                            let mut parts = vec![self.name(glyph)?];
                            parts.extend(self.names_of(rest.iter().copied())?);
                            tried.insert(rest);
                            let to = ligature.ligature_glyph().to_u16();
                            changes.push(format!("{} -> {}", parts.join(" "), self.name(to)?));
                            after.push(to);
                        }
                    }
                }
                moves = true;
                if !changes.is_empty() {
                    flags = passed;
                }
            }
            SubstitutionSubtables::Contextual(_) | SubstitutionSubtables::ChainContextual(_) => return self.nested(index, glyphs),
            SubstitutionSubtables::Reverse(_) | SubstitutionSubtables::EmptyExtension => {}
        }
        if changes.is_empty() {
            return Ok(None);
        }
        self.charge(changes.len() + after.len())?;
        after.sort_unstable();
        after.dedup();
        Ok(Some(Effect { text: abridge_sorted(changes, ", ") + &flags, after, moves }))
    }

    /// The subtables of a called lookup.
    fn read<T>(&mut self, list: impl Iterator<Item = std::result::Result<T, ReadError>>) -> Result<Vec<T>> {
        let mut out = Vec::new();
        for subtable in list {
            self.charge(1)?;
            out.push(subtable.map_err(|e| bad("subtable", e))?);
        }
        Ok(out)
    }

    /// What a called contextual lookup does: its own rules for `glyphs`, in the order they are
    /// tried for each.
    fn nested(&mut self, index: u16, glyphs: &[u16]) -> Result<Option<Effect>> {
        // Lookups can call each other in a circle: the text says which of them starts again, counted
        // outwards from the calling one.
        if let Some(out) = self.nesting.iter().rev().position(|i| *i == index) {
            let text = if out == 0 { "(this lookup again)".to_string() } else { format!("(the lookup {out} out again)") };
            return Ok(Some(Effect { text, after: glyphs.to_vec(), moves: true }));
        }
        if self.nesting.len() >= MAX_LISTED_NESTING {
            return Err(TablesError::TooLarge { what: "the nesting of contextual lookups", limit: MAX_LISTED_NESTING });
        }
        let from = self.reached.len();
        let mut found = Vec::new();
        self.contextual(index, Some(glyphs), &mut found)?;
        if found.is_empty() {
            return Ok(None);
        }
        let mut rules: Vec<(String, String)> = Vec::with_capacity(found.len());
        for (glyph, text) in found {
            rules.push((self.name(glyph)?, text));
        }
        // By name, because glyph ids differ between fonts; a stable sort keeps each glyph's order.
        rules.sort_by(|a, b| a.0.cmp(&b.0));
        let rules: Vec<String> = rules.into_iter().map(|(_, text)| text).collect();
        let mut after: Vec<u16> = self.reached.get(from..).unwrap_or_default().to_vec();
        after.extend_from_slice(glyphs);
        self.charge(after.len())?;
        after.sort_unstable();
        after.dedup();
        Ok(Some(Effect { text: format!("({})", abridge(&rules, " | ")), after, moves: true }))
    }
}

/// The text before the first glyph of a rule and the text after it, up to the arrow; `None` when
/// no glyph can stand at one of its positions.
fn context_text(shape: &Shape<'_>, passes: &Passes) -> Option<(String, String)> {
    if [&shape.back, &shape.rest, &shape.ahead].into_iter().flatten().any(|set| set.glyphs.is_empty()) {
        return None;
    }
    let before: String = shape.back.iter().rev().map(|set| format!("{} ", set.text)).collect();
    let mut after: String = shape.rest.iter().map(|set| format!(" {}'", set.text)).collect();
    after.extend(shape.ahead.iter().map(|set| format!(" {}", set.text)));
    // With one position there is nothing between two glyphs to pass over.
    if !(before.is_empty() && after.is_empty()) {
        after.push_str(&passes.text);
    }
    Some((before, after))
}
