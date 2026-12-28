//! Glyph and Style of a background that came from a font: which letter of the file lies behind. One part of its own, put
//! in place with one line.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::controls::{pick, text as field};
use glyphcraft_kit::engine::model::Layer;
use glyphcraft_kit::engine::model::backgrounds::BACKGROUND_SOURCE;
use glyphcraft_kit::{Cx, Look, Ui, Value, gap, icons, json, plain, size};
use glyphcraft_widgets::form;

const WIDE: f32 = 130.0;

/// The width of a field beside its name, inside the panel.
fn fitting(ui: &Ui) -> f32 {
    (ui.available_width() - gap::S).clamp(40.0, WIDE)
}

#[derive(Default)]
pub(super) struct Source {
    /// The layer the reply is about, and what it says of its source.
    about: Option<(String, String)>,
    reply: Rc<RefCell<Value>>,
}

impl Source {
    /// The fields for `layer`; nothing when it came from no font.
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, glyph: &str, layer: &Layer) {
        let Some(stored) = layer.info.user_data.get(BACKGROUND_SOURCE) else { return };
        let about = (layer.id.clone(), format!("{stored:?}"));
        if self.about.as_ref() != Some(&about) {
            self.about = Some(about);
            *self.reply.borrow_mut() = Value::Null;
            let (reply, params) = (Rc::clone(&self.reply), json!({ "glyph": glyph, "layer": layer.id }));
            let ctx = ui.ctx().clone();
            cx.work(move |session, _, _| match session.execute("layers.backgroundSource", &params) {
                Ok(answer) => {
                    *reply.borrow_mut() = answer;
                    ctx.request_repaint();
                    None
                }
                Err(e) => Some(plain(&e)),
            });
        }
        let reply = self.reply.borrow();
        let text = |key: &str| reply.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let styles: Vec<String> =
            reply.get("styles").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let missing = reply.get("missing").and_then(Value::as_bool) == Some(true);
        let ready = !reply.is_null() && !missing;
        let change = |key: &str, value: &str| {
            let mut params = json!({ "glyph": glyph, "layer": layer.id });
            if let Some(map) = params.as_object_mut() {
                map.insert(key.to_owned(), json!(value));
            }
            cx.run("layers.setBackgroundSource", params);
        };
        let from = text("sourceGlyph");
        if let Some(name) = form::row(ui, "Glyph", |ui| field(ui, "Glyph", &from, ready, fitting(ui)))
            && name != from
        {
            change("sourceGlyph", &name);
        }
        let style = text("style");
        let at = styles.iter().position(|one| *one == style).unwrap_or(0);
        let shown = if styles.is_empty() { vec![style] } else { styles.clone() };
        let chosen = form::row(ui, "Style", |ui| ui.add_enabled_ui(ready, |ui| pick(ui, "Style", at, &shown, fitting(ui))).inner);
        if let Some(name) = chosen.and_then(|at| styles.get(at)) {
            change("style", name);
        }
        if missing {
            let (rect, response) = ui.allocate_exact_size(egui::vec2(size::ICON, size::ICON), egui::Sense::hover());
            icons::paint(ui.painter(), rect.center(), "warning", size::ICON, Look::of(ui).warn);
            response.on_hover_text(format!("Missing file: {}", text("file")));
        }
    }
}
