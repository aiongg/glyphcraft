//! The point map: from each source node to its exported TrueType point.
//!
//! Rows: `hinting.tt.cubicSourceQuadraticOutput`, `hinting.tt.export.overlapRemovalMovesHints`,
//! `hint.tt.getPointIndexes`. The map is built from the outline as the TrueType stage prepared it
//! (`outline.rs`: decomposition, overlap removal, cubic-to-quadratic conversion, direction), by
//! position, so it holds through every step that renumbers points:
//!
//! | Source node | Exported point |
//! |---|---|
//! | on-curve | the on-curve point at its place (within [`SAME_PLACE`]); with several, the one in the contour where most of its path's nodes landed. It is never left out as an implied point |
//! | on-curve, removed by overlap removal | the nearest on-curve point the removal created (the handbook's rule, as the editor's Remove Overlap applies it) |
//! | off-curve | the nearest off-curve point between the points of the on-curve nodes around it, on the shorter way round the contour; none when overlap removal took one of those nodes away |
//! | intersection of two segments | the created on-curve point nearest to where the two segments' chords cross |
//! | anything else | none: an instruction on it is left out with a warning |
//! | any node of a layer whose nodes are the glyph's points one for one (a compiled font's own outline) | the point it is, coincident points included |
//! | any node of a glyph exported with its own program (`tt_hints.rs`) | its place among the layer's nodes, in the order the program numbers them: such a glyph is written from its nodes, without overlap removal |
//!
//! A glyph with instructions is written from these points ([`exported`]): the same points
//! `write-fonts` writes from the prepared path, except that an on-curve point a source node maps
//! to is kept even where it could be implied. Composites have no map of their own: their
//! components' glyphs carry the programs (guess on `hinting.tt.export.instanceValues`).

use std::collections::HashMap;

use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_hinting::imported::{new_program_numbers_turned, numbers_turned};
use glyphcraft_hinting::{NodeRef, OutlinePoint, PointMap, TtInstruction, TtPoint};
use glyphcraft_model::{Font, Layer, MAX_COMPONENT_DEPTH, NodeKind, ResolvedGlyph, Shape, Target};
use read_fonts::tables::glyf::CurvePoint;
use write_fonts::tables::glyf::{Contour, SimpleGlyph};

use crate::outline::{self, Flavour, Prepared};
use crate::source_filters::OutlineFilters;
use crate::{CompileError, MAX_EXPANDED_ELEMENTS, MAX_TT_POINTS, Options};

/// How far, in font units, an exported point may lie from a source node and still be that
/// node: overlap removal computes the outline again in floating point.
pub const SAME_PLACE: f64 = 0.5;
/// Most distance comparisons one glyph's point map may make; past it, nodes are left unmapped.
pub const MAX_NEAREST_WORK: usize = 4_000_000;

/// One glyph's exported point numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphPointMap {
    /// `paths[path][node]`: path index as [`NodeRef::path`] counts paths, nodes in the model's
    /// order.
    pub paths: Vec<Vec<Option<u16>>>,
    /// Points created by overlap removal at intersections: (segment ends, point).
    pub intersections: Vec<(NodeRef, NodeRef, u16)>,
    pub count: u16,
    /// The glyph's own program counts the points: they are the nodes of its layer.
    pub own_program: bool,
}

impl PointMap for GlyphPointMap {
    fn point(&self, node: NodeRef) -> Option<u16> {
        self.paths.get(node.path)?.get(node.node).copied().flatten()
    }

    fn point_count(&self) -> u16 {
        self.count
    }

    fn intersection(&self, a: NodeRef, b: NodeRef) -> Option<u16> {
        self.intersections.iter().find(|(x, y, _)| (*x, *y) == (a, b) || (*x, *y) == (b, a)).map(|(_, _, p)| *p)
    }
}

/// A simple glyph as exported, with its point map.
#[derive(Clone, Debug)]
pub struct Exported {
    /// The `glyf` entry, without instructions.
    pub glyph: SimpleGlyph,
    /// Its points, rounded, in `glyf` order.
    pub outline: Vec<OutlinePoint>,
    pub contour_ends: Vec<u16>,
    pub map: GlyphPointMap,
}

#[derive(Clone, Copy, Debug)]
struct Pt {
    p: Point,
    on: bool,
    contour: usize,
}

/// The nodes of `layer`'s paths (paths only, in shape order) where the outline has them, as (position,
/// on-curve).
fn source_nodes(layer: &Layer) -> Vec<Vec<(Point, bool)>> {
    layer
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) => Some(p.resolved().nodes.iter().map(|n| (n.point(), n.on_curve())).collect()),
            _ => None,
        })
        .collect()
}

/// The points `write-fonts` makes of a prepared path, before implied on-curve points are left
/// out; `None` for a path with a cubic segment or a segment before any move.
fn path_points(path: &BezPath) -> Option<Vec<Vec<(Point, bool)>>> {
    let mut contours = Vec::new();
    let mut current: Option<Vec<(Point, bool)>> = None;
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                contours.extend(current.take());
                current = Some(vec![(p, true)]);
            }
            PathEl::LineTo(p) => current.as_mut()?.push((p, true)),
            PathEl::QuadTo(a, p) => {
                let c = current.as_mut()?;
                c.push((a, false));
                c.push((p, true));
            }
            PathEl::CurveTo(..) => return None,
            PathEl::ClosePath => {
                let c = current.as_mut()?;
                if c.len() > 1 && c.last() == c.first() {
                    c.pop();
                }
            }
        }
    }
    contours.extend(current);
    Some(contours)
}

