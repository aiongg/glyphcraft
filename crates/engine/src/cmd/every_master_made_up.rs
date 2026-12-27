//! Fonts made up from a number, for the tests that search for a drawing on which a command for all masters goes wrong.
//!
//! A glyph is one skeleton, drawn in each layer a little apart. Each node has a name that is the same in all layers and stays
//! with it, so that a test knows which nodes belong together, whatever a command does to the lists.

use std::f64::consts::TAU;
use std::sync::Arc;

use glyphcraft_geom::{Point, Vec2};
use glyphcraft_model::corner::CornerHint;
use glyphcraft_model::{Alignment, Anchor, Axis, AxisRule, Component, Dimension, Font, Layer, Node, NodeKind, Path, PerAxis, Shape, Transform};

/// SplitMix64 (Vigna, public domain).
pub struct Rng(pub u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, count: usize) -> usize {
        (self.next() % count.max(1) as u64) as usize
    }

    pub fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }

    /// A whole number from `-by` to `by`.
    fn off(&mut self, by: usize) -> f64 {
        self.below(2 * by + 1) as f64 - by as f64
    }

    pub fn pick<T: Clone>(&mut self, list: &[T]) -> Option<T> {
        list.get(self.below(list.len())).cloned()
    }
}

/// How far a node of one layer may be from the same node of another, at most, along each axis.
const APART: usize = 10;
/// How far one node of a path is pushed down in some layers, so that another one is the lowest there.
const PUSHED: f64 = 35.0;

/// The masters of the made-up fonts, on a weight axis at 100, 200 and 300.
pub const MASTERS: [&str; 3] = ["m01", "m02", "m03"];

/// A font with the first `count` of [`MASTERS`], and what the drawings are made with: bases of components, a corner, a cap, a segment
/// and a brush.
pub fn blank(count: usize) -> Arc<Font> {
    let mut font = Font::new("Made up");
    font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
    let first = font.default_master().unwrap().clone();
    let master = |(nth, id): (usize, &&str)| {
        let mut master = first.clone();
        (master.id, master.name, master.location) =
            (id.to_string(), ["Regular", "Bold", "Black"][nth].into(), PerAxis::as_read(vec![100.0 * (nth + 1) as f64]));
        master
    };
    *Arc::make_mut(&mut font.masters) = MASTERS.iter().take(count).enumerate().map(master).collect();
    with_parts(&mut font);
    Arc::new(font)
}

fn with_parts(font: &mut Font) {
    let lines = |closed: bool, points: &[(f64, f64)]| Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect());
    let component = |name: &str| Shape::Component(Component::new(name, 5.0, 0.0));
    let ends = vec![Anchor::new("start", 0.0, 0.0), Anchor::new("end", 100.0, 0.0)];
    let parts: [(&str, Vec<Shape>, Vec<Anchor>); 11] = [
        ("part", vec![Shape::Path(lines(true, &[(0.0, 0.0), (90.0, 0.0), (90.0, 120.0), (0.0, 120.0)]))], vec![Anchor::new("top", 45.0, 120.0)]),
        ("nested", vec![component("part")], Vec::new()),
        ("composed", vec![component("part"), component("nested")], Vec::new()),
        ("_corner.one", vec![Shape::Path(lines(false, &[(0.0, 20.0), (-20.0, 20.0), (-20.0, 0.0), (10.0, 0.0)]))], Vec::new()),
        ("_corner.two", vec![Shape::Path(lines(false, &[(0.0, 10.0), (-10.0, 10.0), (-10.0, 0.0), (5.0, 0.0)]))], Vec::new()),
        ("_cap.one", vec![Shape::Path(lines(false, &[(0.0, 0.0), (50.0, -30.0), (100.0, 0.0)]))], Vec::new()),
        ("_cap.two", vec![Shape::Path(lines(false, &[(0.0, 0.0), (50.0, -10.0), (100.0, 0.0)]))], Vec::new()),
        ("_segment.one", vec![Shape::Path(lines(false, &[(0.0, 0.0), (50.0, 15.0), (100.0, 0.0)]))], ends.clone()),
        ("_segment.two", vec![Shape::Path(lines(false, &[(0.0, 0.0), (50.0, 5.0), (100.0, 0.0)]))], ends.clone()),
        ("_brush.two", vec![Shape::Path(lines(true, &[(0.0, -8.0), (100.0, -8.0), (100.0, 8.0), (0.0, 8.0)]))], ends.clone()),
        ("_brush.one", vec![Shape::Path(lines(true, &[(0.0, -5.0), (100.0, -5.0), (100.0, 5.0), (0.0, 5.0)]))], ends),
    ];
    for (name, shapes, anchors) in parts {
        font.add_glyph(name, Vec::new(), 300.0).unwrap();
        for (nth, layer) in font.glyph_mut(name).unwrap().layers.iter_mut().enumerate() {
            (layer.shapes, layer.anchors) = (shapes.clone(), anchors.clone());
            // The masters differ in the parts too.
            for shape in &mut layer.shapes {
                if let Shape::Path(path) = shape {
                    path.nodes.iter_mut().filter(|node| node.x > 0.0 && !name.starts_with('_')).for_each(|node| node.x += 10.0 * nth as f64);
                }
            }
        }
    }
}

