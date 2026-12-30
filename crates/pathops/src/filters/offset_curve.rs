//! Offset Curve (`filter.offsetCurve` and its behaviour rows, docs/spec/11-filters.md › Offset
//! Curve).
//!
//! The pen: a point whose path runs in unit direction `t` moves by `k · (−t.y · h, t.x · v)`, the
//! left normal with its x part scaled by the horizontal distance `h` and its y part by the vertical
//! distance `v`. A vertical edge moves by `h`, a horizontal edge by `v`; with `h = v` this is the
//! usual parallel curve. `k` picks the side and a multiple: positive is left of the path direction,
//! negative right.
//!
//! Two ways to build the result:
//!
//! - Exact (the default). Each segment is offset on its own: a line exactly, a curve as cubics
//!   fitted to the true offset and split until they are within [`TOLERANCE`] of it. Offset pieces
//!   meet in a mitre on the outer side of a corner (a bevel past [`crate::stroker::MITER_LIMIT`]) and through the
//!   node on the inner side. A stroke is the union of the two sides of a path. An offset outline is
//!   the union of the outline and the stroke of its paths (positive distances) or the outline less
//!   that stroke (negative ones), so the boolean engine resolves every overlap and loop. Distances
//!   of opposite signs run as two passes, horizontal first.
//! - Keep Compatible ([`super::offset_in_place`]). Every node moves to where the offset lines of its
//!   two segments meet, and every handle is refitted to the new ends, so the result has the same
//!   nodes as the input and stays compatible between masters. Nothing is merged or removed. Where a
//!   stroke is too thin for a negative offset, its edges move by less.
//!
//! Without a stroke, both read the filled side from nesting, as Correct Path Direction does, so a
//! counter shrinks as the outline grows whichever way it is drawn.
//!
//! The pen, the curve fitting, the mitre, the arcs of round caps and the axis-aligned cut come
//! from [`crate::stroker`], which path strokes share. Beyond [`crate::stroker::MITER_LIMIT`] a corner is
//! bevelled, or with Keep Compatible the mitre is shortened.
//!
//! Everything is built as cubics. On a quadratic layer (a quadratic segment in the contours, or
//! [`Context::quadratic`]) the filter rewrites the cubics of the result as quadratic splines
//! within [`crate::QUADRATIC_TOLERANCE`].

use glyphcraft_geom::{ParamCurve, Point, Vec2};

pub use super::offset_in_place::covered_edges;
use super::offset_in_place::{in_place, moved_ring};
use super::round_corners::fill_sides;
use super::{Args, Context, Filter, Input, Item, Param, ParamKind, Slot, Value};
use crate::boolean::takes_part;
use crate::contour::{Contour, Node, NodeKind, RNode, Ring, round_to_grid};
use crate::stroke::CapAxis;
use crate::stroker::{Bez, CapShape, Fit, JOIN_EPSILON, cap_edge, cut_normal, folds, intersect, miter_tip, offset_piece, to_cut, turn_stretches};
use crate::{
    BoolOp, MAX_NODES, OpenPaths, OverlapOptions, PathOpError, QUADRATIC_TOLERANCE, SMOOTH_MAX_DEGREES, boolean, contours_quadratic, make_quadratic,
    remove_overlap,
};

/// Largest distance, in units, either way.
pub const MAX_OFFSET: f64 = 10_000.0;
/// Most distance, in units, between a fitted offset curve and the true offset before the curve is
/// split.
const TOLERANCE: f64 = 0.1;

const CAP_STYLES: &[&str] = &["flat", "square", "round", "roundInset", "aligned"];

pub struct OffsetCurve;

const PARAMS: &[Param] = &[
    Param {
        key: "horizontal",
        label: "Horizontal",
        kind: ParamKind::Number { min: -MAX_OFFSET, max: MAX_OFFSET },
        default: Value::Number(10.0),
        required: true,
        slot: Slot::Position(0),
        doc: "how far vertical edges move, in units: positive grows the outline, negative shrinks it; with a stroke, the width on each side at position 50",
    },
    Param {
        key: "vertical",
        label: "Vertical",
        kind: ParamKind::Number { min: -MAX_OFFSET, max: MAX_OFFSET },
        default: Value::SameAs("horizontal"),
        required: false,
        slot: Slot::Position(1),
        doc: "how far horizontal edges move, in units; the horizontal distance when left out (the dialog's locked state)",
    },
    Param {
        key: "makeStroke",
        label: "Make Stroke",
        kind: ParamKind::Bool,
        default: Value::Bool(false),
        required: false,
        slot: Slot::Position(2),
        doc: "turn every path into a stroke outline around it instead of moving the outline",
    },
    Param {
        key: "autoStroke",
        label: "Auto Stroke",
        kind: ParamKind::Bool,
        default: Value::Bool(false),
        required: false,
        slot: Slot::None,
        doc: "make a centered stroke that keeps the layer's height (the paths are first squeezed vertically by the vertical distance at the top and bottom); `auto` in place of the position in the export string",
    },
    Param {
        key: "position",
        label: "Position",
        kind: ParamKind::Number { min: 0.0, max: 100.0 },
        default: Value::Number(50.0),
        required: false,
        slot: Slot::Position(3),
        doc: "where a stroke lies, in percent: 0 all on the left of the path direction, 100 all on the right, 50 centered; a fraction from 0 to 1 in the export string",
    },
    Param {
        key: "keepCompatible",
        label: "Keep Compatible",
        kind: ParamKind::Bool,
        default: Value::Bool(false),
        required: false,
        slot: Slot::None,
        doc: "move every node and handle in place and add or remove none, so masters stay compatible; less accurate on curves",
    },
    Param {
        key: "capStyle",
        label: "Cap Style",
        kind: ParamKind::Choice(CAP_STYLES),
        default: Value::Word("flat"),
        required: false,
        slot: Slot::None,
        doc: "the ends of open paths in a stroke: flat, square (longer by half the width), round, roundInset (round, within the path's length) or aligned (cut horizontally or vertically)",
    },
];

const DOC: &str = "{glyph: name | glyphs: [names], layer?: id | layers?: [ids] (default: the first master's layer), shapes?: [index] (with `glyph`: the paths to change, instead of all), horizontal: units (-10000 to 10000), vertical?: units (-10000 to 10000, default: horizontal), makeStroke?: bool (default false), autoStroke?: bool (default false), position?: percent (0 to 100, default 50), keepCompatible?: bool (default false), covered?: {glyph: [[shape, node]]}, capStyle?: \"flat\" | \"square\" | \"round\" | \"roundInset\" | \"aligned\" (default \"flat\")} moves the outline sideways: vertical edges by horizontal units and horizontal edges by vertical units, outward for positive values and inward for negative ones, with sharp corners; an open path moves to the right of its direction. With makeStroke every path becomes a stroke outline, horizontal and vertical units wide on each side at position 50 (0: all on the left of the path direction, 100: all on the right), with capStyle at the ends of open paths; autoStroke makes a centered stroke that keeps the layer's height. Curves gain nodes where the offset needs them and overlaps are removed, unless keepCompatible: then every node and handle moves in place and only caps add nodes, so masters stay compatible, what an offset swallows shrinks onto the point where the edges beside it cross, and where a stroke is too thin for a negative offset its edges move by less, so that a fifth of its width stays. For that the masters of a glyph that match are looked at together; `covered` {glyph: [[shape, node]]} names the edges inside other ink instead, by the nodes that end them. Components are not changed; locked paths are, and keep their lock; new points are rounded to the grid. Export string: OffsetCurve; horizontal; vertical; makestroke; position (a fraction from 0 to 1, or auto for autoStroke) → {glyphs: [names], skipped: [{glyph, layer?, reason}]}";