fn round(v: f64) -> f64 {
    (v + 0.5).floor()
}

fn isclose(a: f64, b: f64) -> bool {
    a == b || (a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-9 * a.abs().max(b.abs()))
}

/// Can the on-curve point `i` of `c` be implied by its off-curve neighbours? (`write-fonts`'
/// test: halfway between them, before or after rounding.)
fn implied(c: &[(Point, bool)], i: usize) -> bool {
    let n = c.len();
    let (Some(&(p1, on)), Some(&(p0, on0)), Some(&(p2, on2))) = (c.get(i), c.get((i + n - 1) % n.max(1)), c.get((i + 1) % n.max(1))) else {
        return false;
    };
    if !on || on0 || on2 {
        return false;
    }
    implied_between(p0, p1, p2)
}

/// Is `p1` halfway between `p0` and `p2`, before or after rounding?
pub(crate) fn implied_between(p0: Point, p1: Point, p2: Point) -> bool {
    let mid = p0.midpoint(p2);
    (isclose(mid.x, p1.x) && isclose(mid.y, p1.y))
        || (round(p0.x) + round(p2.x) == round(p1.x) * 2.0 && round(p0.y) + round(p2.y) == round(p1.y) * 2.0)
}

fn cell(p: Point) -> (i64, i64) {
    // Finite and within the TrueType coordinate range here (checked by the outline stage).
    #[allow(clippy::cast_possible_truncation)]
    ((p.x / SAME_PLACE).floor() as i64, (p.y / SAME_PLACE).floor() as i64)
}

