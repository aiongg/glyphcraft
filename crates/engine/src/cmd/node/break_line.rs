//! `path.openAtLine` and `path.addNodesAtLine`: what the Knife does with paths besides cutting shapes in two
//! (`path.cutWithLine`). Every segment the line crosses gets a node there; `path.openAtLine` then opens the path at each.
//!
//! With `matchLayers` the segments are settled on the edited layer. The others are crossed on the same ones, at the same
//! parameters, or where a level or upright line crosses them when this one is ([`carry_cut`]).

use glyphcraft_geom::{CutAxis, CutPlace, LineCrossing, Segment, carry_cut, line_crossings};

use super::super::keep_marks::Marks;
use super::*;

/// Most places one line may cross.
const MOST: usize = 10_000;
/// A crossing this near to a node, in units, is that node.
const AT_NODE: f64 = 0.5;
/// How near to the seam between two pieces of a quadratic segment it may be split.
const SEAM: f64 = 1e-3;

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.openAtLine",
            "Open Paths at Line",
            [],
            None,
            "{glyph: name, layer?: id, side?, from: [x, y], to: [x, y], shapes?: [index] (default every path), matchLayers?: bool} opens each path wherever the line crosses it: a closed path crossed once becomes an open one that begins and ends there, one crossed more often falls into that many open paths, and an open path is split. The outline keeps its shape. A line that crosses nothing changes nothing. matchLayers: the same segments, at the same parameters or, when the line is level or upright, where such a line crosses them (a layer without one refuses the edit), on every other master, intermediate and alternate layer with this layer's shapes and node types, in the same undo step; the master and intermediate layers that differ are listed in `skipped` and left alone → {changed, selection (the new ends), matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            |s, v| at_line(s, v, "path.openAtLine", "Open Path", true)
        )
        .targets(&[K::Layer, K::Shapes]),
        cmd!(
            "path.addNodesAtLine",
            "Add Nodes at Line",
            [],
            None,
            "{glyph: name, layer?: id, side?, from: [x, y], to: [x, y], shapes?: [index] (default every path), matchLayers?: bool} adds a node to each segment wherever the line crosses it; the outline keeps its shape, and no node is added where one is. A line that crosses nothing changes nothing. matchLayers: as for path.openAtLine → {changed, selection (the nodes on the line), matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            |s, v| at_line(s, v, "path.addNodesAtLine", "Add Nodes", false)
        )
        .targets(&[K::Layer, K::Shapes]),
    ]
}

/// Where the line crosses a path.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Node(usize),
    /// In the segment that ends at this node, in one of its pieces at a parameter of that piece.
    Inside {
        end: usize,
        piece: usize,
        t: f64,
    },
}

fn at_line(s: &mut Session, v: &Value, command: &'static str, label: &str, opens: bool) -> Result<Value> {
    let p = Params::new(command, v)?;
    let t = Targets::parse(&p)?;
    if !(t.points.is_empty() && t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes only `shapes`"));
    }
    let (Some(from), Some(to)) = (point_param(&p, "from")?, point_param(&p, "to")?) else {
        return Err(p.bad("give `from` and `to`, the ends of the line"));
    };
    let step = grid(s.font()?);
    let plan = Plan::of(s.font()?, &p, &t)?;
    let named = t.resolve(s.font()?)?.parts.shapes;
    let held: Vec<usize> = t.shapes.iter().copied().filter(|at| named.get(*at).is_some_and(is_locked_path)).collect();
    if !held.is_empty() && held.len() == t.shapes.len() {
        return Err(p.bad(only_locked_shapes(named, &held)));
    }
    // The crossings by shape, for its nodes as `tidy` puts them.
    let mut places: BTreeMap<usize, Vec<Place>> = BTreeMap::new();
    for (shape, found) in t.resolve(s.font()?)?.parts.shapes.iter().enumerate() {
        let Shape::Path(path) = found else { continue };
        if path.info.locked || !(t.shapes.is_empty() || t.shapes.contains(&shape)) {
            continue;
        }
        let path = tidy(path);
        let segs = path.segments();
        let mut own: Vec<Place> = Vec::new();
        for crossing in line_crossings(&segs, from, to, MOST) {
            if let Some(place) = place(&path, &segs, &crossing)
                && !own.contains(&place)
            {
                own.push(place);
            }
        }
        if opens {
            own.retain(|place| !matches!(place, Place::Node(n) if is_open_end(&path, *n)));
        }
        let adds = own.iter().any(|place| matches!(place, Place::Inside { .. }));
        if !own.is_empty() && (opens || adds) {
            places.insert(shape, own);
        }
    }
    if places.values().map(Vec::len).sum::<usize>() > MOST {
        return Err(p.bad(format!("the line crosses more than {MOST} segments")));
    }
    if places.is_empty() {
        return Ok(with_matched(json!({ "changed": false, "selection": none_selected(&t).to_json() }), plan));
    }
    let carried = match &plan {
        Some(plan) => {
            let here = t.resolve(s.font()?)?.parts.shapes;
            plan.carry_cut(s.font()?, &p, |layer| carried((from, to), &places, (here, layer.parts(t.side).shapes), step))?
        }
        None => BTreeMap::new(),
    };
    let points = s.edit(label, |font| {
        let points = t.edit_layer(font, |layer| apply(&mut layer.parts_mut(t.side), &places, opens, step).map_err(|m| p.bad(m)))?;
        if let Some(plan) = &plan {
            plan.apply(font, &p, |id, parts| carried.get(id).map_or(Ok(()), |places| apply(parts, places, opens, step).map(|_| ())))?;
        }
        Ok(points)
    })?;
    let mut sel = none_selected(&t);
    sel.points = points;
    Ok(with_matched(json!({ "changed": true, "selection": sel.to_json() }), plan))
}

