//! 23.4.4 Scale units per em: a new number of units, with everything that is measured in them scaled along.

use egui::Ui;
use glyphcraft_kit::cx::plain;
use glyphcraft_kit::{Cx, Part, Room, Value, json, own, size, way};
use glyphcraft_widgets::blocks::{headline_quiet, ringed, warning};
use glyphcraft_widgets::fields::{Num, trimmed};
use glyphcraft_widgets::form::row;

/// The units a font can have, and the most that all programs take.
const LEAST: f64 = 16.0;
const MOST: f64 = 16384.0;
const USUAL_MOST: f64 = 3000.0;

#[derive(Default)]
pub struct Scale {
    /// What is in the field; until something is typed, what the font has.
    units: Option<f64>,
}

impl Scale {
    /// The new number, when it is one a font can have.
    fn new_units(&self) -> Option<f64> {
        self.units.map(f64::round).filter(|units| (LEAST..=MOST).contains(units))
    }
}

impl Part for Scale {
    fn room(&self) -> Room {
        Room::Wide(340.0)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        let now = f64::from(font.units_per_em);
        let units = self.units.unwrap_or(now);
        row(ui, "Units per Em", |ui| {
            // The arrow points to the field after it.
            headline_quiet(ui, own(if way::from_right() { format!("← {now}") } else { format!("{now} →") }));
            let bad = self.units.is_some() && self.new_units().is_none();
            if let Some(units) = ringed(ui, bad, |ui| Num::new("Units per Em", units).live(ui, size::FIELD)) {
                self.units = Some(units);
            }
            if !bad {
                headline_quiet(ui, own(format!("{} %", trimmed(units.round() / now.max(1.0) * 100.0, 1))));
            }
            if units > USUAL_MOST {
                warning(ui, "Some programs take 3000 at most");
            }
        });
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Scale" || self.new_units().zip(cx.font()).is_some_and(|(units, font)| units != f64::from(font.units_per_em))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(units) = self.new_units().filter(|_| button == "Scale") else { return true };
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
