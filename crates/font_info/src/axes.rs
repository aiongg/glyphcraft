//! 22.1.6 Axes: a card for each axis with its name and tag, and the places that have masters on a line.

use craft::ui::contract::{Bind, Entry, Props as _, Show as _, Sizing};
use craft::ui::pickers::ComboBox;
use egui::{Rect, Ui, vec2};
use glyphcraft_interp::params;
use glyphcraft_kit::controls::{button, field_row, icon_button};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::{Font, Master, axes};
use glyphcraft_kit::menu::{menu_button, menu_line, menu_row};
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Label, Look, Part, Room, Value, fill, gap, json, ours, own, size, t, way};
use glyphcraft_widgets::blocks::{AxisPlace, axis_places};
use glyphcraft_widgets::fields::{Line, trimmed};
use glyphcraft_widgets::grip::Grips;
use glyphcraft_widgets::side_list::order;

use crate::exports::is_static;
use crate::features::ask;
use crate::page;
use crate::sheet::{Hand, batch};

/// An axis the menu offers: its name, its tag, and the number every master and export gets on it.
type Usual = (&'static str, &'static str, f64);
const AXES: &[Usual] = &[
    ("Weight", "wght", 400.0),
    ("Width", "wdth", 100.0),
    ("Optical Size", "opsz", 12.0),
    ("Italic", "ital", 0.0),
    ("Slant", "slnt", 0.0),
    ("Grade", "GRAD", 0.0),
];
/// More axes, in the list of the name.
const MORE_AXES: &[&str] =
    &["Thick Stroke", "Thin Stroke", "Counter Width", "Uppercase Height", "Lowercase Height", "Ascender Height", "Descender Depth", "Figure Height"];
/// The name of an axis as it is shown: the usual one where the file has only a plain form of it (`weight`, `optical`).
/// The file keeps its own.
pub(crate) fn shown_name<'a>(tag: &str, name: &'a str) -> &'a str {
    let plain = name.to_lowercase();
    let usual = AXES.iter().find(|axis| axis.1 == tag && !plain.is_empty() && axis.0.to_lowercase().starts_with(&plain));
    usual.map_or(name, |axis| axis.0)
}

/// The name of an axis the app offers: one of its own where the tag has a usual one.
fn offered<'a>(tag: &str, name: &'a str) -> Label<'a> {
    if AXES.iter().any(|axis| axis.1 == tag) { ours(name) } else { own(name) }
}

const REMOVE: &str = "font.axes.remove";
/// The question that says which axis **Axis Mappings** opens at.
pub(crate) const SHOW_TABLE: &str = "font.axes.mapping";

/// A table of the parameter `Axis Mappings` for an axis the font does not have.
struct Loose {
    tag: String,
    name: String,
    /// The number the masters and exports get when the axis is added.
    usual: f64,
    range: String,
}

fn loose(font: &Font) -> Vec<Loose> {
    let tables = font.info.params.get(axes::AXIS_MAPPINGS).and_then(|value| value.as_dict());
    let entries = tables.into_iter().flat_map(|dict| dict.entries.iter());
    let without = entries.map(|(tag, _)| tag.as_str()).filter(|tag| !font.axes.iter().any(|axis| axis.tag == *tag));
    without
        .filter_map(|tag| {
            let points = axes::mapping_parameter(font, tag)?;
            let (low, high) = (points.first()?.0, points.last()?.0);
            let known = AXES.iter().find(|axis| axis.1 == tag);
            let name = known.map_or(tag, |axis| axis.0).to_owned();
            let usual = known.map_or(low, |axis| axis.2).max(low).min(high);
            Some(Loose { tag: tag.to_owned(), name, usual, range: range_text(low, high) })
        })
        .collect()
}

fn range_text(low: f64, high: f64) -> String {
    format!("{}\u{2013}{}", trimmed(low, 1), trimmed(high, 1))
}

