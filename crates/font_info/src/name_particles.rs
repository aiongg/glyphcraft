//! 23.4.9 Add Name Particles: a name for each place on each axis, and the styles they make, to tick.

use std::collections::{BTreeSet, HashSet};

use egui::{Layout, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::engine::model::{Font, axes};
use glyphcraft_kit::{Cx, Look, Part, Room, Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::blocks::{StyleBox, headline_quiet, style_boxes, warning};
use glyphcraft_widgets::fields::typing;
use glyphcraft_widgets::sample_word::StyleWords;

use crate::sheet::batch;

/// The width of an axis's column, of the number in it, and the most height of the places.
const COLUMN: f32 = 192.0;
const NUMBER: f32 = 52.0;
const PLACES: f32 = 232.0;
/// The most letters of a name.
const LONGEST: usize = 120;
/// What a style is called that has no word of its own.
const PLAIN: &str = "Regular";

/// A place on an axis as it is typed.
#[derive(Default)]
struct Place {
    number: String,
    /// Empty: the place says nothing in a style's name.
    name: String,
    /// What it was read from: the name and the rest of it stay while the name does.
    read: Value,
}

impl Place {
    fn read(value: &Value, number: Option<f64>) -> Place {
        let silent = value.get("elidable").and_then(Value::as_bool).unwrap_or(false);
        let name = value.get("name").and_then(Value::as_str).filter(|_| !silent).unwrap_or_default().to_owned();
        Place { number: number.map(shown).unwrap_or_default(), name, read: value.clone() }
    }

    fn number(&self) -> Option<f64> {
        self.number.trim().replace('−', "-").parse().ok().filter(|number: &f64| number.is_finite())
    }

    /// As the engine takes it, at the design coordinate `place`.
    fn given(&self, place: f64) -> Value {
        let name = self.name.trim();
        let was = |key: &str| self.read.get(key);
        let silent = was("elidable").and_then(Value::as_bool).unwrap_or(false);
        let kept = was("name").and_then(Value::as_str);
        // Untouched: the same name, or still no name.
        let same = if silent { name.is_empty() } else { kept == Some(name) };
        match (same, name.is_empty()) {
            (true, _) => json!({"name": kept, "place": place, "elidable": silent, "names": was("names")}),
            (false, true) => json!({"name": PLAIN, "place": place, "elidable": true}),
            (false, false) => json!({"name": name, "place": place}),
        }
    }
}

fn shown(number: f64) -> String {
    format!("{}", (number * 100.0).round() / 100.0 + 0.0).replace('-', "−")
}

#[derive(Default)]
pub struct NameParticles {
    stored: Asked,
    suggested: Asked,
    /// The places of each axis, in the order of the font's axes; `None` until they are read.
    places: Option<Vec<Vec<Place>>>,
    styles: Asked,
    words: StyleWords,
    /// The names of the new styles that are not ticked.
    off: HashSet<String>,
    /// The names that will be added.
    adds: Vec<String>,
    warnings: Vec<String>,
}

impl NameParticles {
    /// What the font has, and on an axis without any what the engine suggests.
    fn read(&mut self, ui: &Ui, cx: &Cx<'_>, font: &Font) {
        let Some(stored) = self.stored.get(ui, cx, "font.nameParticles.list", &json!({})) else { return };
        let axis_of = |tag: &str| {
            stored.get("axes").and_then(Value::as_array).into_iter().flatten().find(|axis| axis.get("tag").and_then(Value::as_str) == Some(tag))
        };
        let own = |tag: &str| axis_of(tag).and_then(|axis| axis.get("particles")).and_then(Value::as_array).filter(|list| !list.is_empty());
        let lacking = font.axes.iter().any(|axis| own(&axis.tag).is_none());
        let suggested = if lacking {
            let Some(suggested) = self.suggested.get(ui, cx, "font.nameParticles.suggest", &json!({})) else { return };
            Some(suggested)
        } else {
            None
        };
        let places = font.axes.iter().enumerate().map(|(at, axis)| {
            let map = axes::mapping(font, at);
            let list = own(&axis.tag).or_else(|| suggested.as_ref()?.get("axes")?.get(&axis.tag)?.as_array());
            list.into_iter().flatten().map(|one| Place::read(one, one.get("place").and_then(Value::as_f64).map(|place| map.to_user(place)))).collect()
        });
        self.places = Some(places.collect());
        ui.ctx().request_repaint();
    }

    /// The places of all axes as the engine takes them.
    fn given(&self, font: &Font) -> Value {
        let mut out = serde_json::Map::new();
        for (at, (axis, places)) in font.axes.iter().zip(self.places.iter().flatten()).enumerate() {
            let map = axes::mapping(font, at);
            let list: Vec<Value> = places.iter().filter_map(|place| Some(place.given(map.to_design(place.number()?)))).collect();
            out.insert(axis.tag.clone(), Value::Array(list));
        }
        Value::Object(out)
    }

    /// The columns of the axes, side by side.
    fn columns(&mut self, ui: &mut Ui, font: &Font) {
        let Some(places) = self.places.as_mut() else { return };
        ScrollArea::both().id_salt("places").auto_shrink([false, true]).max_height(PLACES).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap::L;
                for (at, (axis, list)) in font.axes.iter().zip(places.iter_mut()).enumerate() {
                    ui.push_id(&axis.tag, |ui| {
                        ui.allocate_ui_with_layout(vec2(COLUMN, 0.0), Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(COLUMN);
                            column(ui, font, at, &axis.name, list);
                        });
                    });
                }
            });
        });
    }
}

