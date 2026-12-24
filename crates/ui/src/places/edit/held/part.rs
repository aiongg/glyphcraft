//! A part: how large, how slanted and how turned it is, whether its mark places put it where it stands, and the
//! properties of a part that has some.

use craft::ui::runtime::commands::CommandRef;
use egui::Ui;
use glyphcraft_model::{Layer, Shape};
use serde_json::{Value, json};

use super::point::{cell_or_read, fixed};
use super::{Held, Here, airy, batch, cells, choice, number_row, sign, signs, slider_row, step};
use crate::app::models::component_state::{ComponentState, component_state};
use crate::app::models::components::{ComponentBox, SmartModel, SmartRow, component_box};
use crate::app::{GlyphCraftApp, Msg};
use crate::panels::info_box_component_state;
use crate::panels::smart_component::value_command;
use crate::places::PlaceCx;
use crate::places::draw::pane::wide;
use crate::places::kit::{self, Icon};
use crate::places::tokens::{Look, font, gap, size};

/// A property whose range is at least this wide moves in whole numbers.
const WHOLE: f64 = 20.0;

/// X and Y of the held parts.
pub fn place(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, part: &ComponentBox) {
    let ([left, right], _) = cells(ui);
    for (rect, name, key, now, free) in [(left, "X", "x", part.x, part.x_free), (right, "Y", "y", part.y, part.y_free)] {
        if let Some(to) = cell_or_read(ui, cx, rect, name, now, free, here) {
            cx.run("component.setTransform", here.own(&json!({ "components": part.components, key: to })));
        }
    }
}

/// Whether every one of `list` is a part in `layer`.
fn parts(layer: &Layer, list: &[usize]) -> bool {
    list.iter().all(|i| matches!(layer.shapes.get(*i), Some(Shape::Component(_))))
}

impl Held {
    pub(super) fn part(&self, ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>) {
        let Some(part) = &here.info.component else { return };
        let words = here.words;
        let title = here.draw.part.as_str().replace("{name}", &part.base.as_ref().map(|base| cx.view.doc.show(base)).unwrap_or_default());
        cx.section(ui, "part", title.trim(), None, false, |ui, cx| {
            states(ui, cx, here, part);
            let set = |cx: &mut PlaceCx<'_>, key: &str, to: f64| {
                cx.run("component.setTransform", here.own(&json!({ "components": part.components, key: to })));
            };
            let numbers = [
                (&words.scale_across, "scaleX", part.scale_x, ""),
                (&words.scale_down, "scaleY", part.scale_y, ""),
                (&words.slant, "slant", part.slant, "°"),
                (&words.angle, "rotation", part.rotation, "°"),
            ];
            for (name, key, now, unit) in numbers {
                if !part.editable {
                    fixed(ui, name.as_str(), now, unit);
                } else if let Some(to) = number_row(ui, cx, name.as_str(), now, unit, here) {
                    set(cx, key, to);
                }
            }
            if part.anchors.len() > 1 {
                hangs(ui, cx, here, part);
            }
            smart(ui, cx, here);
            if !part.state.nested.is_empty() && wide(ui, words.flatten.as_str()) {
                each(cx, here, part, words.flatten.as_str(), "component.flatten", |state| state.nested);
            }
        });
        let from = part.state.source.as_ref().filter(|s| s.layers.len() > 1 || !s.pinned.is_empty() || !s.axes.is_empty());
        if from.is_some() {
            cx.folded_section(ui, "drawnFrom", words.drawn_from.as_str(), |ui, cx| {
                airy(ui);
                let GlyphCraftApp { sent, .. } = cx.old_window();
                info_box_component_state::source(ui, part, sent);
            });
        }
    }
}

/// Runs `id` in every weight on those of the held parts that `which` finds in the state they have there.
fn each(cx: &mut PlaceCx<'_>, here: &Here<'_>, part: &ComponentBox, label: &str, id: &str, which: impl Fn(ComponentState) -> Vec<usize>) {
    let layers = here.drawings(|layer| parts(layer, &part.components));
    let steps: Vec<Value> = layers
        .iter()
        .map(|layer| (layer, which(component_state(here.font, layer, &part.components))))
        .filter(|(_, list)| !list.is_empty())
        .map(|(layer, list)| step(id, here.on(&layer.id, &json!({ "components": list }))))
        .collect();
    if !steps.is_empty() {
        cx.edit(batch(label, steps));
    }
}

