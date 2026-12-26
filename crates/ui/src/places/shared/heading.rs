//! The top of a right pane: the letter one holds, its code and its mark.

use std::sync::Arc;

use egui::{Align, Align2, Layout, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::labels::{LabelNames, Marked, given};
use crate::places::kit::{self, Way, say};
use crate::places::properties::p02_glyph::shown_code;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// The room of one mark.
const MARK: f32 = 20.0;
/// The room of the name and the code beside which the marks stand in one line.
const NAME: f32 = 120.0;

/// A line `height` high for a name, and `marks` wide the room of the marks: at its end, or on a line below in a narrow pane.
fn rooms(ui: &mut Ui, height: f32, marks: f32) -> (Rect, Rect) {
    let line = ui.allocate_space(vec2(ui.available_width(), height)).1;
    if line.width() < marks + NAME {
        let below = ui.allocate_space(vec2(line.width(), height)).1;
        return (line, Way::of(below).rect(Rect::from_min_size(below.min, vec2(marks, height))));
    }
    let (at, way) = (line.right() - marks, Way::of(line));
    (way.rect(Rect::from_min_max(line.min, pos2(at - gap::S, line.bottom()))), way.rect(Rect::from_min_max(pos2(at, line.top()), line.max)))
}

/// Draws the letter, its code and the marks one can give it.
pub fn show(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    if let Some(color) = row(ui, cx) {
        give(cx, &color);
    }
}

/// Gives the held letter the mark [`row`] returned.
pub fn give(cx: &mut PlaceCx<'_>, color: &Value) {
    let held = Arc::clone(&cx.glyph);
    cx.run("glyph.setColorLabel", json!({ "glyphs": [&*held], "color": color }));
}

/// As [`show`], for a pane that has something to finish before the letter changes: returns the mark that was pressed.
pub fn row(ui: &mut Ui, cx: &PlaceCx<'_>) -> Option<Value> {
    let look = Look::of(ui);
    let labels = LabelNames::of(ui);
    let held = Arc::clone(&cx.glyph);
    let code = cx.view.doc.font.glyph(&held).and_then(|g| shown_code(&g.unicodes)).map(|c| format!("U+{c:04X}")).unwrap_or_default();
    let now = Marked::of(cx.view.doc.font.glyph(&held).and_then(|g| g.info.color.as_ref()));
    let (marks, on) = labels.dots(Some(now), look);
    let name = cx.view.doc.show(&held);
    let mut set = None;
    inset(ui, gap::L, |ui| {
        let (line, dots) = rooms(ui, size::line(24.0), marks.len() as f32 * MARK);
        let code_wide = kit::lay(ui.painter(), &code, font(size::SMALL), look.quiet).size().x;
        let room = line.width() - code_wide - gap::S;
        let galley = kit::text::lay_in(ui.painter(), &name, bold(size::TITLE), look.text, room);
        let end = line.left() + galley.size().x + gap::S;
        let way = Way::of(line);
        let at = way.rect(Align2::LEFT_CENTER.anchor_size(line.left_center(), galley.size()));
        kit::tell_cut(ui, at, &galley, &name);
        ui.painter().galley(at.min, galley, look.text);
        say(ui, way.pos(pos2(end, line.center().y)), way.anchor(Align2::LEFT_CENTER), &code, font(size::SMALL), look.quiet);
        kit::part(ui, dots, "marks", Layout::left_to_right(Align::Center), |ui| {
            for (nth, (name, colour)) in marks.iter().enumerate() {
                // Two labels can have one name.
                let pressed = ui.push_id(nth, |ui| kit::dot(ui, name, *colour, on == Some(nth))).inner;
                // The one that is on gives nothing: another color that reads as this label stays.
                if pressed && on != Some(nth) {
                    set = Some(json!(given(nth)));
                }
            }
        });
    });
    set
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use glyphcraft_model::ColorLabel;
    use serde_json::json;

    use crate::places::testing::{go, press, rect, started};

    /// A yellow glyph reads as To check: a press on that dot leaves it yellow, one on another dot gives that label.
    #[test]
    fn a_press_on_the_label_a_glyph_has_changes_no_color() {
        let mut t = started();
        let mut window = t.ok("ui.inspect", json!({}))["places"]["window"].clone();
        window["first"]["right"] = json!({"open": true, "width": 232.0});
        t.ok("engine.execute", json!({"command": "places.arrange", "params": {"window": window}}));
        t.frames(3);
        go(&mut t, json!({"place": "weights", "glyph": "n", "view": "letter"}));
        t.ok("engine.execute", json!({"command": "glyph.setColorLabel", "params": {"glyphs": ["n"], "color": "yellow"}}));
        t.frames(3);
        for (dot, color) in [("To check", 3), ("Done", 5)] {
            press(&mut t, dot);
            let now = t.app.session.font().unwrap().glyph("n").unwrap().info.color;
            assert_eq!(now, Some(ColorLabel::Index(color)), "{dot}");
        }
    }

    #[test]
    fn the_name_and_the_code_stand_clear_of_the_marks_in_the_narrowest_pane() {
        let mut t = started();
        for view in ["letter", "word"] {
            for width in [168.0, 232.0] {
                let mut window = t.ok("ui.inspect", json!({}))["places"]["window"].clone();
                window["first"]["right"] = json!({"open": true, "width": width});
                t.ok("engine.execute", json!({"command": "places.arrange", "params": {"window": window}}));
                t.frames(3);
                // An arranged window opens with the lists of Masters, whichever view was left.
                go(&mut t, json!({"place": "weights", "glyph": "n", "view": view}));
                t.frames(6);
                let dots = rect(&mut t, "No label");
                let dots = dots.with_max_x(dots.left() + 6.0 * super::MARK);
                let pane = t.frames.ctx.content_rect().right() - width;
                let near = |text: &str| {
                    let runs = t.frames.texts();
                    let run = runs.iter().find(|r| r.text == text && r.rect.left() > pane && (r.rect.center().y - dots.center().y).abs() < 60.0);
                    run.unwrap_or_else(|| panic!("no `{text}` in {view} at {width}")).rect
                };
                let (name, code) = (near("n"), near("U+006E"));
                assert!(name.right() <= code.left(), "{view} at {width}: {name:?} {code:?}");
                assert!(!code.intersects(dots), "{view} at {width}: {code:?} {dots:?}");
            }
        }
    }
}
