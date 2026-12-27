//! The fields that open in the list: a version's name, the place of a drawing between masters, the range of a switch
//! shape, a component's axis. Nothing changes until **Add** or **Done**, which is one step of Undo.

use glyphcraft_kit::controls::{button, field_row, number, text};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::{Cx, Ui, Value, gap, json};

use super::{Act, Here, add_and_open};

/// The width of a field for a number.
const NUMBER: f32 = 56.0;

pub(super) enum Editor {
    /// Renames a version.
    Name { layer: String, name: String },
    /// A drawing between masters, at a number on each axis; `layer` is `None` for a new one.
    Between { layer: Option<String>, at: Vec<Option<f64>> },
    /// A switch shape, within a range on each axis.
    Switch { layer: Option<String>, ranges: Vec<(Option<f64>, Option<f64>)> },
    /// An axis of a component: its name before the change, `None` for a new one, and what it shall be.
    Axis { axis: Option<String>, name: String, min: f64, max: f64 },
}

impl Editor {
    pub(super) fn between(here: &Here<'_>, layer: Option<&str>) -> Editor {
        let found = layer.and_then(|id| here.layer(id));
        let master = found.map_or(here.master, |layer| layer.master.as_str());
        let location = here.font.masters.iter().find(|m| m.id == master).map(|m| m.location.in_order(&here.font.axes));
        let own = found.map(|layer| layer.info.attrs.coordinates.in_order(&here.font.axes));
        let at = (0..here.font.axes.len())
            .map(|i| own.as_ref().and_then(|own| own.get(i).copied().flatten()).or_else(|| location.as_ref().and_then(|at| at.get(i).copied())))
            .collect();
        Editor::Between { layer: layer.map(str::to_owned), at }
    }

    pub(super) fn switch(here: &Here<'_>, layer: Option<&str>) -> Editor {
        let own = layer.and_then(|id| here.layer(id)).map(|layer| layer.info.attrs.axis_rules.in_order(&here.font.axes));
        let ranges =
            (0..here.font.axes.len()).map(|i| own.as_ref().and_then(|own| own.get(i)).map_or((None, None), |rule| (rule.min, rule.max))).collect();
        Editor::Switch { layer: layer.map(str::to_owned), ranges }
    }

    /// Whether it makes a new drawing: its fields then stand under the master one works in.
    pub(super) fn is_new(&self) -> bool {
        matches!(self, Editor::Between { layer: None, .. } | Editor::Switch { layer: None, .. } | Editor::Axis { axis: None, .. })
    }

    /// Whether its fields stand under the row of the drawing `id`; a name is changed in the row itself.
    pub(super) fn changes(&self, id: &str) -> bool {
        matches!(self, Editor::Between { layer: Some(layer), .. } | Editor::Switch { layer: Some(layer), .. } if layer == id)
    }

    pub(super) fn show(&mut self, ui: &mut Ui, here: &Here<'_>, acts: &mut Vec<Act>) {
        let new = self.is_new();
        match self {
            Editor::Name { .. } => return,
            Editor::Between { at, .. } => {
                for (axis, value) in here.font.axes.iter().zip(at) {
                    field_row(ui, &axis.name, |ui| {
                        if let Some(entered) = number(ui, &format!("{} at", axis.tag), *value, true, NUMBER) {
                            *value = Some(entered);
                        }
                    });
                }
            }
            Editor::Switch { ranges, .. } => {
                for (axis, (from, to)) in here.font.axes.iter().zip(ranges) {
                    field_row(ui, &axis.name, |ui| {
                        if let Some(entered) = number(ui, &format!("{} from", axis.tag), *from, true, NUMBER) {
                            *from = Some(entered);
                        }
                        ui.add_space(gap::XS);
                        if let Some(entered) = number(ui, &format!("{} to", axis.tag), *to, true, NUMBER) {
                            *to = Some(entered);
                        }
                    });
                }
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
                    ui.add_space(gap::XS);
                    if let Some(entered) = number(ui, "Axis to", Some(*max), true, NUMBER) {
                        *max = entered;
                    }
                });
            }
        }
        ui.horizontal(|ui| {
            if button(ui, if new { "Add" } else { "Done" }) {
                acts.push(Act::Done(true));
            }
            if button(ui, "Cancel") {
                acts.push(Act::Done(false));
            }
        });
    }

    /// Makes the change the fields describe.
    pub(super) fn apply(self, cx: &Cx<'_>, here: &Here<'_>) {
        let glyph = here.glyph.name.clone();
        match self {
            Editor::Name { layer, name } => {
                if here.layer(&layer).is_some_and(|old| old.info.name.as_deref() != Some(name.as_str())) {
                    cx.enter(field_of(here), "layers.rename", json!({"glyph": glyph, "layer": layer, "name": name}));
                }
            }
            Editor::Between { layer: Some(layer), at } => {
                cx.enter(field_of(here), "layers.setIntermediate", json!({"glyph": glyph, "layer": layer, "coordinates": places(here.font, &at)}));
            }
            Editor::Between { layer: None, at } => {
                let params = json!({"glyph": glyph, "location": places(here.font, &at), "master": here.master});
                add_and_open(cx, here.master, move |session| session.execute("layers.addIntermediate", &params));
            }
            Editor::Switch { layer: Some(layer), ranges } => {
                cx.enter(field_of(here), "layers.setAlternate", json!({"glyph": glyph, "layer": layer, "ranges": bounds(here.font, &ranges)}));
            }
            Editor::Switch { layer: None, ranges } => {
                let (ranges, master) = (bounds(here.font, &ranges), here.master.to_owned());
                // A new drawing and its range are one step.
                add_and_open(cx, here.master, move |session| {
                    session.one_step("Switch Shape", |session| {
                        let added = session.execute("layers.addBackupLayer", &json!({"glyphs": [&glyph], "master": master}))?;
                        let layer = added.get("layer").cloned().unwrap_or(Value::Null);
                        session.execute("layers.setAlternate", &json!({"glyph": &glyph, "layer": layer, "ranges": ranges}))?;
                        Ok(added)
                    })
                });
            }
            Editor::Axis { axis: None, name, min, max } => {
                let drawn = here.font.masters.iter().filter(|master| here.layer(&master.id).is_some());
                let masters: Vec<String> = drawn.map(|master| master.id.clone()).collect();
                let current = here.master.to_owned();
                // Each master gets the drawing of the other end, which starts as a copy of its own: one step with the axis.
                add_and_open(cx, here.master, move |session| {
                    session.one_step("Add Axis", |session| {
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
