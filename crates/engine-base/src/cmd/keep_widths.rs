//! What becomes of the widths along a stroke ([`glyphcraft_model::width_points`]) when a command rewrites its path.
//!
//! - A segment that is as it was, in either direction, keeps its width points.
//! - A segment that was cut, trimmed or fitted anew gets the points it still passes: those that lie within the stroke there.
//! - A node new on a segment whose widths vary gets the widths the stroke had there, so the look stays. One without widths of
//!   its own that the edit moved is not new and goes on following the stroke's width.
//! - Points on a segment that is gone go with it.
//! - A path gets nothing of a path it was not made from, and where several were made from one, each point goes to one of them.
//! - Layers with as many points on a segment as each other still have that after an edit of them all ([`Level`]).

#[cfg(test)]
#[path = "keep_widths_tests.rs"]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use glyphcraft_geom::{Point, Rect, Segment};
use glyphcraft_model::signature::{Sig, signature};
use glyphcraft_model::width_points::{self, MAX_WIDTH_POINTS, MIN_GAP, Run, WidthPoint};
use glyphcraft_model::{Glyph, Layer, LayerSide, Path, Shape, node_width};

/// How far, in units, an edit that rounds a node to the grid moves it at most: off its place, or off the segment it was put on.
const ON_LINE: f64 = 1.0;
/// Least cosine of the angle between a segment and the one its points go to.
const SAME_WAY: f64 = 0.7;
/// Most work for one edit, in compared pairs of a point and a segment, and how many of these a search on one segment
/// counts for. What comes after is dropped.
const MAX_WORK: usize = 50_000_000;
const SEARCH: usize = 100;

type Place = (u64, u64);

fn place(p: Point) -> Place {
    // `+ 0.0` turns a negative zero into zero.
    ((p.x + 0.0).to_bits(), (p.y + 0.0).to_bits())
}

/// The places of the nodes of a segment, in its direction.
fn polygon(path: &Path, segment: &Segment) -> Vec<Place> {
    let nodes = std::iter::once(&segment.start).chain(&segment.handles).chain([&segment.end]);
    nodes.filter_map(|&i| path.nodes.get(i)).map(|n| place(n.point())).collect()
}

/// A segment whose widths vary, as it was.
struct Old {
    polygon: Vec<Place>,
    segment: Segment,
    bounds: Rect,
    run: Run,
    /// The nodes it lies between, and whether each has widths of its own.
    ends: [(Point, bool); 2],
}

/// The paths a path was made from, by their places among those that were read; `None` for all of them.
pub type MadeFrom = Option<BTreeSet<usize>>;

fn is_from(from: &MadeFrom, source: usize) -> bool {
    from.as_ref().is_none_or(|from| from.contains(&source))
}

/// The widths of the strokes of paths before an edit; empty when none varies.
#[derive(Default)]
pub struct Widths {
    /// By path.
    varying: Vec<Vec<Old>>,
    /// The width points of every segment, by its nodes' places, for both directions, each with its path.
    segments: HashMap<Vec<Place>, Vec<(usize, Vec<WidthPoint>)>>,
    /// The places of the on-curve nodes, with the paths that have one there.
    nodes: HashMap<Place, BTreeSet<usize>>,
}

/// What is known of a path that an edit made.
#[derive(Default)]
struct Draft {
    /// The width points by the node that ends their segment.
    points: BTreeMap<usize, Vec<WidthPoint>>,
    /// The segments that are not as they were.
    changed: Vec<(Segment, Rect)>,
}

