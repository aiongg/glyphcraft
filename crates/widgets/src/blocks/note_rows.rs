//! Short notes on paper, one under the other with a line between. More than the sheet holds scroll.

use egui::{Frame, Label, Margin, RichText, ScrollArea, Stroke, Ui};
use glyphcraft_kit::{Look, gap, size};

/// Shows the notes, at most `height` high.
pub fn note_rows(ui: &mut Ui, notes: &[String], height: f32) {
    let look = Look::of(ui);
    let frame = Frame::new().fill(look.paper).stroke(Stroke::new(1.0, look.edge)).corner_radius(size::RADIUS);
    frame.inner_margin(Margin::symmetric(gap::m() as i8, gap::s() as i8)).show(ui, |ui| {
        ScrollArea::vertical().id_salt("notes").max_height(height).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap::s();
            for (at, note) in notes.iter().enumerate() {
                if at > 0 {
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
                    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, look.line));
                }
                ui.add(Label::new(RichText::new(note).size(size::WORDS).color(look.text)).wrap());
            }
        });
    });
}
