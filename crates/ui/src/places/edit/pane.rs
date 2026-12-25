//! What of the line in use has no field at its label: height lines and color, in the right pane, whatever tool is on.

use craft::ui::runtime::env::Env;
use egui::{Ui, vec2};

use super::texts::Look;
use super::{Canvas, EditWords};
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::tokens::gap;

pub fn this_text(ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<EditWords>();
    let Some((id, heights, black)) = canvas.text().map(|text| (text.id, text.heights, text.black)) else { return };
    let colored = canvas.colored(id, cx);
    cx.section(ui, "thisText", words.this_text.as_str(), None, false, |ui, cx| {
        ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
        if kit::switch(ui, words.height_lines.as_str(), heights) {
            canvas.look(id, Look::Heights(!heights), cx);
        }
        if colored && kit::switch(ui, words.in_color.as_str(), !black) {
            canvas.look(id, Look::Black(!black), cx);
        }
    });
}
