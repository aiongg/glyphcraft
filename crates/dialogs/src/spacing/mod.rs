//! The dialogs about spacing and kerning (23.3).

pub mod auto_kern;
pub mod auto_space;
pub mod clean_up;
pub mod groups;
pub mod merge;
pub mod other_form;
mod pairs;
mod preview;
pub mod sample_text;
pub mod scale;
pub mod suggest;
pub mod there;
pub mod transform;

use glyphcraft_kit::{Cx, RowDef, Ui};
use glyphcraft_widgets::blocks::{Masters, warning};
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

/// The row that asks for the masters, with the yellow sign when there is something to say; a font with one master has only the
/// sign.
fn masters_row(ui: &mut Ui, cx: &Cx<'_>, all: &mut bool, said: &[String]) {
    let said = said.join("\n");
    let sign = Some(said.as_str()).filter(|said| !said.is_empty());
    let now = cx.font().zip(cx.master()).and_then(|(font, id)| font.masters.iter().find(|master| master.id == id).filter(|_| font.masters.len() > 1));
    if let Some(master) = now {
        form::row(ui, "Masters", |ui| {
            if let Some(taken) = Masters::new(&master.name, *all).sign(sign).show(ui) {
                *all = taken;
            }
        });
    } else if let Some(sign) = sign {
        form::row(ui, "", |ui| warning(ui, sign));
    }
}
