//! The color layers of the held letter in the order they are painted, and the palettes.

use craft::ui::runtime::env::Env;
use egui::{Align2, StrokeKind, Ui, vec2};
use glyphcraft_engine::color::layers::ColorLayerKind;
use serde_json::json;

use super::rows::{self, Act, Colored, Picture, Row};
use super::{Layers, batch, wide};
use crate::places::edit::color::{ColorWords, New, Paint, gaps, name_of};
use crate::places::kit::{self, Icon};
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset};

/// Where the popovers of this list belong.
const AT: &str = "layers";

/// The ways to add a color layer; the one that was pressed. A copy of the drawing in a color is what one mostly adds.
fn adds(ui: &mut Ui, words: &ColorWords) -> Option<New> {
    let mut new = wide(ui, Icon::Plus, words.add.as_str()).then_some(New::Palette);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap::XS, gap::XS);
        let more = [
            (New::Full, &words.full_color, &words.add_full),
            (New::Svg, &words.short_svg, &words.add_svg),
            (New::Picture, &words.short_picture, &words.add_picture),
        ];
        for (what, short, name) in more {
            if button(ui, short.as_str(), name.as_str()) {
                new = Some(what);
            }
        }
    });
    new
}

/// A button as wide as its words, `short`, which stand for `name`.
fn button(ui: &mut Ui, short: &str, name: &str) -> bool {
    let look = Look::of(ui);
    let galley = kit::lay(ui.painter(), short, font(size::SMALL), look.text);
    let rect = ui.allocate_space(vec2(galley.size().x + 2.0 * gap::S, size::control())).1;
    let response = kit::press(ui, rect, ui.scope_id().with(("add color", name)), name, true);
    ui.painter().rect_stroke(rect, look.radius_chip, look.control_edge(response.hovered()), StrokeKind::Inside);
    kit::controls::focus_ring(ui, &response, rect, look);
    kit::say(ui, rect.center(), Align2::CENTER_CENTER, short, font(size::SMALL), if response.hovered() { look.ink } else { look.text });
    response.on_hover_text(name).clicked()
}

impl Layers {
    /// The section of color layers; only the buttons while the font has no color.
    pub(super) fn colors(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<ColorWords>();
        let Some(here) = self.color.here(cx, look) else { return };
        let layers = here.layers();
        if layers.is_empty() && here.scheme.palettes.is_empty() {
            if let Some(new) = inset(ui, gap::L, |ui| adds(ui, &words)) {
                self.color.add(&here, new, &words, cx);
            }
            return;
        }
        let count = (!layers.is_empty()).then_some(layers.len());
        cx.section(ui, "layers.colors", words.colors.as_str(), count, false, |ui, cx| {
            self.color.palettes(ui, &here, &words, cx);
            let em = cx.view.em();
            let mut list = Vec::with_capacity(layers.len());
            // Painted first at the bottom, as layers are listed everywhere.
            for (i, (layer, kind)) in layers.iter().enumerate().rev() {
                let paint = Paint::of_layer(kind);
                let color = paint.and_then(|p| here.scheme.shade(p, look.ink));
                let drawn = self.behind.outline(&here.font, &here.name, &layer.id);
                let colored = if paint.is_none() { self.color.alone(&here, layer, look, cx) } else { None };
                list.push(Row {
                    key: layer.id.clone(),
                    name: name_of(&words, i, kind),
                    picture: drawn.map(|drawn| Picture { drawn, em, color }),
                    eye: Some(!self.color.hides(&layer.id)),
                    colored: colored.map(|art| Colored { art, width: layer.width, em }),
                    dot: paint.map(|_| color.unwrap_or(look.paper)),
                    ..Row::default()
                });
            }
            let shown = here.shown(cx).map(|l| l.id.clone());
            let ink = cx.ink;
            let (acts, dots) = rows::with_dots(ui, ink, "colors", words.colors.as_str(), &list, shown.as_deref(), true);
            for act in acts {
                match act {
                    Act::Press(id) => cx.run("layers.select", json!({ "glyphs": [&*here.name], "layer": id })),
                    Act::Eye(id, on) => self.color.hide(id, !on),
                    Act::Dot(id) => self.color.toggle(AT, &id),
                    Act::Move(moved) => {
                        let keys: Vec<String> = list.iter().map(|r| r.key.clone()).collect();
                        let order = rows::moved(&keys, &moved);
                        // One row is dragged at a time.
                        if let Some(key) = moved.keys.first() {
                            batch(cx, words.move_layer.as_str(), here.reorder(&order, key));
                        }
                    }
                    _ => {}
                }
            }
            for (layer, dot) in &dots {
                self.color.layer_popover(ui, dot, AT, layer, &here, cx);
            }
            // The file of the picture one is on.
            let on = shown.as_ref().and_then(|id| layers.iter().find(|(l, _)| l.id == *id));
            if let Some((layer, kind @ (ColorLayerKind::Svg | ColorLayerKind::IColor(_)))) = on {
                let shows = list.iter().any(|row| row.key == layer.id && row.colored.is_some());
                self.color.file(ui, &here, layer, kind, shows, cx);
            }
            for gap in gaps(&here.font, &here.glyph) {
                let row = kit::row(ui, Some(Icon::Warning), &gap.weight, &format!("+{}", gap.missing), false);
                if row.on_hover_text(words.add_missing.as_str()).clicked() {
                    batch(cx, words.add_missing.as_str(), gap.steps);
                }
            }
            if let Some(new) = adds(ui, &words) {
                self.color.add(&here, new, &words, cx);
            }
            if let Some(on) = shown.filter(|id| layers.iter().any(|(l, _)| l.id == *id))
                && wide(ui, Icon::Close, words.remove.as_str())
            {
                let kin: Vec<&str> = here.kin(&on).into_iter().map(|l| l.id.as_str()).collect();
                cx.run("layers.delete", json!({ "glyphs": [&*here.name], "layers": kin }));
            }
        });
    }
}