/// The glyph `layer` (the built master's layer of the glyph) exports as `prepared`, with its
/// point map. `instructions` name the intersections the map needs; `overlaps_removed`: overlap
/// removal ran, so removed nodes move to created points. `None` for a glyph that is not a simple
/// outline of quadratic curves: glyphs with cubic curves get no program.
pub fn exported(layer: &Layer, instructions: &[TtInstruction], prepared: &Prepared, overlaps_removed: bool) -> Option<Exported> {
    let (contours, droppable) = match prepared {
        Prepared::Simple(path) => (path_points(path)?, true),
        Prepared::Points(g) => {
            (g.contours.iter().map(|c| c.iter().map(|p| (Point::new(f64::from(p.x), f64::from(p.y)), p.on_curve)).collect()).collect(), false)
        }
        Prepared::Empty | Prepared::Composite { .. } | Prepared::Cubic(_) => return None,
    };
    let pts: Vec<Pt> = contours.iter().enumerate().flat_map(|(ci, c)| c.iter().map(move |&(p, on)| Pt { p, on, contour: ci })).collect();
    if pts.len() > MAX_TT_POINTS {
        return None;
    }
    // Where each contour starts in `pts`.
    let mut starts = Vec::with_capacity(contours.len());
    let mut at = 0usize;
    for c in &contours {
        starts.push(at);
        at += c.len();
    }
    let mut nodes = source_nodes(layer);
    if !droppable {
        // Points already rounded: compare them with the nodes rounded the same way.
        for (p, _) in nodes.iter_mut().flatten() {
            *p = Point::new(round(p.x), round(p.y));
        }
    }
    let one_for_one = !droppable && nodes == contours;
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, p) in pts.iter().enumerate().filter(|(_, p)| p.on) {
        grid.entry(cell(p.p)).or_default().push(i);
    }
    // Every lookup below spends from this one budget, so a hostile outline (thousands of
    // coincident points, segments with thousands of handles) stays linear.
    let mut work = 0usize;

    // On-curve nodes at their place, in the contour most of their path's nodes landed in.
    let mut map: Vec<Vec<Option<usize>>> = nodes.iter().map(|p| vec![None; p.len()]).collect();
    let mut known = vec![false; pts.len()];
    for (pi, path) in nodes.iter().enumerate() {
        let nearest: Vec<Option<usize>> = path.iter().map(|&(p, on)| if on { nearest_on(&grid, &pts, p, None, &mut work) } else { None }).collect();
        let mut votes: HashMap<usize, usize> = HashMap::new();
        for &i in nearest.iter().flatten() {
            *votes.entry(pts.get(i).map_or(0, |p| p.contour)).or_default() += 1;
        }
        let main = votes.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(c, _)| c);
        for (ni, (&first, &(p, _))) in nearest.iter().zip(path).enumerate() {
            let Some(first) = first else { continue };
            let pick = match main {
                Some(c) if pts.get(first).map(|q| q.contour) != Some(c) => nearest_on(&grid, &pts, p, Some(c), &mut work).unwrap_or(first),
                _ => first,
            };
            if let Some(slot) = map.get_mut(pi).and_then(|m| m.get_mut(ni)) {
                *slot = Some(pick);
            }
            if let Some(k) = known.get_mut(pick) {
                *k = true;
            }
        }
    }

    // Points overlap removal created: on-curve points no source node is at. (This includes
    // on-curve points the cubic-to-quadratic conversion added; guess on
    // `hinting.tt.export.overlapRemovalMovesHints`.)
    let created: Vec<usize> = if overlaps_removed {
        (0..pts.len()).filter(|&i| pts.get(i).is_some_and(|p| p.on) && known.get(i) == Some(&false)).collect()
    } else {
        Vec::new()
    };
    // Nodes that moved to a created point: the segments next to them are no longer theirs.
    let mut moved: Vec<Vec<bool>> = nodes.iter().map(|p| vec![false; p.len()]).collect();
    if overlaps_removed {
        for (pi, path) in nodes.iter().enumerate() {
            for (ni, &(p, on)) in path.iter().enumerate() {
                if on && map.get(pi).and_then(|m| m.get(ni)).copied().flatten().is_none() {
                    let found = nearest_created(&created, &pts, p, &mut work);
                    if let Some(slot) = map.get_mut(pi).and_then(|m| m.get_mut(ni)) {
                        *slot = found;
                    }
                    if let Some(m) = moved.get_mut(pi).and_then(|m| m.get_mut(ni)) {
                        *m = true;
                    }
                }
            }
        }
    }

    // Off-curve nodes: the nearest off-curve point of their segment, when both its ends are
    // still where they were.
    for (pi, path) in nodes.iter().enumerate() {
        let (prev, next) = on_curve_neighbours(path);
        for (ni, &(p, on)) in path.iter().enumerate() {
            if on {
                continue;
            }
            let end = |k: Option<usize>| -> Option<usize> {
                let k = k?;
                if moved.get(pi).and_then(|m| m.get(k)).copied().unwrap_or(true) {
                    return None;
                }
                map.get(pi).and_then(|m| m.get(k)).copied().flatten()
            };
            let ends = (end(prev.get(ni).copied().flatten()), end(next.get(ni).copied().flatten()));
            let found = match ends {
                (Some(a), Some(b)) => off_curve_between(&pts, &starts, a, b, p, &mut work),
                _ => None,
            };
            if let Some(slot) = map.get_mut(pi).and_then(|m| m.get_mut(ni)) {
                *slot = found;
            }
        }
    }

    if one_for_one {
        for (i, slot) in map.iter_mut().flatten().enumerate() {
            *slot = Some(i);
        }
    }

    // Intersections the instructions name.
    let mut crossings: Vec<(NodeRef, NodeRef, usize)> = Vec::new();
    if overlaps_removed {
        let named = instructions.iter().flat_map(|t| t.points()).filter_map(|p| match p {
            TtPoint::Intersection { a, b } => Some((a, b)),
            _ => None,
        });
        for (a, b) in named {
            if crossings.iter().any(|(x, y, _)| (*x, *y) == (a, b)) {
                continue;
            }
            if let Some(i) = chord_crossing(&nodes, a, b).and_then(|at| nearest_created(&created, &pts, at, &mut work)) {
                crossings.push((a, b, i));
            }
        }
    }

    // Leave out implied on-curve points no node maps to, then number what is left.
    let mut keep = vec![true; pts.len()];
    if droppable {
        let mut needed = vec![false; pts.len()];
        for i in map.iter().flatten().flatten().copied().chain(crossings.iter().map(|c| c.2)) {
            if let Some(k) = needed.get_mut(i) {
                *k = true;
            }
        }
        for (ci, c) in contours.iter().enumerate() {
            let start = starts.get(ci).copied().unwrap_or(0);
            for i in 0..c.len() {
                if implied(c, i)
                    && needed.get(start + i) == Some(&false)
                    && let Some(k) = keep.get_mut(start + i)
                {
                    *k = false;
                }
            }
        }
    }
    let mut number = vec![None; pts.len()];
    let mut next = 0u16;
    for (i, k) in keep.iter().enumerate() {
        if *k {
            if let Some(slot) = number.get_mut(i) {
                *slot = Some(next);
            }
            next = next.checked_add(1)?;
        }
    }
    let num = |i: usize| number.get(i).copied().flatten();

    let mut glyph_contours = Vec::with_capacity(contours.len());
    let mut outline = Vec::with_capacity(usize::from(next));
    let mut contour_ends = Vec::with_capacity(contours.len());
    for (ci, c) in contours.iter().enumerate() {
        let start = starts.get(ci).copied().unwrap_or(0);
        let mut points = Vec::with_capacity(c.len());
        for (i, &(p, on)) in c.iter().enumerate() {
            if keep.get(start + i) != Some(&true) {
                continue;
            }
            #[allow(clippy::cast_possible_truncation)]
            let (x, y) = (round(p.x) as i16, round(p.y) as i16);
            points.push(CurvePoint::new(x, y, on));
            outline.push(OutlinePoint { x: f64::from(x), y: f64::from(y), on_curve: on });
        }
        if !points.is_empty() {
            contour_ends.push(u16::try_from(outline.len().checked_sub(1)?).ok()?);
        }
        glyph_contours.push(Contour::from(points));
    }
    let bbox = match prepared {
        Prepared::Simple(path) => path.control_box().into(),
        Prepared::Points(g) => g.bbox,
        _ => Default::default(),
    };
    let glyph = SimpleGlyph { bbox, contours: glyph_contours, instructions: Vec::new(), overlaps: false };
    let map = GlyphPointMap {
        paths: map.iter().map(|m| m.iter().map(|i| i.and_then(num)).collect()).collect(),
        intersections: crossings.into_iter().filter_map(|(a, b, i)| Some((a, b, num(i)?))).collect(),
        count: next,
        own_program: false,
    };
    Some(Exported { glyph, outline, contour_ends, map })
}

