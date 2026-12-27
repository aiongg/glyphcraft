//! 24.1 No font open: what a window shows until it has a font.

use egui::{Align2, FontId, Sense, Ui, vec2};
use glyphcraft_kit::controls::{list_row, words_in};
use glyphcraft_kit::{Look, Value, gap, json, size};

use crate::app::App;

const WIDTH: f32 = 420.0;
/// How many recent fonts fit without a scroll bar in the smallest window.
const RECENT: usize = 8;

pub fn show(ui: &mut Ui, app: &mut App) {
    let look = Look::of(ui);
    ui.painter().rect_filled(ui.max_rect(), 0.0, look.pane);
    let room = egui::Rect::from_center_size(ui.max_rect().center(), vec2(WIDTH, 420.0)).intersect(ui.max_rect());
    let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(room).id_salt("start"));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap::S;
        if ui.button("New Font").clicked() {
            app.run_row("file.new");
        }
        if ui.button("Open…").clicked() {
            app.run_row("file.open");
        }
    });
    ui.add_space(gap::M);
    let reply = app.session.query("file.recentDocuments", &json!({})).unwrap_or_default();
    let recent = reply.get("documents").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let there = recent.iter().filter(|font| font.get("exists").and_then(Value::as_bool) == Some(true));
    for (at, font) in there.take(RECENT).enumerate() {
        let text = |key: &str| font.get(key).and_then(Value::as_str).unwrap_or_default();
        let (rect, response) = list_row(ui, at, false, size::CONTROL);
        words_in(ui, rect.shrink2(vec2(gap::S, 0.0)), text("label"), FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
        if response.on_hover_text(text("path")).clicked() {
            app.file_command(app.whose(), "file.open", json!({ "path": text("path") }));
        }
    }
    if !app.window.say.is_empty() {
        let (rect, response) = ui.allocate_exact_size(vec2(WIDTH, size::CONTROL), Sense::click());
        words_in(ui, rect, &app.window.say, FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
        if response.clicked() {
            app.window.say.clear();
        }
    }
}
