//! `GSUB` and `GPOS`: scripts, features and lookups.

use read_fonts::tables::gpos::{AnchorTable, Gpos, PairPos, PositionSubtables, SinglePos, ValueRecord};
use read_fonts::tables::gsub::{Gsub, SingleSubst, SubstitutionSubtables};
use read_fonts::tables::layout::{ChainedSequenceContext, FeatureList, LangSys, LookupFlag, ScriptList, SequenceContext};
use read_fonts::{FontData, FontRead, ReadError};

use super::{Decoded, Field, Kids, MAX_LIST_ITEMS, Tree, camel, hex16, join};

fn value_record(v: &ValueRecord<'_>) -> String {
    let mut parts = Vec::new();
    for (name, value) in [("xPlacement", v.x_placement()), ("yPlacement", v.y_placement()), ("xAdvance", v.x_advance()), ("yAdvance", v.y_advance())]
    {
        if let Some(value) = value {
            parts.push(format!("{name} {value}"));
        }
    }
    let devices = [v.x_placement_device(), v.y_placement_device(), v.x_advance_device(), v.y_advance_device()];
    let device_count = devices.iter().filter(|d| d.is_some()).count();
    if device_count > 0 {
        parts.push(format!("{device_count} device or variation tables"));
    }
    if parts.is_empty() { "empty".into() } else { parts.join(", ") }
}

fn anchor(a: &AnchorTable<'_>) -> String {
    let base = format!("({}, {})", a.x_coordinate(), a.y_coordinate());
    match a {
        AnchorTable::Format2(f) => format!("{base} on point {}", f.anchor_point()),
        AnchorTable::Format3(_) => format!("{base} with device or variation tables"),
        _ => base,
    }
}

fn lookup_flag(flag: LookupFlag) -> String {
    let bits = flag.to_bits();
    let mut names = Vec::new();
    for (bit, name) in [(1u16, "RightToLeft"), (2, "IgnoreBaseGlyphs"), (4, "IgnoreLigatures"), (8, "IgnoreMarks"), (0x10, "UseMarkFilteringSet")] {
        if bits & bit != 0 {
            names.push(name.to_string());
        }
    }
    if let Some(class) = flag.mark_attachment_class().filter(|c| *c != 0) {
        names.push(format!("MarkAttachmentType {class}"));
    }
    if names.is_empty() { hex16(bits) } else { format!("{} ({})", hex16(bits), names.join(", ")) }
}

fn script_list(t: &mut Tree<'_>, k: &mut Kids, list: std::result::Result<ScriptList<'_>, ReadError>) {
    let list = match list {
        Ok(l) => l,
        Err(e) => {
            k.extend(t.err("scriptList", e));
            return;
        }
    };
    let at = t.at(list.offset_data());
    k.extend(t.group("scriptList", "ScriptList", at, |t, k| {
        k.extend(t.leaf("scriptCount", "uint16", list.script_count()));
        let records = list.script_records();
        k.extend(t.group("scriptRecords", "array", None, |t, k| {
            for (i, r) in records.iter().enumerate() {
                if t.truncated {
                    break;
                }
                k.extend(t.group(i.to_string(), "ScriptRecord", None, |t, k| {
                    k.extend(t.leaf("scriptTag", "Tag", r.script_tag()));
                    match r.script(list.offset_data()) {
                        Ok(script) => {
                            let at = t.at(script.offset_data());
                            k.extend(t.group("script", "Script", at, |t, k| {
                                if let Some(ls) = script.default_lang_sys() {
                                    lang_sys(t, k, "defaultLangSys", ls);
                                }
                                let records = script.lang_sys_records();
                                k.extend(t.group("langSysRecords", "array", None, |t, k| {
                                    for (j, r) in records.iter().enumerate() {
                                        if t.truncated {
                                            break;
                                        }
                                        k.extend(t.group(j.to_string(), "LangSysRecord", None, |t, k| {
                                            k.extend(t.leaf("langSysTag", "Tag", r.lang_sys_tag()));
                                            lang_sys(t, k, "langSys", r.lang_sys(script.offset_data()));
                                        }));
                                    }
                                }));
                            }));
                        }
                        Err(e) => k.extend(t.err("script", e)),
                    }
                }));
            }
        }));
    }));
}

