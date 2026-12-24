//! The color layers of the held letter in the order they are painted, and the palettes.

use craft::ui::contract::{Entry, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::env::Env;
use egui::{Align, Rect, Ui, pos2, vec2};
use glyphcraft_engine::color::layers::ColorLayerKind;
use serde_json::json;

use super::rows::{self, Act, Colored, Picture, Row};
use super::special::{self, Reach};
use super::{Layers, PaneWords, batch, wide};
use crate::places::PlaceCx;
use crate::places::edit::color::{ColorWords, New, Paint, gaps, name_of};
use crate::places::kit::{self, Icon};
use crate::places::tokens::{Look, gap, size};

/// Where the popovers of this list belong.
const AT: &str = "layers";

impl Layers {
    /// The `+` at the head of the panel, whose top is that of `room`, with the drawings and color layers one can add. It
    /// takes no height from the panel, and it is there before a font has any color.
    pub(super) fn new_layer(&mut self, ui: &mut Ui, room: Rect, cx: &mut PlaceCx<'_>, reaches: &[Reach], pane: &PaneWords) {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<ColorWords>();
        let drawings = special::adds(cx, reaches, pane);
        let here = self.color.here(cx, look);
        if drawings.is_empty() && here.is_none() {
            return;
        }
        // On the line of the first section's title.
        let middle = pos2(room.right() - gap::L - size::icon_button() / 2.0, room.top() + gap::M + 2.0 + size::line(20.0) / 2.0);
        let rect = Rect::from_center_size(middle, vec2(size::icon_button(), size::control()));
        let button = kit::press(ui, rect, ui.scope_id().with("new layer"), words.new_layer.as_str(), true);
        if button.hovered() {
            ui.painter().rect_filled(rect, look.radius, look.hover);
        }
        kit::controls::focus_ring(ui, &button, rect, look);
        kit::icon::paint(ui.painter(), rect, Icon::Plus, size::icon(), look.icon);
        let button = button.on_hover_text(words.new_layer.as_str());
        let kinds = [(New::Palette, &words.add), (New::Full, &words.add_full), (New::Svg, &words.add_svg), (New::Picture, &words.add_picture)];
        let mut choices: Vec<Entry<usize>> = drawings.iter().enumerate().map(|(i, (_, name))| Entry::new(i, name.clone())).collect();
        if here.is_some() {
            if !choices.is_empty() {
                choices.push(Entry::separator());
            }
            choices.extend(kinds.iter().enumerate().map(|(i, (_, name))| Entry::new(drawings.len() + i, name.as_str().to_string())));
        }
        let picked = kit::picked(Menu::new(words.new_layer.as_str().to_string()).opened_by(&button, Trigger::Click).pick(ui, &choices).picked, ui);
        let Some(picked) = picked else { return };
        if let Some((add, _)) = drawings.get(picked) {
            self.add_drawing(ui, cx, add);
        } else if let (Some(here), Some((new, _))) = (&here, picked.checked_sub(drawings.len()).and_then(|i| kinds.get(i))) {
            self.color.add(here, *new, &words, cx);
        }
    }

    /// The section of color layers, while the letter has some, the font has palettes or somebody looked for it.
    pub(super) fn colors(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<ColorWords>();
        let Some(here) = self.color.here(cx, look) else { return };
        let layers = here.layers();
        if layers.is_empty() && here.scheme.palettes.is_empty() && !self.color.listed() {
            return;
        }
        if self.color.comes() {
            ui.scroll_to_cursor(Some(Align::Min));
        }
        let count = (!layers.is_empty()).then_some(layers.len());
        cx.section(ui, "layers.colors", words.colors.as_str(), count, false, |ui, cx| {
            self.color.palettes(ui, &here, &words, cx);
            if layers.is_empty() && wide(ui, Icon::Plus, words.color_letter.as_str()) {
                self.color.add(&here, New::Palette, &words, cx);
            }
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
                    dot_name: words.change_color.as_str().to_string(),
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
            if let Some(on) = shown.filter(|id| layers.iter().any(|(l, _)| l.id == *id))
                && wide(ui, Icon::Close, words.remove.as_str())
            {
                let kin: Vec<&str> = here.kin(&on).into_iter().map(|l| l.id.as_str()).collect();
                cx.run("layers.delete", json!({ "glyphs": [&*here.name], "layers": kin }));
            }
        });
    }
}