fn column(ui: &mut Ui, font: &Font, axis: usize, name: &str, places: &mut Vec<Place>) {
    let look = Look::of(ui);
    let mut add = false;
    ui.horizontal(|ui| {
        ui.set_min_height(size::CONTROL);
        ui.label(egui::RichText::new(name).strong().size(size::WORDS).color(look.text));
        ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
            add = icon_button(ui, "plus", &format!("Add to {name}"), true);
        });
    });
    for (row, place) in places.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            typing(ui, &format!("{name} {}", row + 1), &mut place.number, "", 12, None, NUMBER);
            typing(ui, &format!("{name} {} name", row + 1), &mut place.name, "–", LONGEST, None, COLUMN - NUMBER - gap::S);
        });
    }
    if add {
        let map = axes::mapping(font, axis);
        let next = free_place(places.iter().filter_map(Place::number).collect(), font, axis).map(|place| map.to_user(place));
        places.push(Place { number: next.map(shown).unwrap_or_default(), ..Place::default() });
    }
}

/// A design coordinate for one more place: the middle of the widest gap between the places and the masters' ends.
fn free_place(taken: Vec<f64>, font: &Font, axis: usize) -> Option<f64> {
    let map = axes::mapping(font, axis);
    let mut taken: Vec<f64> = taken.into_iter().map(|seen| map.to_design(seen)).collect();
    let masters: Vec<f64> = font.masters.iter().map(|master| master.location.design(&font.axes, axis)).filter(|place| place.is_finite()).collect();
    let ends = [masters.iter().copied().reduce(f64::min), masters.iter().copied().reduce(f64::max)];
    if let Some(end) = ends.into_iter().flatten().find(|end| !taken.iter().any(|there| (there - end).abs() < 0.5)) {
        return Some(end);
    }
    taken.sort_by(f64::total_cmp);
    let widest = taken.windows(2).filter_map(|pair| Some((*pair.first()?, *pair.get(1)?))).max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
    widest.map(|(low, high)| ((low + high) / 2.0).round()).or_else(|| taken.last().map(|last| last + 100.0))
}

impl Part for NameParticles {
    fn room(&self) -> Room {
        Room::Size([COLUMN * 2.0 + gap::L, 620.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        if font.axes.is_empty() {
            return headline_quiet(ui, "No axes");
        }
        if self.places.is_none() {
            self.read(ui, cx, font);
        }
        self.columns(ui, font);
        let (rule, _) = ui.allocate_exact_size(vec2(ui.available_width(), gap::L), Sense::hover());
        ui.painter().hline(rule.x_range(), rule.center().y, Look::of(ui).rule());
        if self.places.is_none() {
            return;
        }
        let answer = self.styles.get(ui, cx, "font.nameParticles.styles", &json!({"axes": self.given(font)}));
        let styles = answer.as_ref().and_then(|answer| answer.get("styles")).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        let refused = self.styles.refused();
        // A style that is there goes by the name it has.
        let listed: Vec<(&str, bool)> = styles
            .iter()
            .filter_map(|style| {
                let new = style.get("state").and_then(Value::as_str) == Some("new");
                let name = style.get(if new { "name" } else { "was" }).or_else(|| style.get("name"))?.as_str()?;
                Some((name, new))
            })
            .collect();
        for (at, (style, (name, _))) in styles.iter().zip(&listed).enumerate() {
            if let Some(location) = style.get("axes") {
                self.words.ask(ui, cx, font, &at.to_string(), name, location);
            }
        }
        let keys: Vec<String> = (0..listed.len()).map(|at| at.to_string()).collect();
        let boxes: Vec<StyleBox<'_>> = listed
            .iter()
            .zip(&keys)
            .map(|((name, new), key)| StyleBox { name, word: self.words.word(key), on: new.then(|| !self.off.contains(*name)) })
            .collect();
        let height = glyphcraft_widgets::form::room_for(ui, listed.len().div_ceil(2) as f32 * 28.0);
        if let Some(at) = style_boxes(ui, &boxes, height)
            && let Some((name, true)) = listed.get(at)
        {
            if !self.off.remove(*name) {
                self.off.insert((*name).to_owned());
            }
            ui.ctx().request_repaint();
        }
        let ticked: BTreeSet<&str> = listed.iter().filter(|(name, new)| *new && !self.off.contains(*name)).map(|(name, _)| *name).collect();
        let adds: Vec<String> = listed.iter().filter(|(name, new)| *new && ticked.contains(name)).map(|(name, _)| (*name).to_owned()).collect();
        let warnings = answer.as_ref().and_then(|answer| answer.get("warnings")).and_then(Value::as_array);
        let warnings: Vec<String> = refused.into_iter().chain(warnings.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned)).collect();
        if (&adds, &warnings) != (&self.adds, &self.warnings) {
            (self.adds, self.warnings) = (adds, warnings);
            // The button says how many.
            ui.ctx().request_repaint();
        }
    }

    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        if !self.warnings.is_empty() {
            warning(ui, &self.warnings.join("\n"));
        }
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<String> {
        let adds = self.adds.len();
        (button == "Add" && adds > 0).then(|| format!("Add {adds} Style{}", if adds == 1 { "" } else { "s" }))
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Add" || !self.adds.is_empty()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(font) = cx.font().filter(|_| button == "Add") else { return true };
        let steps = vec![
            ("font.nameParticles.set", json!({"axes": self.given(font)})),
            ("font.nameParticles.apply", json!({"rename": false, "styles": self.adds})),
        ];
        cx.work(move |session, _, _| batch(session, "Add Name Particles", steps).err());
        true
    }
}