fn lang_sys(t: &mut Tree<'_>, k: &mut Kids, name: &str, ls: std::result::Result<LangSys<'_>, ReadError>) {
    match ls {
        Ok(ls) => {
            let at = t.at(ls.offset_data());
            k.extend(t.group(name, "LangSys", at, |t, k| {
                let required = ls.required_feature_index();
                let text = if required == 0xFFFF { "none (0xFFFF)".to_string() } else { required.to_string() };
                k.extend(t.leaf("requiredFeatureIndex", "uint16", text));
                let indices = t.value(|| join(ls.feature_indices().iter().map(|i| i.get())));
                k.extend(t.leaf("featureIndices", "uint16[]", indices));
            }));
        }
        Err(e) => k.extend(t.err(name, e)),
    }
}

fn feature_list(t: &mut Tree<'_>, k: &mut Kids, list: std::result::Result<FeatureList<'_>, ReadError>) {
    let list = match list {
        Ok(l) => l,
        Err(e) => {
            k.extend(t.err("featureList", e));
            return;
        }
    };
    let at = t.at(list.offset_data());
    k.extend(t.group("featureList", "FeatureList", at, |t, k| {
        k.extend(t.leaf("featureCount", "uint16", list.feature_count()));
        let records = list.feature_records();
        k.extend(t.group("featureRecords", "array", None, |t, k| {
            for (i, r) in records.iter().enumerate() {
                if t.truncated {
                    break;
                }
                k.extend(t.group(i.to_string(), "FeatureRecord", None, |t, k| {
                    k.extend(t.leaf("featureTag", "Tag", r.feature_tag()));
                    match r.feature(list.offset_data()) {
                        Ok(f) => {
                            let at = t.at(f.offset_data());
                            k.extend(t.group("feature", "Feature", at, |t, k| {
                                if f.feature_params().is_some() {
                                    k.extend(t.leaf("featureParams", "Offset16", "present"));
                                }
                                let indices = t.value(|| join(f.lookup_list_indices().iter().map(|i| i.get())));
                                k.extend(t.leaf("lookupListIndices", "uint16[]", indices));
                            }));
                        }
                        Err(e) => k.extend(t.err("feature", e)),
                    }
                }));
            }
        }));
    }));
}

/// Something with the bytes it starts at, for offsets.
trait Data {
    fn data(&self) -> FontData<'_>;
}

macro_rules! data {
    ($($ty:ident),* $(,)?) => {
        $(impl Data for read_fonts::tables::gpos::$ty<'_> {
            fn data(&self) -> FontData<'_> {
                self.offset_data()
            }
        })*
    };
}
data!(SinglePos, PairPos, CursivePosFormat1, MarkBasePosFormat1, MarkLigPosFormat1, MarkMarkPosFormat1);

macro_rules! data_gsub {
    ($($ty:ident),* $(,)?) => {
        $(impl Data for read_fonts::tables::gsub::$ty<'_> {
            fn data(&self) -> FontData<'_> {
                self.offset_data()
            }
        })*
    };
}
data_gsub!(SingleSubst, MultipleSubstFormat1, AlternateSubstFormat1, LigatureSubstFormat1, ReverseChainSingleSubstFormat1);

impl Data for SequenceContext<'_> {
    fn data(&self) -> FontData<'_> {
        self.offset_data()
    }
}

impl Data for ChainedSequenceContext<'_> {
    fn data(&self) -> FontData<'_> {
        self.offset_data()
    }
}

