//! 20.2.4 Component: whether the selected components align themselves, the anchor they sit on and, for those of a smart
//! glyph, its axes. A drag on a slider is one step of Undo.

use std::cell::Cell;

use glyphcraft_kit::controls::{Slide, check, slider_in_row, words};
use glyphcraft_kit::engine::model::{Layer, Shape};
use glyphcraft_kit::menu::{menu_pictured, menu_pictured_words};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::{Ask, Cx, Label, Look, Now, Ui, Value, Way, all_own, gap, icons, json, own, size, told};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::blocks::line as rule;
use glyphcraft_widgets::fields::{Num, SEVERAL};

use super::choice;
use crate::head::{NUMBER, plain_row, row};

/// The column of the axes' names.
const AXIS: f32 = 52.0;

/// The selected components of the open letter.
pub struct Chosen<'a> {
    pub glyph: &'a str,
    pub layer: &'a Layer,
    /// The shapes of the side one works on, and that side.
    pub shapes: &'a [Shape],
    pub side: &'static str,
    /// The places of the components among them.
    pub parts: Vec<usize>,
}

#[derive(Default)]
pub struct Components {
    about: Asked,
    axes: Asked,
    forms: Asked,
    /// Where the slider of several components stands while it is dragged.
    dragged: Cell<f64>,
}

impl Components {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
        let question = json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "shapes": chosen.parts});
        let axes = self.axes.get(ui, cx, "smart.describe", &question).filter(|answer| *answer.asked == question);
        let axes = axes.as_deref().and_then(|answer| answer["rows"].as_array()).filter(|axes| !axes.is_empty());
        if let Some(axes) = axes {
            rule(ui);
            for axis in axes {
                self.axis(ui, cx, chosen, axis);
            }
        }
        let answer = self.about.get(ui, cx, "component.describe", &question).filter(|answer| *answer.asked == question);
        let about = answer.as_deref().map_or(&Value::Null, |answer| &answer["component"]);
        if !about.is_null() {
            rule(ui);
            // Nothing in a background is aligned or attached to an anchor.
            if chosen.side == "foreground" {
                alignment(ui, cx, chosen, about);
                anchor(ui, cx, chosen, about);
            }
            strokes(ui, cx, chosen, about);
        }
        if chosen.side == "foreground" {
            let answer =
                self.forms.get(ui, cx, "component.forms", &json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "components": chosen.parts}));
            if let Some(answer) = answer {
                form(ui, cx, chosen, &answer);
            }
        }
    }

    /// A slider for a property of the smart glyph, or a check box for one that is either end.
    fn axis(&self, ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>, axis: &Value) {
        let (Some(name), Some(min), Some(max)) = (axis["name"].as_str(), axis["min"].as_f64(), axis["max"].as_f64()) else { return };
        let parts: Vec<usize> = axis["components"].as_array().into_iter().flatten().filter_map(|at| usize::try_from(at.as_u64()?).ok()).collect();
        let value = axis["value"].as_f64();
        let params: Vec<Value> = parts
            .iter()
            .map(|part| json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "component": part, "property": name}))
            .collect();
        let filled = |value: f64| {
            params.iter().cloned().map(move |mut params| {
                if let Some(params) = params.as_object_mut() {
                    params.insert("value".to_owned(), json!(value));
                }
                params
            })
        };
        // Several components change in one step.
        let all = |value: f64| {
            let all: Vec<Value> = filled(value).collect();
            cx.work(move |session, _, _| {
                let done = session.one_step("Set Smart Component Value", |session| {
                    all.iter().try_for_each(|params| session.execute("smartComponent.setValue", params).map(|_| ()))
                });
                done.err().map(|error| glyphcraft_kit::plain(&error))
            });
        };
        let fault = axis["fault"].as_str();
        if axis["toggle"].as_bool() == Some(true) {
            if let Some(on) = check(ui, own(name), value == Some(max)) {
                all(if on { max } else { min });
            }
            return;
        }
        let (low, high) = (min.min(max), min.max(max));
        let one = <[Value; 1]>::try_from(params.clone()).ok();
        // The slider goes by whole numbers where there are enough of them; a typed number stays as it is.
        let whole = |value: f64| if high - low >= 10.0 { value.round() } else { value };
        let slides = plain_row(ui, size::control(), |ui| {
            let (place, response) = ui.allocate_exact_size(egui::vec2(AXIS, size::control()), egui::Sense::hover());
            let look = Look::of(ui);
            let mut named = place;
            if fault.is_some() {
                // The sign stands before the name; why the slider is off is said under the pointer.
                let sign = egui::pos2(place.left() + size::ICON / 2.0, place.center().y);
                let way = Way::of(place);
                icons::paint(ui.painter(), way.pos(sign), "warning", size::ICON, look.warn);
                named = way.rect(place.with_min_x(sign.x + size::ICON / 2.0 + gap::xs()));
            }
            words(ui, named, own(name), look.text);
            response.on_hover_text(fault.map_or_else(|| name.to_owned(), told));
            slider_in_row(ui, own(name), Now::told(value, &axis["range"]), low..=high.max(low + 1.0), low < high && fault.is_none())
        });
        for slide in slides {
            let slide = if let Slide::To(value) = slide { Slide::To(whole(value)) } else { slide };
            let live = |live| cx.ask(Ask::Live(live));
            match (&one, slide) {
                (_, Slide::Set(value)) => all(value),
                (Some(_), Slide::Begin) => live(Live::Begin("Set Smart Component Value".to_owned())),
                (Some(_), Slide::To(value)) => filled(value).for_each(|params| live(Live::Preview("smartComponent.setValue".to_owned(), params))),
                (Some(_), Slide::End) => live(Live::Commit),
                (Some(_), Slide::Cancel) => live(Live::Cancel),
                // With several, the letter changes when the slider is let go.
                (None, Slide::Begin) => self.dragged.set(value.unwrap_or(low)),
                (None, Slide::To(value)) => self.dragged.set(value),
                (None, Slide::End) => all(self.dragged.get()),
                (None, Slide::Cancel) => {}
            }
        }
    }
}

