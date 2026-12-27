//! 20.2.6 Picture: the file of the picture behind the letter and the part of it that is shown.

use egui::{Sense, vec2};
use glyphcraft_kit::controls::{section, words};
use glyphcraft_kit::{Cx, Look, Ui, Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::row;

#[derive(Default)]
pub struct Images {
    about: Asked,
}

impl Images {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, glyph: &str, layer: &str) {
        let question = json!({"glyph": glyph, "layer": layer});
        let Some(answer) = self.about.get(ui, cx, "image.getInfo", &question).filter(|answer| *answer.asked == question) else { return };
        let image = &answer.value["image"];
        if image.is_null() {
            return;
        }
        section(ui, "Picture", |ui| {
            ui.spacing_mut().item_spacing.y = gap::S;
            file(ui, image);
            crop(ui, cx, &question, image);
        });
    }
}

/// A line of text that says all of it under the pointer.
fn line(ui: &mut Ui, text: &str, colour: egui::Color32) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::CONTROL), Sense::hover());
    words(ui, rect, text, colour);
    response.on_hover_text(text);
}

fn file(ui: &mut Ui, image: &Value) {
    let look = Look::of(ui);
    let path = image["file"].as_str().or_else(|| image["path"].as_str()).unwrap_or("");
    let at = path.rfind(['/', '\\']);
    let (folder, name) = at.map_or(("", path), |at| (path.get(..at).unwrap_or(""), path.get(at.saturating_add(1)..).unwrap_or(path)));
    row(ui, "File", |ui| line(ui, name, look.text));
    if !folder.is_empty() {
        row(ui, "", |ui| line(ui, folder, look.quiet));
    }
    if image["resolved"].as_bool() == Some(false) {
        row(ui, "", |ui| line(ui, "The file is missing", look.bad));
    }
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
    let width = ui.available_width().min(size::CONTROL * 8.0);
    for (at, label) in ["Crop X", "Crop Y", "Crop Width", "Crop Height"].into_iter().enumerate() {
        row(ui, label, |ui| {
            let value = now.get(at).copied().unwrap_or(0.0);
            let field = Num::new(label, value).decimals(0).enabled(!locked);
            let Some(new) = field.show(ui, width.min(ui.available_width())) else { return };
            let mut rect = now;
            if let Some(changed) = rect.get_mut(at) {
                // A size of nothing is no crop.
                *changed = new.max(if at < 2 { 0.0 } else { 1.0 });
            }
            let mut params = question.clone();
            if let Some(params) = params.as_object_mut() {
                params.insert("rect".to_owned(), json!(rect));
            }
            cx.run("image.setCrop", params);
        });
    }
}
