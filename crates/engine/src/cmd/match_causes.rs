//! Why the drawings of a glyph don't match: one cause for each drawing that differs, for every place that names it
//! (`causes` in the reply of `interpolation.checkCompatibility`).
//!
//! The comparison node by node says "other kinds of nodes" of a path that only begins elsewhere or runs the other way.
//! Here whole shapes are compared, one [`Kind`] after the other, over all drawings of the glyph at once: the drawing that
//! differs from most of the others is at fault. The way a path runs is read from its area.
//!
//! A repair is given only where it was tried and settles that cause without a new drawing. Its steps name the drawing they
//! change and carry `matchLayers: false`, for a window that sends other changes to every master.

use std::cmp::Reverse;

use glyphcraft_audit::{Leaders, StartPoint};
use glyphcraft_components::align;
use glyphcraft_geom::{PathEl, Shape as _};
use glyphcraft_interp::compat::{Crossing, Mismatch, MismatchKind};
use glyphcraft_interp::instance::is_drawn;
use glyphcraft_model::{Font, Glyph, Layer, NodeKind, Path, Shape};
use serde_json::{Map, Value, json};

use super::layer_display::resolved;
use super::match_masters::{compatible, match_layer};

/// A closed path with less area than this, in square units, runs neither way.
const MIN_AREA: f64 = 1.0;

/// What differs, in the order in which it is said and repaired.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// Nothing is drawn.
    Empty,
    /// Paths here, components there.
    Kinds,
    /// Other components, or another number of them.
    Components,
    /// Another number of paths.
    Paths,
    /// The same shapes in another order.
    Order,
    /// A path with another number of nodes.
    Nodes,
    /// As many nodes, some of another kind: a line against a curve, or an open path against a closed one.
    Types,
    /// A path runs the other way.
    Direction,
    /// A path begins at another node.
    Start,
    /// Other anchors.
    Anchors,
    /// What the comparison says, for the rest.
    Other,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Empty => "empty",
            Kind::Kinds => "kinds",
            Kind::Components => "components",
            Kind::Paths => "paths",
            Kind::Order => "order",
            Kind::Nodes => "nodes",
            Kind::Types => "types",
            Kind::Direction => "direction",
            Kind::Start => "start",
            Kind::Anchors => "anchors",
            Kind::Other => "other",
        }
    }
}

/// A drawing that differs from another, and whether most of the drawings are like that other one.
#[derive(Clone, Copy)]
struct Apart<'a> {
    layer: &'a Layer,
    against: &'a Layer,
    majority: bool,
}

/// What the other comparisons found of the glyph.
pub(super) struct Told<'a> {
    pub starts: &'a [StartPoint],
    pub crossings: &'a [Crossing],
    pub mismatches: &'a [Mismatch],
}

/// The causes of `glyph`, the one to show and to repair first at the front; none when its drawings match.
pub(super) fn causes(font: &Font, leaders: &Leaders<'_>, glyph: &Glyph, told: &Told<'_>) -> Vec<Value> {
    let mut found: Vec<(Kind, Value)> = Vec::new();
    for group in groups(leaders, glyph) {
        of_group(font, glyph, group, told, &mut found);
    }
    // A cause that keeps the glyph from being calculated comes before one that does not.
    found.sort_by_key(|(kind, value)| (Reverse(value.get("stops") == Some(&Value::Bool(true))), *kind));
    let anchors = |kind: &MismatchKind| matches!(kind, MismatchKind::AnchorCount { .. } | MismatchKind::AnchorName { .. });
    for m in told.mismatches {
        let own = |id: &str| glyph.layers.iter().find(|l| l.id == id);
        let (Some(against), Some(layer)) = (own(&m.layer_a), own(&m.layer_b)) else { continue };
        let is = |key: &str, id: &str| found.iter().any(|(_, v)| v.get(key).and_then(Value::as_str) == Some(id));
        let named = is("layer", &layer.id) || is("layer", &against.id);
        let (kind, name) = match &m.kind {
            MismatchKind::AnchorName { name } => (Kind::Anchors, Some(name.clone())),
            kind if anchors(kind) => (Kind::Anchors, None),
            // Said already in better words.
            _ if named => continue,
            _ => (Kind::Other, None),
        };
        let mut value = written(font, glyph, kind, Apart { layer, against, majority: false }, Extra { name, ..Extra::default() });
        if let Some(value) = value.as_object_mut() {
            value.insert("stops".into(), json!(kind == Kind::Other));
            value.insert("message".into(), json!(m.to_string()));
        }
        found.push((kind, value));
    }
    found.into_iter().map(|(_, value)| value).collect()
}

