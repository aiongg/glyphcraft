//! Nodes and handles, with the display conventions of `docs/spec/03a` § 4 (View › Nodes):
//!
//! | Item | Drawn as |
//! |---|---|
//! | smooth node | circle, `node_smooth` |
//! | corner node | square, `node_corner` |
//! | super-smooth node ([`glyphcraft_model::super_smooth`]) | star, `node_smooth`, with a dot in the color of the handles where the outline passes; at the start of a path with a small triangle in path direction beside it. One without such a place is drawn as the smooth or corner node it is, in front of a larger star outline in the gray of the drawn path |
//! | handle | small circle, `node_handle`, with a `handle_line` to its node |
//! | implied node of a quadratic segment | small hollow circle, `node_handle` |
//! | start node of a closed path | arrowhead in path direction, `node_smooth` or `node_corner` |
//! | ends of an open path | strokes across the path, `open_end`; the first node also a triangle, `open_end_start` |
//! | node on a metric line / in a zone | diamond / circle behind it, `metric_highlight` |
//! | two neighbouring nodes at one place | circle around them, `duplicate_node` |
//! | where paths cross (Show Nodes › Extra Nodes) | small hollow circle, `extra_node` |
//!
//! Under `Tokens::hollow` nodes and handles are marks with an edge instead, and the metric lines under a node have no mark.
//! The first node of a path, open or closed, is an arrowhead in path direction in place of its square or circle: a triangle
//! for a corner, a drop for a smooth node. Its edge is `Hollow::warn` where the other masters begin the path elsewhere
//! (`Unlike::Start`), and a dashed ring in that color stands at the node where they begin. With `Hollow::apart` only the
//! handles of selected nodes show. The strokes across the ends of an open path lie under its nodes.
//!
//! Node, handle and mark sizes follow `appearance.handleSize` through the tokens.

use std::collections::BTreeSet;

use craft::behavior::kurbo::Point;
use egui::epaint::{CircleShape, Mesh, RectShape};
use egui::{Color32, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use glyphcraft_engine::model::{Layer, Node, Path, Shape as ModelShape};
use glyphcraft_geom::{NodeType, segments};
use glyphcraft_tools::apart::hidden_handles;

use super::super::Unlike;
use super::super::camera::Camera;
use super::super::layers::PaintCx;
use super::super::tokens::{Hollow, Tokens};
use super::{outline_shapes, screen};
use crate::app::models::canvas::EditedGlyph;

/// How close, in font units, a node must be to a metric line to count as on it. Coordinates are stored as typed, so
/// "on the line" means equal up to rounding noise.
const ON_LINE: f64 = 1e-6;

/// The metric lines and alignment zones nodes are checked against, in font units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metrics {
    /// Heights of the horizontal metric lines.
    pub lines: Vec<f64>,
    /// Alignment zones as (bottom, top).
    pub zones: Vec<(f64, f64)>,
}

impl Metrics {
    pub fn of(glyph: &EditedGlyph) -> Metrics {
        Metrics { lines: glyph.lines.iter().map(|(_, y)| *y).collect(), zones: glyph.zones.clone() }
    }
}

pub fn paint(cx: &PaintCx<'_>) {
    cx.painter.extend(shapes(cx));
}

/// The edited side's nodes and handles under Show Nodes, then its Extra Nodes under Show Nodes › Extra Nodes.
pub fn shapes(cx: &PaintCx<'_>) -> Vec<Shape> {
    let Some(glyph) = cx.glyph() else { return Vec::new() };
    let mut out = Vec::new();
    if cx.display.nodes {
        out.extend(layer_shapes(cx, &glyph.layer, &Metrics::of(glyph), cx.display.unlike));
    }
    if cx.display.extra_nodes {
        let t = cx.tokens;
        let ring = Stroke::new(t.handle_line_width * 1.5, t.extra_node);
        out.extend(glyph.extra_nodes.iter().filter_map(|p| screen(cx, *p)).map(|at| Shape::circle_stroke(at, t.extra_node_radius, ring)));
    }
    out
}

/// What a node is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Corner,
    Smooth,
    /// Super-smooth, with a place of its own on the outline.
    Star,
}

/// Where the outline passes the super-smooth node `i`; `None` for any other node, and for one drawn as an ordinary one.
fn passed(path: &Path, i: usize) -> Option<Point> {
    path.nodes.get(i).filter(|node| node.is_super_smooth())?;
    path.effective_place(i).ok()
}

/// Whether the node `i` is super-smooth and the outline has no place for it, so that it is drawn as an ordinary one.
fn placeless(path: &Path, i: usize) -> bool {
    path.nodes.get(i).is_some_and(|node| node.on_curve() && node.is_super_smooth()) && path.effective_place(i).is_err()
}

