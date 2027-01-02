//! The fields that open for a row: a name in the row itself; at the foot the place of a drawing between masters,
//! the range of an alternate shape, a component's axis. Nothing changes until **Add** or **Done**, which is one step of Undo.

use egui::{Sense, vec2};
use glyphcraft_kit::controls::{Face, button, button_if, field_row, number, number_or_empty, text, words_as};
use glyphcraft_kit::engine::model::backgrounds::SHAPE_NAME;
use glyphcraft_kit::engine::model::{Font, PartProperty, Shape};
use glyphcraft_kit::engine::{BaseSession, Result};
use glyphcraft_kit::{Cx, Look, Ui, Value, fill, gap, json, message, own, size};

use super::Here;
use super::act::add_and_open;
use super::tree::{Key, Line, Sort, What, background_name, path_name, range_of};

/// The width of a field for a number.
const NUMBER: f32 = 56.0;

#[derive(Clone)]
pub(super) enum Editor {
    /// Renames what the row stands for: a version, a background, a path or a shape. An empty name brings back that of the app.
    Name { key: Key, name: String },
    /// A drawing between masters, at a number on each axis; `layer` is `None` for a new one.
    Between { layer: Option<String>, at: Vec<Option<f64>> },
    /// An alternate shape, within a range on each axis: its drawings in all masters, none for a new one.
    Alternate { layers: Vec<String>, ranges: Vec<(Option<f64>, Option<f64>)> },
    /// A further alternate shape that starts as a copy of one: its drawings by master and layer, and the new range.
    Copy { from: Vec<(String, String)>, ranges: Vec<(Option<f64>, Option<f64>)> },
    /// The glyph the components at `shapes` of a drawing take from now on.
    Replace { place: super::tree::Place, shapes: Vec<usize>, name: String },
    /// An axis of a component: its name before the change, `None` for a new one, and what it shall be.
    Axis { axis: Option<String>, name: String, min: f64, max: f64 },
}

impl Editor {
    pub(super) fn between(here: &Here<'_>, layer: Option<&str>) -> Editor {
        let found = layer.and_then(|id| here.layer(id));
        let master = found.map_or(here.master, |layer| layer.master.as_str());
        let location = here.font.masters.iter().find(|m| m.id == master).map(|m| m.location.in_order(&here.font.axes));
        let own = found.map(|layer| layer.info.attrs.coordinates.in_order(&here.font.axes));
        // A new one starts halfway to the next master, from the last one halfway to the one before.
        let place = here.font.masters.iter().position(|m| m.id == master);
        let next = place.and_then(|at| here.font.masters.get(at.saturating_add(1)).or_else(|| here.font.masters.get(at.checked_sub(1)?)));
        let next = next.filter(|_| found.is_none()).map(|m| m.location.in_order(&here.font.axes));
        let at = (0..here.font.axes.len())
            .map(|i| {
                let of_master = location.as_ref().and_then(|at| at.get(i).copied());
                let halfway = next.as_ref().and_then(|next| next.get(i)).zip(of_master).map(|(next, own)| ((own + next) / 2.0).round());
                own.as_ref().and_then(|own| own.get(i).copied().flatten()).or(halfway).or(of_master)
            })
            .collect();
        Editor::Between { layer: layer.map(str::to_owned), at }
    }

    pub(super) fn alternate(here: &Here<'_>, layers: Vec<String>) -> Editor {
        let own = layers.first().and_then(|id| here.layer(id)).map(|layer| layer.info.attrs.axis_rules.in_order(&here.font.axes));
        let ranges =
            (0..here.font.axes.len()).map(|i| own.as_ref().and_then(|own| own.get(i)).map_or((None, None), |rule| (rule.min, rule.max))).collect();
        Editor::Alternate { layers, ranges }
    }

    pub(super) fn copy_of(here: &Here<'_>, layers: &[&glyphcraft_kit::engine::model::Layer]) -> Editor {
        let from = layers.iter().map(|layer| (layer.master.clone(), layer.id.clone())).collect();
        Editor::Copy { from, ranges: vec![(None, None); here.font.axes.len()] }
    }

    pub(super) fn axis(part: &PartProperty) -> Editor {
        Editor::Axis { axis: Some(part.name.clone()), name: part.name.clone(), min: part.bottom_value, max: part.top_value }
    }