/// The master and intermediate layers of `glyph` that are compared with each other, the one the others follow first.
fn groups<'a>(leaders: &'a Leaders<'_>, glyph: &'a Glyph) -> Vec<Vec<&'a Layer>> {
    let mut out: Vec<Vec<&Layer>> = Vec::new();
    for (layer, lead) in leaders.of(glyph) {
        match out.iter_mut().find(|group| group.first().is_some_and(|first| first.id == lead.id)) {
            Some(group) => group.push(layer),
            None => out.push(vec![lead, layer]),
        }
    }
    out
}

/// The layers whose `key` differs from the one that most of `layers` have. Of several that are as frequent the first counts.
fn apart<'a, K: PartialEq>(layers: &[&'a Layer], key: impl Fn(&Layer) -> K) -> Vec<Apart<'a>> {
    let keys: Vec<K> = layers.iter().map(|layer| key(layer)).collect();
    let mut most: Option<(usize, usize)> = None;
    for (i, key) in keys.iter().enumerate() {
        let count = keys.iter().filter(|other| *other == key).count();
        if most.is_none_or(|(_, best)| count > best) {
            most = Some((i, count));
        }
    }
    let Some((rest, count)) = most else { return Vec::new() };
    let (Some(&against), Some(usual)) = (layers.get(rest), keys.get(rest)) else { return Vec::new() };
    let majority = count * 2 > layers.len();
    layers.iter().zip(&keys).filter(|(_, key)| *key != usual).map(|(&layer, _)| Apart { layer, against, majority }).collect()
}

/// What a comparison of each layer with the first one found (`pairs`: the layer, and what it found there). Where all the
/// others differ from the first, the first is the one at fault.
fn voted<'a, T: Copy>(layers: &[&'a Layer], pairs: &[(&'a Layer, &'a Layer, T)]) -> Vec<(Apart<'a>, T)> {
    let all = pairs.len() > 1 && pairs.len() + 1 == layers.len();
    if let Some(&(other, lead, what)) = pairs.first().filter(|(_, lead, _)| all && pairs.iter().all(|(_, l, _)| l.id == lead.id)) {
        return vec![(Apart { layer: lead, against: other, majority: true }, what)];
    }
    let majority = (layers.len() - pairs.len().min(layers.len())) * 2 > layers.len();
    pairs.iter().map(|&(layer, against, what)| (Apart { layer, against, majority }, what)).collect()
}

fn paths(layer: &Layer) -> impl Iterator<Item = (usize, &Path)> {
    layer.shapes.iter().enumerate().filter_map(|(i, shape)| if let Shape::Path(path) = shape { Some((i, path)) } else { None })
}

fn parts(layer: &Layer) -> Vec<&str> {
    let mut out: Vec<&str> =
        layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.as_str()) } else { None }).collect();
    out.sort_unstable();
    out
}

/// A path as a whole: whether it is closed, its nodes, and how many of them are lines, curves, quadratic curves, handles.
type Built = (bool, usize, [usize; 4]);

fn built(path: &Path) -> Built {
    let mut kinds = [0usize; 4];
    for node in path.from_start().skip(usize::from(!path.closed)) {
        let [line, curve, quadratic, handle] = &mut kinds;
        *match node.kind {
            NodeKind::Line => line,
            NodeKind::Curve => curve,
            NodeKind::QCurve => quadratic,
            NodeKind::OffCurve => handle,
        } += 1;
    }
    (path.closed, path.nodes.len(), kinds)
}

/// Whether the path runs counter-clockwise; `None` for one that encloses nothing.
fn counter_clockwise(path: &Path) -> Option<bool> {
    let area = path.closed.then(|| path.to_bez().ok()).flatten()?.area();
    (area.is_finite() && area.abs() >= MIN_AREA).then_some(area > 0.0)
}

/// The shape of `layer` where `of` differs from the path at the same place in `against`.
fn first_apart<K: PartialEq>(layer: &Layer, against: &Layer, of: impl Fn(&Path) -> K) -> Option<usize> {
    paths(layer).zip(paths(against)).find(|((_, a), (_, b))| of(a) != of(b)).map(|((shape, _), _)| shape)
}