/// What the on-curve node `i` of `path` is drawn as.
pub fn look_of(path: &Path, i: usize) -> Look {
    if passed(path, i).is_some() {
        Look::Star
    } else if path.nodes.get(i).is_some_and(|node| node.smooth) {
        Look::Smooth
    } else {
        Look::Corner
    }
}

/// The paths of the edited side through their nodes, where super-smooth nodes make the outline another one. They lie
/// under the outline.
pub fn drawn_paths(cx: &PaintCx<'_>) -> Vec<Shape> {
    let Some(glyph) = cx.glyph().filter(|_| cx.display.nodes) else { return Vec::new() };
    let stroke = Stroke::new(cx.tokens.handle_line_width, cx.tokens.handle_line);
    let mut out = Vec::new();
    for shape in &glyph.layer.shapes {
        let ModelShape::Path(path) = shape else { continue };
        if (0..path.nodes.len()).any(|i| passed(path, i).is_some())
            && let Ok(drawn) = path.to_drawn_bez()
        {
            out.extend(outline_shapes(cx, &drawn, stroke));
        }
    }
    out
}

/// The shapes for every path of `layer`, back to front. `unlike`: the path that keeps the masters from matching.
pub fn layer_shapes(cx: &PaintCx<'_>, layer: &Layer, metrics: &Metrics, unlike: Option<Unlike>) -> Vec<Shape> {
    let t = cx.tokens;
    let apart = t.hollow.as_ref().is_some_and(|mark| mark.apart);
    let hidden = if apart { hidden_handles(layer, &cx.tools.selection) } else { BTreeSet::new() };
    let mut back = Vec::new();
    let mut lines = Vec::new();
    let mut handles = Vec::new();
    let mut nodes = Vec::new();
    let mut marks = Vec::new();
    for (number, shape) in layer.shapes.iter().enumerate() {
        let ModelShape::Path(path) = shape else { continue };
        let screen: Vec<Pos2> = path.nodes.iter().map(|n| cx.camera.to_screen(n.point())).collect();
        let hides = |i: usize| hidden.contains(&(number, i));
        handle_lines(path, &screen, t, &hides, &mut lines);
        let on_curve: Vec<usize> = path.nodes.iter().enumerate().filter(|(_, n)| n.on_curve()).map(|(i, _)| i).collect();
        let first = on_curve.first().copied();
        let last = on_curve.last().copied();
        let elsewhere = match unlike {
            Some(Unlike::Start { shape, begin }) if shape == number => Some(begin),
            _ => None,
        };
        for (i, (node, at)) in path.nodes.iter().zip(&screen).enumerate() {
            let at = *at;
            if !(at.x.is_finite() && at.y.is_finite()) || hides(i) {
                continue;
            }
            let look = look_of(path, i);
            if let Some(place) = passed(path, i).map(|place| cx.camera.to_screen(place)).filter(|p| p.x.is_finite() && p.y.is_finite()) {
                handles.push(Shape::circle_filled(place, t.handle_radius * PLACE, t.hollow.map_or(t.node_handle, |mark| mark.handle)));
            }
            if placeless(path, i) {
                nodes.push(Shape::closed_line(star_corners(at, BEHIND, t), Stroke::new(t.handle_line_width, t.handle_line)));
            }
            if let Some(mark) = &t.hollow {
                let (list, shape) = if node.on_curve() {
                    let begins = if Some(i) == first { direction_from(path, &screen, i, true) } else { None };
                    let warns = Hollow { node: mark.warn, smooth: mark.warn, ..*mark };
                    let mark = if begins.is_some() && elsewhere.is_some() { &warns } else { mark };
                    let ends = !path.closed && (Some(i) == first || Some(i) == last);
                    if let Some(d) = direction_from(path, &screen, i, Some(i) == first).filter(|_| ends) {
                        lines.push(end_bar(at, d, t));
                    }
                    if elsewhere == Some(Some(i)) {
                        marks.extend(ring(at, t, mark.warn));
                    }
                    (&mut nodes, hollow_node(at, look, begins, 1.0, t, mark))
                } else {
                    (&mut handles, hollow_handle(at, t, mark))
                };
                list.push(shape);
                continue;
            }
            if !node.on_curve() {
                handles.push(Shape::circle_filled(at, t.handle_radius, t.node_handle));
                continue;
            }
            highlight(node.y, at, t, metrics, &mut back);
            let fill = if look == Look::Corner { t.node_corner } else { t.node_smooth };
            let direction = direction_from(path, &screen, i, true);
            if path.closed && Some(i) == first {
                match direction {
                    Some(d) if look == Look::Star => nodes.extend([node_mark(at, look, t), beside_star(at, d, 1.0, t, fill)]),
                    Some(d) => nodes.push(arrow(at, d, t.start_arrow_size, fill)),
                    None => nodes.push(node_mark(at, look, t)),
                }
                continue;
            }
            nodes.push(node_mark(at, look, t));
            if !path.closed && (Some(i) == first || Some(i) == last) {
                let along = if Some(i) == first { direction } else { direction_from(path, &screen, i, false).map(|d| -d) };
                if let Some(d) = along {
                    marks.push(end_bar(at, d, t));
                    if Some(i) == first {
                        let tip = at + d * (t.node_size + t.start_arrow_size);
                        marks.push(arrow(tip, d, t.start_arrow_size, t.open_end_start));
                    }
                }
            }
        }
        for ((before, after), p) in path.implied_nodes() {
            if hides(before) || hides(after) {
                continue;
            }
            let at = cx.camera.to_screen(p);
            if at.x.is_finite() && at.y.is_finite() {
                handles.push(Shape::circle_stroke(at, t.handle_radius, Stroke::new(t.handle_line_width, t.node_handle)));
            }
        }
        duplicates(path, &screen, &on_curve, t, &mut marks);
    }
    back.extend(lines);
    back.extend(handles);
    back.extend(nodes);
    back.extend(marks);
    back
}

