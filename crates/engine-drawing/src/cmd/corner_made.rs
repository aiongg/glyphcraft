//! A corner that was cut stays a corner one can change (`path.setCorner`).
//!
//! An outline stores points and not how they came about. The first node of a corner that a command cut keeps a record of it
//! under [`CORNER`]: its kind and size, where the points of the corner and of the curves beside it stand, and where they
//! stood while it was sharp. The record counts for as long as the points of the corner stand to each other as it says: the
//! letter can move, and what lies beside the corner can change. A corner without a record, as in a font of others, is one
//! when cutting it again gives the same outline ([`super::corner_sizes`]).

#[cfg(test)]
#[path = "corner_made_tests.rs"]
mod tests;

use glyphcraft_geom::{CubicBez, ParamCurve, ParamCurveNearest, Point, Vec2};
use glyphcraft_model::fc_keys::CORNER;
use glyphcraft_model::plist::{Array, Dict, Number, Str, Value as PValue};
use glyphcraft_model::{Font, MAX_COORDINATE, Node, Path};
use glyphcraft_pathops::filters::Context;
use glyphcraft_pathops::filters::round_corners::{corner_fit, round_corners};
use glyphcraft_pathops::{self as po, corner_helpers as ch};
use serde_json::{Value, json};

use super::common::grid;
use super::corner_helpers::{default_ink_trap_width, default_loop_size, to_contour, to_path};
use super::corner_sizes::{self, Geometric};
use super::keep_marks::Marks;
use super::node::group;
use super::pathops::{MAX_OVERLAP, default_overlap};
use super::*;
use crate::params::{Params, TargetKind, Targets};

/// Most points of a corner, and of a curve beside it, that a record holds.
const MAX_POINTS: usize = 64;
/// How far a point may be from where the record has it: files keep three decimals.
const SAME: f64 = 0.05;
/// The radius of a rounding nobody gave one, as a part of the em.
const DEFAULT_RADIUS_SHARE: f64 = 0.04;
/// How much of a curve must be left for the whole of it to be found again from what is left.
const LEAST_LEFT: f64 = 0.05;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.setCorner",
            "Set Corner",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", points: [[shape, node]], kind: \"sharp\" | \"round\" | \"inkTrap\" | \"open\" | \"loop\", size?: number (the radius, the width of the ink trap, or how far the sides go past the corner; default: 4% of the em for a rounding, else what path.makeInkTrap, path.openCorner and path.loopCorner take; for an open corner that is a length for each direction)} makes the corners at `points` corners of this kind and size. A point is a corner node, or a node of a corner that was cut earlier: that whole corner becomes sharp first. Other nodes are left alone; at least one must be a corner → {selection: {glyph, layer, points}} (the first and the last node of each corner)",
            has_doc,
            set_corner
        )
        .targets(&[TargetKind::Layer, TargetKind::Points]),
    ]
}

/// What a corner was cut into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CornerKind {
    Round,
    InkTrap,
    Open,
    Loop,
}

impl CornerKind {
    pub fn name(self) -> &'static str {
        match self {
            CornerKind::Round => "round",
            CornerKind::InkTrap => "inkTrap",
            CornerKind::Open => "open",
            CornerKind::Loop => "loop",
        }
    }

    fn of(name: &str) -> Option<CornerKind> {
        [CornerKind::Round, CornerKind::InkTrap, CornerKind::Open, CornerKind::Loop].into_iter().find(|kind| kind.name() == name)
    }
}

/// A corner that was cut earlier.
#[derive(Clone, Debug, PartialEq)]
pub struct MadeCorner {
    pub kind: CornerKind,
    /// `None` when no size gives the outline as it is.
    pub size: Option<f64>,
    /// The first and the last on-curve node of it, in the direction of the path.
    pub start: usize,
    pub end: usize,
    /// The largest size that changes something, where the kind has one.
    pub largest: Option<f64>,
    record: Option<Record>,
}

/// The corner of `path` that the on-curve node `node` belongs to.
pub fn corner_at(font: &Font, path: &Path, node: usize) -> Option<MadeCorner> {
    corner_on(&path.settled(), node, grid(font))
}

