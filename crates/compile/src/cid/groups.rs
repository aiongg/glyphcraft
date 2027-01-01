//! Hint values by script: which group a glyph is in, the zones and stems its group has, and the sub-fonts of the export made of
//! them. A group without edited values ([`glyphcraft_model::hint_groups`]) gets values measured on its glyphs.

use std::collections::{BTreeMap, HashMap};

use glyphcraft_autohint::report::report_stems;
use glyphcraft_autohint::{FdDict, HintInput, Options};
use glyphcraft_cff::cid::FontDict;
use glyphcraft_cff::{Number, PrivateDict, Widths};
use glyphcraft_geom::{BezPath, PathEl, Point, Shape};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::hint_groups::{GroupValues, ScriptGroup, edited};
use glyphcraft_model::{AlignmentZone, Font, Resolved, ResolvedGlyph};

use super::{CidPlan, made_from};
use crate::cff_hints::autohint_dict;
use crate::ot_round;
use crate::outline::Prepared;

/// Glyphs of a group whose stems are measured, spread over the group.
const MEASURED: usize = 160;
/// Most zones a Private DICT holds: above the baseline, and below it with the baseline's.
const MAX_TOPS: usize = 6;
const MAX_BOTTOMS: usize = 6;
/// Most stem widths of a direction.
const MAX_STEMS: usize = 2;
/// The tallest zone, in units: with the usual BlueScale, 0.039625, a zone has to stay under 25.2.
const MAX_ZONE: i64 = 25;
/// The least share of the tops, and of the bottoms, that a zone holds, in percent: few letters have descenders.
const TOP_SHARE: usize = 8;
const BOTTOM_SHARE: usize = 4;

/// The group of a glyph: by its own characters, else by those of the glyph its name starts with, else by what the glyph data
/// says of the name.
fn group(name: &str, codes: &[u32], codes_of: &HashMap<&str, &[u32]>, data: Option<&GlyphData>) -> ScriptGroup {
    if let Some(code) = codes.first() {
        return ScriptGroup::of_code(*code);
    }
    let base = name.split_once('.').map_or(name, |(base, _)| base);
    let part = base.split('_').next().unwrap_or(base);
    for other in [base, part] {
        if let Some(code) = codes_of.get(other).and_then(|codes| codes.first()) {
            return ScriptGroup::of_code(*code);
        }
    }
    data.and_then(|data| data.lookup(name, &[]).script.map(|script| ScriptGroup::of_script(&script.value))).unwrap_or(ScriptGroup::Other)
}

/// The groups that `glyphs` (name and code points) are in, and the index of each glyph's group among them.
pub fn of<'g>(glyphs: impl Iterator<Item = (&'g str, &'g [u32])>, data: Option<&GlyphData>) -> (Vec<ScriptGroup>, Vec<usize>) {
    let glyphs: Vec<(&str, &[u32])> = glyphs.collect();
    let mut codes_of: HashMap<&str, &[u32]> = HashMap::with_capacity(glyphs.len());
    for (name, codes) in &glyphs {
        codes_of.entry(name).or_insert(codes);
    }
    let of_glyph: Vec<Option<ScriptGroup>> =
        glyphs.iter().map(|(name, codes)| (*name != crate::order::NOTDEF).then(|| group(name, codes, &codes_of, data))).collect();
    let mut there: Vec<ScriptGroup> = ScriptGroup::ALL.into_iter().filter(|group| of_glyph.contains(&Some(*group))).collect();
    if there.is_empty() {
        there.push(ScriptGroup::Other);
    }
    let at = |group: ScriptGroup| there.iter().position(|other| *other == group);
    let other = at(ScriptGroup::Other).unwrap_or(0);
    let index = of_glyph.iter().map(|group| group.and_then(at).unwrap_or(other)).collect();
    (there, index)
}

