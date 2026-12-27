//! The control bar: at the left the letter, at the right the selection or the tool. What stands in each half is the app's.

use craft::ui::contract::BodyCx;
use egui::{Align, Layout, Sense, Ui, vec2};
use glyphcraft_kit::{Look, gap, size};

use crate::app::App;

pub fn show(ui: &mut Ui, _: &mut BodyCx<'_>, app: &mut App) {
    app.draw(|part| {
        let look = Look::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::BAR), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, look.pane);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
        let mut row = ui.new_child(
            egui::UiBuilder::new().max_rect(rect.shrink2(vec2(gap::M, 0.0))).layout(Layout::left_to_right(Align::Center)),
        );
        row.set_clip_rect(rect);
        row.spacing_mut().item_spacing.x = gap::XS;
        if let Some(letter) = part.window.parts.letter_bar(part.registry) {
            letter.show(&mut row, &part.cx);
        }
        row.add_space(gap::S);
        let (line, _) = row.allocate_exact_size(vec2(1.0, size::CONTROL), Sense::hover());
        row.painter().vline(line.center().x, line.y_range(), look.rule());
        row.add_space(gap::S);
        if let Some(bar) = part.window.parts.bar(part.registry, &part.cx) {
            bar.show(&mut row, &part.cx);
        }
    });
}
