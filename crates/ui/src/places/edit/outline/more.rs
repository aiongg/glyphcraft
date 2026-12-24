//! What a selected thing has beyond the sections of `edit::held`, with the controls of the panels of the window with
//! panels, and the kept selections.
//!
//! | Section | While |
//! |---|---|
//! | Attributes | a path of a layer with colors of its own is selected; its fill, stroke and stops are `edit::color`'s |
//! | Selections | always |

use craft::ui::runtime::env::Env;
use egui::{Ui, vec2};

use crate::app::GlyphCraftApp;
use crate::panels::{attributes, selections};
use crate::places::PlaceCx;
use crate::places::tokens::gap;
use crate::shell::dock::{PanelId, PanelWords};

pub fn show(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let words = Env::of(ui).words::<PanelWords>();
    let colored = cx.old_window().models.color.attributes.targets.is_some();
    if colored {
        cx.section(ui, "attributes", words.attributes.as_str(), None, false, |ui, cx| {
            airy(ui);
            let GlyphCraftApp { models, sent, .. } = cx.old_window();
            attributes::rest(ui, attributes::Props { model: &models.color.attributes, sent });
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
