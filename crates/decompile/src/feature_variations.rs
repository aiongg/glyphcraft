//! `GSUB` feature variations opened as alternate layers.
//!
//! Rows: `variable-ttf.open`, `cff2.open`, `alternateLayer.variableExport`.
//!
//! A variable export turns each alternate layer set of a glyph into a glyph of its own and
//! switches to it through `GSUB` feature variations (`glyphcraft_compile::var::featvar`). Opening
//! the font undoes that where it can:
//!
//! - A record converts when every condition is an axis range on an axis of the font, at least one
//!   condition narrows the space, and every lookup of its substituted features that the feature
//!   list itself does not use is a single substitution.
//! - A substitute glyph `g'` converts when it has no code point, is reached from one glyph `g`
//!   only, is no glyph's substitute source, and no glyph that stays uses it as a component. The
//!   records that substitute it must together be one box, narrower than the designspace, in which no
//!   earlier record takes precedence: a rule with two separate ranges stays code. The
//!   feature code made from the layout tables must not name it outside those lookups either
//!   ([`crate::fea`] drops a record from the plan when it does, and the record stays code with
//!   the usual note).
//! - The substitution holds in one box: at every location the first record that applies
//!   substitutes `g'` for `g` exactly when the location is in the box around the regions of the
//!   records that do. A substitution that holds in two separate regions stays code.
//! - `g` gets, per master layer of `g'`, a copy of it as an alternate layer of the same master.
//!   Its axis ranges are the box around the regions of the records that substitute `g'` for `g`
//!   (the overlay of `featvar` cuts one range into several records; the box gives it back),
//!   turned from normalized into design coordinates as [`crate::variable`] places masters: a
//!   bound at the end of an axis is left open. Components naming a converted glyph name its
//!   parent instead, as the export switches them back.
//! - `g'` is removed, with its kerning pairs and its name in the recorded glyph order. The
//!   lookups are not written as feature code. When the records substitute under features other
//!   than `rvrn`, the Feature for Feature Variations parameter names them.
//!
//! Input is untrusted: at most [`MAX_RECORDS`] records and [`MAX_WORK`] coverage entries and
//! lookups are read; a font past either opens with its feature variations as they were.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::plist::{Str, Value};
use glyphcraft_model::{AxisRule, Family, Font, Layer, Shape};
use skrifa::raw::tables::gsub::{Gsub, SingleSubst, SubstitutionSubtables};
use skrifa::raw::tables::layout::{Condition, FeatureVariationRecord, FeatureVariations};
use skrifa::raw::{FontRef, TableProvider};

use crate::Decompiled;

/// Most feature variation records read.
pub const MAX_RECORDS: usize = 4_096;
/// Most lookups, subtables and coverage entries read across every record.
pub const MAX_WORK: usize = 2_000_000;
/// Most steps spent checking which records convert; past it none does.
const MAX_CHECKS: usize = 100_000_000;
/// Normalized ranges narrower than this between two records' bounds are rounding, not a gap.
const SLIVER: f64 = 2.0 / 16_384.0;
/// The feature the export switches alternate layers with when the font names none.
const DEFAULT_FEATURE: &str = "rvrn";
/// The font parameter naming the features for feature variations.
const FEATURE_PARAMETER: &str = "Feature for Feature Variations";

/// One record that converts.
#[derive(Clone, Debug)]
struct Record {
    /// Per axis, the normalized range the record holds in.
    region: Vec<(f64, f64)>,
    /// The tags of the features it substitutes.
    tags: BTreeSet<String>,
    /// `(g, g')` by glyph id.
    pairs: Vec<(u16, u16)>,
    /// The lookups it adds to its features.
    lookups: BTreeSet<u16>,
}

/// The `GSUB` feature variations an opened font turns into alternate layers.
#[derive(Debug, Default)]
pub struct Alternates {
    records: Vec<Record>,
    /// Lookups records that stay use; always written.
    kept_lookups: BTreeSet<u16>,
    /// How many records the table has.
    total: usize,
}

