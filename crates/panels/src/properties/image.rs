//! 20.2.6 Picture: the file of the picture behind the letter, and how strongly it is drawn.

use egui::{Align, Event, Sense, vec2};
use glyphcraft_kit::controls::{button, words};
use glyphcraft_kit::state::PictureAt;
use glyphcraft_kit::{Cx, Label, Look, Ui, json, own, size, t, way};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::adjustments::{of, picture};
use glyphcraft_widgets::blocks::line as rule;
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::links::relink_picture;

use crate::head::{Head, NUMBER, row};

/// How strongly a picture is drawn that says nothing of it, in percent.
const USUAL: f64 = 50.0;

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
        let at = PictureAt { glyph: glyph.to_owned(), layer: layer.to_owned(), background: cx.in_background() };
        let question = of(&at, json!({}));
        let Some(answer) = self.about.get(ui, cx, "image.getInfo", &question).filter(|answer| *answer.asked == question) else { return };
        let image = &answer.value["image"];
        if image.is_null() {
            return;
        }
        let path = image["file"].as_str().or_else(|| image["path"].as_str()).unwrap_or("");
        let end = path.rfind(['/', '\\']);
        let (folder, name) = end.map_or(("", path), |at| (path.get(..at).unwrap_or(""), path.get(at.saturating_add(1)..).unwrap_or(path)));
        Head::new(if name.is_empty() { t("Picture") } else { name }).show(ui, |ui, paper| super::icon(ui, paper, "picture"));
        rule(ui);
        let look = Look::of(ui);
        if !folder.is_empty() {
            row(ui, "folder", "Folder", |ui| line(ui, own(shortened(folder)), folder, look.quiet));
        }
        if image["resolved"].as_bool() == Some(false) {
            row(ui, "warning", "Missing File", |ui| {
                ui.with_layout(way::from_end(Align::Center), |ui| {
                    if button(ui, "Relink…") {
                        relink_picture(cx, at.clone());
                    }
                    line(ui, "Missing", path, look.bad);
                });
            });
        }
        let Some((_, image)) = picture(cx, &at) else { return };
        let open = cx.font().and_then(|font| font.glyph(glyph)).is_some_and(|glyph| !glyph.info.locked);
        // A locked picture takes it, too: one draws over it and wants to see the outline.
        row(ui, "opacity", "Opacity", |ui| {
            let now = image.alpha.filter(|alpha| alpha.is_finite()).unwrap_or(USUAL).clamp(0.0, 100.0);
            let field = Num::new("Opacity", now).unit("%").decimals(0).held(ui.min_rect()).between(0.0, 100.0).enabled(open);
            if let Some(new) = field.of(&question.to_string()).show(ui, NUMBER) {
                cx.run("image.setOpacity", of(&at, json!({ "opacity": new.clamp(0.0, 100.0) })));
            }
        });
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
fn line<'l>(ui: &mut Ui, text: impl Into<Label<'l>>, all: &str, colour: egui::Color32) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    words(ui, rect, text, colour);
    response.on_hover_text(all);
}