fn corner_on(path: &Path, node: usize, step: f64) -> Option<MadeCorner> {
    if path.nodes.len() > corner_sizes::MAX_POINTS || !path.nodes.get(node)?.on_curve() {
        return None;
    }
    if let Some((start, record)) = recorded(path, node) {
        let end = steps_on(path, start, record.count().checked_sub(1)?)?;
        let sharp = record.restored(path, start);
        let largest = sharp.and_then(|sharp| match record.kind {
            CornerKind::Round => corner_sizes::largest_radius(&sharp.path, sharp.node),
            CornerKind::InkTrap => corner_sizes::largest_ink_trap(&sharp.path, sharp.node),
            CornerKind::Open | CornerKind::Loop => None,
        });
        return Some(MadeCorner { kind: record.kind, size: Some(record.size), start, end, largest, record: Some(record) });
    }
    let Geometric { round, start, end, size, largest } = corner_sizes::geometric(path, node, step)?;
    let kind = if round { CornerKind::Round } else { CornerKind::Open };
    Some(MadeCorner { kind, size, start, end, largest, record: None })
}

/// Whether the node `node` of `path` is a corner that can be cut.
pub fn is_corner(path: &Path, node: usize) -> bool {
    path.nodes.len() <= corner_sizes::MAX_POINTS && corner_fit(&to_contour(&path.settled()), node).is_some()
}

/// The nodes that `path.setCorner` selects once it made the corners at `nodes` of `path` into `kind`, sharp without one.
pub fn nodes_after(font: &Font, path: &Path, nodes: Vec<usize>, kind: Option<CornerKind>, size: f64) -> Vec<usize> {
    recut(path, nodes, kind, Vec2::new(size, size), grid(font)).ok().flatten().map(|(_, nodes)| nodes).unwrap_or_default()
}

/// A path one of whose corners is sharp again.
pub(super) struct Sharp {
    pub(super) path: Path,
    /// The node that is the corner.
    pub(super) node: usize,
    /// Where each node of the path before is now; `None` for those of the corner.
    pub(super) moved: Vec<Option<usize>>,
}

fn sharpened(path: &Path, corner: &MadeCorner, step: f64) -> Option<Sharp> {
    match &corner.record {
        Some(record) => record.restored(path, corner.start),
        None => corner_sizes::sharp(path, corner.kind == CornerKind::Round, corner.start, corner.end, step),
    }
}

// ── The record ──────────────────────────────────────────────────────────────────────────────────

/// What a corner node remembers. Every place counts from the first node of the corner.
#[derive(Clone, Debug, PartialEq)]
struct Record {
    kind: CornerKind,
    size: f64,
    /// The curve before the corner, from the node it begins at to its last handle; empty for a line.
    before: Pair,
    /// The points of the corner now, and the one node it was.
    corner: Pair,
    /// The curve after the corner, from its first handle to the node it ends at; empty for a line.
    after: Pair,
}

/// Points as they stand, and as they stood while the corner was sharp.
#[derive(Clone, Debug, Default, PartialEq)]
struct Pair {
    now: Vec<Vec2>,
    was: Vec<Vec2>,
}

fn near(a: &[Vec2], b: &[Vec2]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (*a - *b).hypot() <= SAME)
}

impl Pair {
    fn write(&self) -> PValue {
        let flat = |points: &[Vec2]| {
            let numbers = points.iter().flat_map(|p| [p.x, p.y]).map(|v| PValue::Number(number(v))).collect();
            PValue::Array(Array { items: numbers, ..Array::default() })
        };
        PValue::Array(Array { items: vec![flat(&self.now), flat(&self.was)], ..Array::default() })
    }

