//! `path.convertNodes`: what the Convert Node tool does with a node, and a double click with Select on a corner between two
//! straight segments. A node that becomes smooth gets both handles at once; one that becomes a corner takes them in.
//!
//! | To | Handles |
//! |---|---|
//! | `smooth` | along the line from the node before to the node after, made exactly horizontal or vertical within [`UPRIGHT`]; a side that is a curve keeps the length of its handle, a straight one gets [`SHARE`] of the way to the next node |
//! | `smooth` with `handle` | the one towards the next node at that offset, the other opposite and as long |
//! | `corner` | on the node; a segment whose other handle lies along it is straight again |
//!
//! With `matchLayers` which segments become straight is settled on the edited layer, so that the layers stay compatible.

use super::*;

/// A direction this near to horizontal or vertical, in degrees, becomes exactly that.
const UPRIGHT: f64 = 10.0;
/// The length of a new handle as a share of the way to the next node.
const SHARE: f64 = 0.36;
/// The only handle of a quadratic segment serves both its ends.
const SHARED: f64 = 0.5;
/// How far a handle may lie from the straight line of its segment, in units, for the segment to be straight.
const FLAT: f64 = 1.0;
const EPS: f64 = 1e-9;

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.convertNodes",
            "Convert Nodes",
            [],
            None,
            "{glyph: name, layer?: id, side?, points: [[shape, node]], to: \"smooth\" | \"corner\", handle?: [dx, dy] (with smooth and one point: the handle towards the next node, as an offset from the node), matchLayers?: bool} makes on-curve nodes smooth with both handles pulled out, or corners with their handles taken in. smooth: straight segments beside the node become curves; the handles lie along the line from the node before to the node after, exactly horizontal or vertical when within 10 degrees of it; a handle that is there keeps its length, a new one gets 36 percent of the way to the next node. With `handle` the two are opposite and equally long. corner: the node's handles go, and a segment whose other handle lies along it becomes straight. An end of an open path has one side only. matchLayers: the same on every other master, intermediate and alternate layer with this layer's shapes and node types, in the same undo step; the master and intermediate layers that differ are listed in `skipped` and left alone → {selection, matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            convert_nodes
        )
        .targets(&[K::Layer, K::Points]),
    ]
}

fn convert_nodes(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.convertNodes", v)?;
    let t = Targets::parse(&p)?;
    let smooth = match p.opt_str("to")? {
        Some("smooth") => true,
        Some("corner") => false,
        _ => return Err(p.bad("`to` must be smooth or corner")),
    };
    let handle = point_param(&p, "handle")?.map(Point::to_vec2);
    if handle.is_some() && (!smooth || t.points.len() != 1) {
        return Err(p.bad("`handle` goes with one point that becomes smooth"));
    }
    if handle.is_some_and(|h| h.hypot() <= EPS) {
        return Err(p.bad("`handle` has no length"));
    }
    let step = grid(s.font()?);
    let quadratic = draws_quadratic(s.font()?, &t)?;
    let plan = Plan::of(s.font()?, &p, &t)?;
    let points = s.edit(if smooth { "Convert to Smooth" } else { "Convert to Corner" }, |font| {
        // The segments that become straight, by shape.
        let mut straight: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        let points = t.edit_layer(font, |layer| {
            let mut parts = layer.parts_mut(t.side);
            let mut out = Vec::new();
            for (shape, nodes) in group(&t.points) {
                let Some(path) = parts.path_mut(shape) else { continue };
                let nodes: BTreeSet<usize> = nodes.into_iter().filter(|&i| ops::on(path, i)).collect();
                if nodes.is_empty() {
                    continue;
                }
                let (new, map) = if smooth {
                    pull(path, &nodes, handle, step, quadratic).map_err(|m| p.bad(m))?
                } else {
                    let lines = straight_after(path, &nodes);
                    let done = take_in(path, &nodes, &lines);
                    straight.insert(shape, lines);
                    done
                };
                *path = new;
                out.extend(nodes.iter().filter_map(|&i| map.get(i).map(|&k| (shape, k))));
            }
            if out.is_empty() { Err(p.bad("none of `points` is an on-curve node")) } else { Ok(out) }
        })?;
        if let Some(plan) = &plan {
            plan.apply(font, &p, |_, parts| {
                for (shape, nodes) in group(&t.points) {
                    let Ok(path) = matching::path_at(parts, shape) else { continue };
                    let nodes: BTreeSet<usize> = nodes.into_iter().filter(|&i| ops::on(path, i)).collect();
                    *path = match straight.get(&shape) {
                        Some(lines) => take_in(path, &nodes, lines).0,
                        None if smooth => pull(path, &nodes, handle, step, quadratic)?.0,
                        None => continue,
                    };
                }
                Ok(())
            })?;
        }
        Ok(points)
    })?;
    let mut sel = none_selected(&t);
    sel.points = points;
    Ok(with_matched(json!({ "selection": sel.to_json() }), plan))
}