impl Filter for OffsetCurve {
    fn id(&self) -> &'static str {
        "filter.offsetCurve"
    }

    fn name(&self) -> &'static str {
        "OffsetCurve"
    }

    fn label(&self) -> &'static str {
        "Offset Curve"
    }

    fn doc(&self) -> &'static str {
        DOC
    }

    fn params(&self) -> &'static [Param] {
        PARAMS
    }

    fn apply(&self, contours: &[Contour], args: &Args, cx: &Context) -> Result<Vec<Contour>, PathOpError> {
        let auto = args.flag("autoStroke");
        let options = OffsetOptions {
            horizontal: args.number("horizontal"),
            vertical: args.number("vertical"),
            stroke: args.flag("makeStroke") || auto,
            auto,
            position: if auto { 50.0 } else { args.number("position") },
            compatible: args.flag("keepCompatible"),
            cap: CapStyle::from_word(args.word("capStyle")),
        };
        let out = offset_curve_alike(contours, &options, cx.grid, cx.alike)?;
        // The offsets, joins and caps are built as cubics; a quadratic layer gets them back as
        // quadratic splines.
        if cx.quadratic || contours_quadratic(contours) == Some(true) {
            return make_quadratic(out, QUADRATIC_TOLERANCE, cx.grid);
        }
        Ok(out)
    }

    /// `horizontal; vertical; makestroke; position`, the position as a fraction or `auto`.
    fn read_items(&self, items: &[Item]) -> Result<Args, String> {
        if let Some(item) = items.iter().find(|i| i.key.is_some()) {
            return Err(format!("this filter takes no `Key: value` items, got \"{item}\""));
        }
        let mut given: Vec<(&str, Input)> = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let value = item.value.trim();
            match i {
                0 => given.push(("horizontal", Input::Text(value))),
                1 => given.push(("vertical", Input::Text(value))),
                2 => given.push(("makeStroke", Input::Text(value))),
                3 if value.eq_ignore_ascii_case("auto") => given.push(("autoStroke", Input::Bool(true))),
                3 => {
                    let fraction = value
                        .parse::<f64>()
                        .ok()
                        .filter(|f| f.is_finite() && (0.0..=1.0).contains(f))
                        .ok_or_else(|| format!("the position must be a fraction from 0 to 1 or `auto`, got \"{value}\""))?;
                    // Rounded so that a percentage written as a fraction reads back as itself.
                    given.push(("position", Input::Number((fraction * 1e8).round() / 1e6)));
                }
                _ => return Err(format!("this filter takes 4 values without a key; \"{value}\" is one too many")),
            }
        }
        Args::new(PARAMS, given)
    }

    fn write_items(&self, args: &Args) -> Vec<Item> {
        let number = |key: &str| Value::Number(args.number(key)).to_string();
        let position =
            if args.flag("autoStroke") { "auto".to_string() } else { Value::Number((args.number("position") * 1e6).round() / 1e8).to_string() };
        vec![
            Item::positional(number("horizontal")),
            Item::positional(number("vertical")),
            Item::positional(Value::Bool(args.flag("makeStroke")).to_string()),
            Item::positional(position),
        ]
    }
}

/// The ends of open paths in a stroke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CapStyle {
    /// Straight across, at the end.
    #[default]
    Flat,
    /// Straight across, half the stroke width beyond the end.
    Square,
    /// A half ellipse beyond the end.
    Round,
    /// A half ellipse that ends at the end: the stroke is shortened by half its width.
    RoundInset,
    /// Cut along the horizontal or vertical through the end, whichever is closer to square to the
    /// path.
    Aligned,
}

impl CapStyle {
    /// The cap of a `capStyle` word; flat for any other word.
    pub fn from_word(word: &str) -> CapStyle {
        match word {
            "square" => CapStyle::Square,
            "round" => CapStyle::Round,
            "roundInset" => CapStyle::RoundInset,
            "aligned" => CapStyle::Aligned,
            _ => CapStyle::Flat,
        }
    }
}

/// The settings of one Offset Curve run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OffsetOptions {
    /// Units vertical edges move; with a stroke, its width on each side at position 50.
    pub horizontal: f64,
    /// Units horizontal edges move.
    pub vertical: f64,
    /// Turn every path into a stroke outline.
    pub stroke: bool,
    /// With `stroke`: squeeze the paths vertically by `vertical` at the top and bottom first, so
    /// the stroke keeps the layer's height. The caller sets `position` to 50.
    pub auto: bool,
    /// Percent of a stroke on the right of the path direction, 0 to 100.
    pub position: f64,
    /// Move nodes and handles in place; add or remove none (Keep Compatible).
    pub compatible: bool,
    pub cap: CapStyle,
}

/// Offset Curve on one layer's contours; the module docs describe the geometry. Points are rounded
/// to multiples of `grid` units (0: not rounded).
pub fn offset_curve(contours: &[Contour], o: &OffsetOptions, grid: f64) -> Result<Vec<Contour>, PathOpError> {
    offset_curve_alike(contours, o, grid, None)
}

/// [`offset_curve`] with the edges inside other ink that all masters have, as [`covered_edges`] gives them for one.
pub fn offset_curve_alike(
    contours: &[Contour],
    o: &OffsetOptions,
    grid: f64,
    covered: Option<&[(usize, usize)]>,
) -> Result<Vec<Contour>, PathOpError> {
    for (name, v) in [("horizontal", o.horizontal), ("vertical", o.vertical)] {
        if !v.is_finite() {
            return Err(PathOpError::NotFinite);
        }
        if v.abs() > MAX_OFFSET {
            return Err(PathOpError::Invalid(format!("the {name} distance ({v}) must be from -{MAX_OFFSET} to {MAX_OFFSET} units")));
        }
    }
    if !(o.position.is_finite() && (0.0..=100.0).contains(&o.position)) {
        return Err(PathOpError::Invalid(format!("the position ({}) must be from 0 to 100 percent", o.position)));
    }
    let total: usize = contours.iter().map(|c| c.nodes.len()).sum();
    if total > MAX_NODES {
        return Err(PathOpError::TooManyNodes(total));
    }
    let rings = contours.iter().map(Ring::from_contour).collect::<Result<Vec<_>, _>>()?;
    if o.horizontal == 0.0 && o.vertical == 0.0 {
        return Ok(contours.to_vec());
    }
    let out = if o.stroke {
        let pen = Vec2::new(o.horizontal.abs(), o.vertical.abs());
        let rings = if o.auto { squeeze(rings, pen.y) } else { rings };
        stroke(contours, &rings, pen, o.position / 100.0, o.cap, o.compatible, grid)?
    } else if o.compatible {
        in_place(contours, &rings, Vec2::new(o.horizontal, o.vertical), grid, covered)?
    } else {
        offset_exact(contours, &rings, o.horizontal, o.vertical, grid)?
    };
    let mut count = 0usize;
    for c in &out {
        count = count.saturating_add(c.nodes.len());
        for n in &c.nodes {
            crate::check(n.point.x)?;
            crate::check(n.point.y)?;
        }
    }
    if count > MAX_NODES {
        return Err(PathOpError::TooManyNodes(count));
    }
    Ok(out)
}

// ── The three modes ─────────────────────────────────────────────────────────────────────────────