impl Alternates {
    pub(crate) fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// How many records convert.
    pub(crate) fn len(&self) -> usize {
        self.records.len()
    }

    /// How many substitutions the records that convert have.
    pub(crate) fn pairs(&self) -> usize {
        self.records.iter().map(|r| r.pairs.len()).sum()
    }

    /// Every record of the table converts.
    pub(crate) fn complete(&self) -> bool {
        !self.records.is_empty() && self.records.len() == self.total
    }

    /// The lookups that are not written as feature code.
    pub(crate) fn lookups(&self) -> BTreeSet<u16> {
        self.records.iter().flat_map(|r| r.lookups.iter().copied()).filter(|l| !self.kept_lookups.contains(l)).collect()
    }

    /// The substitute glyphs that are removed.
    pub(crate) fn glyphs(&self) -> HashSet<u16> {
        self.records.iter().flat_map(|r| r.pairs.iter().map(|(_, alt)| *alt)).collect()
    }

    /// Keeps as they are the records that substitute any of `glyphs`.
    pub(crate) fn keep(&mut self, glyphs: &HashSet<u16>) {
        let (stay, convert): (Vec<Record>, Vec<Record>) =
            std::mem::take(&mut self.records).into_iter().partition(|r| r.pairs.iter().any(|(_, alt)| glyphs.contains(alt)));
        for r in stay {
            self.kept_lookups.extend(r.lookups);
        }
        self.records = convert;
    }

    /// Converts nothing.
    pub(crate) fn clear(&mut self) {
        let glyphs = self.glyphs();
        self.keep(&glyphs);
    }
}

