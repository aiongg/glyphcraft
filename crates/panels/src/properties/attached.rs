//! 20.2.5 Corner component, cap component, brush: what sits on the selected nodes, or was picked in Layers. Each value is one step of Undo.
//! It counts for the master shown, with ⌥ for all of them.

use glyphcraft_kit::controls::{check, icon_button, words};
use glyphcraft_kit::engine::model::Layer;
use glyphcraft_kit::engine::model::attach::{is_brush, is_cap};
use glyphcraft_kit::engine::model::corner::is_corner;
use glyphcraft_kit::{Cx, Label, Look, Now, Ui, Value, Way, json, own, size, way};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::acting::run_in_masters;
use glyphcraft_widgets::blocks::{Tabs, line as rule};
use glyphcraft_widgets::fields::{Num, SEVERAL, not_zero};

use super::path::SEGMENT;
use crate::head::{GAP, NUMBER, from_left, plain_row, row, sign};

/// *Follow*: the engine's words for the choices, their names and their icons.
const SIDES: [&str; 4] = ["left", "right", "both", "none"];
const SIDE_NAMES: [&str; 4] = ["Follow the Left Side", "Follow the Right Side", "Follow Both Sides", "Follow Neither Side"];
const SIDE_ICONS: [&str; 4] = ["side-left", "side-right", "sides", "empty"];

/// Whether one of the hints `at` is a corner component, a cap component or a brush.
pub fn any(layer: &Layer, at: impl IntoIterator<Item = usize>) -> bool {
    at.into_iter().filter_map(|at| layer.info.hints.get(at)).any(|hint| is_corner(hint) || is_cap(hint) || is_brush(hint))
}

/// A part of one kind, as the engine describes it.
#[derive(Clone, Copy)]
struct Kind {
    key: &'static str,
    icon: &'static str,
    /// The parameter that lists the parts.
    list: &'static str,
    scale: &'static str,
}

const CORNER: Kind = Kind { key: "corner", icon: "corner", list: "corners", scale: "cornerComponent.setScale" };
const CAP: Kind = Kind { key: "cap", icon: "cap-round", list: "caps", scale: "capComponent.setScale" };

/// How a brush covers its line.
const COVERS: [&str; 2] = ["Stretch", "Repeat"];
/// The most copies of a brush that the engine takes.
const MOST_COPIES: f64 = 1000.0;

#[derive(Default)]
pub struct Attached {
    about: Asked,
}

impl Attached {
    /// The fields for the hints picked in the drawing `at` (glyph and layer), else for what sits on the selected nodes. `named`:
    /// each part begins with its name.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, at: (&str, &str), hints: &[usize], points: &[(usize, usize)], named: bool) {
        let (glyph, layer) = at;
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
                if named {
                    name(ui, kind.icon, part);
                }
                // A path can have both, with the same fields.
                ui.push_id(kind.key, |ui| scaled(ui, cx, glyph, layer, kind, part));
            }
        }
        let brush = &answer.value["brush"];
        if !brush.is_null() {
            if named {
                name(ui, "stroke-width", brush);
            }
            brushed(ui, cx, glyph, layer, brush);
        }
    }
}

/// The part under something else: a line, its icon and the shape of the font it is made of.
fn name(ui: &mut Ui, icon: &str, part: &Value) {
    rule(ui);
    row(ui, icon, "Shape", |ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), size::control()), egui::Sense::hover());
        words(ui, rect, part["name"].as_str().map_or_else(|| Label::from(SEVERAL), own), Look::of(ui).text);
    });
}