/// Takes the table of `tag` out of the parameter, as one step of Undo.
fn remove_table(cx: &Cx<'_>, font: &Font, tag: &str) {
    let mut all = match params::axis_mappings(font) {
        Ok(all) => all,
        Err(e) => return cx.say(glyphcraft_kit::sentence(&e.to_string())),
    };
    all.retain(|(known, _)| known != tag);
    let points = |points: &[(f64, f64)]| Value::Object(points.iter().map(|(seen, inside)| (seen.to_string(), json!(inside))).collect());
    let value = Value::Object(all.iter().map(|(tag, list)| (tag.clone(), points(list))).collect());
    let edit = if all.is_empty() { json!({"kind": "remove"}) } else { json!({"kind": "value", "value": value}) };
    cx.run("font.info.editRow", json!({"scope": "font", "row": {"kind": "param", "key": axes::AXIS_MAPPINGS}, "edit": edit}));
}
const QUESTION: f32 = 320.0;

/// 23.4.10 Remove the last axis: what goes with it.
#[derive(Default)]
pub struct RemoveLast {
    about: Option<Value>,
    hand: Hand,
}

impl Part for RemoveLast {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        if self.about.is_none() {
            let question = cx.stand.question.as_ref().filter(|question| question.command == REMOVE);
            self.about = question.map(|question| question.params.clone());
        }
        let name = cx.font().and_then(|font| font.axes.first()).map(|axis| shown_name(&axis.tag, &axis.name).to_owned());
        Some(fill!("Remove the axis {name}?", name = name.unwrap_or_default()))
    }

    fn room(&self) -> Room {
        Room::Wide(QUESTION)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        for (name, count) in left_out(font) {
            field_row(ui, name, |ui| ui.label(count.to_string()));
        }
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if let Some(params) = self.about.take().filter(|_| button == "Remove") {
            self.hand.run(cx, REMOVE, params);
        }
        true
    }
}

/// What holds only along the first axis, by what it is called and how many there are.
fn left_out(font: &Font) -> Vec<(&'static str, usize)> {
    let Some(axis) = font.axes.first() else { return Vec::new() };
    let layers = font.glyphs.iter().flat_map(|glyph| glyph.layers.iter());
    let between = layers.filter(|layer| layer.info.attrs.coordinates.on(axis.id).is_some_and(Option::is_some)).count();
    let counts = [("Masters", font.masters.len()), ("Intermediate layers", between), ("Instances", font.instances.len())];
    counts.into_iter().filter(|(_, count)| *count > 0).collect()
}

const NAME: f32 = 170.0;
const TAG: f32 = 64.0;