    fn read(value: &PValue) -> Option<Pair> {
        let points = |value: &PValue| -> Option<Vec<Vec2>> {
            let items = &value.as_array()?.items;
            if items.len() > 2 * MAX_POINTS || !items.len().is_multiple_of(2) {
                return None;
            }
            let numbers: Vec<f64> = items.iter().map(amount).collect::<Option<_>>()?;
            Some(numbers.as_chunks::<2>().0.iter().map(|[x, y]| Vec2::new(*x, *y)).collect())
        };
        let [now, was] = value.as_array()?.items.as_slice() else { return None };
        Some(Pair { now: points(now)?, was: points(was)? })
    }
}

/// A coordinate as files keep it: whole, or with three decimals.
fn number(value: f64) -> Number {
    let value = (value * 1000.0).round() / 1000.0;
    #[allow(clippy::cast_possible_truncation)]
    if value.fract() == 0.0 && value.abs() < 1e15 { Number::int(value as i64) } else { Number::float(value).unwrap_or_else(|| Number::int(0)) }
}

fn amount(value: &PValue) -> Option<f64> {
    let number = value.as_num().map(|n| n.as_f64()).or_else(|| value.as_str()?.trim().parse().ok())?;
    (number.is_finite() && number.abs() <= 4.0 * MAX_COORDINATE).then_some(number)
}

impl Record {
    fn count(&self) -> usize {
        self.corner.now.len()
    }

    fn write(&self) -> PValue {
        let mut out = Dict::default();
        out.insert("kind", PValue::String(Str::from(self.kind.name())));
        out.insert("size", PValue::Number(number(self.size)));
        out.insert("before", self.before.write());
        out.insert("corner", self.corner.write());
        out.insert("after", self.after.write());
        PValue::Dict(out)
    }

    fn read(node: &Node) -> Option<Record> {
        let dict = node.info.user_data.get(CORNER)?.as_dict()?;
        let pair = |key: &str| Pair::read(dict.get(key)?);
        let record = Record {
            kind: CornerKind::of(dict.get("kind")?.as_str()?)?,
            size: amount(dict.get("size")?).filter(|size| *size > 0.0)?,
            before: pair("before")?,
            corner: pair("corner")?,
            after: pair("after")?,
        };
        (record.corner.was.len() == 1 && record.count() >= 2).then_some(record)
    }

    /// Whether the points from `start` on stand to each other as the record says.
    fn holds(&self, path: &Path, start: usize) -> bool {
        let ends = steps_on(path, start, self.count().saturating_sub(1)).and_then(|end| path.nodes.get(end));
        self.count() < path.nodes.len()
            && ends.is_some_and(Node::on_curve)
            && near(&places(path, start, &run(path, start, self.count())), &self.corner.now)
    }

    /// `path` with the corner that begins at `start` sharp, and the curves beside it as they were.
    fn restored(&self, path: &Path, start: usize) -> Option<Sharp> {
        let corner = *self.corner.was.first()?;
        let end = steps_on(path, start, self.count().checked_sub(1)?)?;
        let (from, last) = (path.nodes.get(start)?.point(), path.nodes.get(end)?.point() - path.nodes.get(start)?.point());
        let (before, after) = (arm(path, start, false), arm(path, end, true));
        if before.iter().skip(1).any(|n| after.contains(n)) {
            return None;
        }
        let mut handles: Vec<(usize, Point)> = Vec::new();
        let mut set = |at: &[usize], to: Vec<Vec2>| handles.extend(at.iter().copied().zip(to.into_iter().map(|p| from + p)));
        if let Some((_, own)) = before.split_first() {
            let now = places(path, start, &before);
            let far = self.before.now.first().zip(self.before.was.first()).is_some_and(|(a, b)| near(&[*a], &[*b]));
            if far && near(&now, &self.before.now) && self.before.was.len() == now.len() {
                set(own, self.before.was.iter().skip(1).copied().collect());
            } else if self.kind == CornerKind::Round {
                let whole = || Some((curve(&self.before.was, &[corner])?, curve(&self.before.now, &[Vec2::ZERO])?));
                if let Some(to) = whole().zip(curve(&now, &[Vec2::ZERO])).and_then(|((whole, left), piece)| grown(whole, left, piece, true)) {
                    set(own, to.to_vec());
                }
            } else if let Some((n, place)) = own.last().zip(now.last()) {
                set(&[*n], vec![*place + corner]);
            }
        }
        if let Some((_, own)) = after.split_last() {
            let now = places(path, start, &after);
            let far = self.after.now.last().zip(self.after.was.last()).is_some_and(|(a, b)| near(&[*a], &[*b]));
            if far && near(&now, &self.after.now) && self.after.was.len() == now.len() {
                set(own, self.after.was.iter().copied().take(own.len()).collect());
            } else if self.kind == CornerKind::Round {
                let whole = || Some((curve(&[corner], &self.after.was)?, curve(&[last], &self.after.now)?));
                if let Some(to) = whole().zip(curve(&[last], &now)).and_then(|((whole, left), piece)| grown(whole, left, piece, false)) {
                    set(own, to.to_vec());
                }
            } else if let Some((n, place)) = own.first().zip(now.first()) {
                set(&[*n], vec![*place + corner - last]);
            }
        }
        merged(path, start, self.count(), from + corner, &handles)
    }
}

