//! The color layers of the held letter in the order they are painted.

use std::sync::Arc;

use egui::{Color32, Ui, vec2};
use glyphcraft_model::{Font, Glyph};
use serde_json::{Value, json};

use super::rows::{self, Act, Picture, Row};
use super::{Layers, PaneWords, note, wide};
use crate::places::tokens::gap;
use crate::places::{PlaceCx, inset, kit};

/// Most color layers listed and palette colors offered.
const LAYERS: usize = 64;
const COLORS: usize = 64;

/// A color layer: its id, and its palette entry where it paints in one (`None` within for the text color).
#[derive(Clone)]
struct One {
    layer: String,
    palette: Option<Option<usize>>,
    label: String,
}

/// What was read of the letter and of the palettes.
#[derive(Default)]
pub struct Color {
    layers: Option<(Arc<Glyph>, String, Vec<One>)>,
    palette: Option<(Arc<Font>, String, Vec<Color32>)>,
    /// The layer whose color one is choosing.
    choosing: Option<String>,
}

/// `#RRGGBB` or `#RRGGBBAA`.
fn hex(text: &str) -> Option<Color32> {
    let digits = text.strip_prefix('#')?;
    let at = |i: usize| digits.get(i..i + 2).and_then(|s| u8::from_str_radix(s, 16).ok());
    Some(Color32::from_rgba_unmultiplied(at(0)?, at(2)?, at(4)?, at(6).unwrap_or(255)))
}

