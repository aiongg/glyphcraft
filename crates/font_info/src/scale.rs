//! 23.4.4 Scale units per em: a new number of units, with everything that is measured in them scaled along.

use egui::Ui;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::{Cx, Part, Room, Value, json};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::{note, row, warn};

/// The units a font can have, and the most that all programs take.
const LEAST: f64 = 16.0;
const MOST: f64 = 16384.0;
const USUAL_MOST: f64 = 3000.0;

#[derive(Default)]
pub struct Scale {
    units: Option<f64>,
}

impl Part for Scale {
    fn room(&self) -> Room {
        Room::Wide(440.0)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        let now = f64::from(font.units_per_em);
        let units = self.units.unwrap_or(now);
        row(ui, "Units per Em", |ui| {
            if let Some(units) = Num::new("Units per Em", units).show(ui, 80.0) {
                self.units = Some(units.round().clamp(LEAST, MOST));
            }
        });
        // The dialog keeps the height it opens with, so the sentence is there from the start.
        note(
            ui,
            &format!("Now {now}. Everything is scaled to {} %.", (units / now.max(1.0) * 1000.0).round() / 10.0),
            glyphcraft_kit::Look::of(ui).quiet,
        );
        if units > USUAL_MOST {
            warn(ui, "Some programs show fonts with more than 3000 units wrongly.");
        }
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(units) = self.units.take().filter(|_| button == "Scale") else { return true };
        if cx.font().is_some_and(|font| f64::from(font.units_per_em) == units) {
            return true;
        }
        cx.work(move |session, _, _| match session.execute("font.info.scaleToUnitsPerEm", &json!({"unitsPerEm": units as i64})) {
            Ok(answer) => {
                let warnings = answer.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
                Some(warnings.collect::<Vec<_>>().join(" ")).filter(|words| !words.is_empty())
            }
            Err(e) => Some(plain(&e)),
        });
        true
    }
}