/// The records of `font`'s `GSUB` feature variations that convert, for the opened font `d`.
pub fn plan(font: &FontRef, d: &Decompiled) -> Alternates {
    let mut out = Alternates::default();
    let axes: Vec<(f64, f64, f64)> = d.font.axes.iter().filter_map(|a| a.range.as_ref().map(|r| (r.minimum, r.default, r.maximum))).collect();
    let count = font.maxp().map(|m| usize::from(m.num_glyphs())).unwrap_or(0);
    if axes.is_empty() || axes.len() != d.font.axes.len() || d.font.glyphs.len() != count {
        return out;
    }
    let Ok(gsub) = font.gsub() else { return out };
    let Some(Ok(fv)) = gsub.feature_variations() else { return out };
    let records = fv.feature_variation_records();
    out.total = records.len();
    if records.len() > MAX_RECORDS {
        return out;
    }
    // Lookups the feature list uses: the substituted features repeat them.
    let mut regular: BTreeSet<u16> = BTreeSet::new();
    let mut work = 0usize;
    if let Ok(list) = gsub.feature_list() {
        for r in list.feature_records() {
            let Ok(f) = r.feature(list.offset_data()) else { continue };
            work = work.saturating_add(f.lookup_list_indices().len());
            if work > MAX_WORK {
                return out;
            }
            regular.extend(f.lookup_list_indices().iter().map(|i| i.get()));
        }
    }
    let mut converts: Vec<Record> = Vec::new();
    for record in records {
        match read_record(&gsub, &fv, record, &regular, axes.len(), count, &mut work) {
            Read::Converts(r) => converts.push(r),
            Read::Stays(lookups) => out.kept_lookups.extend(lookups),
            Read::TooMuch => return Alternates { total: out.total, ..Alternates::default() },
        }
    }
    let uneven = outside_one_box(&converts);
    out.records = converts;
    if !uneven.is_empty() {
        out.keep(&uneven);
    }

    // Glyph checks, repeated until no record drops: a record that stays keeps its substitute
    // glyphs, and the components they use, as glyphs.
    let glyphs = d.font.glyphs.as_arcs();
    let index: HashMap<&str, u16> = glyphs.iter().enumerate().filter_map(|(i, g)| Some((g.name.as_str(), u16::try_from(i).ok()?))).collect();
    let substitutes = out.glyphs();
    // Which glyph uses which substitute glyph as a component, once each.
    let mut uses: HashSet<(usize, u16)> = HashSet::new();
    for (i, g) in glyphs.iter().enumerate() {
        for s in g.layers.iter().flat_map(|l| &l.shapes) {
            if let Shape::Component(c) = s
                && let Some(id) = index.get(c.glyph.as_str()).filter(|id| substitutes.contains(*id))
            {
                uses.insert((i, *id));
            }
        }
    }
    let mut checks = MAX_CHECKS;
    for _ in 0..=out.records.len() {
        let pairs: usize = out.records.iter().map(|r| r.pairs.len()).sum();
        let Some(left) = checks.checked_sub(pairs.saturating_add(uses.len())) else {
            out.clear();
            return out;
        };
        checks = left;
        let mut parent: HashMap<u16, u16> = HashMap::new();
        let mut bad: HashSet<u16> = HashSet::new();
        let sources: HashSet<u16> = out.records.iter().flat_map(|r| r.pairs.iter().map(|(g, _)| *g)).collect();
        for (g, alt) in out.records.iter().flat_map(|r| r.pairs.iter().copied()) {
            let encoded = glyphs.get(usize::from(alt)).is_none_or(|x| !x.unicodes.is_empty());
            if alt == 0 || alt == g || encoded || sources.contains(&alt) || parent.insert(alt, g).is_some_and(|p| p != g) {
                bad.insert(alt);
            }
        }
        let alts: HashSet<u16> = parent.keys().copied().collect();
        for (user, used) in &uses {
            if alts.contains(used) && !u16::try_from(*user).is_ok_and(|i| alts.contains(&i)) {
                bad.insert(*used);
            }
        }
        // The records of each substitute glyph; glyphs of the same records are checked once.
        let mut records_of: BTreeMap<u16, BTreeSet<usize>> = BTreeMap::new();
        for (i, r) in out.records.iter().enumerate() {
            for (_, alt) in &r.pairs {
                records_of.entry(*alt).or_default().insert(i);
            }
        }
        let mut one_box: HashMap<BTreeSet<usize>, bool> = HashMap::new();
        for (alt, with) in records_of {
            let holds = match one_box.get(&with) {
                Some(holds) => *holds,
                None => {
                    let holds = is_one_box(&out.records, &with, &mut checks);
                    one_box.insert(with, holds);
                    holds
                }
            };
            if !holds {
                bad.insert(alt);
            }
        }
        if bad.is_empty() {
            break;
        }
        out.keep(&bad);
    }
    out
}

/// Widens `bounds` to take in `region`.
fn widen(bounds: &mut [(f64, f64)], region: &[(f64, f64)]) {
    for (b, (lo, hi)) in bounds.iter_mut().zip(region) {
        b.0 = b.0.min(*lo);
        b.1 = b.1.max(*hi);
    }
}