/// What an entry says beside its cause and the two drawings.
#[derive(Default)]
struct Extra {
    shape: Option<usize>,
    /// How many paths, components or nodes there are, and how many in the others.
    counts: Option<(usize, usize)>,
    /// A component or an anchor.
    name: Option<String>,
    /// The order in which the shapes of the layer match, where only that is wrong.
    order: Option<Vec<usize>>,
}

fn of_group<'a>(font: &Font, glyph: &'a Glyph, group: Vec<&'a Layer>, told: &Told<'_>, out: &mut Vec<(Kind, Value)>) {
    // A drawing is looked at until something is found: what comes after can only be told once that is repaired.
    let mut left = group;
    let mut add = |left: &mut Vec<&'a Layer>, kind: Kind, found: Vec<(Apart<'a>, Extra)>| {
        left.retain(|layer| !found.iter().any(|(apart, _)| apart.layer.id == layer.id));
        out.extend(found.into_iter().map(|(apart, extra)| (kind, written(font, glyph, kind, apart, extra))));
    };

    if let Some(against) = left.iter().copied().find(|layer| is_drawn(layer)) {
        let empty = left.iter().copied().filter(|layer| !is_drawn(layer)).map(|layer| (Apart { layer, against, majority: true }, Extra::default()));
        let empty = empty.collect();
        add(&mut left, Kind::Empty, empty);
    } else {
        return;
    }

    let only_parts = |layer: &Layer| paths(layer).next().is_none();
    let pure: Vec<&Layer> = left.iter().copied().filter(|layer| only_parts(layer) || parts(layer).is_empty()).collect();
    let kinds = apart(&pure, only_parts).into_iter().map(|apart| (apart, Extra::default())).collect();
    add(&mut left, Kind::Kinds, kinds);

    let owned = |layer: &Layer| parts(layer).into_iter().map(str::to_string).collect::<Vec<_>>();
    let found = apart(&left, owned).into_iter().map(|apart| {
        let (own, others) = (parts(apart.layer), parts(apart.against));
        let name = lacks(&own, &others).or_else(|| lacks(&others, &own)).map(str::to_string);
        (apart, Extra { counts: Some((own.len(), others.len())), name, ..Extra::default() })
    });
    let found = found.collect();
    add(&mut left, Kind::Components, found);

    let count = |layer: &Layer| paths(layer).count();
    let found =
        apart(&left, count).into_iter().map(|apart| (apart, Extra { counts: Some((count(apart.layer), count(apart.against))), ..Extra::default() }));
    let found = found.collect();
    add(&mut left, Kind::Paths, found);

    // Which shapes there are, before the order they stand in.
    let nodes = |layer: &Layer| {
        let mut out: Vec<usize> = paths(layer).map(|(_, path)| path.nodes.len()).collect();
        out.sort_unstable();
        out
    };
    let found = apart(&left, nodes).into_iter().map(|apart| {
        let shape = first_apart(apart.layer, apart.against, |path| path.nodes.len());
        let counts = paths(apart.layer).zip(paths(apart.against)).map(|((_, a), (_, b))| (a.nodes.len(), b.nodes.len())).find(|(a, b)| a != b);
        (apart, Extra { shape, counts, ..Extra::default() })
    });
    let found = found.collect();
    add(&mut left, Kind::Nodes, found);

    let all_built = |layer: &Layer| {
        let mut out: Vec<Built> = paths(layer).map(|(_, path)| built(path)).collect();
        out.sort_unstable();
        out
    };
    let types = |apart: Apart<'a>| (apart, Extra { shape: first_apart(apart.layer, apart.against, built), ..Extra::default() });
    let found = apart(&left, all_built).into_iter().map(types).collect();
    add(&mut left, Kind::Types, found);

    let in_order = |layer: &Layer| -> Vec<(Option<Built>, Option<String>)> {
        let one = |shape: &Shape| match shape {
            Shape::Path(path) => Some((Some(built(path)), None)),
            Shape::Component(c) => Some((None, Some(c.glyph.clone()))),
            _ => None,
        };
        layer.shapes.iter().filter_map(one).collect()
    };
    let found = apart(&left, in_order).into_iter().map(|apart| (apart, Extra::default())).collect();
    add(&mut left, Kind::Order, found);
    // Shapes that are built alike and stand crosswise.
    let own = |left: &[&'a Layer], id: &str| left.iter().copied().find(|layer| layer.id == id);
    let pairs: Vec<_> =
        told.crossings.iter().filter_map(|c| Some((own(&left, &c.layer_b)?, own(&left, &c.layer_a)?, (c.shape_b, c.order.as_slice())))).collect();
    let crossed = |(apart, (shape, order)): (Apart<'a>, (usize, &[usize]))| {
        // The order was found for the layer that was compared, not for the one it was compared with.
        let own = pairs.iter().any(|(layer, ..)| layer.id == apart.layer.id);
        (apart, Extra { shape: own.then_some(shape), order: own.then(|| order.to_vec()), ..Extra::default() })
    };
    let found = voted(&left, &pairs).into_iter().map(crossed).collect();
    add(&mut left, Kind::Order, found);

    let ways = |layer: &Layer| paths(layer).map(|(_, path)| counter_clockwise(path)).collect::<Vec<_>>();
    let found = apart(&left, ways).into_iter().map(|apart| {
        let shape = first_apart(apart.layer, apart.against, counter_clockwise);
        (apart, Extra { shape, ..Extra::default() })
    });
    let found = found.collect();
    add(&mut left, Kind::Direction, found);

    // The kinds of the nodes, one after the other from where the path begins.
    let sequence = |path: &Path| path.from_start().map(|node| node.kind).collect::<Vec<_>>();
    let sequences = |layer: &Layer| paths(layer).map(|(_, path)| sequence(path)).collect::<Vec<_>>();
    let (begin, differ): (Vec<_>, Vec<_>) = apart(&left, sequences)
        .into_iter()
        .map(|apart| (apart, Extra { shape: first_apart(apart.layer, apart.against, sequence), ..Extra::default() }))
        .partition(|(apart, _)| paths(apart.layer).zip(paths(apart.against)).all(|((_, a), (_, b))| turned(&sequence(a), &sequence(b))));
    add(&mut left, Kind::Types, differ);
    add(&mut left, Kind::Start, begin);
    let mut pairs: Vec<(&Layer, &Layer, usize)> = Vec::new();
    for start in told.starts.iter().filter(|start| !start.reverse && start.node.is_some()) {
        if let (Some(layer), Some(against)) = (own(&left, &start.layer_b), own(&left, &start.layer_a))
            && !pairs.iter().any(|(l, ..)| l.id == layer.id)
        {
            pairs.push((layer, against, start.shape));
        }
    }
    let found = voted(&left, &pairs).into_iter().map(|(apart, shape)| (apart, Extra { shape: Some(shape), ..Extra::default() })).collect();
    add(&mut left, Kind::Start, found);
}