    /// What a double click on the row changes. A name of the app starts in English, so that no translation gets into the font.
    pub(super) fn of(here: &Here<'_>, line: &Line<'_>) -> Option<Editor> {
        match (&line.key, &line.what) {
            (
                Key::Layer(_) | Key::Background(_) | Key::Set(_),
                What::Drawing(_, Sort::Version | Sort::Background) | What::Background(_) | What::Set(_),
            ) => Some(Editor::Name { key: line.key.clone(), name: line.text.english().to_owned() }),
            (Key::Anchor(..), What::Anchor) => Some(Editor::Name { key: line.key.clone(), name: line.text.english().to_owned() }),
            (Key::Shape(..), What::Shape(Shape::Path(_))) => Some(Editor::Name { key: line.key.clone(), name: line.text.english().to_owned() }),
            (Key::Layer(layer), What::Drawing(_, Sort::Between)) => Some(Editor::between(here, Some(layer))),
            (Key::Axis(name), _) => here.glyph.info.parts.iter().find(|part| part.name == *name).map(Editor::axis),
            _ => None,
        }
    }

    /// What a double click on the range of the row changes. The normal shape has none.
    pub(super) fn range_of(here: &Here<'_>, line: &Line<'_>) -> Option<Editor> {
        match (&line.key, &line.what) {
            (Key::Set(range), What::Set(layers)) if !range.is_empty() => {
                Some(Editor::alternate(here, layers.iter().map(|layer| layer.id.clone()).collect()))
            }
            _ => None,
        }
    }

    fn is_new(&self) -> bool {
        match self {
            Editor::Between { layer, .. } => layer.is_none(),
            Editor::Alternate { layers, .. } => layers.is_empty(),
            Editor::Axis { axis, .. } => axis.is_none(),
            Editor::Name { .. } | Editor::Replace { .. } => false,
            Editor::Copy { .. } => true,
        }
    }

    /// Whether there is enough to go on. An alternate shape without any number would replace the letter everywhere.
    fn is_filled(&self) -> bool {
        match self {
            Editor::Alternate { ranges, .. } => ranges.iter().any(|(from, to)| from.is_some() || to.is_some()) && self.wrong().is_none(),
            Editor::Copy { ranges, .. } => ranges.iter().any(|(from, to)| from.is_some() || to.is_some()) && self.wrong().is_none(),
            _ => true,
        }
    }

