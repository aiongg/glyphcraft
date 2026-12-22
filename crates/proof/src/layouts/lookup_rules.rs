//! The lookups the feature sheet ([`super::features`]) draws beyond plain substitutions and
//! adjustments: contextual and chained contextual rules of `GSUB` and `GPOS`, reverse chaining
//! substitutions, cursive attachment and the three mark attachments.
//!
//! A context rule is shown as its glyph sequence with the input between two bars, the glyphs it
//! needs before and after it outside them, then what it does: the substituted glyph for a reverse
//! chain, the lookups it applies (`lookup 3 @1`) otherwise. A class or coverage position is
//! shown by its first glyph (for class 0, the first glyph in no class); the first input position
//! of a class rule by the first glyph of the class the subtable covers. An attachment is shown
//! as the base set with the mark placed so that the two anchors meet, the anchor marked.
//!
//! Input is untrusted: every glyph, rule and record read takes from the sheet's work budget, and
//! at most [`MAX_ATTACHMENTS`] mark and base pairs are listed for one lookup.

use std::collections::HashMap;

use skrifa::raw::tables::gpos::{AnchorTable, CursivePosFormat1, MarkBasePosFormat1, MarkLigPosFormat1, MarkMarkPosFormat1};
use skrifa::raw::tables::gsub::ReverseChainSingleSubstFormat1;
use skrifa::raw::tables::layout::{ChainedSequenceContext, ClassDef, CoverageTable, SequenceContext, SequenceLookupRecord};
use skrifa::raw::types::{BigEndian, GlyphId16};

use super::features::{MAX_RULES, Rule, Work};

/// Most mark and base pairs one attachment lookup lists.
pub(crate) const MAX_ATTACHMENTS: usize = 4_000;
/// Most lookups named in a rule's action text.
const MAX_ACTIONS: usize = 6;

fn anchor(a: &AnchorTable<'_>) -> [f64; 2] {
    [f64::from(a.x_coordinate()), f64::from(a.y_coordinate())]
}

fn first_glyph(coverage: &CoverageTable<'_>) -> u32 {
    coverage.iter().next().map_or(0, |g| g.to_u32())
}

/// Most glyphs read from one class definition or coverage table: a sound one lists each once.
const MAX_LISTED: usize = 65_536;

/// The glyph standing for each class of a class definition: its first glyph; for class 0 the
/// first glyph of the font that is in no class. Read once per table, as every rule asks for them.
struct Classes {
    first: HashMap<u16, u32>,
    none: u32,
}

impl Classes {
    fn new(def: &ClassDef<'_>, glyph_count: u32) -> Self {
        let mut first = HashMap::new();
        for (g, class) in def.iter().take(MAX_LISTED) {
            first.entry(class).or_insert(g.to_u32());
        }
        let none = (0..glyph_count.min(65_536)).find(|g| u16::try_from(*g).is_ok_and(|g| def.get(GlyphId16::new(g)) == 0)).unwrap_or(0);
        Classes { first, none }
    }

    fn glyph(&self, class: u16) -> u32 {
        if class == 0 { self.none } else { self.first.get(&class).copied().unwrap_or(0) }
    }

    fn glyphs(&self, classes: &[BigEndian<u16>]) -> Vec<u32> {
        classes.iter().map(|c| self.glyph(c.get())).collect()
    }
}

/// The first covered glyph of each class: what a class rule can start with.
fn covered(coverage: &CoverageTable<'_>, def: &ClassDef<'_>) -> HashMap<u16, u32> {
    let mut out = HashMap::new();
    for g in coverage.iter().take(MAX_LISTED) {
        out.entry(def.get(g)).or_insert(g.to_u32());
    }
    out
}

fn firsts<'a>(list: skrifa::raw::ArrayOfOffsets<'a, CoverageTable<'a>, skrifa::raw::types::Offset16>) -> Vec<u32> {
    list.iter().filter_map(Result::ok).map(|c| first_glyph(&c)).collect()
}