impl Layers {
    fn read_colors(&mut self, cx: &mut PlaceCx<'_>, glyph: &Arc<Glyph>, master: &str) -> (Vec<One>, Vec<Color32>) {
        let font = Arc::clone(&cx.view.doc.font);
        let held = Arc::clone(&cx.focus.glyph);
        if !self.color.layers.as_ref().is_some_and(|(g, m, _)| Arc::ptr_eq(g, glyph) && m == master) {
            let reply = cx.query("layer.listColorLayers", &json!({ "glyphs": [&*held], "master": master })).unwrap_or_default();
            let read = |l: &Value| {
                let layer = l.get("layer")?.as_str()?.to_string();
                let kind = l.get("kind").and_then(Value::as_str).unwrap_or_default();
                let index = l.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok());
                let label = l.get("label").and_then(Value::as_str).unwrap_or_default().to_string();
                Some(One { layer, palette: (kind == "palette").then_some(index), label })
            };
            let list = reply.pointer("/glyphs/0/layers").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            let layers = list.iter().take(LAYERS).filter_map(read).collect();
            self.color.layers = Some((Arc::clone(glyph), master.to_string(), layers));
        }
        if !self.color.palette.as_ref().is_some_and(|(f, m, _)| Arc::ptr_eq(f, &font) && m == master) {
            let reply = cx.query("colorPalette.list", &json!({ "master": master })).unwrap_or_default();
            let list = reply.pointer("/palettes/0").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            let colors = list.iter().take(COLORS).filter_map(|c| hex(c.as_str()?)).collect();
            self.color.palette = Some((font, master.to_string(), colors));
        }
        let layers = self.color.layers.as_ref().map(|(_, _, l)| l.clone()).unwrap_or_default();
        let palette = self.color.palette.as_ref().map(|(_, _, c)| c.clone()).unwrap_or_default();
        (layers, palette)
    }

    /// The section of color layers; only a button while the font has no color.
    pub(super) fn colors(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &PaneWords) {
        let font = Arc::clone(&cx.view.doc.font);
        let held = Arc::clone(&cx.focus.glyph);
        let Some(glyph) = font.glyph(&held).cloned() else { return };
        let Some(master) = cx.view.weight().and_then(|w| w.drawn.clone()) else { return };
        if glyph.layer(&master).is_none() {
            return;
        }
        let (layers, palette) = self.read_colors(cx, &glyph, &master);
        let add = |cx: &mut PlaceCx<'_>| {
            cx.run("layer.convertToColorPalette", json!({ "glyph": &*held, "layer": master, "add": true }));
        };
        if layers.is_empty() && palette.is_empty() {
            inset(ui, gap::L, |ui| {
                if wide(ui, words.add_color.as_str()) {
                    add(cx);
                }
            });
            return;
        }
        let count = (!layers.is_empty()).then_some(layers.len());
        cx.section(ui, "layers.colors", words.colors.as_str(), count, false, |ui, cx| {
            let em = cx.view.em();
            let color = |one: &One| one.palette.flatten().and_then(|i| palette.get(i).copied());
            // Painted first at the bottom, as layers are listed everywhere.
            let list: Vec<Row> = layers
                .iter()
                .enumerate()
                .rev()
                .map(|(i, one)| Row {
                    key: one.layer.clone(),
                    name: match one.palette {
                        Some(None) => words.text_color.as_str().into(),
                        Some(Some(_)) => words.color_layer.as_str().replace("{number}", &(i + 1).to_string()),
                        None => one.label.clone(),
                    },
                    picture: self.behind.outline(&font, &held, &one.layer).map(|drawn| Picture { drawn, em, color: color(one) }),
                    eye: glyph.layers.iter().find(|l| l.id == one.layer).map(|l| l.info.visible),
                    dot: color(one),
                    ..Row::default()
                })
                .collect();
            if layers.len() > 1 {
                note(ui, words.color_order.as_str());
            }
            let shown = crate::shell::masters::shown_layer(&font, &cx.old_window().view.layers, &glyph).map(|l| l.id.clone());
            for act in rows::list(ui, cx.ink, "colors", words.colors.as_str(), &list, shown.as_deref(), true) {
                match act {
                    Act::Press(id) => cx.run("layers.select", json!({ "glyphs": [&*held], "layer": id })),
                    Act::Eye(id, on) => cx.run("layers.toggleVisibility", json!({ "glyphs": [&*held], "layer": id, "visible": on })),
                    Act::Dot(id) => self.color.choosing = (self.color.choosing.as_ref() != Some(&id)).then_some(id),
                    Act::Move(moved) => {
                        let keys: Vec<String> = list.iter().map(|r| r.key.clone()).collect();
                        let order = rows::moved(&keys, &moved);
                        // `layers.reorder` counts among every drawing under the master one, versions too.
                        let others: Vec<&str> = glyph
                            .layers
                            .iter()
                            .filter(|l| l.master == master && !l.is_master_layer() && l.id != moved.key)
                            .map(|l| l.id.as_str())
                            .collect();
                        let at = |id: &str| others.iter().position(|o| *o == id);
                        let here = order.iter().position(|k| *k == moved.key);
                        // The row under it is painted right before it.
                        let below = here.and_then(|i| order.get(i + 1)).and_then(|k| at(k));
                        let above = here.and_then(|i| i.checked_sub(1)).and_then(|i| order.get(i)).and_then(|k| at(k));
                        if let Some(to) = below.map(|i| i + 1).or(above) {
                            cx.run("layers.reorder", json!({ "glyph": &*held, "layer": moved.key, "toIndex": to }));
                        }
                    }
                    _ => {}
                }
            }
            let chosen = layers.iter().find(|o| Some(&o.layer) == self.color.choosing.as_ref() && o.palette.is_some());
            if let Some(one) = chosen {
                let mut picked: Option<Value> = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                    for (i, fill) in palette.iter().enumerate() {
                        if kit::dot(ui, &format!("{} {}", words.colors.as_str(), i + 1), Some(*fill), one.palette == Some(Some(i))) {
                            picked = Some(json!(i));
                        }
                    }
                });
                if wide(ui, words.text_color.as_str()) {
                    picked = Some(json!("*"));
                }
                if let Some(index) = picked {
                    self.color.choosing = None;
                    cx.run("layer.setColorPaletteIndex", json!({ "glyph": &*held, "layer": one.layer, "index": index }));
                }
            }
            if wide(ui, words.add_color.as_str()) {
                add(cx);
            }
            if let Some(on) = shown.filter(|id| layers.iter().any(|o| o.layer == *id))
                && wide(ui, words.take_color.as_str())
            {
                cx.run("layers.delete", json!({ "glyphs": [&*held], "layers": [on] }));
            }
        });
    }
}