/// Whether the records numbered `with` apply everywhere in the box around their regions, the
/// first record that holds at a location being the one applied, and that box is narrower than
/// the designspace. `checks` bounds the work; past it the answer is no.
fn is_one_box(records: &[Record], with: &BTreeSet<usize>, checks: &mut usize) -> bool {
    let mut regions = with.iter().filter_map(|i| records.get(*i)).map(|r| &r.region);
    let Some(mut bounds) = regions.next().cloned() else { return false };
    regions.for_each(|r| widen(&mut bounds, r));
    if bounds.iter().all(|(lo, hi)| *lo <= -1.0 && *hi >= 1.0) {
        return false;
    }
    // The bounds of every record cut the box into cells; one point inside each decides it.
    let middles: Vec<Vec<f64>> = bounds
        .iter()
        .enumerate()
        .map(|(axis, (lo, hi))| {
            let inner = records.iter().filter_map(|r| r.region.get(axis)).flat_map(|(a, b)| [*a, *b]).filter(|v| v > lo && v < hi);
            let mut cuts: Vec<f64> = inner.chain([*lo, *hi]).collect();
            cuts.sort_by(f64::total_cmp);
            let cells: Vec<f64> = cuts.iter().zip(cuts.iter().skip(1)).filter(|(a, b)| *b - *a > SLIVER).map(|(a, b)| (a + b) / 2.0).collect();
            if cells.is_empty() { vec![(lo + hi) / 2.0] } else { cells }
        })
        .collect();
    let cells = middles.iter().fold(1usize, |n, m| n.saturating_mul(m.len()));
    let Some(left) = checks.checked_sub(cells.saturating_mul(records.len())) else { return false };
    *checks = left;
    (0..cells).all(|cell| {
        let mut rest = cell;
        let point: Vec<f64> = middles
            .iter()
            .map(|m| {
                let at = rest.checked_rem(m.len()).unwrap_or(0);
                rest = rest.checked_div(m.len()).unwrap_or(0);
                m.get(at).copied().unwrap_or(0.0)
            })
            .collect();
        let first = records.iter().position(|r| r.region.iter().zip(&point).all(|((lo, hi), v)| lo <= v && v <= hi));
        first.is_some_and(|i| with.contains(&i))
    })
}

/// The substitute glyphs of `records` (in the table's order, the first that applies being the one
/// used) whose substitution does not hold in exactly the box around its records' regions. The
/// space is cut at every bound the records have, and one location inside each cell is looked at;
/// when that is more than [`MAX_WORK`] looks, no substitution is known to hold in a box.
fn outside_one_box(records: &[Record]) -> HashSet<u16> {
    let mut boxes: BTreeMap<(u16, u16), Vec<(f64, f64)>> = BTreeMap::new();
    for r in records {
        for pair in &r.pairs {
            for (b, (lo, hi)) in boxes.entry(*pair).or_insert_with(|| r.region.clone()).iter_mut().zip(&r.region) {
                *b = (b.0.min(*lo), b.1.max(*hi));
            }
        }
    }
    let all = || boxes.keys().map(|(_, alt)| *alt).collect::<HashSet<u16>>();
    // Per axis, the middle of each cell; cells one F2Dot14 step wide are seams between records.
    let axes = records.first().map_or(0, |r| r.region.len());
    let mut middles: Vec<Vec<f64>> = Vec::with_capacity(axes);
    let mut cells = 1usize;
    for axis in 0..axes {
        let mut bounds: Vec<f64> = records.iter().filter_map(|r| r.region.get(axis)).flat_map(|(lo, hi)| [*lo, *hi]).chain([-1.0, 1.0]).collect();
        bounds.sort_by(f64::total_cmp);
        bounds.dedup();
        let inner: Vec<f64> =
            bounds.iter().zip(bounds.iter().skip(1)).filter(|(a, b)| *b - *a > 2.0 / 16_384.0).map(|(a, b)| (a + b) / 2.0).collect();
        cells = cells.saturating_mul(inner.len().max(1));
        middles.push(inner);
    }
    if cells.saturating_mul(records.len().saturating_mul(axes.max(1)).saturating_add(boxes.len())) > MAX_WORK {
        return all();
    }
    let within = |at: &[f64], region: &[(f64, f64)]| at.iter().zip(region).all(|(v, (lo, hi))| lo <= v && v <= hi);
    let mut uneven = HashSet::new();
    for cell in 0..cells {
        let mut rest = cell;
        let at: Vec<f64> = middles
            .iter()
            .map(|m| {
                let n = m.len().max(1);
                let v = m.get(rest % n).copied().unwrap_or(0.0);
                rest /= n;
                v
            })
            .collect();
        let applied: HashSet<(u16, u16)> =
            records.iter().find(|r| within(&at, &r.region)).map(|r| r.pairs.iter().copied().collect()).unwrap_or_default();
        for (pair, region) in &boxes {
            if within(&at, region) != applied.contains(pair) {
                uneven.insert(pair.1);
            }
        }
    }
    uneven
}

