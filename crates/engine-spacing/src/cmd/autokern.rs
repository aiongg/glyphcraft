//! Auto-kerning, Kern to Distance, group building, pair rules, vertical kerning. Rows:
//! `kerning.autoKern`, `kerning.kernToDistance`, `kerning.buildGroups`,
//! `kerning.removePairsByRule`, `kerning.verticalFromHorizontal`. Plan: `docs/plans/M13.md` § 3,
//! decision D11.
//!
//! # Measuring a pair
//! Pairs are in logical order. The glyphs stand in visual order (in right-to-left kerning the
//! second glyph stands left), the right one shifted by the left one's advance, without kerning.
//! A group side is measured on one member: the member named like the group, else its first
//! member in glyph order. Outlines are the measured ones (slanted back in an italic master), as
//! auto-spacing takes them.
//!
//! - The **closest approach** is the smallest horizontal distance between the two outlines at a
//!   height both reach: the minimum over rows at most one unit apart, refined between the
//!   neighbouring rows by a golden-section search on the outlines' exact crossings.
//!
//! # Auto Kern
//! In the module `auto`, with its own measure.
//!
//! # Build Kerning Groups
//! How far the sides of two glyphs differ is measured in `autokern/shapes.rs`. In glyph order each
//! glyph joins the group whose members all lie within `maxDifference` (the closest such group), else
//! starts one; only glyphs of the same kind are compared. A glyph that is built from another one with nothing but marks added
//! (`autokern/copies.rs`), or another one with a stroke through it that hardly reaches out on that side
//! (`autokern/strokes.rs`), is not compared and joins the group of that one.

pub mod auto;
pub mod built;
pub mod copies;
pub mod shapes;
pub mod similar;
pub mod strokes;

pub use self::auto::auto_kern;
pub use self::auto::default_round;
pub use self::copies::copy_of;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::{BezPath, Line, ParamCurve, ParamCurveExtrema, PathSeg, Point, Rect, Shape as _};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, KernGroups, KernWrite, MAX_COORDINATE, Master, MetricValue, glyph_props, metric};
use glyphcraft_spacing::kerning::pairs::stored_pairs;
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex, Position, Side, Step, Table, check_group_name, facing};
use glyphcraft_spacing::profile::{self, Band, SideProfile};
use glyphcraft_spacing::{self as spacing, SIDEBEARING_RANGE, metrics_source, round_half_up};
use serde_json::{Map, Value, json};

use super::autospace::{default_glyphs, master_ids, opt_in};
use super::kerning_group_edits::{Along, keep_own_values};
use super::shared::{MAX_KERN_VALUE, direction as any_direction};
use super::*;
use crate::params::{Params, TargetKind};
use shapes::{Candidate, Kind, Shapes, difference, tells_apart};

/// Most pairs one call measures or changes, over all its masters.
pub const MAX_PAIRS: usize = 1_000_000;
/// Most profile comparisons Build Kerning Groups makes for one side, counted once per master.
pub const MAX_GROUP_COMPARISONS: usize = 20_000_000;
/// Sampling step of the optical profiles by default, in units.
const DEFAULT_STEP: f64 = 5.0;
/// Clipping depth of Build Kerning Groups and of the glyphs with a similar side by default, as a share of the master's
/// x-height: past the serifs. At half of it a serif covers most of the depth, and H and X, or U and V, count as alike.
pub const GROUP_DEPTH_SHARE: f64 = 0.40;
/// How far the sides of two glyphs of one group may differ by default, as a share of the em.
pub const GROUP_DIFFERENCE: f64 = 0.015;
/// Largest `depthShare`, in x-heights.
const MAX_DEPTH_SHARE: f64 = 10.0;
/// Most rows of the fine profiles the closest approach samples.
const FINE_ROWS: f64 = 4_000.0;
/// Golden-section steps that refine the closest approach between two sampled rows.
const REFINE_STEPS: usize = 40;
/// The two bands: lowercase, then capitals and figures.
const LOWER: usize = 0;
const CAPS: usize = 1;

