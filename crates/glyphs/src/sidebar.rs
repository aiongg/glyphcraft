//! 18.2 The sidebar of the Glyphs view, in the place of the panel Glyphs. Its lists are still empty.

use egui::ScrollArea;
use glyphcraft_kit::controls::{list_row, text, words};
use glyphcraft_kit::list::entry;
use glyphcraft_kit::{Cx, Look, Part, Ui, size};

pub struct Sidebar;

impl Part for Sidebar {
    fn show(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        let Some(entry) = entry("18.2") else { return };
        let width = ui.available_width();
        text(ui, "Search", "", false, width);
        let rows = entry.rows.iter().skip(1).take_while(|row| row.heading.is_none()).filter(|row| row.level == 0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for label in rows.filter_map(|row| row.label.as_deref()).filter(|label| *label != "Search") {
                let all = label == "All";
                let (rect, _) = list_row(ui, label, all, size::CONTROL);
                words(ui, rect, label, if all { Look::of(ui).text } else { Look::of(ui).quiet });
            }
        });
    }
}