impl Widths {
    pub fn of<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Self {
        let paths: Vec<&Path> = paths.into_iter().collect();
        let mut out = Self::default();
        if !paths.iter().any(|p| node_width::has_any(p)) {
            return out;
        }
        for (source, path) in paths.into_iter().enumerate() {
            let path = &*path.settled();
            for node in path.nodes.iter().filter(|n| n.on_curve()) {
                out.nodes.entry(place(node.point())).or_default().insert(source);
            }
            let stroked = node_width::path_stroke(path).is_some();
            let end = |i: usize| path.nodes.get(i).map(|n| (n.point(), stroked && node_width::get(n).is_some()));
            let mut runs: HashMap<usize, Run> = width_points::runs(path).into_iter().map(|run| (run.end, run)).collect();
            let mut varying = Vec::new();
            for segment in path.segments() {
                let Some(run) = runs.remove(&segment.end) else { continue };
                let polygon = polygon(path, &segment);
                let back: Vec<Place> = polygon.iter().rev().copied().collect();
                out.segments.entry(polygon.clone()).or_default().push((source, run.points.clone()));
                out.segments.entry(back).or_default().push((source, width_points::turned(&run.points)));
                let (Some(bounds), Some(start), Some(end)) = (segment.bounds(), end(run.start), end(run.end)) else { continue };
                if start.1 || end.1 || !run.points.is_empty() {
                    varying.push(Old { polygon, segment, bounds, run, ends: [start, end] });
                }
            }
            out.varying.push(varying);
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.varying.iter().all(Vec::is_empty)
    }

    /// Looks after the widths of `made`, all the paths that a command made from the settled forms of the paths these were read
    /// from, each with those it was made from. `step` is the grid's.
    pub fn put(&self, made: &mut [(MadeFrom, &mut Path)], step: f64) {
        if self.is_empty() {
            return;
        }
        let near = step.max(ON_LINE);
        let mut work = MAX_WORK;
        // The segments that are as they were, with the path they are of; `None` for each path that has one.
        let mut kept: HashSet<(Option<usize>, Vec<Place>)> = HashSet::new();
        let mut drafts: Vec<Draft> = made.iter().map(|(from, path)| self.draft(from, path, &mut kept)).collect();
        for (source, olds) in self.varying.iter().enumerate().filter(|(_, olds)| !olds.is_empty()) {
            let heirs: Vec<usize> = made.iter().enumerate().filter(|(_, (from, _))| is_from(from, source)).map(|(i, _)| i).collect();
            for old in olds {
                if kept.contains(&(None, old.polygon.clone())) || kept.contains(&(Some(source), old.polygon.clone())) {
                    continue;
                }
                for point in &old.run.points {
                    let Some((at, left)) = width_points::place(&old.segment, point.at) else { continue };
                    let [l, r] = point.sides;
                    let changed = heirs.iter().filter_map(|&i| Some((i, drafts.get(i)?)));
                    let changed = changed.flat_map(|(i, draft)| draft.changed.iter().map(move |(segment, bounds)| ((i, segment), segment, bounds)));
                    let Some(((i, segment), t)) = nearest(changed, at, near.max(l + r), &mut work) else { continue };
                    let along = width_points::place(segment, t).is_some_and(|(_, there)| there.dot(left).abs() >= SAME_WAY);
                    let end = segment.end;
                    if along
                        && (MIN_GAP..=1.0 - MIN_GAP).contains(&t)
                        && let Some(draft) = drafts.get_mut(i)
                    {
                        draft.points.entry(end).or_default().push(WidthPoint { at: (t * 1e6).round() / 1e6, ..*point });
                    }
                }
            }
        }
        for ((from, path), draft) in made.iter_mut().zip(drafts) {
            self.finish(from, path, draft, near, &mut work);
        }
    }

    /// Reads `path`: its segments that are as they were get their points and are `kept`.
    fn draft(&self, from: &MadeFrom, path: &Path, kept: &mut HashSet<(Option<usize>, Vec<Place>)>) -> Draft {
        let mut out = Draft::default();
        if path.info.attrs.stroke_width.is_none() {
            return out;
        }
        for segment in path.segments() {
            let polygon = polygon(path, &segment);
            let lists = || self.segments.get(&polygon).into_iter().flatten().filter(|(source, _)| is_from(from, *source));
            let Some((_, first)) = lists().next() else {
                out.changed.extend(segment.bounds().map(|bounds| (segment, bounds)));
                continue;
            };
            let now = path.nodes.get(segment.end).map(width_points::get).unwrap_or_default();
            // Two segments that lay on each other can differ in their points.
            let same = if lists().any(|(_, list)| *list == now) { now } else { first.clone() };
            out.points.insert(segment.end, same);
            let sources: Vec<Option<usize>> = from.as_ref().map_or_else(|| vec![None], |from| from.iter().copied().map(Some).collect());
            for source in sources {
                kept.insert((source, polygon.iter().rev().copied().collect()));
                kept.insert((source, polygon.clone()));
            }
        }
        out
    }

    /// Stores the points of `draft` in `path`, and the widths of the nodes that are new on it.
    fn finish(&self, from: &MadeFrom, path: &mut Path, mut draft: Draft, near: f64, work: &mut usize) {
        let stroked = path.info.attrs.stroke_width.is_some();
        let there: HashSet<Place> = path.nodes.iter().filter(|n| n.on_curve()).map(|n| place(n.point())).collect();
        let mut wanted = Vec::new();
        for (i, node) in path.nodes.iter_mut().enumerate() {
            let mut list = draft.points.remove(&i).unwrap_or_default();
            list.sort_by(|a, b| a.at.total_cmp(&b.at));
            list.dedup_by(|next, kept| next.at - kept.at < MIN_GAP);
            list.truncate(MAX_WIDTH_POINTS);
            if list != width_points::get(node) || (list.is_empty() && width_points::stated(node)) {
                // In order, apart and with widths that were stored before: always taken.
                let _ = width_points::set(node, &list);
            }
            let known = |sources: &BTreeSet<usize>| from.as_ref().is_none_or(|from| from.iter().any(|source| sources.contains(source)));
            if !stroked || !node.on_curve() || node_width::get(node).is_some() || self.nodes.get(&place(node.point())).is_some_and(known) {
                continue;
            }
            let olds = self.varying.iter().enumerate().filter(|(source, _)| is_from(from, *source)).flat_map(|(_, olds)| olds);
            let Some((old, t)) = nearest(olds.map(|old| (old, &old.segment, &old.bounds)), node.point(), near, work) else { continue };
            // A node that is gone from its place, next to this one, is this one.
            let moved = |(at, own): &(Point, bool)| !own && at.distance(node.point()) <= near && !there.contains(&place(*at));
            if old.ends.iter().any(moved) {
                continue;
            }
            let sides = old.run.sides_at(t).map(|v| (v * 1000.0).round() / 1000.0);
            wanted.push((i, sides));
        }
        if wanted.is_empty() {
            return;
        }
        // The stroke passes through a node without widths of its own: it gets some only where that would not draw what was there.
        let drawn: HashMap<usize, [f64; 2]> = width_points::runs(path).into_iter().map(|run| (run.end, run.ends[1])).collect();
        for (i, sides) in wanted {
            let kept = drawn.get(&i).is_some_and(|d| (d[0] - sides[0]).abs() < 0.5 && (d[1] - sides[1]).abs() < 0.5);
            if let Some(node) = path.nodes.get_mut(i).filter(|_| !kept) {
                // Between widths that were stored before: always taken.
                let _ = node_width::set(node, Some(sides));
            }
        }
    }
}

/// The curve of `list` nearest to `p`, at most `reach` away, by its key, and the parameter there.
fn nearest<'a, K>(list: impl Iterator<Item = (K, &'a Segment, &'a Rect)>, p: Point, reach: f64, work: &mut usize) -> Option<(K, f64)> {
    let mut best: Option<(K, f64, f64)> = None;
    for (key, segment, bounds) in list {
        *work = work.checked_sub(1)?;
        if !bounds.inflate(reach, reach).contains(p) {
            continue;
        }
        *work = work.saturating_sub(SEARCH);
        let Some(found) = segment.nearest(p).filter(|n| n.distance <= reach) else { continue };
        if best.as_ref().is_none_or(|(_, _, distance)| found.distance < *distance) {
            best = Some((key, found.t, found.distance));
        }
    }
    best.map(|(key, t, _)| (key, t))
}

