//! 20.2.2 Line of text: the size and the master of the line with the cursor.

use glyphcraft_kit::{Cx, Look, Ui, all_own, fill};
use glyphcraft_widgets::blocks::line as rule;
use glyphcraft_widgets::fields::Num;

use super::choice;
use crate::head::{Head, Letters, NUMBER, row};

/// The letters of the picture.
const SAMPLE: [&str; 2] = ["A", "g"];

/// The sizes a line can have, in points for one em.
const SIZES: std::ops::RangeInclusive<f64> = 8.0..=2000.0;

pub fn show(ui: &mut Ui, cx: &Cx<'_>) {
    let Some((font, tab)) = cx.font().zip(cx.tab()) else { return };
    let Some((at, line)) = cx.line_now().and_then(|at| Some((at, tab.lines().get(at)?))) else { return };
    let own = line.master.as_ref().and_then(|id| font.masters.iter().position(|master| master.id == *id));
    let now = own.or((!font.masters.is_empty()).then_some(0));
    let master = now.and_then(|at| font.masters.get(at)).map_or("", |master| master.id.as_str());
    let name = fill!("Line {number}", number = at.saturating_add(1));
    let sample = Letters::of(cx, &SAMPLE, master);
    Head { wide: sample.paper(), ..Head::new(name.shown()) }.show(ui, |ui, paper| sample.paint(ui, cx, paper, Look::of(ui).ink));
    rule(ui);
    row(ui, "font-size", "Size and Master", |ui| {
        if let Some(new) =
            Num::new("Size", line.size).held(ui.min_rect()).between(*SIZES.start(), *SIZES.end()).unit("pt").tip("Size").show(ui, NUMBER)
            && new.is_finite()
        {
            let new = new.clamp(*SIZES.start(), *SIZES.end());
            cx.change_tab(move |tab| {
                if let Some(line) = tab.line_mut(at) {
                    line.size = new;
                }
            });
        }
        let names: Vec<&str> = font.masters.iter().map(|master| master.name.as_str()).collect();
        if let Some(master) = choice(ui, "Line Master", now, &all_own(&names)).and_then(|at| font.masters.get(at)) {
            let id = master.id.clone();
            cx.change_tab(move |tab| tab.set_master_of(at, &id));
        }
    });
}
