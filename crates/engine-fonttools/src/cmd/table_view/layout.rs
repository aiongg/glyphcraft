//! The views of the layout tables: what turns into what, pairs and marks, and the classes of glyphs.

use skrifa::raw::ReadError;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::gpos::{AnchorTable, PairPos, PositionSubtables, ValueRecord};
use skrifa::raw::tables::gsub::{Gsub, SingleSubst, SubstitutionLookupList, SubstitutionSubtables};
use skrifa::raw::tables::layout::{ChainedSequenceContext, ClassDef, CoverageTable, SequenceContext, SequenceLookupRecord};

use super::*;

/// The glyphs of a coverage table, at most one of each a font can have.
fn covered(face: &Face<'_>, coverage: std::result::Result<CoverageTable<'_>, ReadError>) -> Vec<u32> {
    let Ok(coverage) = coverage else { return Vec::new() };
    let mut out = Vec::new();
    for gid in coverage.iter().take(65_536) {
        if !face.spend(1) {
            break;
        }
        out.push(u32::from(gid.to_u16()));
    }
    out
}

/// The rules of one feature: what stands before and after, without repeats.
struct Rules {
    pics: Vec<Pic>,
    seen: HashSet<(Vec<u32>, Vec<u32>)>,
    /// The rules in all, those not kept too.
    total: usize,
    most: usize,
}

impl Rules {
    fn add(&mut self, face: &Face<'_>, from: Vec<u32>, to: Vec<u32>) {
        if from.iter().chain(&to).any(|gid| *gid >= face.glyphs) || !self.seen.insert((from.clone(), to.clone())) {
            return;
        }
        self.total = self.total.saturating_add(1);
        if self.pics.len() < self.most {
            let mut pic = face.seen(&from);
            // Glyphs that become one stand apart, or they read as the ligature itself.
            let apart = f64::from(face.upm) * 0.12;
            for (at, placed) in pic.glyphs.iter_mut().enumerate() {
                placed.x += at as f64 * apart;
            }
            pic.width += pic.glyphs.len().saturating_sub(1) as f64 * apart;
            pic.to = Some(Box::new(face.seen(&to)));
            self.pics.push(pic);
        }
    }
}