/// The `subtables` array of a lookup.
fn subtables<T: Data>(
    t: &mut Tree<'_>,
    k: &mut Kids,
    len: usize,
    items: impl Iterator<Item = std::result::Result<T, ReadError>>,
    each: impl Fn(&mut Tree<'_>, &mut Kids, &T),
) {
    k.extend(t.leaf("subTableCount", "uint16", len));
    k.extend(t.group("subtables", "array", None, |t, k| {
        for (i, item) in items.enumerate() {
            if t.truncated {
                break;
            }
            match item {
                Ok(st) => {
                    let at = t.at(st.data());
                    k.extend(t.group(i.to_string(), "subtable", at, |t, k| each(t, k, &st)));
                }
                Err(e) => k.extend(t.err(i.to_string(), e)),
            }
        }
    }));
}

const GPOS_TYPES: [&str; 10] =
    ["", "single", "pair", "cursive", "mark to base", "mark to ligature", "mark to mark", "context", "chained context", "extension"];
const GSUB_TYPES: [&str; 9] =
    ["", "single", "multiple", "alternate", "ligature", "context", "chained context", "extension", "reverse chained single"];

fn lookup_header(t: &mut Tree<'_>, k: &mut Kids, kind: u16, flag: LookupFlag, filtering: Option<u16>, names: &[&str]) {
    let label = names.get(usize::from(kind)).copied().unwrap_or("unknown");
    k.extend(t.leaf("lookupType", "uint16", format!("{kind} ({label})")));
    k.extend(t.leaf("lookupFlag", "uint16", lookup_flag(flag)));
    if let Some(set) = filtering {
        k.extend(t.leaf("markFilteringSet", "uint16", set));
    }
}

pub(super) fn gpos(t: &mut Tree<'_>, k: &mut Kids, fd: FontData<'_>) -> Decoded {
    let g = Gpos::read(fd)?;
    fields!(t, k, g, [version]);
    script_list(t, k, g.script_list());
    feature_list(t, k, g.feature_list());
    match g.lookup_list() {
        Ok(ll) => {
            let at = t.at(ll.offset_data());
            k.extend(t.group("lookupList", "LookupList", at, |t, k| {
                k.extend(t.leaf("lookupCount", "uint16", ll.lookup_count()));
                let lookups = ll.lookups();
                k.extend(t.group("lookups", "array", None, |t, k| {
                    for (i, lookup) in lookups.iter().enumerate() {
                        if t.truncated {
                            break;
                        }
                        match lookup {
                            Ok(l) => k.extend(t.group(i.to_string(), "Lookup", None, |t, k| {
                                lookup_header(t, k, l.lookup_type(), l.lookup_flag(), l.mark_filtering_set(), &GPOS_TYPES);
                                match l.subtables() {
                                    Ok(subs) => gpos_subtables(t, k, subs),
                                    Err(e) => k.extend(t.err("subtables", e)),
                                }
                            })),
                            Err(e) => k.extend(t.err(i.to_string(), e)),
                        }
                    }
                }));
            }));
        }
        Err(e) => k.extend(t.err("lookupList", e)),
    }
    if g.feature_variations().is_some() {
        k.extend(t.leaf("featureVariations", "Offset32", "present"));
    }
    Ok(())
}

fn gpos_subtables(t: &mut Tree<'_>, k: &mut Kids, subs: PositionSubtables<'_>) {
    match subs {
        PositionSubtables::Single(s) => subtables(t, k, s.len(), s.iter(), single_pos),
        PositionSubtables::Pair(s) => subtables(t, k, s.len(), s.iter(), pair_pos),
        PositionSubtables::Cursive(s) => subtables(t, k, s.len(), s.iter(), |t, k, st| {
            k.extend(t.leaf("posFormat", "uint16", st.pos_format()));
            k.extend(t.coverage("coverage", st.coverage()));
            k.extend(t.leaf("entryExitCount", "uint16", st.entry_exit_count()));
        }),
        PositionSubtables::MarkToBase(s) => subtables(t, k, s.len(), s.iter(), mark_base),
        PositionSubtables::MarkToLig(s) => subtables(t, k, s.len(), s.iter(), |t, k, st| {
            k.extend(t.leaf("posFormat", "uint16", st.pos_format()));
            k.extend(t.coverage("markCoverage", st.mark_coverage()));
            k.extend(t.coverage("ligatureCoverage", st.ligature_coverage()));
            k.extend(t.leaf("markClassCount", "uint16", st.mark_class_count()));
        }),
        PositionSubtables::MarkToMark(s) => subtables(t, k, s.len(), s.iter(), |t, k, st| {
            k.extend(t.leaf("posFormat", "uint16", st.pos_format()));
            k.extend(t.coverage("mark1Coverage", st.mark1_coverage()));
            k.extend(t.coverage("mark2Coverage", st.mark2_coverage()));
            k.extend(t.leaf("markClassCount", "uint16", st.mark_class_count()));
        }),
        PositionSubtables::Contextual(s) => subtables(t, k, s.len(), s.iter(), sequence_context),
        PositionSubtables::ChainContextual(s) => subtables(t, k, s.len(), s.iter(), chained_context),
        PositionSubtables::EmptyExtension => {
            k.extend(t.leaf("subTableCount", "uint16", 0));
        }
    }
}

fn single_pos(t: &mut Tree<'_>, k: &mut Kids, st: &SinglePos<'_>) {
    k.extend(t.leaf("posFormat", "uint16", st.pos_format()));
    match st {
        SinglePos::Format1(f) => {
            k.extend(t.coverage("coverage", f.coverage()));
            k.extend(t.leaf("valueRecord", "ValueRecord", value_record(&f.value_record())));
        }
        SinglePos::Format2(f) => {
            let coverage = f.coverage();
            let records = f.value_records();
            k.extend(t.group("values", "array", None, |t, k| {
                let Ok(coverage) = coverage else { return };
                if !t.charge_coverage(&coverage) {
                    return;
                }
                for (gid, record) in coverage.iter().zip(records.iter()) {
                    if t.truncated {
                        break;
                    }
                    let label = t.glyph(gid.to_u32());
                    match record {
                        Ok(r) => k.extend(t.leaf(label, "ValueRecord", value_record(&r))),
                        Err(e) => k.extend(t.err(label, e)),
                    }
                }
            }));
        }
    }
}

fn pair_pos(t: &mut Tree<'_>, k: &mut Kids, st: &PairPos<'_>) {
    k.extend(t.leaf("posFormat", "uint16", st.pos_format()));
    match st {
        PairPos::Format1(f) => {
            let coverage = f.coverage();
            let sets = f.pair_sets();
            k.extend(t.group("pairSets", "array", None, |t, k| {
                let Ok(coverage) = coverage else { return };
                if !t.charge_coverage(&coverage) {
                    return;
                }
                for (first, set) in coverage.iter().zip(sets.iter()) {
                    if t.truncated {
                        break;
                    }
                    let label = t.glyph(first.to_u32());
                    let set = match set {
                        Ok(s) => s,
                        Err(e) => {
                            k.extend(t.err(label, e));
                            continue;
                        }
                    };
                    let at = t.at(set.offset_data());
                    k.extend(t.group(label, "PairSet", at, |t, k| {
                        for record in set.pair_value_records().iter() {
                            if t.truncated {
                                break;
                            }
                            match record {
                                Ok(r) => {
                                    let second = t.glyph(r.second_glyph().to_u32());
                                    let text = pair_text(r.value_record1(), r.value_record2());
                                    k.extend(t.leaf(second, "PairValueRecord", text));
                                }
                                Err(e) => k.extend(t.err("pairValueRecord", e)),
                            }
                        }
                    }));
                }
            }));
        }
        PairPos::Format2(f) => {
            k.extend(t.coverage("coverage", f.coverage()));
            k.extend(t.class_def("classDef1", f.class_def1(), &[]));
            k.extend(t.class_def("classDef2", f.class_def2(), &[]));
            k.extend(t.leaf("class1Count", "uint16", f.class1_count()));
            k.extend(t.leaf("class2Count", "uint16", f.class2_count()));
            let rows = f.class1_records();
            k.extend(t.group("class1Records", "array", None, |t, k| {
                for (i, row) in rows.iter().enumerate() {
                    if t.truncated {
                        break;
                    }
                    let row = match row {
                        Ok(r) => r,
                        Err(e) => {
                            k.extend(t.err(i.to_string(), e));
                            continue;
                        }
                    };
                    k.extend(t.group(i.to_string(), "Class1Record", None, |t, k| {
                        for (j, cell) in row.class2_records().iter().enumerate() {
                            if t.truncated {
                                break;
                            }
                            match cell {
                                Ok(c) => k.extend(t.leaf(j.to_string(), "Class2Record", pair_text(c.value_record1(), c.value_record2()))),
                                Err(e) => k.extend(t.err(j.to_string(), e)),
                            }
                        }
                    }));
                }
            }));
        }
    }
}

fn pair_text(first: &ValueRecord<'_>, second: &ValueRecord<'_>) -> String {
    if second.format().bits() == 0 { value_record(first) } else { format!("{}; second: {}", value_record(first), value_record(second)) }
}

fn mark_base(t: &mut Tree<'_>, k: &mut Kids, st: &read_fonts::tables::gpos::MarkBasePosFormat1<'_>) {
    k.extend(t.leaf("posFormat", "uint16", st.pos_format()));
    k.extend(t.leaf("markClassCount", "uint16", st.mark_class_count()));
    let marks = st.mark_coverage();
    let mark_array = st.mark_array();
    k.extend(t.group("markArray", "MarkArray", None, |t, k| {
        let (Ok(coverage), Ok(array)) = (marks, mark_array) else {
            k.extend(t.leaf("error", "error", "the mark coverage or mark array cannot be read"));
            return;
        };
        if !t.charge_coverage(&coverage) {
            return;
        }
        for (gid, record) in coverage.iter().zip(array.mark_records()) {
            if t.truncated {
                break;
            }
            let label = t.glyph(gid.to_u32());
            let anchor_text = record.mark_anchor(array.offset_data()).map(|a| anchor(&a)).unwrap_or_else(|e| e.to_string());
            k.extend(t.leaf(label, "MarkRecord", format!("class {}, anchor {anchor_text}", record.mark_class())));
        }
    }));
    let bases = st.base_coverage();
    let base_array = st.base_array();
    k.extend(t.group("baseArray", "BaseArray", None, |t, k| {
        let (Ok(coverage), Ok(array)) = (bases, base_array) else {
            k.extend(t.leaf("error", "error", "the base coverage or base array cannot be read"));
            return;
        };
        if !t.charge_coverage(&coverage) {
            return;
        }
        for (gid, record) in coverage.iter().zip(array.base_records().iter()) {
            if t.truncated {
                break;
            }
            let label = t.glyph(gid.to_u32());
            match record {
                Ok(r) => {
                    let anchors = r.base_anchors(array.offset_data());
                    let text = t.value(|| {
                        join(anchors.iter().map(|a| match a {
                            None => "none".to_string(),
                            Some(Ok(a)) => anchor(&a),
                            Some(Err(e)) => e.to_string(),
                        }))
                    });
                    k.extend(t.leaf(label, "BaseRecord", text));
                }
                Err(e) => k.extend(t.err(label, e)),
            }
        }
    }));
}

fn sequence_context(t: &mut Tree<'_>, k: &mut Kids, st: &SequenceContext<'_>) {
    match st {
        SequenceContext::Format1(f) => {
            k.extend(t.leaf("format", "uint16", 1));
            k.extend(t.coverage("coverage", f.coverage()));
            k.extend(t.leaf("seqRuleSetCount", "uint16", f.seq_rule_set_count()));
        }
        SequenceContext::Format2(f) => {
            k.extend(t.leaf("format", "uint16", 2));
            k.extend(t.coverage("coverage", f.coverage()));
            k.extend(t.class_def("classDef", f.class_def(), &[]));
            k.extend(t.leaf("classSeqRuleSetCount", "uint16", f.class_seq_rule_set_count()));
        }
        SequenceContext::Format3(f) => {
            k.extend(t.leaf("format", "uint16", 3));
            let coverages = f.coverages();
            k.extend(t.group("coverages", "array", None, |t, k| {
                for (i, c) in coverages.iter().enumerate() {
                    k.extend(t.coverage(&i.to_string(), c));
                }
            }));
            k.extend(t.leaf("seqLookupCount", "uint16", f.seq_lookup_count()));
        }
    }
}

fn chained_context(t: &mut Tree<'_>, k: &mut Kids, st: &ChainedSequenceContext<'_>) {
    match st {
        ChainedSequenceContext::Format1(f) => {
            k.extend(t.leaf("format", "uint16", 1));
            k.extend(t.coverage("coverage", f.coverage()));
            k.extend(t.leaf("chainedSeqRuleSetCount", "uint16", f.chained_seq_rule_set_count()));
        }
        ChainedSequenceContext::Format2(f) => {
            k.extend(t.leaf("format", "uint16", 2));
            k.extend(t.coverage("coverage", f.coverage()));
            k.extend(t.leaf("chainedClassSeqRuleSetCount", "uint16", f.chained_class_seq_rule_set_count()));
        }
        ChainedSequenceContext::Format3(f) => {
            k.extend(t.leaf("format", "uint16", 3));
            for (name, coverages) in [
                ("backtrackCoverages", f.backtrack_coverages()),
                ("inputCoverages", f.input_coverages()),
                ("lookaheadCoverages", f.lookahead_coverages()),
            ] {
                k.extend(t.group(name, "array", None, |t, k| {
                    for (i, c) in coverages.iter().enumerate() {
                        k.extend(t.coverage(&i.to_string(), c));
                    }
                }));
            }
            k.extend(t.leaf("seqLookupCount", "uint16", f.seq_lookup_count()));
        }
    }
}

pub(super) fn gsub(t: &mut Tree<'_>, k: &mut Kids, fd: FontData<'_>) -> Decoded {
    let g = Gsub::read(fd)?;
    fields!(t, k, g, [version]);
    script_list(t, k, g.script_list());
    feature_list(t, k, g.feature_list());
    match g.lookup_list() {
        Ok(ll) => {
            let at = t.at(ll.offset_data());
            k.extend(t.group("lookupList", "LookupList", at, |t, k| {
                k.extend(t.leaf("lookupCount", "uint16", ll.lookup_count()));
                let lookups = ll.lookups();
                k.extend(t.group("lookups", "array", None, |t, k| {
                    for (i, lookup) in lookups.iter().enumerate() {
                        if t.truncated {
                            break;
                        }
                        match lookup {
                            Ok(l) => k.extend(t.group(i.to_string(), "Lookup", None, |t, k| {
                                lookup_header(t, k, l.lookup_type(), l.lookup_flag(), l.mark_filtering_set(), &GSUB_TYPES);
                                match l.subtables() {
                                    Ok(subs) => gsub_subtables(t, k, subs),
                                    Err(e) => k.extend(t.err("subtables", e)),
                                }
                            })),
                            Err(e) => k.extend(t.err(i.to_string(), e)),
                        }
                    }
                }));
            }));
        }
        Err(e) => k.extend(t.err("lookupList", e)),
    }
    if g.feature_variations().is_some() {
        k.extend(t.leaf("featureVariations", "Offset32", "present"));
    }
    Ok(())
}

fn gsub_subtables(t: &mut Tree<'_>, k: &mut Kids, subs: SubstitutionSubtables<'_>) {
    match subs {
        SubstitutionSubtables::Single(s) => subtables(t, k, s.len(), s.iter(), |t, k, st| {
            k.extend(t.leaf("substFormat", "uint16", st.subst_format()));
            let (coverage, delta, substitutes) = match st {
                SingleSubst::Format1(f) => (f.coverage(), i32::from(f.delta_glyph_id()), None),
                SingleSubst::Format2(f) => (f.coverage(), 0, Some(f.substitute_glyph_ids())),
            };
            // A few kilobytes of coverage ranges can list billions of glyphs, so the outputs are
            // found one by one, within the limits.
            k.extend(t.group("mapping", "array", None, |t, k| {
                let Ok(coverage) = coverage else { return };
                if !t.charge_coverage(&coverage) {
                    return;
                }
                for (i, input) in coverage.iter().enumerate() {
                    if t.truncated {
                        break;
                    }
                    let output = match substitutes {
                        Some(ids) => match ids.get(i) {
                            Some(g) => g.get().to_u32(),
                            None => break,
                        },
                        // The specification adds the delta modulo 65536.
                        None => (input.to_u32() as i32).wrapping_add(delta).rem_euclid(65_536) as u32,
                    };
                    let (from, to) = (t.glyph(input.to_u32()), t.glyph(output));
                    k.extend(t.leaf(from, "GlyphID", to));
                }
            }));
        }),
        SubstitutionSubtables::Multiple(s) => subtables(t, k, s.len(), s.iter(), |t, k, st| {
            k.extend(t.leaf("substFormat", "uint16", st.subst_format()));
            let coverage = st.coverage();
            let sequences = st.sequences();
            k.extend(t.group("sequences", "array", None, |t, k| {
                let Ok(coverage) = coverage else { return };
                if !t.charge_coverage(&coverage) {
                    return;
                }
                for (input, seq) in coverage.iter().zip(sequences.iter()) {
                    if t.truncated {
                        break;
                    }
                    let from = t.glyph(input.to_u32());
                    match seq {
                        Ok(seq) => {
                            let to = t.value(|| join(seq.substitute_glyph_ids().iter().map(|g| t.glyph(g.get().to_u32()))));
                            k.extend(t.leaf(from, "Sequence", to));
                        }
                        Err(e) => k.extend(t.err(from, e)),
                    }
                }
            }));
        }),
        SubstitutionSubtables::Alternate(s) => subtables(t, k, s.len(), s.iter(), |t, k, st| {
            k.extend(t.leaf("substFormat", "uint16", st.subst_format()));
            let coverage = st.coverage();
            let sets = st.alternate_sets();
            k.extend(t.group("alternateSets", "array", None, |t, k| {
                let Ok(coverage) = coverage else { return };
                if !t.charge_coverage(&coverage) {
                    return;
                }
                for (input, set) in coverage.iter().zip(sets.iter()) {
                    if t.truncated {
                        break;
                    }
                    let from = t.glyph(input.to_u32());
                    match set {
                        Ok(set) => {
                            let to = t.value(|| join(set.alternate_glyph_ids().iter().map(|g| t.glyph(g.get().to_u32()))));
                            k.extend(t.leaf(from, "AlternateSet", to));
                        }
                        Err(e) => k.extend(t.err(from, e)),
                    }
                }
            }));
        }),
        SubstitutionSubtables::Ligature(s) => subtables(t, k, s.len(), s.iter(), |t, k, st| {
            k.extend(t.leaf("substFormat", "uint16", st.subst_format()));
            let coverage = st.coverage();
            let sets = st.ligature_sets();
            k.extend(t.group("ligatureSets", "array", None, |t, k| {
                let Ok(coverage) = coverage else { return };
                if !t.charge_coverage(&coverage) {
                    return;
                }
                for (first, set) in coverage.iter().zip(sets.iter()) {
                    if t.truncated {
                        break;
                    }
                    let label = t.glyph(first.to_u32());
                    let set = match set {
                        Ok(s) => s,
                        Err(e) => {
                            k.extend(t.err(label, e));
                            continue;
                        }
                    };
                    let at = t.at(set.offset_data());
                    k.extend(t.group(label.clone(), "LigatureSet", at, |t, k| {
                        for (i, lig) in set.ligatures().iter().enumerate() {
                            if t.truncated {
                                break;
                            }
                            match lig {
                                Ok(l) => {
                                    let text = t.value(|| {
                                        let components = l.component_glyph_ids();
                                        let mut parts = vec![label.clone()];
                                        parts.extend(components.iter().take(MAX_LIST_ITEMS).map(|g| t.glyph(g.get().to_u32())));
                                        if components.len() > MAX_LIST_ITEMS {
                                            parts.push("…".to_string());
                                        }
                                        format!("{} → {}", parts.join(" "), t.glyph(l.ligature_glyph().to_u32()))
                                    });
                                    k.extend(t.leaf(i.to_string(), "Ligature", text));
                                }
                                Err(e) => k.extend(t.err(i.to_string(), e)),
                            }
                        }
                    }));
                }
            }));
        }),
        SubstitutionSubtables::Contextual(s) => subtables(t, k, s.len(), s.iter(), sequence_context),
        SubstitutionSubtables::ChainContextual(s) => subtables(t, k, s.len(), s.iter(), chained_context),
        SubstitutionSubtables::Reverse(s) => subtables(t, k, s.len(), s.iter(), |t, k, st| {
            k.extend(t.leaf("substFormat", "uint16", st.subst_format()));
            k.extend(t.coverage("coverage", st.coverage()));
            k.extend(t.leaf("backtrackGlyphCount", "uint16", st.backtrack_glyph_count()));
            k.extend(t.leaf("lookaheadGlyphCount", "uint16", st.lookahead_glyph_count()));
            k.extend(t.glyphs("substituteGlyphIDs", None, st.substitute_glyph_ids().iter().map(|g| g.get().to_u32())));
        }),
        SubstitutionSubtables::EmptyExtension => {
            k.extend(t.leaf("subTableCount", "uint16", 0));
        }
    }
}