pub fn specs() -> Vec<CommandSpec> {
    let g: &'static [TargetKind] = &[TargetKind::Glyphs];
    vec![
        cmd!(
            "kerning.autoKern",
            "Auto Kern",
            ["Font", "Kerning"],
            None,
            "{pairs?: [[left, right]] (glyph names or \"@group\", logical order), glyphsLeft?: [names], glyphsRight?: [names] (every pair of a first glyph from glyphsLeft and a second from glyphsRight; give pairs, both lists, or both), masters?: [master ids] (default: every master), direction?: \"ltr\" | \"rtl\" (default ltr), separation?: target gap in units (default: from the gap of n n for lowercase and H H for capitals and figures), minKern?: values smaller than this in size are dropped (default 0), onlyCloser?: bool, drop values that would loosen a pair (default false), touching?: bool, measure gaps at the outlines' closest approach instead of optically (default false), whole?: bool, go the whole way to the target, closer or further; with touching all pairs get the same smallest gap (default false), keepExisting?: bool, leave pairs that have a value already, of their own or through their groups (default true), round?: units the values are rounded to (default 5; less below 1000 units per em), step?: units between the heights measured (default 1/200 of the em), depth?: the most white one height counts, in units, depthShare?: the same as a share of each master's x-height (give one of the two, default 1), skip?: [{left, right, master: id}] (pairs that stay as they are; so does the stored pair they come to), apply?: bool, store the values (default true; false only proposes)} propose and store kerning for each pair from the white between its two glyphs, from the baseline to the cap height, where close heights count more than open ones. Without whole the value goes about half of the way from the pair's gap to its target (30% with touching) and stops where the two glyphs come closer than most letters stand. It moves two glyphs apart only where their ink would touch, a quarter of the way and no further than to be clear of each other; with separation or touching it does so with any pair (15% of the way with touching), and with whole the whole way. A punctuation mark or symbol is compared with the white it has itself beside a straight stem. A new value replaces the pair's value where that is stored; a pair without a value gets it for the groups of its two glyphs, measured on the member named like the group, else its first member, on the first that takes kerning when that one is a mark that takes none, and on two glyphs asked for by name when the members of the two groups would join. A value of 0, below minKern, or positive with onlyCloser stores nothing, and removes the stored pair when keepExisting is false; an exception is set to 0 instead, so that its groups' value does not come back. Non-spacing and enclosing marks, letters that join and masters that take their kerning from another are skipped → {pairs: [{left, right (the stored pair), for: [[left, right]] (the pairs asked for that it answers), master, value, gap, target, previous (the value the pair has now), result: \"set\" | \"kept\" | \"dropped\" | \"removed\" | \"skipped\"}], targets: {master id: {lowercase, capitals}}, skipped: [{left?, right?, master, reason}], rows?: [{left, right, master, gap, now, new: number|null, classValue}] (with apply false: the pairs that change)}",
            has_doc,
            auto_kern
        ),
        cmd!(
            "kerning.kernToDistance",
            "Kern to Distance",
            ["Font", "Kerning"],
            None,
            "{distance: units between the outlines at their closest, pairs?: [[left, right]] (glyph names or \"@group\", logical order), glyphsLeft?: [names], glyphsRight?: [names] (every pair of the two lists; default without pairs or lists: every pair stored in the master), masters?: [master ids] (default: every master), direction?: \"ltr\" | \"rtl\" (default ltr), skip?: [{left, right, master: id}] (pairs that stay as they are), apply?: bool (default true; false only proposes)} set each pair so the smallest horizontal distance between the two outlines, at any height both reach, equals the distance: the value is the distance minus that gap without kerning, rounded to a whole unit. A group side is measured on the member named like the group, else its first member. A value of 0 is stored only where another pair would otherwise apply; elsewhere it removes the stored pair. Masters that take their kerning from another are skipped → {pairs: [{left, right, master, value, gap, previous, changed: bool, removed?: true (the stored pair goes, as nothing else applies to it)}], skipped: [{left?, right?, master, reason}], rows?: [{left, right, master, gap, now, new: number|null, classValue}] (with apply false: the pairs that change)}",
            has_doc,
            kern_to_distance
        ),
        cmd!(
            "kerning.buildGroups",
            "Build Kerning Groups…",
            ["Font", "Kerning"],
            None,
            "{maxDifference?: units (default 1.5% of the em), glyphs?: [names] (default: every exported letter and figure), masters?: [master ids] (default: every master; the largest difference counts), side?: \"left\" | \"right\" | \"both\" (default both), replaceExisting?: bool (default false: glyphs that have a group on a side keep it), toExisting?: bool (default false; true: a glyph without a group can join one that others keep, as with new ones, and a letter built from another one, by its components or in Unicode, goes with that one where their sides differ by at most maxDifference), step?: units between profile samples (default 5), depth?: units each profile is clipped to, depthShare?: the same as a share of each master's x-height (give one of the two, default 0.4), apply?: bool (default false: only propose)} group glyphs whose side profiles match: per row, each profile's depth inward from its extreme (clipped); two glyphs differ by the root mean square of the depth differences over the band (rows inside the x-height or cap height where only one has ink count as the full depth). Glyphs of a script without these heights, and all glyphs of a master that has none, are compared over their whole height, each script for itself. In glyph order each glyph joins the closest group whose members all differ from it by at most maxDifference, else starts one. A glyph that in every master is built from a letter, neither scaled, turned nor raised, with nothing but marks added joins the group of that letter instead, on each side where the marks reach out over it by at most maxDifference; of glyphs built from a letter that is not among them, the later ones join the first. Where that letter has a group already, the glyph joins that one. So does, on each side for itself, a Latin, Greek, Cyrillic, Armenian or Coptic letter that by its ink is in every master another of the glyphs with one straight stroke through it (ø, đ, Ł), where the stroke reaches out over that one by at most maxDifference; with more than 3000 such letters none is looked for. Scripts are never mixed, nor lowercase with capitals, nor letters with figures. A side where an Arabic form joins the next letter gets no group. Groups of two or more glyphs are named after their first member (with `.2`, `.3`… when that name is taken); a glyph left alone keeps what it has. Where the depth is too small to tell sides apart by maxDifference, no group is made. Locked glyphs are skipped → {groups: {left?: [{name, glyphs, exists?: true (a group that is there already; glyphs are those that join it), from?: {glyph: the one it is built from} (with toExisting)}], right?: [the same]}, glyphs: [names changed], skipped: [{glyph, side?, reason}], updated?, stillUsed? (feature code that names a group that went, as for kerning.renameGroup)}",
            has_doc,
            build_groups
        )
        .targets(g),
        similar::spec(),
        cmd!(
            "kerning.removePairsByRule",
            "Remove Pairs…",
            ["Font", "Kerning"],
            None,
            "{smallerThan?: units, exceptionsWithin?: units (give one or both), glyphs?: [names] (only pairs naming one of them, or a group one of them belongs to on the side facing the pair), pairs?: [[left, right]] (only these stored pairs, each side a glyph name or \"@group\"), masters?: [master ids] (default: every master), direction?: \"ltr\" | \"rtl\" | \"vertical\" (default ltr), apply?: bool (default true; false only lists)} delete stored pairs whose value is smaller in size than smallerThan, and exceptions whose value differs from their class value by at most exceptionsWithin. An exception names a glyph that has a group on the side facing the pair; its class value is what applies once it is gone (0 when nothing does). Every pair is judged on the kerning as it was before the call. Masters that take their kerning from another are skipped → {removed: [{master, left, right, value, rule: \"smallerThan\" | \"exceptionsWithin\", classValue?}], skipped: [{master, reason}], rows?: [{left, right, master, gap, now, new: number|null, classValue}] (with apply false: the pairs that change)}",
            has_doc,
            remove_pairs_by_rule
        ),
        cmd!(
            "kerning.verticalFromHorizontal",
            "Vertical Kerning from Horizontal",
            ["Font", "Kerning"],
            None,
            "{masters?: [master ids] (default: every master)} delete each master's vertical kerning, then for every left-to-right pair whose glyphs both have a vertical alternate (the glyph named with the `.vert` suffix) store a vertical pair between the alternates, the first glyph's on top, with the kerning that applies between the two glyphs. Group sides stand for each of their members. Masters that take their kerning from another are skipped → {masters: {master id: {cleared, created}}, pairs: [{master, top, bottom, value}], skipped: [{master, reason}]}",
            has_doc,
            vertical_from_horizontal
        ),
    ]
}

// ── Shared ─────────────────────────────────────────────────────────────────────────────────────

/// Why `master` cannot have kerning of its own, when it takes it from another master.
pub(super) fn linked(font: &Font, m: &Master) -> Option<String> {
    let source = metrics_source(font, &m.id)?;
    (source.id != m.id).then(|| format!("master `{}` takes its kerning from master `{}`", font.master_label(m), font.master_label(source)))
}

/// `direction` for the commands that measure outlines side by side.
pub(super) fn horizontal(p: &Params) -> Result<Direction> {
    let d = any_direction(p)?;
    if d == Direction::Vertical {
        return Err(p.bad("`direction` must be \"ltr\" or \"rtl\": outlines are measured side by side"));
    }
    Ok(d)
}

/// The clipping depth a call asks for: `depth` in units, else `depthShare` (or `default`) of each
/// master's x-height.
fn clipping(p: &Params, default: f64) -> Result<(Option<f64>, f64)> {
    let depth = opt_in(p, "depth", 0.0..=MAX_COORDINATE)?;
    let share = opt_in(p, "depthShare", 0.0..=MAX_DEPTH_SHARE)?;
    if depth.is_some() && share.is_some() {
        return Err(p.bad("give `depth` or `depthShare`, not both"));
    }
    Ok((depth, share.unwrap_or(default)))
}