/// Whether `b` is `a` begun at another place.
fn turned(a: &[NodeKind], b: &[NodeKind]) -> bool {
    // As many places as the audit tries for a start.
    const MOST: usize = 2_000;
    a.len() == b.len() && a.len() <= MOST && (a.is_empty() || (0..a.len()).any(|by| a.iter().cycle().skip(by).zip(b).all(|(a, b)| a == b)))
}

/// The first of `others` that `own` has fewer of; both are sorted.
fn lacks<'s>(own: &[&'s str], others: &[&'s str]) -> Option<&'s str> {
    let count = |list: &[&str], name: &str| list.iter().filter(|n| **n == name).count();
    others.iter().copied().find(|name| count(own, name) < count(others, name))
}

fn written(font: &Font, glyph: &Glyph, kind: Kind, apart: Apart<'_>, extra: Extra) -> Value {
    let Apart { layer, against, majority } = apart;
    let mut out = Map::new();
    out.insert("cause".into(), json!(kind.name()));
    out.insert("layer".into(), json!(layer.id));
    out.insert("against".into(), json!(against.id));
    out.insert("majority".into(), json!(majority));
    out.insert("stops".into(), json!(!compatible(against, layer)));
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            out.insert(key.into(), value);
        }
    };
    put("shape", extra.shape.map(|shape| json!(shape)));
    put("count", extra.counts.map(|(own, _)| json!(own)));
    put("others", extra.counts.map(|(_, others)| json!(others)));
    put("name", extra.name.map(|name| json!(name)));
    if let Some(shape) = extra.shape.filter(|_| kind == Kind::Start) {
        let nth = paths(layer).position(|(own, _)| own == shape);
        put("begin", nth.and_then(|nth| begin(layer, against, nth)).map(|node| json!(node)));
        if !majority {
            put("beginAgainst", nth.and_then(|nth| begin(against, layer, nth)).map(|node| json!(node)));
        }
    }
    if glyph.info.locked {
        return Value::Object(out);
    }
    let ordered = extra.order.map(|order| vec![step("glyph.setShapeOrder", json!({ "glyph": glyph.name, "layer": layer.id, "order": order }))]);
    put("repair", ordered.or_else(|| repair(font, glyph, kind, layer, against)).map(Value::Array));
    if !majority {
        put("repairAgainst", repair(font, glyph, kind, against, layer).map(Value::Array));
    }
    Value::Object(out)
}

