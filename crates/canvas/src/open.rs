//! The open letter: its box and heights, the pale fill, the outline, nodes and handles.

use egui::{Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, Ui, Vec2, pos2, vec2};
use glyphcraft_kit::engine::model::shown_metrics::shown_metrics;
use glyphcraft_kit::engine::model::{self, Node, NodeKind};
use glyphcraft_kit::letters::flatten;
use glyphcraft_kit::{Tool, size};
use glyphcraft_tools::Overlay;
use kurbo::Affine;

use crate::{METRICS, Page, marks};

/// A node and a handle, from the middle to the edge.
const NODE: f32 = 3.5;
const HANDLE: f32 = 2.5;

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, overlays: &[Overlay]) {
    let cx = page.cx;
    if cx.tool() == Tool::Text {
        return;
    }
    let (Some(doc), Some(tab)) = (cx.doc(), cx.tab()) else { return };
    let Some((row, letter)) = tab.open_place().and_then(|place| page.plan.letter(place)) else { return };
    let (Some(glyph), Ok(master)) = (doc.font.glyph(&letter.glyph), doc.font.master(&row.master)) else { return };
    let Some(layer) = glyph.layers.iter().find(|layer| layer.id == row.master) else { return };
    let painter = ui.painter();
    let look = &page.look;
    let scale = row.scale * page.camera.scale;
    let origin = page.screen(letter.x, letter.baseline);
    let at = |x: f64, y: f64| pos2(origin.x + (x * scale) as f32, origin.y - (y * scale) as f32);
    let (left, right) = (origin.x, at(layer.width, 0.0).x);

    if cx.is_on(METRICS) {
        let line = Stroke::new(1.0, look.level);
        let heights = shown_metrics(&doc.font, master, glyph, None);
        for metric in &heights {
            let y = at(0.0, metric.y).y;
            painter.hline(left..=right, y, line);
            // The numbers of the heights only where there is room for them.
            if scale > 0.3 {
                let words = format!("{}", metric.y.round());
                painter.text(pos2(left - 4.0, y), Align2::RIGHT_CENTER, words, FontId::proportional(size::SMALL), look.quiet);
            }
        }
        let y = |pick: fn(f64, f64) -> f64| heights.iter().map(|metric| metric.y).reduce(pick);
        if let Some((low, high)) = y(f64::min).zip(y(f64::max)) {
            let sides = at(0.0, high).y..=at(0.0, low).y;
            painter.vline(left, sides.clone(), line);
            painter.vline(right, sides, line);
        }
    }

    cx.letters.paint(painter, doc, &letter.glyph, &row.master, origin, scale as f32, look.ink.gamma_multiply(0.12));
    if let Some(path) = cx.letters.outline(doc, &letter.glyph, &row.master) {
        let placed = Affine::new([scale, 0.0, 0.0, -scale, f64::from(origin.x), f64::from(origin.y)]);
        for contour in flatten(&path, placed) {
            painter.add(Shape::line(contour, Stroke::new(1.0, look.ink)));
        }
    }
    for (index, shape) in layer.shapes.iter().enumerate() {
        if let model::Shape::Path(path) = shape {
            nodes(ui, page, &path.nodes, path.closed, &at, &|node| tab.selection.points.contains(&(index, node)));
        }
    }
    marks::paint(ui, page, overlays, &at);
}

fn nodes(ui: &Ui, page: &Page<'_>, nodes: &[Node], closed: bool, at: &dyn Fn(f64, f64) -> Pos2, chosen: &dyn Fn(usize) -> bool) {
    let painter = ui.painter();
    let look = &page.look;
    let place = |node: &Node| at(node.x, node.y);
    let count = nodes.len();
    let beside = |index: usize, forward: bool| {
        let other = if forward { index.checked_add(1).filter(|next| *next < count) } else { index.checked_sub(1) };
        other.or_else(|| closed.then(|| if forward { 0 } else { count.saturating_sub(1) })).and_then(|other| nodes.get(other))
    };
    let clip = painter.clip_rect().expand(8.0);
    for (index, node) in nodes.iter().enumerate().filter(|(_, node)| node.kind == NodeKind::OffCurve) {
        for other in [beside(index, false), beside(index, true)].into_iter().flatten().filter(|other| other.kind != NodeKind::OffCurve) {
            painter.line_segment([place(node), place(other)], Stroke::new(1.0, look.quiet));
        }
    }
    for (index, node) in nodes.iter().enumerate().filter(|(_, node)| clip.contains(place(node))) {
        let centre = place(node);
        // A selected node is full, the others have paper inside.
        let full = chosen(index);
        let colour = match node.kind {
            NodeKind::OffCurve => look.quiet,
            _ if node.smooth => look.good,
            _ => look.hold,
        };
        let (inside, edge) = if full { (look.hold, Stroke::new(1.5, look.hold)) } else { (look.paper, Stroke::new(1.25, colour)) };
        let more = if full { 1.0 } else { 0.0 };
        match node.kind {
            NodeKind::OffCurve => _ = painter.circle(centre, HANDLE + more, inside, edge),
            _ if index.checked_add(1) == Some(count) && closed => start(ui, centre, nodes.first().map(place), inside, edge),
            _ if node.smooth => _ = painter.circle(centre, NODE + more, inside, edge),
            _ => {
                _ = painter.rect(Rect::from_center_size(centre, Vec2::splat((NODE + more) * 2.0 - 1.0)), 0.0, inside, edge, egui::StrokeKind::Middle)
            }
        }
    }
}

/// The start node: a triangle that points where the path goes.
fn start(ui: &Ui, centre: Pos2, next: Option<Pos2>, inside: Color32, edge: Stroke) {
    let along = next.map_or(vec2(1.0, 0.0), |next| (next - centre).normalized()) * (NODE * 1.8);
    let across = along.rot90() * 0.75;
    let corners = vec![centre + along, centre - along * 0.6 + across, centre - along * 0.6 - across];
    ui.painter().add(Shape::convex_polygon(corners, inside, edge));
}