/// `v` as a direction, exactly horizontal or vertical when it is nearly so.
fn direction(v: Vec2) -> Option<Vec2> {
    let len = v.hypot();
    if !(len.is_finite() && len > EPS) {
        return None;
    }
    let near = UPRIGHT.to_radians().sin();
    let u = v / len;
    Some(if u.y.abs() < near {
        Vec2::new(u.x.signum(), 0.0)
    } else if u.x.abs() < near {
        Vec2::new(0.0, u.y.signum())
    } else {
        u
    })
}

/// `path` with both handles pulled out of each of `nodes`, and the new index of every old node.
fn pull(path: &Path, nodes: &BTreeSet<usize>, handle: Option<Vec2>, step: f64, quadratic: bool) -> std::result::Result<(Path, Vec<usize>), String> {
    let segs = path.segments();
    let lines: BTreeSet<usize> = segs.iter().filter(|g| g.is_line() && (nodes.contains(&g.start) || nodes.contains(&g.end))).map(|g| g.end).collect();
    let (mut out, map) = ops::curves_from_lines(path, &lines, step, quadratic, false);
    for &k in nodes {
        let (Some(at), Some(&new)) = (ops::point(path, k), map.get(k)) else { continue };
        let before = segs.iter().find(|g| g.end == k);
        let after = segs.iter().find(|g| g.start == k);
        let from = before.and_then(|g| ops::point(path, g.start));
        let to = after.and_then(|g| ops::point(path, g.end));
        let along = match (from, to) {
            (Some(a), Some(b)) if a.distance(b) > EPS => b - a,
            // Both ways lead to the same node: across the line to it.
            (Some(a), Some(_)) => Vec2::new(at.y - a.y, a.x - at.x),
            (Some(a), None) => at - a,
            (None, Some(b)) => b - at,
            (None, None) => continue,
        };
        let Some(unit) = handle.map_or_else(|| direction(along), |h| Some(h / h.hypot())) else { continue };
        let length = |side: Option<&glyphcraft_geom::Segment>, old: Option<usize>, end: Option<Point>| {
            if let Some(h) = handle {
                return h.hypot();
            }
            let own = old.and_then(|i| ops::point(path, i)).map(|h| h.distance(at)).filter(|l| *l > EPS);
            let share = if out.nodes.len() > path.nodes.len() && side.is_some_and(|g| g.is_line()) && is_quadratic(&out) { SHARED } else { SHARE };
            own.unwrap_or_else(|| end.map_or(0.0, |end| end.distance(at) * share))
        };
        let lengths = [
            (ops::prev(&out, new), -length(before, before.and_then(|g| g.handles.last().copied()), from)),
            (ops::next(&out, new), length(after, after.and_then(|g| g.handles.first().copied()), to)),
        ];
        for (i, len) in lengths {
            let Some(node) = i.and_then(|i| out.nodes.get_mut(i)).filter(|n| !n.on_curve()) else { continue };
            let h = round_point(at + unit * len, step);
            if !(h.x.abs() <= MAX_COORDINATE && h.y.abs() <= MAX_COORDINATE) {
                return Err("a handle would lie beyond the coordinate limit".into());
            }
            (node.x, node.y) = (h.x, h.y);
        }
        if let Some(node) = out.nodes.get_mut(new) {
            node.smooth = before.is_some() && after.is_some();
            node.tangent = false;
        }
    }
    Ok((out, map))
}

fn is_quadratic(path: &Path) -> bool {
    path.nodes.iter().any(|n| n.kind == NodeKind::QCurve)
}

/// The segments of `path`, by the node that ends them, that are straight once the handles of `nodes` are taken in.
fn straight_after(path: &Path, nodes: &BTreeSet<usize>) -> BTreeSet<usize> {
    let flat = |g: &glyphcraft_geom::Segment| {
        if g.handles.len() < 2 {
            return true;
        }
        let (Some(a), Some(b)) = (ops::point(path, g.start), ops::point(path, g.end)) else { return false };
        let chord = b - a;
        let len = chord.hypot();
        let taken =
            |i: usize| (Some(&i) == g.handles.first() && nodes.contains(&g.start)) || (Some(&i) == g.handles.last() && nodes.contains(&g.end));
        g.handles.iter().filter(|&&i| !taken(i)).all(|&i| {
            let Some(v) = ops::point(path, i).map(|h| h - a) else { return false };
            len > EPS && (chord.cross(v) / len).abs() <= FLAT && (-EPS..=1.0 + EPS).contains(&(chord.dot(v) / (len * len)))
        })
    };
    let beside = |g: &&glyphcraft_geom::Segment| !g.is_line() && (nodes.contains(&g.start) || nodes.contains(&g.end));
    path.segments().iter().filter(beside).filter(|g| flat(g)).map(|g| g.end).collect()
}