/// The `places` where `line` crosses the paths of the first shapes, for the second ones, which have the same nodes
/// ([`carry_cut`]).
fn carried(
    line: (Point, Point),
    places: &BTreeMap<usize, Vec<Place>>,
    (here, there): (&[Shape], &[Shape]),
    step: f64,
) -> std::result::Result<std::result::Result<BTreeMap<usize, Vec<Place>>, CutAxis>, String> {
    let sides = |shapes: &[Shape], shape: usize| match shapes.get(shape) {
        Some(Shape::Path(path)) => {
            let path = tidy(path);
            let segments = path.segments();
            Ok((path, segments))
        }
        _ => Err(format!("shape {shape} is not a path")),
    };
    let mut both: Vec<CutPlace> = Vec::new();
    for (&shape, places) in places {
        let (here, there) = (sides(here, shape)?, sides(there, shape)?);
        for place in places {
            both.push(on_both(shape, place, &here, &there).ok_or("its node list is malformed")?);
        }
    }
    let ts = match carry_cut(line, &both, step) {
        Ok(ts) => ts,
        Err(axis) => return Ok(Err(axis)),
    };
    let mut out = places.clone();
    for (place, carried) in out.values_mut().flatten().zip(ts) {
        if let Place::Inside { t, .. } = place {
            *t = carried;
        }
    }
    Ok(Ok(out))
}

/// Where `place` of the path `shape` is on two drawings of it.
fn on_both(shape: usize, place: &Place, here: &(Path, Vec<Segment>), there: &(Path, Vec<Segment>)) -> Option<CutPlace> {
    match *place {
        Place::Node(n) => Some(CutPlace::Fixed(ops::point(&here.0, n)?, ops::point(&there.0, n)?)),
        Place::Inside { end, piece, t } => {
            let of = |segments: &[Segment]| segments.iter().find(|segment| segment.end == end)?.pieces.get(piece).copied();
            Some(CutPlace::Inside { on: (shape, end, piece), here: of(&here.1)?, there: of(&there.1)?, t })
        }
    }
}

/// `path` as the outline has it ([`Path::settled`]), with its first on-curve node at the beginning of the list. The path starts
/// where it did.
fn tidy(path: &Path) -> Path {
    let mut out = path.settled().into_owned();
    if out.closed
        && let Some(first) = out.nodes.iter().position(Node::on_curve)
    {
        out.nodes.rotate_left(first);
    }
    out
}

fn place(path: &Path, segs: &[glyphcraft_geom::Segment], crossing: &LineCrossing) -> Option<Place> {
    let seg = segs.iter().find(|g| g.end == crossing.end)?;
    let near = |i: usize| ops::point(path, i).is_some_and(|p| p.distance(crossing.at) <= AT_NODE);
    if near(seg.start) && crossing.t < 0.5 {
        return Some(Place::Node(seg.start));
    }
    if near(seg.end) && crossing.t > 0.5 {
        return Some(Place::Node(seg.end));
    }
    let last = seg.pieces.len().checked_sub(1)?;
    let scaled = crossing.t.clamp(0.0, 1.0) * seg.pieces.len() as f64;
    let piece = (scaled.floor() as usize).min(last);
    Some(Place::Inside { end: crossing.end, piece, t: (scaled - piece as f64).clamp(SEAM, 1.0 - SEAM) })
}

