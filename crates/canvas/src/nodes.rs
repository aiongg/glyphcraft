//! Nodes and handles of the open letter. While the letter is small on the screen its nodes are dots and only the handles
//! of a selected node show; larger, every handle does. What is not drawn can't be clicked (`ToolSession::set_little_room`).

use std::collections::BTreeSet;

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use glyphcraft_geom::{NodeType, segments};
use glyphcraft_kit::engine::model::{Layer, Path, Shape as Part};
use glyphcraft_kit::{Look, size};
use glyphcraft_tools::Selection;
use glyphcraft_tools::apart::hidden_handles;

/// The nodes grow with the letter, from the first size of the em to the second.
const GROW: (f64, f64) = (120.0, 700.0);
/// Half the side of a node, small and full-grown; a handle is a little smaller.
const NODE: (f32, f32) = (1.6, 3.5);
const HANDLE: f32 = 0.75;
/// How much a selected node is larger.
const CHOSEN: f32 = 1.15;
/// Under this height of the em the nodes are dots; above it marks with an edge.
const DOTS: f64 = 150.0;

/// The nodes that lie on one of `heights`, each on a pale diamond, and those within one of `bands`, on a pale circle.
pub(crate) fn touching(
    layer: &Layer,
    (heights, bands): (&[f64], &[(f64, f64)]),
    em: f64,
    look: &Look,
    at: &dyn Fn(f64, f64) -> Pos2,
    clip: Rect,
) -> Vec<Shape> {
    if em < DOTS {
        return Vec::new();
    }
    let half = size(em) * look.drawn.nodes * 3.2;
    let color = look.hand.gamma_multiply(0.45);
    let paths = layer.shapes.iter().filter_map(|shape| if let Part::Path(path) = shape { Some(path) } else { None });
    let nodes = paths.flat_map(|path| &path.nodes).filter(|node| node.on_curve());
    let mark = |node: &glyphcraft_kit::engine::model::Node| {
        let place = at(node.x, node.y);
        if !clip.contains(place) {
            return None;
        }
        if heights.iter().any(|height| (height - node.y).abs() < 0.01) {
            let corners = [Vec2::new(0.0, -half), Vec2::new(half, 0.0), Vec2::new(0.0, half), Vec2::new(-half, 0.0)].map(|by| place + by);
            return Some(Shape::convex_polygon(corners.to_vec(), color, Stroke::NONE));
        }
        let within = bands.iter().any(|(from, to)| (from.min(*to)..=from.max(*to)).contains(&node.y));
        within.then(|| Shape::circle_filled(place, half * 0.8, color))
    };
    nodes.filter_map(mark).collect()
}

/// Half the side of a node at this height of the em.
fn size(em: f64) -> f32 {
    NODE.0 + (NODE.1 - NODE.0) * ((em - GROW.0) / (GROW.1 - GROW.0)).clamp(0.0, 1.0) as f32
}

/// The number of each node beside it, counted along its path from the first; handles have none.
pub(crate) fn numbers(painter: &Painter, layer: &Layer, look: &Look, at: &dyn Fn(f64, f64) -> Pos2) {
    let clip = painter.clip_rect();
    let font = FontId::proportional(size::SMALL);
    for shape in &layer.shapes {
        let Part::Path(path) = shape else { continue };
        let places: Vec<Pos2> = path.nodes.iter().map(|node| at(node.x, node.y)).collect();
        let middle = places.iter().fold(Vec2::ZERO, |sum, place| sum + place.to_vec2()) / places.len().max(1) as f32;
        let nodes = path.nodes.iter().zip(&places).filter(|(node, _)| node.on_curve());
        for (number, (_, place)) in (1..).zip(nodes).filter(|(_, (_, place))| clip.contains(**place)) {
            // Away from the middle of the path, where the outline is least in the way.
            let away = (*place - middle.to_pos2()).normalized() * 12.0;
            let galley = painter.layout_no_wrap(number.to_string(), font.clone(), look.hand);
            let ground = Align2::CENTER_CENTER.anchor_size(*place + away, galley.size());
            painter.rect_filled(ground.expand2(Vec2::new(2.0, 0.0)), 3.0, look.paper.gamma_multiply(0.8));
            painter.galley(ground.min, galley, look.hand);
        }
    }
}

struct Marks<'a> {
    look: &'a Look,
    half: f32,
    dots: bool,
}