    /// Why what the fields hold can't be used.
    fn wrong(&self) -> Option<&'static str> {
        let (Editor::Alternate { ranges, .. } | Editor::Copy { ranges, .. }) = self else { return None };
        let turned = ranges.iter().any(|range| matches!(range, (Some(from), Some(to)) if from >= to));
        turned.then_some("A range starts at the smaller number and ends at the larger one.")
    }

    fn title(&self) -> &'static str {
        match self {
            Editor::Name { .. } => "Name",
            Editor::Between { .. } => "Intermediate Layer",
            Editor::Alternate { .. } | Editor::Copy { .. } => "Alternate Shape",
            Editor::Replace { .. } => "Replace Component",
            Editor::Axis { .. } => "Axis",
        }
    }

    /// Whether the fields stand at the foot.
    pub(super) fn at_foot(&self) -> bool {
        !matches!(self, Editor::Name { .. })
    }

    /// Shows the fields; `Some(true)` once what they hold is wanted, `Some(false)` when it is given up.
    pub(super) fn show(&mut self, ui: &mut Ui, here: &Here<'_>) -> Option<bool> {
        let new = self.is_new();
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
        words_as(ui, rect, self.title(), Face::Bold, Look::of(ui).text);
        match self {
            Editor::Name { .. } => return None,
            Editor::Between { at, .. } => {
                for (axis, value) in here.font.axes.iter().zip(at) {
                    field_row(ui, own(&axis.name), |ui| {
                        if let Some(entered) = number(ui, fill!("{tag} at", tag = axis.tag), *value, true, NUMBER) {
                            *value = Some(entered);
                        }
                    });
                }
            }
            Editor::Alternate { ranges, .. } | Editor::Copy { ranges, .. } => {
                for (axis, (from, to)) in here.font.axes.iter().zip(ranges) {
                    field_row(ui, own(&axis.name), |ui| {
                        if let Some(entered) = number_or_empty(ui, fill!("{tag} from", tag = axis.tag), *from, true, NUMBER) {
                            *from = entered;
                        }
                        ui.add_space(gap::xs());
                        if let Some(entered) = number_or_empty(ui, fill!("{tag} to", tag = axis.tag), *to, true, NUMBER) {
                            *to = entered;
                        }
                    });
                }
            }
            Editor::Replace { name, .. } => {
                field_row(ui, "Glyph", |ui| {
                    let width = ui.available_width();
                    if let Some(entered) = text(ui, "Glyph name", name, true, width) {
                        *name = entered;
                    }
                });
            }
            Editor::Axis { name, min, max, .. } => {
                field_row(ui, "Name", |ui| {
                    let width = ui.available_width();
                    if let Some(entered) = text(ui, "Axis name", name, true, width) {
                        *name = entered;
                    }
                });
                field_row(ui, "Range", |ui| {
                    if let Some(entered) = number(ui, "Axis from", Some(*min), true, NUMBER) {
                        *min = entered;
                    }
                    ui.add_space(gap::xs());
                    if let Some(entered) = number(ui, "Axis to", Some(*max), true, NUMBER) {
                        *max = entered;
                    }
                });
            }
        }
        if let Some(wrong) = self.wrong() {
            message::under(ui, 0.0, wrong, Look::of(ui).bad);
        }
        let mut done = None;
        ui.horizontal(|ui| {
            if button_if(ui, if new { "Add" } else { "Done" }, self.is_filled()) {
                done = Some(true);
            }
            if button(ui, "Cancel") {
                done = Some(false);
            }
        });
        done
    }

    /// Makes the change the fields describe.
    pub(super) fn apply(self, cx: &Cx<'_>, here: &Here<'_>) {
        let glyph = here.glyph.name.clone();
        match self {
            Editor::Name { key, name } => rename(cx, here, &key, name.trim()),
            Editor::Between { layer: Some(layer), at } => {
                cx.enter(field_of(here), "layers.setIntermediate", json!({"glyph": glyph, "layer": layer, "coordinates": places(here.font, &at)}));
            }
            Editor::Between { layer: None, at } => {
                let params = json!({"glyph": glyph, "location": places(here.font, &at), "master": here.master});
                add_and_open(cx, here, move |session| session.execute("layers.addIntermediate", &params));
            }
            Editor::Alternate { layers, ranges } if !layers.is_empty() => {
                cx.enter(field_of(here), "layers.setAlternate", json!({"glyph": glyph, "layers": layers, "ranges": bounds(here.font, &ranges)}));
            }
            Editor::Alternate { ranges, .. } => {
                let (ranges, master) = (bounds(here.font, &ranges), here.master.to_owned());
                // The new drawing of the master in hand, its range and the drawings of the other masters are one step.
                add_and_open(cx, here, move |session| {
                    whole(session, "Alternate Shape", |session| {
                        let added = session.execute("layers.addBackupLayer", &json!({"glyphs": [&glyph], "master": master}))?;
                        let layer = added.get("layer").cloned().unwrap_or(Value::Null);
                        let params = json!({"glyph": &glyph, "layer": layer, "ranges": ranges, "allMasters": true});
                        session.execute("layers.setAlternate", &params)?;
                        Ok(added)
                    })
                });
            }
            Editor::Copy { from, ranges } => {
                let ranges = bounds(here.font, &ranges);
                let current = here.master.to_owned();
                add_and_open(cx, here, move |session| {
                    whole(session, "Duplicate Shape", |session| {
                        let mut open = Value::Null;
                        for (master, layer) in &from {
                            let added = session.execute("layers.addBackupLayer", &json!({"glyphs": [&glyph], "master": master, "from": layer}))?;
                            session.execute("layers.setAlternate", &json!({"glyph": &glyph, "layer": added["layer"], "ranges": &ranges}))?;
                            if *master == current || open.is_null() {
                                open = added;
                            }
                        }
                        Ok(open)
                    })
                });
            }
            Editor::Replace { place, shapes, name } => {
                let side = place.side().as_str();
                let params = json!({"glyph": glyph, "layer": place.layer, "side": side, "components": shapes, "base": name.trim()});
                cx.enter(field_of(here), "component.setBaseGlyph", params);
            }
            Editor::Axis { axis: None, name, min, max } => {
                let drawn = here.font.masters.iter().filter(|master| here.layer(&master.id).is_some());
                let masters: Vec<String> = drawn.map(|master| master.id.clone()).collect();
                let current = here.master.to_owned();
                // Each master gets the drawing of the other end, which starts as a copy of its own: one step with the axis.
                add_and_open(cx, here, move |session| {
                    whole(session, "Add Axis", |session| {
                        let name = name.trim();
                        let mut params = json!({"glyph": glyph, "min": min, "max": max});
                        if let Some(params) = params.as_object_mut().filter(|_| !name.is_empty()) {
                            params.insert("name".to_owned(), json!(name));
                        }
                        let made = session.execute("smartGlyph.addProperty", &params)?;
                        let axis = &made["property"]["name"];
                        let mut open = Value::Null;
                        for master in &masters {
                            session.execute("smartGlyph.setLayerPole", &json!({"glyph": glyph, "layer": master, "property": axis, "pole": "min"}))?;
                            let added = session.execute("layers.addBackupLayer", &json!({"glyphs": [&glyph], "master": master, "name": axis}))?;
                            session.execute(
                                "smartGlyph.setLayerPole",
                                &json!({"glyph": glyph, "layer": added["layer"], "property": axis, "pole": "max"}),
                            )?;
                            if *master == current {
                                open = added;
                            }
                        }
                        Ok(open)
                    })
                });
            }
            Editor::Axis { axis: Some(axis), name, min, max } => {
                cx.enter(field_of(here), "smartGlyph.setProperty", json!({"glyph": glyph, "property": axis, "name": name, "min": min, "max": max}));
            }
        }
    }
}