/// `path` with the handles of `nodes` on their nodes and the segments that end at `lines` straight, and the new index of
/// every old node; a handle that goes has that of the node after it.
fn take_in(path: &Path, nodes: &BTreeSet<usize>, lines: &BTreeSet<usize>) -> (Path, Vec<usize>) {
    let mut out = path.clone();
    let mut gone: BTreeSet<usize> = BTreeSet::new();
    for g in path.segments() {
        if lines.contains(&g.end) {
            gone.extend(g.handles.iter().copied());
            if let Some(end) = out.nodes.get_mut(g.end) {
                end.kind = NodeKind::Line;
            }
            continue;
        }
        for (handle, node) in [(g.handles.first(), g.start), (g.handles.last(), g.end)] {
            if let (Some(&handle), true, Some(at)) = (handle, nodes.contains(&node), ops::point(path, node))
                && let Some(h) = out.nodes.get_mut(handle)
            {
                (h.x, h.y) = (at.x, at.y);
            }
        }
    }
    for &k in nodes {
        if let Some(node) = out.nodes.get_mut(k) {
            (node.smooth, node.tangent) = (false, false);
            // A corner is no super-smooth node, and it would be one again when it gets new handles.
            node.set_super_smooth(false);
        }
    }
    let (mut map, mut left) = (Vec::with_capacity(path.nodes.len()), Vec::with_capacity(path.nodes.len()));
    for (i, node) in std::mem::take(&mut out.nodes).into_iter().enumerate() {
        map.push(left.len());
        if !gone.contains(&i) {
            left.push(node);
        }
    }
    out.nodes = left;
    (out, map)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;
    use glyphcraft_engine::Session;

    fn session(nodes: Value) -> Session {
        let mut s = Session::with_document();
        s.execute("path.addPath", &json!({"glyph": "A", "closed": true, "nodes": nodes, "curve": "cubic"})).unwrap();
        s
    }

    fn nodes(s: &Session) -> Vec<Node> {
        match s.font().unwrap().glyph("A").unwrap().layers[0].shapes.last() {
            Some(Shape::Path(path)) => path.nodes.clone(),
            other => panic!("not a path: {other:?}"),
        }
    }

    fn square() -> Value {
        json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}, {"x": 0, "y": 100}])
    }

    #[test]
    fn a_corner_gets_both_handles_at_once_and_loses_them_again() {
        let mut s = session(square());
        let before = nodes(&s);
        let out = s.execute("path.convertNodes", &json!({"glyph": "A", "points": [[0, 1]], "to": "smooth"})).unwrap();
        assert_eq!(out["selection"]["points"], json!([[0, 3]]), "the node moved on by the two handles before it");
        let now = nodes(&s);
        assert_eq!(now.len(), 8);
        let node = &now[3];
        assert!(node.smooth && (node.x, node.y) == (100.0, 0.0));
        // From (0, 0) to (100, 100): 45 degrees, 36 units long.
        assert_eq!(((now[2].x, now[2].y), (now[4].x, now[4].y)), ((75.0, -25.0), (125.0, 25.0)));

        s.execute("path.convertNodes", &json!({"glyph": "A", "points": [[0, 3]], "to": "corner"})).unwrap();
        assert_eq!(nodes(&s), before, "straight segments are straight again");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(nodes(&s), now, "one undo step");
    }

    #[test]
    fn a_dragged_handle_has_its_opposite_and_almost_level_is_level() {
        let mut s = session(square());
        s.execute("path.convertNodes", &json!({"glyph": "A", "points": [[0, 0]], "to": "smooth", "handle": [30, -40]})).unwrap();
        let now = nodes(&s);
        // The handles of the segment that ends at the first node stand at the end of the list.
        assert_eq!(((now[1].x, now[1].y), now.last().map(|n| (n.x, n.y))), ((30.0, -40.0), Some((-30.0, 40.0))));

        let mut s = session(json!([{"x": 0, "y": 0}, {"x": 100, "y": 60}, {"x": 200, "y": 10}]));
        s.execute("path.convertNodes", &json!({"glyph": "A", "points": [[0, 1]], "to": "smooth"})).unwrap();
        let now = nodes(&s);
        assert_eq!((now[2].y, now[4].y), (60.0, 60.0));
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        let mut s = session(square());
        let before = nodes(&s);
        for params in [
            json!({"glyph": "A", "points": [[0, 1]]}),
            json!({"glyph": "A", "points": [[0, 1]], "to": "corner", "handle": [1, 1]}),
            json!({"glyph": "A", "points": [[0, 1]], "to": "smooth", "handle": [0, 0]}),
            json!({"glyph": "A", "points": [], "to": "smooth"}),
        ] {
            assert!(s.execute("path.convertNodes", &params).is_err(), "{params}");
        }
        assert_eq!(nodes(&s), before);
    }
}
