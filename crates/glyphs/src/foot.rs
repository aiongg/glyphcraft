//! 19.1.7 Foot of the Glyphs view: the count, the size of the cells and the three views.

use egui::{Align, Layout, Rect, UiBuilder, vec2};
use glyphcraft_kit::controls::{bare_slider, caption, icon_button, icon_toggle};
use glyphcraft_kit::{Cx, Look, Ui, gap, unsorted};

use glyphcraft_widgets::acting;
use glyphcraft_widgets::offer::ADD_GLYPHS;

use crate::shown::List;
use crate::zoom::SIDES;
use crate::{Glyphs, Show};

impl Glyphs {
    pub(crate) fn foot(&mut self, ui: &mut Ui, rect: Rect, cx: &Cx<'_>, list: &List) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.frame);
        ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
        let inner = rect.shrink2(vec2(gap::s(), 0.0));
        let total = cx.font().map_or(0, |font| font.glyphs.len());
        let picked = acting::chosen(cx).len();
        let there = list.len().saturating_sub(list.set.missing.len());
        let mut words = if there == total { format!("{total} glyphs") } else { format!("{there} of {total} glyphs shown") };
        if picked > 0 {
            words = format!("{picked} selected · {words}");
        }
        let mut row = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)).id_salt("foot"));
        if icon_button(&mut row, "plus", "Add Glyphs\u{2026}", true) {
            cx.open(ADD_GLYPHS);
        }
        caption(&mut row, unsorted(&words));
        let mut end = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)).id_salt("foot.end"));
        for (show, icon, tip) in
            [(Show::Table, "view-table", "Table"), (Show::Details, "view-list", "Grid with Details"), (Show::Grid, "view-grid", "Grid")]
        {
            if icon_toggle(&mut end, icon, tip, self.show == show) && self.show != show {
                self.show = show;
                // The selected glyph stays in sight.
                self.reveal = cx.stand.picked.first().cloned();
            }
        }
        if self.show != Show::Table {
            end.add_space(gap::s());
            if let Some(side) =
                bare_slider(&mut end, "Size of the Cells", f64::from(self.side), f64::from(*SIDES.start())..=f64::from(*SIDES.end()), 110.0)
            {
                self.side = side as f32;
            }
        }
    }
}