/// How far two sides may differ: `maxDifference` in units, else [`GROUP_DIFFERENCE`] of the em.
fn allowed(p: &Params, font: &Font) -> Result<f64> {
    Ok(opt_in(p, "maxDifference", 0.0..=MAX_COORDINATE)?.unwrap_or_else(|| GROUP_DIFFERENCE * f64::from(font.units_per_em)))
}

/// Capitals and figures use the cap-height band, the rest the x-height band.
fn band_of(g: &Glyph, data: &GlyphData) -> usize {
    let props = glyph_props(g, data, false);
    if props.case.as_deref() == Some("upper") || props.category.as_deref() == Some("Number") { CAPS } else { LOWER }
}

/// The sampled band from the baseline less its overshoot to `height` plus its overshoot, and
/// the core between the baseline and `height` themselves.
fn band(font: &Font, m: &Master, height: &str, default: f64) -> (Band, (f64, f64)) {
    let base = font.metric(m, metric::BASELINE).unwrap_or_default();
    let top = font.metric(m, height).unwrap_or(MetricValue { pos: default, over: 0.0 });
    let bottom = base.pos + base.over.min(0.0);
    let band = Band { bottom, top: (top.pos + top.over.max(0.0)).max(bottom) };
    (band, (base.pos.min(top.pos), base.pos.max(top.pos)))
}

/// Rounds `v` to a multiple of `unit`, halves upward.
fn round_to(v: f64, unit: f64) -> f64 {
    round_half_up(v / unit) * unit
}

/// A command side: a glyph of the font, or a group some glyph has on the side facing `position`.
fn read_side(p: &Params, font: &Font, index: &KernIndex, text: &str, at: &str, direction: Direction, position: Position) -> Result<Side> {
    let side = Side::parse(text).map_err(|e| p.bad(format!("{at}: {e}")))?;
    match &side {
        Side::Glyph(n) if font.glyph(n).is_none() => Err(p.bad(format!("{at}: there is no glyph `{n}`"))),
        Side::Group(g) if index.members(facing(direction, position), g).next().is_none() => {
            Err(p.bad(format!("{at}: no glyph has the {} kerning group `{g}`", facing(direction, position).name())))
        }
        _ => Ok(side),
    }
}

/// The pairs `pairs`, `glyphsLeft` and `glyphsRight` name, repeats dropped; `None` when none of
/// them is given.
pub(super) fn read_pairs(p: &Params, font: &Font, index: &KernIndex, direction: Direction) -> Result<Option<Vec<(Side, Side)>>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut given = false;
    if let Some(list) = p.opt_array("pairs")? {
        given = true;
        if list.len() > MAX_PAIRS {
            return Err(p.bad(format!("`pairs` holds {} pairs; at most {MAX_PAIRS} are allowed", list.len())));
        }
        for (i, item) in list.iter().enumerate() {
            let Some([Value::String(l), Value::String(r)]) = item.as_array().map(Vec::as_slice) else {
                return Err(p.bad(format!("`pairs` item {i} must be a list of two sides, each a glyph name or \"@group\"")));
            };
            let at = format!("`pairs` item {i}");
            let first = read_side(p, font, index, l, &at, direction, Position::First)?;
            let second = read_side(p, font, index, r, &at, direction, Position::Second)?;
            if seen.insert((first.clone(), second.clone())) {
                out.push((first, second));
            }
        }
    }
    match (p.opt_glyphs("glyphsLeft", font)?, p.opt_glyphs("glyphsRight", font)?) {
        (None, None) => {}
        (Some(left), Some(right)) => {
            given = true;
            if left.len().saturating_mul(right.len()).saturating_add(out.len()) > MAX_PAIRS {
                return Err(p.bad(format!("`glyphsLeft` and `glyphsRight` make more than {MAX_PAIRS} pairs")));
            }
            for a in &left {
                for b in &right {
                    let pair = (Side::Glyph(a.clone()), Side::Glyph(b.clone()));
                    if seen.insert(pair.clone()) {
                        out.push(pair);
                    }
                }
            }
        }
        _ => return Err(p.bad("give both `glyphsLeft` and `glyphsRight`")),
    }
    Ok(given.then_some(out))
}

/// The glyph a side is measured on: the glyph itself, or the group member named like the group,
/// else the group's first member in glyph order.
fn representative(index: &KernIndex, side: &Side, direction: Direction, position: Position) -> Option<String> {
    match side {
        Side::Glyph(n) => Some(n.clone()),
        Side::Group(g) => {
            let facing = facing(direction, position);
            index.members(facing, g).find(|m| m == g).or_else(|| index.members(facing, g).next()).map(str::to_string)
        }
    }
}

/// One pair to measure: its sides in logical order, the glyphs they are measured on in logical
/// order, and the same two glyphs in visual order (`left`, `right`).
struct Job {
    first: Side,
    second: Side,
    first_glyph: String,
    second_glyph: String,
    left: String,
    right: String,
}

fn job(index: &KernIndex, first: Side, second: Side, direction: Direction) -> std::result::Result<Job, (Side, Side, String)> {
    let f = representative(index, &first, direction, Position::First);
    let s = representative(index, &second, direction, Position::Second);
    let (Some(f), Some(s)) = (f, s) else {
        return Err((first, second, "a group of the pair has no members".into()));
    };
    let (left, right) = if direction == Direction::Rtl { (s.clone(), f.clone()) } else { (f.clone(), s.clone()) };
    Ok(Job { first, second, first_glyph: f, second_glyph: s, left, right })
}

fn pair_skip(first: &Side, second: &Side, master: &str, reason: impl Into<String>) -> Value {
    json!({"left": first.command(), "right": second.command(), "master": master, "reason": reason.into()})
}

/// The pairs `master`'s own table stores in `direction`: by sides, their stored spelling and
/// value (the first in stored order when two spellings name the same sides).
/// Stored pairs by their sides: stored spelling of each side, and the value.
type Stored = HashMap<(Side, Side), (String, String, f64)>;

fn stored_by_sides(font: &Font, direction: Direction, master: &str) -> Stored {
    let mut out = HashMap::new();
    for lp in stored_pairs(font, direction, master) {
        out.entry((lp.left(), lp.right())).or_insert_with(|| (lp.first.to_string(), lp.second.to_string(), lp.value));
    }
    out
}

/// A change to one master's table, in stored spelling: a value to set, or `None` to remove.
struct Change {
    master: String,
    first: String,
    second: String,
    value: Option<f64>,
}

impl Change {
    /// Sets `first`, `second` in the spelling already stored, else in the spelling for their
    /// positions.
    fn set(stored: &Stored, direction: Direction, master: &str, first: &Side, second: &Side, value: f64) -> Change {
        let (f, s) = match stored.get(&(first.clone(), second.clone())) {
            Some((f, s, _)) => (f.clone(), s.clone()),
            None => (first.stored(direction, Position::First), second.stored(direction, Position::Second)),
        };
        Change { master: master.to_string(), first: f, second: s, value: Some(value) }
    }
}