/// Keeps the numbers of width points alike on layers of a glyph that one edit changes. Each layer gives its points to the
/// segments the edit made by where they stand on it, so one can have two on a segment on which another has one of its two.
#[derive(Clone, Copy, Debug, Default)]
pub struct Level(bool);

impl Level {
    /// Before the edit of the side `side` of the layers of `glyph` that `which` accepts. Where these have different numbers
    /// already, they are left as they are.
    pub fn before(glyph: &Glyph, side: LayerSide, which: impl Fn(&Layer) -> bool) -> Self {
        Self(alike(glyph, side, which).iter().all(|group| by_path(group).all(|(_, paths)| width_points::matched(&paths).is_ok())))
    }

    /// After the edit: the paths that get more points, which change no drawing, by layer and shape index.
    pub fn found(self, glyph: &Glyph, side: LayerSide, which: impl Fn(&Layer) -> bool) -> Vec<(usize, usize, Path)> {
        if !self.0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for group in alike(glyph, side, which) {
            for (shape, paths) in by_path(&group) {
                let Some(made) = width_points::evened(&paths) else { continue };
                let new = group.iter().zip(&paths).zip(made).filter(|((_, was), new)| ***was != *new);
                out.extend(new.map(|(((layer, _), _), new)| (*layer, shape, new)));
            }
        }
        out
    }

