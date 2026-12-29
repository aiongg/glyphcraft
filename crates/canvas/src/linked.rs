//! 3.3.4 What shows of nodes linked to a guide: a ring around each while the guide is selected, and while it is moved the place
//! where it and the letter stood before, dashed.

use std::cell::RefCell;
use std::sync::Arc;

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::engine::model::{Guide, Shape as Drawn};
use glyphcraft_kit::letters::BezPath;
use glyphcraft_tools::{GuideRef, GuideScope, Selection};
use glyphcraft_widgets::linked::{Linked, To, guide_at};

use crate::GUIDES;
use crate::open::Open;

const RING: f32 = 6.5;
const DOT: f32 = 3.4;
/// Half the side of a corner node.
const CORNER: f32 = 2.7;
/// A letter that is longer all around, in points, has too many dashes: its old place is a pale line then.
const LONGEST: f32 = 40_000.0;

/// How a linked guide and the letter were before a drag, for as long as the drag goes on.
#[derive(Default)]
pub(crate) struct Before(RefCell<Option<Was>>);

struct Was {
    glyph: String,
    layer: String,
    font: u64,
    guide: GuideRef,
    line: Guide,
    outline: Option<Arc<BezPath>>,
}

/// The selected guides with nodes of this letter linked to them, and these nodes.
fn chosen(open: &Open<'_>, selection: &Selection) -> Vec<(GuideRef, Vec<[usize; 2]>)> {
    if !open.page.cx.is_on(GUIDES) {
        return Vec::new();
    }
    let nodes = |guide: GuideRef| Linked::of(&open.doc.font, open.glyph, &open.layer, open.side, To::Guide(guide)).map(|linked| linked.nodes);
    selection.guides.iter().filter_map(|guide| Some((*guide, nodes(*guide).filter(|nodes| !nodes.is_empty())?))).collect()
}

/// The old place, behind the letter.
pub(crate) fn before(ui: &Ui, open: &Open<'_>, selection: &Selection, before: &Before) {
    let mut kept = before.0.borrow_mut();
    let moves = ui.input(|input| input.pointer.any_down()) || glyphcraft_kit::scrub::goes_on(ui.ctx());
    if !moves {
        let first = chosen(open, selection).into_iter().next();
        *kept = first.and_then(|(guide, _)| {
            Some(Was {
                glyph: open.glyph.name.to_string(),
                layer: open.layer.id.clone(),
                font: open.doc.id,
                guide,
                line: guide_at(&open.doc.font, &open.layer, guide)?.1,
                outline: open.outline(),
            })
        });
        return;
    }
    let Some(was) = kept.as_ref() else { return };
    let same =
        was.font == open.doc.id && was.glyph == open.glyph.name.as_str() && was.layer == open.layer.id && selection.guides.contains(&was.guide);
    let now = guide_at(&open.doc.font, &open.layer, was.guide).filter(|_| same);
    if now.is_none_or(|(_, now)| (now.x, now.y, now.angle) == (was.line.x, was.line.y, was.line.angle)) {
        return;
    }
    let look = &open.page.look;
    let painter = ui.painter();
    if let Some(ends) = across(painter.clip_rect(), open.at(was.line.x, was.line.y), was.line.angle) {
        painter.extend(Shape::dashed_line(&ends, Stroke::new(1.0, color(open, was.guide).gamma_multiply(0.5)), 4.0, 4.0));
    }
    let pale = Stroke::new(1.0, look.drawn.outline.gamma_multiply(0.45));
    for line in was.outline.iter().flat_map(|path| open.lines(path, pale)) {
        let Shape::Path(line) = line else { continue };
        let long: f32 = line.points.windows(2).map(|ends| ends.first().zip(ends.last()).map_or(0.0, |(a, b)| a.distance(*b))).sum();
        if long < LONGEST {
            painter.extend(Shape::dashed_line(&line.points, pale, 3.0, 2.5));
        } else {
            painter.add(Shape::Path(line));
        }
    }
}

/// The rings, in front of the nodes.
pub(crate) fn rings(painter: &Painter, open: &Open<'_>, selection: &Selection) {
    let seen = painter.clip_rect().expand(RING);
    for (guide, nodes) in chosen(open, selection) {
        let color = color(open, guide);
        for [shape, node] in nodes {
            let Some(Drawn::Path(path)) = open.layer.shapes.get(shape) else { continue };
            let Some((node, smooth)) = path.settled().nodes.get(node).map(|node| ((node.x, node.y), node.smooth)) else { continue };
            let at = open.at(node.0, node.1);
            if !seen.contains(at) {
                continue;
            }
            painter.circle_stroke(at, RING, Stroke::new(1.1, color));
            if smooth {
                painter.circle_filled(at, DOT, color);
            } else {
                painter.rect_filled(Rect::from_center_size(at, egui::Vec2::splat(2.0 * CORNER)), 0.0, color);
            }
        }
    }
}

fn color(open: &Open<'_>, guide: GuideRef) -> Color32 {
    match guide.scope {
        GuideScope::Local => open.page.look.drawn.guide,
        GuideScope::Global => open.page.look.drawn.font_guide,
    }
}

/// Where a line through `at` crosses `room`, with some more at both ends. `None` when it is far away.
fn across(room: Rect, at: Pos2, angle: f64) -> Option<[Pos2; 2]> {
    let (sin, cos) = (angle.to_radians() as f32).sin_cos();
    let along = vec2(cos, -sin);
    let middle = at + along * (room.center() - at).dot(along);
    let reach = room.size().length();
    let far = middle.distance(room.center());
    (far.is_finite() && far < reach).then(|| [middle - along * reach, middle + along * reach].map(|end| pos2(end.x, end.y)))
}
