//! 20.2.5 Corner component, cap component, brush: what sits on the selected nodes, or was picked in Layers. Each value is one step of Undo.
//! It counts for the master shown, with ⌥ for all of them.

use glyphcraft_kit::controls::{check, icon_button, section, words};
use glyphcraft_kit::engine::model::Layer;
use glyphcraft_kit::engine::model::attach::{is_brush, is_cap};
use glyphcraft_kit::engine::model::corner::is_corner;
use glyphcraft_kit::{Cx, Look, Ui, Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::acting::run_in_masters;
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::row;

use super::choice;

/// *Follow*: the names of the choices and the engine's words for them.
const SIDES: [(&str, &str); 4] = [("Left", "left"), ("Right", "right"), ("Both", "both"), ("Neither", "none")];

/// Whether one of the hints `at` is a corner component, a cap component or a brush.
pub fn any(layer: &Layer, at: impl IntoIterator<Item = usize>) -> bool {
    at.into_iter().filter_map(|at| layer.info.hints.get(at)).any(|hint| is_corner(hint) || is_cap(hint) || is_brush(hint))
}

/// A part of one kind, as the engine describes it.
#[derive(Clone, Copy)]
struct Kind {
    key: &'static str,
    heading: &'static str,
    /// The parameter that lists the parts.
    list: &'static str,
    scale: &'static str,
}

const CORNER: Kind = Kind { key: "corner", heading: "Corner Component", list: "corners", scale: "cornerComponent.setScale" };
const CAP: Kind = Kind { key: "cap", heading: "Cap Component", list: "caps", scale: "capComponent.setScale" };

/// How a brush covers its line.
const COVERS: [&str; 2] = ["Stretch", "Repeat"];
/// The most copies of a brush that the engine takes.
const MOST_COPIES: f64 = 1000.0;

#[derive(Default)]
pub struct Attached {
    about: Asked,
}

impl Attached {
    /// The sections for the hints picked, else for what sits on the selected nodes.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, glyph: &str, layer: &str, hints: &[usize], points: &[(usize, usize)]) {
        if hints.is_empty() && points.is_empty() {
            return;
        }
        let mut question = json!({"glyph": glyph, "layer": layer});
        if let Some(question) = question.as_object_mut() {
            if hints.is_empty() {
                question.insert("points".to_owned(), json!(points));
            } else {
                question.insert("hints".to_owned(), json!(hints));
            }
        }
        let Some(answer) = self.about.get(ui, cx, "corner.describe", &question).filter(|answer| *answer.asked == question) else { return };
        for kind in [CORNER, CAP] {
            let part = &answer.value[kind.key];
            if !part.is_null() {
                scaled(ui, cx, glyph, layer, kind, part);
            }
        }
        let brush = &answer.value["brush"];
        if let Some(name) = brush["name"].as_str() {
            brushed(ui, cx, glyph, layer, name, brush);
        }
    }
}

/// The shape of the font that the part is made of.
fn named(ui: &mut Ui, label: &str, name: &str) {
    row(ui, label, |ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), size::CONTROL), egui::Sense::hover());
        words(ui, rect, name, Look::of(ui).text);
    });
}

fn brushed(ui: &mut Ui, cx: &Cx<'_>, glyph: &str, layer: &str, name: &str, brush: &Value) {
    let all = ui.input(|input| input.modifiers.alt);
    let set = |repeat: bool, copies: Option<f64>| {
        let mut params = json!({"glyph": glyph, "layer": layer, "brushes": brush["hints"], "repeat": repeat});
        if let (Some(params), Some(copies)) = (params.as_object_mut(), copies) {
            params.insert("copies".to_owned(), json!(copies.round().clamp(1.0, MOST_COPIES)));
        }
        run_in_masters(cx, all, "brush.setRepeat", params);
    };
    section(ui, "Brush", |ui| {
        ui.spacing_mut().item_spacing.y = gap::S;
        named(ui, "Shape", name);
        let repeat = brush["repeat"].as_bool();
        row(ui, "Along the Line", |ui| {
            if let Some(at) = choice(ui, "Along the Line", repeat.map(usize::from), &COVERS) {
                set(at == 1, None);
            }
        });
        if repeat == Some(true) {
            row(ui, "Copies", |ui| {
                let width = ui.available_width().min(size::CONTROL * 3.0);
                if let Some(copies) = Num::shared("Copies", brush["copies"].as_f64()).decimals(0).show(ui, width) {
                    set(true, Some(copies));
                }
            });
        }
    });
}

fn scaled(ui: &mut Ui, cx: &Cx<'_>, glyph: &str, layer: &str, kind: Kind, part: &Value) {
    let all = ui.input(|input| input.modifiers.alt);
    let set = |command: &'static str, key: &str, value: Value| {
        let mut params = json!({"glyph": glyph, "layer": layer});
        if let Some(params) = params.as_object_mut() {
            params.insert(kind.list.to_owned(), part[kind.list].clone());
            params.insert(key.to_owned(), value);
        }
        run_in_masters(cx, all, command, params);
    };
    section(ui, kind.heading, |ui| {
        ui.spacing_mut().item_spacing.y = gap::S;
        if let Some(name) = part["name"].as_str() {
            named(ui, "Shape", name);
        }
        let fit = part["fit"].as_bool();
        let width = (ui.available_width() - size::CONTROL - gap::S).clamp(size::CONTROL, size::CONTROL * 3.0);
        for (at, label, key) in [(0, "Width", "scaleX"), (1, "Height", "scaleY")] {
            row(ui, label, |ui| {
                // With *Fit* on the stem gives the width.
                let field = Num::shared(label, part["scale"][at].as_f64()).decimals(0).unit("%").enabled(at == 1 || fit != Some(true));
                if let Some(value) = field.show(ui, width).filter(|value| *value != 0.0) {
                    set(kind.scale, key, json!(value.clamp(-10_000.0, 10_000.0)));
                }
            });
        }
        row(ui, "Flip", |ui| {
            if icon_button(ui, "flip-horizontal", "Flip Horizontally", true) {
                set(kind.scale, "flip", json!("horizontal"));
            }
            if icon_button(ui, "flip-vertical", "Flip Vertically", true) {
                set(kind.scale, "flip", json!("vertical"));
            }
        });
        if kind.key == CORNER.key {
            let now = part["mode"].as_str().and_then(|mode| SIDES.iter().position(|side| side.1 == mode));
            row(ui, "Follow", |ui| {
                if let Some(side) = choice(ui, "Follow", now, &SIDES.map(|side| side.0)).and_then(|at| SIDES.get(at)) {
                    set("cornerComponent.setAlignment", "mode", json!(side.1));
                }
            });
        } else {
            row(ui, "", |ui| {
                if let Some(on) = check(ui, "Fit", fit == Some(true)) {
                    set("capComponent.setFit", "fit", json!(on));
                }
            });
            row(ui, "Place", |ui| {
                let field = Num::shared("Place", part["place"].as_f64()).tip("Out of the stem, or into it below 0");
                if let Some(place) = field.show(ui, width) {
                    set("capComponent.setPlace", "place", json!(place.clamp(-10_000.0, 10_000.0)));
                }
            });
        }
    });
}
