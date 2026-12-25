//! The selection and what the active tool asks the canvas to draw, as paint layers.
//!
//! | Item | Drawn as |
//! |---|---|
//! | selected segment (both ends, or one of its handles, selected) | the segment over the outline, under the nodes, `selection` |
//! | selected node or handle | ring around it, over the nodes, `selection`; filled with it where marks have an edge |
//! | marquee, Zoom tool rectangle | filled rectangle with an edge, `marquee_fill` and `marquee_stroke` |
//! | lasso | closed line, `marquee_stroke` |
//! | snapping line, snap target | line and ring, `snap_line` |
//! | component node near a dragged point | small faint dot, `component_marker` |
//! | point under the pointer | ring, `hover_point`; `locked_point` when it cannot be moved |
//! | knife line, measurement ruler, drawing preview | line, `knife_line`, `measure_ruler`, `draw_preview` |
//! | way from the last node to the pointer | dashed line, `draw_preview` |
//! | node a click or a cut makes | dot, `adds` |
//! | sign of what a click does | [`SIGN`] points at the lower right of the pointer, `adds` or `removes` |
//! | eraser | its outline, `eraser`; over something it takes out `removes` |
//! | what the eraser takes out | filled, `removes` at 15 % |
//! | lock of a handle ([`locked_handle`]) | a small button beside the handle, `selection` |
//! | handle a drawing tool pulls out | handle line and dot, as the outline's handles |

use egui::{Pos2, Rect, Shape, Stroke, StrokeKind, vec2};
use glyphcraft_engine::model::Shape as ModelShape;
use glyphcraft_geom::{Point, segments as path_segments};
use glyphcraft_tools::extra_nodes::extra_node_at;
use glyphcraft_tools::node_facts::{LOCK_OFFSET, LOCK_SIZE, locked_handle};
use glyphcraft_tools::{Overlay, OverlayKind, Sign};

use crate::canvas::layers::PaintCx;
use crate::canvas::paint::fill_shapes;
use crate::canvas::paint::nodes::{selected, start_direction};

/// Points sampled along each piece of a selected segment.
const SEGMENT_SAMPLES: usize = 24;
/// The side of a sign, and how far its corner stands from the pointer.
const SIGN: f32 = 15.0;
const SIGN_OFF: f32 = 6.0;
/// The strokes of a sign, and of what is behind it.
const SIGN_STROKE: f32 = 1.8;
const SIGN_BACK: f32 = 4.4;
/// The dashes to the pointer and the gaps between them.
const DASH: f32 = 5.0;
const DASH_GAP: f32 = 4.0;
/// The radius of the dot where a node comes.
const NEW_NODE: f32 = 3.5;
/// The height of the beam that says that a hint is set.
const SIGN_BEAM: f32 = 5.0;
/// The line of the eraser.
const ERASER_LINE: f32 = 1.5;
/// How much of its color what the eraser takes out is filled with.
const ERASES: f32 = 0.15;
/// Most selected extra nodes that get a ring.
const MAX_EXTRA_RINGS: usize = 256;

fn usable(p: Pos2) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

fn shown(cx: &PaintCx<'_>, shape: usize) -> bool {
    cx.tools.focus.as_ref().is_none_or(|f| f.contains(&shape))
}

/// The selected segments, under the nodes.
pub fn segments(cx: &PaintCx<'_>) {
    cx.painter.extend(segment_shapes(cx));
}

pub fn segment_shapes(cx: &PaintCx<'_>) -> Vec<Shape> {
    let mut out = Vec::new();
    let selection = &cx.tools.selection;
    let Some(glyph) = cx.glyph() else { return out };
    if selection.points.is_empty() || !cx.display.nodes {
        return out;
    }
    let t = cx.tokens.tools;
    let stroke = Stroke::new(t.selection_width, t.selection);
    for (index, shape) in glyph.layer.shapes.iter().enumerate() {
        let ModelShape::Path(path) = shape else { continue };
        if !shown(cx, index) {
            continue;
        }
        let selected = |n: usize| selection.points.contains(&(index, n));
        for segment in path_segments(&path.node_points(), path.closed) {
            if !(selected(segment.start) && selected(segment.end) || segment.handles.iter().any(|&h| selected(h))) {
                continue;
            }
            let mut line: Vec<Pos2> = Vec::with_capacity(segment.pieces.len() * (SEGMENT_SAMPLES + 1));
            for piece in &segment.pieces {
                line.extend((0..=SEGMENT_SAMPLES).map(|k| cx.camera.to_screen(piece.eval(k as f64 / SEGMENT_SAMPLES as f64))));
            }
            if line.len() > 1 && line.iter().all(|p| usable(*p)) {
                out.push(Shape::line(line, stroke));
            }
        }
    }
    out
}