/// The nodes and handles of `layer`, back to front. With `focus` only those of the shapes it names. `em` is the em in points
/// on the screen, `small` says whether handles hide (`Page::little_room`); those of `shown` do not.
pub(crate) fn shapes(
    layer: &Layer,
    (selection, shown): (&Selection, &Selection),
    focus: Option<&[usize]>,
    (em, small): (f64, bool),
    look: &Look,
    at: &dyn Fn(f64, f64) -> Pos2,
    clip: Rect,
) -> (Vec<Shape>, Vec<Shape>) {
    let marks = Marks { look, half: size(em) * look.drawn.nodes, dots: small && em < DOTS };
    let hidden = if small { hidden_handles(layer, shown) } else { BTreeSet::new() };
    let (mut lines, mut handles, mut nodes, mut chosen) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let clip = clip.expand(16.0);
    for (number, shape) in layer.shapes.iter().enumerate() {
        let Part::Path(path) = shape else { continue };
        if focus.is_some_and(|focus| !focus.contains(&number)) {
            continue;
        }
        let places: Vec<Pos2> = path.nodes.iter().map(|node| at(node.x, node.y)).collect();
        let hides = |node: usize| hidden.contains(&(number, node));
        arms(path, &places, look, &hides, clip, &mut lines);
        let mut on_curve = (0..path.nodes.len()).filter(|node| path.nodes.get(*node).is_some_and(|node| node.on_curve()));
        let first = on_curve.next();
        let last = on_curve.next_back().or(first);
        for (index, (node, place)) in path.nodes.iter().zip(&places).enumerate() {
            if !clip.contains(*place) || hides(index) {
                continue;
            }
            let full = selection.points.contains(&(number, index)) || selection.shapes.contains(&number);
            if !node.on_curve() {
                if full { &mut chosen } else { &mut handles }.push(marks.handle(*place, full));
                continue;
            }
            let ends = !path.closed && (Some(index) == first || Some(index) == last);
            if let Some(along) = heading(path, &places, index, Some(index) == first).filter(|_| ends) {
                let across = along.rot90() * marks.half * 2.2;
                lines.push(Shape::line_segment([*place - across, *place + across], Stroke::new(2.0, look.hand)));
            }
            let passed = if node.is_super_smooth() { path.effective_place(index).ok() } else { None };
            let on_line = passed.is_some() && path.line_joint(index);
            let begins = if Some(index) == first { heading(path, &places, index, true) } else { None };
            if let Some(passed) = passed {
                let passed = at(passed.x, passed.y);
                if on_line {
                    // A mark on the line where the curve begins; the node is a tall drop toward the curve.
                    let along = (*place - passed).normalized();
                    lines.push(Shape::line_segment([passed, passed + along.rot90() * marks.half * 2.6], Stroke::new(1.5, look.hand)));
                    let (inside, edge) = marks.colours(look.drawn.smooth, full);
                    let drop = Shape::convex_polygon(start_at(*place, along, true, marks.half(full), LONG_DROP), inside, edge);
                    if full { &mut chosen } else { &mut nodes }.push(drop);
                    continue;
                } else {
                    handles.push(Shape::circle_filled(passed, marks.half * HANDLE, look.between));
                }
            }
            if full { &mut chosen } else { &mut nodes }.push(marks.node(*place, node.smooth, passed.is_some(), begins, full));
        }
        if !small {
            // A node nobody drew: halfway between two handles of a TrueType curve.
            let halfway = path.implied_nodes().into_iter().map(|(_, point)| at(point.x, point.y)).filter(|place| clip.contains(*place));
            handles.extend(halfway.map(|place| Shape::circle_stroke(place, marks.half * HANDLE, Stroke::new(1.0, look.between))));
        }
    }
    lines.extend(handles);
    lines.extend(nodes);
    (lines, chosen)
}

impl Marks<'_> {
    /// The fill and the edge: a selected mark is full.
    fn colours(&self, own: Color32, full: bool) -> (Color32, Stroke) {
        match (full, self.dots) {
            // The rim of paper sets a selected dot off from the outline and the dots beside it.
            (true, true) => (self.look.hand, Stroke::new(1.0, self.look.paper)),
            (true, false) => (self.look.hand, Stroke::new(1.2, self.look.hand)),
            (false, true) => (own, Stroke::NONE),
            (false, false) => (self.look.paper, Stroke::new(1.2, own)),
        }
    }

    fn half(&self, full: bool) -> f32 {
        match (full, self.dots) {
            (true, true) => self.half * CHOSEN + 1.5,
            (true, false) => self.half * CHOSEN,
            (false, _) => self.half,
        }
    }

    fn handle(&self, at: Pos2, full: bool) -> Shape {
        let (inside, edge) = self.colours(self.look.between, full);
        ring(at, self.half(full) * HANDLE, inside, edge)
    }

    /// A corner is a square, a smooth node a circle, a super-smooth one a star; the start of a path points where it goes.
    fn node(&self, at: Pos2, smooth: bool, star: bool, begins: Option<Vec2>, full: bool) -> Shape {
        let own = if smooth { self.look.drawn.smooth } else { self.look.drawn.corner };
        let (inside, edge) = self.colours(own, full);
        let half = self.half(full);
        match begins {
            _ if star => star_at(at, half, inside, edge),
            Some(along) => Shape::convex_polygon(start_at(at, along, smooth, half, DROP), inside, edge),
            None if smooth => ring(at, half * 1.14, inside, edge),
            None => {
                Shape::Rect(egui::epaint::RectShape::new(Rect::from_center_size(at, Vec2::splat(half * 2.0)), 0.0, inside, edge, StrokeKind::Middle))
            }
        }
    }
}

