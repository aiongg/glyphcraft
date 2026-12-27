//! The hints of the open letter while *Show Hints* is on: gray bands behind the outline, each with a label of its place and
//! width beside the letter. `glyphcraft_tools::hint_drag` places the labels, where the Select tool finds them too.

use egui::{Align2, FontId, Painter, Pos2, Rect, Stroke, pos2};
use glyphcraft_geom::Point;
use glyphcraft_kit::engine::cmd::layer_display::vertical_span;
use glyphcraft_kit::engine::model::LayerSide;
use glyphcraft_kit::{Value, json, size};
use glyphcraft_tools::View;
use glyphcraft_tools::hint_drag::{End, HintKind, HintMark, HintMarks};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::trimmed;

use crate::HINTS;
use crate::open::Open;

/// How thick the band of an edge without a width is, in points.
const THIN: f32 = 3.0;

fn on_screen(at: Point) -> Pos2 {
    pos2(at.x as f32, at.y as f32)
}

/// The hints of the letter; `None` while they are hidden.
pub(crate) fn marks(ui: &egui::Ui, open: &Open<'_>, asked: &Asked) -> Option<HintMarks> {
    let cx = open.page.cx;
    if !cx.is_on(HINTS) || open.side == LayerSide::Background {
        return None;
    }
    let question = json!({ "glyph": open.glyph.name, "layer": open.layer.id });
    let answer = asked.get(ui, cx, "hint.ps.listHints", &question).filter(|answer| *answer.asked == question)?;
    let hints = answer.get("hints").and_then(Value::as_array)?.iter().filter_map(HintMark::from_value).collect();
    let bottom = vertical_span(&open.doc.font, open.master).0;
    Some(HintMarks { shown: true, hints, bottom: if bottom.is_finite() { bottom } else { 0.0 }, ..HintMarks::default() })
}

/// The bands, as long as the letter's box.
pub(crate) fn bands(painter: &Painter, open: &Open<'_>, marks: &HintMarks, chosen: &std::collections::BTreeSet<usize>) {
    let look = &open.page.look;
    let (low, high) = vertical_span(&open.doc.font, open.master);
    let room = Rect::from_two_pos(open.at(0.0, low), open.at(open.layer.width, high));
    if !room.is_finite() {
        return;
    }
    for hint in &marks.hints {
        let Some(origin) = hint.origin else { continue };
        let target = hint.target().unwrap_or(origin);
        let band = if hint.horizontal {
            let (a, b) = (open.at(0.0, origin).y, open.at(0.0, target).y);
            let up = if hint.kind == HintKind::GhostTop { THIN } else { -THIN };
            let b = if hint.kind.is_ghost() { a + up } else { b };
            Rect::from_x_y_ranges(room.x_range(), a.min(b)..=a.max(b))
        } else {
            let (a, b) = (open.at(origin, 0.0).x, open.at(target, 0.0).x);
            Rect::from_x_y_ranges(a.min(b)..=a.max(b), room.y_range())
        };
        if band.is_finite() {
            let color = if chosen.contains(&hint.index) { look.hold.gamma_multiply(0.22) } else { look.quiet.gamma_multiply(0.22) };
            painter.rect_filled(band, 0.0, color);
        }
    }
}

/// A warning of the engine without its numbers of nodes: both ends of the hint are seen.
fn plain(words: &str) -> &str {
    if words.contains("which the layer does not have") {
        "One end follows a node that is gone."
    } else if words.contains("which is not an extreme") {
        "One end follows a node that isn\u{2019}t the outermost point of its curve. Hints work best at such points."
    } else if words.contains("no node lies exactly") {
        "No node lies at one edge of this hint, so it does nothing there."
    } else {
        words
    }
}

/// The labels: "80, 90" for a stem, "80" with an arrow for an edge. A red rim: the engine has a warning, which stands under
/// the pointer.
pub(crate) fn labels(ui: &egui::Ui, open: &Open<'_>, marks: &HintMarks, chosen: &std::collections::BTreeSet<usize>) {
    let (look, painter) = (&open.page.look, ui.painter());
    let view = View::new(open.scale, Point::new(f64::from(open.origin.x), f64::from(open.origin.y)));
    for hint in &marks.hints {
        let (Some(label), Some(origin)) = (marks.badge(&view, hint), hint.origin) else { continue };
        let rect = Rect::from_min_max(on_screen(label.min), on_screen(label.max));
        if !rect.is_finite() || !rect.intersects(open.page.room) {
            continue;
        }
        let on = chosen.contains(&hint.index);
        let (ground, ink) = if on { (look.hold, look.on_hold) } else { (look.pane, look.text) };
        let rim = match (on, hint.warnings.is_empty()) {
            (true, _) => look.hold,
            (false, true) => look.line,
            (false, false) => look.bad,
        };
        painter.rect(rect, 3.0, ground, Stroke::new(1.0, rim), egui::StrokeKind::Inside);
        let words = match (hint.kind, hint.size) {
            (HintKind::Stem, Some(wide)) => format!("{}, {}", trimmed(origin, 1), trimmed(wide, 1)),
            (HintKind::GhostTop, _) => format!("{} \u{2191}", trimmed(origin, 1)),
            (HintKind::GhostBottom, _) => format!("{} \u{2193}", trimmed(origin, 1)),
            _ => trimmed(origin, 1),
        };
        painter.text(rect.center(), Align2::CENTER_CENTER, words, FontId::proportional(size::SMALL), ink);
        if !hint.warnings.is_empty() && ui.rect_contains_pointer(rect) && !ui.input(|input| input.pointer.any_down()) {
            let words = hint.warnings.iter().map(|words| plain(words)).collect::<Vec<_>>().join("\n");
            egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), ui.scope_id().with(("hint", hint.index)), rect).show(|ui| ui.label(words));
        }
        // The two ends: a filled one follows a node.
        for (end, linked) in [(End::Origin, hint.origin_node.is_some()), (End::Target, hint.target_node.is_some())] {
            if let Some(at) = marks.marker(&view, hint, end).map(on_screen).filter(|at| open.page.room.contains(*at)) {
                let line = Stroke::new(1.0, look.hold);
                painter.circle(at, 3.0, if linked { look.hold } else { look.paper }, line);
            }
        }
    }
}