fn apply_changes(font: &mut Font, direction: Direction, changes: &[Change]) {
    let table = direction.table_mut(Arc::make_mut(&mut font.kerning));
    table.apply(changes.iter().map(|c| KernWrite { master: &c.master, first: &c.first, second: &c.second, value: c.value }));
}

// ── Measuring ──────────────────────────────────────────────────────────────────────────────────

/// One glyph layer prepared for measuring.
struct Outline {
    path: BezPath,
    /// Each segment with its bounds, so a height tests only the segments that reach it.
    segs: Vec<(PathSeg, Rect)>,
    width: f64,
    y0: f64,
    y1: f64,
}

impl Outline {
    fn of(font: &Font, g: &Glyph, master: &str) -> std::result::Result<Outline, String> {
        let l = g.layers.iter().find(|l| l.id == master).ok_or("the glyph has no layer for this master")?;
        let path = spacing::measure::glyph_measured_outline(font, g, l).map_err(|e| e.to_string())?;
        if path.elements().is_empty() {
            return Err("the layer is empty".into());
        }
        let b = path.bounding_box();
        let inside = |v: f64| v.is_finite() && v.abs() <= MAX_COORDINATE;
        if ![b.x0, b.y0, b.x1, b.y1, l.width].into_iter().all(inside) {
            return Err(format!("the outline or width reaches beyond ±{MAX_COORDINATE}"));
        }
        let segs = path
            .segments()
            .filter_map(|seg| {
                let b = ParamCurveExtrema::bounding_box(&seg);
                [b.x0, b.y0, b.x1, b.y1].iter().all(|v| v.is_finite()).then_some((seg, b))
            })
            .collect();
        Ok(Outline { path, segs, width: l.width, y0: b.y0, y1: b.y1 })
    }

    /// The leftmost and rightmost ink on the horizontal line at `y`.
    fn edges_at(&self, y: f64) -> Option<(f64, f64)> {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for (seg, b) in &self.segs {
            if !(b.y0..=b.y1).contains(&y) {
                continue;
            }
            let line = Line::new(Point::new(b.x0 - 1.0, y), Point::new(b.x1 + 1.0, y));
            for hit in seg.intersect_line(line) {
                let x = seg.eval(hit.segment_t).x;
                if x.is_finite() {
                    lo = lo.min(x);
                    hi = hi.max(x);
                }
            }
        }
        (lo <= hi).then_some((lo, hi))
    }
}

/// A glyph's left and right profiles.
type Profiles = (SideProfile, SideProfile);

struct Measured {
    outline: std::result::Result<Outline, String>,
    /// Profiles over a band that holds every outline.
    fine: Option<Profiles>,
}

/// What one master needs to measure closest approaches of a set of glyphs.
pub(super) struct Kit {
    glyphs: HashMap<String, Measured>,
}

impl Kit {
    /// Takes the outlines of the glyphs `names`, and their profiles at most a unit apart over a band that holds them all.
    pub(super) fn new<'n>(font: &Font, m: &Master, names: impl IntoIterator<Item = &'n str>) -> Kit {
        let mut glyphs: HashMap<String, Measured> = HashMap::new();
        for name in names {
            glyphs.entry(name.to_string()).or_insert_with(|| Measured {
                outline: font.glyph(name).ok_or_else(|| "there is no such glyph".to_string()).and_then(|g| Outline::of(font, g, &m.id)),
                fine: None,
            });
        }
        let (lo, hi) = glyphs
            .values()
            .filter_map(|g| g.outline.as_ref().ok())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), o| (lo.min(o.y0), hi.max(o.y1)));
        if lo <= hi {
            let band = Band { bottom: lo, top: hi };
            let step = ((hi - lo) / FINE_ROWS).max(profile::MIN_PROFILE_STEP);
            for g in glyphs.values_mut() {
                if let Ok(o) = &g.outline {
                    g.fine = profile::profiles(&o.path, band, step).ok();
                }
            }
        }
        Kit { glyphs }
    }

    fn outline(&self, name: &str) -> std::result::Result<(&Measured, &Outline), String> {
        let m = self.glyphs.get(name).ok_or_else(|| format!("glyph `{name}` was not measured"))?;
        let o = m.outline.as_ref().map_err(|e| format!("glyph `{name}`: {e}"))?;
        Ok((m, o))
    }

    /// The smallest horizontal distance between `left` and `right` standing side by side
    /// without kerning, at a height both reach.
    pub(super) fn closest(&self, left: &str, right: &str) -> std::result::Result<f64, String> {
        let (ma, oa) = self.outline(left)?;
        let (mb, ob) = self.outline(right)?;
        let (Some((_, ra)), Some((lb, _))) = (&ma.fine, &mb.fine) else {
            return Err(format!("`{left}` and `{right}` were not sampled finely"));
        };
        let offset = oa.width;
        let mut best: Option<(f64, usize)> = None;
        for (i, (r, l)) in ra.samples.iter().zip(&lb.samples).enumerate() {
            if let (Some(r), Some(l)) = (r, l) {
                let d = l + offset - r;
                match best {
                    Some((b, _)) if b <= d => {}
                    _ => best = Some((d, i)),
                }
            }
        }
        let (d0, i) = best.ok_or_else(|| format!("`{left}` and `{right}` have no height in common"))?;
        let y = ra.height(i);
        let lo = (y - ra.step).max(oa.y0.max(ob.y0));
        let hi = (y + ra.step).min(oa.y1.min(ob.y1));
        let gap = |y: f64| match (oa.edges_at(y), ob.edges_at(y)) {
            (Some((_, r)), Some((l, _))) => l + offset - r,
            _ => f64::INFINITY,
        };
        Ok(if lo < hi { golden_min(gap, lo, hi, d0) } else { d0 })
    }
}

/// The smallest value of `f` found by a golden-section search over `lo..hi`, or `start` when
/// that is smaller.
fn golden_min(f: impl Fn(f64) -> f64, lo: f64, hi: f64, start: f64) -> f64 {
    const G: f64 = 0.618_033_988_749_895;
    let (mut a, mut b) = (lo, hi);
    let (mut c, mut d) = (b - G * (b - a), a + G * (b - a));
    let (mut fc, mut fd) = (f(c), f(d));
    let mut best = start.min(fc).min(fd);
    for _ in 0..REFINE_STEPS {
        if fc < fd {
            b = d;
            d = c;
            fd = fc;
            c = b - G * (b - a);
            fc = f(c);
            best = best.min(fc);
        } else {
            a = c;
            c = d;
            fc = fd;
            d = a + G * (b - a);
            fd = f(d);
            best = best.min(fd);
        }
    }
    best
}

