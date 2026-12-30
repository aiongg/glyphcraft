//! *Show Master Compatibility*: the other masters stand pale beside the open letter. Green segments match, red ones don't,
//! yellow ones match but turn much. Lines join the start nodes, numbered in the order of the shapes, and the anchors.

use egui::{Align2, FontId, Pos2, Shape, Stroke, Ui, vec2};
use glyphcraft_kit::engine::model::LayerSide;
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::{Value, gap, json, size};
use glyphcraft_widgets::Asked;

use crate::open::Open;
use crate::{COMPATIBILITY, Page, behind};

const SEGMENT: f32 = 2.0;
/// The most outlines and segments drawn.
const MOST: usize = 4_000;

/// Whether the masters stand in the place of the neighbours of the open letter.
pub(crate) fn is_on(page: &Page<'_>) -> bool {
    page.cx.is_on(COMPATIBILITY)
        && page.cx.font().is_some_and(|font| font.masters.len() > 1)
        && Open::of(page).is_some_and(|open| open.side == LayerSide::Foreground)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

fn pair(value: Option<&Value>) -> Option<(f64, f64)> {
    let pair = value?.as_array()?;
    Some((pair.first()?.as_f64()?, pair.get(1)?.as_f64()?))
}

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, asked: &Asked) {
    if !is_on(page) {
        return;
    }
    let (Some(open), Some(tab)) = (Open::of(page), page.cx.tab()) else { return };
    let look = &page.look;
    let points: Vec<[usize; 2]> = tab.selection.points.iter().map(|(shape, node)| [*shape, *node]).collect();
    let question = json!({ "glyph": open.glyph.name, "layer": open.layer.id, "points": points });
    let Some(answer) = asked.get(ui, page.cx, "interpolation.compatibilityView", &question) else { return };
    let painter = ui.painter();
    let small = FontId::proportional(size::SMALL);
    let at = |at: (f64, f64)| -> Option<Pos2> {
        let at = open.at(at.0, at.1);
        (at.x.abs() < 1e6 && at.y.abs() < 1e6).then_some(at)
    };
    let mut drawn = 0_usize;
    for layer in list(&answer.value, "layers") {
        let current = layer.get("current").and_then(Value::as_bool) == Some(true);
        let offset = pair(layer.get("offset")).unwrap_or_default();
        if !current {
            for shape in list(layer, "shapes") {
                let Some(outline) = shape.get("outline").and_then(Value::as_str).and_then(|path| BezPath::from_svg(path).ok()) else { continue };
                glyphcraft_kit::letters::fill(painter, &outline, open.origin, open.scale as f32, look.ink.gamma_multiply(0.12));
            }
            if let (Some(title), Some(at)) = (layer.get("title").and_then(Value::as_str), at((offset.0, offset.1 + behind::top(&open)))) {
                painter.text(at - vec2(0.0, gap::s()), Align2::LEFT_BOTTOM, title, small.clone(), look.quiet);
            }
        }
        for segment in list(layer, "segments") {
            drawn = drawn.saturating_add(1);
            if drawn > MOST {
                return;
            }
            let color = match segment.get("state").and_then(Value::as_str) {
                Some("incompatible") => look.bad,
                Some("turns") => look.unsaved,
                _ => look.good,
            };
            if let Some(path) = segment.get("path").and_then(Value::as_str).and_then(|path| BezPath::from_svg(path).ok()) {
                painter.extend(open.lines(&path, Stroke::new(SEGMENT, color)));
            }
        }
    }
    let links = list(&answer.value, "links").iter().map(|link| (link, false)).chain(list(&answer.value, "probe").iter().map(|link| (link, true)));
    for (link, chosen) in links {
        let ends: Vec<Pos2> = list(link, "ends").iter().filter_map(|end| at(pair(end.get("at"))?)).collect();
        let anchor = link.get("kind").and_then(Value::as_str) == Some("anchor");
        let line = Stroke::new(1.0, if chosen { look.hand } else { look.dot });
        if anchor {
            painter.extend(Shape::dashed_line(&ends, line, 4.0, 3.0));
        } else {
            painter.add(Shape::line(ends.clone(), line));
        }
        painter.extend(ends.iter().map(|end| Shape::circle_filled(*end, 2.5, line.color)));
        for wrong in list(link, "mismatches") {
            if let (Some(name), Some(at)) = (wrong.get("name").and_then(Value::as_str), pair(wrong.get("at")).and_then(at)) {
                painter.text(at + vec2(gap::s(), 0.0), Align2::LEFT_CENTER, name, small.clone(), look.bad);
            }
        }
    }
    // The number of each shape, in the open letter.
    let own = list(&answer.value, "layers").iter().find(|layer| layer.get("current").and_then(Value::as_bool) == Some(true));
    for shape in own.map(|own| list(own, "shapes")).unwrap_or_default() {
        let slot = shape.get("slot").and_then(Value::as_u64).unwrap_or(0).saturating_add(1);
        if let Some(at) = pair(shape.get("label")).and_then(at) {
            let at = at - vec2(gap::m(), gap::m());
            painter.circle_filled(at, 8.0, look.hand);
            painter.text(at, Align2::CENTER_CENTER, slot, small.clone(), look.paper);
        }
    }
}