/// Adds what a lookup replaces. A contextual lookup gives what the lookups it calls replace, one level down; the number of
/// its rules is returned when none of them says what.
fn lookup_rules(face: &Face<'_>, list: &SubstitutionLookupList<'_>, index: u16, nested: bool, rules: &mut Rules) -> usize {
    let Ok(lookup) = list.lookups().get(usize::from(index)) else { return 0 };
    let Ok(subtables) = lookup.subtables() else { return 0 };
    let mut contextual = 0usize;
    let mut called: Vec<u16> = Vec::new();
    let mut calls = |records: &[SequenceLookupRecord]| {
        called.extend(records.iter().take(64).map(|record| record.lookup_list_index.get()));
    };
    match subtables {
        SubstitutionSubtables::Single(tables) => {
            for table in tables.iter().take(1_000).flatten() {
                match table {
                    SingleSubst::Format1(one) => {
                        let delta = i32::from(one.delta_glyph_id());
                        for gid in covered(face, one.coverage()) {
                            rules.add(face, vec![gid], vec![(gid as i32).wrapping_add(delta).rem_euclid(65_536) as u32]);
                        }
                    }
                    SingleSubst::Format2(two) => {
                        for (gid, to) in covered(face, two.coverage()).into_iter().zip(two.substitute_glyph_ids()) {
                            rules.add(face, vec![gid], vec![u32::from(to.get().to_u16())]);
                        }
                    }
                }
            }
        }
        SubstitutionSubtables::Multiple(tables) => {
            for table in tables.iter().take(1_000).flatten() {
                for (gid, sequence) in covered(face, table.coverage()).into_iter().zip(table.sequences().iter()) {
                    let Ok(sequence) = sequence else { continue };
                    let to: Vec<u32> = sequence.substitute_glyph_ids().iter().take(64).map(|g| u32::from(g.get().to_u16())).collect();
                    if !face.spend(to.len()) {
                        break;
                    }
                    rules.add(face, vec![gid], to);
                }
            }
        }
        SubstitutionSubtables::Alternate(tables) => {
            for table in tables.iter().take(1_000).flatten() {
                for (gid, set) in covered(face, table.coverage()).into_iter().zip(table.alternate_sets().iter()) {
                    let Ok(set) = set else { continue };
                    for to in set.alternate_glyph_ids().iter().take(256) {
                        if !face.spend(1) {
                            break;
                        }
                        rules.add(face, vec![gid], vec![u32::from(to.get().to_u16())]);
                    }
                }
            }
        }
        SubstitutionSubtables::Ligature(tables) => {
            for table in tables.iter().take(1_000).flatten() {
                for (first, set) in covered(face, table.coverage()).into_iter().zip(table.ligature_sets().iter()) {
                    let Ok(set) = set else { continue };
                    for ligature in set.ligatures().iter().take(1_000).flatten() {
                        let mut from = vec![first];
                        from.extend(ligature.component_glyph_ids().iter().take(63).map(|g| u32::from(g.get().to_u16())));
                        if !face.spend(from.len()) {
                            break;
                        }
                        rules.add(face, from, vec![u32::from(ligature.ligature_glyph().to_u16())]);
                    }
                }
            }
        }
        SubstitutionSubtables::Reverse(tables) => {
            for table in tables.iter().take(1_000).flatten() {
                for (gid, to) in covered(face, table.coverage()).into_iter().zip(table.substitute_glyph_ids()) {
                    rules.add(face, vec![gid], vec![u32::from(to.get().to_u16())]);
                }
            }
        }
        SubstitutionSubtables::Contextual(tables) => {
            for table in tables.iter().take(1_000).flatten() {
                match &table {
                    SequenceContext::Format1(one) => {
                        for set in one.seq_rule_sets().iter().take(4_096).flatten().flatten() {
                            for rule in set.seq_rules().iter().take(1_000).flatten() {
                                contextual += 1;
                                if face.spend(1) {
                                    calls(rule.seq_lookup_records());
                                }
                            }
                        }
                    }
                    SequenceContext::Format2(two) => {
                        for set in two.class_seq_rule_sets().iter().take(4_096).flatten().flatten() {
                            for rule in set.class_seq_rules().iter().take(1_000).flatten() {
                                contextual += 1;
                                if face.spend(1) {
                                    calls(rule.seq_lookup_records());
                                }
                            }
                        }
                    }
                    SequenceContext::Format3(three) => {
                        contextual += 1;
                        calls(three.seq_lookup_records());
                    }
                }
            }
        }
        SubstitutionSubtables::ChainContextual(tables) => {
            for table in tables.iter().take(1_000).flatten() {
                match &table {
                    ChainedSequenceContext::Format1(one) => {
                        for set in one.chained_seq_rule_sets().iter().take(4_096).flatten().flatten() {
                            for rule in set.chained_seq_rules().iter().take(1_000).flatten() {
                                contextual += 1;
                                if face.spend(1) {
                                    calls(rule.seq_lookup_records());
                                }
                            }
                        }
                    }
                    ChainedSequenceContext::Format2(two) => {
                        for set in two.chained_class_seq_rule_sets().iter().take(4_096).flatten().flatten() {
                            for rule in set.chained_class_seq_rules().iter().take(1_000).flatten() {
                                contextual += 1;
                                if face.spend(1) {
                                    calls(rule.seq_lookup_records());
                                }
                            }
                        }
                    }
                    ChainedSequenceContext::Format3(three) => {
                        contextual += 1;
                        calls(three.seq_lookup_records());
                    }
                }
            }
        }
        _ => {}
    }
    if contextual > 0 {
        called.sort_unstable();
        called.dedup();
        let before = rules.total;
        if !nested {
            for index in called.into_iter().take(256) {
                lookup_rules(face, list, index, true, rules);
            }
        }
        if rules.total > before {
            return 0;
        }
    }
    contextual
}