/// A preview (`apply: false`) also lists its changes as `rows` (`kerning_batch_plan::preview_rows`).
fn with_preview_rows(command: &str, apply: bool, reply: &mut Value) {
    if apply {
        return;
    }
    let rows = super::kerning_batch_plan::preview_rows(command, reply);
    if let Some(o) = reply.as_object_mut() {
        o.insert("rows".into(), Value::Array(rows));
    }
}

/// `skip: [{left, right, master}]`: the pairs a call leaves as they are, by master, at most [`MAX_PAIRS`].
fn skips(p: &Params) -> Result<HashSet<(String, Side, Side)>> {
    let Some(list) = p.opt_array("skip")? else { return Ok(HashSet::new()) };
    if list.len() > MAX_PAIRS {
        return Err(p.bad(format!("`skip` holds more than {MAX_PAIRS} pairs")));
    }
    let mut out = HashSet::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let text = |key: &str| {
            let found = item.get(key).and_then(Value::as_str);
            found.ok_or_else(|| p.bad(format!("`skip[{i}]` must be an object with left, right and master")))
        };
        let side = |key: &str| Side::parse(text(key)?).map_err(|e| p.bad(format!("`skip[{i}].{key}`: {e}")));
        out.insert((text("master")?.to_string(), side("left")?, side("right")?));
    }
    Ok(out)
}

// ── Kern to Distance ───────────────────────────────────────────────────────────────────────────

fn kern_to_distance(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.kernToDistance", v)?;
    let direction = horizontal(&p)?;
    let distance = opt_in(&p, "distance", SIDEBEARING_RANGE)?.ok_or_else(|| p.bad("`distance` is required"))?;
    let apply = p.bool_or("apply", true)?;
    let skip = skips(&p)?;
    let font = s.font()?;
    let index = KernIndex::new(font);
    let given = read_pairs(&p, font, &index, direction)?;
    if given.as_ref().is_some_and(Vec::is_empty) {
        return Err(p.bad("there are no pairs to kern"));
    }
    let masters = master_ids(&p, font)?;
    let mut skipped = Vec::new();
    let mut out = Vec::new();
    let mut changes = Vec::new();
    let mut total = 0usize;
    for id in &masters {
        let m = font.master(id)?;
        if let Some(reason) = linked(font, m) {
            skipped.push(json!({"master": id, "reason": reason}));
            continue;
        }
        let stored = stored_by_sides(font, direction, id);
        let pairs: Vec<(Side, Side)> = match &given {
            Some(list) => list.clone(),
            None => stored_pairs(font, direction, id).iter().map(|lp| (lp.left(), lp.right())).collect(),
        };
        total = total.saturating_add(pairs.len());
        if total > MAX_PAIRS {
            return Err(p.bad(format!("the call would measure more than {MAX_PAIRS} pairs")));
        }
        let mut jobs = Vec::new();
        let mut seen = HashSet::new();
        for (first, second) in pairs {
            if !seen.insert((first.clone(), second.clone())) {
                continue;
            }
            match job(&index, first, second, direction) {
                Ok(j) if font.glyph(&j.left).is_some() && font.glyph(&j.right).is_some() => jobs.push(j),
                Ok(j) => skipped.push(pair_skip(&j.first, &j.second, id, "the pair names a glyph the font does not have")),
                Err((f, sd, reason)) => skipped.push(pair_skip(&f, &sd, id, reason)),
            }
        }
        let kit = Kit::new(font, m, jobs.iter().flat_map(|j| [j.left.as_str(), j.right.as_str()]));
        let table = index.table(direction, id).map_err(|e| p.bad(e.to_string()))?;
        crate::work::plan(jobs.len());
        for j in &jobs {
            crate::work::check()?;
            crate::work::advance(1, "pairs");
            let gap = match kit.closest(&j.left, &j.right) {
                Ok(g) => g,
                Err(reason) => {
                    skipped.push(pair_skip(&j.first, &j.second, id, reason));
                    continue;
                }
            };
            let value = round_half_up(distance - gap);
            if !(value.is_finite() && value.abs() <= MAX_KERN_VALUE) {
                skipped.push(pair_skip(&j.first, &j.second, id, format!("the value would be {value}, beyond ±{MAX_KERN_VALUE}")));
                continue;
            }
            let stored_pair = stored.get(&(j.first.clone(), j.second.clone()));
            let previous = stored_pair.map(|(_, _, v)| *v);
            // A 0 changes nothing unless the pair is stored or another pair would apply.
            let other_applies = || match (index.glyph_id(&j.first_glyph), index.glyph_id(&j.second_glyph)) {
                (Some(f), Some(s)) => table.lookup(f, s).is_some(),
                _ => false,
            };
            let skipped_pair = skip.contains(&(id.clone(), j.first.clone(), j.second.clone()));
            let changed = !skipped_pair && (value != 0.0 || previous.is_some() || other_applies()) && previous != Some(value);
            // Without its stored pair the two sides get the class value: a 0 there needs no pair.
            let removed =
                stored_pair.filter(|_| changed && value == 0.0 && class_value(&index, &table, direction, &j.first, &j.second).unwrap_or(0.0) == 0.0);
            match removed {
                Some((f, s, _)) => changes.push(Change { master: id.clone(), first: f.clone(), second: s.clone(), value: None }),
                None if changed => changes.push(Change::set(&stored, direction, id, &j.first, &j.second, value)),
                None => {}
            }
            let mut entry = json!({
                "left": j.first.command(), "right": j.second.command(), "master": id, "value": value,
                "gap": gap, "previous": previous, "changed": changed,
            });
            if removed.is_some()
                && let Some(o) = entry.as_object_mut()
            {
                o.insert("removed".into(), json!(true));
            }
            out.push(entry);
        }
    }
    if apply && !changes.is_empty() {
        s.edit("Kern to Distance", |font| {
            apply_changes(font, direction, &changes);
            Ok(())
        })?;
    }
    let mut reply = json!({"pairs": out, "skipped": skipped});
    with_preview_rows("kerning.kernToDistance", apply, &mut reply);
    Ok(reply)
}

// ── Build Kerning Groups ───────────────────────────────────────────────────────────────────────

pub(super) fn group_slot(groups: &mut KernGroups, side: GroupSide) -> &mut Option<String> {
    match side {
        GroupSide::Left => &mut groups.left,
        GroupSide::Right => &mut groups.right,
        GroupSide::Top => &mut groups.top,
        GroupSide::Bottom => &mut groups.bottom,
    }
}

/// A group name made from a glyph name: characters a group name may not hold become `_`.
pub(super) fn group_name(glyph: &str) -> String {
    glyph.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') { c } else { '_' }).collect()
}

