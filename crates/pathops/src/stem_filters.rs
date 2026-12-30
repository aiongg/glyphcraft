//! Adjust Stems, Change Weight, Condense/Extend and Change x-Height (M13.24), on one layer's
//! contours, using the stems of [`crate::stems`].
//!
//! Every operation moves nodes and keeps the node lists as they are (same nodes, same order,
//! same kinds), so a caller can write each result back node by node. The one exception is Change
//! Weight with `cleanup`, which runs Remove Overlap afterwards ([`Reshaped::rebuilt`]).
//!
//! | Operation | What moves |
//! |---|---|
//! | [`adjust_stems`] | The edges of each horizontal or vertical stem whose width a rule's range holds, to the rule's width, both edges by half the change; a horizontal stem's edge on a fixed height (baseline, x-height…) stays and the other edge takes the whole change. Diagonal stems stay |
//! | [`change_weight`] | Every edge of a closed contour moves outwards by half the amount, upright ones by half of `amount` and level ones by half of `level`, or with [`ChangeWeight::strokes`] each by half of what its own stroke gains ([`crate::strokes`]), but takes no more than a part of the counter or the stroke in front of it; a node goes where its two edges meet, and handles are stretched with their segments ([`crate::weight`]). A drawing that would still cross itself or close up gets three, two or one quarter of the change, else none ([`Reshaped::share`]). Method `lcg` then shifts nodes back vertically so the bottom and top zones keep their heights: nodes within the serif height of a zone shift rigidly, the rest by a linear blend. Counters `retain` spreads the vertical stems apart so the counters between them keep their widths, and the advance width grows by what that adds |
//! | [`condense_extend`] | Horizontal positions, piece by piece: vertical stems keep their widths, the spaces between and beside them scale, counters (between two stems) also take `counter_add`, and the sidebearings scale and add their own values. A slanted outline is unslanted by the italic angle first and reslanted after |
//! | [`change_x_height`] | Vertical positions: the band from the serif height to the x-height minus the serif height stretches; within the serif height of the baseline nothing moves, within it of the x-height everything shifts rigidly; between the x-height band and the ascender the outline is stretched so the ascender stays |
//!
//! The stems are those of the joined shape ([`crate::stems::joined`]), also where a letter is made of overlapping shapes,
//! and so a letter changes alike in one piece and in several. The contours themselves are not joined. What lies inside
//! the ink goes with the stem around it, so that the pieces stay together: Adjust Stems moves such a node by its place
//! between the two edges, and Change Weight does not offset an edge that is covered.
//!
//! The filters also take the whole drawing when `contours` are only a part of it (the paths of a layer whose components
//! touch them): stems, counters and bounds are then read from the whole.
//!
//! In the other filters handles follow their nodes: a node's displacement moves the off-curve node next to it on each
//! side; the one control point of a quadratic segment takes the mean of both ends.

use std::collections::HashSet;

use glyphcraft_geom::{BezPath, Line, ParamCurve, PathSeg, Point, Rect, Shape, Vec2};

use crate::contour::{Contour, MAX_NODES, Piece, Ring, round_to_grid};
use crate::stems::{self, Found, Part, Side, StemDirection, StemOptions};
use crate::strokes::{self, Strokes};
use crate::weight::{self, Gain, Shift, Weigh};
use crate::{OpenPaths, OverlapOptions, PathOpError, remove_overlap};

/// Most rules of one direction that [`adjust_stems`] takes.
pub const MAX_RULES: usize = 64;
/// No stem is made narrower than this, in font units.
pub const MIN_STEM_WIDTH: f64 = 1.0;
/// Largest change of weight, in font units.
pub const MAX_WEIGHT_CHANGE: f64 = 1_000.0;
/// Largest scale factor of [`condense_extend`] (1,000%).
pub const MAX_SCALE: f64 = 10.0;
/// Largest value added to counters or sidebearings, in font units.
pub const MAX_ADD: f64 = 10_000.0;
/// Widest stem the filters look for, in font units.
pub const MAX_FILTER_STEM: f64 = 2_000.0;
/// Steepest italic angle unslanted, in degrees.
pub const MAX_ITALIC_ANGLE: f64 = 80.0;
/// An edge this close to a fixed height, in font units, lies on it.
const ON_LINE: f64 = 0.5;
/// A round stem's side moves the node at the nearer end of its curve when the curve's tangent
/// there is within this many degrees of the stem's direction.
const ROUND_NODE_DEGREES: f64 = 20.0;
/// The parts of the change that [`change_weight`] tries, one after another, until a drawing has no flaw.
pub const SHARES: [f64; 4] = [1.0, 0.75, 0.5, 0.25];
/// Ink tests [`change_weight`] makes per contour to find which side the ink is on.
const SIDE_SAMPLES: usize = 16;
/// Segment visits the side tests of [`change_weight`] may make; past it, the contour's direction
/// decides.
const SIDE_WORK: usize = 50_000_000;
const PROBE: f64 = 0.5;

