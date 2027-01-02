//! 23.4.9 Add Name Particles: a name for each place on each axis, and the styles they make, to tick.

use std::collections::{BTreeSet, HashSet};

use craft::ui::runtime::measure;
use egui::{Layout, ScrollArea, Sense, Ui, vec2};
use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::engine::fontinfo::editor::NAMED_WEIGHT_CLASSES;
use glyphcraft_kit::engine::model::{Font, axes};
use glyphcraft_kit::{Cx, Label, Look, Part, Room, Value, gap, json, own, size, told_as, way};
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
    /// In a window that reads from the right, how far the columns reach beyond their room: they begin at the right end.
    beyond: Option<f32>,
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
            let Some(suggested) = self.suggested.get(ui, cx, "font.nameParticles.suggest", &json!({"atMasters": true})) else { return };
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
        let all = font.axes.len() as f32 * (COLUMN + gap::l()) - gap::l();
        let mut area = ScrollArea::both().id_salt("places").auto_shrink([false, true]).max_height(PLACES);
        let beyond = way::from_right().then(|| (all - ui.available_width()).max(0.0));
        if beyond != self.beyond && !measure::active(ui.ctx()) {
            self.beyond = beyond;
            area = area.horizontal_scroll_offset(beyond.unwrap_or(0.0));
        }
        // What is wider than its room grows to the right, where the scroll area counts it; the columns turn inside.
        ui.with_layout(Layout::top_down(egui::Align::Min), |ui| {
            area.show(ui, |ui| {
                let room = vec2(all.max(ui.available_width()), ui.available_height());
                ui.allocate_ui_with_layout(room, way::from_start(egui::Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = gap::l();
                    for (at, (axis, list)) in font.axes.iter().zip(places.iter_mut()).enumerate() {
                        ui.push_id(&axis.tag, |ui| {
                            ui.allocate_ui_with_layout(vec2(COLUMN, 0.0), way::layout(Layout::top_down(egui::Align::Min)), |ui| {
                                ui.set_width(COLUMN);
                                column(ui, font, at, &axis.name, list);
                            });
                        });
                    }
                });
            });
        });
    }
}

fn column(ui: &mut Ui, font: &Font, axis: usize, name: &str, places: &mut Vec<Place>) {
    let look = Look::of(ui);
    let mut add = false;
    ui.horizontal(|ui| {
        ui.set_min_height(size::control());
        ui.label(egui::RichText::new(name).strong().size(size::WORDS).color(look.text));
        ui.with_layout(way::from_end(egui::Align::Center), |ui| {
            add = icon_button(ui, "plus", glyphcraft_kit::fill!("Add to {name}", name), true);
        });
    });
    for (row, place) in places.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap::s();
            typing(ui, own(format!("{name} {}", row + 1)), &mut place.number, "", 12, None, NUMBER);
            let label = glyphcraft_kit::fill!("{name} {number} name", name, number = row + 1);
            typing(ui, label, &mut place.name, "–", LONGEST, None, COLUMN - NUMBER - gap::s());
        });
    }
    if add {
        let next = free_place(places.iter().filter_map(Place::number).collect(), font, axis);
        let tag = font.axes.get(axis).map_or("", |axis| axis.tag.as_str());
        let name = next.and_then(|place| known_name(tag, place)).unwrap_or_default();
        places.push(Place { number: next.map(shown).unwrap_or_default(), name, ..Place::default() });
    }
}

/// The usual name of a place, where the app knows one: a weight class, or a size in points.
fn known_name(tag: &str, place: f64) -> Option<String> {
    match tag {
        "wght" => NAMED_WEIGHT_CLASSES.iter().find(|(class, _)| (f64::from(*class) - place).abs() < 0.5).map(|(_, name)| (*name).to_owned()),
        "opsz" => Some(format!("{}pt", shown(place))),
        _ => None,
    }
}

/// One more place, as a whole number: a master's end that has none, else the middle of the widest gap, by ratio for the
/// optical size and rounded to tens for the weight. `taken` and the answer are the numbers on the axis as it is typed.
fn free_place(mut taken: Vec<f64>, font: &Font, axis: usize) -> Option<f64> {
    let map = axes::mapping(font, axis);
    let tag = font.axes.get(axis).map_or("", |axis| axis.tag.as_str());
    let masters: Vec<f64> =
        font.masters.iter().map(|master| map.to_user(master.location.design(&font.axes, axis))).filter(|place| place.is_finite()).collect();
    let ends = [masters.iter().copied().reduce(f64::min), masters.iter().copied().reduce(f64::max)];
    if let Some(end) = ends.into_iter().flatten().find(|end| !taken.iter().any(|there| (there - end).abs() < 0.5)) {
        return Some(end.round());
    }
    taken.sort_by(f64::total_cmp);
    let by_ratio = tag == "opsz" && taken.first().is_some_and(|low| *low > 0.0);
    let gap = |(low, high): (f64, f64)| if by_ratio { high / low } else { high - low };
    let widest = taken.windows(2).filter_map(|pair| Some((*pair.first()?, *pair.get(1)?))).max_by(|a, b| gap(*a).total_cmp(&gap(*b)));
    let step = if tag == "wght" { 10.0 } else { 1.0 };
    let middle = |(low, high): (f64, f64)| if by_ratio { (low * high).sqrt() } else { (low + high) / 2.0 };
    widest.map(|pair| (middle(pair) / step).round() * step).or_else(|| taken.last().map(|last| (last + 100.0).round()))
}

impl Part for NameParticles {
    fn room(&self) -> Room {
        Room::Size([COLUMN * 2.0 + gap::l(), 620.0])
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
        let (rule, _) = ui.allocate_exact_size(vec2(ui.available_width(), gap::l()), Sense::hover());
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
        let height = glyphcraft_widgets::form::room_for(ui, listed.len().div_ceil(2) as f32 * size::row(28.0));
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
            warning(ui, told_as(&self.warnings.join("\n")));
        }
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<Label<'static>> {
        let adds = self.adds.len();
        (button == "Add" && adds > 0).then(|| glyphcraft_kit::count!(adds, "Add {n} Instance", "Add {n} Instances"))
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