/// Rings around the selected nodes and handles, over them.
pub fn selection(cx: &PaintCx<'_>) {
    cx.painter.extend(selection_shapes(cx));
    lock(cx);
}

/// The lock beside the selected handle whose angle is locked. A press on it is the Select tool's.
fn lock(cx: &PaintCx<'_>) {
    let Some(glyph) = cx.glyph().filter(|_| cx.tools.locks && cx.display.nodes) else { return };
    let Some(locked) = locked_handle(&glyph.layer, &cx.tools.selection) else { return };
    let at = cx.camera.to_screen(locked.at);
    if !usable(at) {
        return;
    }
    let t = cx.tokens.tools;
    let corner = at + vec2(LOCK_OFFSET.0 as f32, LOCK_OFFSET.1 as f32);
    let rect = Rect::from_min_size(corner, vec2(LOCK_SIZE.0 as f32, LOCK_SIZE.1 as f32));
    cx.painter.rect(rect, 4.0, t.sign_back, Stroke::new(1.0, t.selection), StrokeKind::Inside);
    crate::icons::paint(cx.painter, rect.center(), "lock", 12.0, t.selection);
}

/// The sign beside a pointer at `at`.
fn sign_shapes(at: Pos2, sign: Sign, t: &super::tokens::ToolTokens) -> Vec<Shape> {
    let center = at + vec2(SIGN_OFF + SIGN / 2.0, SIGN_OFF + SIGN / 2.0);
    let reach = SIGN / 2.0 - 3.0;
    let color = if sign == Sign::Minus { t.removes } else { t.adds };
    let line = |from: egui::Vec2, to: egui::Vec2, stroke: Stroke| Shape::line_segment([center + from, center + to], stroke);
    let mut out = Vec::new();
    for stroke in [Stroke::new(SIGN_BACK, t.sign_back), Stroke::new(SIGN_STROKE, color)] {
        match sign {
            Sign::Plus => {
                out.push(line(vec2(-reach, 0.0), vec2(reach, 0.0), stroke));
                out.push(line(vec2(0.0, -reach), vec2(0.0, reach), stroke));
            }
            Sign::Minus => out.push(line(vec2(-reach, 0.0), vec2(reach, 0.0), stroke)),
            Sign::Circle => out.push(Shape::circle_stroke(center, reach, stroke)),
            Sign::Slash => out.push(line(vec2(-reach, reach), vec2(reach, -reach), stroke)),
            Sign::Lie | Sign::Stand => {
                let beam = if sign == Sign::Lie { vec2(2.0 * reach, SIGN_BEAM) } else { vec2(SIGN_BEAM, 2.0 * reach) };
                out.push(Shape::rect_filled(Rect::from_center_size(center, beam).expand((stroke.width - SIGN_STROKE) / 2.0), 1.0, stroke.color));
            }
        }
    }
    out
}

pub fn selection_shapes(cx: &PaintCx<'_>) -> Vec<Shape> {
    let Some(glyph) = cx.glyph() else { return Vec::new() };
    if !cx.display.nodes {
        return Vec::new();
    }
    let t = cx.tokens.tools;
    let stroke = Stroke::new(t.selection_width, t.selection);
    let ring = |at: Pos2| Shape::circle_stroke(at, t.selection_ring_radius, stroke);
    // A selected extra node keeps its address when its paths move apart: it has no ring while they do not cross.
    let extra = cx.tools.selection.intersections.iter().take(MAX_EXTRA_RINGS).filter(|_| cx.display.extra_nodes);
    let extra = extra
        .filter(|[s1, _, s2, _]| shown(cx, *s1) && shown(cx, *s2))
        .filter_map(|&[s1, n1, s2, n2]| extra_node_at(&glyph.layer, (s1, n1), (s2, n2)))
        .map(|e| cx.camera.to_screen(e.at));
    let nodes = cx
        .tools
        .selection
        .points
        .iter()
        .filter(|(s, _)| shown(cx, *s))
        .filter_map(|&(s, n)| match glyph.layer.shapes.get(s)? {
            ModelShape::Path(p) => p.nodes.get(n).map(|node| (node, start_direction(p, n, &cx.camera))),
            _ => None,
        })
        .map(|(node, begins)| (cx.camera.to_screen(node.point()), node, begins));
    match &cx.tokens.hollow {
        Some(mark) => {
            let full = nodes.filter(|(at, ..)| usable(*at)).map(|(at, node, begins)| selected(at, node, begins, cx.tokens, mark));
            full.chain(extra.filter(|p| usable(*p)).map(ring)).collect()
        }
        None => nodes.map(|(at, ..)| at).chain(extra).filter(|p| usable(*p)).map(ring).collect(),
    }
}