/// The cubic curve through the points `a` and then `b`, when they are four.
fn curve(a: &[Vec2], b: &[Vec2]) -> Option<CubicBez> {
    let mut all = a.iter().chain(b).map(|p| p.to_point());
    let out = CubicBez::new(all.next()?, all.next()?, all.next()?, all.next()?);
    all.next().is_none().then_some(out)
}

/// The two handles of `piece` as it goes on to the corner. It is what became of `left`, the part of `whole` that was left;
/// the corner is where `whole` ends (`ends`) or begins.
fn grown(whole: CubicBez, left: CubicBez, piece: CubicBez, ends: bool) -> Option<[Vec2; 2]> {
    let (from, to) = (whole.nearest(left.p0, 1e-6).t, whole.nearest(left.p3, 1e-6).t);
    let long = to - from;
    if long.is_nan() || long < LEAST_LEFT {
        return None;
    }
    let out = if ends { piece.subsegment(0.0..(1.0 - from) / long) } else { piece.subsegment(-from / long..1.0) };
    let sound = |p: Point| p.x.is_finite() && p.y.is_finite();
    (sound(out.p1) && sound(out.p2)).then_some([out.p1.to_vec2(), out.p2.to_vec2()])
}

/// The node `count` steps after `node`, over the start of a closed path.
fn steps_on(path: &Path, node: usize, count: usize) -> Option<usize> {
    let (at, len) = (node.checked_add(count)?, path.nodes.len());
    if at < len { Some(at) } else { at.checked_sub(len).filter(|at| path.closed && *at < node) }
}

/// The `count` nodes from `start` on.
fn run(path: &Path, start: usize, count: usize) -> Vec<usize> {
    (0..count.min(MAX_POINTS)).map_while(|k| steps_on(path, start, k)).collect()
}

/// The curve that ends at `node`, or with `on` the one that begins there, without `node` itself, in the direction of the path;
/// empty for a line and beside the end of an open path.
fn arm(path: &Path, node: usize, on: bool) -> Vec<usize> {
    let len = path.nodes.len();
    let mut out = Vec::new();
    let mut at = node;
    for _ in 0..len.min(MAX_POINTS) {
        let next = match (on, at) {
            (true, _) => steps_on(path, at, 1),
            (false, 0) => {
                if path.closed {
                    len.checked_sub(1)
                } else {
                    None
                }
            }
            (false, _) => at.checked_sub(1),
        };
        let Some(next) = next else { return Vec::new() };
        out.push(next);
        at = next;
        if path.nodes.get(at).is_none_or(Node::on_curve) {
            break;
        }
    }
    if out.len() < 2 || path.nodes.get(at).is_none_or(|n| !n.on_curve()) {
        return Vec::new();
    }
    if !on {
        out.reverse();
    }
    out
}

/// Where the nodes `of` stand, from `start`.
fn places(path: &Path, start: usize, of: &[usize]) -> Vec<Vec2> {
    let Some(from) = path.nodes.get(start).map(Node::point) else { return Vec::new() };
    of.iter().filter_map(|n| path.nodes.get(*n)).map(|n| n.point() - from).collect()
}