/// How far the point of a drop reaches, in halves of a mark: at the start of a path, and at a curve that begins on a line.
const DROP: f32 = 1.86;
const LONG_DROP: f32 = 2.8;

/// The start of a path, along the unit vector `along`: a triangle, for a smooth node a drop.
fn start_at(at: Pos2, along: Vec2, smooth: bool, half: f32, tip: f32) -> Vec<Pos2> {
    let to = |ahead: f32, aside: f32| at + (along * ahead + along.rot90() * aside) * half;
    let mut out = vec![to(tip, 0.0)];
    if smooth {
        // The sides of the drop touch its round back.
        let from = (1.26 / tip).acos();
        let step = (std::f32::consts::TAU - 2.0 * from) / 16.0;
        out.extend((0..=16u8).map(|n| from + step * f32::from(n)).map(|angle| to(1.26 * angle.cos(), 1.26 * angle.sin())));
    } else {
        out.extend([to(-1.0, 1.37), to(-1.0, -1.37)]);
    }
    out
}

/// A star with five tips. It isn't convex, so its inside is a fan of triangles.
fn star_at(at: Pos2, half: f32, inside: Color32, edge: Stroke) -> Shape {
    let step = std::f32::consts::PI / 5.0;
    let corner = |n: u8| at + Vec2::angled(f32::from(n) * step - std::f32::consts::FRAC_PI_2) * half * if n % 2 == 0 { 1.9 } else { 0.92 };
    let corners: Vec<Pos2> = (0..10).map(corner).collect();
    let mut fan = egui::Mesh::default();
    fan.colored_vertex(at, inside);
    for (corner, n) in corners.iter().zip(0u32..) {
        fan.colored_vertex(*corner, inside);
        fan.add_triangle(0, n + 1, (n + 1) % 10 + 1);
    }
    Shape::Vec(vec![Shape::mesh(fan), Shape::closed_line(corners, edge)])
}

fn ring(center: Pos2, radius: f32, fill: Color32, stroke: Stroke) -> Shape {
    egui::epaint::CircleShape { center, radius, fill, stroke }.into()
}

/// The line from each handle to its node; the handles of a TrueType curve are joined in their order.
fn arms(path: &Path, places: &[Pos2], look: &Look, hides: &dyn Fn(usize) -> bool, clip: Rect, out: &mut Vec<Shape>) {
    let points = path.node_points();
    let stroke = Stroke::new(1.0, look.between);
    for segment in segments(&points, path.closed).into_iter().filter(|segment| !segment.handles.is_empty()) {
        let cubic = segment.handles.len() == 2 && points.get(segment.end).is_some_and(|end| end.kind == NodeType::Curve);
        let way: Vec<usize> = std::iter::once(segment.start).chain(segment.handles.iter().copied()).chain(std::iter::once(segment.end)).collect();
        for (step, pair) in way.windows(2).enumerate() {
            let [from, to] = pair else { continue };
            if (cubic && step == 1) || hides(*from) || hides(*to) {
                continue;
            }
            if let (Some(from), Some(to)) = (places.get(*from), places.get(*to))
                && Rect::from_two_pos(*from, *to).expand(1.0).intersects(clip)
            {
                out.push(Shape::line_segment([*from, *to], stroke));
            }
        }
    }
}

/// The direction on the screen in which the path leaves the node `index`, or comes to it from behind.
fn heading(path: &Path, places: &[Pos2], index: usize, forward: bool) -> Option<Vec2> {
    let count = places.len();
    let from = *places.get(index)?;
    let step = |step: usize| {
        let other = if forward { index.checked_add(step) } else { index.checked_add(count)?.checked_sub(step) }?;
        let inside = if forward { other < count } else { other >= count };
        (path.closed || inside).then(|| other.checked_rem(count)).flatten().and_then(|other| places.get(other)).copied()
    };
    (1..count).map_while(step).map(|to| to - from).find(|by| by.length() > 0.01 && by.length().is_finite()).map(|by| by.normalized())
}

/// The outline through the nodes as they were drawn, where super-smooth nodes make the letter's outline another one.
pub(crate) fn drawn_way(path: &Path) -> Option<kurbo::BezPath> {
    let differs = path.nodes.iter().enumerate().any(|(index, node)| node.is_super_smooth() && path.effective_place(index).is_ok());
    if differs { path.to_drawn_bez().ok() } else { None }
}