/// One rule of Adjust Stems: stems from `from` to `to` units wide (both included) become `set`
/// units wide, or `offset` units wider. Exactly one of `set` and `offset` is given.
#[derive(Clone, Debug, PartialEq)]
pub struct StemRule {
    pub from: f64,
    pub to: f64,
    pub set: Option<f64>,
    pub offset: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AdjustStems {
    /// Rules for vertical stems (width measured horizontally); the first rule whose range holds a
    /// stem's width applies.
    pub vertical: Vec<StemRule>,
    pub horizontal: Vec<StemRule>,
    /// Heights on which a horizontal stem's edge stays put (baseline, x-height, cap height…).
    pub fixed_heights: Vec<f64>,
    /// Moved points are rounded to this grid; 0 leaves them.
    pub grid: f64,
}

/// What [`adjust_stems`] made.
#[derive(Clone, Debug, PartialEq)]
pub struct Adjusted {
    pub contours: Vec<Contour>,
    /// How many stems changed width.
    pub stems: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightMethod {
    /// Keep the bottom and top zones: letter heights do not grow.
    Lcg,
    /// Only expand (or shrink).
    Cjk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CounterMode {
    /// Counters shrink as the stems grow; the advance width stays.
    Squish,
    /// Counters keep their widths; the glyph gets wider.
    Retain,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChangeWeight {
    /// How much thicker every upright stem gets, in font units; negative thins.
    pub amount: f64,
    /// How much thicker a level stroke gets; a leaning one gets something between the two.
    pub level: f64,
    /// Each stroke by how thick it is, whichever way it runs, in place of the two amounts.
    pub strokes: Option<Strokes>,
    /// Units per em: what is small in a drawing goes by it.
    pub em: f64,
    pub method: WeightMethod,
    /// The zones [`WeightMethod::Lcg`] keeps.
    pub bottom: f64,
    pub top: f64,
    /// Features within this distance of a zone move rigidly.
    pub serif_height: f64,
    pub counters: CounterMode,
    /// Remove overlaps afterwards.
    pub cleanup: bool,
    pub grid: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CondenseExtend {
    /// Factor for the spaces between and beside the vertical stems (0.8 for 80%).
    pub counter_scale: f64,
    /// Added to each counter between two stems, in font units.
    pub counter_add: f64,
    pub sidebearing_scale: f64,
    pub sidebearing_add: f64,
    /// Degrees, positive leaning right.
    pub italic_angle: f64,
    /// The layer's advance width.
    pub width: f64,
    pub grid: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChangeXHeight {
    pub from: f64,
    pub to: f64,
    pub serif_height: f64,
    /// The height that stays where it is above the x-height.
    pub ascender: f64,
    pub grid: f64,
}

/// What [`change_weight`] and [`condense_extend`] made.
#[derive(Clone, Debug, PartialEq)]
pub struct Reshaped {
    pub contours: Vec<Contour>,
    /// What to add to the layer's advance width.
    pub width_change: f64,
    /// Remove Overlap ran: the node lists differ from the input's.
    pub rebuilt: bool,
    /// Where the filter put the positions beside the outline.
    pub map: PositionMap,
    /// The part of the change that the drawing has room for: 1 for all of it, 0 where nothing was changed.
    pub share: f64,
}

/// How a filter moved positions, for what sits beside the outline (anchors, component offsets).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PositionMap {
    /// Nothing moves.
    #[default]
    Stay,
    /// x through the piecewise-linear map of `points` (old, new), with `slope` beyond both ends, on the outline
    /// unslanted by `slant` (the tangent of the italic angle); y stays.
    Columns { points: Vec<(f64, f64)>, slope: f64, slant: f64 },
    /// y as Change x-Height maps it; x stays.
    XHeight(ChangeXHeight),
}

impl PositionMap {
    /// The same, and everything `dx` further to the right.
    pub fn shifted(self, dx: f64) -> Self {
        match self {
            _ if dx == 0.0 => self,
            Self::Stay => Self::Columns { points: vec![(0.0, dx)], slope: 1.0, slant: 0.0 },
            Self::Columns { points, slope, slant } => {
                Self::Columns { points: points.into_iter().map(|(from, to)| (from, to + dx)).collect(), slope, slant }
            }
            Self::XHeight(_) => self,
        }
    }

    /// Where the position `p` of the input goes.
    pub fn apply(&self, p: Point) -> Point {
        match self {
            Self::Stay => p,
            Self::Columns { points, slope, slant } => Point::new(piecewise(points, *slope, p.x - p.y * slant) + p.y * slant, p.y),
            Self::XHeight(o) => Point::new(p.x, o.map_y(p.y)),
        }
    }
}

impl ChangeXHeight {
    /// Where the height `y` goes (see the module table).
    fn map_y(&self, y: f64) -> f64 {
        let (s, a) = (self.serif_height, self.ascender);
        let k = (self.to - 2.0 * s) / (self.from - 2.0 * s);
        let shift = self.to - self.from;
        let keeps_ascender = a > self.from + s && a > self.to + s;
        if y <= s {
            y
        } else if y < self.from - s {
            s + (y - s) * k
        } else if y <= self.from + s {
            y + shift
        } else if keeps_ascender && y < a {
            (self.to + s) + (y - (self.from + s)) * (a - (self.to + s)) / (a - (self.from + s))
        } else if keeps_ascender {
            y
        } else {
            y + shift
        }
    }
}

// ── Shared ──────────────────────────────────────────────────────────────────────────────────────

/// The contours as rings (closed ones with at least two nodes; `None` for the rest), their parts
/// and their fill.
pub(crate) struct Loaded {
    pub rings: Vec<Option<Ring>>,
    pub parts: Vec<Part>,
    pub ink: BezPath,
}

pub(crate) fn path_seg(piece: &Piece) -> PathSeg {
    match *piece {
        Piece::Line(a, b) => PathSeg::Line(Line::new(a, b)),
        Piece::Quad(q) => PathSeg::Quad(q),
        Piece::Cubic(c) => PathSeg::Cubic(c),
    }
}

pub(crate) fn load(contours: &[Contour]) -> Result<Loaded, PathOpError> {
    let total: usize = contours.iter().map(|c| c.nodes.len()).sum();
    if total > MAX_NODES {
        return Err(PathOpError::TooManyNodes(total));
    }
    let mut rings = Vec::with_capacity(contours.len());
    let mut parts = Vec::new();
    let mut ink = BezPath::new();
    for (ci, c) in contours.iter().enumerate() {
        let ring = Ring::from_contour(c)?;
        if !(ring.closed && ring.len() >= 2 && ring.nodes.iter().all(|r| r.src.is_some())) {
            rings.push(None);
            continue;
        }
        for j in ring.segment_ends() {
            let Some(seg) = ring.seg(j) else { continue };
            let pieces = seg.pieces();
            let last = pieces.len().saturating_sub(1);
            for (k, piece) in pieces.iter().enumerate() {
                if matches!(piece, Piece::Line(a, b) if a == b) {
                    continue;
                }
                let seg = path_seg(piece);
                let start = if k == 0 { ring.prev(j) } else { None };
                let end = (k == last).then_some(j);
                parts.push(Part { seg, contour: ci, start, end });
            }
        }
        ink.extend(ring.to_bez());
        rings.push(Some(ring));
    }
    Ok(Loaded { rings, parts, ink })
}

/// `contours` with the on-curve nodes of each ring moved by `moves[contour][ring node]` and their
/// handles with them; moved points rounded to `grid`.
fn apply_moves(contours: &[Contour], rings: &[Option<Ring>], moves: &[Vec<Vec2>], grid: f64) -> Vec<Contour> {
    let mut out = contours.to_vec();
    for ((contour, ring), by) in out.iter_mut().zip(rings).zip(moves) {
        let Some(ring) = ring else { continue };
        let n = contour.nodes.len();
        let mut shift = vec![Vec2::ZERO; n];
        for (j, r) in ring.nodes.iter().enumerate() {
            let Some(s) = r.src else { continue };
            let db = by.get(j).copied().unwrap_or(Vec2::ZERO);
            let da = ring.prev(j).and_then(|p| by.get(p)).copied().unwrap_or(Vec2::ZERO);
            if let Some(v) = shift.get_mut(s) {
                *v = db;
            }
            let k = r.ctrl.len();
            for i in 0..k {
                let d = match (k, i) {
                    (1, _) => (da + db) * 0.5,
                    (_, 0) => da,
                    (_, i) if i + 1 == k => db,
                    (_, i) => da.lerp(db, i as f64 / (k - 1) as f64),
                };
                // The handles of the segment that ends at node `s` come right before it in the
                // list, wrapping round in a closed contour.
                if let Some(v) = shift.get_mut((s + n - k + i) % n.max(1)) {
                    *v = d;
                }
            }
        }
        for (node, d) in contour.nodes.iter_mut().zip(shift) {
            if d != Vec2::ZERO {
                node.point = round_to_grid(node.point + d, grid);
            }
        }
    }
    out
}

/// `contours` with every point mapped by `f` and rounded to `grid`.
fn map_points(contours: &[Contour], grid: f64, f: impl Fn(Point) -> Point) -> Vec<Contour> {
    let mut out = contours.to_vec();
    for node in out.iter_mut().flat_map(|c| c.nodes.iter_mut()) {
        node.point = round_to_grid(f(node.point), grid);
    }
    out
}

fn finite(values: &[(&str, f64)]) -> Result<(), PathOpError> {
    match values.iter().find(|(_, v)| !v.is_finite()) {
        Some((name, v)) => Err(PathOpError::Invalid(format!("{name} must be a finite number, got {v}"))),
        None => Ok(()),
    }
}

/// The horizontal extents of the vertical stems of a joined shape.
fn vertical_stems(shape: &[Contour], work: &mut usize) -> Result<Vec<(f64, f64)>, PathOpError> {
    let loaded = load(shape)?;
    let options = StemOptions { direction: Some(StemDirection::Vertical), max_width: MAX_FILTER_STEM, ..StemOptions::default() };
    Ok(vertical_extents(&stems::find_within(&loaded.parts, &loaded.ink, &options, work)))
}

/// The vertical stems' horizontal extents, overlapping ones joined, left to right.
fn vertical_extents(found: &[Found]) -> Vec<(f64, f64)> {
    let mut spans: Vec<(f64, f64)> = found
        .iter()
        .filter(|f| f.stem.direction == StemDirection::Vertical)
        .map(|f| {
            let xs = [f.stem.first.p0.x, f.stem.first.p1.x, f.stem.second.p0.x, f.stem.second.p1.x];
            (xs.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(f64::NEG_INFINITY, f64::max))
        })
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (l, r) in spans {
        match out.last_mut() {
            Some(last) if l <= last.1 => last.1 = last.1.max(r),
            _ => out.push((l, r)),
        }
    }
    out
}

/// The piecewise-linear map through `points` (old, new), with `slope` beyond both ends.
fn piecewise(points: &[(f64, f64)], slope: f64, x: f64) -> f64 {
    let (Some(&(x0, y0)), Some(&(xn, yn))) = (points.first(), points.last()) else { return x };
    if x <= x0 {
        return y0 + (x - x0) * slope;
    }
    if x >= xn {
        return yn + (x - xn) * slope;
    }
    for w in points.windows(2) {
        if let [(a, fa), (b, fb)] = *w
            && a <= x
            && x <= b
            && b > a
        {
            return fa + (fb - fa) * (x - a) / (b - a);
        }
    }
    x
}

// ── Adjust Stems ────────────────────────────────────────────────────────────────────────────────

fn check_rules(rules: &[StemRule], which: &str) -> Result<(), PathOpError> {
    if rules.len() > MAX_RULES {
        return Err(PathOpError::Invalid(format!("{} {which} rules; at most {MAX_RULES} are allowed", rules.len())));
    }
    for r in rules {
        finite(&[("from", r.from), ("to", r.to), ("set", r.set.unwrap_or(0.0)), ("offset", r.offset.unwrap_or(0.0))])?;
        if r.from < 0.0 || r.to < r.from {
            return Err(PathOpError::Invalid(format!("a {which} rule's range must run from 0 or more up to `to`, got {} to {}", r.from, r.to)));
        }
        match (r.set, r.offset) {
            (Some(_), Some(_)) | (None, None) => {
                return Err(PathOpError::Invalid(format!("a {which} rule takes `set` or `offset`, one of them")));
            }
            (Some(set), None) if set < MIN_STEM_WIDTH => {
                return Err(PathOpError::Invalid(format!("`set` must be at least {MIN_STEM_WIDTH}, got {set}")));
            }
            (None, Some(offset)) if offset.abs() > MAX_FILTER_STEM => {
                return Err(PathOpError::Invalid(format!("`offset` must be within ±{MAX_FILTER_STEM}, got {offset}")));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The ring nodes (contour, node) that carry one side of a stem running `direction`.
fn side_nodes(side: &Side, parts: &[Part], direction: StemDirection) -> Vec<(usize, usize)> {
    let node = |part: &Part, start: bool| (if start { part.start } else { part.end }).map(|j| (part.contour, j));
    match *side {
        Side::Edge(p) => parts.get(p).map(|part| [node(part, true), node(part, false)].into_iter().flatten().collect()).unwrap_or_default(),
        Side::At(p, t) => {
            let Some(part) = parts.get(p) else { return Vec::new() };
            if t <= 0.01 {
                return node(part, true).into_iter().collect();
            }
            if t >= 0.99 {
                return node(part, false).into_iter().collect();
            }
            let run = if direction == StemDirection::Vertical { Vec2::new(0.0, 1.0) } else { Vec2::new(1.0, 0.0) };
            let parallel = |at: f64| stems::tangent(&part.seg, at).is_some_and(|tau| tau.cross(run).abs() <= ROUND_NODE_DEGREES.to_radians().sin());
            let order = if t < 0.5 { [true, false] } else { [false, true] };
            order
                .into_iter()
                .find(|&start| parallel(if start { 0.0 } else { 1.0 }) && node(part, start).is_some())
                .and_then(|start| node(part, start))
                .into_iter()
                .collect()
        }
    }
}

/// Changes the widths of the horizontal and vertical stems that `options`' rules name.
pub fn adjust_stems(contours: &[Contour], options: &AdjustStems) -> Result<Adjusted, PathOpError> {
    let mut work = usize::MAX;
    adjust_stems_within(contours, None, options, &mut work)
}

/// [`adjust_stems`] drawing its stem detection from `work`, a budget shared by every layer a
/// filter runs on; it is left at 0 when it ran out. `whole`: the drawing that `contours` are a part of.
pub fn adjust_stems_within(
    contours: &[Contour],
    whole: Option<&[Contour]>,
    options: &AdjustStems,
    work: &mut usize,
) -> Result<Adjusted, PathOpError> {
    check_rules(&options.vertical, "vertical")?;
    check_rules(&options.horizontal, "horizontal")?;
    let all = || options.vertical.iter().chain(&options.horizontal);
    let Some(widest) = all().map(|r| r.to).reduce(f64::max) else {
        return Ok(Adjusted { contours: contours.to_vec(), stems: 0 });
    };
    let narrowest = all().map(|r| r.from).fold(f64::INFINITY, f64::min);
    let loaded = load(contours)?;
    let wanted = StemOptions { min_width: narrowest.max(0.0), max_width: widest.min(MAX_FILTER_STEM) + 1e-6, ..StemOptions::default() };
    let joined = stems::join(whole.unwrap_or(contours), work);
    // The points of the joined shape, when the stems were found on that and not on the contours.
    let mut outside: Option<HashSet<(i64, i64)>> = None;
    let found = match (joined.as_deref(), whole) {
        (None, None) => stems::find_within(&loaded.parts, &loaded.ink, &wanted, work),
        (joined, _) => {
            let shape = joined.or(whole).unwrap_or(contours);
            outside = Some(shape.iter().flat_map(|c| &c.nodes).map(|n| stems::key(n.point)).collect());
            let shape = load(shape)?;
            let mut found = stems::find_within(&shape.parts, &shape.ink, &wanted, work);
            // Finding the sides of a stem looks at every part of the drawing.
            *work = work.saturating_sub(found.len().saturating_mul(2 * loaded.parts.len()));
            for f in &mut found {
                f.sides = [&f.stem.first, &f.stem.second].map(|edge| stems::sides_on(edge, f.stem.round, &loaded.parts));
            }
            found
        }
    };
    let mut acc: Vec<Vec<Sums>> = loaded.rings.iter().map(|r| vec![Sums::default(); r.as_ref().map_or(0, Ring::len)]).collect();
    let mut changed = 0;
    for f in &found {
        let (rules, vertical) = match f.stem.direction {
            StemDirection::Vertical => (&options.vertical, true),
            StemDirection::Horizontal => (&options.horizontal, false),
            StemDirection::Diagonal => continue,
        };
        let w = f.stem.width;
        let Some(rule) = rules.iter().find(|r| w >= r.from - 1e-6 && w <= r.to + 1e-6) else { continue };
        let new = rule.set.unwrap_or(w + rule.offset.unwrap_or(0.0));
        if new < MIN_STEM_WIDTH {
            return Err(PathOpError::Invalid(format!("a stem {} units wide would become {} units wide", round2(w), round2(new))));
        }
        let change = new - w;
        if change.abs() < 1e-9 {
            continue;
        }
        let moves = if vertical {
            [-change / 2.0, change / 2.0]
        } else {
            let on = |l: &Line| {
                let y = (l.p0.y + l.p1.y) / 2.0;
                options.fixed_heights.iter().any(|h| (h - y).abs() <= ON_LINE)
            };
            match (on(&f.stem.first), on(&f.stem.second)) {
                (true, true) => continue,
                (true, false) => [0.0, change],
                (false, true) => [-change, 0.0],
                (false, false) => [-change / 2.0, change / 2.0],
            }
        };
        let nodes: Vec<Vec<(usize, usize)>> =
            f.sides.iter().map(|list| list.iter().flat_map(|s| side_nodes(s, &loaded.parts, f.stem.direction)).collect()).collect();
        if nodes.iter().any(Vec::is_empty) {
            continue;
        }
        if let Some(outside) = &outside {
            // What ends inside the stem stays inside.
            let [low, high] = moves;
            let own: HashSet<(usize, usize)> = nodes.iter().flatten().copied().collect();
            for (c, (ring, slots)) in loaded.rings.iter().zip(&mut acc).enumerate() {
                for (j, (r, slot)) in ring.iter().flat_map(|r| &r.nodes).zip(slots).enumerate() {
                    if own.contains(&(c, j)) || outside.contains(&stems::key(r.node.point)) {
                        continue;
                    }
                    let Some(t) = f.stem.across(r.node.point) else { continue };
                    slot.add(vertical, low + (high - low) * t);
                }
            }
        }
        for (list, by) in nodes.iter().zip(moves) {
            for &(c, j) in list {
                if let Some(slot) = acc.get_mut(c).and_then(|r| r.get_mut(j)) {
                    slot.add(vertical, by);
                }
            }
        }
        changed += 1;
    }
    let moves: Vec<Vec<Vec2>> = acc.iter().map(|r| r.iter().map(Sums::mean).collect()).collect();
    Ok(Adjusted { contours: apply_moves(contours, &loaded.rings, &moves, options.grid), stems: changed })
}

/// The moves one node gets from the stem edges it lies on: sums and counts per axis.
#[derive(Clone, Copy, Debug, Default)]
struct Sums {
    x: f64,
    nx: u32,
    y: f64,
    ny: u32,
}

impl Sums {
    fn add(&mut self, vertical: bool, by: f64) {
        if vertical {
            self.x += by;
            self.nx += 1;
        } else {
            self.y += by;
            self.ny += 1;
        }
    }

    fn mean(&self) -> Vec2 {
        let mean = |sum: f64, n: u32| if n > 0 { sum / f64::from(n) } else { 0.0 };
        Vec2::new(mean(self.x, self.nx), mean(self.y, self.ny))
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

// ── Change Weight ───────────────────────────────────────────────────────────────────────────────

/// Makes every stem `amount` thicker (see the module table).
pub fn change_weight(contours: &[Contour], options: &ChangeWeight) -> Result<Reshaped, PathOpError> {
    let mut work = usize::MAX;
    change_weight_within(contours, None, options, &mut work)
}

/// [`change_weight`] drawing its ink tests from `work`, with `whole` as [`adjust_stems_within`] takes it.
pub fn change_weight_within(
    contours: &[Contour],
    whole: Option<&[Contour]>,
    options: &ChangeWeight,
    work: &mut usize,
) -> Result<Reshaped, PathOpError> {
    let o = options;
    finite(&[
        ("amount", o.amount),
        ("amount of level strokes", o.level),
        ("em", o.em),
        ("bottom", o.bottom),
        ("top", o.top),
        ("serif height", o.serif_height),
    ])?;
    for (name, amount) in [("amount", o.amount), ("amount of level strokes", o.level)] {
        if amount.abs() > MAX_WEIGHT_CHANGE {
            return Err(PathOpError::Invalid(format!("the {name} must be within ±{MAX_WEIGHT_CHANGE}, got {amount}")));
        }
    }
    if let Some(strokes) = &o.strokes {
        strokes.check()?;
    }
    if o.method == WeightMethod::Lcg && o.top <= o.bottom {
        return Err(PathOpError::Invalid(format!("the top zone ({}) must be above the bottom zone ({})", o.top, o.bottom)));
    }
    if o.serif_height < 0.0 {
        return Err(PathOpError::Invalid(format!("the serif height must be 0 or more, got {}", o.serif_height)));
    }
    let as_it_is = |share: f64| Reshaped { contours: contours.to_vec(), width_change: 0.0, rebuilt: false, map: PositionMap::Stay, share };
    let loaded = load(contours)?;
    let all = whole.unwrap_or(contours);
    let around = load(all)?;
    let joined = stems::join(all, work);
    let covered = match &joined {
        Some(_) => covered(&loaded.rings, &around.ink, work),
        None => HashSet::new(),
    };
    let ink_left = sides(&loaded, work);

    let extents = if o.counters == CounterMode::Retain { vertical_stems(joined.as_deref().unwrap_or(all), work)? } else { Vec::new() };
    // Where each stem goes: the first one stays, and the next ones make room for what lies between their middles.
    let thicker = |(l, r): &(f64, f64)| o.strokes.map_or(o.amount, |strokes| strokes.becomes(r - l) - (r - l));
    let steps = extents.iter().zip(extents.iter().skip(1)).map(|(a, b)| (thicker(a) + thicker(b)) / 2.0);
    let starts: Vec<f64> = std::iter::once(0.0)
        .chain(steps.scan(0.0, |sum, step| {
            *sum += step;
            Some(*sum)
        }))
        .collect();
    let start = |i: usize, share: f64| match &o.strokes {
        Some(_) => starts.get(i).copied().unwrap_or(0.0) * share,
        None => o.amount * share * i as f64,
    };
    let gain = match &o.strokes {
        Some(strokes) => {
            let around_left = if whole.is_some() { sides(&around, work) } else { ink_left.clone() };
            // The contours are the first ones of the whole.
            match strokes::gains(&loaded.rings, &around.rings, &around_left, strokes, work) {
                Some(gain) => gain,
                None => return Ok(as_it_is(0.0)),
            }
        }
        None => Gain::Axes(Vec2::new(o.amount, o.level) / 2.0),
    };
    let inside = |c: usize, j: usize| covered.contains(&(c, j));
    let Some(mut weigh) = Weigh::new(&loaded.rings, &around.rings, &ink_left, inside, gain, work) else { return Ok(as_it_is(0.0)) };
    let (s, bottom, top) = (o.serif_height.min((o.top - o.bottom) / 2.0), o.bottom, o.top);
    for share in SHARES {
        // Each stem moves right by what the stems before it gain; the counters between stems stretch to match. Beyond the first and
        // the last stem the slope is 1: everything there moves with that stem.
        let spread = extents.iter().enumerate().flat_map(|(i, (l, r))| [*l, *r].map(|x| (x, x + start(i, share))));
        let points: Vec<(f64, f64)> = spread.collect();
        let map = if points.is_empty() { PositionMap::Stay } else { PositionMap::Columns { points, slope: 1.0, slant: 0.0 } };
        let across = |x: f64| map.apply(Point::new(x, 0.0)).x - x;
        let up = |y: f64, h: f64| -> f64 {
            if o.method != WeightMethod::Lcg {
                return 0.0;
            }
            let (lo, hi) = (bottom + s, top - s);
            if y <= lo {
                h
            } else if y >= hi {
                -h
            } else {
                h - 2.0 * h * (y - lo) / (hi - lo)
            }
        };
        let places = weigh.places(share, &Shift { across: &across, up: &up }, o.grid);
        let one = |((contour, ring), to): ((&Contour, &Option<Ring>), &Vec<Point>)| match ring {
            Some(ring) => weight::written(contour, ring, to, &weight::follow(ring, to, o.grid)),
            // An open path has no inside: it only goes along with the stems.
            None => {
                let mut contour = contour.clone();
                for node in &mut contour.nodes {
                    let more = across(node.point.x);
                    if more != 0.0 {
                        node.point = round_to_grid(node.point + Vec2::new(more, 0.0), o.grid);
                    }
                }
                contour
            }
        };
        let out: Vec<Contour> = contours.iter().zip(&loaded.rings).zip(&places).map(one).collect();
        if !weight::flaws_but(contours, &out, o.em.max(1.0), o.strokes.is_some(), work)?.is_empty() {
            continue;
        }
        let width_change = start(extents.len().saturating_sub(1), share);
        // A stroke that gets thinner by an amount keeps a part of itself: the drawing then did not go all the way.
        let share = if o.amount < 0.0 && o.strokes.is_none() { share * weigh.least_part(o.amount.abs()) } else { share };
        if o.cleanup {
            let cleaned = remove_overlap(&out, OverlapOptions { grid: o.grid.max(0.0), open_paths: OpenPaths::Keep })?;
            return Ok(Reshaped { contours: cleaned, width_change, rebuilt: true, map, share });
        }
        return Ok(Reshaped { contours: out, width_change, rebuilt: false, map, share });
    }
    Ok(as_it_is(0.0))
}

/// For each ring, whether the ink lies left of its direction.
fn sides(loaded: &Loaded, work: &mut usize) -> Vec<bool> {
    let side_start = SIDE_WORK.min(*work);
    let mut budget = side_start;
    let cost = loaded.ink.elements().len().max(1);
    // The pieces each contour's side tests look at, gathered once.
    let mut samples: Vec<Vec<&Part>> = vec![Vec::new(); loaded.rings.len()];
    for part in &loaded.parts {
        if let Some(list) = samples.get_mut(part.contour)
            && list.len() < SIDE_SAMPLES
        {
            list.push(part);
        }
    }
    let ink_left: Vec<bool> = loaded
        .rings
        .iter()
        .zip(&samples)
        .map(|(ring, parts)| ring.as_ref().is_some_and(|ring| ink_on_left(ring, parts, loaded, &mut budget, cost)))
        .collect();
    // Side tests cut short by the caller's budget, not this call's own, use it all up.
    *work = if budget < cost.saturating_mul(2) && side_start == *work { 0 } else { work.saturating_sub(side_start.saturating_sub(budget)) };
    ink_left
}

/// The closed `contours` as rings, `None` for the others, and for each whether the ink lies left of its direction.
pub(crate) fn sided(contours: &[Contour], work: &mut usize) -> Result<(Vec<Option<Ring>>, Vec<bool>), PathOpError> {
    let loaded = load(contours)?;
    let left = sides(&loaded, work);
    Ok((loaded.rings, left))
}

/// The segments (contour, ring node they end at) with ink on both sides all along: they lie inside the shape.
fn covered(rings: &[Option<Ring>], ink: &BezPath, work: &mut usize) -> HashSet<(usize, usize)> {
    let cost = 6 * ink.elements().len().max(1);
    let mut out = HashSet::new();
    for (c, ring) in rings.iter().enumerate().filter_map(|(c, r)| Some((c, r.as_ref()?))) {
        for j in ring.segment_ends() {
            let Some(left) = work.checked_sub(cost) else {
                *work = 0;
                return out;
            };
            *work = left;
            let Some(seg) = ring.seg(j) else { continue };
            let pieces: Vec<PathSeg> = seg.pieces().iter().map(path_seg).collect();
            let inside = |piece: &PathSeg, t: f64| {
                stems::tangent(piece, t).is_some_and(|d| {
                    let (p, side) = (piece.eval(t), Vec2::new(-d.y, d.x) * PROBE);
                    ink.winding(p + side) != 0 && ink.winding(p - side) != 0
                })
            };
            if !pieces.is_empty() && pieces.iter().all(|piece| [0.25, 0.5, 0.75].into_iter().all(|t| inside(piece, t))) {
                out.insert((c, j));
            }
        }
    }
    out
}

/// Whether the ink lies left of the direction of travel of ring `ci`: tested beside a few of its
/// pieces, else read from its direction (counter-clockwise outer contours).
fn ink_on_left(ring: &Ring, parts: &[&Part], loaded: &Loaded, budget: &mut usize, cost: usize) -> bool {
    let mut votes = 0i32;
    for part in parts {
        let Some(after) = budget.checked_sub(2 * cost) else { break };
        *budget = after;
        let Some(t) = stems::tangent(&part.seg, 0.5) else { continue };
        let m = part.seg.eval(0.5);
        let left = Vec2::new(-t.y, t.x) * PROBE;
        match (loaded.ink.winding(m + left) != 0, loaded.ink.winding(m - left) != 0) {
            (true, false) => votes += 1,
            (false, true) => votes -= 1,
            _ => {}
        }
    }
    if votes == 0 { ring.area() > 0.0 } else { votes > 0 }
}

// ── Condense / Extend ───────────────────────────────────────────────────────────────────────────

/// Narrows or widens the outline, holding the vertical stems' widths (see the module table).
pub fn condense_extend(contours: &[Contour], options: &CondenseExtend) -> Result<Reshaped, PathOpError> {
    let mut work = usize::MAX;
    condense_extend_within(contours, None, options, &mut work)
}

/// [`condense_extend`] drawing its stem detection from `work`, with `whole` as [`adjust_stems_within`] takes it.
pub fn condense_extend_within(
    contours: &[Contour],
    whole: Option<&[Contour]>,
    options: &CondenseExtend,
    work: &mut usize,
) -> Result<Reshaped, PathOpError> {
    let o = options;
    finite(&[
        ("counter scale", o.counter_scale),
        ("counter add", o.counter_add),
        ("sidebearing scale", o.sidebearing_scale),
        ("sidebearing add", o.sidebearing_add),
        ("italic angle", o.italic_angle),
        ("width", o.width),
    ])?;
    for (name, scale) in [("counter scale", o.counter_scale), ("sidebearing scale", o.sidebearing_scale)] {
        if scale <= 0.0 || scale > MAX_SCALE {
            return Err(PathOpError::Invalid(format!("the {name} must be above 0% and at most {}%, got {}%", MAX_SCALE * 100.0, scale * 100.0)));
        }
    }
    for (name, add) in [("counter add", o.counter_add), ("sidebearing add", o.sidebearing_add)] {
        if add.abs() > MAX_ADD {
            return Err(PathOpError::Invalid(format!("the {name} must be within ±{MAX_ADD}, got {add}")));
        }
    }
    if o.italic_angle.abs() > MAX_ITALIC_ANGLE {
        return Err(PathOpError::Invalid(format!("the italic angle must be within ±{MAX_ITALIC_ANGLE}°, got {}", o.italic_angle)));
    }
    let slant = o.italic_angle.to_radians().tan();
    let upright = map_points(whole.unwrap_or(contours), 0.0, |p| Point::new(p.x - p.y * slant, p.y));
    let mut bounds: Option<Rect> = None;
    for c in &upright {
        let path = c.to_bez()?;
        if path.elements().len() < 2 {
            continue;
        }
        let b = path.bounding_box();
        bounds = Some(bounds.map_or(b, |r| r.union(b)));
    }
    let Some(bounds) = bounds else {
        return Ok(Reshaped { contours: contours.to_vec(), width_change: 0.0, rebuilt: false, map: PositionMap::Stay, share: 1.0 });
    };
    let (xmin, xmax) = (bounds.x0, bounds.x1);
    let joined = stems::join(&upright, work);
    let found = vertical_stems(joined.as_deref().unwrap_or(&upright), work)?;
    let stems: Vec<(f64, f64)> = found.into_iter().map(|(l, r)| (l.max(xmin), r.min(xmax))).filter(|(l, r)| r > l).collect();

    let lsb = xmin;
    let rsb = o.width - xmax;
    let mut points = vec![(xmin, lsb * o.sidebearing_scale + o.sidebearing_add)];
    let mut at = xmin;
    for (i, &(l, r)) in stems.iter().enumerate() {
        let gap = (l - at) * o.counter_scale + if i > 0 { o.counter_add } else { 0.0 };
        let new = points.last().map_or(0.0, |p| p.1) + gap.max(0.0);
        points.push((l, new));
        points.push((r, new + (r - l)));
        at = r;
    }
    let tail = points.last().map_or(0.0, |p| p.1) + (xmax - at) * o.counter_scale;
    points.push((xmax, tail));
    // The advance lies on the grid, as the nodes do.
    let new_width = round_to_grid(Point::new(tail + rsb * o.sidebearing_scale + o.sidebearing_add, 0.0), o.grid).x;
    let map = PositionMap::Columns { points, slope: o.counter_scale, slant };
    let out = map_points(contours, o.grid, |p| map.apply(p));
    Ok(Reshaped { contours: out, width_change: new_width - o.width, rebuilt: false, map, share: 1.0 })
}

// ── Change x-Height ─────────────────────────────────────────────────────────────────────────────

/// Moves the x-height from `from` to `to` (see the module table).
pub fn change_x_height(contours: &[Contour], options: &ChangeXHeight) -> Result<Vec<Contour>, PathOpError> {
    let o = options;
    finite(&[("from", o.from), ("to", o.to), ("serif height", o.serif_height), ("ascender", o.ascender)])?;
    let s = o.serif_height;
    if s < 0.0 {
        return Err(PathOpError::Invalid(format!("the serif height must be 0 or more, got {s}")));
    }
    if o.from - 2.0 * s <= 0.0 || o.to - 2.0 * s <= 0.0 {
        return Err(PathOpError::Invalid(format!("both x-heights must be more than twice the serif height ({s}): from {} to {}", o.from, o.to)));
    }
    let total: usize = contours.iter().map(|c| c.nodes.len()).sum();
    if total > MAX_NODES {
        return Err(PathOpError::TooManyNodes(total));
    }
    Ok(map_points(contours, o.grid, |p| Point::new(p.x, o.map_y(p.y))))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::contours_from_bez;
    use crate::stems::detect_stems;

    fn h() -> Vec<Contour> {
        let mut p = BezPath::new();
        let pts = [
            (0.0, 0.0),
            (80.0, 0.0),
            (80.0, 300.0),
            (520.0, 300.0),
            (520.0, 0.0),
            (600.0, 0.0),
            (600.0, 700.0),
            (520.0, 700.0),
            (520.0, 360.0),
            (80.0, 360.0),
            (80.0, 700.0),
            (0.0, 700.0),
        ];
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 {
                p.move_to((x, y));
            } else {
                p.line_to((x, y));
            }
        }
        p.close_path();
        contours_from_bez(&p)
    }

    fn outline(contours: &[Contour]) -> BezPath {
        let mut p = BezPath::new();
        for c in contours {
            p.extend(c.to_bez().unwrap());
        }
        p
    }

    fn widths(contours: &[Contour], direction: StemDirection) -> Vec<f64> {
        let mut w: Vec<f64> = detect_stems(&outline(contours), &StemOptions::default())
            .iter()
            .filter(|s| s.direction == direction)
            .map(|s| (s.width * 1e6).round() / 1e6)
            .collect();
        w.sort_by(f64::total_cmp);
        w
    }

    #[test]
    fn rules_pick_stems_by_width_and_horizontal_edges_on_fixed_heights_stay() {
        let rule = |from, to, set, offset| StemRule { from, to, set, offset };
        let out = adjust_stems(
            &h(),
            &AdjustStems {
                vertical: vec![rule(70.0, 90.0, None, Some(20.0))],
                horizontal: vec![rule(50.0, 70.0, Some(40.0), None)],
                ..AdjustStems::default()
            },
        )
        .unwrap();
        assert_eq!(out.stems, 3);
        assert_eq!(widths(&out.contours, StemDirection::Vertical), vec![100.0, 100.0]);
        assert_eq!(widths(&out.contours, StemDirection::Horizontal), vec![40.0]);
        let xs: Vec<f64> = out.contours[0].nodes.iter().map(|n| n.point.x).collect();
        assert!(xs.contains(&-10.0) && xs.contains(&90.0) && xs.contains(&610.0), "both edges move by half: {xs:?}");

        // Out of range: nothing changes.
        let none = adjust_stems(&h(), &AdjustStems { vertical: vec![rule(100.0, 200.0, Some(50.0), None)], ..AdjustStems::default() }).unwrap();
        assert_eq!((none.stems, none.contours), (0, h()));

        // A crossbar whose lower edge lies on a fixed height keeps that edge.
        let fixed = adjust_stems(
            &h(),
            &AdjustStems { horizontal: vec![rule(60.0, 60.0, None, Some(20.0))], fixed_heights: vec![300.0], ..AdjustStems::default() },
        )
        .unwrap();
        let ys: Vec<f64> = fixed.contours[0].nodes.iter().map(|n| n.point.y).collect();
        assert!(ys.contains(&300.0) && ys.contains(&380.0), "{ys:?}");

        assert!(adjust_stems(&h(), &AdjustStems { vertical: vec![rule(70.0, 90.0, None, Some(-85.0))], ..AdjustStems::default() }).is_err());
        assert!(adjust_stems(&h(), &AdjustStems { vertical: vec![rule(70.0, 90.0, Some(5.0), Some(1.0))], ..AdjustStems::default() }).is_err());
        assert!(adjust_stems(&h(), &AdjustStems { vertical: vec![rule(90.0, 70.0, Some(5.0), None)], ..AdjustStems::default() }).is_err());
    }

    /// [`h`] as three rectangles; the crossbar ends 20 units inside the stems, or at their edges.
    fn h_of_three(deep: f64) -> Vec<Contour> {
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| crate::fixtures::rect(x0, y0, x1, y1);
        vec![rect(0.0, 0.0, 80.0, 700.0), rect(520.0, 0.0, 600.0, 700.0), rect(80.0 - deep, 300.0, 520.0 + deep, 360.0)]
    }

    fn joined(contours: &[Contour]) -> Vec<Contour> {
        stems::join(contours, &mut { usize::MAX }).unwrap_or_else(|| contours.to_vec())
    }

    /// The area in which two drawings differ is as good as nothing.
    fn same(a: &[Contour], b: &[Contour]) -> bool {
        let area = |op| crate::boolean(a, b, op, 0.0).unwrap().iter().map(|c| c.to_bez().unwrap().area()).sum::<f64>();
        area(crate::BoolOp::Union) - area(crate::BoolOp::Intersection) < 1.0
    }

    #[test]
    fn a_letter_changes_alike_in_one_piece_and_in_several() {
        for deep in [0.0, 20.0] {
            let pieces = h_of_three(deep);
            assert_eq!(widths(&pieces, StemDirection::Vertical), vec![80.0, 80.0], "{deep}");
            for scale in [0.65, 1.4] {
                let o = CondenseExtend {
                    counter_scale: scale,
                    counter_add: 0.0,
                    sidebearing_scale: 0.85,
                    sidebearing_add: 0.0,
                    italic_angle: 0.0,
                    width: 700.0,
                    grid: 0.0,
                };
                let (one, several) = (condense_extend(&h(), &o).unwrap(), condense_extend(&pieces, &o).unwrap());
                assert!((one.width_change - several.width_change).abs() < 1e-6, "{deep} {scale}");
                assert!(same(&one.contours, &joined(&several.contours)), "{deep} {scale}: {:?}", several.contours);
                // The crossbar and the right stem are parts: the left stem alone moves as in the whole.
                let part = condense_extend_within(&pieces[..1], Some(&pieces), &o, &mut { usize::MAX }).unwrap();
                assert_eq!((&part.contours[0], part.width_change), (&several.contours[0], several.width_change));
            }
            for offset in [20.0, -50.0] {
                let rule = StemRule { from: 70.0, to: 90.0, set: None, offset: Some(offset) };
                let o = AdjustStems { vertical: vec![rule], ..AdjustStems::default() };
                let (one, several) = (adjust_stems(&h(), &o).unwrap(), adjust_stems(&pieces, &o).unwrap());
                assert_eq!((one.stems, several.stems), (2, 2), "{deep} {offset}");
                assert!(same(&one.contours, &joined(&several.contours)), "{deep} {offset}: {:?}", several.contours);
            }
        }
        // A bar that ends at the edge of a stem goes on with it when the stem gets thinner.
        for (amount, deep) in [(20.0, 20.0), (-36.0, 20.0), (-36.0, 0.0), (-36.0, 75.0)] {
            let o = ChangeWeight {
                strokes: None,
                amount,
                level: amount,
                em: 1000.0,
                method: WeightMethod::Lcg,
                bottom: 0.0,
                top: 700.0,
                serif_height: 0.0,
                counters: CounterMode::Retain,
                cleanup: false,
                grid: 0.0,
            };
            let (one, several) = (change_weight(&h(), &o).unwrap(), change_weight(&h_of_three(deep), &o).unwrap());
            assert_eq!(one.width_change, several.width_change);
            assert_eq!(joined(&several.contours).len(), 1, "{amount} {deep}: it stays in one piece: {:?}", several.contours);
            assert_eq!(widths(&several.contours, StemDirection::Vertical), vec![80.0 + amount; 2], "{amount} {deep}");
        }
    }

    #[test]
    fn change_weight_lcg_keeps_the_zones_and_retain_keeps_the_counter() {
        let o = ChangeWeight {
            strokes: None,
            amount: 20.0,
            level: 20.0,
            em: 1000.0,
            method: WeightMethod::Lcg,
            bottom: 0.0,
            top: 700.0,
            serif_height: 0.0,
            counters: CounterMode::Squish,
            cleanup: false,
            grid: 0.0,
        };
        let out = change_weight(&h(), &o).unwrap();
        let b = outline(&out.contours).bounding_box();
        assert!((b.y0 - 0.0).abs() < 1e-9 && (b.y1 - 700.0).abs() < 1e-9, "{b:?}");
        assert!((b.x0 + 10.0).abs() < 1e-9 && (b.x1 - 610.0).abs() < 1e-9, "{b:?}");
        assert_eq!(widths(&out.contours, StemDirection::Vertical), vec![100.0, 100.0]);
        assert_eq!(out.width_change, 0.0);

        let cjk = change_weight(&h(), &ChangeWeight { method: WeightMethod::Cjk, ..o.clone() }).unwrap();
        let b = outline(&cjk.contours).bounding_box();
        assert!((b.y0 + 10.0).abs() < 1e-9 && (b.y1 - 710.0).abs() < 1e-9, "cjk only expands: {b:?}");

        let retain = change_weight(&h(), &ChangeWeight { counters: CounterMode::Retain, grid: 1.0, ..o.clone() }).unwrap();
        assert_eq!(retain.width_change, 20.0);
        let xs: Vec<f64> = retain.contours[0].nodes.iter().map(|n| n.point.x).collect();
        assert!(xs.contains(&90.0) && xs.contains(&530.0), "the counter stays 440 wide: {xs:?}");

        assert!(change_weight(&h(), &ChangeWeight { top: 0.0, ..o.clone() }).is_err());
        assert!(change_weight(&h(), &ChangeWeight { amount: f64::NAN, ..o }).is_err());
    }

    #[test]
    fn a_small_counter_stays_open_and_a_sharp_corner_does_not_shoot_out() {
        let o = ChangeWeight {
            strokes: None,
            amount: 60.0,
            level: 60.0,
            em: 1000.0,
            method: WeightMethod::Cjk,
            bottom: 0.0,
            top: 0.0,
            serif_height: 0.0,
            counters: CounterMode::Squish,
            cleanup: false,
            grid: 1.0,
        };
        // A counter 40 units wide, of which each side may take three tenths.
        let ring = vec![crate::fixtures::rect(0.0, 0.0, 200.0, 500.0), crate::fixtures::rect(80.0, 80.0, 120.0, 420.0).reversed().unwrap()];
        let out = change_weight(&ring, &o).unwrap();
        let xs = |c: &Contour| c.nodes.iter().map(|n| n.point.x).fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
        assert_eq!((xs(&out.contours[0]), xs(&out.contours[1]), out.share), ((-30.0, 230.0), (92.0, 108.0), 1.0));

        let node = |x: f64, y: f64| crate::Node::new(Point::new(x, y), crate::NodeKind::Line);
        let spike = Contour::new(true, vec![node(0.0, 0.0), node(20.0, 0.0), node(10.0, 600.0)]);
        let out = change_weight(&[spike], &o).unwrap();
        let top = out.contours[0].nodes[2].point;
        assert!(top.y > 600.0 && top.y <= 661.0, "at most twice as far as its edges: {top:?}");
    }

    /// An n: the notch between its stem and its arch is no counter, so the stem gains what the leg under the arch gains.
    #[test]
    fn a_stem_beside_an_arch_gains_as_much_as_the_other_leg() {
        let o = ChangeWeight {
            strokes: None,
            amount: 40.0,
            level: 40.0,
            em: 1000.0,
            method: WeightMethod::Cjk,
            bottom: 0.0,
            top: 0.0,
            serif_height: 0.0,
            counters: CounterMode::Squish,
            cleanup: false,
            grid: 1.0,
        };
        let points = [
            (50.0, 0.0),
            (100.0, 0.0),
            (100.0, 400.0),
            (250.0, 400.0),
            (250.0, 0.0),
            (300.0, 0.0),
            (300.0, 460.0),
            (250.0, 500.0),
            (150.0, 500.0),
            (100.0, 455.0),
            (100.0, 500.0),
            (50.0, 500.0),
        ];
        let n = Contour::new(true, points.iter().map(|&(x, y)| crate::Node::new(Point::new(x, y), crate::NodeKind::Line)).collect());
        let out = change_weight(std::slice::from_ref(&n), &o).unwrap();
        let x = |i: usize| out.contours[0].nodes[i].point.x;
        assert_eq!((x(1) - x(0), x(5) - x(4), out.share), (90.0, 90.0, 1.0));
        assert_eq!((x(1), x(9), x(10)), (120.0, 120.0, 120.0), "the edge of the stem stays upright past the notch");

        let mirrored = Contour::new(true, points.iter().rev().map(|&(x, y)| crate::Node::new(Point::new(-x, y), crate::NodeKind::Line)).collect());
        let out = change_weight(&[mirrored], &o).unwrap();
        let widths = |c: &Contour| {
            let at_the_foot: Vec<f64> = c.nodes.iter().filter(|n| n.point.y < 0.0).map(|n| n.point.x).collect();
            at_the_foot.chunks(2).map(|w| (w[1] - w[0]).abs()).collect::<Vec<_>>()
        };
        assert_eq!(widths(&out.contours[0]), [90.0, 90.0], "whichever way the arch leaves the stem");
    }

    #[test]
    fn condense_keeps_stem_widths_and_scales_the_counter() {
        let o = CondenseExtend {
            counter_scale: 0.8,
            counter_add: 0.0,
            sidebearing_scale: 1.0,
            sidebearing_add: 10.0,
            italic_angle: 0.0,
            width: 700.0,
            grid: 1.0,
        };
        let out = condense_extend(&h(), &o).unwrap();
        for w in widths(&out.contours, StemDirection::Vertical) {
            assert!((w - 80.0).abs() <= 1.0, "{w}");
        }
        let b = outline(&out.contours).bounding_box();
        assert_eq!((b.x0, b.x1), (10.0, 10.0 + 80.0 + 352.0 + 80.0));
        assert!((out.width_change - (10.0 + 512.0 + 110.0 - 700.0)).abs() < 1e-9);

        let odd = condense_extend(&h(), &CondenseExtend { counter_scale: 0.777, ..o.clone() }).unwrap();
        assert_eq!((o.width + odd.width_change).fract(), 0.0);

        // Slanted by 10 degrees, then condensed: the stems still keep their widths.
        let slant = 10f64.to_radians().tan();
        let leaning = map_points(&h(), 0.0, |p| Point::new(p.x + p.y * slant, p.y));
        let out = condense_extend(&leaning, &CondenseExtend { italic_angle: 10.0, grid: 0.0, ..o.clone() }).unwrap();
        let upright = map_points(&out.contours, 0.0, |p| Point::new(p.x - p.y * slant, p.y));
        assert_eq!(widths(&upright, StemDirection::Vertical).iter().map(|w| w.round()).collect::<Vec<_>>(), vec![80.0, 80.0]);

        assert!(condense_extend(&h(), &CondenseExtend { counter_scale: 0.0, ..o }).is_err());
    }

    #[test]
    fn change_x_height_keeps_serifs_and_the_ascender() {
        // Nodes at the baseline serif (10), mid x-height (250), the x-height (500), between it and
        // the ascender (600) and on the ascender (750).
        let c = Contour::new(
            true,
            [(0.0, 10.0), (50.0, 250.0), (100.0, 500.0), (150.0, 600.0), (200.0, 750.0)]
                .iter()
                .map(|&(x, y)| crate::Node::new(Point::new(x, y), crate::NodeKind::Line))
                .collect(),
        );
        let out = change_x_height(&[c], &ChangeXHeight { from: 500.0, to: 540.0, serif_height: 20.0, ascender: 750.0, grid: 0.0 }).unwrap();
        let ys: Vec<f64> = out[0].nodes.iter().map(|n| n.point.y).collect();
        assert_eq!(ys[0], 10.0, "within the serif height of the baseline nothing moves");
        assert!((ys[1] - (20.0 + 230.0 * 500.0 / 460.0)).abs() < 1e-9, "{ys:?}");
        assert_eq!(ys[2], 540.0);
        assert!(ys[3] > 600.0 && ys[3] < 750.0, "{ys:?}");
        assert_eq!(ys[4], 750.0);
        assert!(change_x_height(&[], &ChangeXHeight { from: 30.0, to: 540.0, serif_height: 20.0, ascender: 750.0, grid: 0.0 }).is_err());
    }
}