fn offset_exact(contours: &[Contour], rings: &[Ring], h: f64, v: f64, grid: f64) -> Result<Vec<Contour>, PathOpError> {
    // Each pass: a pen of non-negative distances, and whether the outline grows.
    let passes: Vec<(Vec2, bool)> = if h * v >= 0.0 {
        vec![(Vec2::new(h.abs(), v.abs()), h + v > 0.0)]
    } else {
        vec![(Vec2::new(h.abs(), 0.0), h > 0.0), (Vec2::new(0.0, v.abs()), v > 0.0)]
    };
    let last = passes.len().saturating_sub(1);
    let mut budget = 0usize;
    let sides = fill_sides(contours, rings)?;
    // The boolean engine reads the filled area from the directions, so a contour with the fill on its right is turned
    // round first.
    let mut shape: Vec<Contour> = Vec::new();
    for ((contour, ring), side) in contours.iter().zip(rings).zip(&sides) {
        if takes_part(contour) {
            shape.push(if *side < 0.0 { ring.reversed().to_contour() } else { contour.clone() });
        }
    }
    for (i, (pen, grow)) in passes.into_iter().enumerate() {
        // Edges inside other paths are no edges of the letter; a stroke along them would cut the paths apart.
        if !grow {
            shape = remove_overlap(&shape, unrounded())?;
        }
        let mut sweep = Vec::new();
        for c in &shape {
            let pieces = pieces_of(&Ring::from_contour(c)?);
            if pieces.is_empty() {
                continue;
            }
            let left = ring_of(&side(&pieces, true, pen, 1.0, Joins::Stroke, &mut budget)?, true);
            let right = ring_of(&side(&pieces, true, pen, -1.0, Joins::Stroke, &mut budget)?, true);
            sweep.extend(remove_overlap(&[right.to_contour(), left.reversed().to_contour()], unrounded())?);
            sweep.extend(tight_bands(&pieces, pen, [1.0, -1.0], &mut budget)?);
        }
        let op = if grow { BoolOp::Union } else { BoolOp::Difference };
        shape = boolean(&shape, &sweep, op, if i == last { grid } else { 0.0 })?;
    }
    let mut out = shape;
    for (contour, ring) in contours.iter().zip(rings) {
        if takes_part(contour) {
            continue;
        }
        let pieces = pieces_of(ring);
        if contour.closed || pieces.is_empty() {
            out.push(contour.clone());
            continue;
        }
        // An open path has no filled side; it moves to the right, as the outward side of a
        // counter-clockwise outer contour.
        let moved = ring_of(&side(&pieces, false, Vec2::new(h, v), -1.0, Joins::Parallel, &mut budget)?, false);
        out.push(on_grid(moved.to_contour(), grid));
    }
    Ok(out)
}

/// `position` is the fraction of the stroke on the right.
fn stroke(
    contours: &[Contour],
    rings: &[Ring],
    pen: Vec2,
    position: f64,
    cap: CapStyle,
    compatible: bool,
    grid: f64,
) -> Result<Vec<Contour>, PathOpError> {
    let (kl, kr) = (2.0 * (1.0 - position), -2.0 * position);
    let mut budget = 0usize;
    let mut parts = Vec::new();
    let mut kept = Vec::new();
    for (contour, ring) in contours.iter().zip(rings) {
        let pieces = pieces_of(ring);
        let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else {
            kept.push(contour.clone());
            continue;
        };
        let (left, right) = if compatible {
            (moved_ring(ring, pen, kl, false), moved_ring(ring, pen, kr, false))
        } else {
            (
                ring_of(&side(&pieces, ring.closed, pen, kl, Joins::Stroke, &mut budget)?, ring.closed),
                ring_of(&side(&pieces, ring.closed, pen, kr, Joins::Stroke, &mut budget)?, ring.closed),
            )
        };
        // Outer contours run counter-clockwise: the right side forward and the left side
        // backward.
        let path: Vec<Contour> = if ring.closed {
            vec![right.to_contour(), left.reversed().to_contour()]
        } else {
            let ends = Ends { start: first.start(), start_dir: first.start_dir(), end: last.end(), end_dir: last.end_dir() };
            open_stroke(left, right, &ends, cap).map(|r| r.reversed().to_contour()).into_iter().collect()
        };
        if compatible {
            parts.extend(path.into_iter().map(|c| on_grid(c, grid)));
        } else {
            parts.extend(remove_overlap(&path, unrounded())?);
            parts.extend(tight_bands(&pieces, pen, [kl, kr], &mut budget)?);
        }
    }
    let mut out = if compatible { parts } else { remove_overlap(&parts, OverlapOptions { grid, open_paths: OpenPaths::Remove })? };
    out.extend(kept);
    Ok(out)
}

fn unrounded() -> OverlapOptions {
    OverlapOptions { grid: 0.0, open_paths: OpenPaths::Remove }
}

fn on_grid(mut c: Contour, grid: f64) -> Contour {
    for n in &mut c.nodes {
        n.point = round_to_grid(n.point, grid);
    }
    c
}

/// The rings squeezed vertically about the middle of their bounds, so that they are `2 · v` units
/// less tall (at least flat).
fn squeeze(mut rings: Vec<Ring>, v: f64) -> Vec<Ring> {
    let Some(b) = rings.iter().filter_map(Ring::bounds).reduce(|a, b| a.union(b)) else { return rings };
    let height = b.height();
    if height <= 0.0 {
        return rings;
    }
    let factor = ((height - 2.0 * v) / height).max(0.0);
    let middle = (b.y0 + b.y1) / 2.0;
    for ring in &mut rings {
        for r in &mut ring.nodes {
            for n in std::iter::once(&mut r.node).chain(r.ctrl.iter_mut()) {
                n.point.y = middle + (n.point.y - middle) * factor;
            }
        }
    }
    rings
}

// ── Exact sides ─────────────────────────────────────────────────────────────────────────────────

/// The pieces of a ring, quadratic ones as cubics, without pieces of no length. A closed ring
/// starts with the segment that closes it.
fn pieces_of(ring: &Ring) -> Vec<Bez> {
    ring.segment_ends().filter_map(|j| ring.seg(j)).flat_map(|s| s.pieces()).map(Bez::of_piece).filter(|b| !b.degenerate()).collect()
}

