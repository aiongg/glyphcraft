//! A smart component (card P12, [`Thing::Smart`](super::Thing::Smart)): its properties, each with a slider, and its place.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align2, Ui, vec2};
use serde_json::json;

use super::Of;
use super::p11_component::{ComponentWords, Menu, Parts};
use crate::app::Msg;
use crate::app::models::components::{SmartModel, SmartRow};
use crate::panels::smart_component::value_command;
use crate::places::PlaceCx;
use crate::places::kit::panel::{HeadIcon, Number, Section, Slider, follow, switch};
use crate::places::kit::{Icon, Way, say};
use crate::places::tokens::{Look, font, part};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

craft::ui::words! {
    /// The words of a smart component.
    pub struct SmartWords {
        properties: "glyphcraftSmartForm.properties" = "Smart properties";
        edit: "glyphcraftSmartForm.edit" = "Edit Smart Properties…";
        add: "glyphcraftSmartForm.add" = "Add Smart Property";
        /// The step in the history.
        change: template "glyphcraftSmartForm.change" = "Change {name}";
    }
}

/// A property whose range is at least this wide moves in whole numbers, a narrower one in this many steps.
const WHOLE: f64 = 20.0;
const STEPS: f64 = 100.0;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    pub(super) menu: Menu,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Some(parts) = Parts::of(of, cx) else { return };
        self.menu = Menu::of(&parts, cx);
        let (shared, words) = (Env::of(ui).words::<ComponentWords>(), Env::of(ui).words::<SmartWords>());
        parts.head(ui, cx, &shared, Some(Icon::Part));
        let model = SmartModel::clone(&cx.old_window().models.palette.smart);
        let edit = HeadIcon::new("edit", Icon::Gear, words.edit.as_str()).off(parts.part.base.is_none());
        let pressed = Section::new("smart.properties", words.properties.as_str()).icon(edit).show(ui, cx, |ui, cx| {
            for property in &model.rows {
                ui.push_id(("property", &property.name), |ui| value(ui, cx, &model, property));
            }
        });
        if let (Some("edit"), Some(base)) = (pressed, &parts.part.base) {
            cx.run("smartGlyph.showSettings", json!({ "glyph": base }));
        }
        parts.position(ui, cx, &shared, |ui, cx| {
            parts.place(ui, cx, &shared);
            parts.aligned(ui, cx, &shared);
        });
        Section::bare(ui, "component.apart", |ui| parts.decompose(ui, cx, &shared));
    }
}

fn value(ui: &mut Ui, cx: &mut PlaceCx<'_>, model: &SmartModel, property: &SmartRow) {
    let label = craft::i18n::fmt_plain(SmartWords::english().change.as_str(), &[("name", property.name.as_str())]);
    let command = |to: f64| match value_command(model, property, to, label.as_str()) {
        Msg::Run(command) => command,
        _ => CommandRef::with_params("command.batch", json!({ "label": label.as_str(), "steps": [] })),
    };
    if property.toggle {
        if let Some(on) = switch(ui, &property.name, property.value.map(|value| value >= 0.5), false) {
            cx.edit(command(if on { 1.0 } else { 0.0 }));
        }
        return;
    }
    let line = ui.allocate_space(vec2(ui.available_width(), part::over_list())).1;
    let way = Way::of(line);
    say(ui, way.pos(line.left_center()), way.anchor(Align2::LEFT_CENTER), &property.name, font(part::TEXT), Look::of(ui).quiet);
    let (low, high) = (property.min.min(property.max), property.min.max(property.max));
    let number = Number::new(&property.name, property.value).range(low..=high);
    let number = if high - low >= WHOLE { number } else { number.step((high - low).max(0.0) / STEPS).decimals(3) };
    if let Some(turn) = Slider::new(number).show(ui) {
        follow(cx, label.as_str(), turn, command);
    }
}
