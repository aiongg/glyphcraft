//! 19.2.2 Fields of the selection: place, size and angle, then align, flip and combine. What doesn't apply is gray.

use glyphcraft_kit::controls::{caption, icon_button, number};
use glyphcraft_kit::{Cx, Part, Ui, gap};

const NUMBER: f32 = 52.0;
const BUTTONS: &[&[(&str, &str)]] = &[
    &[
        ("objalign-left", "Align Left"),
        ("objalign-hcenter", "Align Center"),
        ("objalign-right", "Align Right"),
        ("objalign-top", "Align Top"),
        ("objalign-vcenter", "Align Middle"),
        ("objalign-bottom", "Align Bottom"),
    ],
    &[("flip-horizontal", "Flip Horizontally"), ("flip-vertical", "Flip Vertically")],
    &[("pf-subtract", "Subtract"), ("pf-intersect", "Intersect")],
];

pub struct Selection;

impl Part for Selection {
    fn show(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        for name in ["X", "Y", "W", "H", "Angle"] {
            caption(ui, if name == "Angle" { "∠" } else { name });
            number(ui, name, None, false, NUMBER);
        }
        for group in BUTTONS {
            ui.add_space(gap::S);
            for (icon, tip) in *group {
                icon_button(ui, icon, tip, false);
            }
        }
    }
}