fn rename(cx: &Cx<'_>, here: &Here<'_>, key: &Key, name: &str) {
    let glyph = &here.glyph.name;
    match key {
        // A name of the app's own is no name, and a drawing without one keeps what it has.
        Key::Layer(id) if !name.is_empty() && here.layer(id).is_some_and(|old| old.info.name.as_deref() != Some(name)) => {
            cx.enter(field_of(here), "layers.rename", json!({"glyph": glyph, "layer": id, "name": name}));
        }
        Key::Background(id) if !name.is_empty() && here.layer(id).is_some_and(|layer| background_name(layer) != name) => {
            cx.enter(field_of(here), "layers.rename", json!({"glyph": glyph, "layer": id, "side": "background", "name": name}));
        }
        Key::Anchor(place, old) if !name.is_empty() && name != old => {
            let side = place.side().as_str();
            cx.enter(field_of(here), "anchor.rename", json!({"glyph": glyph, "layer": place.layer, "side": side, "anchor": old, "name": name}));
        }
        Key::Shape(place, index) => {
            let own = here.layer(&place.layer).and_then(|layer| layer.parts(place.side()).shapes.get(*index));
            let Some(Shape::Path(path)) = own else { return };
            let name = if name == format!("Path {}", index.saturating_add(1)) { "" } else { name };
            if path_name(path).unwrap_or_default() != name {
                let side = place.side().as_str();
                let params = json!({"glyph": glyph, "layer": place.layer, "side": side, "path": index, "name": name});
                cx.enter(field_of(here), "path.nameContour", params);
            }
        }
        Key::Set(range) => {
            let mut own =
                here.glyph.layers.iter().filter(|layer| if range.is_empty() { layer.is_master_layer() } else { range_of(here, layer) == *range });
            let Some(layer) = own.next() else { return };
            let old = own.chain([layer]).find_map(|layer| layer.own_text(SHAPE_NAME));
            // One letter alone is what the app calls a shape.
            let letter = old.is_none() && name.chars().count() == 1 && name.chars().all(|c| c.is_ascii_uppercase());
            if !letter && old.unwrap_or_default() != name {
                cx.enter(field_of(here), "layers.nameShape", json!({"glyph": glyph, "layer": layer.id, "name": name}));
            }
        }
        _ => {}
    }
}

/// Runs `steps`, which need each other's results, as one step of Undo that is made whole or not at all. `Session::one_step`
/// keeps what was done before a refused command, so they are tried first and taken back.
fn whole(session: &mut BaseSession, label: &str, steps: impl Fn(&mut BaseSession) -> Result<Value>) -> Result<Value> {
    let before = session.undo_len();
    let tried = steps(session);
    session.withdraw_newest_undo_steps(session.undo_len().saturating_sub(before))?;
    tried?;
    session.one_step(label, steps)
}

/// The name under which the fields of the open letter's drawings are entered.
pub(super) fn field_of(here: &Here<'_>) -> String {
    format!("drawings of {}", here.glyph.name)
}

/// The numbers by axis tag; an axis without one is left out.
fn places(font: &Font, at: &[Option<f64>]) -> Value {
    Value::Object(font.axes.iter().zip(at).filter_map(|(axis, value)| Some((axis.tag.clone(), json!((*value)?)))).collect())
}

/// The ranges by axis tag; an axis open at both ends is left out.
fn bounds(font: &Font, ranges: &[(Option<f64>, Option<f64>)]) -> Value {
    let ranged = font.axes.iter().zip(ranges).filter(|(_, (from, to))| from.is_some() || to.is_some());
    Value::Object(ranged.map(|(axis, (from, to))| (axis.tag.clone(), json!({"min": from, "max": to}))).collect())
}
