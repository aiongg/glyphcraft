//! 20.2.4 The places a form of a letter is for: Properties of the form while nothing in it is selected.

use glyphcraft_kit::controls::{Heading, icon_control, words_in};
use glyphcraft_kit::menu::{menu_button, menu_valued, submenu};
use glyphcraft_kit::{Cx, Look, Ui, Value, gap, json, size};
use glyphcraft_widgets::Asked;

fn count(row: &Value) -> String {
    row["count"].as_u64().unwrap_or(0).to_string()
}

/// A place in the menu of Add Place; whether it was picked.
fn offered(ui: &mut Ui, row: &Value) -> bool {
    menu_valued(ui, row["name"].as_str().unwrap_or(""), false, &count(row))
}

#[derive(Default)]
pub struct Places {
    asked: Asked,
}

impl Places {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, glyph: &str) {
        let question = json!({ "glyph": glyph });
        let Some(answer) = self.asked.get(ui, cx, "glyph.formPlaces", &question).filter(|answer| *answer.asked == question) else { return };
        let Some(rows) = answer["rows"].as_array() else { return };
        let (on, off): (Vec<&Value>, Vec<&Value>) = rows.iter().partition(|row| row["on"].as_bool() == Some(true));
        let set = |places: Vec<Value>| cx.run("glyph.setFormPlaces", json!({ "glyph": glyph, "places": places }));
        let kept = || on.iter().map(|row| row["place"].clone());
        let mut add = |ui: &mut Ui| {
            menu_button(ui, "plus", "Add Place", !off.is_empty(), |ui| {
                let pick = |ui: &mut Ui, one: &Value| {
                    if offered(ui, one) {
                        set(kept().chain(std::iter::once(one["place"].clone())).collect());
                    }
                };
                let group = |row: &&Value| row["group"].as_str().unwrap_or("").to_owned();
                let mut groups: Vec<String> = off.iter().map(group).collect();
                groups.sort_unstable();
                groups.dedup();
                for name in groups {
                    let of = off.iter().filter(|row| group(row) == name);
                    if name.is_empty() {
                        of.for_each(|one| pick(ui, one));
                    } else {
                        submenu(ui, &name, |ui| of.clone().for_each(|one| pick(ui, one)));
                    }
                }
            });
        };
        let _ = Heading::new("Places").count(on.len()).controls(&mut add).show(ui, |ui| {
            for row in &on {
                ui.horizontal(|ui| {
                    let room = (ui.available_width() - size::control() - gap::s()).max(0.0);
                    let (place, _) = ui.allocate_exact_size(egui::vec2(room, size::control()), egui::Sense::hover());
                    let look = Look::of(ui);
                    let font = egui::FontId::proportional(size::WORDS);
                    let small = egui::FontId::proportional(size::SMALL);
                    words_in(ui, place, row["name"].as_str().unwrap_or(""), font, look.text, egui::Align2::LEFT_CENTER);
                    words_in(ui, place, &count(row), small, look.quiet, egui::Align2::RIGHT_CENTER);
                    if icon_control(ui, "trash", "Remove Place", true).clicked() {
                        set(on.iter().filter(|other| other["place"] != row["place"]).map(|other| other["place"].clone()).collect());
                    }
                });
            }
        });
    }
}
