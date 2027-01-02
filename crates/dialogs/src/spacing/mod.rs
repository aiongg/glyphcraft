//! The dialogs about spacing and kerning (23.3).

pub mod auto_kern;
pub mod auto_space;
pub mod clean_up;
pub mod groups;
pub mod merge;
mod pairs;
mod preview;
pub mod sample_text;
pub mod scale;
pub mod suggest;
pub mod there;
pub mod transform;

use egui::{Align, Rect, UiBuilder, pos2, vec2};
use glyphcraft_kit::{Cx, RowDef, Ui, Way, gap, size, way};
use glyphcraft_widgets::blocks::{AllMasters, warning};
use glyphcraft_widgets::form;

use preview::{Said, on_sign};

pub fn rows() -> impl Iterator<Item = RowDef> {
    transform::ROWS.into_iter().chain(sample_text::ROWS)
}

/// The masters a change is for: all of them, or the one in view.
fn masters(cx: &Cx<'_>, all: bool) -> Vec<String> {
    match cx.font() {
        Some(font) if all => font.masters.iter().map(|master| master.id.clone()).collect(),
        _ => cx.master().map(str::to_owned).into_iter().collect(),
    }
}

/// The nn button of the masters, at the end of the row that begins at `top`, with the yellow sign beside it when there is
/// something to say; a font with one master has only the sign, in a row of its own.
fn masters_row(ui: &mut Ui, cx: &Cx<'_>, top: f32, all: &mut bool, said: &[Said]) {
    let sign = on_sign(said);
    if cx.font().is_some_and(|font| font.masters.len() > 1) {
        if let Some(taken) = AllMasters::new(*all).show(ui, top) {
            *all = taken;
            ui.ctx().request_repaint();
        }
        if let Some(sign) = sign {
            let room = ui.max_rect();
            let row = Rect::from_min_size(pos2(room.left(), top), vec2(room.width(), size::control()));
            // The button is as wide as it is high.
            let beside = Way::of(row).rect(row.with_max_x(row.right() - size::control() - gap::s()));
            warning(&mut ui.new_child(UiBuilder::new().id_salt("said").max_rect(beside).layout(way::from_end(Align::Center))), sign);
        }
    } else if let Some(sign) = sign {
        form::row(ui, "", |ui| warning(ui, sign));
    }
}
