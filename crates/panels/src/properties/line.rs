//! 20.2.2 Line of text: the size and the master of the line with the cursor.

use glyphcraft_kit::{Cx, Ui, size};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::row;

use super::choice;

/// The sizes a line can have, in points for one em.
const SIZES: std::ops::RangeInclusive<f64> = 8.0..=2000.0;

pub fn show(ui: &mut Ui, cx: &Cx<'_>) {
    let Some((font, tab)) = cx.font().zip(cx.tab()) else { return };
    let Some(line) = tab.lines().get(tab.line_now()) else { return };
    row(ui, "Size", |ui| {
        if let Some(new) = Num::new("Size", line.size).unit("pt").show(ui, ui.available_width().min(size::CONTROL * 3.0))
            && new.is_finite()
        {
            let new = new.clamp(*SIZES.start(), *SIZES.end());
            cx.change_tab(move |tab| {
                if let Some(line) = tab.line_mut(tab.line_now()) {
                    line.size = new;
                }
            });
        }
    });
    let names: Vec<&str> = font.masters.iter().map(|master| master.name.as_str()).collect();
    let own = line.master.as_ref().and_then(|id| font.masters.iter().position(|master| master.id == *id));
    let now = own.or((!font.masters.is_empty()).then_some(0));
    row(ui, "Master", |ui| {
        if let Some(master) = choice(ui, "Line Master", now, &names).and_then(|at| font.masters.get(at)) {
            let id = master.id.clone();
            cx.change_tab(move |tab| tab.set_line_master(&id));
        }
    });
}