const FEATURES: &[(&str, &str)] = &[
    ("aalt", "All Alternates"),
    ("abvs", "Above-base Substitutions"),
    ("afrc", "Stacked Fractions"),
    ("akhn", "Akhands"),
    ("blwf", "Below-base Forms"),
    ("blws", "Below-base Substitutions"),
    ("c2sc", "Small Capitals from Capitals"),
    ("calt", "Contextual Alternates"),
    ("case", "Capitals"),
    ("ccmp", "Composition"),
    ("cjct", "Conjunct Forms"),
    ("clig", "Contextual Ligatures"),
    ("cswh", "Contextual Swashes"),
    ("dlig", "Discretionary Ligatures"),
    ("dnom", "Denominators"),
    ("fina", "Final Forms"),
    ("frac", "Fractions"),
    ("half", "Half Forms"),
    ("haln", "Halant Forms"),
    ("hist", "Historical Forms"),
    ("hlig", "Historical Ligatures"),
    ("init", "Initial Forms"),
    ("isol", "Isolated Forms"),
    ("liga", "Ligatures"),
    ("ljmo", "Leading Jamo"),
    ("lnum", "Lining Figures"),
    ("locl", "Local Forms"),
    ("medi", "Medial Forms"),
    ("mset", "Mark Positioning by Substitution"),
    ("nukt", "Nukta Forms"),
    ("numr", "Numerators"),
    ("onum", "Oldstyle Figures"),
    ("ordn", "Ordinals"),
    ("ornm", "Ornaments"),
    ("pnum", "Proportional Figures"),
    ("pref", "Pre-base Forms"),
    ("pres", "Pre-base Substitutions"),
    ("pstf", "Post-base Forms"),
    ("psts", "Post-base Substitutions"),
    ("rlig", "Required Ligatures"),
    ("rphf", "Reph Forms"),
    ("rvrn", "Variation Alternates"),
    ("salt", "Stylistic Alternates"),
    ("sinf", "Scientific Inferiors"),
    ("smcp", "Small Capitals"),
    ("subs", "Subscript"),
    ("sups", "Superscript"),
    ("swsh", "Swashes"),
    ("titl", "Titling"),
    ("tjmo", "Trailing Jamo"),
    ("tnum", "Tabular Figures"),
    ("unic", "Unicase"),
    ("vert", "Vertical Forms"),
    ("vjmo", "Vowel Jamo"),
    ("vrt2", "Vertical Rotation"),
    ("zero", "Slashed Zero"),
];

fn feature_name(tag: &str) -> String {
    if let Some((_, name)) = FEATURES.iter().find(|one| one.0 == tag) {
        return (*name).to_owned();
    }
    let number = tag.get(2..).and_then(|n| n.parse::<u8>().ok());
    match (tag.get(..2), number) {
        (Some("ss"), Some(n)) => format!("Stylistic Set {n}"),
        (Some("cv"), Some(n)) => format!("Character Variant {n}"),
        _ => "Feature".to_owned(),
    }
}