fn actions(records: &[SequenceLookupRecord]) -> String {
    let mut text: Vec<String> =
        records.iter().take(MAX_ACTIONS).map(|r| format!("lookup {} @{}", r.lookup_list_index(), r.sequence_index())).collect();
    if records.len() > MAX_ACTIONS {
        text.push("\u{2026}".into());
    }
    text.join(", ")
}

struct Sink<'a> {
    work: &'a mut Work,
    rules: &'a mut Vec<Rule>,
}

impl Sink<'_> {
    fn full(&mut self) -> bool {
        !self.work.take() || !self.work.room(self.rules.len(), MAX_RULES)
    }

    #[allow(clippy::too_many_arguments)]
    fn context(&mut self, mut backtrack: Vec<u32>, input: Vec<u32>, lookahead: Vec<u32>, result: Vec<u32>, actions: String) {
        // The font lists the glyphs before the input nearest first.
        backtrack.reverse();
        self.rules.push(Rule::Context { backtrack, input, lookahead, result, actions });
    }
}

/// Rules of one contextual subtable (`GSUB` type 5, `GPOS` type 7).
pub(crate) fn sequence_context(subtable: &SequenceContext<'_>, glyph_count: u32, work: &mut Work, rules: &mut Vec<Rule>) {
    let mut sink = Sink { work, rules };
    match subtable {
        SequenceContext::Format1(t) => {
            let Ok(coverage) = t.coverage() else { return };
            let sets = t.seq_rule_sets();
            for (i, first) in coverage.iter().enumerate() {
                let Some(Ok(set)) = sets.get(i) else { continue };
                for rule in set.seq_rules().iter().filter_map(Result::ok) {
                    if sink.full() {
                        return;
                    }
                    let mut input = vec![first.to_u32()];
                    input.extend(rule.input_sequence().iter().map(|g| g.get().to_u32()));
                    sink.context(Vec::new(), input, Vec::new(), Vec::new(), actions(rule.seq_lookup_records()));
                }
            }
        }
        SequenceContext::Format2(t) => {
            let (Ok(def), Ok(coverage)) = (t.class_def(), t.coverage()) else { return };
            let (classes, starts) = (Classes::new(&def, glyph_count), covered(&coverage, &def));
            let sets = t.class_seq_rule_sets();
            for class in 0..t.class_seq_rule_set_count() {
                let Some(Ok(set)) = sets.get(usize::from(class)) else { continue };
                // Rules for a class no covered glyph is in never apply.
                let Some(&start) = starts.get(&class) else { continue };
                for rule in set.class_seq_rules().iter().filter_map(Result::ok) {
                    if sink.full() {
                        return;
                    }
                    let mut input = vec![start];
                    input.extend(classes.glyphs(rule.input_sequence()));
                    sink.context(Vec::new(), input, Vec::new(), Vec::new(), actions(rule.seq_lookup_records()));
                }
            }
        }
        SequenceContext::Format3(t) => {
            if sink.full() {
                return;
            }
            let input: Vec<u32> = t.coverages().iter().filter_map(Result::ok).map(|c| first_glyph(&c)).collect();
            sink.context(Vec::new(), input, Vec::new(), Vec::new(), actions(t.seq_lookup_records()));
        }
    }
}