enum Read {
    Converts(Record),
    /// The lookups the record adds, which stay feature code.
    Stays(BTreeSet<u16>),
    TooMuch,
}

#[allow(clippy::too_many_arguments)]
fn read_record(
    gsub: &Gsub,
    fv: &FeatureVariations,
    record: &FeatureVariationRecord,
    regular: &BTreeSet<u16>,
    axis_count: usize,
    glyph_count: usize,
    work: &mut usize,
) -> Read {
    let mut lookups: BTreeSet<u16> = BTreeSet::new();
    let mut tags: BTreeSet<String> = BTreeSet::new();
    let features = gsub.feature_list().ok();
    if let Some(Ok(subst)) = record.feature_table_substitution(fv.offset_data()) {
        for s in subst.substitutions() {
            let Ok(alt) = s.alternate_feature(subst.offset_data()) else { continue };
            *work = work.saturating_add(alt.lookup_list_indices().len());
            if *work > MAX_WORK {
                return Read::TooMuch;
            }
            lookups.extend(alt.lookup_list_indices().iter().map(|i| i.get()).filter(|i| !regular.contains(i)));
            if let Some(tag) = features.as_ref().and_then(|l| l.feature_records().get(usize::from(s.feature_index()))) {
                tags.insert(tag.feature_tag().to_string());
            }
        }
    }
    let mut region = vec![(-1.0, 1.0); axis_count];
    let mut narrows = false;
    let Some(Ok(set)) = record.condition_set(fv.offset_data()) else { return Read::Stays(lookups) };
    for c in set.conditions().iter() {
        *work = work.saturating_add(1);
        if *work > MAX_WORK {
            return Read::TooMuch;
        }
        let Ok(Condition::Format1AxisRange(r)) = c else { return Read::Stays(lookups) };
        let (lo, hi) = (r.filter_range_min_value().to_f32(), r.filter_range_max_value().to_f32());
        let Some(slot) = region.get_mut(usize::from(r.axis_index())) else { return Read::Stays(lookups) };
        let (lo, hi) = (f64::from(lo).max(slot.0), f64::from(hi).min(slot.1));
        if !(lo.is_finite() && hi.is_finite()) || lo > hi {
            return Read::Stays(lookups);
        }
        narrows |= lo > -1.0 || hi < 1.0;
        *slot = (lo, hi);
    }
    if !narrows || lookups.is_empty() {
        return Read::Stays(lookups);
    }
    let Ok(list) = gsub.lookup_list() else { return Read::Stays(lookups) };
    let mut pairs: Vec<(u16, u16)> = Vec::new();
    let mut covered: HashSet<u16> = HashSet::new();
    let wanted: Vec<u16> = lookups.iter().copied().collect();
    for li in wanted {
        let Ok(lookup) = list.lookups().get(usize::from(li)) else { return Read::Stays(lookups) };
        let Ok(SubstitutionSubtables::Single(subtables)) = lookup.subtables() else { return Read::Stays(lookups) };
        for sub in subtables.iter() {
            *work = work.saturating_add(1);
            let Ok(sub) = sub else { return Read::Stays(lookups) };
            // Ranges that overlap make a coverage list far longer than its table: one entry past the
            // limit is enough to stop at.
            let room = MAX_WORK.saturating_sub(*work).saturating_add(1);
            let read = match &sub {
                SingleSubst::Format1(f) => f.coverage().map(|cov| {
                    cov.iter()
                        .take(room)
                        .map(|g| (g.to_u16(), (i32::from(g.to_u16()) + i32::from(f.delta_glyph_id())).rem_euclid(65_536)))
                        .collect::<Vec<_>>()
                }),
                SingleSubst::Format2(f) => f.coverage().map(|cov| {
                    cov.iter().zip(f.substitute_glyph_ids()).take(room).map(|(g, to)| (g.to_u16(), i32::from(to.get().to_u16()))).collect::<Vec<_>>()
                }),
            };
            let Ok(read) = read else { return Read::Stays(lookups) };
            *work = work.saturating_add(read.len());
            if *work > MAX_WORK {
                return Read::TooMuch;
            }
            for (g, to) in read {
                let Ok(to) = u16::try_from(to) else { return Read::Stays(lookups) };
                if usize::from(g) >= glyph_count || usize::from(to) >= glyph_count {
                    return Read::Stays(lookups);
                }
                // The first subtable that covers a glyph is the one applied.
                if covered.insert(g) {
                    pairs.push((g, to));
                }
            }
        }
    }
    if pairs.is_empty() {
        return Read::Stays(lookups);
    }
    Read::Converts(Record { region, tags, pairs, lookups })
}

