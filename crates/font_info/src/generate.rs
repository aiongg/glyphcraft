//! 23.5.2 Generate Instances: which instances open as fonts of their own.

use std::collections::BTreeSet;

use egui::{RichText, Ui};
use glyphcraft_kit::controls::check;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Look, Part, Room, Value, json, plain, size};
use glyphcraft_widgets::{Asked, form};

use crate::exports::is_static;
use crate::sheet::warnings;

/// How many letters a sentence names.
const NAMED: usize = 12;
const WORDS: f32 = 300.0;
/// The room under the list for the letters that will be empty.
const FOOT: f32 = 64.0;

#[derive(Default)]
pub struct Generate {
    /// The places of the ticked instances in the font; at first the active ones.
    ticked: Option<BTreeSet<usize>>,
    matching: Asked,
}

fn places(font: &Font) -> Vec<usize> {
    font.instances.iter().enumerate().filter(|(_, instance)| is_static(instance)).map(|(at, _)| at).collect()
}

fn listed(names: &[&str]) -> String {
    let shown = names.get(..NAMED).unwrap_or(names);
    match names.len().saturating_sub(shown.len()) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

impl Part for Generate {
    fn room(&self) -> Room {
        Room::Size([form::LABEL + WORDS, 480.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        let look = Look::of(ui);
        let all = places(font);
        if all.is_empty() {
            ui.label("The font has no instances yet. Add one in Font Info › Exports.");
            return;
        }
        let ticked =
            self.ticked.get_or_insert_with(|| all.iter().filter(|at| font.instances.get(**at).is_some_and(|one| one.exports)).copied().collect());
        let (list, high) = form::listing_above(ui, FOOT, size::CONTROL, all.len());
        list.show_rows(ui, high, all.len(), |ui, seen| {
            for (nth, at) in all.iter().enumerate().skip(seen.start).take(seen.len()) {
                let Some(instance) = font.instances.get(*at) else { continue };
                ui.push_id(at, |ui| {
                    if let Some(on) = form::row(ui, if nth == 0 { "Instances" } else { "" }, |ui| check(ui, &instance.name, ticked.contains(at))) {
                        if on {
                            ticked.insert(*at);
                        } else {
                            ticked.remove(at);
                        }
                    }
                });
            }
        });
        let answer = self.matching.get(ui, cx, "interpolation.checkCompatibility", &json!({}));
        let (words, ink) = match answer.as_ref().and_then(|answer| answer.get("incompatible")?.as_array()) {
            None => ("Looking for letters that don’t match…".to_owned(), look.quiet),
            Some(names) => {
                let names: Vec<&str> = names.iter().filter_map(Value::as_str).collect();
                match names.len() {
                    0 => ("Every letter matches between the masters.".to_owned(), look.quiet),
                    1 => (format!("{} will be empty and red: it doesn’t match between the masters.", listed(&names)), look.warn),
                    _ => {
                        (format!("These letters will be empty and red, because they don’t match between the masters: {}", listed(&names)), look.warn)
                    }
                }
            }
        };
        ui.allocate_ui(egui::vec2(ui.available_width(), FOOT), |ui| {
            ui.set_min_height(FOOT);
            ui.add(egui::Label::new(RichText::new(words).size(size::SMALL).color(ink)).wrap());
        });
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Open" || self.ticked.as_ref().is_some_and(|ticked| !ticked.is_empty())
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(ticked) = self.ticked.take().filter(|_| button == "Open") else { return true };
        cx.work(move |session, _, _| match session.execute("file.generateInstances", &json!({"instances": ticked, "emptyMismatched": true})) {
            Ok(answer) => {
                let made = answer.get("documents").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
                let empty: BTreeSet<&str> = made.iter().filter_map(|one| one.get("empty")?.as_array()).flatten().filter_map(Value::as_str).collect();
                let mut said = vec![match made.len() {
                    1 => "1 font opened. It isn’t saved yet.".to_owned(),
                    n => format!("{n} fonts opened. They aren’t saved yet."),
                }];
                if !empty.is_empty() {
                    said.push(format!("Empty and marked red: {}.", listed(&empty.into_iter().collect::<Vec<_>>())));
                }
                said.extend(Some(warnings(&answer)).filter(|words| !words.is_empty()));
                Some(said.join(" "))
            }
            Err(e) => Some(plain(&e)),
        });
        true
    }

    fn closed(&mut self, _: &Cx<'_>) {
        self.ticked = None;
    }
}