/// How many glyphs have each value, `step` the most that values of one cluster lie apart and the least that two clusters do:
/// the clusters of at least `least` glyphs, the largest first, each as its lowest and highest value with a tenth of its
/// glyphs, and its most frequent one.
fn clusters(mut counts: BTreeMap<i64, usize>, step: i64, least: usize, most: usize) -> Vec<(i64, i64, i64)> {
    let mut out: Vec<(i64, i64, i64)> = Vec::new();
    while out.len() < most {
        let sum = |from: i64| counts.range(from..=from + step).map(|(_, count)| *count).sum::<usize>();
        // Of two that hold as many, the one that starts higher is the narrower one.
        let Some((from, total)) = counts.keys().map(|from| (*from, sum(*from))).max_by_key(|(from, total)| (*total, *from)) else { break };
        if total < least.max(1) {
            break;
        }
        let inside: Vec<(i64, usize)> =
            counts.range(from..=from + step).filter(|(_, count)| **count * 10 >= total).map(|(at, count)| (*at, *count)).collect();
        let (Some((low, _)), Some((high, _))) = (inside.first().copied(), inside.last().copied()) else { break };
        let usual = inside.iter().max_by_key(|(_, count)| *count).map_or(low, |(at, _)| *at);
        counts.retain(|at, _| *at < low - step || *at > high + step);
        out.push((low, high, usual));
    }
    out
}

/// The alignment zones that the tops and bottoms of glyphs suggest: where enough of them end at the same height, the flat ones
/// at the position and the round ones up to a zone's height beyond it.
fn zones(extents: &[(f64, f64)], em: f64) -> Vec<AlignmentZone> {
    let least = |share: usize| (extents.len() * share).div_ceil(100).max(2);
    let mut tops: BTreeMap<i64, usize> = BTreeMap::new();
    let mut bottoms: BTreeMap<i64, usize> = BTreeMap::new();
    for (bottom, top) in extents {
        // Bottoms and tops in parts of the em of their own, so that no zone of one runs into a zone of the other.
        if *bottom < em * 0.1 {
            *bottoms.entry(ot_round(*bottom) as i64).or_default() += 1;
        }
        if *top > em * 0.2 {
            *tops.entry(ot_round(*top) as i64).or_default() += 1;
        }
    }
    let step = (ot_round(em * 0.02) as i64).clamp(2, MAX_ZONE - 1);
    let bottom = clusters(bottoms, step, least(BOTTOM_SHARE), MAX_BOTTOMS).into_iter();
    let top = clusters(tops, step, least(TOP_SHARE), MAX_TOPS).into_iter();
    let mut out: Vec<AlignmentZone> = bottom
        .map(|(low, high, _)| AlignmentZone { pos: high as f64, size: -((high - low).max(1) as f64) })
        .chain(top.map(|(low, high, _)| AlignmentZone { pos: low as f64, size: (high - low).max(1) as f64 }))
        .collect();
    out.sort_by(|a, b| b.pos.total_cmp(&a.pos));
    out
}

/// The closed contours of `path`, quadratic segments raised to cubics (the autohinter reads cubic outlines only).
pub fn closed_cubic_contours(path: &BezPath) -> Vec<BezPath> {
    let mut out = Vec::new();
    let mut current: Vec<PathEl> = Vec::new();
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                current.clear();
                current.push(PathEl::MoveTo(p));
                (start, last) = (p, p);
            }
            PathEl::LineTo(p) => {
                current.push(PathEl::LineTo(p));
                last = p;
            }
            PathEl::QuadTo(q, p) => {
                current.push(PathEl::CurveTo(last.lerp(q, 2.0 / 3.0), p.lerp(q, 2.0 / 3.0), p));
                last = p;
            }
            PathEl::CurveTo(a, b, p) => {
                current.push(PathEl::CurveTo(a, b, p));
                last = p;
            }
            PathEl::ClosePath => {
                if current.len() > 1 {
                    current.push(PathEl::ClosePath);
                    out.push(BezPath::from_vec(std::mem::take(&mut current)));
                }
                current.clear();
                last = start;
            }
        }
    }
    out
}