/// The design coordinate of normalized `n` on an axis `(minimum, default, maximum)`, as
/// [`crate::variable`] places masters.
fn design((min, default, max): (f64, f64, f64), n: f64) -> f64 {
    crate::variable::design_coordinate(min, default, max, n)
}

/// Carries out `plan` on the opened font `d`. A result the model refuses changes nothing but a
/// warning.
pub fn apply(plan: Alternates, d: &mut Decompiled) {
    if plan.is_empty() {
        return;
    }
    let names: Vec<String> = d.font.glyphs.iter().map(|g| g.name.clone()).collect();
    let name = |id: u16| names.get(usize::from(id)).cloned();
    let axes: Vec<(f64, f64, f64)> = d.font.axes.iter().filter_map(|a| a.range.as_ref().map(|r| (r.minimum, r.default, r.maximum))).collect();
    // Per substitute glyph, its parent and the box around its records' regions.
    let mut boxes: BTreeMap<u16, (u16, Vec<(f64, f64)>)> = BTreeMap::new();
    let mut tags: BTreeSet<String> = BTreeSet::new();
    for r in &plan.records {
        tags.extend(r.tags.iter().cloned());
        for (g, alt) in &r.pairs {
            let entry = boxes.entry(*alt).or_insert_with(|| (*g, r.region.clone()));
            widen(&mut entry.1, &r.region);
        }
    }
    let renames: HashMap<String, String> = boxes.iter().filter_map(|(alt, (g, _))| Some((name(*alt)?, name(*g)?))).collect();

    let mut font = d.font.clone();
    let mut converted: Vec<String> = Vec::new();
    let (mut left_out, mut rekerned) = (0usize, 0usize);
    // The layer ids of each parent glyph, which can get the layers of many substitute glyphs.
    let mut ids: HashMap<u16, HashSet<String>> = HashMap::new();
    for (alt, (g, region)) in &boxes {
        let (Some(alt_name), Some(g_name)) = (name(*alt), name(*g)) else { continue };
        let Some(source) = font.glyph(&alt_name).cloned() else { continue };
        let rules: Vec<AxisRule> = region
            .iter()
            .zip(&axes)
            .map(|((lo, hi), axis)| AxisRule { min: (*lo > -1.0).then(|| design(*axis, *lo)), max: (*hi < 1.0).then(|| design(*axis, *hi)) })
            .collect();
        let mut layers: Vec<Layer> = Vec::new();
        for l in &source.layers {
            if !l.is_master_layer() {
                left_out += 1;
                continue;
            }
            let mut layer = l.clone();
            layer.info.attrs.axis_rules = font.axes.at(rules.iter().copied());
            for s in &mut layer.shapes {
                if let Shape::Component(c) = s
                    && let Some(parent) = renames.get(&c.glyph)
                {
                    c.glyph = parent.clone();
                }
            }
            layers.push(layer);
        }
        let Ok(mut parent) = font.glyph_mut(&g_name) else { continue };
        rekerned += usize::from(parent.kern_groups != source.kern_groups);
        let taken = ids.entry(*g).or_insert_with(|| parent.layers.iter().map(|l| l.id.clone()).collect());
        for mut layer in layers {
            let mut n = parent.layers.len();
            layer.id = format!("{}.alt{n}", layer.master);
            while !taken.insert(layer.id.clone()) {
                n = n.saturating_add(1);
                layer.id = format!("{}.alt{n}", layer.master);
            }
            parent.layers.push(layer);
        }
        drop(parent);
        converted.push(alt_name);
    }
    for alt in &converted {
        // The glyph was found above.
        let _ = font.remove_glyph(alt);
    }
    let gone: HashSet<&str> = converted.iter().map(String::as_str).collect();
    forget_glyphs(&mut font, &gone);
    if tags.iter().any(|t| t != DEFAULT_FEATURE) {
        let list: Vec<&str> = tags.iter().map(String::as_str).collect();
        Arc::make_mut(&mut font.info).params.set(FEATURE_PARAMETER, Value::String(Str::new(list.join(", "))));
    }
    if let Err(e) = font.check() {
        d.warnings.push(format!("the GSUB feature variations could not be turned into alternate layers ({e}); they were left out"));
        return;
    }
    d.font = font;
    let shown: Vec<&str> = converted.iter().take(10).map(String::as_str).collect();
    d.warnings.push(format!(
        "{} {glyphs}: {}",
        converted.len(),
        shown.join(", "),
        glyphs = glyphcraft_model::noun(
            converted.len(),
            "glyph that only GSUB feature variations reach became alternate layers of the glyphs it replaces",
            "glyphs that only GSUB feature variations reach became alternate layers of the glyphs they replace"
        )
    ));
    if rekerned > 0 {
        d.warnings.push(format!("{rekerned} of them kerned unlike the glyph they replace; an export kerns them as that glyph"));
    }
    if left_out > 0 {
        d.warnings.push(format!(
            "{left_out} {layers} left out",
            layers = glyphcraft_model::noun(
                left_out,
                "intermediate layer of a glyph turned into alternate layers was",
                "intermediate layers of glyphs turned into alternate layers were"
            )
        ));
    }
}