pub fn show(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand) {
    let (Some(doc), Some(font)) = (cx.doc(), cx.font()) else { return };
    let taken = |tag: &str| font.axes.iter().any(|axis| axis.tag == tag);
    let loose = loose(font);
    let mut add: Option<Option<(&str, &str, f64)>> = None;
    page::heading(ui, "Axes", |ui| {
        menu_button(ui, "plus", "Add an axis", true, |ui| {
            // Those the file has a table for come first.
            for table in &loose {
                if menu_row(ui, offered(&table.tag, &table.name), true) {
                    add = Some(Some((&table.name, &table.tag, table.usual)));
                }
            }
            if !loose.is_empty() {
                menu_line(ui);
            }
            for axis in AXES.iter().filter(|axis| !loose.iter().any(|table| table.tag == axis.1)) {
                if menu_row(ui, axis.0, !taken(axis.1)) {
                    add = Some(Some(*axis));
                }
            }
            menu_line(ui);
            if menu_row(ui, "Own Axis", true) {
                add = Some(None);
            }
        });
    });
    let mut names: Vec<Entry<String>> = AXES.iter().map(|(name, ..)| Entry::new((*name).to_owned(), t(name))).collect();
    names.extend(MORE_AXES.iter().map(|name| Entry::new((*name).to_owned(), t(name))));
    let mut grips = Grips::default();
    ui.spacing_mut().item_spacing.y = gap::m();
    for (at, axis) in font.axes.iter().enumerate() {
        let set = |key: &str, value: Value| hand.run(cx, "font.axes.set", json!({"axis": at, key: value}));
        let look = Look::of(ui);
        let card = egui::Frame::new().fill(look.paper).stroke(look.rule()).corner_radius(size::RADIUS_MENU).inner_margin(gap::m());
        ui.push_id(axis.id, |ui| {
            card.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = gap::s();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap::s();
                    grips.row(ui, "axis");
                    ui.allocate_ui(vec2(NAME, size::control()), |ui| {
                        ui.set_width(NAME);
                        let combo = ComboBox::new(t("Name of the axis"), Bind::given(shown_name(&axis.tag, &axis.name).to_owned()), &names)
                            .sizing(Sizing::FillWidth)
                            .id_salt("name");
                        let out = combo.show(ui).edit;
                        glyphcraft_kit::controls::given_by(ui, out.response.id, "", &out.events.committed());
                        if let Some(name) = out.events.committed() {
                            set("name", json!(name));
                        }
                    });
                    if let Some(tag) = Line::new("Tag", Some(&axis.tag)).most(4).mono().show(ui, TAG) {
                        set("tag", json!(tag));
                    }
                    ui.with_layout(way::from_end(egui::Align::Center), |ui| {
                        if icon_button(ui, "minus", "Remove the axis", true) {
                            // Without the last axis the masters no longer differ: that is asked about first.
                            let params = json!({"axis": at});
                            if font.axes.len() == 1 {
                                ask(cx, Question { command: REMOVE, params, names: Vec::new() }, "23.4.10");
                            } else {
                                hand.run(cx, REMOVE, params);
                            }
                        }
                        let table = axes::mapping_parameter(font, &axis.tag).filter(|points| !points.is_empty());
                        let ends = table.as_ref().and_then(|points| Some(range_text(points.first()?.0, points.last()?.0)));
                        let label: Label<'_> = ends.map_or_else(|| "Mapping…".into(), |range| fill!("Mapping {range}…", range));
                        if button(ui, label) {
                            ask(cx, Question { command: SHOW_TABLE, params: json!({"axis": at}), names: Vec::new() }, "23.4.1");
                        }
                        let (icon, tip) = if axis.hidden { ("eye-off", "Hidden in other apps") } else { ("eye", "Shown in other apps") };
                        if icon_button(ui, icon, tip, true) {
                            set("hidden", json!(!axis.hidden));
                        }
                    });
                });
                places(ui, cx, doc, font, at);
            });
        });
    }
    for table in &loose {
        let look = Look::of(ui);
        let card = egui::Frame::new().stroke(look.rule()).corner_radius(size::RADIUS_MENU).inner_margin(gap::m());
        ui.push_id(&table.tag, |ui| {
            card.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap::s();
                    ui.weak(offered(&table.tag, &table.name).shown());
                    ui.weak(&table.range);
                    ui.with_layout(way::from_end(egui::Align::Center), |ui| {
                        if icon_button(ui, "minus", "Remove the table", true) {
                            remove_table(cx, font, &table.tag);
                        }
                        if button(ui, "Use") {
                            add = Some(Some((&table.name, &table.tag, table.usual)));
                        }
                    });
                });
            });
        });
    }
    if let Some((from, to)) = grips.end(ui) {
        hand.run(cx, "font.axes.reorder", json!({"order": order(font.axes.len(), from, to)}));
    }
    if let Some(axis) = add {
        add_axis(cx, hand, axis);
    }
}

/// How far a master stands from the main one on the other axes.
fn aside(font: &Font, axis: usize, master: &Master) -> f64 {
    let Some(main) = axes::origin(font) else { return 0.0 };
    let apart = |i: usize| (master.location.design(&font.axes, i) - main.location.design(&font.axes, i)).abs();
    (0..font.axes.len()).filter(|&i| i != axis).map(apart).sum()
}