fn build_groups(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.buildGroups", v)?;
    let sides: Vec<GroupSide> = match p.opt_str("side")? {
        None | Some("both") => vec![GroupSide::Left, GroupSide::Right],
        Some("left") => vec![GroupSide::Left],
        Some("right") => vec![GroupSide::Right],
        Some(other) => return Err(p.bad(format!("`side` must be \"left\", \"right\" or \"both\", got `{other}`"))),
    };
    let replace = p.bool_or("replaceExisting", false)?;
    let join = p.bool_or("toExisting", false)? && !replace;
    let apply = p.bool_or("apply", false)?;
    let step = opt_in(&p, "step", profile::MIN_PROFILE_STEP..=MAX_COORDINATE)?.unwrap_or(DEFAULT_STEP);
    let (depth, share) = clipping(&p, GROUP_DEPTH_SHARE)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    let max_difference = allowed(&p, font)?;
    let mut names = match p.opt_glyphs("glyphs", font)? {
        Some(n) if n.is_empty() => return Err(p.bad("`glyphs` is empty")),
        Some(n) => n,
        None => default_glyphs(font, &data),
    };
    let order: HashMap<&str, usize> = font.glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    names.sort_by_key(|n| order.get(n.as_str()).copied().unwrap_or(usize::MAX));
    let masters = master_ids(&p, font)?;
    let mut skipped = Vec::new();
    // Each glyph with its kind; locked glyphs are left out.
    let mut glyphs: Vec<(String, Kind)> = Vec::new();
    for name in &names {
        let Some(g) = font.glyph(name) else { continue };
        if g.info.locked {
            skipped.push(json!({"glyph": name, "reason": "the glyph is locked"}));
            continue;
        }
        glyphs.push((name.clone(), Kind::of(g, &data)));
    }
    let mut shapes = Vec::new();
    for id in &masters {
        shapes.push(Shapes::new(font, font.master(id)?, step, (depth, share), &glyphs).map_err(|e| p.bad(e))?);
    }
    let depths: Vec<f64> = shapes.iter().map(|one| one.depth).collect();
    let shallow = depths.iter().zip(&masters).find(|(depth, _)| !tells_apart(**depth, max_difference)).map(|(depth, id)| {
        format!("master `{id}` compares sides only {depth:.0} units deep, too little to tell them apart by {max_difference:.0} units")
    });
    // Glyphs that cannot be measured in some master are left out of every side.
    let mut usable = Vec::new();
    for (name, kind) in &glyphs {
        match shallow.clone().or_else(|| shapes.iter().find_map(|one| one.unmeasured(name))) {
            Some(reason) => skipped.push(json!({"glyph": name, "reason": reason})),
            None => usable.push((name.clone(), kind.clone())),
        }
    }
    let bases = strokes::bases(font, &masters, &usable)?;
    let mut groups_json = Map::new();
    let mut assign: Vec<(String, GroupSide, String)> = Vec::new();
    for side in &sides {
        let mut comparisons = 0usize;
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut built = copies::Built { font, data: &data, side: *side, most: max_difference, kinds: HashMap::new() };
        // The letters that join the group their letter has already.
        let mut joining: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        // The groups that glyphs keep, by the place of the glyph, when others can join them.
        let mut held: HashMap<usize, String> = HashMap::new();
        crate::work::plan(usable.len());
        for (name, kind) in &usable {
            crate::work::check()?;
            crate::work::advance(1, "glyph profiles");
            if !replace && let Some(existing) = font.glyph(name).and_then(|g| side.of(&g.kern_groups)) {
                skipped.push(json!({"glyph": name, "side": side.name(), "reason": format!("it keeps its {} group `{existing}`", side.name())}));
                if !join || kind.is_joined(*side) {
                    continue;
                }
                held.insert(candidates.len(), existing.to_string());
            }
            if kind.is_joined(*side) {
                skipped.push(json!({"glyph": name, "side": side.name(), "reason": "it joins the next letter on this side, which needs no kerning"}));
                continue;
            }
            if !replace
                && !join
                && let Some(group) = built.group_of_letter(name, kind)
            {
                joining.entry(group).or_default().push(name.as_str());
                continue;
            }
            candidates.push(Candidate::of(&shapes, name, kind, *side));
        }
        let copied = built.originals(&candidates);
        let struck = strokes::places(&bases, &candidates, *side, max_difference);
        let mut steps: Vec<Option<usize>> = copied.into_iter().zip(struck).map(|(copy, letter)| copy.or(letter)).collect();
        if join {
            let built = built::letters(font, &data, &candidates, *side, &depths, max_difference);
            for (i, (step, built)) in steps.iter_mut().zip(built).enumerate() {
                *step = if held.contains_key(&i) { None } else { step.or(built) };
            }
        }
        let originals = copies::ends(&steps);
        // Clusters of candidate indices, in glyph order.
        let mut clusters: Vec<(&Kind, Vec<usize>)> = Vec::new();
        // The first clusters are the groups there are, in the order of their first glyph.
        let mut kept: Vec<&str> = Vec::new();
        for (ci, cand) in candidates.iter().enumerate() {
            let Some(group) = held.get(&ci) else { continue };
            match kept.iter().position(|one| one == group).and_then(|k| clusters.get_mut(k)) {
                Some((_, members)) => members.push(ci),
                None => {
                    kept.push(group);
                    clusters.push((&cand.kind, vec![ci]));
                }
            }
        }
        crate::work::plan(candidates.len());
        for (ci, cand) in candidates.iter().enumerate() {
            crate::work::check()?;
            crate::work::advance(1, "grouping");
            if held.contains_key(&ci) || originals.get(ci).is_some_and(Option::is_some) {
                continue;
            }
            let mut best: Option<(f64, usize)> = None;
            for (k, (kind, members)) in clusters.iter().enumerate() {
                if !kind.goes_with(&cand.kind, *side) {
                    continue;
                }
                let mut worst: f64 = 0.0;
                for other in members.iter().filter_map(|mi| candidates.get(*mi)) {
                    comparisons = comparisons.saturating_add(shapes.len());
                    if comparisons > MAX_GROUP_COMPARISONS {
                        return Err(p.bad(format!(
                            "grouping these glyphs needs more than {MAX_GROUP_COMPARISONS} profile comparisons; give fewer glyphs or masters"
                        )));
                    }
                    worst = worst.max(difference(cand, other, &depths));
                    if worst > max_difference {
                        break;
                    }
                }
                if worst <= max_difference && best.is_none_or(|(b, _)| worst < b) {
                    best = Some((worst, k));
                }
            }
            match best.and_then(|(_, k)| clusters.get_mut(k)) {
                Some((_, members)) => members.push(ci),
                None => clusters.push((&cand.kind, vec![ci])),
            }
        }
        // Each copy, and each letter with a stroke, goes with its original, and the glyph order holds again.
        let place: HashMap<usize, usize> = clusters.iter().enumerate().flat_map(|(k, (_, members))| members.iter().map(move |i| (*i, k))).collect();
        for (ci, original) in originals.iter().enumerate() {
            let own = original.as_ref().and_then(|i| place.get(i)).and_then(|k| clusters.get_mut(*k));
            if let Some((_, members)) = own {
                members.push(ci);
            }
        }
        for (_, members) in &mut clusters {
            members.sort_unstable();
        }
        let from = |members: &[usize]| -> Map<String, Value> {
            let name = |i: usize| candidates.get(i).map(|c| c.name.as_str());
            let known = members.iter().filter_map(|i| Some((name(*i)?.to_string(), json!(name(originals.get(*i).copied().flatten()?)?))));
            known.collect()
        };
        let mut list = Vec::new();
        for (name, (_, members)) in kept.iter().zip(clusters.drain(..kept.len())) {
            let new: Vec<usize> = members.into_iter().filter(|i| !held.contains_key(i)).collect();
            let names: Vec<&str> = new.iter().filter_map(|i| candidates.get(*i)).map(|c| c.name.as_str()).collect();
            assign.extend(names.iter().map(|g| (g.to_string(), *side, name.to_string())));
            if !names.is_empty() {
                list.push(json!({"name": name, "glyphs": names, "exists": true, "from": from(&new)}));
            }
        }
        clusters.sort_by_key(|(_, members)| members.first().copied());
        let grouped: HashSet<&str> = clusters
            .iter()
            .filter(|(_, m)| m.len() > 1)
            .flat_map(|(_, m)| m.iter().filter_map(|i| candidates.get(*i)).map(|c| c.name.as_str()))
            .collect();
        // Names held by glyphs that keep their group on this side.
        let mut taken: HashSet<String> =
            font.glyphs.iter().filter(|g| !grouped.contains(g.name.as_str())).filter_map(|g| side.of(&g.kern_groups).map(str::to_string)).collect();
        for (_, members) in clusters.iter().filter(|(_, m)| m.len() > 1) {
            let names: Vec<&str> = members.iter().filter_map(|i| candidates.get(*i)).map(|c| c.name.as_str()).collect();
            let Some(seed) = names.first() else { continue };
            let base = group_name(seed);
            let mut name = base.clone();
            let mut n = 2usize;
            while taken.contains(&name) && n <= taken.len() + 2 {
                name = format!("{base}.{n}");
                n += 1;
            }
            if taken.contains(&name) || check_group_name(&name).is_err() {
                for g in &names {
                    skipped.push(json!({"glyph": g, "side": side.name(), "reason": format!("no usable group name could be made from `{seed}`")}));
                }
                continue;
            }
            taken.insert(name.clone());
            for g in &names {
                assign.push((g.to_string(), *side, name.clone()));
            }
            let mut told = json!({"name": name, "glyphs": names});
            if let Some(told) = told.as_object_mut().filter(|_| join) {
                told.insert("from".into(), json!(from(members)));
            }
            list.push(told);
        }
        for (group, names) in joining {
            assign.extend(names.iter().map(|g| (g.to_string(), *side, group.to_string())));
            list.push(json!({"name": group, "glyphs": names, "exists": true}));
        }
        groups_json.insert(side.name().to_string(), Value::Array(list));
    }
    let mut changed: Vec<String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut uses = Map::new();
    if apply && !assign.is_empty() {
        s.edit("Build Kerning Groups", |font| {
            let before = font.clone();
            for (glyph, side, name) in &assign {
                let mut gm = font.glyph_mut(glyph)?;
                let slot = group_slot(&mut gm.kern_groups, *side);
                if slot.as_deref() != Some(name.as_str()) {
                    *slot = Some(name.clone());
                    if seen.insert(glyph) {
                        changed.push(glyph.clone());
                    }
                }
            }
            // With `replaceExisting` a new group can have the name of an old one, and with it the pairs that name it.
            sides.iter().try_for_each(|side| {
                keep_own_values(p.command(), font, &before, *side, &Along::Nothing)?;
                rename_code::tell(&mut uses, &rename_code::kerning_groups(p.command(), font, &before, *side, None)?);
                Ok(())
            })
        })?;
    }
    let mut out = uses;
    out.insert("groups".into(), json!(groups_json));
    out.insert("glyphs".into(), json!(changed));
    out.insert("skipped".into(), json!(skipped));
    Ok(Value::Object(out))
}