/// The on-curve node positions of `glyph`'s layer for `master` when the export has TrueType
/// instructions for it ([`glyphcraft_hinting::tt::tt_source`]): the points a variable build keeps
/// even where they could be implied.
pub(crate) fn kept_nodes(font: &Font, glyph: &str, master: &str) -> Vec<Point> {
    let Some(g) = font.glyph(glyph) else { return Vec::new() };
    let Some(layer) = g.layer(master) else { return Vec::new() };
    let (main, hint_master) = (glyphcraft_hinting::settings::main_master(font), glyphcraft_hinting::settings::hint_master(font, master));
    let source = glyphcraft_hinting::tt::tt_source(g, &hint_master, &main, layer).layer();
    if source.and_then(|l| glyphcraft_hinting::tt_instructions(l).ok()).is_none_or(|t| t.is_empty()) {
        return Vec::new();
    }
    source_nodes(layer).into_iter().flatten().filter(|n| n.1).map(|n| n.0).collect()
}

/// Where the nodes of a closed quadratic path are among the points of its contour, in the order the
/// layer's imported program numbers them.
pub(crate) struct NodeOrder {
    /// Per node, its place in [`path_points`] of [`glyphcraft_model::Path::to_contour`].
    places: Vec<usize>,
    /// How many points that list has, the implied ones between off-curve nodes included.
    count: usize,
}

/// The [`NodeOrder`] of each path of `layer`; `None` when it holds anything but closed quadratic
/// paths with an on-curve node and no stray handles.
pub(crate) fn node_orders(layer: &Layer) -> Option<Vec<NodeOrder>> {
    let turned = numbers_turned(layer);
    let order = |s: &Shape| {
        let Shape::Path(p) = s else { return None };
        let mut order = node_order(p)?;
        // As `Path::turn` orders the nodes of a path that has an on-curve one.
        if turned && let Some(rest) = order.places.get_mut(1..) {
            rest.reverse();
        }
        Some(order)
    };
    layer.shapes.iter().map(order).collect()
}

fn node_order(path: &glyphcraft_model::Path) -> Option<NodeOrder> {
    let nodes = &path.nodes;
    let first = nodes.iter().position(|n| n.on_curve()).filter(|_| path.closed)?;
    let mut places = vec![0usize; nodes.len()];
    let mut at = 1usize;
    let mut pending: Vec<usize> = Vec::new();
    for step in 1..=nodes.len() {
        let i = (first + step) % nodes.len();
        match nodes.get(i)?.kind {
            NodeKind::OffCurve => {
                pending.push(i);
                continue;
            }
            NodeKind::Line if pending.is_empty() => {}
            NodeKind::QCurve if !pending.is_empty() => {
                for (k, j) in pending.drain(..).enumerate() {
                    // An implied point stands between two off-curve nodes.
                    at += usize::from(k > 0);
                    *places.get_mut(j)? = at;
                    at += 1;
                }
            }
            _ => return None,
        }
        // The last step comes back to the start, whose point is the first.
        if i != first {
            *places.get_mut(i)? = at;
            at += 1;
        }
    }
    Some(NodeOrder { places, count: at })
}

/// The glyph of `contours`, which the paths of `orders` were drawn as, with the paths' nodes as
/// its points, in the order of `orders`; `None` when the contours are not theirs.
pub(crate) fn in_node_order(contours: &[BezPath], orders: &[NodeOrder]) -> Option<SimpleGlyph> {
    if contours.len() != orders.len() {
        return None;
    }
    let mut out = Vec::with_capacity(contours.len());
    for (contour, order) in contours.iter().zip(orders) {
        let list = path_points(contour)?;
        let [points] = list.as_slice() else { return None };
        if points.len() != order.count {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        let point = |&(p, on): &(Point, bool)| CurvePoint::new(round(p.x) as i16, round(p.y) as i16, on);
        out.push(Contour::from(order.places.iter().map(|&k| points.get(k).map(point)).collect::<Option<Vec<_>>>()?));
    }
    let mut glyph = SimpleGlyph { contours: out, ..SimpleGlyph::default() };
    glyph.recompute_bounding_box();
    Some(glyph)
}

/// Places whose on-curve points are written even where they could be implied.
pub(crate) struct Keep(HashMap<(i64, i64), Vec<Point>>);

impl Keep {
    pub(crate) fn new(places: &[Point]) -> Self {
        let mut grid: HashMap<(i64, i64), Vec<Point>> = HashMap::new();
        for p in places {
            grid.entry(cell(*p)).or_default().push(*p);
        }
        Self(grid)
    }

    /// Whether `p` lies at one of the places (within [`SAME_PLACE`]).
    pub(crate) fn holds(&self, p: Point) -> bool {
        let (cx, cy) = cell(p);
        (-1..=1i64)
            .flat_map(|dx| (-1..=1i64).map(move |dy| (cx.saturating_add(dx), cy.saturating_add(dy))))
            .filter_map(|k| self.0.get(&k))
            .flatten()
            .any(|q| q.distance(p) <= SAME_PLACE)
    }
}

/// `write-fonts`' interpolation-compatible glyphs of `paths` (one per source, the origin first),
/// keeping the on-curve points of the origin that lie at a place in `keep`; `None` when the
/// paths do not have the same points.
pub(crate) fn interpolatable_glyphs(paths: &[BezPath], keep: &[Point]) -> Option<Vec<SimpleGlyph>> {
    let lists: Vec<Vec<Vec<(Point, bool)>>> = paths.iter().map(path_points).collect::<Option<_>>()?;
    let first = lists.first()?;
    let same = lists
        .iter()
        .all(|l| l.len() == first.len() && l.iter().zip(first).all(|(a, b)| a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.1 == q.1)));
    if !same {
        return None;
    }
    let keep = Keep::new(keep);
    let mut out = Vec::with_capacity(lists.len());
    for (path, list) in paths.iter().zip(&lists) {
        let mut contours = Vec::with_capacity(list.len());
        for (ci, c) in list.iter().enumerate() {
            let origin = first.get(ci)?;
            let mut points = Vec::with_capacity(c.len());
            for (i, &(p, on)) in c.iter().enumerate() {
                let drop = lists.iter().all(|l| l.get(ci).is_some_and(|c| implied(c, i))) && !origin.get(i).is_some_and(|q| keep.holds(q.0));
                if !drop {
                    #[allow(clippy::cast_possible_truncation)]
                    points.push(CurvePoint::new(round(p.x) as i16, round(p.y) as i16, on));
                }
            }
            contours.push(Contour::from(points));
        }
        out.push(SimpleGlyph { bbox: path.control_box().into(), contours, instructions: Vec::new(), overlaps: false });
    }
    Some(out)
}