/// Adds a node to `path` at each of `places` that has none. Returns the nodes on the line, in the order of the path.
fn split(path: &mut Path, places: &[Place], step: f64) -> std::result::Result<Vec<usize>, String> {
    let mut on_line: Vec<usize> = places.iter().filter_map(|place| if let Place::Node(n) = place { Some(*n) } else { None }).collect();
    let mut inside: BTreeMap<usize, Vec<(usize, f64)>> = BTreeMap::new();
    for place in places {
        if let Place::Inside { end, piece, t } = place {
            inside.entry(*end).or_default().push((*piece, *t));
        }
    }
    // The segment that closes the path stands at the end of the list and moves no other node; the others go from the last
    // to the first, so that what is still to be split keeps its place.
    let closing = inside.remove(&0).map(|cuts| (0, cuts));
    for (end, mut cuts) in closing.into_iter().chain(inside.into_iter().rev()) {
        cuts.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
        // The segment that holds what comes before the last cut: its end, and the piece and parameter of that cut.
        let mut cut_at: Option<(usize, usize, f64)> = None;
        for (piece, t) in cuts {
            let (ends_at, local, pieces) = match cut_at {
                None => (end, t, None),
                // After a cut each piece before it is a segment of its own, two nodes long.
                Some((node, last, whole)) => {
                    let back = last.saturating_sub(piece).saturating_mul(2);
                    let ends_at = node.checked_sub(back).ok_or("its node list is malformed")?;
                    (ends_at, if piece == last { t / whole } else { t }, Some(1))
                }
            };
            let count = match pieces {
                Some(count) => count,
                None => path.segment_ending_at(ends_at).map(|g| g.pieces.len()).ok_or("its node list is malformed")?,
            };
            let offset = if pieces.is_some() { 0 } else { piece };
            let whole = (offset as f64 + local) / count.max(1) as f64;
            let before = path.nodes.len();
            let (new, index) = ops::insert_node(path, ends_at, whole, step)?;
            let grown = new.nodes.len().saturating_sub(before);
            if ends_at > 0 {
                for node in &mut on_line {
                    if *node >= ends_at {
                        *node += grown;
                    }
                }
            }
            on_line.push(index);
            *path = new;
            cut_at = Some((index, piece, t));
        }
    }
    on_line.sort_unstable();
    on_line.dedup();
    Ok(on_line)
}

/// The open paths `path` falls into at its on-curve nodes `at`, in its order.
fn open(path: &Path, at: &[usize]) -> Vec<Path> {
    let mut nodes = path.nodes.clone();
    let mut cuts: Vec<usize> = at.to_vec();
    if path.closed {
        let Some(&first) = at.first() else { return vec![path.clone()] };
        let start = first.min(nodes.len());
        nodes.rotate_left(start);
        cuts = at.iter().map(|n| n.saturating_sub(first)).collect();
        let Some(mut end) = nodes.first().cloned() else { return vec![path.clone()] };
        if end.info.identifier.is_some() {
            end.info.identifier = None;
        }
        cuts.push(nodes.len());
        nodes.push(end);
    } else {
        cuts.insert(0, 0);
        cuts.push(nodes.len().saturating_sub(1));
    }
    let mut out: Vec<Path> = Vec::new();
    for ends in cuts.windows(2) {
        let &[from, to] = ends else { continue };
        let Some(run) = nodes.get(from..=to).filter(|run| run.len() > 1) else { continue };
        let mut piece = path.clone();
        piece.closed = false;
        piece.nodes = run.to_vec();
        if !out.is_empty() {
            if piece.info.identifier.is_some() {
                piece.info.identifier = None;
            }
            if let Some(first) = piece.nodes.first_mut().filter(|n| n.info.identifier.is_some()) {
                first.info.identifier = None;
            }
        }
        if let Some(first) = piece.nodes.first_mut() {
            first.kind = NodeKind::Line;
            (first.smooth, first.tangent) = (false, false);
        }
        if let Some(last) = piece.nodes.last_mut() {
            (last.smooth, last.tangent) = (false, false);
        }
        out.push(piece);
    }
    out
}

