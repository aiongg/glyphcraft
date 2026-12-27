//! 19.1.7 Foot of the Glyphs view: the count, the size of the cells and the three views.

use egui::{Align, Layout, Rect, UiBuilder, vec2};
use glyphcraft_kit::controls::{caption, icon_button};
use glyphcraft_kit::{Cx, Look, Ui, gap};

use crate::Glyphs;

impl Glyphs {
    pub(crate) fn foot(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.frame);
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
        let inner = rect.shrink2(vec2(gap::S, 0.0));
        let count = cx.font().map_or(0, |font| font.glyphs.len());
        let mut row = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)).id_salt("foot"));
        let words = match cx.stand.picked.len() {
            0 => format!("{count} glyphs"),
            picked => format!("{picked} of {count} glyphs selected"),
        };
        caption(&mut row, &words);
        let mut end = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)).id_salt("foot.end"));
        icon_button(&mut end, "view-table", "Table", false);
        if icon_button(&mut end, "view-list", "Grid with Details", true) {
            self.details = true;
        }
        if icon_button(&mut end, "view-grid", "Grid", true) {
            self.details = false;
        }
        end.add_space(gap::S);
        end.spacing_mut().slider_width = 110.0;
        end.add(egui::Slider::new(&mut self.side, 40.0..=200.0).show_value(false));
    }
}