/// Spends `n` from the glyph's lookup budget; `false` once it is used up.
fn spend(work: &mut usize, n: usize) -> bool {
    *work = work.saturating_add(n);
    *work <= MAX_NEAREST_WORK
}

/// The on-curve point within [`SAME_PLACE`] of `at` nearest to it, in `contour` when given;
/// the first of equally near points in grid order.
fn nearest_on(grid: &HashMap<(i64, i64), Vec<usize>>, pts: &[Pt], at: Point, contour: Option<usize>, work: &mut usize) -> Option<usize> {
    let (cx, cy) = cell(at);
    let mut best: Option<(usize, f64)> = None;
    for dx in -1..=1i64 {
        for dy in -1..=1i64 {
            let Some(list) = grid.get(&(cx.saturating_add(dx), cy.saturating_add(dy))) else { continue };
            if !spend(work, list.len()) {
                return None;
            }
            for &i in list {
                let Some(q) = pts.get(i) else { continue };
                let d = q.p.distance(at);
                if d <= SAME_PLACE && contour.is_none_or(|c| q.contour == c) && best.is_none_or(|(_, b)| d < b) {
                    best = Some((i, d));
                }
            }
        }
    }
    best.map(|(i, _)| i)
}

/// The point of `created` nearest `at`.
fn nearest_created(created: &[usize], pts: &[Pt], at: Point, work: &mut usize) -> Option<usize> {
    if !spend(work, created.len()) {
        return None;
    }
    created.iter().copied().min_by(|&a, &b| {
        let d = |i: usize| pts.get(i).map_or(f64::INFINITY, |p| p.p.distance(at));
        d(a).total_cmp(&d(b))
    })
}

/// For each node of a closed path, the on-curve nodes before and after it, going round.
fn on_curve_neighbours(path: &[(Point, bool)]) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    let n = path.len();
    let mut prev = vec![None; n];
    let mut next = vec![None; n];
    let mut last = path.iter().rposition(|q| q.1);
    for (i, q) in path.iter().enumerate() {
        if let Some(slot) = prev.get_mut(i) {
            *slot = last;
        }
        if q.1 {
            last = Some(i);
        }
    }
    let mut first = path.iter().position(|q| q.1);
    for (i, q) in path.iter().enumerate().rev() {
        if let Some(slot) = next.get_mut(i) {
            *slot = first;
        }
        if q.1 {
            first = Some(i);
        }
    }
    (prev, next)
}

/// The off-curve point nearest `at` between points `a` and `b` of one contour, on the shorter
/// way round.
fn off_curve_between(pts: &[Pt], starts: &[usize], a: usize, b: usize, at: Point, work: &mut usize) -> Option<usize> {
    let (pa, pb) = (pts.get(a)?, pts.get(b)?);
    if pa.contour != pb.contour {
        return None;
    }
    let start = *starts.get(pa.contour)?;
    let end = starts.get(pa.contour + 1).copied().unwrap_or(pts.len());
    let len = end.checked_sub(start).filter(|&l| l > 0)?;
    let (la, lb) = (a.checked_sub(start)?, b.checked_sub(start)?);
    let forward = (lb + len - la) % len;
    let backward = (la + len - lb) % len;
    let steps = forward.min(backward);
    if !spend(work, steps) {
        return None;
    }
    let index = |k: usize| if forward <= backward { start + (la + k) % len } else { start + (la + len - k) % len };
    (1..steps).map(index).filter(|&i| pts.get(i).is_some_and(|p| !p.on)).min_by(|&x, &y| {
        let d = |i: usize| pts.get(i).map_or(f64::INFINITY, |p| p.p.distance(at));
        d(x).total_cmp(&d(y))
    })
}

