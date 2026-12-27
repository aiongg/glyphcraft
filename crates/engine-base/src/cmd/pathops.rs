//! Part of `cmd::pathops`: what more than one area uses of it.

use glyphcraft_geom::{CubicBez, ParamCurve as _, Point, Shape as _, cubics_to_quadratic_splines, round_point};
use glyphcraft_model::{Layer, Node, NodeKind, Path, Shape};

use super::keep_marks::Marks;
use super::node::group;
use super::*;
use crate::params::kind;
use crate::prelude::*;

/// How many nodes of a layer are compared at most with those of another to find the ones that belong together, over all its paths. A
/// path that would take more than is left keeps its own list.
pub const PAIRING_WORK: usize = 20_000_000;
/// Another list of a path's nodes is taken for its own only when it is nearer to those of the layer in hand by this factor, in
/// squares of the distance: a master whose nodes pair up, but are drawn at other places, keeps them.
pub const NEARER: f64 = 0.5;
/// The nodes of a path that are this near to those in the layer in hand, by the mean of the squares and in a box of size 1, belong to
/// them, when they are also well within the distance from one node to the next ([`OF_A_STEP`]).
const NEAR: f64 = 0.0025;
/// The part of the mean square between neighbouring nodes that counts as near: a list that is off by one node is a whole one away.
const OF_A_STEP: f64 = 0.25;

/// Turns `path` round its start node. One of off-curve nodes only keeps its start, between its last node and its first.
pub fn turn_round(path: &mut Path) {
    if path.nodes.iter().any(Node::on_curve) { path.reverse() } else { path.turn() }
}

/// `path`, turned round as [`turn_round`] does.
fn turned_round(path: &Path) -> Path {
    let mut path = path.clone();
    turn_round(&mut path);
    path
}

/// Whether `shapes` are built as `like` are, but for the way closed paths run and the nodes they begin at.
pub fn same_but_for_order(shapes: &[Shape], like: &[Shape]) -> bool {
    let mut work = PAIRING_WORK;
    let mut same = |(shape, like): (&Shape, &Shape)| match (shape, like) {
        (Shape::Path(path), Shape::Path(like)) => listed_as(path, like, &mut work).is_some(),
        (Shape::Component(a), Shape::Component(b)) => a.glyph == b.glyph,
        (Shape::Image(_) | Shape::Raw(_), Shape::Image(_) | Shape::Raw(_)) => true,
        _ => false,
    };
    !shapes.is_empty() && shapes.len() == like.len() && shapes.iter().zip(like).all(&mut same)
}

/// Where the nodes of `path` are in the box round all of them, from 0 to 1 along each axis.
fn in_box(path: &Path) -> Vec<(f64, f64)> {
    let along = |of: fn(&Node) -> f64| {
        let (low, high) = path.nodes.iter().map(of).fold((f64::MAX, f64::MIN), |(low, high), v| (low.min(v), high.max(v)));
        let size = high - low;
        move |node: &Node| if size > 0.0 { (of(node) - low) / size } else { 0.0 }
    };
    let (x, y) = (along(|node| node.x), along(|node| node.y));
    path.nodes.iter().map(|node| (x(node), y(node))).collect()
}