/// Rules of one chained contextual subtable (`GSUB` type 6, `GPOS` type 8).
pub(crate) fn chained_context(subtable: &ChainedSequenceContext<'_>, glyph_count: u32, work: &mut Work, rules: &mut Vec<Rule>) {
    let mut sink = Sink { work, rules };
    let ids = |list: &[skrifa::raw::types::BigEndian<GlyphId16>]| -> Vec<u32> { list.iter().map(|g| g.get().to_u32()).collect() };
    match subtable {
        ChainedSequenceContext::Format1(t) => {
            let Ok(coverage) = t.coverage() else { return };
            let sets = t.chained_seq_rule_sets();
            for (i, first) in coverage.iter().enumerate() {
                let Some(Ok(set)) = sets.get(i) else { continue };
                for rule in set.chained_seq_rules().iter().filter_map(Result::ok) {
                    if sink.full() {
                        return;
                    }
                    let mut input = vec![first.to_u32()];
                    input.extend(ids(rule.input_sequence()));
                    sink.context(
                        ids(rule.backtrack_sequence()),
                        input,
                        ids(rule.lookahead_sequence()),
                        Vec::new(),
                        actions(rule.seq_lookup_records()),
                    );
                }
            }
        }
        ChainedSequenceContext::Format2(t) => {
            let (Ok(back), Ok(inp), Ok(ahead), Ok(coverage)) = (t.backtrack_class_def(), t.input_class_def(), t.lookahead_class_def(), t.coverage())
            else {
                return;
            };
            let starts = covered(&coverage, &inp);
            let [back, inp, ahead] = [back, inp, ahead].map(|def| Classes::new(&def, glyph_count));
            let sets = t.chained_class_seq_rule_sets();
            for class in 0..t.chained_class_seq_rule_set_count() {
                let Some(Ok(set)) = sets.get(usize::from(class)) else { continue };
                let Some(&start) = starts.get(&class) else { continue };
                for rule in set.chained_class_seq_rules().iter().filter_map(Result::ok) {
                    if sink.full() {
                        return;
                    }
                    let mut input = vec![start];
                    input.extend(inp.glyphs(rule.input_sequence()));
                    sink.context(
                        back.glyphs(rule.backtrack_sequence()),
                        input,
                        ahead.glyphs(rule.lookahead_sequence()),
                        Vec::new(),
                        actions(rule.seq_lookup_records()),
                    );
                }
            }
        }
        ChainedSequenceContext::Format3(t) => {
            if sink.full() {
                return;
            }
            sink.context(
                firsts(t.backtrack_coverages()),
                firsts(t.input_coverages()),
                firsts(t.lookahead_coverages()),
                Vec::new(),
                actions(t.seq_lookup_records()),
            );
        }
    }
}

/// Rules of a reverse chaining single substitution: each covered glyph with its context and the
/// glyph it becomes.
pub(crate) fn reverse_chain(t: &ReverseChainSingleSubstFormat1<'_>, work: &mut Work, rules: &mut Vec<Rule>) {
    let mut sink = Sink { work, rules };
    let Ok(coverage) = t.coverage() else { return };
    let (back, ahead) = (firsts(t.backtrack_coverages()), firsts(t.lookahead_coverages()));
    for (g, out) in coverage.iter().zip(t.substitute_glyph_ids()) {
        if sink.full() {
            return;
        }
        sink.context(back.clone(), vec![g.to_u32()], ahead.clone(), vec![out.get().to_u32()], String::new());
    }
}

/// Rules of a cursive attachment subtable: each glyph with its entry and exit anchors.
pub(crate) fn cursive(t: &CursivePosFormat1<'_>, work: &mut Work, rules: &mut Vec<Rule>) {
    let mut sink = Sink { work, rules };
    let Ok(coverage) = t.coverage() else { return };
    for (g, record) in coverage.iter().zip(t.entry_exit_record()) {
        if sink.full() {
            return;
        }
        let entry = record.entry_anchor(t.offset_data()).and_then(Result::ok).map(|a| anchor(&a));
        let exit = record.exit_anchor(t.offset_data()).and_then(Result::ok).map(|a| anchor(&a));
        sink.rules.push(Rule::Cursive { glyph: g.to_u32(), entry, exit });
    }
}

fn attach(sink: &mut Sink<'_>, base: GlyphId16, mark: GlyphId16, base_anchor: [f64; 2], mark_anchor: [f64; 2], note: String) -> bool {
    if sink.full() || !sink.work.room(sink.rules.len(), MAX_ATTACHMENTS) {
        return false;
    }
    sink.rules.push(Rule::Attach { base: base.to_u32(), mark: mark.to_u32(), base_anchor, mark_anchor, note });
    true
}

