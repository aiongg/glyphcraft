//! The page Updates.

use egui::{Ui, vec2};
use glyphcraft_kit::controls::{button, words};
use glyphcraft_kit::{Cx, Look, Value, gap, size};

use super::{row, switch};

/// 23.7.3 New Version, which looks for one.
const NEW_VERSION: &str = "23.7.3";

pub fn show(ui: &mut Ui, cx: &Cx<'_>, all: &[Value]) {
    ui.spacing_mut().item_spacing = vec2(10.0, gap::M);
    row(ui, "GlyphCraft", size::CONTROL, |ui| {
        let version = env!("CARGO_PKG_VERSION");
        let (font, ink) = (egui::FontId::proportional(size::WORDS), Look::of(ui).text);
        let wide = ui.fonts_mut(|fonts| fonts.layout_no_wrap(version.to_owned(), font, ink).size().x);
        let (rect, response) = ui.allocate_exact_size(vec2(wide.ceil() + gap::M, size::CONTROL), egui::Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, version));
        words(ui, rect, version, Look::of(ui).text);
        if button(ui, "Check Now") {
            cx.open(NEW_VERSION);
        }
    });
    row(ui, "", size::CONTROL, |ui| switch(ui, cx, all, "Check Automatically", "updates.checkAutomatically"));
    row(ui, "", size::CONTROL, |ui| switch(ui, cx, all, "Include Test Versions", "updates.testVersions"));
}