/// Following the mark places, the lock, and back to the size and the angle it was drawn with.
fn states(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, part: &ComponentBox) {
    let (words, state) = (here.words, &part.state);
    signs(ui, |ui| {
        let follows = state.count > 0 && state.aligned.len() == state.count;
        let can = !(state.aligned.is_empty() && state.alignable.is_empty());
        if sign(ui, Icon::Chain, words.follows.as_str(), Some(follows), can) {
            // Of parts that differ the others follow too.
            if state.alignable.is_empty() {
                each(cx, here, part, words.follows.as_str(), "component.disableAutomaticAlignment", |state| state.aligned);
            } else {
                each(cx, here, part, words.follows.as_str(), "component.enableAutomaticAlignment", |state| state.alignable);
            }
        }
        let locked = state.count > 0 && state.locked.len() == state.count;
        let can = !(state.locked.is_empty() && state.lockable.is_empty());
        if sign(ui, Icon::Lock, words.lock.as_str(), Some(locked), can) {
            if state.lockable.is_empty() {
                each(cx, here, part, words.lock.as_str(), "component.unlock", |state| state.locked);
            } else {
                each(cx, here, part, words.lock.as_str(), "component.lock", |state| state.lockable);
            }
        }
        let changed = [(part.scale_x, 100.0), (part.scale_y, 100.0), (part.slant, 0.0), (part.rotation, 0.0)];
        let changed = changed.iter().any(|(now, plain)| now.is_none_or(|now| (now - plain).abs() > 1e-6));
        if sign(ui, Icon::Reset, words.reset.as_str(), None, part.editable && changed) {
            let plain = json!({ "components": part.components, "scaleX": 100, "scaleY": 100, "slant": 0, "rotation": 0 });
            cx.run("component.setTransform", here.own(&plain));
        }
    });
    ui.add_space(gap::XS);
}

/// The mark place of the letter before it that the part hangs on.
fn hangs(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, part: &ComponentBox) {
    let words = here.words;
    let choices = part.anchors.iter().map(|name| (name.clone(), name.clone())).collect();
    let Some(anchor) = choice(ui, words.hangs_on.as_str(), part.anchor.as_ref(), choices) else { return };
    let data = cx.old_window().session.glyph_data().ok();
    let has = |layer: &Layer| {
        parts(layer, &part.components)
            && component_box(here.font, data.as_deref(), &here.glyph.name, layer, here.selection).is_some_and(|b| b.anchors.contains(&anchor))
    };
    let layers = here.drawings(has);
    cx.edit(here.each(words.hangs_on.as_str(), &layers, "component.setAnchor", &json!({ "components": part.components, "anchor": anchor })));
}

/// The properties of a part that has some, each with a slider.
fn smart(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>) {
    let model = SmartModel::clone(&cx.old_window().models.palette.smart);
    if model.components.is_empty() {
        return;
    }
    for row in &model.rows {
        ui.push_id(("smart", &row.name), |ui| property(ui, cx, here, &model, row));
    }
}

fn property(ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, model: &SmartModel, row: &SmartRow) {
    let label = here.words.smart_value.as_str().replace("{name}", &row.name);
    let command =
        |to: f64| -> Option<CommandRef> { if let Msg::Run(command) = value_command(model, row, to, &label) { Some(command) } else { None } };
    if row.toggle {
        let on = row.value.is_some_and(|value| value >= 0.5);
        if kit::switch(ui, &row.name, on)
            && let Some(command) = command(if on { 0.0 } else { 1.0 })
        {
            cx.edit(command);
        }
        return;
    }
    let line = ui.allocate_space(egui::vec2(ui.available_width(), size::line(18.0))).1;
    kit::lay_line(ui, line.left_center(), &row.name, font(size::SMALL), Look::of(ui).quiet, line.width());
    let (low, high) = if row.min <= row.max { (row.min, row.max) } else { (row.max, row.min) };
    let whole = if high - low >= WHOLE { 1.0 } else { 0.0 };
    let slid = slider_row(ui, cx, &row.name, row.value, (low, high), whole, here);
    if let Some(command) = slid.to.and_then(command) {
        if slid.done && !cx.changing() {
            cx.edit(command);
            return;
        }
        if !cx.changing() {
            cx.begin(&label);
        }
        cx.preview(command);
    }
    if slid.done {
        cx.commit();
    }
}