/// The stroke across the end of an open path at `at`, where the path runs along `d`, a unit vector.
fn end_bar(at: Pos2, d: Vec2, t: &Tokens) -> Shape {
    let across = Vec2::new(-d.y, d.x) * (t.open_end_length / 2.0);
    Shape::line_segment([at - across, at + across], Stroke::new(t.handle_line_width * 2.0, t.open_end))
}

fn node_mark(at: Pos2, look: Look, t: &Tokens) -> Shape {
    match look {
        Look::Star => star(at, 1.0, t, t.node_smooth, Stroke::new(t.handle_line_width, t.node_smooth)),
        Look::Smooth => Shape::circle_filled(at, t.smooth_node_radius, t.node_smooth),
        Look::Corner => Shape::rect_filled(Rect::from_center_size(at, Vec2::splat(t.node_size)), 0.0, t.node_corner),
    }
}

/// The dot where the outline passes a super-smooth node, in radii of a handle.
const PLACE: f32 = 0.8;
/// The tips of the star and the notches between them, in radii of a smooth node.
const STAR_OUT: f32 = 1.65;
const STAR_IN: f32 = 0.8;
const STAR_TIPS: u8 = 5;
/// The size of the star outline behind a super-smooth node that is drawn as an ordinary one: its tips stand out beside a
/// circle and a square, selected or not.
const BEHIND: f32 = 1.25;

/// The corners of a star at `at`, `scale` times the size of the nodes, from the tip above on.
fn star_corners(at: Pos2, scale: f32, t: &Tokens) -> Vec<Pos2> {
    let radius = t.smooth_node_radius * scale;
    let step = std::f32::consts::PI / f32::from(STAR_TIPS);
    (0..2 * STAR_TIPS)
        .map(|n| {
            let reach = if n % 2 == 0 { STAR_OUT } else { STAR_IN };
            at + Vec2::angled(f32::from(n) * step - std::f32::consts::FRAC_PI_2) * reach * radius
        })
        .collect()
}

/// A star filled with `inside`. It is not convex, so its inside is a fan of triangles from the middle.
fn star(at: Pos2, scale: f32, t: &Tokens, inside: Color32, edge: Stroke) -> Shape {
    let corners = star_corners(at, scale, t);
    let mut fan = Mesh::default();
    fan.colored_vertex(at, inside);
    for corner in &corners {
        fan.colored_vertex(*corner, inside);
    }
    let count = u32::from(2 * STAR_TIPS);
    for n in 0..count {
        fan.add_triangle(0, n + 1, (n + 1) % count + 1);
    }
    Shape::Vec(vec![Shape::mesh(fan), Shape::closed_line(corners, edge)])
}

/// The triangle that shows along `d` where a path runs that starts at a star.
fn beside_star(at: Pos2, d: Vec2, scale: f32, t: &Tokens, fill: Color32) -> Shape {
    let size = t.start_arrow_size * 0.7 * scale;
    arrow(at + d * (t.smooth_node_radius * STAR_OUT * scale + size * 0.6), d, size, fill)
}