/// The recorded corner `node` belongs to, by its first node.
fn recorded(path: &Path, node: usize) -> Option<(usize, Record)> {
    let known = path.nodes.iter().enumerate().filter(|(_, n)| n.info.user_data.get(CORNER).is_some());
    known
        .filter_map(|(start, n)| Some((start, Record::read(n)?)))
        .find(|(start, record)| run(path, *start, record.count()).contains(&node) && record.holds(path, *start))
}

/// `path` with one sharp node at `corner` in place of the `count` points from `start` on, and the points of `handles` where
/// they say.
pub(super) fn merged(path: &Path, start: usize, count: usize, corner: Point, handles: &[(usize, Point)]) -> Option<Sharp> {
    let gone: Vec<usize> = run(path, start, count).into_iter().skip(1).collect();
    let mut nodes: Vec<(usize, Node)> = path.nodes.iter().cloned().enumerate().filter(|(n, _)| !gone.contains(n)).collect();
    for (n, node) in &mut nodes {
        if *n == start {
            (node.x, node.y, node.smooth, node.tangent) = (corner.x, corner.y, false, false);
            forget(node);
        } else if let Some((_, to)) = handles.iter().find(|(at, _)| at == n) {
            (node.x, node.y) = (to.x, to.y);
        }
    }
    // The path began inside the corner: it begins at the corner now, and not at a handle.
    if path.closed && nodes.first().is_some_and(|(_, n)| !n.on_curve()) && nodes.last().is_some_and(|(_, n)| n.on_curve()) {
        nodes.rotate_right(1);
    }
    let mut moved = vec![None; path.nodes.len()];
    for (now, (was, _)) in nodes.iter().enumerate() {
        if let Some(moved) = moved.get_mut(*was).filter(|_| *was != start) {
            *moved = Some(now);
        }
    }
    let node = nodes.iter().position(|(n, _)| *n == start)?;
    let nodes = nodes.into_iter().map(|(_, node)| node).collect();
    Some(Sharp { path: Path { nodes, ..path.clone() }, node, moved })
}

/// Takes the record of a corner off `node`.
fn forget(node: &mut Node) {
    if node.info.user_data.get(CORNER).is_none() {
        return;
    }
    let data = &mut node.info.user_data.0;
    if let Some(at) = data.entries.iter().position(|(key, _)| key.as_str() == CORNER) {
        data.remove_at(at);
    }
    node.info.tidy();
}

/// Takes the records off those of `nodes`, which a command left sharp, whose corners are gone.
pub(super) fn drop_gone(path: &mut Path, nodes: &[usize]) {
    for &at in nodes {
        let holds = path.nodes.get(at).and_then(Record::read).is_some_and(|record| record.holds(path, at));
        if !holds && let Some(node) = path.nodes.get_mut(at) {
            forget(node);
        }
    }
}

