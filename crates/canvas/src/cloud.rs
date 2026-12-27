//! All accents that fit the selected anchors, pale at their place, while an anchor is selected or dragged.

use egui::{Ui, vec2};
use glyphcraft_kit::{Value, json};
use glyphcraft_widgets::Asked;

use crate::Page;
use crate::open::Open;

/// The most accents drawn; more of them only make a gray cloud.
const MOST: usize = 60;

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, asked: &Asked) {
    let (Some(open), Some(tab)) = (Open::of(page), page.cx.tab()) else { return };
    if tab.selection.anchors.is_empty() {
        return;
    }
    let anchors: Vec<&String> = tab.selection.anchors.iter().collect();
    let question = json!({ "glyph": open.glyph.name, "layer": open.layer.id, "anchors": anchors });
    let Some(answer) = asked.get(ui, page.cx, "anchor.markCloud", &question) else { return };
    let marks = |part: &Value| part.get("marks").and_then(Value::as_array).cloned().unwrap_or_default();
    let parts = answer.value.get("parts").and_then(Value::as_array).cloned().unwrap_or_default();
    let shade = page.look.ink.gamma_multiply(0.12);
    for mark in parts.iter().flat_map(marks).take(MOST) {
        let number = |key: &str| mark.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let Some(glyph) = mark.get("glyph").and_then(Value::as_str) else { continue };
        let at = open.origin + vec2((number("dx") * open.scale) as f32, (-number("dy") * open.scale) as f32);
        page.cx.letters.paint(ui.painter(), open.doc, glyph, &open.layer.id, at, open.scale as f32, shade);
    }
}