/// Rules of a mark-to-base subtable: every base with every mark whose class the base has an
/// anchor for.
pub(crate) fn mark_to_base(t: &MarkBasePosFormat1<'_>, work: &mut Work, rules: &mut Vec<Rule>) {
    let mut sink = Sink { work, rules };
    let (Ok(marks), Ok(bases), Ok(mark_array), Ok(base_array)) = (t.mark_coverage(), t.base_coverage(), t.mark_array(), t.base_array()) else {
        return;
    };
    let base_records = base_array.base_records();
    for (j, base) in bases.iter().enumerate() {
        let Ok(base_record) = base_records.get(j) else { continue };
        let base_anchors = base_record.base_anchors(base_array.offset_data());
        for (i, mark) in marks.iter().enumerate() {
            let Some(record) = mark_array.mark_records().get(i) else { continue };
            let class = record.mark_class();
            let (Some(Ok(b)), Ok(m)) = (base_anchors.get(usize::from(class)), record.mark_anchor(mark_array.offset_data())) else { continue };
            if !attach(&mut sink, base, mark, anchor(&b), anchor(&m), format!("class {class}")) {
                return;
            }
        }
    }
}

/// Rules of a mark-to-ligature subtable: every ligature component with every mark whose class
/// the component has an anchor for.
pub(crate) fn mark_to_ligature(t: &MarkLigPosFormat1<'_>, work: &mut Work, rules: &mut Vec<Rule>) {
    let mut sink = Sink { work, rules };
    let (Ok(marks), Ok(ligatures), Ok(mark_array), Ok(array)) = (t.mark_coverage(), t.ligature_coverage(), t.mark_array(), t.ligature_array()) else {
        return;
    };
    let attaches = array.ligature_attaches();
    for (j, ligature) in ligatures.iter().enumerate() {
        let Ok(attach_table) = attaches.get(j) else { continue };
        let components = attach_table.component_records();
        for c in 0..usize::from(attach_table.component_count()) {
            let Ok(component) = components.get(c) else { continue };
            let anchors = component.ligature_anchors(attach_table.offset_data());
            for (i, mark) in marks.iter().enumerate() {
                let Some(record) = mark_array.mark_records().get(i) else { continue };
                let class = record.mark_class();
                let (Some(Ok(b)), Ok(m)) = (anchors.get(usize::from(class)), record.mark_anchor(mark_array.offset_data())) else { continue };
                if !attach(&mut sink, ligature, mark, anchor(&b), anchor(&m), format!("class {class}, component {}", c + 1)) {
                    return;
                }
            }
        }
    }
}

/// Rules of a mark-to-mark subtable: every base mark with every attaching mark whose class the
/// base mark has an anchor for.
pub(crate) fn mark_to_mark(t: &MarkMarkPosFormat1<'_>, work: &mut Work, rules: &mut Vec<Rule>) {
    let mut sink = Sink { work, rules };
    let (Ok(marks), Ok(bases), Ok(mark_array), Ok(base_array)) = (t.mark1_coverage(), t.mark2_coverage(), t.mark1_array(), t.mark2_array()) else {
        return;
    };
    let base_records = base_array.mark2_records();
    for (j, base) in bases.iter().enumerate() {
        let Ok(base_record) = base_records.get(j) else { continue };
        let base_anchors = base_record.mark2_anchors(base_array.offset_data());
        for (i, mark) in marks.iter().enumerate() {
            let Some(record) = mark_array.mark_records().get(i) else { continue };
            let class = record.mark_class();
            let (Some(Ok(b)), Ok(m)) = (base_anchors.get(usize::from(class)), record.mark_anchor(mark_array.offset_data())) else { continue };
            if !attach(&mut sink, base, mark, anchor(&b), anchor(&m), format!("class {class}")) {
                return;
            }
        }
    }
}
