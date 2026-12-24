//! The top of a right pane: the letter one holds, its code and its mark.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Layout, Rect, Ui, pos2, vec2};
use serde_json::{Value, json};

use super::letters::{LetterWords, MARK_LABELS, mark_of};
use crate::places::kit::{self, say};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// The room of the marks.
const MARKS: f32 = 80.0;

/// Draws the letter, its code and the marks one can give it.
pub fn show(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let look = Look::of(ui);
    let marks = Env::of(ui).words::<LetterWords>();
    let held = Arc::clone(&cx.focus.glyph);
    let code = cx.view.doc.order.entry(&held).and_then(|e| e.code).map(|c| format!("U+{c:04X}")).unwrap_or_default();
    let now = cx.view.doc.font.glyph(&held).and_then(|g| mark_of(g.info.color.as_ref()));
    let name = cx.view.doc.show(&held);
    let mut set = None;
    inset(ui, gap::L, |ui| {
        let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
        let dots = Rect::from_min_max(pos2(rect.right() - MARKS, rect.top()), rect.max);
        let code_wide = kit::lay(ui.painter(), &code, font(size::SMALL), look.quiet).size().x;
        let room = dots.left() - rect.left() - code_wide - 2.0 * gap::S;
        let galley = kit::text::lay_in(ui.painter(), &name, bold(size::TITLE), look.text, room);
        let end = rect.left() + galley.size().x + gap::S;
        ui.painter().galley(Align2::LEFT_CENTER.anchor_size(rect.left_center(), galley.size()).min, galley, look.text);
        say(ui, pos2(end, rect.center().y), Align2::LEFT_CENTER, &code, font(size::SMALL), look.quiet);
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
    if let Some(color) = set {
        cx.run("glyph.setColorLabel", json!({ "glyphs": [&*held], "color": color }));
    }
}