/// The features of a layout table by their tags, each with the lookups of all its records.
fn features(list: skrifa::raw::tables::layout::FeatureList<'_>) -> Vec<(String, Vec<u16>)> {
    let mut out: Vec<(String, Vec<u16>)> = Vec::new();
    let data = list.offset_data();
    for record in list.feature_records().iter().take(4_096) {
        let tag = record.feature_tag().to_string();
        let Ok(feature) = record.feature(data) else { continue };
        let at = match out.iter().position(|one| one.0 == tag) {
            Some(at) => at,
            None => {
                out.push((tag, Vec::new()));
                out.len().saturating_sub(1)
            }
        };
        if let Some(one) = out.get_mut(at) {
            one.1.extend(feature.lookup_list_indices().iter().take(1_000).map(|index| index.get()));
            one.1.sort_unstable();
            one.1.dedup();
        }
    }
    out
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

pub(super) fn substitution(face: &Face<'_>) -> std::result::Result<View, String> {
    let gsub: Gsub<'_> = face.font.gsub().map_err(read_error)?;
    let list = gsub.lookup_list().map_err(read_error)?;
    let mut view = View::new("rows");
    for (tag, lookups) in features(gsub.feature_list().map_err(read_error)?) {
        let key = tag.clone();
        let most = if face.open.contains(&key) { LONG } else { SHORT };
        let mut rules = Rules { pics: Vec::new(), seen: HashSet::new(), total: 0, most };
        let mut unsaid = 0;
        for index in lookups {
            if !face.spend(1) {
                view.capped = true;
                break;
            }
            unsaid += lookup_rules(face, &list, index, false, &mut rules);
        }
        let more = rules.total.saturating_sub(rules.pics.len());
        let words = if unsaid > 0 { count(unsaid, "contextual rule") } else { String::new() };
        view.push(key, feature_name(&tag), tag, Entry { text: words, pics: rules.pics, more, ..Entry::default() });
    }
    Ok(view)
}

/// The advance a value record adds, or else the shift.
fn value_of(record: &ValueRecord<'_>) -> i16 {
    record.x_advance().filter(|v| *v != 0).or_else(|| record.x_placement()).unwrap_or(0)
}

fn pair(face: &Face<'_>, first: u32, second: u32, value: i16, classes: &str) -> Entry {
    let mut pic = face.row(&[first, second]);
    if let Some(placed) = pic.glyphs.get_mut(1) {
        placed.x += f64::from(value);
    }
    pic.width += f64::from(value);
    Entry { text: value.to_string().replace('-', "−"), sub: classes.to_owned(), pics: vec![pic], ..Entry::default() }
}

/// The glyphs of each class but 0: the first and how many.
fn classes_of(face: &Face<'_>, class: &ClassDef<'_>, among: impl Iterator<Item = u32>) -> HashMap<u16, (u32, usize)> {
    let mut out: HashMap<u16, (u32, usize)> = HashMap::new();
    for gid in among {
        if !face.spend(1) {
            break;
        }
        let Ok(small) = u16::try_from(gid) else { continue };
        let one = out.entry(class.get(skrifa::raw::types::GlyphId16::new(small))).or_insert((gid, 0));
        one.1 = one.1.saturating_add(1);
    }
    out
}

fn push_pair(view: &mut View, face: &Face<'_>, seen: &mut HashSet<(u32, u32)>, first: u32, second: u32, value: i16, classes: &str) {
    if value == 0 || first >= face.glyphs || second >= face.glyphs || !seen.insert((first, second)) {
        return;
    }
    let (a, b) = (face.name(first), face.name(second));
    view.push(format!("{a} {b}"), format!("{a} {b}"), "", pair(face, first, second, value, classes));
}

fn anchor(table: std::result::Result<AnchorTable<'_>, ReadError>) -> Option<(f64, f64)> {
    let table = table.ok()?;
    let (x, y) = match table {
        AnchorTable::Format1(a) => (a.x_coordinate(), a.y_coordinate()),
        AnchorTable::Format2(a) => (a.x_coordinate(), a.y_coordinate()),
        AnchorTable::Format3(a) => (a.x_coordinate(), a.y_coordinate()),
    };
    Some((f64::from(x), f64::from(y)))
}

/// A mark on its letter, where the anchors of the two meet.
fn marked(face: &Face<'_>, view: &mut View, base: u32, mark: u32, at: (f64, f64), own: (f64, f64), seen: &mut HashSet<(u32, u32)>) {
    if base >= face.glyphs || mark >= face.glyphs || !seen.insert((base, mark)) {
        return;
    }
    let mut pic = face.row(&[base]);
    pic.glyphs.push(Placed { gid: mark, x: at.0 - own.0, y: at.1 - own.1, paint: None });
    let (a, b) = (face.name(base), face.name(mark));
    view.push(format!("{a}+{b}"), format!("{a} {b}"), "", Entry { pics: vec![pic], ..Entry::default() });
}

pub(super) fn positioning(face: &Face<'_>) -> std::result::Result<View, String> {
    let gpos = face.font.gpos().map_err(read_error)?;
    let list = gpos.lookup_list().map_err(read_error)?;
    let mut pairs = View::new("tiles");
    let mut marks = View::new("tiles");
    let (mut seen, mut joined) = (HashSet::new(), HashSet::new());
    for lookup in list.lookups().iter().take(4_096).flatten() {
        if !face.spend(1) {
            pairs.capped = true;
            break;
        }
        match lookup.subtables() {
            Ok(PositionSubtables::Pair(tables)) => {
                for table in tables.iter().take(1_000).flatten() {
                    match table {
                        PairPos::Format1(one) => {
                            for (first, set) in covered(face, one.coverage()).into_iter().zip(one.pair_sets().iter()) {
                                let Ok(set) = set else { continue };
                                for record in set.pair_value_records().iter().flatten() {
                                    if !face.spend(1) {
                                        break;
                                    }
                                    let second = u32::from(record.second_glyph().to_u16());
                                    push_pair(&mut pairs, face, &mut seen, first, second, value_of(record.value_record1()), "");
                                }
                            }
                        }
                        PairPos::Format2(two) => {
                            let (Ok(one), Ok(other)) = (two.class_def1(), two.class_def2()) else { continue };
                            let firsts = classes_of(face, &one, covered(face, two.coverage()).into_iter());
                            let seconds = classes_of(face, &other, 0..face.glyphs);
                            for (class1, record) in two.class1_records().iter().enumerate() {
                                let Ok(record) = record else { continue };
                                let Some(&(first, many)) = u16::try_from(class1).ok().and_then(|c| firsts.get(&c)) else { continue };
                                for (class2, record) in record.class2_records().iter().enumerate() {
                                    if !face.spend(1) {
                                        break;
                                    }
                                    let Ok(record) = record else { continue };
                                    // Class 0 is every glyph the classes leave out.
                                    let found = u16::try_from(class2).ok().filter(|c| *c > 0).and_then(|c| seconds.get(&c));
                                    let Some(&(second, others)) = found else { continue };
                                    let classes = format!("{many} × {others}");
                                    push_pair(&mut pairs, face, &mut seen, first, second, value_of(record.value_record1()), &classes);
                                }
                            }
                        }
                    }
                }
            }
            Ok(PositionSubtables::MarkToBase(tables)) => {
                for table in tables.iter().take(1_000).flatten() {
                    let (Ok(mark_array), Ok(base_array)) = (table.mark_array(), table.base_array()) else { continue };
                    let examples = one_of_each(face, &mark_array, covered(face, table.mark_coverage()));
                    let data = base_array.offset_data();
                    for (base, record) in covered(face, table.base_coverage()).into_iter().zip(base_array.base_records().iter()) {
                        let Ok(record) = record else { continue };
                        let anchors = record.base_anchors(data);
                        for (class, mark, own) in &examples {
                            if !face.spend(1) {
                                break;
                            }
                            let Some(at) = anchors.get(usize::from(*class)).and_then(|a| anchor(a)) else { continue };
                            marked(face, &mut marks, base, *mark, at, *own, &mut joined);
                        }
                    }
                }
            }
            Ok(PositionSubtables::MarkToMark(tables)) => {
                for table in tables.iter().take(1_000).flatten() {
                    let (Ok(mark_array), Ok(base_array)) = (table.mark1_array(), table.mark2_array()) else { continue };
                    let examples = one_of_each(face, &mark_array, covered(face, table.mark1_coverage()));
                    let data = base_array.offset_data();
                    for (base, record) in covered(face, table.mark2_coverage()).into_iter().zip(base_array.mark2_records().iter()) {
                        let Ok(record) = record else { continue };
                        let anchors = record.mark2_anchors(data);
                        for (class, mark, own) in &examples {
                            if !face.spend(1) {
                                break;
                            }
                            let Some(at) = anchors.get(usize::from(*class)).and_then(|a| anchor(a)) else { continue };
                            marked(face, &mut marks, base, *mark, at, *own, &mut joined);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // Pairs with a glyph that draws nothing, such as the space, follow those a person can see.
    pairs.items.sort_by_key(|item| item.entry.pics.iter().flat_map(|pic| &pic.glyphs).any(|placed| face.drawn(placed.gid).0.is_empty()));
    pairs.capped |= marks.capped;
    for item in marks.items {
        pairs.push(item.key, item.label, item.tag, item.entry);
    }
    Ok(pairs)
}

/// The first mark of each mark class, with its anchor.
fn one_of_each(face: &Face<'_>, array: &skrifa::raw::tables::gpos::MarkArray<'_>, coverage: Vec<u32>) -> Vec<(u16, u32, (f64, f64))> {
    let mut out: Vec<(u16, u32, (f64, f64))> = Vec::new();
    let data = array.offset_data();
    for (mark, record) in coverage.into_iter().zip(array.mark_records()) {
        if !face.spend(1) || out.len() >= 64 {
            break;
        }
        let class = record.mark_class();
        if out.iter().any(|one| one.0 == class) {
            continue;
        }
        if let Some(own) = anchor(record.mark_anchor(data)) {
            out.push((class, mark, own));
        }
    }
    out
}

/// The glyphs and the value of one record of `kern`: "hyphen (16) A (36) -45", or "16 36 -45" without names.
fn kern_pair(said: &str) -> Option<(u32, u32, i16)> {
    let (glyphs, value) = said.rsplit_once(' ')?;
    let numbered = glyphs.contains('(');
    let mut gids = glyphs.split(' ').filter_map(|word| {
        let word = if numbered { word.strip_prefix('(')?.strip_suffix(')')? } else { word };
        word.parse().ok()
    });
    Some((gids.next()?, gids.next()?, value.parse().ok()?))
}

/// The pairs of the old `kern` table, as `tables.show` reads them: each of `kernPairs` says the two glyphs, with
/// their numbers in parentheses after names, and the value.
pub(super) fn kern(face: &Face<'_>) -> std::result::Result<View, String> {
    let root = face.shown("kern", 6)?;
    let mut view = View::new("tiles");
    let mut seen = HashSet::new();
    let mut stack = vec![&root];
    while let Some(node) = stack.pop() {
        if !face.spend(1) {
            view.capped = true;
            break;
        }
        if node.name == "kernPairs" {
            for said in node.children.iter().filter_map(|pair| pair.value.as_deref()) {
                let Some((left, right, value)) = kern_pair(said) else { continue };
                if !face.spend(1) {
                    view.capped = true;
                    break;
                }
                push_pair(&mut view, face, &mut seen, left, right, value, "");
            }
            continue;
        }
        stack.extend(node.children.iter().rev());
    }
    if view.items.is_empty() {
        view.kind = "raw";
    }
    Ok(view)
}

pub(super) fn classes(face: &Face<'_>) -> std::result::Result<View, String> {
    let gdef = face.font.gdef().map_err(read_error)?;
    let mut view = View::new("rows");
    let Some(class) = gdef.glyph_class_def() else { return Ok(View::new("raw")) };
    let class = class.map_err(read_error)?;
    let mut members: [Vec<u32>; 4] = Default::default();
    for gid in 0..face.glyphs.min(65_536) {
        let value = class.get(skrifa::raw::types::GlyphId16::new(gid as u16));
        if let Some(list) = usize::from(value).checked_sub(1).and_then(|at| members.get_mut(at)) {
            list.push(gid);
        }
    }
    for (name, list) in ["Letters", "Ligatures", "Marks", "Components"].into_iter().zip(members) {
        if list.is_empty() {
            continue;
        }
        let most = if face.open.contains(name) { LONG } else { SHORT };
        let pics: Vec<Pic> = list.iter().take(most).map(|gid| face.seen(&[*gid])).collect();
        let more = list.len().saturating_sub(pics.len());
        view.push(name, name, "", Entry { pics, more, ..Entry::default() });
    }
    Ok(view)
}