/// The bands between sides `ks` of the curves that turn tighter than the pen reaches on one of
/// them, a band for each of their [`turn_stretches`]. A stroke united with its bands is whole.
fn tight_bands(pieces: &[Bez], pen: Vec2, ks: [f64; 2], budget: &mut usize) -> Result<Vec<Contour>, PathOpError> {
    let [kl, kr] = ks;
    let mut out = Vec::new();
    for piece in pieces {
        let Bez::Cubic(c) = piece else { continue };
        if !ks.iter().any(|k| folds(c, pen, *k)) {
            continue;
        }
        for (from, to) in turn_stretches(c) {
            let s = Bez::Cubic(c.subsegment(from..to));
            let mut band = offset_piece(&s, pen, kr, Fit::Pen(TOLERANCE), budget)?;
            let left = offset_piece(&s, pen, kl, Fit::Pen(TOLERANCE), budget)?;
            let (Some(r0), Some(r1), Some(l0), Some(l1)) =
                (band.first().map(Bez::start), band.last().map(Bez::end), left.first().map(Bez::start), left.last().map(Bez::end))
            else {
                continue;
            };
            band.extend(straight(&[r1, l1]).between);
            band.extend(left.iter().rev().map(Bez::reversed));
            band.extend(straight(&[l0, r0]).between);
            out.extend(remove_overlap(&[ring_of(&band, true).to_contour()], unrounded())?);
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Joins {
    /// Mitre or bevel on the outer side of a corner, through the node on the inner side: one side
    /// of a stroke, filled with the nonzero rule.
    Stroke,
    /// Mitre on the outer side, trimmed (lines) or joined straight on the inner side: an offset
    /// open path.
    Parallel,
}

/// The pieces between two offset pieces, and where the pieces themselves now end and start.
#[derive(Debug, Default)]
struct Join {
    end: Option<Point>,
    start: Option<Point>,
    between: Vec<Bez>,
}

/// Side `k`'s offset of a chain of pieces, joined at every node.
fn side(pieces: &[Bez], closed: bool, pen: Vec2, k: f64, joins: Joins, budget: &mut usize) -> Result<Vec<Bez>, PathOpError> {
    let mut spans: Vec<Bez> = Vec::new();
    let mut prev: Option<&Bez> = None;
    let mut first: Option<&Bez> = None;
    for piece in pieces {
        let mut offs = offset_piece(piece, pen, k, Fit::Pen(TOLERANCE), budget)?;
        let Some(head) = offs.first() else { continue };
        if let (Some(p), Some(last)) = (prev, spans.last()) {
            let j = join(last, head, p, piece, k, joins);
            apply_join(&mut spans, &mut offs, j);
        }
        spans.append(&mut offs);
        prev = Some(piece);
        first = first.or(Some(piece));
    }
    if closed && let (Some(p), Some(f), Some(last), Some(head)) = (prev, first, spans.last(), spans.first()) {
        let j = join(last, head, p, f, k, joins);
        if let Some(e) = j.end
            && let Some(l) = spans.last_mut()
        {
            l.set_end(e);
        }
        if let Some(s) = j.start
            && let Some(h) = spans.first_mut()
        {
            h.set_start(s);
        }
        spans.extend(j.between);
    }
    Ok(spans)
}

/// Applies a join between the last of `spans` and the first of `next`.
fn apply_join(spans: &mut Vec<Bez>, next: &mut [Bez], j: Join) {
    if let Some(e) = j.end
        && let Some(l) = spans.last_mut()
    {
        l.set_end(e);
    }
    if let Some(s) = j.start
        && let Some(h) = next.first_mut()
    {
        h.set_start(s);
    }
    spans.extend(j.between);
}

/// How offset piece `a` (of original piece `pa`) meets offset piece `b` (of `pb`).
fn join(a: &Bez, b: &Bez, pa: &Bez, pb: &Bez, k: f64, joins: Joins) -> Join {
    let (ae, bs) = (a.end(), b.start());
    if ae.distance(bs) <= JOIN_EPSILON {
        return Join { start: Some(ae), ..Join::default() };
    }
    let node = pa.end();
    let (Some(tin), Some(tout)) = (pa.end_dir(), pb.start_dir()) else { return straight(&[ae, bs]) };
    // An offset curve that folds over at its end runs backwards there: the original direction
    // then gives the line the join follows.
    let forward = |d: Option<Vec2>, original: Vec2| d.filter(|d| d.dot(original) > 0.0).unwrap_or(original);
    let (da, db) = (forward(a.end_dir(), tin), forward(b.start_dir(), tout));
    let width = ae.distance(node).max(bs.distance(node));
    let outer = tin.cross(tout) * k < 0.0;
    if outer || joins == Joins::Parallel {
        // The offset ends move apart: their lines meet ahead of `a` and behind `b`.
        if let Some(m) = miter_tip(ae, da, bs, db, node, width) {
            let mut j = Join::default();
            if a.is_line() {
                j.end = Some(m);
            } else {
                j.between.extend(straight(&[ae, m]).between);
            }
            if b.is_line() {
                j.start = Some(m);
            } else {
                j.between.extend(straight(&[m, bs]).between);
            }
            return j;
        }
        // Two offset lines that cross: both end where they meet.
        if joins == Joins::Parallel
            && let (Bez::Line(a0, _), Bez::Line(_, b1)) = (a, b)
            && let Some((m, s, u)) = intersect(ae, da, bs, db)
            && s <= 0.0
            && u >= 0.0
            && -s <= a0.distance(ae)
            && u <= bs.distance(*b1)
        {
            return Join { end: Some(m), start: Some(m), between: Vec::new() };
        }
        return straight(&[ae, bs]);
    }
    straight(&[ae, node, bs])
}

/// Lines through `points`, leaving out lines of no length.
fn straight(points: &[Point]) -> Join {
    let between = points.windows(2).filter_map(|w| if let [p, q] = w { Some((*p, *q)) } else { None }).filter(|(p, q)| p.distance(*q) > JOIN_EPSILON);
    Join { between: between.map(|(p, q)| Bez::Line(p, q)).collect(), ..Join::default() }
}

/// A ring of the pieces in `spans`, which follow each other end to start (and come back to the
/// start when `closed`). Nodes whose two directions agree are smooth.
fn ring_of(spans: &[Bez], closed: bool) -> Ring {
    let mut nodes: Vec<RNode> = Vec::with_capacity(spans.len() + 1);
    if closed {
        nodes.extend(spans.last().map(Bez::rnode));
        nodes.extend(spans.iter().take(spans.len().saturating_sub(1)).map(Bez::rnode));
    } else {
        nodes.extend(spans.first().map(|s| RNode::new(Node::new(s.start(), NodeKind::Line), Vec::new())));
        nodes.extend(spans.iter().map(Bez::rnode));
    }
    let mut ring = Ring { closed, nodes };
    let smooth: Vec<bool> = (0..ring.len()).map(|j| ring.looks_smooth(j, SMOOTH_MAX_DEGREES).unwrap_or(false)).collect();
    for (r, s) in ring.nodes.iter_mut().zip(smooth) {
        r.node.smooth = s;
    }
    ring
}

// ── Open strokes and caps ───────────────────────────────────────────────────────────────────────

/// The ends of an open path and its directions there (both along the path).
struct Ends {
    start: Point,
    start_dir: Option<Vec2>,
    end: Point,
    end_dir: Option<Vec2>,
}

/// The stroke outline of an open path from its two sides: the left side forward, the end cap,
/// the right side backward, the start cap.
fn open_stroke(mut left: Ring, mut right: Ring, ends: &Ends, cap: CapStyle) -> Option<Ring> {
    let start_out = ends.start_dir.map(|t| -t);
    for (at_end, out, end) in [(true, ends.end_dir, ends.end), (false, start_out, ends.start)] {
        let Some(t) = out else { continue };
        let (Some(l), Some(r)) = (end_point(&left, at_end), end_point(&right, at_end)) else { continue };
        for (ring, p) in [(&mut left, l), (&mut right, r)] {
            let shift = match cap {
                CapStyle::RoundInset => -(l.distance(r) / 2.0),
                CapStyle::Aligned => to_cut(p, t, end, cut_normal(t, CapAxis::Auto)).unwrap_or(0.0),
                CapStyle::Flat | CapStyle::Square | CapStyle::Round => 0.0,
            };
            if shift.is_finite() && shift != 0.0 {
                shift_end(ring, at_end, t * shift);
            }
        }
    }
    let back = right.reversed();
    let (l0, l1, r1, r0) = (left.nodes.first()?, left.nodes.last()?, back.nodes.first()?, back.nodes.last()?);
    let (start_mid, start_kind, start_ctrl) = cap_nodes(r0.node.point, l0.node.point, start_out, cap);
    let (end_mid, end_kind, end_ctrl) = cap_nodes(l1.node.point, r1.node.point, ends.end_dir, cap);
    let mut nodes = Vec::with_capacity(left.len() + back.len() + 4);
    nodes.push(RNode { node: Node { kind: start_kind, ..l0.node }, ctrl: start_ctrl, src: None, mark: false });
    nodes.extend(left.nodes.iter().skip(1).cloned());
    nodes.extend(end_mid);
    nodes.push(RNode { node: Node { kind: end_kind, ..r1.node }, ctrl: end_ctrl, src: None, mark: false });
    nodes.extend(back.nodes.iter().skip(1).cloned());
    nodes.extend(start_mid);
    Some(Ring { closed: true, nodes })
}

fn end_point(ring: &Ring, at_end: bool) -> Option<Point> {
    let r = if at_end { ring.nodes.last() } else { ring.nodes.first() };
    r.map(|r| r.node.point)
}

/// Moves the first or last node of an open ring with the handle next to it.
fn shift_end(ring: &mut Ring, at_end: bool, delta: Vec2) {
    if at_end {
        if let Some(r) = ring.nodes.last_mut() {
            r.node.point += delta;
            if let Some(h) = r.ctrl.last_mut() {
                h.point += delta;
            }
        }
    } else {
        if let Some(r) = ring.nodes.first_mut() {
            r.node.point += delta;
        }
        if let Some(h) = ring.nodes.get_mut(1).and_then(|r| r.ctrl.first_mut()) {
            h.point += delta;
        }
    }
}

/// A cap from `a` to `b`, bulging along `t`: the nodes between them, and the kind and handles of
/// the segment that ends at `b`. A round cap is two quarter ellipses, whatever its size, so masters
/// stay compatible.
fn cap_nodes(a: Point, b: Point, t: Option<Vec2>, cap: CapStyle) -> (Vec<RNode>, NodeKind, Vec<Node>) {
    let shape = match cap {
        CapStyle::Square => CapShape::Square,
        CapStyle::Round | CapStyle::RoundInset => CapShape::Round,
        CapStyle::Flat | CapStyle::Aligned => CapShape::Flat,
    };
    let edge = match t {
        Some(t) => cap_edge(a, b, t, shape, f64::INFINITY),
        None => vec![Bez::Line(a, b)],
    };
    let Some((last, between)) = edge.split_last() else { return (Vec::new(), NodeKind::Line, Vec::new()) };
    let smooth = shape == CapShape::Round;
    let mids = between
        .iter()
        .map(|piece| {
            let mut r = piece.rnode();
            r.node.smooth = smooth;
            r
        })
        .collect();
    let end = last.rnode();
    (mids, end.node.kind, end.ctrl)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::filters::FilterString;
    use crate::fixtures::rect;
    use glyphcraft_geom::Rect;

    /// Handle length of a quarter circle drawn as one cubic, as a fraction of its radius.
    const KAPPA: f64 = 0.552_284_749_830_793_4;

    fn options(h: f64, v: f64) -> OffsetOptions {
        OffsetOptions { horizontal: h, vertical: v, stroke: false, auto: false, position: 50.0, compatible: false, cap: CapStyle::Flat }
    }

    fn stroked(h: f64, cap: CapStyle) -> OffsetOptions {
        OffsetOptions { stroke: true, cap, ..options(h, h) }
    }

    fn poly(closed: bool, points: &[(f64, f64)]) -> Contour {
        Contour::new(closed, points.iter().map(|&(x, y)| Node::new(Point::new(x, y), NodeKind::Line)).collect())
    }

    /// A circle of four cubics, counter-clockwise.
    fn circle(r: f64) -> Contour {
        let k = r * KAPPA;
        let on = |x: f64, y: f64| Node { smooth: true, ..Node::new(Point::new(x, y), NodeKind::Curve) };
        let off = |x: f64, y: f64| Node::off(Point::new(x, y));
        Contour::new(
            true,
            vec![
                on(r, 0.0),
                off(r, k),
                off(k, r),
                on(0.0, r),
                off(-k, r),
                off(-r, k),
                on(-r, 0.0),
                off(-r, -k),
                off(-k, -r),
                on(0.0, -r),
                off(k, -r),
                off(r, -k),
            ],
        )
    }

    /// Signed area: outer contours count positive, counters negative.
    fn area(cs: &[Contour]) -> f64 {
        cs.iter().map(|c| Ring::from_contour(c).unwrap().area()).sum::<f64>().abs()
    }

    fn bounds(cs: &[Contour]) -> Rect {
        cs.iter().filter_map(|c| Ring::from_contour(c).unwrap().bounds()).reduce(|a, b| a.union(b)).unwrap()
    }

    fn near(r: Rect, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
        [r.x0 - x0, r.y0 - y0, r.x1 - x1, r.y1 - y1].iter().all(|d| d.abs() < 1e-3)
    }

    /// The nodes in their order.
    fn places(c: &Contour) -> Vec<(f64, f64)> {
        c.nodes.iter().map(|n| (n.point.x, n.point.y)).collect()
    }

    fn on_curve(c: &Contour) -> Vec<(f64, f64)> {
        let mut v: Vec<(f64, f64)> = c.nodes.iter().filter(|n| n.on_curve()).map(|n| (n.point.x, n.point.y)).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v
    }

    #[test]
    fn a_square_grows_and_shrinks_with_sharp_corners() {
        let out = offset_curve(&[rect(0.0, 0.0, 100.0, 100.0)], &options(10.0, 10.0), 1.0).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(on_curve(&out[0]), vec![(-10.0, -10.0), (-10.0, 110.0), (110.0, -10.0), (110.0, 110.0)]);
        let out = offset_curve(&[rect(0.0, 0.0, 100.0, 100.0)], &options(-10.0, -10.0), 1.0).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(on_curve(&out[0]), vec![(10.0, 10.0), (10.0, 90.0), (90.0, 10.0), (90.0, 90.0)]);
        // A stem thinner than twice the offset disappears.
        assert!(offset_curve(&[rect(0.0, 0.0, 15.0, 100.0)], &options(-10.0, -10.0), 1.0).unwrap().is_empty());
    }

    #[test]
    fn a_counter_shrinks_when_the_outline_grows() {
        let outer = rect(0.0, 0.0, 300.0, 300.0);
        let counter = rect(100.0, 100.0, 200.0, 200.0).reversed().unwrap();
        let out = offset_curve(&[outer, counter], &options(10.0, 10.0), 1.0).unwrap();
        assert_eq!(out.len(), 2);
        assert!((area(&out) - (320.0 * 320.0 - 80.0 * 80.0)).abs() < 1e-6, "{}", area(&out));
    }

    #[test]
    fn nesting_decides_what_is_a_counter_however_the_paths_are_drawn() {
        let outer = rect(0.0, 0.0, 300.0, 300.0);
        let counter = rect(100.0, 100.0, 200.0, 200.0);
        let turned = |c: &Contour| c.reversed().unwrap();
        for (h, v) in [(10.0, 10.0), (-10.0, -10.0), (20.0, -10.0)] {
            let want = (300.0 + 2.0 * h) * (300.0 + 2.0 * v) - (100.0 - 2.0 * h) * (100.0 - 2.0 * v);
            for drawn in [
                [outer.clone(), turned(&counter)],
                [outer.clone(), counter.clone()],
                [turned(&outer), turned(&counter)],
                [turned(&outer), counter.clone()],
                [counter.clone(), outer.clone()],
            ] {
                let out = offset_curve(&drawn, &options(h, v), 1.0).unwrap();
                assert_eq!(out.len(), 2, "{h} {v}: {drawn:?}");
                assert!((area(&out) - want).abs() < 1e-6, "{h} {v}: {} is not {want}", area(&out));
            }
        }
        // Two paths that only overlap are both outer, whichever way each runs.
        let other = rect(250.0, 0.0, 400.0, 300.0);
        let out = offset_curve(&[outer, turned(&other)], &options(10.0, 10.0), 1.0).unwrap();
        assert_eq!((out.len(), area(&out)), (1, 420.0 * 320.0));
    }

    #[test]
    fn the_two_distances_are_separate_and_may_have_opposite_signs() {
        let square = [rect(0.0, 0.0, 100.0, 100.0)];
        assert!(near(bounds(&offset_curve(&square, &options(20.0, 0.0), 0.0).unwrap()), -20.0, 0.0, 120.0, 100.0));
        assert!(near(bounds(&offset_curve(&square, &options(10.0, -10.0), 0.0).unwrap()), -10.0, 10.0, 110.0, 90.0));
        let compatible = OffsetOptions { compatible: true, ..options(10.0, -10.0) };
        assert_eq!(on_curve(&offset_curve(&square, &compatible, 0.0).unwrap()[0]), vec![(-10.0, 10.0), (-10.0, 90.0), (110.0, 10.0), (110.0, 90.0)]);
    }

    #[test]
    fn a_circle_stays_a_circle() {
        for (d, r) in [(10.0, 110.0), (-10.0, 90.0)] {
            let out = offset_curve(&[circle(100.0)], &options(d, d), 0.0).unwrap();
            let expected = std::f64::consts::PI * r * r;
            assert!((area(&out) - expected).abs() < expected * 0.002, "{d}: {} against {expected}", area(&out));
            for n in out.iter().flat_map(|c| &c.nodes).filter(|n| n.on_curve()) {
                assert!((n.point.distance(Point::ZERO) - r).abs() < 0.5, "{d}: {:?}", n.point);
            }
        }
        // Keep Compatible: the same twelve nodes, each node exactly 10 units out.
        let compatible = OffsetOptions { compatible: true, ..options(10.0, 10.0) };
        let out = offset_curve(&[circle(100.0)], &compatible, 0.0).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].nodes.len(), 12);
        assert!(out[0].nodes.iter().zip(&circle(100.0).nodes).all(|(a, b)| a.kind == b.kind && a.smooth == b.smooth));
        for n in out[0].nodes.iter().filter(|n| n.on_curve()) {
            assert!((n.point.distance(Point::ZERO) - 110.0).abs() < 1e-9, "{:?}", n.point);
        }
        let expected = std::f64::consts::PI * 110.0 * 110.0;
        assert!((area(&out) - expected).abs() < expected * 0.002, "{}", area(&out));
    }

    #[test]
    fn a_curve_tighter_than_the_offset_leaves_no_hole_and_no_loop() {
        let disc = std::f64::consts::PI * 25.0 * 25.0;
        for o in [options(20.0, 20.0), stroked(20.0, CapStyle::Flat)] {
            let out = offset_curve(&[circle(5.0)], &o, 0.0).unwrap();
            assert_eq!(out.len(), 1, "{out:?}");
            assert!((area(&out) - disc).abs() < disc * 0.01, "{} against {disc}", area(&out));
        }
        // A slot whose ends turn tighter than the offset disappears when it shrinks.
        let slot = {
            let k = KAPPA * 8.0;
            let n = |x: f64, y: f64, kind| Node::new(Point::new(x, y), kind);
            let o = |x: f64, y: f64| Node::off(Point::new(x, y));
            Contour::new(
                true,
                vec![
                    n(0.0, 0.0, NodeKind::Line),
                    n(200.0, 0.0, NodeKind::Line),
                    o(200.0 + k, 0.0),
                    o(208.0, 8.0 - k),
                    n(208.0, 8.0, NodeKind::Curve),
                    o(208.0, 8.0 + k),
                    o(200.0 + k, 16.0),
                    n(200.0, 16.0, NodeKind::Curve),
                    n(0.0, 16.0, NodeKind::Line),
                ],
            )
        };
        assert!(offset_curve(&[slot], &options(-10.0, -10.0), 1.0).unwrap().is_empty());
    }

    #[test]
    fn keep_compatible_moves_every_node_in_place() {
        // An L, counter-clockwise, with an inward corner at (50, 50).
        let l = poly(true, &[(0.0, 0.0), (200.0, 0.0), (200.0, 50.0), (50.0, 50.0), (50.0, 200.0), (0.0, 200.0)]).tagged();
        let compatible = OffsetOptions { compatible: true, ..options(10.0, 10.0) };
        let out = offset_curve(std::slice::from_ref(&l), &compatible, 1.0).unwrap();
        let points: Vec<(f64, f64)> = out[0].nodes.iter().map(|n| (n.point.x, n.point.y)).collect();
        assert_eq!(points, vec![(-10.0, -10.0), (210.0, -10.0), (210.0, 60.0), (60.0, 60.0), (60.0, 210.0), (-10.0, 210.0)]);
        assert!(out[0].nodes.iter().enumerate().all(|(i, n)| n.tag == Some(i)));
        // Drawn the other way round it grows the same way.
        let reversed = offset_curve(&[l.reversed().unwrap()], &compatible, 1.0).unwrap();
        assert_eq!(on_curve(&reversed[0]), on_curve(&out[0]));
        // The exact form gives the same outline here.
        let exact = offset_curve(std::slice::from_ref(&l), &options(10.0, 10.0), 1.0).unwrap();
        assert_eq!(on_curve(&exact[0]), on_curve(&out[0]));
    }

    /// A bowl that joins a stem in a small arc: what the offset swallows goes onto one point, and no node is lost.
    #[test]
    fn keep_compatible_puts_a_swallowed_arc_onto_the_crossing() {
        // An L whose inward corner is an arc of radius 5.
        let mut l = poly(true, &[(0.0, 0.0), (200.0, 0.0), (200.0, 50.0), (55.0, 50.0), (50.0, 55.0), (50.0, 200.0), (0.0, 200.0)]);
        let k = 5.0 * (1.0 - KAPPA);
        l.nodes[4].kind = NodeKind::Curve;
        l.nodes.splice(4..4, [Node::off(Point::new(50.0 + k, 50.0)), Node::off(Point::new(50.0, 50.0 + k))]);
        let out = offset_curve(&[l.clone()], &OffsetOptions { compatible: true, ..options(20.0, 20.0) }, 1.0).unwrap();
        assert_eq!(out[0].nodes.len(), l.nodes.len());
        let points: Vec<(f64, f64)> = out[0].nodes.iter().map(|n| (n.point.x, n.point.y)).collect();
        assert_eq!(points[3..7], [(70.0, 70.0); 4]);
        assert!(near(bounds(&out), -20.0, -20.0, 220.0, 220.0));
    }

    /// A stroke too thin for the offset keeps a fifth of its width, a thick one takes all of it.
    #[test]
    fn keep_compatible_leaves_a_fifth_of_a_thin_stroke() {
        // A stem 60 wide with a bar 10 high.
        let t = [poly(true, &[(0.0, 0.0), (60.0, 0.0), (60.0, 100.0), (200.0, 100.0), (200.0, 110.0), (60.0, 110.0), (60.0, 200.0), (0.0, 200.0)])];
        let out = offset_curve(&t, &OffsetOptions { compatible: true, ..options(-10.0, -10.0) }, 1.0).unwrap();
        assert_eq!(
            places(&out[0]),
            [(10.0, 10.0), (50.0, 10.0), (50.0, 104.0), (190.0, 104.0), (190.0, 106.0), (50.0, 106.0), (50.0, 190.0), (10.0, 190.0)]
        );
    }

    /// A thin bowl that runs into a stem beside its foot, as in an a, stays joined to it, and the stem takes the whole offset.
    #[test]
    fn keep_compatible_keeps_a_thin_bowl_joined_to_its_stem() {
        let bowl = [(10.0, 0.0), (30.0, 0.0), (108.0, 269.0), (100.0, 263.0), (104.0, 0.0)];
        let stem = [(180.0, 0.0), (180.0, 700.0), (100.0, 700.0), (100.0, 300.0), (93.0, 230.0)];
        let a = [poly(true, &[bowl, stem].concat())];
        let out = places(&offset_curve(&a, &OffsetOptions { compatible: true, ..options(-11.0, -5.0) }, 1.0).unwrap()[0]);
        // The outer side of the bowl at the height of the node on its inner side.
        let (from, to, inner) = (out[1], out[2], out[9]);
        let outer = from.0 + (to.0 - from.0) * (inner.1 - from.1) / (to.1 - from.1);
        assert!(outer > inner.0 + 1.0, "{outer} beside {inner:?}");
        assert!(out[7].0 == out[8].0 && out[7].0 >= 110.0, "{out:?}");
    }

    /// A tail that ends inside a stem ends there in each master and between them, whatever is taken off.
    #[test]
    fn keep_compatible_keeps_the_end_of_a_tail_in_the_stem() {
        let master = |stem: f64, tail: f64| {
            [
                rect(0.0, 0.0, stem, 300.0),
                poly(true, &[(stem - 9.0, 100.0), (stem + 150.0, 90.0), (stem + 150.0, 90.0 + 2.0 * tail), (stem - 9.0, 100.0 + tail)]),
            ]
        };
        let (a, b) = (master(20.0, 6.0), master(80.0, 60.0));
        let covered = covered_edges(&a).unwrap();
        assert_eq!(covered, [(1, 0)]);
        assert_eq!(covered_edges(&b).unwrap(), covered);
        let by = |master: &[Contour]| {
            offset_curve_alike(master, &OffsetOptions { compatible: true, ..options(-12.0, -6.0) }, 0.0, Some(&covered)).unwrap()
        };
        let (a, b) = (by(&a), by(&b));
        let half: Vec<Contour> = a
            .iter()
            .zip(&b)
            .map(|(a, b)| {
                let nodes = a.nodes.iter().zip(&b.nodes).map(|(a, b)| Node { point: a.point.midpoint(b.point), ..*a });
                Contour::new(true, nodes.collect())
            })
            .collect();
        for drawing in [&a, &b, &half] {
            let stem = bounds(&drawing[..1]);
            for at in [places(&drawing[1])[0], places(&drawing[1])[3]] {
                assert!(at.0 > stem.x0 && at.0 < stem.x1, "{at:?} in {stem:?}");
            }
            assert!(places(&drawing[1])[3].1 > places(&drawing[1])[0].1);
        }
    }

    #[test]
    fn an_open_line_strokes_with_each_cap() {
        let line = [poly(false, &[(0.0, 0.0), (100.0, 0.0)])];
        // Two half discs of radius 10.
        let disc = std::f64::consts::PI * 100.0;
        for (cap, b, a) in [
            (CapStyle::Flat, [0.0, -10.0, 100.0, 10.0], 2000.0),
            (CapStyle::Square, [-10.0, -10.0, 110.0, 10.0], 2400.0),
            (CapStyle::Round, [-10.0, -10.0, 110.0, 10.0], 2000.0 + disc),
            (CapStyle::RoundInset, [0.0, -10.0, 100.0, 10.0], 1600.0 + disc),
            (CapStyle::Aligned, [0.0, -10.0, 100.0, 10.0], 2000.0),
        ] {
            for compatible in [false, true] {
                let o = OffsetOptions { compatible, ..stroked(10.0, cap) };
                let out = offset_curve(&line, &o, 0.0).unwrap();
                assert_eq!(out.len(), 1, "{cap:?}");
                assert!(out[0].closed);
                assert!(near(bounds(&out), b[0], b[1], b[2], b[3]), "{cap:?} {compatible}: {:?}", bounds(&out));
                assert!((area(&out) - a).abs() < 1.0, "{cap:?} {compatible}: {}", area(&out));
            }
        }
        // Aligned caps of a diagonal end on verticals through the ends.
        let diagonal = [poly(false, &[(0.0, 0.0), (100.0, 100.0)])];
        let out = offset_curve(&diagonal, &stroked(10.0, CapStyle::Aligned), 0.0).unwrap();
        let b = bounds(&out);
        assert!(b.x0.abs() < 1e-6 && (b.x1 - 100.0).abs() < 1e-6, "{b:?}");
    }

    #[test]
    fn position_puts_the_stroke_left_or_right_of_the_path() {
        let line = [poly(false, &[(0.0, 0.0), (100.0, 0.0)])];
        for (position, y0, y1) in [(0.0, 0.0, 20.0), (100.0, -20.0, 0.0), (25.0, -5.0, 15.0)] {
            let out = offset_curve(&line, &OffsetOptions { position, ..stroked(10.0, CapStyle::Flat) }, 0.0).unwrap();
            assert!(near(bounds(&out), 0.0, y0, 100.0, y1), "{position}: {:?}", bounds(&out));
        }
    }

    #[test]
    fn a_closed_path_strokes_into_a_frame() {
        let square = [rect(0.0, 0.0, 100.0, 100.0)];
        for compatible in [false, true] {
            let out = offset_curve(&square, &OffsetOptions { compatible, ..stroked(10.0, CapStyle::Flat) }, 1.0).unwrap();
            assert_eq!(out.len(), 2, "{compatible}");
            let signed: f64 = out.iter().map(|c| Ring::from_contour(c).unwrap().area()).sum();
            assert!((signed - 8000.0).abs() < 1e-6, "{compatible}: {signed}");
            assert!(near(bounds(&out), -10.0, -10.0, 110.0, 110.0));
        }
    }

    #[test]
    fn auto_stroke_keeps_the_height() {
        let square = [rect(0.0, 0.0, 100.0, 100.0)];
        let auto = OffsetOptions { auto: true, ..stroked(10.0, CapStyle::Flat) };
        let out = offset_curve(&square, &auto, 1.0).unwrap();
        assert!(near(bounds(&out), -10.0, 0.0, 110.0, 100.0), "{:?}", bounds(&out));
    }

    #[test]
    fn an_open_path_moves_to_its_right() {
        let line = [poly(false, &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)])];
        let out = offset_curve(&line, &options(10.0, 10.0), 0.0).unwrap();
        assert!(!out[0].closed);
        let points: Vec<(f64, f64)> = out[0].nodes.iter().map(|n| (n.point.x, n.point.y)).collect();
        assert_eq!(points, vec![(0.0, -10.0), (110.0, -10.0), (110.0, 100.0)]);
    }

    #[test]
    fn the_export_string_holds_the_position_as_a_fraction_or_auto() {
        let f = OffsetCurve;
        let read = |s: &str| f.read_items(&FilterString::parse(s).unwrap().items);
        let args = read("OffsetCurve; 10; 5; 1; 0.25").unwrap();
        assert_eq!((args.number("horizontal"), args.number("vertical"), args.number("position")), (10.0, 5.0, 25.0));
        assert!(args.flag("makeStroke") && !args.flag("autoStroke"));
        assert_eq!(FilterString::write(&f, &args, &[], &[]), "OffsetCurve;10;5;1;0.25;");
        let auto = read("OffsetCurve;10;10;0;AUTO").unwrap();
        assert!(auto.flag("autoStroke") && auto.number("position") == 50.0);
        assert_eq!(FilterString::write(&f, &auto, &[], &[]), "OffsetCurve;10;10;0;auto;");
        let short = read("OffsetCurve;-5;-5").unwrap();
        assert_eq!(FilterString::write(&f, &short, &[], &[]), "OffsetCurve;-5;-5;0;0.5;");
        let odd = Args::new(PARAMS, [("horizontal", Input::Number(1.0)), ("position", Input::Number(33.3))]).unwrap();
        let s = FilterString::write(&f, &odd, &[], &[]);
        assert_eq!(s, "OffsetCurve;1;1;0;0.333;");
        assert_eq!(read(&s).unwrap(), odd);
        for bad in [
            "OffsetCurve",
            "OffsetCurve;10;10;1;1.5",
            "OffsetCurve;10;10;1;-0.1",
            "OffsetCurve;10;10;1;NaN",
            "OffsetCurve;10;10;1;0.5;9",
            "OffsetCurve;10;10;2",
            "OffsetCurve;NaN;10",
            "OffsetCurve;10;1e9",
            "OffsetCurve;10;10;Position:0.5",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_vertical_distance_left_out_is_the_horizontal_one() {
        let f = OffsetCurve;
        let shape = [rect(0.0, 0.0, 100.0, 60.0)];
        let cx = Context::default();
        let given = |pairs: &[(&'static str, f64)]| Args::new(PARAMS, pairs.iter().map(|&(k, v)| (k, Input::Number(v)))).unwrap();
        let left_out = given(&[("horizontal", 12.0)]);
        let same = given(&[("horizontal", 12.0), ("vertical", 12.0)]);
        let other = given(&[("horizontal", 12.0), ("vertical", 5.0)]);
        let grown = f.apply(&shape, &left_out, &cx).unwrap();
        assert_eq!(grown, f.apply(&shape, &same, &cx).unwrap());
        assert_ne!(grown, f.apply(&shape, &other, &cx).unwrap());
        assert!(near(bounds(&grown), -12.0, -12.0, 112.0, 72.0));
        // The string always holds both values; one with the vertical value left out reads the same.
        assert_eq!(FilterString::write(&f, &left_out, &[], &[]), "OffsetCurve;12;12;0;0.5;");
        let read = |s: &str| f.read_items(&FilterString::parse(s).unwrap().items).unwrap();
        assert_eq!(read("OffsetCurve;12"), left_out);
        assert_eq!(read("OffsetCurve;12;12"), left_out);
        assert_eq!(read("OffsetCurve;12;5"), other);
        assert_eq!(read(&FilterString::write(&f, &Args::defaults(PARAMS), &[], &[])), Args::defaults(PARAMS));
        // Strokes follow too.
        let stroke = |vertical: Option<f64>| {
            let mut v = vec![("horizontal", Input::Number(8.0)), ("makeStroke", Input::Bool(true))];
            v.extend(vertical.map(|n| ("vertical", Input::Number(n))));
            f.apply(&shape, &Args::new(PARAMS, v).unwrap(), &cx).unwrap()
        };
        assert_eq!(stroke(None), stroke(Some(8.0)));
    }

    #[test]
    fn hostile_settings_and_outlines_are_errors() {
        let square = [rect(0.0, 0.0, 100.0, 100.0)];
        for o in [
            options(f64::NAN, 1.0),
            options(1.0, f64::INFINITY),
            options(MAX_OFFSET * 2.0, 1.0),
            OffsetOptions { position: 101.0, ..stroked(10.0, CapStyle::Flat) },
            OffsetOptions { position: f64::NAN, ..stroked(10.0, CapStyle::Flat) },
        ] {
            assert!(offset_curve(&square, &o, 1.0).is_err(), "{o:?}");
        }
        let nan = poly(true, &[(0.0, 0.0), (f64::NAN, 0.0), (10.0, 10.0)]);
        assert!(offset_curve(&[nan], &options(10.0, 10.0), 1.0).is_err());
        // Near the coordinate limit the result would leave it.
        let edge = [rect(crate::MAX_COORDINATE - 10.0, 0.0, crate::MAX_COORDINATE, 10.0)];
        assert!(offset_curve(&edge, &OffsetOptions { compatible: true, ..options(100.0, 100.0) }, 1.0).is_err());
        // Zero distances change nothing.
        assert_eq!(offset_curve(&square, &options(0.0, 0.0), 1.0).unwrap(), square.to_vec());
    }
    /// A hook whose last curve ends in a tight turn into a straight face: the corner is mitred
    /// like any other, not cut off along the face's own offset.
    #[test]
    fn a_curve_ending_in_a_sharp_turn_is_mitred() {
        let on = |x: f64, y: f64, k: NodeKind| Node::new(Point::new(x, y), k);
        let off = |x: f64, y: f64| Node::off(Point::new(x, y));
        let hook = Contour::new(
            true,
            vec![
                on(14.0, -155.0, NodeKind::Curve),
                off(89.0, -155.0),
                off(134.0, -121.0),
                on(134.0, -28.0, NodeKind::Curve),
                on(134.0, 578.0, NodeKind::Line),
                on(81.0, 578.0, NodeKind::Line),
                on(81.0, -25.0, NodeKind::Line),
                off(81.0, -67.0),
                off(78.0, -111.0),
                on(8.0, -111.0, NodeKind::Curve),
                off(5.0, -111.0),
                off(-14.0, -111.0),
                on(-16.0, -110.0, NodeKind::Curve),
                on(-16.0, -153.0, NodeKind::Line),
                off(-12.0, -154.0),
                off(9.0, -155.0),
            ],
        );
        let out = offset_curve(&[hook], &options(20.0, 20.0), 0.0).unwrap();
        let tip = out
            .iter()
            .flat_map(|c| c.nodes.iter())
            .filter(|n| n.on_curve())
            .any(|n| (n.point.x + 36.0).abs() < 0.5 && (n.point.y + 77.6).abs() < 1.0);
        assert!(tip, "no mitre tip near (-36, -77.6): {:?}", out.iter().map(on_curve).collect::<Vec<_>>());
    }

    /// A circle of radius `r` as four quadratic splines of two off-curve points each, the
    /// off-curve points on the corners of the octagon around it, counter-clockwise.
    fn quad_circle(r: f64) -> Contour {
        let at = |degrees: f64, radius: f64| Point::new(radius * degrees.to_radians().cos(), radius * degrees.to_radians().sin());
        let corner = r / 22.5_f64.to_radians().cos();
        let mut nodes = Vec::new();
        for k in 0..4 {
            let base = 90.0 * f64::from(k);
            nodes.push(Node { smooth: true, ..Node::new(at(base + 22.5, r), NodeKind::QCurve) });
            nodes.push(Node::off(at(base + 45.0, corner)));
            nodes.push(Node::off(at(base + 90.0, corner)));
        }
        Contour::new(true, nodes)
    }

    #[test]
    fn a_quadratic_layer_gets_quadratic_offsets_strokes_and_caps() {
        use glyphcraft_geom::Shape as _;
        let f = OffsetCurve;
        let cx = Context::default();
        let ring = [quad_circle(100.0)];
        let arc = [Contour::new(
            false,
            vec![
                Node::new(Point::new(0.0, 0.0), NodeKind::Line),
                Node::off(Point::new(50.0, 100.0)),
                Node::new(Point::new(100.0, 0.0), NodeKind::QCurve),
            ],
        )];
        let stroke = |cap: &'static str| vec![("horizontal", Input::Number(10.0)), ("makeStroke", Input::Bool(true)), ("capStyle", Input::Text(cap))];
        let mut compatible = stroke("round");
        compatible.push(("keepCompatible", Input::Bool(true)));
        type Case<'a> = (&'a [Contour], Vec<(&'static str, Input<'a>)>, OffsetOptions);
        let cases: [Case<'_>; 5] = [
            (&ring, vec![("horizontal", Input::Number(20.0))], options(20.0, 20.0)),
            (&ring, vec![("horizontal", Input::Number(-15.0))], options(-15.0, -15.0)),
            (&ring, stroke("flat"), stroked(10.0, CapStyle::Flat)),
            (&arc, stroke("round"), stroked(10.0, CapStyle::Round)),
            (&arc, compatible, OffsetOptions { compatible: true, ..stroked(10.0, CapStyle::Round) }),
        ];
        for (i, (input, given, o)) in cases.into_iter().enumerate() {
            let out = f.apply(input, &Args::new(PARAMS, given).unwrap(), &cx).unwrap();
            let nodes = || out.iter().flat_map(|c| &c.nodes);
            assert!(nodes().all(|n| n.kind != NodeKind::Curve), "case {i}: a cubic left in {out:?}");
            assert!(nodes().any(|n| n.kind == NodeKind::QCurve), "case {i}: no quadratic in {out:?}");
            // The splines stay within half a unit of the cubic result all round.
            let cubic = offset_curve(input, &o, 0.0).unwrap();
            let perimeter: f64 = cubic.iter().map(|c| c.to_bez().unwrap().perimeter(0.1)).sum();
            let (a, b) = (area(&out), area(&cubic));
            assert!((a - b).abs() <= 0.5 * perimeter, "case {i}: area {a} against {b}");
        }
        // A layer of lines only follows the context: round caps come back quadratic.
        let line = [poly(false, &[(0.0, 0.0), (100.0, 0.0)])];
        let args = Args::new(PARAMS, stroke("round")).unwrap();
        let quadratic = Context { quadratic: true, ..Context::default() };
        let kinds = |cx: &Context| f.apply(&line, &args, cx).unwrap().iter().flat_map(|c| c.nodes.iter().map(|n| n.kind)).collect::<Vec<_>>();
        assert!(kinds(&cx).contains(&NodeKind::Curve));
        let q = kinds(&quadratic);
        assert!(q.contains(&NodeKind::QCurve) && !q.contains(&NodeKind::Curve), "{q:?}");
    }
}