/// A node as a mark with an edge, `scale` times its size; an arrowhead along `begins`, a unit vector, at the start of a path,
/// which a star has beside it.
fn hollow_node(at: Pos2, look: Look, begins: Option<Vec2>, scale: f32, t: &Tokens, mark: &Hollow) -> Shape {
    let smooth = look != Look::Corner;
    let edge = Stroke::new(mark.node_width, if smooth { mark.smooth } else { mark.node });
    if look == Look::Star {
        let star = star(at, scale, t, mark.inside, edge);
        return match begins {
            Some(d) => Shape::Vec(vec![star, beside_star(at, d, scale, t, edge.color)]),
            None => star,
        };
    }
    if let Some(d) = begins {
        return Shape::convex_polygon(start_mark(at, d, smooth, scale * t.start_arrow_size / START_SIZE), mark.inside, edge);
    }
    if smooth {
        CircleShape { center: at, radius: t.smooth_node_radius * scale, fill: mark.inside, stroke: edge }.into()
    } else {
        RectShape::new(Rect::from_center_size(at, Vec2::splat(t.node_size * scale)), 0.0, mark.inside, edge, StrokeKind::Middle).into()
    }
}

fn hollow_handle(at: Pos2, t: &Tokens, mark: &Hollow) -> Shape {
    let stroke = Stroke::new(mark.handle_width, mark.handle);
    CircleShape { center: at, radius: t.handle_radius, fill: mark.inside, stroke }.into()
}

/// The size of the arrow in `Tokens::start_arrow_size` at which the start mark has the measures below, in points from the
/// node: the tip, the back of the triangle and half its height, and the radius of the round back of the drop.
const START_SIZE: f32 = 11.0;
const START_TIP: f32 = 6.5;
const START_BACK: f32 = 3.5;
const START_HALF: f32 = 4.8;
const START_ROUND: f32 = 4.4;
/// The pieces of the round back.
const ROUND_STEPS: u8 = 16;

/// The corners of the arrowhead at `at` along `d`: a triangle, or for a `smooth` node a drop.
pub fn start_mark(at: Pos2, d: Vec2, smooth: bool, scale: f32) -> Vec<Pos2> {
    let side = Vec2::new(-d.y, d.x);
    let to = |along: f32, across: f32| at + (d * along + side * across) * scale;
    let mut out = vec![to(START_TIP, 0.0)];
    if smooth {
        // The sides of the drop touch the round back.
        let from = (START_ROUND / START_TIP).acos();
        let step = (std::f32::consts::TAU - 2.0 * from) / f32::from(ROUND_STEPS);
        out.extend((0..=ROUND_STEPS).map(|n| from + step * f32::from(n)).map(|a| to(START_ROUND * a.cos(), START_ROUND * a.sin())));
    } else {
        out.extend([to(-START_BACK, START_HALF), to(-START_BACK, -START_HALF)]);
    }
    out
}

/// The radius of the ring at the node where the other masters begin the path, and its dashes.
const RING: f32 = 8.0;
const RING_DASH: f32 = 2.0;

fn ring(at: Pos2, t: &Tokens, color: Color32) -> Vec<Shape> {
    dashed_ring(at, RING, Stroke::new(t.hollow.map_or(t.handle_line_width, |mark| mark.node_width), color))
}

/// A ring of dashes at the node where the other masters begin a path.
pub fn dashed_ring(at: Pos2, radius: f32, stroke: Stroke) -> Vec<Shape> {
    const STEPS: u8 = 48;
    let angle = |n: u8| f32::from(n) * std::f32::consts::TAU / f32::from(STEPS);
    let line: Vec<Pos2> = (0..=STEPS).map(|n| at + Vec2::angled(angle(n)) * radius).collect();
    Shape::dashed_line(&line, stroke, RING_DASH, RING_DASH)
}

/// The screen direction in which `path` leaves node `i`, when that is its start; `None` for any other node and for a path
/// that goes nowhere.
pub fn start_direction(path: &Path, i: usize, camera: &Camera) -> Option<Vec2> {
    if path.nodes.iter().position(Node::on_curve) != Some(i) {
        return None;
    }
    let screen: Vec<Pos2> = path.nodes.iter().map(|n| camera.to_screen(n.point())).collect();
    direction_from(path, &screen, i, true)
}

/// The mark of the selected node `i` of `path` where marks have an edge; `begins` as [`start_direction`] gives it.
pub fn selected(at: Pos2, (path, i): (&Path, usize), begins: Option<Vec2>, t: &Tokens, mark: &Hollow) -> Shape {
    let full = Hollow { inside: t.tools.selection, node: t.tools.selection, smooth: t.tools.selection, handle: t.tools.selection, ..*mark };
    if !path.nodes.get(i).is_some_and(Node::on_curve) {
        return hollow_handle(at, t, &full);
    }
    hollow_node(at, look_of(path, i), begins, mark.selected_scale, t, &full)
}