/// Has the corners `corners` of `sharp`, which a command cut and got `cut`, remember what they were. `size` gives the size of
/// each. Returns the first and the last node of each corner; `None`, and nothing noted, where the points of the two paths
/// do not answer to each other, as when two roundings meet.
pub(super) fn remember(
    sharp: &Path,
    cut: &mut Path,
    corners: &[usize],
    kind: CornerKind,
    size: impl Fn(usize) -> f64,
) -> Option<Vec<(usize, usize)>> {
    let mut corners = corners.to_vec();
    corners.sort_unstable();
    corners.dedup();
    // The places the outline has: a super-smooth node beside the corner may be drawn elsewhere in one of the two.
    let (sharp, now) = (sharp.settled(), cut.settled().into_owned());
    let (sharp, cut_nodes) = (&*sharp, &now.nodes);
    let extra = cut.nodes.len().checked_sub(sharp.nodes.len()).filter(|extra| *extra > 0)?;
    if corners.is_empty() || !extra.is_multiple_of(corners.len()) || cut.closed != sharp.closed {
        return None;
    }
    let each = extra.checked_div(corners.len()).filter(|each| *each < MAX_POINTS)?;
    // Where the node `n` is after the cut; of a corner, its first point.
    let after = |n: usize| n + each * corners.partition_point(|c| *c < n);
    let same = sharp.nodes.iter().enumerate().all(|(n, was)| {
        let Some(now) = cut_nodes.get(after(n)) else { return false };
        if corners.binary_search(&n).is_ok() {
            was.on_curve() && now.on_curve() && cut_nodes.get(after(n) + each).is_some_and(Node::on_curve)
        } else {
            now.kind == was.kind && (!was.on_curve() || now.point().distance(was.point()) <= SAME)
        }
    });
    if !same {
        return None;
    }
    let mut records = Vec::with_capacity(corners.len());
    for &corner in &corners {
        let (start, end) = (after(corner), after(corner) + each);
        let from = cut_nodes.get(start)?.point() - sharp.nodes.get(corner)?.point();
        // The places of the sharp path too count from the first node of the cut corner.
        let was = |of: &[usize]| places(sharp, corner, of).into_iter().map(|p| p - from).collect::<Vec<Vec2>>();
        let pair = |on: bool| Pair { now: places(&now, start, &arm(&now, if on { end } else { start }, on)), was: was(&arm(sharp, corner, on)) };
        let own = Pair { now: places(&now, start, &run(&now, start, each + 1)), was: was(&[corner]) };
        records.push((start, end, Record { kind, size: size(corner), before: pair(false), corner: own, after: pair(true) }));
    }
    for (start, _, record) in &records {
        if let Some(node) = cut.nodes.get_mut(*start) {
            node.info.user_data.0.insert(CORNER, record.write());
        }
    }
    Some(records.into_iter().map(|(start, end, _)| (start, end)).collect())
}

/// The size a corner of `path` gets that is cut with `size`: no larger than what fits.
pub(super) fn fitting(path: &Path, corner: usize, kind: CornerKind, size: f64) -> f64 {
    let most = match kind {
        CornerKind::Round => corner_sizes::largest_radius(path, corner),
        CornerKind::InkTrap => corner_sizes::largest_ink_trap(path, corner),
        CornerKind::Open | CornerKind::Loop => None,
    };
    most.map_or(size, |most| size.min(most))
}

// ── The command ─────────────────────────────────────────────────────────────────────────────────

/// `path` with the corners at `nodes` cut into `kind`, sharp without one, and what to select of them; `None` where no node
/// is of a corner. The super-smooth nodes that are left stay so. `size` is how far the level and the upright sides of an open
/// corner go past it; the other kinds have one size, `size.x`.
fn recut(
    path: &Path,
    nodes: Vec<usize>,
    kind: Option<CornerKind>,
    size: Vec2,
    step: f64,
) -> std::result::Result<Option<(Path, Vec<usize>)>, po::PathOpError> {
    let mut made = recut_settled(&path.settled(), nodes, kind, size, step)?;
    if let Some((made, _)) = &mut made {
        Marks::of([path]).put(made, step);
    }
    Ok(made)
}