/// The line of an axis: a dot for each place with masters, a small line for each place of a style.
fn places(ui: &mut Ui, cx: &Cx<'_>, doc: &DocState, font: &Font, axis: usize) {
    let mapping = axes::mapping(font, axis);
    let mut dots: Vec<(f64, &Master)> = Vec::new();
    for master in font.masters.iter() {
        let value = mapping.to_user(master.location.design(&font.axes, axis));
        if !value.is_finite() {
            continue;
        }
        match dots.iter_mut().find(|(other, _)| (other - value).abs() < 1e-6) {
            Some(dot) if aside(font, axis, master) < aside(font, axis, dot.1) => dot.1 = master,
            Some(_) => {}
            None => dots.push((value, master)),
        }
    }
    dots.sort_by(|a, b| a.0.total_cmp(&b.0));
    let styles = font.instances.iter().filter(|instance| is_static(instance));
    let styles: Vec<f64> = styles.map(|instance| axes::instance_axis_value(font, axis, instance)).filter(|value| value.is_finite()).collect();
    let ends = dots.iter().map(|dot| dot.0).chain(styles.iter().copied());
    let (low, high) = ends.fold((f64::MAX, f64::MIN), |(low, high), value| (low.min(value), high.max(value)));
    let by_ratio = font.axes.get(axis).is_some_and(|axis| axis.tag == "opsz") && low > 0.0;
    let part = |value: f64| {
        let part = match (by_ratio, high > low) {
            (_, false) => 0.0,
            (true, true) => (value / low).ln() / (high / low).ln(),
            (false, true) => (value - low) / (high - low),
        };
        part as f32
    };
    let shown: Vec<AxisPlace> = dots.iter().map(|(value, _)| AxisPlace { at: part(*value), number: trimmed(*value, 1) }).collect();
    let ticks: Vec<f32> = styles.iter().map(|&value| part(value)).collect();
    let ink = Look::of(ui).text;
    axis_places(ui, &shown, &ticks, &|painter, at, place: Rect| {
        let Some((_, master)) = dots.get(at) else { return };
        if let Some(letter) = page::letter_for(cx, doc, &master.id, "n") {
            cx.letters.paint_in(painter, doc, letter, &master.id, place, ink);
        }
    });
}

/// Adds an axis and gives every master and export the usual number on it, as one step of Undo.
fn add_axis(cx: &Cx<'_>, hand: &Hand, axis: Option<(&str, &str, f64)>) {
    let axis = axis.map(|(name, tag, usual)| (name.to_owned(), tag.to_owned(), usual));
    hand.work(cx, move |session| {
        let font = session.font().map_err(|e| glyphcraft_kit::plain(&e))?;
        let Some((name, tag, usual)) = axis else {
            let names: Vec<&str> = font.axes.iter().map(|axis| axis.name.as_str()).collect();
            let free = (1..=names.len().saturating_add(1)).map(|n| format!("Axis {n}")).find(|name| !names.contains(&name.as_str()));
            return batch(session, "Add Axis", vec![("font.axes.add", json!({"name": free.unwrap_or_default()}))]);
        };
        // Where the file has a table for the axis, the usual number is one users see: the masters get its own.
        let design = match axes::mapping_parameter(font, &tag).filter(|points| !points.is_empty()) {
            Some(points) => axes::Mapping::new(points, usual).to_design(usual),
            None => usual,
        };
        let mut steps = vec![("font.axes.add", json!({"name": name, "tag": tag, "value": design}))];
        for (command, what, count) in
            [("font.master.setAxisLocation", "masters", font.masters.len()), ("font.instance.setAxisLocation", "instances", font.instances.len())]
        {
            if design != 0.0 && count > 0 {
                let all: Vec<usize> = (0..count).collect();
                let mut location = serde_json::Map::new();
                location.insert(tag.clone(), json!(design));
                steps.push((command, json!({what: all, "location": location})));
            }
        }
        batch(session, "Add Axis", steps)
    });
}