fn alignment(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>, about: &Value) {
    // An aligned component can't be moved sideways by hand.
    let on = about["xFree"].as_bool() == Some(false);
    if let Some(on) = check(ui, "Automatic Alignment", on) {
        let command = if on { "component.enableAutomaticAlignment" } else { "component.disableAutomaticAlignment" };
        cx.run(command, json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "components": chosen.parts}));
    }
}

/// How much of its scale the strokes of the glyph take. Without a scale it changes nothing.
fn strokes(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>, about: &Value) {
    let scaled = ["scaleX", "scaleY"].iter().any(|side| about[*side].as_f64().is_none_or(|percent| percent.abs() != 100.0));
    let now = Now::told(about["scaleStrokes"].as_f64(), &about["ranges"]["scaleStrokes"]);
    if !scaled && about["scaleStrokesStated"].as_bool() != Some(true) {
        return;
    }
    row(ui, "expand", "Scale Strokes", |ui| {
        let field = Num::now("Scale Strokes", now).held(ui.min_rect()).between(0.0, 100.0);
        if let Some(new) = field.decimals(0).unit("%").tip("Scale Strokes").show(ui, NUMBER) {
            let share = new.clamp(0.0, 100.0);
            cx.run(
                "component.setTransform",
                json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "components": chosen.parts, "scaleStrokes": share}),
            );
        }
        // The share the letter is drawn with, where the stated one would make it cross itself.
        if let Some(got) = about["scaleStrokesGot"].as_f64() {
            ui.label(egui::RichText::new(format!("→ {got:.0} %")).color(Look::of(ui).quiet));
        }
    });
}

/// The drawing of the letter the components show, with a menu of its others, each with its picture.
fn form(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>, answer: &Value) {
    let forms: Vec<&str> = answer["forms"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let (Some(font), Some(master)) = (cx.font(), cx.master()) else { return };
    if forms.len() < 2 {
        return;
    }
    let now = answer["now"].as_str();
    let em = f32::from(font.units_per_em);
    let outline = |name: &str| font.outline(name, master).ok().map(std::sync::Arc::new);
    plain_row(ui, size::control(), |ui| {
        let width = ui.available_width().max(size::control());
        menu_pictured_words(ui, "Form", now.map_or_else(|| Label::from(SEVERAL), own), now.and_then(outline), em, width, |ui| {
            for name in &forms {
                if menu_pictured(ui, own(*name), now == Some(name), outline(name), em, width) && now != Some(name) {
                    let params = json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "components": chosen.parts, "form": name});
                    cx.run("component.setForm", params);
                }
            }
        });
    });
}

fn anchor(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>, about: &Value) {
    let now = about["anchor"].as_str().unwrap_or("");
    let mut names: Vec<&str> = vec!["Automatic"];
    names.extend(about["anchors"].as_array().into_iter().flatten().filter_map(Value::as_str));
    if !now.is_empty() && !names.contains(&now) {
        names.push(now);
    }
    if names.len() == 1 {
        return;
    }
    let at = names.iter().position(|name| *name == now).unwrap_or(0);
    let mut shown = all_own(&names);
    if let Some(first) = shown.first_mut() {
        *first = "Automatic".into();
    }
    row(ui, "anchor", "Anchor", |ui| {
        if let Some(picked) = choice(ui, "Anchor", Some(at), &shown) {
            let anchor = if picked == 0 { "" } else { names.get(picked).copied().unwrap_or("") };
            cx.run(
                "component.setAnchor",
                json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "components": chosen.parts, "anchor": anchor}),
            );
        }
    });
}
