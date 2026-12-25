//! The top of a right pane: the letter one holds, its code and its mark.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Layout, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::letters::{LetterWords, MARK_LABELS, mark_of};
use crate::places::kit::{self, Way, say};
use crate::places::properties::p02_glyph::shown_code;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// The room of the marks.
const MARKS: f32 = 80.0;
/// The least width at which the marks stand in the line of the name.
const ONE_LINE: f32 = MARKS + 120.0;

/// A line `height` high for a name, and the room of the marks: at its end, or on a line below in a narrow pane.
pub fn rooms(ui: &mut Ui, height: f32) -> (Rect, Rect) {
    let line = ui.allocate_space(vec2(ui.available_width(), height)).1;
    if line.width() < ONE_LINE {
        let below = ui.allocate_space(vec2(line.width(), height)).1;
        return (line, Way::of(below).rect(Rect::from_min_size(below.min, vec2(MARKS, height))));
    }
    let (at, way) = (line.right() - MARKS, Way::of(line));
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
    let held = Arc::clone(&cx.focus.glyph);
    cx.run("glyph.setColorLabel", json!({ "glyphs": [&*held], "color": color }));
}

/// As [`show`], for a pane that has something to finish before the letter changes: returns the mark that was pressed.
pub fn row(ui: &mut Ui, cx: &PlaceCx<'_>) -> Option<Value> {
    let look = Look::of(ui);
    let marks = Env::of(ui).words::<LetterWords>();
    let held = Arc::clone(&cx.focus.glyph);
    let code = cx.view.doc.font.glyph(&held).and_then(|g| shown_code(&g.unicodes)).map(|c| format!("U+{c:04X}")).unwrap_or_default();
    let now = cx.view.doc.font.glyph(&held).and_then(|g| mark_of(g.info.color.as_ref()));
    let name = cx.view.doc.show(&held);
    let mut set = None;
    inset(ui, gap::L, |ui| {
        let (line, dots) = rooms(ui, size::line(24.0));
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
            if kit::dot(ui, marks.no_mark.as_str(), None, now.is_none()) {
                set = Some(Value::Null);
            }
            for (i, (colour, label)) in look.marks.iter().zip(MARK_LABELS).enumerate() {
                if kit::dot(ui, marks.mark(i), Some(*colour), now == Some(i)) {
                    set = Some(json!(label));
                }
            }
        });
    });
    set
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use serde_json::json;

    use crate::places::testing::{go, rect, started};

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
                let dots = rect(&mut t, "No mark");
                let dots = dots.with_max_x(dots.left() + super::MARKS);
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
