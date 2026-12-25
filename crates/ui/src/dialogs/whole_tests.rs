//! Every dialog is whole: it stands inside the window, none of its words is cut at a side, and its bottom row of buttons
//! shows from edge to edge. What is longer than the window scrolls over that row.

use egui::{Rect, Vec2, pos2, vec2};
use glyphcraft_model::{Component, Shape};
use serde_json::{Value, json};

use super::closing_tests::app;
use super::form;
use crate::testing::{SCREEN, TestApp};

/// The windows a dialog has to fit in, in points, with their scale: a laptop's, the same at 200 %, and the smallest the app
/// can be made, as when the whole interface is enlarged there.
pub(crate) const WINDOWS: [(Vec2, f32); 3] = [(vec2(1180.0, 760.0), 1.0), (vec2(1180.0, 760.0), 2.0), (vec2(640.0, 400.0), 2.0)];

/// Makes the window of `t` one of [`WINDOWS`].
pub(crate) fn resize(t: &mut TestApp, (size, scale): (Vec2, f32)) {
    t.frames.window(size);
    t.frames.pixels_per_point(scale);
    t.frames(3);
}

/// Gives `t` the window the tests have.
pub(crate) fn as_before(t: &mut TestApp) {
    resize(t, (Vec2::from(SCREEN), 1.0));
}

struct Part {
    role: String,
    label: String,
    rect: Rect,
    shows: bool,
}

fn parts(t: &mut TestApp) -> Vec<Part> {
    let all = t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().cloned().unwrap_or_default();
    let part = |e: &Value| {
        let [x0, y0, x1, y1]: [f32; 4] = serde_json::from_value(e["rect"].clone()).ok()?;
        let text = |key: &str| e[key].as_str().unwrap_or_default().to_string();
        Some(Part { role: text("role"), label: text("label"), rect: Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), shows: e["visible"] == true })
    };
    all.iter().filter_map(part).collect()
}

/// What is cut off in the dialog that shows. Its last row holds one of the buttons `last`; none: it has no such row.
pub(crate) fn cut_off(t: &mut TestApp, window: Vec2, last: &[&str]) -> Vec<String> {
    let all = parts(t);
    let Some(nth) = all.iter().rposition(|part| part.role == "dialog" || part.role == "alertDialog") else {
        return vec!["no dialog shows".into()];
    };
    // What is in it follows it; what comes before is the window behind it.
    let (dialog, all) = (all[nth].rect, &all[nth + 1..]);
    let mut wrong = Vec::new();
    if !Rect::from_min_size(egui::Pos2::ZERO, window).expand(0.5).contains_rect(dialog) {
        wrong.push(format!("it stands at {dialog}, outside the window"));
    }
    let inside: Vec<&Part> = all.iter().filter(|part| dialog.expand(0.5).contains(part.rect.center())).collect();
    let painted = t.frames.texts();
    // The runs that write the name of `part`, with the part of the window each was painted in.
    let runs = |part: &Part| -> Vec<(Rect, Rect)> {
        let of = painted.iter().filter(|run| run.text == part.label && part.rect.expand(1.0).contains(run.rect.center()));
        of.map(|run| (run.rect, run.clip)).collect()
    };
    let words = ["button", "label", "heading", "tab", "checkBox", "radioButton"];
    for part in inside.iter().filter(|part| part.shows && words.contains(&part.role.as_str())) {
        let runs = runs(part);
        let whole = |(rect, clip): &(Rect, Rect)| rect.left() >= clip.left() - 0.5 && rect.right() <= clip.right() + 0.5;
        if !runs.is_empty() && !runs.iter().any(whole) {
            wrong.push(format!("{} `{}` is cut at a side: {runs:?}", part.role, part.label));
        }
    }
    if last.is_empty() {
        return wrong;
    }
    let buttons = || inside.iter().filter(|part| part.role == "button");
    let Some(leaves) = buttons().rev().find(|part| !part.label.is_empty() && last.contains(&part.label.as_str())) else {
        wrong.push(format!("none of {last:?} is in it"));
        return wrong;
    };
    let row = leaves.rect.center().y;
    for part in buttons().filter(|part| (part.rect.center().y - row).abs() < 4.0) {
        let whole = |(_, clip): &(Rect, Rect)| clip.expand(0.5).contains_rect(part.rect);
        let runs = runs(part);
        // What is scrolled away under the row: the area it is painted in ends before the row, where the button that leaves shows.
        if leaves.shows && !runs.is_empty() && runs.iter().all(|(_, clip)| !clip.y_range().contains(row)) {
            continue;
        }
        if !part.shows || !dialog.expand(0.5).contains_rect(part.rect) || (!runs.is_empty() && !runs.iter().any(whole)) {
            wrong.push(format!("the button `{}` at {} is cut off: {runs:?}", part.label, part.rect));
        }
    }
    wrong
}

/// Which glyphs are built from the removed ones decides between Remove and Decompose: the sentence that names them is in
/// view as the dialog opens, however long it is and whatever else is asked.
#[test]
fn remove_glyphs_names_the_glyphs_built_from_them() {
    let mut t = app(
        Some(|session| {
            session
                .edit("composites", |font| {
                    for at in 0..12 {
                        let name = format!("A.alternate.with.a.long.name.{at}");
                        font.add_glyph(&name, Vec::new(), 600.0)?;
                        font.glyph_mut(&name)?.layer_mut("m01").unwrap().shapes = vec![Shape::Component(Component::new("A", 0.0, 0.0))];
                        font.glyph_mut(&name)?.info.metrics_keys.left = Some("=A".into());
                    }
                    Ok(())
                })
                .map_or_else(|e| panic!("{e}"), drop);
        }),
        true,
    );
    for window in WINDOWS {
        resize(&mut t, window);
        assert!(form::open_command(&mut t.app, &json!({"dialog": "dialog.removeGlyph", "params": {"glyphs": ["A"]}})).is_ok());
        t.frames(4);
        let whole = t.frames.texts().iter().any(|run| run.text.starts_with("Used as a component in") && run.clip.expand(0.5).contains_rect(run.rect));
        assert!(whole, "{window:?}");
        t.ok("ui.dialog.cancel", json!({}));
        t.frames(4);
    }
}
