//! 3.3.3 Dimensions, on the page Masters: how thick the strokes of typical letters should be. A note for the designer; the
//! letters don't change with it.

use egui::{Align, Layout, Sense, Ui, vec2};
use glyphcraft_kit::controls::{button, section, words};
use glyphcraft_kit::engine::model::Master;
use glyphcraft_kit::{Cx, Look, Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::{LABEL, section_plus};
use serde_json::Map;

use crate::masters::{FIELD, cells, heads};
use crate::sheet::{Hand, batch};

/// A letter on show, and the names the font keeps its upright and its level stroke under.
struct Letter {
    glyph: &'static str,
    name: &'static str,
    upright: Option<&'static str>,
    level: Option<&'static str>,
    /// It shows in every font. The others show where the font has the letter or a number for it.
    always: bool,
}

const fn letter(glyph: &'static str, name: &'static str, upright: Option<&'static str>, level: Option<&'static str>, always: bool) -> Letter {
    Letter { glyph, name, upright, level, always }
}

const LETTERS: &[Letter] = &[
    letter("H", "H", Some("HV"), Some("HH"), true),
    letter("O", "O", Some("OV"), Some("OH"), true),
    letter("n", "n", Some("nV"), None, true),
    letter("o", "o", Some("oV"), Some("oH"), true),
    letter("t", "t", None, Some("tH"), true),
    letter("alef-ar", "Alef", Some("arAlef"), None, false),
    letter("beh-ar", "Beh", None, Some("arBar"), false),
];
/// The most numbers of names the app doesn't know that show.
const MOST_OTHERS: usize = 50;
/// How high a letter is drawn.
const DRAWN: f32 = 32.0;

type Values = Map<String, Value>;

#[derive(Default)]
pub struct Dimensions {
    /// The numbers of each chosen master.
    asked: Vec<Asked>,
    /// The section is open though no number is noted.
    open: bool,
}

impl Dimensions {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, masters: &[&Master]) {
        self.asked.resize_with(masters.len(), Asked::default);
        let values = |(asked, master): (&Asked, &&Master)| {
            let question = json!({"master": master.id});
            let answer = asked.get(ui, cx, "dimensions.getValues", &question).filter(|answer| *answer.asked == question)?;
            Some(answer["values"].as_object().cloned().unwrap_or_default())
        };
        let noted: Vec<Values> = self.asked.iter().zip(masters).map(values).map(Option::unwrap_or_default).collect();
        if !self.open && noted.iter().all(Map::is_empty) {
            self.open = section_plus(ui, "Dimensions", "Note how thick the strokes of typical letters should be", |_| {});
            return;
        }
        // It stays when the last number is taken out.
        self.open = true;
        section(ui, "Dimensions", |ui| {
            heads(ui, &["Vertical", "Horizontal"]);
            for letter in LETTERS {
                let keys = [letter.upright, letter.level];
                let has_number = || keys.iter().flatten().any(|key| noted.iter().any(|values| values.contains_key(*key)));
                if letter.always || cx.font().is_some_and(|font| font.glyph(letter.glyph).is_some()) || has_number() {
                    row_of(ui, cx, hand, masters, &noted, letter);
                }
            }
            let known = |key: &str| LETTERS.iter().any(|letter| [letter.upright, letter.level].contains(&Some(key)));
            let mut others: Vec<&String> = noted.iter().flat_map(Map::keys).filter(|key| !known(key)).collect();
            others.sort();
            others.dedup();
            for key in others.into_iter().take(MOST_OTHERS) {
                cells(ui, |ui| {
                    let (place, _) = ui.allocate_exact_size(vec2(LABEL, size::CONTROL), Sense::hover());
                    words(ui, place, key, Look::of(ui).quiet);
                    number(ui, cx, hand, masters, &noted, key, key);
                });
            }
            ui.horizontal(|ui| {
                if button(ui, "Fill from the Drawings") {
                    fill(cx, hand, masters);
                }
            });
        });
    }
}

/// A letter as the first chosen master has it, and its numbers.
fn row_of(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, masters: &[&Master], noted: &[Values], letter: &Letter) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), DRAWN), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap::S;
        let (place, _) = ui.allocate_exact_size(vec2(LABEL, DRAWN), Sense::hover());
        let look = Look::of(ui);
        match (cx.doc(), masters.first()) {
            (Some(doc), Some(master)) if doc.font.glyph(letter.glyph).is_some() => {
                let square = egui::Rect::from_min_size(place.min, vec2(DRAWN, DRAWN));
                cx.letters.paint_in(ui.painter(), doc, letter.glyph, &master.id, square, look.text);
            }
            _ => words(ui, place, letter.name, look.quiet),
        }
        for (way, key) in [("Vertical", letter.upright), ("Horizontal", letter.level)] {
            match key {
                Some(key) => number(ui, cx, hand, masters, noted, key, &format!("{way} Stroke of {}", letter.name)),
                None => {
                    ui.allocate_exact_size(vec2(FIELD, size::CONTROL), Sense::hover());
                }
            }
        }
    });
}

/// The field of one number; it is empty when the chosen masters have different ones. Emptied, it takes the number out.
fn number(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, masters: &[&Master], noted: &[Values], key: &str, name: &str) {
    let mut all = noted.iter().map(|values| values.get(key).and_then(Value::as_f64));
    let first = all.next().flatten();
    let field = if all.all(|value| value == first) { Num::maybe(name, first) } else { Num::shared(name, None) };
    if let Some(value) = field.entered(ui, FIELD) {
        let steps: Vec<Value> = masters.iter().map(|master| json!({"master": master.id, "key": key, "value": value})).collect();
        hand.work(cx, move |session| batch(session, "Set Dimension", steps.into_iter().map(|step| ("dimensions.setValue", step)).collect()));
    }
}

/// Measures the strokes in each chosen master, and says in which letters there was nothing to measure.
fn fill(cx: &Cx<'_>, hand: &Hand, masters: &[&Master]) {
    let masters: Vec<String> = masters.iter().map(|master| master.id.clone()).collect();
    hand.work_and_tell(cx, move |session| {
        let mut missing: Vec<String> = Vec::new();
        let done = session.one_step("Fill Dimensions", |session| {
            for master in &masters {
                let answer = session.execute("dimensions.fillFromDrawings", &json!({"master": master}))?;
                let keys = answer.get("missing").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
                missing.extend(keys.filter_map(|key| key.chars().next()).map(String::from));
            }
            Ok(())
        });
        done.map_err(|e| glyphcraft_kit::plain(&e))?;
        missing.sort();
        missing.dedup();
        Ok(if missing.is_empty() { String::new() } else { format!("Nothing to measure in {}.", missing.join(", ")) })
    });
}