/// A filled triangle pointing along `d` (a unit vector), centred on `at`.
fn arrow(at: Pos2, d: Vec2, size: f32, fill: Color32) -> Shape {
    let side = Vec2::new(-d.y, d.x) * (size * 0.45);
    let tip = at + d * (size * 0.6);
    let base = at - d * (size * 0.4);
    Shape::convex_polygon(vec![tip, base + side, base - side], fill, Stroke::NONE)
}

/// The screen direction from node `i` towards the next distinct point of its path (`forward`) or the previous one,
/// wrapping on closed paths.
fn direction_from(path: &Path, screen: &[Pos2], i: usize, forward: bool) -> Option<Vec2> {
    let n = screen.len();
    let from = *screen.get(i)?;
    for step in 1..n {
        let j = if forward {
            match i + step {
                j if j < n => j,
                j if path.closed => j - n,
                _ => return None,
            }
        } else {
            match i.checked_sub(step) {
                Some(j) => j,
                None if path.closed => i + n - step,
                None => return None,
            }
        };
        let to = *screen.get(j)?;
        let d = to - from;
        if d.length() > 1e-3 && d.x.is_finite() && d.y.is_finite() {
            return Some(d.normalized());
        }
    }
    None
}

/// Lines from each handle to the node it belongs to. A cubic segment's first handle belongs to the start node and its
/// second to the end node; a quadratic segment's handles are joined in order, as its control polygon. A handle that
/// `hides` has no line.
fn handle_lines(path: &Path, screen: &[Pos2], t: &Tokens, hides: &dyn Fn(usize) -> bool, out: &mut Vec<Shape>) {
    let stroke = Stroke::new(t.handle_line_width, t.handle_line);
    let points = path.node_points();
    for segment in segments(&points, path.closed) {
        if segment.handles.is_empty() {
            continue;
        }
        let at = |i: usize| screen.get(i).copied();
        let cubic = points.get(segment.end).is_some_and(|n| n.kind == NodeType::Curve) && segment.handles.len() == 2;
        let mut chain: Vec<usize> = Vec::with_capacity(segment.handles.len() + 2);
        chain.push(segment.start);
        chain.extend(&segment.handles);
        chain.push(segment.end);
        for (k, pair) in chain.windows(2).enumerate() {
            let [a, b] = pair else { continue };
            if (cubic && k == 1) || hides(*a) || hides(*b) {
                continue;
            }
            if let (Some(a), Some(b)) = (at(*a), at(*b)) {
                out.push(Shape::line_segment([a, b], stroke));
            }
        }
    }
}

/// A diamond behind a node on a metric line, or a circle behind one inside an alignment zone.
fn highlight(y: f64, at: Pos2, t: &Tokens, metrics: &Metrics, out: &mut Vec<Shape>) {
    let r = t.metric_highlight_size / 2.0;
    if metrics.lines.iter().any(|l| (y - l).abs() <= ON_LINE) {
        let points = vec![at + Vec2::new(0.0, -r), at + Vec2::new(r, 0.0), at + Vec2::new(0.0, r), at + Vec2::new(-r, 0.0)];
        out.push(Shape::convex_polygon(points, t.metric_highlight, Stroke::NONE));
    } else if metrics.zones.iter().any(|(lo, hi)| (*lo..=*hi).contains(&y)) {
        out.push(Shape::circle_filled(at, r, t.metric_highlight));
    }
}

/// A circle around each pair of neighbouring on-curve nodes at the same place.
fn duplicates(path: &Path, screen: &[Pos2], on_curve: &[usize], t: &Tokens, out: &mut Vec<Shape>) {
    let pairs = on_curve.windows(2).filter_map(|w| match w {
        [a, b] => Some((*a, *b)),
        _ => None,
    });
    let wrap = match (path.closed && on_curve.len() > 2, on_curve.last(), on_curve.first()) {
        (true, Some(a), Some(b)) => Some((*a, *b)),
        _ => None,
    };
    for (a, b) in pairs.chain(wrap) {
        let (Some(na), Some(nb)) = (path.nodes.get(a), path.nodes.get(b)) else { continue };
        if na.x == nb.x
            && na.y == nb.y
            && let Some(at) = screen.get(a)
        {
            out.push(Shape::circle_stroke(*at, t.duplicate_node_radius, Stroke::new(t.handle_line_width * 1.5, t.duplicate_node)));
        }
    }
}
