//! A report to read, on paper: fixed-width lines that wrap. What is higher than the sheet scrolls, with the arrows too.

use egui::{FontId, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::{Look, gap, size};

use super::Paper;

const LINE: f32 = 20.0;

/// Shows `text` on a sheet at most `height` high.
pub fn report_text(ui: &mut Ui, text: &str, height: f32) {
    let ink = Look::of(ui).ink;
    let wide = (ui.available_width() - 2.0 * gap::m()).max(1.0);
    let galley = ui.fonts_mut(|fonts| fonts.layout(text.to_owned(), FontId::monospace(size::WORDS), ink, wide));
    let total = galley.size().y + 2.0 * gap::m();
    let paper = Paper { name: "report", height: total.min(height), total, step: Some(LINE), ..Paper::default() };
    paper.show(ui, |ui, all, _| {
        let at = pos2(all.left() + gap::m(), all.top() + gap::m());
        let response = ui.interact(egui::Rect::from_min_size(at, vec2(wide, galley.size().y)), ui.scope_id().with("report words"), Sense::HOVER);
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
        ui.painter().galley(at, galley, ink);
    });
}
