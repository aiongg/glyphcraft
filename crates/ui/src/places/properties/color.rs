//! What the selected shapes have in color, after the sections of any form: the place of the picture on a color layer, the
//! fill and the stroke of shapes of a full-color layer, and from a black shape the way to one.

use craft::ui::runtime::env::Env;
use egui::{Ui, vec2};

use crate::app::GlyphCraftApp;
use crate::panels::attributes;
use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::tokens::gap;
use crate::shell::dock::PanelWords;

pub fn show(ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let colors = &mut canvas.layers.color;
    colors.place(ui, cx);
    colors.fill(ui, cx);
    // A font without colors gets its first one in Layers.
    if colors.any(ui, cx) {
        colors.black_fill(ui, cx);
    }
    // The shape of a gradient, shadows and the pattern.
    if cx.old_window().models.color.attributes.targets.is_none() {
        return;
    }
    let words = Env::of(ui).words::<PanelWords>();
    cx.section(ui, "attributes", words.attributes.as_str(), None, false, |ui, cx| {
        ui.spacing_mut().item_spacing = vec2(gap::S, gap::S);
        let GlyphCraftApp { models, sent, .. } = cx.old_window();
        attributes::rest(ui, attributes::Props { model: &models.color.attributes, sent });
    });
}