// ── Remove Pairs ───────────────────────────────────────────────────────────────────────────────

/// The value that applies to an exception's glyphs once it is gone: `None` when the pair is not
/// an exception (no glyph side whose glyph has a group facing the pair).
fn class_value(index: &KernIndex, table: &Table<'_>, direction: Direction, first: &Side, second: &Side) -> Option<f64> {
    let (ff, fs) = (facing(direction, Position::First), facing(direction, Position::Second));
    const AFTER_GLYPHS: [Step; 3] = [Step::GlyphGroup, Step::GroupGlyph, Step::GroupGroup];
    const GROUPS: [Step; 1] = [Step::GroupGroup];
    let (f, s, steps): (usize, usize, &[Step]) = match (first, second) {
        (Side::Glyph(a), Side::Glyph(b)) => {
            if index.group(a, ff).is_none() && index.group(b, fs).is_none() {
                return None;
            }
            (index.glyph_id(a)?, index.glyph_id(b)?, &AFTER_GLYPHS)
        }
        (Side::Glyph(a), Side::Group(g)) => {
            index.group(a, ff)?;
            let member = index.members(fs, g).next()?;
            (index.glyph_id(a)?, index.glyph_id(member)?, &GROUPS)
        }
        (Side::Group(g), Side::Glyph(b)) => {
            index.group(b, fs)?;
            let member = index.members(ff, g).next()?;
            (index.glyph_id(member)?, index.glyph_id(b)?, &GROUPS)
        }
        (Side::Group(_), Side::Group(_)) => return None,
    };
    Some(steps.iter().find_map(|step| table.at_step(f, s, *step)).map_or(0.0, |a| a.value))
}