/// An upright stem in each of `count` layers.
fn bars(rng: &mut Rng, name: &str, middle: Point, count: usize) -> Vec<Path> {
    // Some cross themselves: which way round such a path runs is not to be told from its area.
    let top = if rng.one_in(3) { -1.0 } else { 1.0 };
    let corners = [(-1.0, -1.0), (1.0, -1.0), (top, 1.0), (-top, 1.0)];
    let first = rng.below(4);
    let mut drawn = || {
        let node = |(at, (x, y)): (usize, (f64, f64))| {
            let mut node = Node::new(middle.x + x * 45.0 + rng.off(5), middle.y + y * 190.0 + rng.off(5), NodeKind::Line);
            node.info.name = Some(format!("{name}n{at}"));
            node
        };
        let mut nodes: Vec<Node> = corners.into_iter().enumerate().map(node).collect();
        nodes.rotate_left(first);
        Path::new(true, nodes)
    };
    (0..count).map(|_| drawn()).collect()
}

/// The outline of `path` in each of `count` layers: nodes round a middle, in order of their angles.
fn paths(rng: &mut Rng, name: &str, middle: Point, radius: f64, count: usize) -> Vec<Path> {
    if rng.one_in(8) {
        return bars(rng, name, middle, count);
    }
    let sides = 3 + rng.below(6);
    let (turn, from) = (TAU / sides as f64, rng.below(628) as f64 / 100.0);
    let round: Vec<(f64, f64, bool)> =
        (0..sides).map(|k| (from + turn * k as f64, radius * (0.8 + 0.02 * rng.below(11) as f64), rng.one_in(2))).collect();
    let closed = !rng.one_in(6);
    // The handles of a curve stand on two sides of the line between its ends.
    let bent = rng.one_in(4);
    let handle_first = rng.one_in(8).then(|| rng.below(count));
    let drawn = |(nth, rng): (usize, &mut Rng)| {
        let node = |&(angle, r, _): &(f64, f64, bool)| {
            Point::new((middle.x + r * angle.cos()).round() + rng.off(APART), (middle.y + r * angle.sin()).round() + rng.off(APART))
        };
        let mut on: Vec<Point> = round.iter().map(node).collect();
        if rng.one_in(2) {
            let pushed = rng.below(sides);
            on[pushed].y -= PUSHED;
        }
        let named = |at: Point, kind: NodeKind, name: String| {
            let mut node = Node::new(at.x, at.y, kind);
            node.info.name = Some(name);
            node
        };
        let mut nodes = Vec::new();
        let mut first = 0;
        for (k, (to, (.., curve))) in on.iter().zip(&round).enumerate() {
            let curve = *curve && (closed || k > 0);
            if curve {
                let before = on[(k + sides - 1) % sides];
                for (side, part) in [("a", 1.0 / 3.0), ("b", 2.0 / 3.0)] {
                    let at = before.lerp(*to, part);
                    let out = (at - middle) * if bent && side == "b" { -0.3 } else { 0.2 };
                    nodes.push(named((at + out).round(), NodeKind::OffCurve, format!("{name}h{k}{side}")));
                }
            }
            if k == 0 {
                first = nodes.len();
            }
            nodes.push(named(*to, if curve { NodeKind::Curve } else { NodeKind::Line }, format!("{name}n{k}")));
        }
        // The list begins at the start node, but for a few that begin with its handles.
        if handle_first != Some(nth) {
            nodes.rotate_left(first);
        }
        Path::new(closed, nodes)
    };
    (0..count).map(|nth| drawn((nth, &mut *rng))).collect()
}