/// Where the chords of the segments ending at nodes `a` and `b` cross; the middle of the two end
/// nodes when the chords are parallel (as the editor's Remove Overlap places it).
fn chord_crossing(nodes: &[Vec<(Point, bool)>], a: NodeRef, b: NodeRef) -> Option<Point> {
    let chord = |r: NodeRef| -> Option<(Point, Point)> {
        let path = nodes.get(r.path)?;
        let end = path.get(r.node)?.0;
        let len = path.len();
        let start = (1..len).map(|k| (r.node + len - k) % len).filter_map(|i| path.get(i)).find(|n| n.1)?.0;
        Some((start, end))
    };
    let (p1, p2) = chord(a)?;
    let (p3, p4) = chord(b)?;
    let d = (p1.x - p2.x) * (p3.y - p4.y) - (p1.y - p2.y) * (p3.x - p4.x);
    if d.abs() < 1e-9 {
        return Some(p2.midpoint(p4));
    }
    let t = ((p1.x - p3.x) * (p3.y - p4.y) - (p1.y - p3.y) * (p3.x - p4.x)) / d;
    let p = p1.lerp(p2, t);
    (p.x.is_finite() && p.y.is_finite()).then_some(p)
}

/// The exported point numbers of `glyph`'s nodes in the static TrueType font `options` make of
/// `font` at `target`: decomposition, overlap removal and curve conversion as the export runs
/// them on that glyph and the glyphs it uses, or the nodes themselves when it writes the glyph with
/// its own program. Export parameters that rename or decompose glyphs are not applied. `None` for a
/// glyph that exports as a composite or without an outline.
pub fn point_indexes(font: &Font, target: &Target, glyph: &str, options: &Options) -> Result<Option<GlyphPointMap>, CompileError> {
    indexes(font, target, glyph, options, true)
}

/// [`point_indexes`] of a font that leaves out glyphs' own programs, as an autohinted one does: the
/// points the autohinter and its control instructions count.
pub fn outline_point_indexes(font: &Font, target: &Target, glyph: &str, options: &Options) -> Result<Option<GlyphPointMap>, CompileError> {
    indexes(font, target, glyph, options, false)
}

/// The point numbers a program set now as the own program of `glyph` counts in `master`'s layer
/// (`hint.tt.setAssembly`), whether the glyph has one or not. `None` for a glyph without paths, whose
/// program counts the points of its components; an error for one whose program no export could
/// write.
pub fn program_point_indexes(font: &Font, master: &str, glyph: &str) -> Result<Option<GlyphPointMap>, CompileError> {
    let error = |message: String| CompileError::Glyph { glyph: glyph.to_string(), message };
    let layer = font.glyph(glyph).and_then(|g| g.layer(master)).ok_or_else(|| error(format!("it has no layer for master `{master}`")))?;
    if !layer.shapes.iter().any(|s| matches!(s, Shape::Path(_))) {
        return Ok(None);
    }
    if crate::tt_hints::layer_points(layer).is_none() {
        return Err(error("its outline is not made of closed quadratic paths alone, so it cannot be exported with a program of its own".to_string()));
    }
    program_map(glyph, layer, new_program_numbers_turned(font, layer)).map(Some)
}

/// The point map of a glyph exported with its own program: the nodes of the paths of `layer`, each
/// path `turned` round or as it is.
fn program_map(glyph: &str, layer: &Layer, turned: bool) -> Result<GlyphPointMap, CompileError> {
    let number = |n: usize| {
        u16::try_from(n).map_err(|_| CompileError::Glyph {
            glyph: glyph.to_string(),
            message: format!("the outline has more points than the {MAX_TT_POINTS} a TrueType glyph holds"),
        })
    };
    let mut paths = Vec::new();
    let mut next = 0usize;
    for shape in &layer.shapes {
        let Shape::Path(p) = shape else { continue };
        let order = if turned { p.turned_order() } else { (0..p.nodes.len()).collect() };
        let mut row = vec![None; p.nodes.len()];
        for node in order {
            if let Some(slot) = row.get_mut(node) {
                *slot = Some(number(next)?);
            }
            next += 1;
        }
        paths.push(row);
    }
    Ok(GlyphPointMap { paths, intersections: Vec::new(), count: number(next)?, own_program: true })
}

