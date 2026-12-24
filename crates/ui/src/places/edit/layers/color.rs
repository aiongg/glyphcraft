//! The color layers of the held letter in the order they are painted, and the palettes.

use craft::ui::runtime::env::Env;
use egui::Ui;
use serde_json::json;

use super::rows::{self, Act, Picture, Row};
use super::{Layers, batch, wide};
use crate::places::edit::color::{ColorWords, Paint, gaps, name_of};
use crate::places::kit::{self, Icon};
use crate::places::tokens::{Look, gap};
use crate::places::{PlaceCx, inset};

/// Where the popovers of this list belong.
const AT: &str = "layers";

impl Layers {
    /// The section of color layers; only the buttons while the font has no color.
    pub(super) fn colors(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<ColorWords>();
        let Some(here) = self.color.here(cx, look) else { return };
        let layers = here.layers();
        // A copy of the drawing, in a color or with fills of its shapes.
        let add = |ui: &mut Ui| {
            let layer = wide(ui, Icon::Plus, words.add.as_str());
            let full = wide(ui, Icon::Plus, words.add_full.as_str());
            (layer || full).then_some(full)
        };
        if layers.is_empty() && here.scheme.palettes.is_empty() {
            if let Some(full) = inset(ui, gap::L, add) {
                self.color.add(&here, full, words.add.as_str(), cx);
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
                list.push(Row {
                    key: layer.id.clone(),
                    name: name_of(&words, i, kind),
                    picture: drawn.map(|drawn| Picture { drawn, em, color }),
                    eye: Some(!self.color.hides(&layer.id)),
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
            for gap in gaps(&here.font, &here.glyph) {
                let row = kit::row(ui, Some(Icon::Warning), &gap.weight, &format!("+{}", gap.missing), false);
                if row.on_hover_text(words.add_missing.as_str()).clicked() {
                    batch(cx, words.add_missing.as_str(), gap.steps);
                }
            }
            if let Some(full) = add(ui) {
                self.color.add(&here, full, words.add.as_str(), cx);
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