fn brushed(ui: &mut Ui, cx: &Cx<'_>, glyph: &str, layer: &str, brush: &Value) {
    let all = ui.input(|input| input.modifiers.alt);
    let set = |repeat: bool, copies: Option<f64>| {
        let mut params = json!({"glyph": glyph, "layer": layer, "brushes": brush["hints"], "repeat": repeat});
        if let (Some(params), Some(copies)) = (params.as_object_mut(), copies) {
            params.insert("copies".to_owned(), json!(copies.round().clamp(1.0, MOST_COPIES)));
        }
        run_in_masters(cx, all, "brush.setRepeat", params);
    };
    let repeat = brush["repeat"].as_bool();
    let copies = |ui: &mut Ui| {
        let now = Now::told(brush["copies"].as_f64(), &brush["ranges"]["copies"]);
        if let Some(copies) = Num::now("Copies", now).decimals(0).tip("Copies").show(ui, NUMBER) {
            set(true, Some(copies));
        }
    };
    let beside = plain_row(ui, size::control(), |ui| {
        if let Some(at) = Tabs::new("Along the Line", &COVERS, repeat.map(usize::from)).fitted().show(ui) {
            set(at == 1, None);
        }
        let free = ui.available_width() - NUMBER;
        if repeat == Some(true) && free >= 0.0 {
            ui.add_space(free);
            copies(ui);
        }
        free >= 0.0
    });
    // Long names of the two leave no room for it.
    if repeat == Some(true) && !beside {
        plain_row(ui, size::control(), copies);
    }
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
    let fit = part["fit"].as_bool();
    row(ui, "expand", "Scale", |ui| {
        let flips = 2.0 * size::control();
        let width = ((ui.available_width() - flips - 2.0 * GAP) / 2.0).min(NUMBER);
        for (at, label, key) in from_left([(0, "Width", "scaleX"), (1, "Height", "scaleY")]) {
            // With *Fit to Stem* on the stem gives the width.
            let now = Now::told(part["scale"][at].as_f64(), &part["ranges"][key]);
            let field = Num::now(label, now).decimals(0).unit("%").by_unit().tip(label).enabled(at == 1 || fit != Some(true));
            if let Some(value) = not_zero(cx, label, field.show(ui, width)) {
                set(kind.scale, key, json!(value.clamp(-10_000.0, 10_000.0)));
            }
        }
        ui.add_space((ui.available_width() - flips).max(0.0));
        ui.spacing_mut().item_spacing.x = 0.0;
        let room = ui.available_rect_before_wrap();
        let track = Way::of(room).rect(egui::Rect::from_min_size(room.min, egui::vec2(flips, size::control())));
        ui.painter().rect_filled(track, size::RADIUS, Look::of(ui).band);
        for (icon, name, axis) in
            from_left([("flip-horizontal", "Flip Horizontally", "horizontal"), ("flip-vertical", "Flip Vertically", "vertical")])
        {
            if icon_button(ui, icon, name, true) {
                set(kind.scale, "flip", json!(axis));
            }
        }
    });
    if kind.key == CORNER.key {
        let now = part["mode"].as_str().and_then(|mode| SIDES.iter().position(|side| *side == mode));
        let tabs = Tabs::new("Follow", &SIDE_NAMES, now).icons(&SIDE_ICONS).each(SEGMENT);
        if let Some(side) = way::as_it_is(|| tabs.show(ui)).and_then(|at| SIDES.get(at)) {
            set("cornerComponent.setAlignment", "mode", json!(side));
        }
        return;
    }
    plain_row(ui, size::control(), |ui| {
        if let Some(on) = check(ui, "Fit to Stem", fit == Some(true)) {
            set("capComponent.setFit", "fit", json!(on));
        }
        ui.add_space((ui.available_width() - NUMBER - size::ICON - GAP).max(0.0));
        let sign = sign(ui, "from-left", "Place", size::ICON);
        let field =
            Num::now("Place", Now::told(part["place"].as_f64(), &part["ranges"]["place"])).held(sign).tip("Out of the stem, or into it below 0");
        if let Some(place) = field.show(ui, NUMBER) {
            set("capComponent.setPlace", "place", json!(place.clamp(-10_000.0, 10_000.0)));
        }
    });
}
