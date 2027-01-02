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

use glyphcraft_kit::{Cx, RowDef, Ui, told_as};
use glyphcraft_widgets::blocks::{AllMasters, warning};
use glyphcraft_widgets::form;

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
fn masters_row(ui: &mut Ui, cx: &Cx<'_>, top: f32, all: &mut bool, said: &[String]) {
    let said = said.join("\n");
    let sign = Some(said.as_str()).filter(|said| !said.is_empty());
    if cx.font().is_some_and(|font| font.masters.len() > 1) {
        if let Some(taken) = AllMasters::new(*all).sign(sign).show(ui, top) {
            *all = taken;
            ui.ctx().request_repaint();
        }
    } else if let Some(sign) = sign {
        form::row(ui, "", |ui| warning(ui, told_as(sign)));
    }
}