/// Width → how many stems of `glyphs` have it, horizontal and vertical. A glyph that cannot be measured is left out.
fn stems_of(glyphs: &[(&str, Vec<BezPath>)], dict: &FdDict, curved: bool) -> [BTreeMap<i64, usize>; 2] {
    let options = Options { report_all_stems: curved, ..Options::default() };
    let one = |_: &mut (), _: usize, (name, contours): &(&str, Vec<BezPath>)| -> Result<_, ()> {
        let input = HintInput { name: *name, contours, without_overlap: None, dict, options: &options };
        Ok(report_stems(std::slice::from_ref(&input)).ok())
    };
    let mut out = [BTreeMap::new(), BTreeMap::new()];
    for report in glyphcraft_geom::parallel::map(glyphs, || (), one).unwrap_or_default().into_iter().flatten() {
        for (counts, rows) in out.iter_mut().zip([report.h, report.v]) {
            for row in rows.iter().filter(|row| row.width > 0.0) {
                *counts.entry(row.width as i64).or_default() += row.count;
            }
        }
    }
    out
}

/// The lowest and the highest point of each glyph that is drawn.
pub(super) fn extents(glyphs: &[(&str, &BezPath)]) -> Vec<(f64, f64)> {
    let drawn = glyphs.iter().filter(|(_, path)| !path.elements().is_empty()).map(|(_, path)| path.bounding_box());
    drawn.filter(|b| b.y0.is_finite() && b.y1.is_finite()).map(|b| (b.y0, b.y1)).collect()
}

/// The zones and stems of a group, measured on its glyphs: name and outline, in the order of the font. Glyphs that fill a
/// square have stems only: where many of their strokes end is the edge of the face and no line that the eye follows. Latin
/// has the zones of the master, `own`, where there are any.
pub fn measure(group: ScriptGroup, glyphs: &[(&str, &BezPath)], own: &[AlignmentZone], em: f64) -> GroupValues {
    let drawn: Vec<(&str, &BezPath)> = glyphs.iter().filter(|(_, path)| !path.elements().is_empty()).copied().collect();
    let zones = match group {
        group if group.is_square() => Vec::new(),
        ScriptGroup::Latin if !own.is_empty() => own.to_vec(),
        _ => zones(&extents(glyphs), em),
    };
    let mut out = GroupValues { zones, ..GroupValues::default() };
    let every = drawn.len().div_ceil(MEASURED).max(1);
    let some: Vec<(&str, Vec<BezPath>)> = drawn.iter().step_by(every).map(|(name, path)| (*name, closed_cubic_contours(path))).collect();
    let Some(dict) = autohint_dict(&PrivateDict::default(), em, "", &mut Vec::new()) else { return out };
    let step = (ot_round(em * 0.006) as i64).max(1);
    let usual = |counts: &BTreeMap<i64, usize>| -> Vec<f64> {
        // A width above a fifth of the em is the distance of two edges that are no stem.
        let counts: BTreeMap<i64, usize> = counts.iter().filter(|(width, _)| (**width as f64) < em * 0.2).map(|(w, c)| (*w, *c)).collect();
        let total: usize = counts.values().sum();
        clusters(counts, step, (total / 5).max(1), MAX_STEMS).into_iter().map(|(_, _, usual)| usual as f64).collect()
    };
    let [h, v] = stems_of(&some, &dict, false);
    (out.stems_h, out.stems_v) = (usual(&h), usual(&v));
    if out.stems_h.is_empty() || out.stems_v.is_empty() {
        // Letters drawn with a brush have no straight stems.
        let [h, v] = stems_of(&some, &dict, true);
        for (stems, counts) in [(&mut out.stems_h, h), (&mut out.stems_v, v)] {
            if stems.is_empty() {
                *stems = usual(&counts);
            }
        }
    }
    out
}