/// The active tool's overlays, over everything else.
pub fn paint(cx: &PaintCx<'_>) {
    cx.painter.extend(overlay_shapes(cx));
}

pub fn overlay_shapes(cx: &PaintCx<'_>) -> Vec<Shape> {
    let t = cx.tokens.tools;
    let to_screen = |p: Point| cx.camera.to_screen(p);
    let mut out = Vec::new();
    // The way to the pointer comes in short pieces, and is dashed as one line.
    let mut next: Vec<Pos2> = Vec::new();
    // A place that shows no pointer has no sign beside it.
    let pointed = cx.painter.ctx().input(|i| i.pointer.latest_pos()).is_none_or(|at| cx.rect.contains(at));
    for overlay in &cx.tools.overlays {
        match overlay {
            Overlay::Polygon { kind, points } => {
                let screen: Vec<Pos2> = points.iter().map(|p| to_screen(*p)).collect();
                if screen.len() < 2 || !screen.iter().all(|p| usable(*p)) {
                    continue;
                }
                let edge = Stroke::new(t.snap_line_width, t.marquee_stroke);
                match kind {
                    OverlayKind::Eraser | OverlayKind::Erases if !pointed => {}
                    OverlayKind::Eraser => out.push(Shape::closed_line(screen, Stroke::new(ERASER_LINE, t.eraser))),
                    OverlayKind::Erases => out.push(Shape::closed_line(screen, Stroke::new(ERASER_LINE, t.removes))),
                    // A marquee and a zoom rectangle are convex; a lasso need not be.
                    OverlayKind::Marquee | OverlayKind::ZoomRect => out.push(Shape::convex_polygon(screen, t.marquee_fill, edge)),
                    _ => out.push(Shape::closed_line(screen, edge)),
                }
            }
            Overlay::Area { kind, path } => {
                let color = if *kind == OverlayKind::Erases { t.removes } else { t.eraser };
                out.extend(fill_shapes(cx, path, color.gamma_multiply(ERASES)));
            }
            Overlay::Line { kind, from, to } => {
                let (a, b) = (to_screen(*from), to_screen(*to));
                if !(usable(a) && usable(b)) {
                    continue;
                }
                if *kind == OverlayKind::DrawNext {
                    if next.is_empty() {
                        next.push(a);
                    }
                    next.push(b);
                    continue;
                }
                let stroke = match kind {
                    OverlayKind::KnifeLine => Stroke::new(t.selection_width, t.knife_line),
                    OverlayKind::Ruler => Stroke::new(t.measure_ruler_width, t.measure_ruler),
                    OverlayKind::DrawPreview => Stroke::new(cx.tokens.outline_width, t.draw_preview),
                    // A handle being pulled out looks like the handles of the outline.
                    OverlayKind::DrawHandle => Stroke::new(cx.tokens.handle_line_width, cx.tokens.handle_line),
                    _ => Stroke::new(t.snap_line_width, t.snap_line),
                };
                out.push(Shape::line_segment([a, b], stroke));
            }
            Overlay::Marker { kind, at } => {
                let at = to_screen(*at);
                if !usable(at) {
                    continue;
                }
                if *kind == OverlayKind::DrawHandle {
                    out.push(Shape::circle_filled(at, cx.tokens.handle_radius, cx.tokens.node_handle));
                    continue;
                }
                if *kind == OverlayKind::NewNode {
                    out.push(Shape::circle_filled(at, NEW_NODE, t.adds));
                    continue;
                }
                if *kind == OverlayKind::ComponentNode {
                    out.push(Shape::circle_filled(at, t.component_marker_radius, t.component_marker));
                    continue;
                }
                let color = match kind {
                    OverlayKind::SnapTarget | OverlayKind::SnapLine => t.snap_line,
                    OverlayKind::HoverLocked => t.locked_point,
                    _ => t.hover_point,
                };
                out.push(Shape::circle_stroke(at, t.marker_radius, Stroke::new(t.selection_width, color)));
            }
            Overlay::Sign { at, sign } => {
                let at = to_screen(*at);
                if usable(at) && pointed {
                    out.extend(sign_shapes(at, *sign, &t));
                }
            }
            // Text needs the fonts: `canvas::badges` paints these.
            Overlay::Badge { .. } => {}
        }
    }
    if next.len() > 1 {
        out.extend(Shape::dashed_line(&next, Stroke::new(t.snap_line_width, t.draw_preview), DASH, DASH_GAP));
    }
    out
}
