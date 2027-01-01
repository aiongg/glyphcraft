//! 20.2.6 Picture: the file of the picture behind the letter and the part of it that is shown.

use egui::{Align, Event, Layout, Sense, vec2};
use glyphcraft_kit::controls::{button, words};
use glyphcraft_kit::state::PictureAt;
use glyphcraft_kit::{Cx, Look, Ui, Value, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::blocks::line as rule;
use glyphcraft_widgets::fields::{Num, above_zero};
use glyphcraft_widgets::links::relink_picture;

use crate::head::{Head, row};
use crate::target::with;

#[derive(Default)]
pub struct Images {
    about: Asked,
}

impl Images {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, glyph: &str, layer: &str) {
        // The file may have changed while another window had the keys.
        if ui.input(|input| input.events.iter().any(|event| matches!(event, Event::WindowFocused(true)))) {
            self.about.forget();
        }
        let question = json!({"glyph": glyph, "layer": layer});
        let Some(answer) = self.about.get(ui, cx, "image.getInfo", &question).filter(|answer| *answer.asked == question) else { return };
        let image = &answer.value["image"];
        if image.is_null() {
            return;
        }
        let path = image["file"].as_str().or_else(|| image["path"].as_str()).unwrap_or("");
        let at = path.rfind(['/', '\\']);
        let (folder, name) = at.map_or(("", path), |at| (path.get(..at).unwrap_or(""), path.get(at.saturating_add(1)..).unwrap_or(path)));
        Head::new(if name.is_empty() { "Picture" } else { name }).show(ui, |ui, paper| super::icon(ui, paper, "picture"));
        rule(ui);
        let look = Look::of(ui);
        if !folder.is_empty() {
            row(ui, "folder", "Folder", |ui| line(ui, &shortened(folder), folder, look.quiet));
        }
        if image["resolved"].as_bool() == Some(false) {
            row(ui, "warning", "Missing File", |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, "Relink…") {
                        relink_picture(cx, PictureAt { glyph: glyph.to_owned(), layer: layer.to_owned(), background: false });
                    }
                    line(ui, "Missing", path, look.bad);
                });
            });
        }
        crop(ui, cx, &question, image);
    }
}

/// The last two folders of a path.
fn shortened(folder: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in folder.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".") {
        if part != ".." || parts.pop().is_none() {
            parts.push(part);
        }
    }
    parts.get(parts.len().saturating_sub(2)..).unwrap_or_default().join(" › ")
}

/// A line of text that says `all` under the pointer.
fn line(ui: &mut Ui, text: &str, all: &str, colour: egui::Color32) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    words(ui, rect, text, colour);
    response.on_hover_text(all);
}

/// Left, bottom, width and height of the part shown, in the picture's pixels.
fn crop(ui: &mut Ui, cx: &Cx<'_>, question: &Value, image: &Value) {
    let whole = image["pixelWidth"].as_f64().zip(image["pixelHeight"].as_f64()).map(|(width, height)| [0.0, 0.0, width, height]);
    let cropped = image["crop"].as_array().and_then(|crop| {
        let number = |at: usize| crop.get(at).and_then(Value::as_f64);
        Some([number(0)?, number(1)?, number(2)?, number(3)?])
    });
    // Without the file and without a crop there are no numbers to start from.
    let Some(now) = cropped.or(whole) else { return };
    let locked = image["locked"].as_bool() == Some(true);
    row(ui, "crop", "Crop", |ui| {
        const BETWEEN: f32 = 3.0;
        ui.spacing_mut().item_spacing.x = BETWEEN;
        let width = (ui.available_width() - 3.0 * BETWEEN) / 4.0;
        for (at, label) in ["Crop X", "Crop Y", "Crop Width", "Crop Height"].into_iter().enumerate() {
            let value = now.get(at).copied().unwrap_or(0.0);
            let Some(new) = Num::new(label, value).decimals(0).tip(label).enabled(!locked).show(ui, width) else { continue };
            // A size of nothing is no crop.
            let Some(new) = (if at < 2 { Some(new.max(0.0)) } else { above_zero(cx, label, Some(new)) }) else { continue };
            let mut rect = now;
            if let Some(changed) = rect.get_mut(at) {
                *changed = new;
            }
            cx.run("image.setCrop", with(question.clone(), json!({"rect": rect})));
        }
    });
}