/// `path` with its nodes listed so that each stands at the place of the one of `like` it belongs to: of all lists with the kinds of
/// nodes that `like` has, in both directions and from every node on the curve, the one that is nearest to it, both scaled to
/// their own box. Its own list stays unless another is clearly nearer ([`NEARER`]). `None` when no list has these kinds, or when
/// its own hasn't and two others are about as near, as in a circle, or `work` is used up ([`PAIRING_WORK`]).
pub fn listed_as(path: &Path, like: &Path, work: &mut usize) -> Option<Path> {
    let count = path.nodes.len();
    let own = path.same_structure(like);
    if !path.closed || !like.closed || like.nodes.len() != count || count == 0 {
        return own.then(|| path.clone());
    }
    let wanted: Vec<(NodeKind, (f64, f64))> = {
        let places = in_box(like);
        like.indices_from_start().filter_map(|at| Some((like.nodes.get(at)?.kind, *places.get(at)?))).collect()
    };
    // How far the nodes of `path` from `at` on are from those of `like`; nothing when the kinds are others.
    let far = |path: &Path, places: &[(f64, f64)], at: usize| -> Option<f64> {
        let from = |at: usize| path.nodes.iter().zip(places).cycle().skip(at).take(count);
        if !from(at).map(|(node, _)| node.kind).eq(wanted.iter().map(|(kind, _)| *kind)) {
            return None;
        }
        let squares = from(at).zip(&wanted).map(|((_, (x, y)), (_, (to_x, to_y)))| (x - to_x).powi(2) + (y - to_y).powi(2));
        Some(squares.sum::<f64>() / count as f64)
    };
    let places = in_box(path);
    let stays = if own { far(path, &places, path.start()) } else { None };
    let next = wanted.iter().cycle().skip(1);
    let steps = wanted.iter().zip(next).map(|((_, (x, y)), (_, (to_x, to_y)))| (x - to_x).powi(2) + (y - to_y).powi(2)).sum::<f64>();
    if stays.is_some_and(|stays| stays <= NEAR.min(steps / count as f64 * OF_A_STEP)) {
        return Some(path.clone());
    }
    let all = !path.nodes.iter().any(Node::on_curve);
    let starts = if all { count } else { path.nodes.iter().filter(|node| node.on_curve()).count() };
    let Some(left) = work.checked_sub(starts.saturating_mul(count).saturating_mul(2)) else { return own.then(|| path.clone()) };
    *work = left;
    let turned = turned_round(path);
    let turned_places = in_box(&turned);
    let mut found: Vec<(f64, bool, usize)> = Vec::new();
    for (back, path, places) in [(false, path, &places), (true, &turned, &turned_places)] {
        let starts = path.indices_from_start().filter(|at| all || path.nodes.get(*at).is_some_and(Node::on_curve));
        found.extend(starts.filter_map(|at| Some((far(path, places, at)?, back, at))));
    }
    // The first of two that are as near: the sort keeps their order.
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let &(nearest, back, at) = found.first()?;
    let clear = match stays {
        Some(stays) => nearest < stays * NEARER,
        None => found.get(1).is_none_or(|(next, ..)| nearest < next * NEARER),
    };
    if !clear {
        return own.then(|| path.clone());
    }
    let mut out = if back { turned } else { path.clone() };
    out.nodes.rotate_left(at);
    Some(out)
}

// ── Cubic and quadratic ─────────────────────────────────────────────────────────────────────────

/// A path's nodes by segment: each on-curve node with the off-curve nodes before it. In a closed
/// path the first group also takes the off-curve nodes at the end of the list, which wrap around
/// to it. `None` for a path with no on-curve node, or an open path with off-curve nodes before
/// its first or after its last on-curve node.
fn groups(path: &Path) -> Option<Vec<(usize, Vec<usize>)>> {
    let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut pending = Vec::new();
    for (i, n) in path.nodes.iter().enumerate() {
        if n.on_curve() {
            out.push((i, std::mem::take(&mut pending)));
        } else {
            pending.push(i);
        }
    }
    let first = out.first_mut()?;
    if path.closed {
        pending.append(&mut first.1);
        first.1 = pending;
    } else if !(pending.is_empty() && first.1.is_empty()) {
        return None;
    }
    Some(out)
}

/// `path` rebuilt group by group. `seg(group, start, end)` returns the nodes that go before the
/// group's end node and the end node itself; `start` is the point the segment starts from (none
/// for the first node of an open path). A closed path keeps its first on-curve node first.
fn rebuild(
    path: &Path,
    groups: &[(usize, Vec<usize>)],
    mut seg: impl FnMut(usize, Option<Point>, usize) -> Option<(Vec<Node>, Node)>,
) -> Option<Path> {
    let end_point = |g: usize| groups.get(g).and_then(|(e, _)| path.nodes.get(*e)).map(Node::point);
    let (mut head, mut body, mut tail) = (Vec::new(), Vec::new(), Vec::new());
    for (g, (end, _)) in groups.iter().enumerate() {
        let start = match g {
            0 if path.closed => end_point(groups.len().saturating_sub(1)),
            0 => None,
            _ => end_point(g - 1),
        };
        let (before, end_node) = seg(g, start, *end)?;
        if g == 0 {
            head.push(end_node);
            tail = before;
        } else {
            body.extend(before);
            body.push(end_node);
        }
    }
    let mut out = path.clone();
    head.extend(body);
    head.extend(tail);
    out.nodes = head;
    Some(out)
}

