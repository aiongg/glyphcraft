//! The small triangle of 7.2.1: glyphs were added, renamed or deleted since the features were last updated.

use egui::{Sense, vec2};
use glyphcraft_kit::tongue::told;
use glyphcraft_kit::{Cx, Look, Ui, Value, icons, json, size};

use crate::Asked;

/// The names shown of each kind of change.
const SHOWN: usize = 12;

/// Knows whether glyphs changed since the last update of the features, and which.
#[derive(Default)]
pub struct ChangedGlyphs(Asked);

impl ChangedGlyphs {
    /// What to say about the changed glyphs, in English, a line for each kind of change; `None` when none changed or no feature is written
    /// by the app.
    pub fn words(&self, ui: &Ui, cx: &Cx<'_>) -> Option<String> {
        let answer = self.0.get(ui, cx, "font.features.changedGlyphs", &json!({"limit": SHOWN}))?;
        let lines: Vec<String> = [("added", "Added"), ("renamed", "Renamed"), ("deleted", "Deleted")]
            .into_iter()
            .filter_map(|(kind, label)| {
                let count = answer.get("counts")?.get(kind)?.as_u64().filter(|count| *count > 0)?;
                let names: Vec<String> = answer.get(kind)?.as_array()?.iter().filter_map(name).collect();
                let more = count.saturating_sub(u64::try_from(names.len()).unwrap_or(u64::MAX));
                let more = if more > 0 { format!(" and {more} more") } else { String::new() };
                Some(format!("{label}: {}{more}", names.join(", ")))
            })
            .collect();
        (!lines.is_empty()).then(|| format!("Since the last update of the features:\n{}", lines.join("\n")))
    }
}

/// A glyph's name, or the old and the new one.
fn name(value: &Value) -> Option<String> {
    match value.as_str() {
        Some(name) => Some(name.to_owned()),
        None => Some(format!("{} → {}", value.get("from")?.as_str()?, value.get("to")?.as_str()?)),
    }
}

/// The triangle, as high as a control; pointing at it shows `words`, which are in English.
pub fn changed_sign(ui: &mut Ui, words: &str) {
    let words = told(words);
    let (place, sign) = ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
    icons::paint(ui.painter(), place.center(), "warning", size::ICON, Look::of(ui).warn);
    sign.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &words));
    sign.on_hover_text(words);
}