fn remove_pairs_by_rule(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.removePairsByRule", v)?;
    let direction = any_direction(&p)?;
    let smaller = opt_in(&p, "smallerThan", 0.0..=MAX_KERN_VALUE + 1.0)?;
    let within = opt_in(&p, "exceptionsWithin", 0.0..=2.0 * MAX_KERN_VALUE)?;
    let apply = p.bool_or("apply", true)?;
    if smaller.is_none() && within.is_none() {
        return Err(p.bad("give `smallerThan`, `exceptionsWithin` or both"));
    }
    let font = s.font()?;
    let index = KernIndex::new(font);
    let masters = master_ids(&p, font)?;
    let scope = p.opt_glyphs("glyphs", font)?;
    if scope.as_ref().is_some_and(Vec::is_empty) {
        return Err(p.bad("`glyphs` is empty"));
    }
    let only = match p.opt_array("pairs")? {
        Some(list) if list.is_empty() => return Err(p.bad("`pairs` is empty")),
        Some(_) => read_pairs(&p, font, &index, direction)?.map(|pairs| pairs.into_iter().collect::<HashSet<(Side, Side)>>()),
        None => None,
    };
    // The glyphs in scope, and the groups they belong to on each side facing a pair.
    let scope = scope.map(|names| {
        let groups =
            |position| -> HashSet<String> { names.iter().filter_map(|n| index.group(n, facing(direction, position))).map(str::to_string).collect() };
        let (firsts, seconds) = (groups(Position::First), groups(Position::Second));
        (names.into_iter().collect::<HashSet<String>>(), firsts, seconds)
    });
    let in_scope = |side: &Side, position: Position| match (&scope, side) {
        (None, _) => true,
        (Some((names, _, _)), Side::Glyph(n)) => names.contains(n),
        (Some((_, firsts, seconds)), Side::Group(g)) => {
            if position == Position::First {
                firsts.contains(g)
            } else {
                seconds.contains(g)
            }
        }
    };
    let mut skipped = Vec::new();
    let mut removed = Vec::new();
    let mut changes = Vec::new();
    for id in &masters {
        let m = font.master(id)?;
        if let Some(reason) = linked(font, m) {
            skipped.push(json!({"master": id, "reason": reason}));
            continue;
        }
        let table = index.table(direction, id).map_err(|e| p.bad(e.to_string()))?;
        for lp in stored_pairs(font, direction, id) {
            let (first, second) = (lp.left(), lp.right());
            if !(in_scope(&first, Position::First) || in_scope(&second, Position::Second)) {
                continue;
            }
            if only.as_ref().is_some_and(|only| !only.contains(&(first.clone(), second.clone()))) {
                continue;
            }
            let entry = |rule: &str| json!({"master": id, "left": first.command(), "right": second.command(), "value": lp.value, "rule": rule});
            let hit = if smaller.is_some_and(|limit| lp.value.abs() < limit) {
                Some(entry("smallerThan"))
            } else {
                match (within, class_value(&index, &table, direction, &first, &second)) {
                    (Some(w), Some(class)) if (lp.value - class).abs() <= w => {
                        let mut e = entry("exceptionsWithin");
                        if let Some(o) = e.as_object_mut() {
                            o.insert("classValue".into(), json!(class));
                        }
                        Some(e)
                    }
                    _ => None,
                }
            };
            if let Some(e) = hit {
                removed.push(e);
                changes.push(Change { master: id.clone(), first: lp.first.to_string(), second: lp.second.to_string(), value: None });
            }
        }
    }
    if apply && !changes.is_empty() {
        s.edit("Remove Pairs", |font| {
            apply_changes(font, direction, &changes);
            Ok(())
        })?;
    }
    let mut reply = json!({"removed": removed, "skipped": skipped});
    with_preview_rows("kerning.removePairsByRule", apply, &mut reply);
    Ok(reply)
}

/// A vertical kerning pair to store: top glyph, bottom glyph, value.
type VerticalPair = (String, String, f64);

// ── Vertical from horizontal ───────────────────────────────────────────────────────────────────

fn vertical_from_horizontal(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("kerning.verticalFromHorizontal", v)?;
    let font = s.font()?;
    let index = KernIndex::new(font);
    let masters = master_ids(&p, font)?;
    // Each glyph that has a vertical alternate, with the alternate's name.
    let alternates: HashMap<&str, &str> = font
        .glyphs
        .iter()
        .filter_map(|g| g.name.strip_suffix(".vert").filter(|base| font.glyph(base).is_some()).map(|base| (base, g.name.as_str())))
        .collect();
    let expand = |side: &Side, position: Position| match side {
        Side::Glyph(n) => alternates.get_key_value(n.as_str()).map(|(k, _)| *k).into_iter().collect::<Vec<&str>>(),
        Side::Group(g) => index.members(facing(Direction::Ltr, position), g).filter(|m| alternates.contains_key(m)).collect::<Vec<&str>>(),
    };
    let mut skipped = Vec::new();
    let mut counts = Map::new();
    // Per master, the vertical pairs to store: top, bottom, value.
    let mut created: Vec<(String, Vec<VerticalPair>)> = Vec::new();
    let mut out = Vec::new();
    let mut total = 0usize;
    for id in &masters {
        let m = font.master(id)?;
        if let Some(reason) = linked(font, m) {
            skipped.push(json!({"master": id, "reason": reason}));
            continue;
        }
        let table = index.table(Direction::Ltr, id).map_err(|e| p.bad(e.to_string()))?;
        let cleared: usize = font.kerning.vertical.0.iter().filter(|e| e.master == *id).flat_map(|e| &e.firsts).map(|f| f.seconds.len()).sum();
        let mut seen = HashSet::new();
        let mut pairs = Vec::new();
        for lp in stored_pairs(font, Direction::Ltr, id) {
            let tops = expand(&lp.left(), Position::First);
            let bottoms = expand(&lp.right(), Position::Second);
            total = total.saturating_add(tops.len().saturating_mul(bottoms.len()));
            if total > MAX_PAIRS {
                return Err(p.bad(format!("the vertical pairs would be more than {MAX_PAIRS}")));
            }
            for a in &tops {
                for b in &bottoms {
                    if !seen.insert((*a, *b)) {
                        continue;
                    }
                    let value = match (index.glyph_id(a), index.glyph_id(b)) {
                        (Some(f), Some(s)) => table.lookup(f, s).map_or(0.0, |x| x.value),
                        _ => 0.0,
                    };
                    let (Some(top), Some(bottom)) = (alternates.get(a), alternates.get(b)) else { continue };
                    if value != 0.0 {
                        out.push(json!({"master": id, "top": top, "bottom": bottom, "value": value}));
                        pairs.push((top.to_string(), bottom.to_string(), value));
                    }
                }
            }
        }
        counts.insert(id.clone(), json!({"cleared": cleared, "created": pairs.len()}));
        created.push((id.clone(), pairs));
    }
    s.edit("Vertical Kerning from Horizontal", |font| {
        let table = &mut Arc::make_mut(&mut font.kerning).vertical;
        for (id, pairs) in &created {
            table.0.retain(|e| e.master != *id);
            table.apply(pairs.iter().map(|(top, bottom, value)| KernWrite { master: id, first: top, second: bottom, value: Some(*value) }));
        }
        Ok(())
    })?;
    Ok(json!({"masters": counts, "pairs": out, "skipped": skipped}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_min_finds_the_tip_of_a_one_sided_minimum() {
        // Falls toward 500, then no ink above it.
        let f = |y: f64| if y > 500.0 { f64::INFINITY } else { 50.0 + (500.0 - y) * 0.4 };
        let best = golden_min(f, 498.5, 500.5, f(499.5));
        assert!((best - 50.0).abs() < 1e-3, "{best}");
    }

    #[test]
    fn group_names_keep_only_allowed_characters() {
        assert_eq!(group_name("a.sc"), "a.sc");
        assert_eq!(group_name("a+b"), "a_b");
        assert!(check_group_name(&group_name("é")).is_ok());
    }
}
