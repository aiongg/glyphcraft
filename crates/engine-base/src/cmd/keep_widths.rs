//! What becomes of the widths along a stroke ([`glyphcraft_model::width_points`]) when a command rewrites its path.
//!
//! - A segment that is as it was, in either direction, keeps its width points.
//! - A segment that was cut, trimmed or fitted anew gets the points it still passes: those that lie within the stroke there.
//! - A node new on a segment whose widths vary gets the widths the stroke had there, so the look stays.
//! - Points on a segment that is gone go with it.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_geom::{Point, Rect, Segment};
use glyphcraft_model::width_points::{self, MAX_WIDTH_POINTS, MIN_GAP, Run, WidthPoint};
use glyphcraft_model::{Node, Path, node_width};

/// How far off a segment, in units, a node may stand that was put on it: an edit rounds it to the grid.
const ON_LINE: f64 = 1.0;
/// Least cosine of the angle between a segment and the one its points go to.
const SAME_WAY: f64 = 0.7;
/// Most work for one path, in compared pairs of a point and a segment, and how many of these a search on one segment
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
}

/// The widths of the strokes of paths before an edit; empty when none varies.
#[derive(Default)]
pub struct Widths {
    varying: Vec<Old>,
    /// The width points of every segment, by its nodes' places, for both directions.
    segments: HashMap<Vec<Place>, Vec<Vec<WidthPoint>>>,
    /// The places of the on-curve nodes.
    nodes: HashSet<Place>,
}

impl Widths {
    pub fn of<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Self {
        let paths: Vec<&Path> = paths.into_iter().collect();
        let mut out = Self::default();
        if !paths.iter().any(|p| node_width::has_any(p)) {
            return out;
        }
        for path in paths {
            let path = &*path.settled();
            out.nodes.extend(path.nodes.iter().filter(|n| n.on_curve()).map(|n| place(n.point())));
            let stroked = node_width::path_stroke(path).is_some();
            let own = |i: usize| stroked && path.nodes.get(i).is_some_and(|n| node_width::get(n).is_some());
            let mut runs: HashMap<usize, Run> = width_points::runs(path).into_iter().map(|run| (run.end, run)).collect();
            for segment in path.segments() {
                let Some(run) = runs.remove(&segment.end) else { continue };
                let polygon = polygon(path, &segment);
                let back: Vec<Place> = polygon.iter().rev().copied().collect();
                out.segments.entry(polygon.clone()).or_default().push(run.points.clone());
                out.segments.entry(back).or_default().push(width_points::turned(&run.points));
                if let Some(bounds) = segment.bounds().filter(|_| own(run.start) || own(run.end) || !run.points.is_empty()) {
                    out.varying.push(Old { polygon, segment, bounds, run });
                }
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.varying.is_empty()
    }

    /// Looks after the widths of `path`, which a command made from the settled forms of the paths these were read from. `step` is
    /// the grid's.
    pub fn put(&self, path: &mut Path, step: f64) {
        if self.is_empty() {
            return;
        }
        let stroked = path.info.attrs.stroke_width.is_some();
        let segments = if stroked { path.segments() } else { Vec::new() };
        let near = step.max(ON_LINE);
        let mut points: BTreeMap<usize, Vec<WidthPoint>> = BTreeMap::new();
        let mut kept: HashSet<Vec<Place>> = HashSet::new();
        let mut changed: Vec<(&Segment, Rect)> = Vec::new();
        for segment in &segments {
            let polygon = polygon(path, segment);
            match self.segments.get(&polygon) {
                Some(lists) => {
                    let now = path.nodes.get(segment.end).map(width_points::get).unwrap_or_default();
                    // Two segments that lay on each other can differ in their points.
                    let same = if lists.contains(&now) { Some(now) } else { lists.first().cloned() };
                    points.insert(segment.end, same.unwrap_or_default());
                    kept.insert(polygon.iter().rev().copied().collect());
                    kept.insert(polygon);
                }
                None => changed.extend(segment.bounds().map(|bounds| (segment, bounds))),
            }
        }
        let mut work = MAX_WORK;
        if !changed.is_empty() {
            for old in self.varying.iter().filter(|old| !kept.contains(&old.polygon)) {
                for point in &old.run.points {
                    let Some((at, left)) = width_points::place(&old.segment, point.at) else { continue };
                    let [l, r] = point.sides;
                    let Some((k, t)) = nearest(&changed, |(segment, bounds)| (*segment, bounds), at, near.max(l + r), &mut work) else { continue };
                    let Some((segment, _)) = changed.get(k) else { continue };
                    let along = width_points::place(segment, t).is_some_and(|(_, there)| there.dot(left).abs() >= SAME_WAY);
                    if along && (MIN_GAP..=1.0 - MIN_GAP).contains(&t) {
                        points.entry(segment.end).or_default().push(WidthPoint { at: (t * 1e6).round() / 1e6, ..*point });
                    }
                }
            }
        }
        let fresh = |n: &Node| stroked && n.on_curve() && !self.nodes.contains(&place(n.point())) && node_width::get(n).is_none();
        for (i, node) in path.nodes.iter_mut().enumerate() {
            let mut list = points.remove(&i).unwrap_or_default();
            list.sort_by(|a, b| a.at.total_cmp(&b.at));
            list.dedup_by(|next, kept| next.at - kept.at < MIN_GAP);
            list.truncate(MAX_WIDTH_POINTS);
            if list != width_points::get(node) || (list.is_empty() && width_points::stated(node)) {
                // In order, apart and with widths that were stored before: always taken.
                let _ = width_points::set(node, &list);
            }
            if fresh(node)
                && let Some((k, t)) = nearest(&self.varying, |old| (&old.segment, &old.bounds), node.point(), near, &mut work)
                && let Some(old) = self.varying.get(k)
            {
                let sides = old.run.sides_at(t).map(|v| (v * 1000.0).round() / 1000.0);
                let _ = node_width::set(node, Some(sides));
            }
        }
    }
}

/// The curve of `list` nearest to `p`, at most `reach` away, and the parameter there.
fn nearest<'a, T>(list: &'a [T], curve: impl Fn(&'a T) -> (&'a Segment, &'a Rect), p: Point, reach: f64, work: &mut usize) -> Option<(usize, f64)> {
    let mut best: Option<(usize, f64, f64)> = None;
    for (i, item) in list.iter().enumerate() {
        *work = work.checked_sub(1)?;
        let (segment, bounds) = curve(item);
        if !bounds.inflate(reach, reach).contains(p) {
            continue;
        }
        *work = work.saturating_sub(SEARCH);
        let Some(found) = segment.nearest(p).filter(|n| n.distance <= reach) else { continue };
        if best.is_none_or(|(_, _, distance)| found.distance < distance) {
            best = Some((i, found.t, found.distance));
        }
    }
    best.map(|(i, t, _)| (i, t))
}
