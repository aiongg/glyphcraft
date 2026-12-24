//! A mark place: its name with the usual ones at hand, and where it stands, as numbers or as formulas that follow the
//! letter.

use craft::ui::contract::{Entry, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Layout, Rect, Ui, pos2, vec2};
use glyphcraft_engine::components::default_anchors::default_anchor_names;
use glyphcraft_model::Layer;
use serde_json::json;

use super::{Held, Here, NAME, airy, batch, step};
use crate::app::GlyphCraftApp;
use crate::panels::anchor_context;
use crate::places::PlaceCx;
use crate::places::edit::drawing::pane::{back_to_paper, value};
use crate::places::kit::{self, Icon, number, say};
use crate::places::tokens::{Look, font, gap, size};
use crate::shell::dock::PanelWords;

/// Names many letters use, after those the letter should have by its kind.
const USUAL: [&str; 6] = ["top", "bottom", "center", "ogonek", "entry", "exit"];

fn has(layer: &Layer, name: &str) -> bool {
    layer.anchors.iter().any(|anchor| anchor.name == name)
}

impl Held {
    /// The mark place `name`, which is held alone.
    pub(super) fn mark(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, name: &str) {
        self.name(ui, cx, here, name);
        let formulas = here.info.anchor.as_ref().filter(|b| b.anchor == name);
        let place = here.info.selection.as_ref();
        let axes = [
            ("X", "x", place.and_then(|s| s.x), formulas.map(|b| b.x.as_str())),
            ("Y", "y", place.and_then(|s| s.y), formulas.map(|b| b.y.as_str())),
        ];
        for (title, key, now, formula) in axes {
            ui.add_space(gap::XS);
            let row = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            say(ui, row.left_center(), Align2::LEFT_CENTER, title, font(size::SMALL), Look::of(ui).quiet);
            let room = Rect::from_min_max(pos2(row.left() + NAME, row.top()), row.max);
            let formula = formula.filter(|f| !f.is_empty());
            let text = formula.map_or_else(|| now.map(number).unwrap_or_default(), str::to_string);
            let typed = kit::typed_number(ui, room, cx.slot.with(("held", "mark", key)), title, &text, "", false);
            back_to_paper(ui, cx, &typed);
            let Some(entered) = typed.entered else { continue };
            let entered = entered.trim();
            let Some(targets) = place.map(|s| &s.place) else { continue };
            match value(entered) {
                Some(to) => {
                    let to = step("selection.setPosition", targets.with(json!({ key: to })));
                    let mut steps = Vec::new();
                    if formula.is_some() {
                        steps.push(step("anchor.setExpressions", here.own(&json!({ "anchor": name, key: "" }))));
                    }
                    steps.push(to);
                    cx.edit(batch(&here.draw.anchor.as_str().replace("{name}", name), steps));
                }
                // Formulas are the drawing's, not the sketch's.
                None if formulas.is_some() => cx.run("anchor.setExpressions", here.own(&json!({ "anchor": name, key: entered }))),
                None => cx.say(here.draw.no_number.as_str()),
            }
        }
    }

    /// The name, a field with the usual names behind a button. It changes in every weight.
    fn name(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, now: &str) {
        let words = here.words;
        let row = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
        let field = Rect::from_min_max(row.min, pos2(row.right() - size::icon_button(), row.bottom()));
        let typed = kit::typed(ui, field, cx.slot.with(("held", "mark name")), words.name.as_str(), now, "", false);
        back_to_paper(ui, cx, &typed);
        let button = Rect::from_min_max(pos2(field.right(), row.top()), row.max);
        let picked = kit::part(ui, button, "usual names", Layout::left_to_right(Align::Center), |ui| {
            let response = kit::icon_button(ui, Icon::Down, words.usual_names.as_str(), "", None, true);
            let data = cx.old_window().session.glyph_data().ok();
            let mut names = data.map(|data| default_anchor_names(here.font, &data, &here.glyph.name)).unwrap_or_default();
            for name in USUAL {
                if !names.iter().any(|n| n == name) {
                    names.push(name.to_string());
                }
            }
            names.retain(|name| here.layer.parts(here.side).anchor(name).is_none());
            let choices: Vec<Entry<String>> = names.into_iter().map(|name| Entry::new(name.clone(), name)).collect();
            kit::picked(Menu::new(words.usual_names.as_str().to_string()).opened_by(&response, Trigger::Click).pick(ui, &choices).picked, ui)
        });
        let Some(name) = typed.entered.map(|text| text.trim().to_string()).or(picked).filter(|name| !name.is_empty() && name != now) else {
            return;
        };
        let layers = here.drawings(|layer| has(layer, now) && !has(layer, &name));
        cx.edit(here.each(words.rename.as_str(), &layers, "anchor.rename", &json!({ "anchor": now, "name": name })));
        self.renamed = Some((now.to_string(), name));
    }
}

/// The context in which a mark place counts, for one whose name begins with `*`.
pub fn context(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let model = &cx.old_window().models.palette.anchor_context;
    if model.anchor.is_none() || model.targets.is_none() {
        return;
    }
    let title = Env::of(ui).words::<PanelWords>().anchor_context.clone();
    cx.section(ui, "context", title.as_str(), None, false, |ui, cx| {
        airy(ui);
        let GlyphCraftApp { models, sent, .. } = cx.old_window();
        anchor_context::body(ui, anchor_context::Props { model: &models.palette.anchor_context, sent });
    });
}