fn indexes(font: &Font, target: &Target, glyph: &str, options: &Options, own_programs: bool) -> Result<Option<GlyphPointMap>, CompileError> {
    let mut warnings = Vec::new();
    let filtered = crate::source_filters::apply(font, &mut warnings)?;
    let font: &Font = &filtered;
    let (source, prepared) = crate::sources_with(font, target, options, Some(glyph), &mut warnings)?;
    let resolved = crate::drawing::resolve(&prepared, target)?;
    // The glyph and every glyph it uses, so decomposition finds them.
    let mut wanted: Vec<&ResolvedGlyph> = Vec::new();
    let mut frontier = vec![(glyph.to_string(), 0usize)];
    while let Some((name, depth)) = frontier.pop() {
        if depth > MAX_COMPONENT_DEPTH || wanted.iter().any(|g| g.name == name) {
            continue;
        }
        let Some(g) = resolved.glyphs.iter().find(|g| g.name == name) else { continue };
        frontier.extend(g.components.iter().map(|c| (c.base.clone(), depth + 1)));
        wanted.push(g);
    }
    if wanted.first().is_none_or(|g| g.name != glyph) {
        return Err(CompileError::Glyph { glyph: glyph.to_string(), message: "the glyph is not in the font".to_string() });
    }
    let mut subset: Vec<ResolvedGlyph> = wanted.into_iter().cloned().collect();
    crate::components_opt::erase_corners(Some(&*source), &resolved.master, &mut subset, &options.components)?;
    let filters = |pre: bool| OutlineFilters::of(Some(&*source), &resolved.master, pre);
    filters(true).run_on_glyphs(&mut subset, None, &mut warnings);
    let settings = outline::Settings {
        flavour: Flavour::TrueType,
        tolerance: options.conversion_tolerance(&resolved),
        keep_direction: options.keeps_direction(Some(&*source)),
        curves: options.curves,
        drop_implied: options.drop_implied_on_curves,
        max_expanded: MAX_EXPANDED_ELEMENTS,
        remove_overlap: options.remove_overlap,
        overlapping: crate::overlapping::OverlappingComponents::of(&resolved, Flavour::TrueType, options),
        overlap_time_limit: options.overlap_time_limit,
        single_precision: false,
    };
    let held = crate::overlapping::held(&source, &resolved, &subset, options);
    let outlines = outline::prepare_filtered(&subset, &settings, &filters(false), &held, &mut warnings)?;
    let Some(prepared) = outlines.first() else { return Ok(None) };
    let hint_settings = crate::tt_hints::settings_for(&source, &resolved, &mut warnings);
    let Some(g) = source.glyph(glyph) else { return Ok(None) };
    let built = hint_settings.as_ref().map_or(resolved.master.as_str(), |s| s.master.as_str());
    let Some(layer) = g.layer(built) else { return Ok(None) };
    if own_programs && hint_settings.as_ref().is_some_and(|s| crate::tt_hints::exports_own_program(&source, s, options, glyph, prepared)) {
        return program_map(glyph, layer, numbers_turned(layer)).map(Some);
    }
    let instructions = hint_settings
        .as_ref()
        .and_then(|s| glyphcraft_hinting::tt::tt_source(g, &s.tt_master, &s.main_master, layer).layer())
        .and_then(|l| glyphcraft_hinting::tt_instructions(&glyphcraft_hinting::listed_like(l, layer)).ok())
        .map(|v| v.into_iter().map(|(_, t)| t).collect::<Vec<_>>())
        .unwrap_or_default();
    Ok(exported(layer, &instructions, prepared, options.remove_overlap).map(|e| e.map))
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Node, NodeKind, Path};

    use super::*;

    fn layer_of(paths: Vec<Vec<(f64, f64, NodeKind)>>) -> Layer {
        let mut l = Layer::new("m01", 600.0);
        for p in paths {
            let nodes = p.into_iter().map(|(x, y, kind)| Node::new(x, y, kind)).collect();
            l.shapes.push(Shape::Path(Path::new(true, nodes)));
        }
        l
    }

    fn prepared(layer: &Layer, remove_overlap: bool) -> Prepared {
        let mut g = ResolvedGlyph::new("a", 600.0);
        g.contours = layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { p.to_contour().ok() } else { None }).collect();
        let s = outline::Settings {
            flavour: Flavour::TrueType,
            tolerance: 1.0,
            keep_direction: false,
            curves: outline::CurveMode::Cu2Qu,
            drop_implied: true,
            max_expanded: MAX_EXPANDED_ELEMENTS,
            remove_overlap,
            overlapping: crate::overlapping::OverlappingComponents::Leave,
            overlap_time_limit: std::time::Duration::from_secs(5),
            single_precision: false,
        };
        outline::prepare(&[g], &s, &mut Vec::new()).unwrap().remove(0)
    }

    fn at(e: &Exported, i: u16) -> (f64, f64, bool) {
        let p = e.outline[usize::from(i)];
        (p.x, p.y, p.on_curve)
    }

    #[test]
    fn cubic_nodes_find_their_quadratic_points_and_uninstructed_points_match_write_fonts() {
        use NodeKind::{Curve, OffCurve as Off};
        // An o: four smooth cubic segments, whose on-curve points cu2qu would let be implied.
        let layer = layer_of(vec![vec![
            (300.0, 0.0, Curve),
            (466.0, 0.0, Off),
            (600.0, 134.0, Off),
            (600.0, 300.0, Curve),
            (600.0, 466.0, Off),
            (466.0, 600.0, Off),
            (300.0, 600.0, Curve),
            (134.0, 600.0, Off),
            (0.0, 466.0, Off),
            (0.0, 300.0, Curve),
            (0.0, 134.0, Off),
            (134.0, 0.0, Off),
        ]]);
        let prep = prepared(&layer, false);
        let e = exported(&layer, &[], &prep, false).unwrap();
        for (ni, node) in
            layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None }).flat_map(|p| p.nodes.iter()).enumerate()
        {
            let i = e.map.point(NodeRef::new(0, ni)).unwrap_or_else(|| panic!("node {ni} has no point"));
            let (x, y, on) = at(&e, i);
            assert_eq!(on, node.on_curve(), "node {ni}");
            if on {
                assert_eq!((x, y), (node.x, node.y), "on-curve node {ni} keeps its place");
            } else {
                assert!((x - node.x).abs() < 120.0 && (y - node.y).abs() < 120.0, "off-curve node {ni} maps near itself: {x},{y}");
            }
        }
        // Every on-curve node is kept, though write-fonts would imply some.
        let Prepared::Simple(path) = &prep else { panic!() };
        let plain = SimpleGlyph::from_bezpath(path).unwrap();
        assert!(e.map.count as usize >= plain.contours.iter().map(|c| c.len()).sum::<usize>());
        // A glyph whose nodes need nothing kept writes what write-fonts writes.
        let none = exported(&Layer::new("m01", 600.0), &[], &prep, false).unwrap();
        assert_eq!(none.glyph.contours, plain.contours);
    }

    #[test]
    fn overlap_removal_moves_removed_nodes_to_created_points() {
        use NodeKind::Line;
        // Two overlapping squares; node (1, 3) of the second lies inside the first.
        let layer = layer_of(vec![
            vec![(0.0, 0.0, Line), (200.0, 0.0, Line), (200.0, 200.0, Line), (0.0, 200.0, Line)],
            vec![(100.0, 100.0, Line), (300.0, 100.0, Line), (300.0, 300.0, Line), (100.0, 300.0, Line)],
        ]);
        let prep = prepared(&layer, true);
        let crossing = TtInstruction {
            kind: glyphcraft_hinting::TtKind::Snap { zone: glyphcraft_hinting::ZoneRef::NoZone },
            direction: glyphcraft_hinting::Direction::Vertical,
            rounding: glyphcraft_hinting::Rounding::Round,
            target: TtPoint::Intersection { a: NodeRef::new(0, 2), b: NodeRef::new(1, 1) },
            origin: None,
            other: None,
            source: None,
        };
        let e = exported(&layer, std::slice::from_ref(&crossing), &prep, true).unwrap();
        assert_eq!(e.map.count, 8, "the union has eight corners");
        let inside = e.map.point(NodeRef::new(1, 0)).unwrap();
        let (x, y, _) = at(&e, inside);
        assert!((x, y) == (200.0, 100.0) || (x, y) == (100.0, 200.0), "the removed corner moves to a crossing: {x},{y}");
        let kept = e.map.point(NodeRef::new(1, 2)).unwrap();
        assert_eq!(at(&e, kept), (300.0, 300.0, true));
        let cross = e.map.intersection(NodeRef::new(0, 2), NodeRef::new(1, 1)).unwrap();
        assert_eq!(at(&e, cross), (200.0, 100.0, true));
    }

    #[test]
    fn an_off_curve_node_whose_segment_end_was_removed_has_no_point() {
        use NodeKind::{Curve, Line, OffCurve as Off};
        // The second shape's node 0 lies inside the square; the curve into it, with handles 4
        // and 5, is cut where it enters the square, and node 0 moves to that crossing.
        let layer = layer_of(vec![
            vec![(0.0, 0.0, Line), (200.0, 0.0, Line), (200.0, 200.0, Line), (0.0, 200.0, Line)],
            vec![(190.0, 100.0, Curve), (190.0, -100.0, Line), (300.0, -100.0, Line), (300.0, 250.0, Line), (250.0, 250.0, Off), (200.0, 120.0, Off)],
        ]);
        let prep = prepared(&layer, true);
        let e = exported(&layer, &[], &prep, true).unwrap();
        let moved = e.map.point(NodeRef::new(1, 0)).unwrap();
        let (x, _, on) = at(&e, moved);
        assert!(on && (x - 200.0).abs() < 1.0, "the removed node moves to the crossing on the square's edge: {:?}", at(&e, moved));
        assert_eq!(at(&e, e.map.point(NodeRef::new(1, 3)).unwrap()), (300.0, 250.0, true));
        assert_eq!(e.map.point(NodeRef::new(1, 4)), None);
        assert_eq!(e.map.point(NodeRef::new(1, 5)), None);
    }

    #[test]
    fn hostile_sources_map_within_the_work_budget() {
        use NodeKind::{Line, OffCurve as Off};
        let started = std::time::Instant::now();
        // One on-curve node and 65,000 handles: each handle used to search the whole path.
        let square = layer_of(vec![vec![(0.0, 0.0, Line), (200.0, 0.0, Line), (200.0, 200.0, Line), (0.0, 200.0, Line)]]);
        let prep = prepared(&square, false);
        let mut handles = vec![(0.0, 0.0, Line)];
        handles.extend((0..65_000).map(|i| (f64::from(i % 200), 100.0, Off)));
        let e = exported(&layer_of(vec![handles]), &[], &prep, false).unwrap();
        assert_eq!(at(&e, e.map.point(NodeRef::new(0, 0)).unwrap()), (0.0, 0.0, true));
        assert_eq!(e.map.point(NodeRef::new(0, 1)), None);
        // 20,000 on-curve points in one place, and as many nodes there: each node used to sort
        // every point of its place.
        let points = vec![CurvePoint::new(0, 0, true); 20_000];
        let glyph = SimpleGlyph { bbox: Default::default(), contours: vec![Contour::from(points)], instructions: Vec::new(), overlaps: false };
        let crowd = layer_of(vec![vec![(0.0, 0.0, Line); 20_000]]);
        let e = exported(&crowd, &[], &Prepared::Points(glyph), false).unwrap();
        assert!(e.map.point(NodeRef::new(0, 0)).is_some());
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "took {:?}", started.elapsed());
    }
}