/// The Private DICT of a group with `values`; what they leave open is as in `base`, the font's.
/// `extents` are those of its glyphs.
pub(super) fn private(group: ScriptGroup, values: &GroupValues, base: &PrivateDict, extents: &[(f64, f64)], em: f64) -> PrivateDict {
    let int = |v: f64| Number::Int(ot_round(v) as i64);
    let edges = |zone: &AlignmentZone| (zone.pos.min(zone.pos + zone.size), zone.pos.max(zone.pos + zone.size));
    let (mut below, mut above): (Vec<(f64, f64)>, Vec<(f64, f64)>) = (Vec::new(), Vec::new());
    for zone in values.zones.iter().filter(|zone| zone.size != 0.0) {
        if zone.size < 0.0 || zone.pos == 0.0 { below.push(edges(zone)) } else { above.push(edges(zone)) }
    }
    let up = |list: &mut Vec<(f64, f64)>| {
        list.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        list.dedup();
    };
    up(&mut below);
    up(&mut above);
    // BlueValues starts with the zone of the baseline: the highest of the lower ones. Rasterisers want one at either end, so
    // a group without zones states two that no glyph reaches.
    let (low, high) = extents.iter().fold((0.0, em), |(low, high): (f64, f64), (bottom, top)| (low.min(*bottom), high.max(*top)));
    let out_of_reach = |at: f64| (ot_round(at), ot_round(at));
    let baseline = below.pop().unwrap_or_else(|| out_of_reach((low - em * 0.05).min(em * -0.25)));
    if above.is_empty() {
        above.push(out_of_reach(high + em * 0.1));
    }
    above.truncate(MAX_TOPS);
    below.truncate(MAX_BOTTOMS - 1);
    let tallest = above.iter().chain(&below).chain([&baseline]).map(|(low, high)| high - low).fold(0.0, f64::max);
    let list = |zones: &mut dyn Iterator<Item = &(f64, f64)>| zones.flat_map(|(low, high)| [int(*low), int(*high)]).collect::<Vec<Number>>();
    let mut out = base.clone();
    out.blue_values = list(&mut [baseline].iter().chain(&above));
    out.other_blues = list(&mut below.iter());
    (out.family_blues, out.family_other_blues) = (Vec::new(), Vec::new());
    if tallest > MAX_ZONE as f64 {
        out.blue_scale = Number::Real(ot_round(0.99 / tallest * 1e6) / 1e6);
    }
    let (h, v) = match (values.stems_h.is_empty(), values.stems_v.is_empty()) {
        (false, true) => (&values.stems_h, &values.stems_h),
        (true, false) => (&values.stems_v, &values.stems_v),
        _ => (&values.stems_h, &values.stems_v),
    };
    if let (Some(first_h), Some(first_v)) = (h.first(), v.first()) {
        (out.std_hw, out.std_vw) = (Some(int(*first_h)), Some(int(*first_v)));
        let snap = |stems: &[f64]| {
            let mut stems: Vec<i64> = stems.iter().take(12).map(|w| ot_round(*w) as i64).collect();
            stems.sort_unstable();
            stems.dedup();
            stems.into_iter().map(Number::Int).collect::<Vec<Number>>()
        };
        (out.stem_snap_h, out.stem_snap_v) = (snap(h), snap(v));
    }
    out.language_group = Number::Int(i64::from(group.is_square()));
    out
}

/// The sub-fonts of a plan with hint values by script, in the order of its groups.
pub(super) fn dicts(
    plan: &CidPlan,
    source: Option<&Font>,
    font: &Resolved,
    name: &str,
    base: &PrivateDict,
    order: &[ResolvedGlyph],
    outlines: &[Prepared],
) -> Vec<FontDict> {
    let em = f64::from(font.units_per_em);
    let master = source.and_then(|source| source.master(&font.master).ok());
    let mut glyphs: Vec<Vec<(&str, &BezPath)>> = vec![Vec::new(); plan.groups.len()];
    for (glyph, outline) in order.iter().zip(outlines) {
        let Prepared::Simple(path) = outline else { continue };
        // A colour layer is part of a glyph.
        if glyph.name == crate::order::NOTDEF || made_from(&glyph.name).is_some() {
            continue;
        }
        if let Some(list) = plan.fds.get(&glyph.name).and_then(|at| glyphs.get_mut(*at)) {
            list.push((&glyph.name, path));
        }
    }
    let room = glyphcraft_model::cid::MAX_FONT_NAME.saturating_sub(8);
    let short: String = name.chars().take(room).collect();
    plan.groups
        .iter()
        .zip(&glyphs)
        .map(|(group, glyphs)| {
            let values = master.and_then(|master| edited(master, *group)).unwrap_or_else(|| measure(*group, glyphs, &font.zones, em));
            FontDict {
                name: format!("{short}-{}", group.name()),
                private: private(*group, &values, base, &extents(glyphs), em),
                widths: Widths::Optimise,
            }
        })
        .collect()
}
