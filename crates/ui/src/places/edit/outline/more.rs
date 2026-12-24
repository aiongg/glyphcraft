//! What a selected thing has beyond Draw's pane, with the controls of the panels of the window with panels: a section for
//! each, only while such a thing is selected, and the kept selections.
//!
//! | Section | While |
//! |---|---|
//! | Join and ends | a path with a stroke is selected |
//! | Attributes | a path of a layer with colors of its own is selected; its fill, stroke and stops are `edit::color`'s |
//! | Smart Component | a smart component is selected |
//! | Anchor Context | an anchor with a context is selected |
//! | Selections | always |

use craft::ui::runtime::env::Env;
use egui::{Ui, vec2};

use crate::app::GlyphCraftApp;
use crate::panels::{anchor_context, attributes, selections, smart_component, stroke};
use crate::places::PlaceCx;
use crate::places::edit::EditWords;
use crate::places::tokens::gap;
use crate::shell::dock::{PanelId, PanelWords};

pub fn show(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<PanelWords>();
    let models = &cx.old_window().models;
    let palette = &models.palette;
    let stroked = palette.stroke.stroked && palette.stroke.targets.is_some();
    let colored = models.color.attributes.targets.is_some();
    let smart = !palette.smart.components.is_empty();
    let context = palette.anchor_context.anchor.is_some() && palette.anchor_context.targets.is_some();
    if stroked {
        // The width stands in Draw's own section, and beside the color on a layer with colors.
        let head = Env::of(ui).words::<EditWords>();
        cx.folded_section(ui, "join", head.join.as_str(), |ui, cx| {
            airy(ui);
            let GlyphCraftApp { models, sent, .. } = cx.old_window();
            stroke::body(ui, stroke::Props { model: &models.palette.stroke, sent });
        });
    }
    if colored {
        cx.section(ui, "attributes", words.attributes.as_str(), None, false, |ui, cx| {
            airy(ui);
            let GlyphCraftApp { models, sent, .. } = cx.old_window();
            attributes::rest(ui, attributes::Props { model: &models.color.attributes, sent });
        });
    }
    if smart {
        cx.section(ui, "smart", words.smart_component.as_str(), None, false, |ui, cx| {
            airy(ui);
            let GlyphCraftApp { models, sent, .. } = cx.old_window();
            smart_component::body(ui, smart_component::Props { model: &models.palette.smart, sent });
        });
    }
    if context {
        cx.section(ui, "context", words.anchor_context.as_str(), None, false, |ui, cx| {
            airy(ui);
            let GlyphCraftApp { models, sent, .. } = cx.old_window();
            anchor_context::body(ui, anchor_context::Props { model: &models.palette.anchor_context, sent });
        });
    }
    cx.folded_section(ui, "selections", words.selections.as_str(), |ui, cx| {
        airy(ui);
        cx.fills(PanelId::Selections);
        let GlyphCraftApp { models, sent, .. } = cx.old_window();
        selections::body(ui, selections::Props { model: &models.selections, sent });
    });
}

/// craft's controls stand apart, which a pane of a place leaves to its rows.
fn airy(ui: &mut Ui) {
    ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
}