/// The node of path `nth` of `layer` at which that path begins in `against`.
fn begin(layer: &Layer, against: &Layer, nth: usize) -> Option<usize> {
    let there = Layer { shapes: match_layer(against, layer).ok()??, ..layer.clone() };
    let (now, then) = (paths(layer).nth(nth)?.1, paths(&there).nth(nth)?.1);
    let start = then.nodes.get(then.start())?;
    now.nodes.iter().position(|node| node.on_curve() && (node.x, node.y) == (start.x, start.y))
}

fn step(command: &str, mut params: Value) -> Value {
    if let Some(params) = params.as_object_mut() {
        params.insert("matchLayers".into(), json!(false));
    }
    json!({ "command": command, "params": params })
}

/// The steps that make `layer` like `against` where the cause is `kind`; `None` where somebody has to draw, or where it is
/// not certain.
fn repair(font: &Font, glyph: &Glyph, kind: Kind, layer: &Layer, against: &Layer) -> Option<Vec<Value>> {
    let name = glyph.name.as_str();
    match kind {
        Kind::Empty if !is_drawn(layer) => {
            Some(vec![step("edit.copyLayerToLayer", json!({ "glyphs": [name], "from": against.id, "to": layer.id, "mode": "replace" }))])
        }
        Kind::Kinds => {
            // Both ways the components become paths; that helps only when these are built like the paths of the others.
            let drawn = |layer: &Layer| subpaths(font, layer);
            if drawn(layer) != drawn(against) {
                return None;
            }
            let of_parts =
                glyph.layers.iter().filter(|l| l.is_master_layer() || !l.info.attrs.coordinates.is_empty()).filter(|l| !parts(l).is_empty());
            Some(of_parts.map(|l| step("glyph.decomposeGlyph", json!({ "glyph": name, "layer": l.id }))).collect())
        }
        Kind::Components => {
            let (own, others) = (parts(layer), parts(against));
            let one = lacks(&own, &others).filter(|_| own.len() + 1 == others.len() && lacks(&others, &own).is_none())?;
            // Only a component that is put into its place by itself comes to stand where it belongs.
            let aligned = align::aligned_components(font, against);
            let is = |i: &usize| matches!(against.shapes.get(*i), Some(Shape::Component(c)) if c.glyph == one);
            aligned
                .iter()
                .any(|(i, _)| is(i))
                .then(|| vec![step("glyph.addComponent", json!({ "glyph": name, "layer": layer.id, "component": one }))])
        }
        Kind::Order | Kind::Direction | Kind::Start | Kind::Types => {
            let shapes = match_layer(against, layer).ok()??;
            let there = Layer { shapes, ..layer.clone() };
            let params = json!({ "glyph": name, "reference": against.id, "layers": [layer.id], "strong": true });
            compatible(against, &there).then(|| vec![step("glyph.matchMasters", params)])
        }
        _ => None,
    }
}

/// The pieces of each contour that `layer` draws, components resolved, by their kinds: lines, quadratic and cubic curves.
fn subpaths(font: &Font, layer: &Layer) -> Vec<[usize; 3]> {
    let mut out: Vec<[usize; 3]> = Vec::new();
    for element in resolved(font, &layer.shapes, &layer.master).elements() {
        if matches!(element, PathEl::MoveTo(_)) {
            out.push([0; 3]);
        }
        let Some([lines, quads, curves]) = out.last_mut() else { continue };
        match element {
            PathEl::LineTo(_) => *lines += 1,
            PathEl::QuadTo(..) => *quads += 1,
            PathEl::CurveTo(..) => *curves += 1,
            PathEl::MoveTo(_) | PathEl::ClosePath => {}
        }
    }
    out.sort_unstable();
    out
}