/// Makes the edit on one side of a layer. Returns the nodes on the line; of opened paths their new ends.
fn apply(
    parts: &mut LayerPartsMut,
    places: &BTreeMap<usize, Vec<Place>>,
    opens: bool,
    step: f64,
) -> std::result::Result<Vec<(usize, usize)>, String> {
    let mut picked = Vec::new();
    let mut shapes: Vec<Shape> = Vec::with_capacity(parts.shapes.len());
    for (i, shape) in std::mem::take(&mut *parts.shapes).into_iter().enumerate() {
        let (Shape::Path(old), Some(places)) = (&shape, places.get(&i)) else {
            shapes.push(shape);
            continue;
        };
        let mut path = tidy(old);
        let marks = Marks::of([old]);
        let nodes = split(&mut path, places, step)?;
        if !opens {
            marks.put(&mut path, step);
            picked.extend(nodes.iter().map(|&n| (shapes.len(), n)));
            shapes.push(Shape::Path(path));
            continue;
        }
        let (closed, pieces) = (path.closed, open(&path, &nodes));
        let last = pieces.len().saturating_sub(1);
        for (k, mut piece) in pieces.into_iter().enumerate() {
            marks.put(&mut piece, step);
            // The two ends an open path had are not new.
            if closed || k > 0 {
                picked.push((shapes.len(), 0));
            }
            if closed || k < last {
                picked.push((shapes.len(), piece.nodes.len().saturating_sub(1)));
            }
            shapes.push(Shape::Path(piece));
        }
    }
    *parts.shapes = shapes;
    Ok(picked)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;

    fn session(closed: bool, nodes: Value, curve: &str) -> Session {
        let mut s = Session::with_document();
        s.execute("path.addPath", &json!({"glyph": "A", "closed": closed, "nodes": nodes, "curve": curve})).unwrap();
        s
    }

    fn paths(s: &Session) -> Vec<Path> {
        let shapes = &s.font().unwrap().glyph("A").unwrap().layers[0].shapes;
        shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path.clone()) } else { None }).collect()
    }

    fn points(path: &Path) -> Vec<(f64, f64)> {
        path.nodes.iter().map(|n| (n.x, n.y)).collect()
    }

    fn square() -> Value {
        json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}, {"x": 0, "y": 100}])
    }

    #[test]
    fn a_path_crossed_once_opens_there_and_one_crossed_twice_falls_in_two() {
        let mut s = session(true, square(), "cubic");
        let out = s.execute("path.openAtLine", &json!({"glyph": "A", "from": [50, -20], "to": [50, 40]})).unwrap();
        let now = paths(&s);
        assert_eq!(now.len(), 1);
        assert!(!now[0].closed);
        assert_eq!(points(&now[0]), [(50.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0), (0.0, 0.0), (50.0, 0.0)]);
        assert_eq!(out["selection"]["points"], json!([[0, 0], [0, 5]]), "both new ends");

        let mut s = session(true, square(), "cubic");
        s.execute("path.openAtLine", &json!({"glyph": "A", "from": [50, -20], "to": [50, 120]})).unwrap();
        let now = paths(&s);
        assert_eq!(
            now.iter().map(points).collect::<Vec<_>>(),
            [vec![(50.0, 0.0), (100.0, 0.0), (100.0, 100.0), (50.0, 100.0)], vec![(50.0, 100.0), (0.0, 100.0), (0.0, 0.0), (50.0, 0.0)],]
        );
    }

    #[test]
    fn nodes_are_added_on_every_side_also_on_the_closing_one_and_twice_on_a_curve() {
        let mut s = session(true, square(), "cubic");
        let out = s.execute("path.addNodesAtLine", &json!({"glyph": "A", "from": [-20, 50], "to": [120, 50]})).unwrap();
        assert_eq!(points(&paths(&s)[0]), [(0.0, 0.0), (100.0, 0.0), (100.0, 50.0), (100.0, 100.0), (0.0, 100.0), (0.0, 50.0)]);
        assert_eq!(out["selection"]["points"], json!([[0, 2], [0, 5]]));
        // Where nodes are, none is added.
        let again = s.execute("path.addNodesAtLine", &json!({"glyph": "A", "from": [-20, 50], "to": [120, 50]})).unwrap();
        assert_eq!(again["changed"], json!(false));

        for (kind, curve) in [("curve", "cubic"), ("qcurve", "quadratic")] {
            let arch = json!([
                {"x": 0, "y": 0},
                {"x": 0, "y": 200, "type": "offcurve"}, {"x": 300, "y": 200, "type": "offcurve"}, {"x": 300, "y": 0, "type": kind},
            ]);
            let mut s = session(false, arch, curve);
            let out = s.execute("path.addNodesAtLine", &json!({"glyph": "A", "from": [-50, 100], "to": [350, 100]})).unwrap();
            let path = &paths(&s)[0];
            let picked = out["selection"]["points"].as_array().unwrap().clone();
            assert_eq!(picked.len(), 2, "{kind}");
            for at in picked {
                let node = &path.nodes[at[1].as_u64().unwrap() as usize];
                assert!(node.on_curve() && (node.y - 100.0).abs() <= 1.0, "{kind}: {node:?}");
            }
        }
    }

    #[test]
    fn a_line_that_crosses_nothing_makes_no_undo_step() {
        let mut s = session(true, square(), "cubic");
        let steps = |s: &Session| s.inspect()["documents"][0]["undo"].as_array().map_or(0, Vec::len);
        let before = steps(&s);
        let out = s.execute("path.openAtLine", &json!({"glyph": "A", "from": [200, 0], "to": [200, 90]})).unwrap();
        assert_eq!((&out["changed"], steps(&s)), (&json!(false), before));
        assert!(s.execute("path.openAtLine", &json!({"glyph": "A", "from": [200, 0]})).is_err());
    }
}
