//! The ways to color from where one looks for it: the right click on a shape and Properties give the shape a color, Search
//! leads to the list of color layers.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Ui, vec2};
use glyphcraft_engine::color::layers::ColorLayerKind;
use glyphcraft_tools::Selection;
use serde_json::json;

use super::fill::has_path;
use super::{ColorWords, Colors, New, WAIT, is_drawn, popover};
use crate::canvas::color::knobs::selected_paths;
use crate::canvas::tools::apply;
use crate::places::PlaceCx;
use crate::places::edit::frame::panels;
use crate::places::kit;
use crate::places::tokens::{Look, gap};
use crate::shell::compatibility::carried_selection;
use crate::shell::masters;

/// Where one is led.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lead {
    /// To the color of the selected shapes.
    Shape,
    /// To the list of color layers.
    List,
}

impl Lead {
    /// As `places.go` names it.
    pub fn of(name: &str) -> Option<Lead> {
        match name {
            "shape" => Some(Lead::Shape),
            "layers" => Some(Lead::List),
            _ => None,
        }
    }
}

/// The selection of one drawing on its way to a color layer, whose shapes are the same.
pub(super) struct Carry {
    /// The layer it goes to; `None` until a new one has come.
    pub to: Option<String>,
    selection: Selection,
    /// The passes left to wait.
    wait: u8,
}

/// Opens a panel of Edit, in front of those it shares tabs with.
fn show_panel(id: &str, cx: &mut PlaceCx<'_>) {
    cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": id, "show": true })));
}

impl Colors {
    /// Leads there in the next pass.
    pub fn lead_to(&mut self, lead: Lead) {
        self.lead = Some(lead);
    }

    /// Whether the list of color layers is to show, also without any.
    pub fn listed(&self) -> bool {
        self.listed
    }

    /// Whether the list is to come into view in this pass.
    pub fn comes(&mut self) -> bool {
        std::mem::take(&mut self.comes)
    }

    pub(super) fn follow_lead(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        match self.lead.take() {
            Some(Lead::Shape) => self.color_shape(ui, cx),
            Some(Lead::List) => {
                (self.listed, self.comes) = (true, true);
                show_panel(panels::LAYERS.id(), cx);
            }
            None => {}
        }
    }

    /// Opens the color of the selected shapes. On the black drawing it goes to the letter's full-color layer, else to its
    /// uppermost color layer; a letter without color gets a full-color layer, on which every shape has its own.
    fn color_shape(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let Some(here) = self.here(cx, Look::of(ui)) else { return };
        let Some(shown) = here.shown(cx).map(|l| l.id.clone()) else { return };
        show_panel(panels::PROPERTIES.id(), cx);
        let selection = cx.old_window().tools.selection.clone();
        let layers = here.layers();
        let on = layers.iter().find(|(l, _)| l.id == shown);
        let full = || layers.iter().rev().find(|(_, kind)| matches!(kind, ColorLayerKind::FullColor));
        let drawn = || layers.iter().rev().find(|(_, kind)| is_drawn(kind));
        let Some((layer, kind)) = on.or_else(full).or_else(drawn) else {
            let words = Env::of(ui).words::<ColorWords>();
            self.add(&here, New::Full, &words, cx);
            self.carry = Some(Carry { to: None, selection, wait: WAIT });
            self.open = Some(("shape", "fill".to_string()));
            return;
        };
        if layer.id != shown {
            cx.run("layers.select", json!({ "glyphs": [&*here.name], "layer": layer.id }));
            self.carry = Some(Carry { to: Some(layer.id.clone()), selection, wait: WAIT });
        }
        self.open = Some(if matches!(kind, ColorLayerKind::FullColor) { ("shape", "fill".to_string()) } else { ("pane", layer.id.clone()) });
    }

    /// Selects the shapes on the color layer once the canvas shows it.
    pub(super) fn take_carried(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(carry) = self.carry.take() else { return };
        let font = std::sync::Arc::clone(&cx.view.doc.font);
        let shown = font.glyph(&cx.focus.glyph).and_then(|glyph| masters::shown_layer(&font, &cx.old_window().view.layers, glyph));
        if let Some(layer) = shown.filter(|l| carry.to.as_ref() == Some(&l.id)) {
            let app = cx.old_window();
            // The tools empty the selection when they come to another layer.
            apply::sync(app);
            app.tools.selection = carried_selection(&carry.selection, layer);
            app.tools.refresh();
        } else if carry.wait > 0 {
            self.carry = Some(Carry { wait: carry.wait - 1, ..carry });
        }
    }

    /// The section Fill of shapes selected on the black drawing: the text's color, and the way to another one.
    pub fn black_fill(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let Some(here) = self.here(cx, look) else { return };
        if cx.old_window().view.edit_background {
            return;
        }
        let Some(layer) = here.shown(cx).filter(|l| l.is_master_layer()) else { return };
        if !selected_paths(&cx.old_window().tools.selection).iter().any(|i| has_path(layer, *i)) {
            return;
        }
        let words = Env::of(ui).words::<ColorWords>();
        cx.section(ui, "edit.fill", words.fill.as_str(), None, false, |ui, _| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap::S, 0.0);
                let swatch = popover::swatch(ui, words.fill_color.as_str(), Some(look.ink)).clicked();
                if kit::button(ui, words.color_shape.as_str(), false, true).clicked() || swatch {
                    self.lead_to(Lead::Shape);
                    ui.ctx().request_repaint();
                }
            });
        });
    }

    /// Whether the letter or the font has any color.
    pub fn any(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) -> bool {
        self.here(cx, Look::of(ui)).is_some_and(|here| !here.layers().is_empty() || !here.scheme.palettes.is_empty())
    }
}
