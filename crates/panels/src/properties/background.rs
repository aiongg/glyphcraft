//! 20.2.7 A background that came from a font: which letter of the file lies behind, and in which style.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::controls::{pick, text as field};
use glyphcraft_kit::engine::model::Layer;
use glyphcraft_kit::engine::model::backgrounds::BACKGROUND_SOURCE;
use glyphcraft_kit::{Cx, Look, Ui, Value, all_own, fill, icons, json, plain, size, t};
use glyphcraft_widgets::blocks::line as rule;

use crate::head::{GAP, Head, Letters, row};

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
        let name = layer.info.name.as_deref().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| t("Background"));
        Head { apart: true, ..Head::new(name) }.show(ui, |ui, paper| {
            Letters::of(cx, &[glyph], &layer.id).paint(ui, cx, paper, Look::of(ui).apart);
        });
        rule(ui);
        let (from, style) = (text("sourceGlyph"), text("style"));
        let at = styles.iter().position(|one| *one == style).unwrap_or(0);
        let shown = if styles.is_empty() { vec![style] } else { styles.clone() };
        row(ui, "panel-glyphs", "Glyph and Instance", |ui| {
            let sign = if missing { size::ICON + GAP } else { 0.0 };
            let width = (ui.available_width() - sign - GAP) / 2.0;
            if let Some(name) = field(ui, "Glyph", &from, ready, width).filter(|name| *name != from) {
                change("sourceGlyph", &name);
            }
            let chosen = ui.add_enabled_ui(ready, |ui| pick(ui, "Instance", at, &all_own(&shown), width)).inner;
            if let Some(name) = chosen.and_then(|at| styles.get(at)) {
                change("style", name);
            }
            if missing {
                let (rect, response) = ui.allocate_exact_size(egui::vec2(size::ICON, size::ICON), egui::Sense::hover());
                icons::paint(ui.painter(), rect.center(), "warning", size::ICON, Look::of(ui).warn);
                response.on_hover_text(fill!("Missing file: {file}", file = text("file")).shown());
            }
        });
    }
}