/// The shapes of a glyph in each of `count` layers, one skeleton for all of them.
fn drawings(rng: &mut Rng, count: usize) -> Vec<Vec<Shape>> {
    let mut out = vec![Vec::new(); count];
    let mut last: Option<(Point, f64)> = None;
    for at in 0..=rng.below(4) {
        let apart = Point::new(450.0 * at as f64, 200.0 + rng.off(80));
        if at > 0 && rng.one_in(3) {
            let base = rng.pick(&["part", "nested", "composed"]).unwrap();
            let flipped = rng.one_in(4);
            for shapes in &mut out {
                let mut component = Component::new(base, 0.0, 0.0);
                let pos = (apart.x + rng.off(APART), apart.y + rng.off(APART));
                component.transform = Transform::Decomposed { pos, scale: (if flipped { -1.0 } else { 1.0 }, 1.0), angle: 0.0, slant: (0.0, 0.0) };
                component.info.alignment = Alignment::Disabled;
                component.info.identifier = Some(format!("s{at}"));
                shapes.push(Shape::Component(component));
            }
            continue;
        }
        // A counter in the path before, one that lies over it, or one by itself.
        let (middle, radius, hole) = match (last, rng.below(3)) {
            (Some((middle, radius)), 0) if radius > 150.0 => (middle, radius * 0.45, true),
            (Some((middle, radius)), 1) => (middle + Vec2::new(radius, 30.0), radius, false),
            _ => (apart, 160.0 + rng.below(40) as f64, false),
        };
        last = Some((middle, radius));
        for (shapes, mut path) in out.iter_mut().zip(paths(rng, &format!("s{at}"), middle, radius, count)) {
            if hole {
                path.reverse();
            }
            if !path.closed {
                path.info.attrs.stroke_width = Some(Dimension::Number(20.0));
            }
            shapes.push(Shape::Path(path));
        }
    }
    if rng.one_in(10) {
        // Two that are alike.
        for shapes in &mut out {
            let first = shapes[0].clone();
            shapes.push(first);
        }
    }
    out
}