    /// Puts what [`Level::found`] gives in place.
    pub fn after(self, glyph: &mut Glyph, side: LayerSide, which: impl Fn(&Layer) -> bool) {
        for (layer, shape, new) in self.found(glyph, side, which) {
            if let Some(layer) = glyph.layers.get_mut(layer)
                && let Some(path) = layer.parts_mut(side).path_mut(shape)
            {
                *path = new;
            }
        }
    }
}

/// Layers with their places in the glyph, and the shapes of their edited side.
type Group<'g> = Vec<(usize, &'g [Shape])>;

/// The sources of `glyph` among the layers `which` accepts, those together that have the same shapes and node types; none when no
/// node in them has width points.
fn alike(glyph: &Glyph, side: LayerSide, which: impl Fn(&Layer) -> bool) -> Vec<Group<'_>> {
    let layers = || glyph.layers.iter().enumerate().filter(|(_, l)| l.is_source_layer() && which(l)).map(|(i, l)| (i, l.parts(side)));
    let stated = |shape: &Shape| matches!(shape, Shape::Path(path) if path.nodes.iter().any(width_points::stated));
    if !layers().any(|(_, parts)| parts.shapes.iter().any(stated)) {
        return Vec::new();
    }
    let mut groups: Vec<(Vec<Sig>, Group<'_>)> = Vec::new();
    for (i, parts) in layers() {
        let sig = signature(parts);
        match groups.iter_mut().find(|(other, _)| *other == sig) {
            Some((_, group)) => group.push((i, parts.shapes)),
            None => groups.push((sig, vec![(i, parts.shapes)])),
        }
    }
    groups.into_iter().map(|(_, group)| group).filter(|group| group.len() > 1).collect()
}

/// The paths of `group` by their shape index, each as every layer has it.
fn by_path<'g>(group: &Group<'g>) -> impl Iterator<Item = (usize, Vec<&'g Path>)> {
    let count = group.first().map_or(0, |(_, shapes)| shapes.len());
    (0..count).filter_map(move |i| {
        let path = |(_, shapes): &(usize, &'g [Shape])| if let Some(Shape::Path(path)) = shapes.get(i) { Some(path) } else { None };
        Some((i, group.iter().map(path).collect::<Option<Vec<_>>>()?))
    })
}
