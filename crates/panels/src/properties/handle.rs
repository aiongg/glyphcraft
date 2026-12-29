//! 20.2 Properties of one handle: how long it is and where it points from its node. A typed number moves the handle.

use glyphcraft_kit::{Cx, Ui, json};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::{Num, above_zero};
use glyphcraft_widgets::handle::Handle;

use super::path::Chosen;
use crate::head::{NUMBER, row};
use crate::target::with;

#[derive(Default)]
pub struct Handles(Asked);

impl Handles {
    /// Draws nothing unless one handle is selected.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
        let [at] = chosen.nodes.as_slice() else { return };
        let off_curve = super::path::path(chosen.shapes, at.0).and_then(|path| path.nodes.get(at.1)).is_some_and(|node| !node.on_curve());
        if chosen.whole || !off_curve {
            return;
        }
        let target = json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "points": [at]});
        let Some(answer) = self.0.get(ui, cx, "selection.describe", &target) else { return };
        // An answer can be a frame older than the selection.
        if *answer.asked != target {
            return;
        }
        let Some(handle) = answer.get("selection").and_then(Handle::of) else { return };
        let open = cx.font().and_then(|font| font.glyph(chosen.glyph)).is_some_and(|glyph| !glyph.info.locked);
        let of = target.to_string();
        let set = |to: [f64; 2]| cx.run("selection.setPosition", with(target.clone(), json!({"x": to[0], "y": to[1]})));
        row(ui, "tool-measure", "Length of the Handle", |ui| {
            let field = Num::new("Length of the Handle", handle.length()).decimals(1).enabled(open && handle.length() > 0.0).of(&of);
            let entered = field.show(ui, NUMBER);
            if let Some(to) = above_zero(cx, "Length", entered).and_then(|new| handle.with_length(new)) {
                set(to);
            }
        });
        row(ui, "angle", "Angle of the Handle", |ui| {
            let now = handle.angle();
            let field = Num::maybe("Angle of the Handle", now).decimals(1).enabled(open && now.is_some()).of(&of);
            if let Some(new) = field.unit("°").show(ui, NUMBER) {
                set(handle.with_angle(new));
            }
        });
    }
}