/// Fills the glyph `name` with layers made up with `rng`, and gives the ids of those that are a source.
fn fill(rng: &mut Rng, font: &mut Font, name: &str) {
    let mut layers: Vec<Layer> = MASTERS.iter().take(font.masters.len()).map(|id| Layer::new(*id, 600.0)).collect();
    let more = |id: &str, master: &str| {
        let mut layer = Layer::new(id, 600.0);
        layer.master = master.into();
        layer
    };
    if rng.one_in(3) {
        let mut between = more("between", "m01");
        between.info.attrs.coordinates = glyphcraft_model::PerAxis::as_read(vec![Some(150.0)]);
        layers.push(between);
    }
    if rng.one_in(4) {
        for (id, master) in [("other1", "m01"), ("other2", "m02")] {
            let mut other = more(id, master);
            other.info.attrs.axis_rules = glyphcraft_model::PerAxis::as_read(vec![AxisRule { min: Some(180.0), max: None }]);
            layers.push(other);
        }
    }
    if rng.one_in(5) {
        layers.push(more("kept", "m01"));
    }
    let count = layers.len();
    let anchors: Vec<&str> = ["top", "bottom", "extra"].into_iter().filter(|_| rng.one_in(2)).collect();
    let corners: Vec<usize> = if rng.one_in(4) { (0..=rng.below(3)).collect() } else { Vec::new() };
    let locks = rng.one_in(3);
    let turned = rng.one_in(2);
    for (layer, shapes) in layers.iter_mut().zip(drawings(rng, count)) {
        layer.shapes = shapes;
        for (at, anchor) in anchors.iter().enumerate() {
            if !rng.one_in(10) {
                layer.anchors.push(Anchor::new(*anchor, 200.0 + rng.off(APART), 300.0 * at as f64 + rng.off(APART)));
            }
        }
        if let Some(Shape::Path(path)) = layer.shapes.first() {
            let on: Vec<usize> = (0..path.nodes.len()).filter(|at| path.nodes[*at].on_curve()).collect();
            let at = corners.iter().filter_map(|nth| on.get(*nth));
            layer.info.hints.extend(at.map(|node| CornerHint::new("_corner.one", 0, *node).to_hint()));
        }
        for shape in &mut layer.shapes {
            let lock = locks && rng.one_in(5);
            match shape {
                Shape::Path(path) => {
                    path.info.locked = lock;
                    if turned && rng.one_in(3) {
                        path.reverse();
                    }
                }
                Shape::Component(component) => component.info.locked = lock,
                _ => {}
            }
        }
    }
    // One layer that is built differently, in some of the glyphs.
    let odd = rng.below(count);
    let shapes = &mut layers[odd].shapes;
    match rng.below(20) {
        0 => shapes.clear(),
        1 => _ = shapes.pop(),
        6 | 7 => {
            // The other way round, and begun at another node.
            if let Some(Shape::Path(path)) = shapes.first_mut().filter(|shape| matches!(shape, Shape::Path(path) if path.closed)) {
                path.reverse();
                let on: Vec<usize> = (0..path.nodes.len()).filter(|at| path.nodes[*at].on_curve()).collect();
                path.nodes.rotate_left(rng.pick(&on).unwrap_or(0));
            }
        }
        8 | 9 => {
            // Wide, and at another place.
            let at = |x: f64| (x * 1.8 + 90.0).round();
            for shape in shapes {
                match shape {
                    Shape::Path(path) => path.nodes.iter_mut().for_each(|node| node.x = at(node.x)),
                    Shape::Component(component) => {
                        if let Transform::Decomposed { pos, .. } = &mut component.transform {
                            pos.0 = at(pos.0);
                        }
                    }
                    _ => {}
                }
            }
        }
        2 => {
            if let Some(Shape::Path(path)) = shapes.first_mut() {
                let on: Vec<usize> = (1..path.nodes.len()).filter(|at| path.nodes[*at].on_curve()).collect();
                if let (true, Some(at)) = (path.closed, rng.pick(&on)) {
                    path.nodes.rotate_left(at);
                }
            }
        }
        3 => {
            if let Some(Shape::Path(path)) = shapes.first_mut() {
                let start = path.start();
                let mut node = path.nodes[start].clone();
                (node.x, node.y, node.kind) = (node.x + 7.0, node.y + 7.0, NodeKind::Line);
                node.info.name = Some("more".into());
                path.nodes.insert(start + 1, node);
            }
        }
        4 => _ = layers.remove(odd),
        _ => {}
    }
    let mut glyph = font.glyph_mut(name).unwrap();
    glyph.layers = layers;
    glyph.info.locked = rng.one_in(25);
}

/// `blank`, which has two or three masters and the parts, with one to three glyphs made up with `rng`, and their names.
pub fn font(rng: &mut Rng, blank: &Arc<Font>) -> (Font, Vec<String>) {
    let mut font = Font::clone(blank);
    let names: Vec<String> = ["n", "o", "p"].iter().take(if rng.one_in(3) { 3 } else { 1 }).map(|name| name.to_string()).collect();
    for name in &names {
        if font.glyph(name).is_none() {
            font.add_glyph(name, Vec::new(), 600.0).unwrap();
        }
        fill(rng, &mut font, name);
    }
    (font, names)
}