/// [`recut`] of a path in its settled form.
fn recut_settled(
    path: &Path,
    nodes: Vec<usize>,
    kind: Option<CornerKind>,
    size: Vec2,
    step: f64,
) -> std::result::Result<Option<(Path, Vec<usize>)>, po::PathOpError> {
    let mut now = path.clone();
    let mut waiting = nodes;
    let mut sharp: Vec<usize> = Vec::new();
    while let Some(node) = waiting.pop() {
        let Some(found) = corner_on(&now, node, step) else {
            if corner_fit(&to_contour(&now), node).is_some() {
                sharp.push(node);
            }
            continue;
        };
        let Some(made) = sharpened(&now, &found, step) else { continue };
        for list in [&mut waiting, &mut sharp] {
            *list = list.iter().filter_map(|n| made.moved.get(*n).copied().flatten()).collect();
        }
        sharp.push(made.node);
        now = made.path;
    }
    sharp.sort_unstable();
    sharp.dedup();
    if sharp.is_empty() {
        return Ok(None);
    }
    drop_gone(&mut now, &sharp);
    let Some(kind) = kind else { return Ok(Some((now, sharp))) };
    let contour = to_contour(&now);
    let mut opened = Vec::new();
    let cut = match kind {
        CornerKind::Round => {
            let selection: Vec<(usize, usize)> = sharp.iter().map(|n| (0, *n)).collect();
            let cx = Context { grid: step, selection: &selection, ..Context::default() };
            round_corners(std::slice::from_ref(&contour), size.x, false, &cx)?.pop()
        }
        CornerKind::InkTrap => Some(ch::make_ink_traps(&contour, &sharp, size.x, step)?.contour),
        CornerKind::Open => {
            let open = po::open_corners(&contour, &sharp, size, step)?;
            opened = open.nodes;
            Some(open.contour)
        }
        CornerKind::Loop => Some(ch::loop_corners(&contour, &sharp, size.x, step)?.contour),
    };
    let Some(cut) = cut else { return Ok(None) };
    let mut out = to_path(&cut, &now);
    // Sides that go past the corner by different lengths have no one size to note.
    let ends = if kind == CornerKind::Open && size.x != size.y {
        None
    } else {
        remember(&now, &mut out, &sharp, kind, |corner| fitting(&now, corner, kind, size.x))
    };
    Ok(Some((out, ends.map_or(opened, |ends| ends.into_iter().flat_map(|(start, end)| [start, end]).collect()))))
}

fn set_corner(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.setCorner", v)?;
    let t = Targets::parse(&p)?;
    if t.points.is_empty() {
        return Err(p.bad("give `points`: nodes of the corners"));
    }
    let kind = match p.str("kind")? {
        "sharp" => None,
        name => Some(CornerKind::of(name).ok_or_else(|| p.bad(format!("`kind` must be sharp, round, inkTrap, open or loop, got \"{name}\"")))?),
    };
    let most = match kind {
        Some(CornerKind::InkTrap) => ch::MAX_INK_TRAP_WIDTH,
        Some(CornerKind::Open) => MAX_OVERLAP,
        Some(CornerKind::Loop) => ch::MAX_LOOP_SIZE,
        _ => MAX_COORDINATE,
    };
    let font = s.font()?;
    let step = grid(font);
    let size = match p.opt_f64("size")? {
        Some(size) if size > 0.0 && size <= most => Vec2::new(size, size),
        Some(size) => return Err(p.bad(format!("`size` must be above 0 and at most {most}, got {size}"))),
        None => {
            let master = t.resolve(font)?.master;
            let one = |size: f64| Vec2::new(size, size);
            match kind {
                Some(CornerKind::InkTrap) => one(default_ink_trap_width(font, master)),
                Some(CornerKind::Open) => default_overlap(font, master),
                Some(CornerKind::Loop) => one(default_loop_size(font, master)),
                _ => one(f64::from(font.units_per_em) * DEFAULT_RADIUS_SHARE),
            }
        }
    };
    let picked = s.edit("Set Corner", |font| {
        t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            let mut out = Vec::new();
            for (shape, nodes) in group(&t.points) {
                let Some(path) = parts.path_mut(shape) else { continue };
                let on: Vec<usize> = nodes.into_iter().filter(|n| path.nodes.get(*n).is_some_and(Node::on_curve)).collect();
                if let Some((cut, nodes)) = recut(path, on, kind, size, step).map_err(|e| p.bad(e.to_string()))? {
                    out.push((shape, nodes));
                    *path = cut;
                }
            }
            if out.is_empty() {
                return Err(p.bad("none of the nodes is of a corner"));
            }
            Ok(out)
        })
    })?;
    let mut selection = Targets::new(p.command(), t.glyph.clone(), t.layer.clone());
    selection.side = t.side;
    selection.points = picked.into_iter().flat_map(|(shape, nodes)| nodes.into_iter().map(move |node| (shape, node))).collect();
    Ok(json!({ "selection": selection.to_json() }))
}