fn offs(path: &Path, list: &[usize]) -> Vec<Node> {
    list.iter().filter_map(|&i| path.nodes.get(i).cloned()).collect()
}

/// `path` with every quadratic segment as cubic ones, exactly, and how many segments changed;
/// `None` when it has none. A closed path of off-curve points only gets an on-curve node at the
/// implied point between its last and first one.
fn cubic_path(path: &Path) -> Option<(Path, usize)> {
    let mut path = path.clone();
    if path.closed && path.nodes.len() > 1 && path.nodes.iter().all(|n| !n.on_curve()) {
        let (a, b) = (path.nodes.last()?.point(), path.nodes.first()?.point());
        let m = a.midpoint(b);
        let mut node = Node::new(m.x, m.y, NodeKind::QCurve);
        node.smooth = true;
        path.nodes.push(node);
    }
    let groups = groups(&path)?;
    if !groups.iter().any(|(e, _)| path.nodes.get(*e).is_some_and(|n| n.kind == NodeKind::QCurve)) {
        return None;
    }
    let mut count = 0;
    let out = rebuild(&path, &groups, |g, start, end| {
        let e = path.nodes.get(end)?;
        let ctrl: Vec<Point> = groups.get(g)?.1.iter().filter_map(|&i| path.nodes.get(i).map(Node::point)).collect();
        let mut end_node = e.clone();
        let start = match start {
            Some(start) if e.kind == NodeKind::QCurve => start,
            _ => return Some((offs(&path, &groups.get(g)?.1), end_node)),
        };
        if ctrl.is_empty() {
            end_node.kind = NodeKind::Line;
            return Some((Vec::new(), end_node));
        }
        count += 1;
        let mut before = Vec::with_capacity(3 * ctrl.len());
        let mut from = start;
        for (j, c) in ctrl.iter().enumerate() {
            let next = ctrl.get(j + 1);
            let to = next.map_or(e.point(), |n| c.midpoint(*n));
            let (h1, h2) = (from.lerp(*c, 2.0 / 3.0), to.lerp(*c, 2.0 / 3.0));
            before.push(Node::new(h1.x, h1.y, NodeKind::OffCurve));
            before.push(Node::new(h2.x, h2.y, NodeKind::OffCurve));
            if next.is_some() {
                let mut m = Node::new(to.x, to.y, NodeKind::Curve);
                m.smooth = true;
                before.push(m);
            }
            from = to;
        }
        end_node.kind = NodeKind::Curve;
        Some((before, end_node))
    })?;
    (count > 0).then_some((out, count))
}

/// Do `paths` have the same node kinds in the same order (so they convert together)?
fn compatible(paths: &[&Path]) -> bool {
    paths.windows(2).all(|w| match w {
        [a, b] => a.same_structure(b),
        _ => true,
    })
}

/// `c` as `pieces` quadratic curves, each for an equal share of its parameter: the control and the end point of each.
fn in_quads(c: &CubicBez, pieces: usize) -> Vec<(Point, Point)> {
    let share = |k: usize| k as f64 / pieces.max(1) as f64;
    let quad = |k: usize| {
        let part = c.subsegment(share(k)..share(k + 1));
        // The control point that is nearest to both handles.
        let twice = |handle: Point, end: Point| 3.0 * handle.to_vec2() - end.to_vec2();
        (((twice(part.p1, part.p0) + twice(part.p2, part.p3)) / 4.0).to_point(), part.p3)
    };
    (0..pieces).map(quad).collect()
}