/// Drops `gone`, glyphs already taken out of the document, from the kerning and from the glyph
/// order recorded at open time.
pub(crate) fn forget_glyphs(font: &mut Font, gone: &HashSet<&str>) {
    if !font.kerning.is_empty() {
        let kerning = Arc::make_mut(&mut font.kerning);
        for table in [&mut kerning.ltr, &mut kerning.rtl, &mut kerning.vertical] {
            for master in &mut table.0 {
                master.firsts.retain(|f| !gone.contains(f.first.as_str()));
                for f in &mut master.firsts {
                    f.seconds.retain(|(s, _)| !gone.contains(s.as_str()));
                }
                master.firsts.retain(|f| !f.seconds.is_empty());
            }
        }
    }
    let extra = Arc::make_mut(&mut font.extra);
    if let Some(Value::Array(mut params)) = extra.get(Family::Glyphs, "customParameters").cloned() {
        for p in &mut params.items {
            if let Value::Dict(d) = p
                && d.get("name").and_then(Value::as_str) == Some("glyphOrder")
                && let Some(Value::Array(mut order)) = d.get("value").cloned()
            {
                order.items.retain(|v| v.as_str().is_none_or(|n| !gone.contains(n)));
                d.insert("value", Value::Array(order));
            }
        }
        extra.insert(Family::Glyphs, "customParameters", Value::Array(params));
    }
}

#[cfg(test)]
#[path = "feature_variations_tests.rs"]
pub(crate) mod tests;
