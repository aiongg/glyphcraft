//! What a tool asks to draw while it works: the selection frame, the line of the knife, snapping lines, a new node, the
//! numbers beside the pointer.

use egui::{Align2, FontId, Pos2, Shape, Stroke, Ui, vec2};
use glyphcraft_geom::Point;
use glyphcraft_kit::{gap, size};
use glyphcraft_tools::{Overlay, OverlayKind};

use crate::Page;

/// Farther away egui's triangles go wrong.
const FAR: f32 = 1e6;

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, overlays: &[Overlay], at: &dyn Fn(f64, f64) -> Pos2) {
    let (painter, look) = (ui.painter(), &page.look);
    let place = |point: &Point| at(point.x, point.y);
    let near = |at: &Pos2| at.x.abs() < FAR && at.y.abs() < FAR;
    let thin = Stroke::new(1.0, look.hold);
    let mut way: Vec<Pos2> = Vec::new();
    for overlay in overlays {
        match overlay {
            Overlay::Polygon { kind, points } => {
                let points: Vec<Pos2> = points.iter().map(place).collect();
                if points.len() < 2 || !points.iter().all(near) {
                    continue;
                }
                painter.add(match kind {
                    OverlayKind::Marquee => Shape::convex_polygon(points, look.hold.gamma_multiply(0.12), thin),
                    _ => Shape::closed_line(points, thin),
                });
            }
            Overlay::Line { kind, from, to } => {
                let ends = [place(from), place(to)];
                if !ends.iter().all(near) {
                    continue;
                }
                if *kind == OverlayKind::DrawNext {
                    way.extend(ends);
                    continue;
                }
                let stroke = match kind {
                    OverlayKind::DrawHandle => Stroke::new(1.0, look.quiet),
                    OverlayKind::DrawPreview => Stroke::new(1.0, look.ink),
                    OverlayKind::SnapLine | OverlayKind::SnapTarget => Stroke::new(1.0, look.warn),
                    _ => thin,
                };
                painter.line_segment(ends, stroke);
            }
            Overlay::Marker { kind, at } => {
                let at = place(at);
                match kind {
                    _ if !near(&at) => {}
                    OverlayKind::DrawHandle => _ = painter.circle_filled(at, 2.5, look.quiet),
                    OverlayKind::NewNode => _ = painter.circle_filled(at, 3.0, look.good),
                    OverlayKind::ComponentNode => _ = painter.circle_filled(at, 2.0, look.quiet),
                    OverlayKind::SnapLine | OverlayKind::SnapTarget => _ = painter.circle_stroke(at, 6.0, Stroke::new(1.0, look.warn)),
                    _ => _ = painter.circle_stroke(at, 6.0, thin),
                }
            }
            Overlay::Badge { at, text } => {
                let at = place(at) + vec2(gap::L, gap::L);
                if near(&at) {
                    let galley = painter.layout_no_wrap(text.clone(), FontId::proportional(size::SMALL), look.pane);
                    let ground = Align2::LEFT_TOP.anchor_size(at, galley.size()).expand2(vec2(gap::XS, 2.0));
                    painter.rect_filled(ground, size::RADIUS, look.text);
                    painter.galley(at, galley, look.pane);
                }
            }
            Overlay::Area { .. } | Overlay::Sign { .. } => {}
        }
    }
    if way.len() > 1 {
        painter.extend(Shape::dashed_line(&way, thin, 4.0, 3.0));
    }
}