/// The cubic segments of compatible `paths` as quadratic splines within `tolerance`, converted
/// together so the paths stay compatible; new off-curve points rounded to `step`. Returns the
/// new paths and how many segments of each changed; `None` when there is nothing to convert. The
/// lists begin at the same node.
pub fn quadratic_paths(paths: &[&Path], tolerance: f64, step: f64, mixed: bool) -> Option<(Vec<Path>, usize)> {
    let first = paths.first()?;
    let groups = groups(first)?;
    // For each group with a cubic segment, the nodes before its end node, path by path.
    let mut splines: Vec<Option<Vec<Vec<Node>>>> = vec![None; groups.len()];
    let mut count = 0;
    for (g, (end, ctrl)) in groups.iter().enumerate() {
        let [c1, c2] = ctrl.as_slice() else { continue };
        if first.nodes.get(*end).map(|n| n.kind) != Some(NodeKind::Curve) {
            continue;
        }
        let start = match g {
            0 if first.closed => groups.last().map(|(e, _)| *e),
            0 => None,
            _ => groups.get(g - 1).map(|(e, _)| *e),
        };
        let Some(start) = start else { continue };
        let cubics: Option<Vec<CubicBez>> = paths
            .iter()
            .map(|p| {
                let at = |i: usize| p.nodes.get(i).map(Node::point);
                Some(CubicBez::new(at(start)?, at(*c1)?, at(*c2)?, at(*end)?))
            })
            .collect();
        let Some(cubics) = cubics else { continue };
        let off = |q: Point| {
            let q = round_point(q, step);
            Node::new(q.x, q.y, NodeKind::OffCurve)
        };
        let splined = cubics_to_quadratic_splines(&cubics, tolerance);
        // `mixed` keeps a cubic that needs more than one quadratic (two end points and one
        // control) in any of the layers.
        if mixed && !splined.as_ref().is_some_and(|list| list.iter().all(|s| s.points().len() <= 3)) {
            continue;
        }
        let per_path: Vec<Vec<Node>> = match splined {
            Some(list) => list
                .iter()
                .map(|spline| {
                    let points = spline.points();
                    points.get(1..points.len().saturating_sub(1)).unwrap_or(&[]).iter().map(|&q| off(q)).collect()
                })
                .collect(),
            // No common spline: each curve in pieces, with an on-curve node between them, as many as the curve takes that
            // needs most.
            None => {
                let pieces = cubics.iter().map(|c| c.to_quads(tolerance).count()).max().unwrap_or(1);
                cubics
                    .iter()
                    .map(|c| {
                        let mut nodes = Vec::new();
                        for (k, (control, end)) in in_quads(c, pieces).into_iter().enumerate() {
                            nodes.push(off(control));
                            if k + 1 < pieces {
                                let p = round_point(end, step);
                                nodes.push(Node::new(p.x, p.y, NodeKind::QCurve));
                            }
                        }
                        nodes
                    })
                    .collect()
            }
        };
        if per_path.iter().all(|n| !n.is_empty())
            && let Some(slot) = splines.get_mut(g)
        {
            *slot = Some(per_path);
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    let out = paths
        .iter()
        .enumerate()
        .map(|(l, p)| {
            rebuild(p, &groups, |g, _, end| {
                let mut e = p.nodes.get(end)?.clone();
                match splines.get(g).and_then(Option::as_ref).and_then(|per| per.get(l)) {
                    Some(before) => {
                        e.kind = NodeKind::QCurve;
                        Some((before.clone(), e))
                    }
                    None => Some((offs(p, &groups.get(g)?.1), e)),
                }
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some((out, count))
}

/// Converts the paths among `shapes` one by one; returns how many segments changed.
pub fn convert_shapes(shapes: &mut [Shape], quadratic: bool, tolerance: f64, step: f64, mixed: bool) -> usize {
    let mut count = 0;
    for shape in shapes {
        let Shape::Path(path) = shape else { continue };
        let read = path.settled();
        let done =
            if quadratic { quadratic_paths(&[&*read], tolerance, step, mixed).and_then(|(mut v, n)| Some((v.pop()?, n))) } else { cubic_path(&read) };
        if let Some((mut new, n)) = done {
            Marks::of([&*path]).put(&mut new, step);
            *path = new;
            count += n;
        }
    }
    count
}

/// Can the layers of one glyph be converted together: does each layer with contours have the same
/// ones, with the same node kinds in the same order? Components and images have no part in it,
/// nor has a layer without contours.
pub fn convert_together(layers: &[&Layer]) -> bool {
    let drawn: Vec<Vec<&Path>> = layers
        .iter()
        .map(|l| l.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None }).collect::<Vec<&Path>>())
        .filter(|paths| !paths.is_empty())
        .collect();
    drawn.windows(2).all(|w| match w {
        [a, b] => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| compatible(&[*x, *y])),
        _ => true,
    })
}
