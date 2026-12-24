//! What the held letter has: the drawing one works on, the sketch behind it, saved versions, alternate and in-between
//! drawings, and the shapes of a drawing in their order.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use egui::Ui;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use super::rows::{self, Act, Picture, Row};
use super::{Layers, PaneWords, batch, note, step, wide};
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon};
use crate::places::shared::store::Drawn;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, gap};
use crate::shell::masters;

/// Most versions listed at first and when all are asked for, and most shapes listed of a drawing.
const FEW: usize = 8;
const MOST: usize = 200;
const SHAPES: usize = 64;
/// Most alternate and in-between drawings listed, and most drawings whose shapes are kept.
const SPECIALS: usize = 32;
const KEPT: usize = 32;

const DRAWING: &str = "drawing";
const SKETCH: &str = "sketch";

/// The pictures of the shapes of one drawing.
struct Shapes {
    glyph: Arc<Glyph>,
    layer: String,
    drawn: Vec<Rc<Drawn>>,
}

#[derive(Default)]
pub struct Own {
    all_versions: bool,
    every_weight: bool,
    shapes: Vec<Rc<Shapes>>,
}

/// A copy of a layer one keeps.
fn is_version(layer: &Layer) -> bool {
    !layer.is_master_layer() && layer.info.attrs.is_empty()
}

fn is_special(layer: &Layer) -> bool {
    !layer.is_master_layer() && (!layer.info.attrs.coordinates.is_empty() || !layer.info.attrs.axis_rules.is_empty())
}

fn name_of(layer: &Layer) -> &str {
    layer.info.name.as_deref().unwrap_or_default()
}

/// Where an alternate or in-between drawing applies, in words.
fn special_name(font: &Font, layer: &Layer, words: &PaneWords) -> String {
    let attrs = &layer.info.attrs;
    let axis = |i: usize| font.axes.get(i).map(|a| a.name.clone()).unwrap_or_default();
    if !attrs.coordinates.is_empty() {
        let at = attrs.coordinates.iter().enumerate().filter_map(|(i, v)| v.map(|v| format!("{} {}", axis(i), kit::text::number(v))));
        return words.between.as_str().replace("{where}", &at.collect::<Vec<_>>().join(", "));
    }
    let ranges = attrs.axis_rules.iter().enumerate().filter_map(|(i, rule)| {
        let range = match (rule.min, rule.max) {
            (Some(min), Some(max)) => format!("{}\u{2013}{}", kit::text::number(min), kit::text::number(max)),
            (Some(min), None) => format!("\u{2265} {}", kit::text::number(min)),
            (None, Some(max)) => format!("\u{2264} {}", kit::text::number(max)),
            (None, None) => return None,
        };
        Some(format!("{} {range}", axis(i)))
    });
    words.alternate.as_str().replace("{where}", &ranges.collect::<Vec<_>>().join(", "))
}

/// The id of the drawing the canvas shows for `glyph`.
fn shown(font: &Font, cx: &mut PlaceCx<'_>, glyph: &Glyph) -> Option<String> {
    masters::shown_layer(font, &cx.old_window().view.layers, glyph).map(|l| l.id.clone())
}

fn edit_sketch(cx: &mut PlaceCx<'_>, on: bool) {
    if cx.old_window().view.edit_background != on {
        cx.fire(CommandRef::with_params("path.editBackground", json!({ "on": on })));
    }
}

fn select(cx: &mut PlaceCx<'_>, selection: Selection) {
    let app = cx.old_window();
    app.tools.image = false;
    app.tools.selection = selection;
}

/// The shapes that are selected, or that have a selected point.
fn selected_shapes(cx: &mut PlaceCx<'_>) -> Vec<usize> {
    let selection = &cx.old_window().tools.selection;
    let mut out: Vec<usize> = selection.shapes.iter().copied().chain(selection.points.iter().map(|(shape, _)| *shape)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

impl Layers {
    /// The section of the letter's drawings.
    pub(super) fn letter(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &PaneWords) {
        let font = Arc::clone(&cx.view.doc.font);
        let held = Arc::clone(&cx.focus.glyph);
        let Some(glyph) = font.glyph(&held).cloned() else { return };
        let Some((weight, drawn, location, nearest)) =
            cx.view.weight().map(|w| (w.name.clone(), w.drawn.clone(), w.location.clone(), w.nearest().map(str::to_string)))
        else {
            return;
        };
        let names = |w: &Weight| -> Vec<String> { w.sources().filter_map(|id| font.master(id).ok().map(|m| m.name.clone())).collect() };
        let between = cx.view.weight().map(names).unwrap_or_default().join(", ");
        cx.section(ui, "layers.letter", words.this_letter.as_str(), None, false, |ui, cx| {
            let Some(master) = drawn else {
                kit::sign(ui, Icon::Bolder, &between, words.calculated.as_str(), Look::of(ui).quiet);
                if !font.axes.is_empty() && !location.is_empty() && wide(ui, Icon::Plus, words.add_between.as_str()) {
                    let at: serde_json::Map<String, Value> = font.axes.iter().zip(&location).map(|(a, v)| (a.tag.clone(), json!(v))).collect();
                    let mut params = json!({ "glyph": &*held, "location": at });
                    if let (Some(master), Some(params)) = (&nearest, params.as_object_mut()) {
                        params.insert("master".into(), json!(master));
                    }
                    cx.run("layers.addIntermediate", params);
                }
                return;
            };
            let Some(own) = glyph.layer(&master) else {
                let text = words.no_drawing.as_str().replace("{weight}", &weight);
                kit::sign(ui, Icon::Warning, &text, &text, Look::of(ui).quiet);
                return;
            };
            self.drawings(ui, cx, &font, &glyph, own, &weight, words);
        });
        self.versions(ui, cx, &font, &glyph, words);
    }

    #[allow(clippy::too_many_arguments)]
    fn drawings(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Arc<Font>, glyph: &Arc<Glyph>, own: &Layer, weight: &str, words: &PaneWords) {
        let held = Arc::clone(&cx.focus.glyph);
        let master = own.id.clone();
        let Some(shown) = shown(font, cx, glyph) else { return };
        let sketching = cx.old_window().view.edit_background;
        let em = cx.view.em();
        let parts_only = !own.shapes.is_empty() && own.shapes.iter().all(|s| matches!(s, Shape::Component(_)));
        let mut list = vec![Row {
            key: DRAWING.into(),
            name: words.drawing.as_str().replace("{weight}", weight),
            note: if own.shapes.is_empty() {
                words.empty.as_str().into()
            } else if parts_only {
                words.parts_only.as_str().into()
            } else {
                String::new()
            },
            picture: self.behind.outline(font, &held, &master).map(|drawn| Picture { drawn, em, color: None }),
            ..Row::default()
        }];
        list.push(Row {
            key: SKETCH.into(),
            name: words.sketch.as_str().into(),
            note: words.sketch_note.as_str().into(),
            eye: Some(self.sketch),
            ..Row::default()
        });
        for layer in glyph.layers.iter().filter(|l| l.master == master && is_special(l)).take(SPECIALS) {
            list.push(Row {
                key: layer.id.clone(),
                name: special_name(font, layer, words),
                picture: self.behind.outline(font, &held, &layer.id).map(|drawn| Picture { drawn, em, color: None }),
                eye: Some(layer.info.visible),
                ..Row::default()
            });
        }
        let current = if sketching {
            Some(SKETCH)
        } else if shown == master {
            Some(DRAWING)
        } else {
            Some(shown.as_str())
        };
        for act in rows::list(ui, cx.ink, "drawings", words.this_letter.as_str(), &list, current, false) {
            match act {
                Act::Press(key) if key == SKETCH => edit_sketch(cx, true),
                Act::Press(key) => {
                    edit_sketch(cx, false);
                    let to = if key == DRAWING { master.clone() } else { key };
                    if to != shown {
                        cx.run("layers.select", json!({ "glyphs": [&*held], "layer": to }));
                    }
                }
                Act::Eye(key, on) if key == SKETCH => self.sketch = on,
                Act::Eye(key, on) => cx.run("layers.toggleVisibility", json!({ "glyphs": [&*held], "layer": key, "visible": on })),
                _ => {}
            }
        }
        let background = own.info.background.as_ref().is_some_and(|b| !b.shapes.is_empty() || !b.anchors.is_empty());
        ui.add_space(gap::XS);
        if glyph.layers.iter().any(|l| l.id == shown && is_special(l)) && !sketching {
            if wide(ui, Icon::Close, words.remove_drawing.as_str()) {
                cx.run("layers.delete", json!({ "glyphs": [&*held], "layers": [&shown] }));
            }
            return;
        }
        if shown != master {
            return;
        }
        let shapes = selected_shapes(cx);
        let side = if sketching { "background" } else { "foreground" };
        let on = json!({ "glyph": &*held, "layer": master, "side": side });
        let selected = |on: &Value| {
            let mut params = on.clone();
            if let Some(params) = params.as_object_mut() {
                params.insert("shapes".into(), json!(shapes));
            }
            params
        };
        let move_words = if sketching { words.move_back.as_str() } else { words.move_to_sketch.as_str() };
        if !shapes.is_empty() && wide(ui, Icon::Behind, move_words) {
            let steps = vec![step("path.addSelectionToBackground", selected(&on)), step("edit.delete", selected(&on))];
            select(cx, Selection::new());
            batch(cx, move_words, steps);
        }
        let has_this_side = if sketching { background } else { !own.shapes.is_empty() };
        let copy_words = if sketching { words.copy_back.as_str() } else { words.copy_to_sketch.as_str() };
        if has_this_side && wide(ui, Icon::Copy, copy_words) {
            cx.run("path.selectionToBackground", on.clone());
        }
        if background {
            if wide(ui, Icon::Swap, words.exchange.as_str()) {
                cx.run("path.swapWithBackground", json!({ "glyph": &*held, "layer": master }));
            }
            if wide(ui, Icon::Close, words.empty_sketch.as_str()) {
                cx.run("path.clearBackground", json!({ "glyph": &*held, "layer": master }));
            }
        }
    }

    fn versions(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Arc<Font>, glyph: &Arc<Glyph>, words: &PaneWords) {
        let held = Arc::clone(&cx.focus.glyph);
        let Some(master) = cx.view.weight().and_then(|w| w.drawn.clone()) else { return };
        if glyph.layer(&master).is_none() {
            return;
        }
        let kept: Vec<&Layer> = glyph.layers.iter().filter(|l| l.master == master && is_version(l)).rev().collect();
        let count = (!kept.is_empty()).then_some(kept.len());
        cx.section(ui, "layers.versions", words.versions.as_str(), count, false, |ui, cx| {
            let em = cx.view.em();
            let most = if self.own.all_versions { MOST } else { FEW };
            let list: Vec<Row> = kept
                .iter()
                .take(most)
                .map(|layer| {
                    let name = name_of(layer);
                    Row {
                        key: layer.id.clone(),
                        name: if name.is_empty() { words.unnamed.as_str().into() } else { name.into() },
                        picture: self.behind.outline(font, &held, &layer.id).map(|drawn| Picture { drawn, em, color: None }),
                        eye: Some(self.behind.compares(&layer.id)),
                        renames: true,
                        ..Row::default()
                    }
                })
                .collect();
            let shown = shown(font, cx, glyph).unwrap_or_default();
            // A version is kept, renamed, taken back and removed in every weight together, by its name.
            let same = |id: &str| -> Vec<String> {
                let name = glyph.layers.iter().find(|l| l.id == id).map(name_of).unwrap_or_default();
                let fits = |l: &&Layer| l.id == id || (is_version(l) && !name.is_empty() && name_of(l) == name);
                glyph.layers.iter().filter(fits).map(|l| l.id.clone()).collect()
            };
            let next = || {
                let used = glyph.layers.iter().filter(|l| is_version(l)).map(name_of);
                let last = used.filter_map(|n| n.rsplit(' ').next()?.parse::<u32>().ok()).max().unwrap_or(0);
                words.version.as_str().replace("{number}", &last.saturating_add(1).to_string())
            };
            for act in rows::list(ui, cx.ink, "versions", words.versions.as_str(), &list, Some(&shown), false) {
                match act {
                    Act::Press(id) => {
                        edit_sketch(cx, false);
                        if id != shown {
                            cx.run("layers.select", json!({ "glyphs": [&*held], "layer": id }));
                        }
                    }
                    Act::Eye(id, on) => self.behind.compare(&id, on),
                    Act::Rename(id, name) => {
                        let steps = same(&id).iter().map(|l| step("layers.rename", json!({ "glyph": &*held, "layer": l, "name": name }))).collect();
                        batch(cx, words.versions.as_str(), steps);
                    }
                    _ => {}
                }
            }
            if wide(ui, Icon::Plus, words.keep.as_str()) {
                let name = next();
                let on = font.masters.iter().filter(|m| glyph.layer(&m.id).is_some());
                let steps = on.map(|m| step("layers.addBackupLayer", json!({ "glyphs": [&*held], "master": m.id, "name": name }))).collect();
                batch(cx, words.keep.as_str(), steps);
            }
            if kept.len() > FEW {
                let toggle =
                    if self.own.all_versions { words.fewer.as_str().into() } else { words.all.as_str().replace("{count}", &kept.len().to_string()) };
                if wide(ui, if self.own.all_versions { Icon::Down } else { Icon::Fold }, &toggle) {
                    self.own.all_versions = !self.own.all_versions;
                }
                if self.own.all_versions && kept.len() > MOST {
                    note(ui, &format!("… {}", kept.len() - MOST));
                }
            }
            if !kept.iter().any(|l| l.id == shown) {
                return;
            }
            if wide(ui, Icon::Check, words.bring_back.as_str()) {
                let was = next();
                let steps =
                    same(&shown).iter().map(|id| step("layers.useAsMaster", json!({ "glyphs": [&*held], "layer": id, "name": was }))).collect();
                batch(cx, words.bring_back.as_str(), steps);
            }
            if wide(ui, Icon::Close, words.remove_version.as_str()) {
                cx.run("layers.delete", json!({ "glyphs": [&*held], "layers": same(&shown) }));
            }
        });
    }

    /// The pictures of the shapes of `layer`, each alone.
    fn pictures(&mut self, font: &Font, glyph: &Arc<Glyph>, layer: &Layer) -> Rc<Shapes> {
        let same = |k: &&Rc<Shapes>| Arc::ptr_eq(&k.glyph, glyph) && k.layer == layer.id;
        if let Some(kept) = self.own.shapes.iter().find(same) {
            return Rc::clone(kept);
        }
        let drawn = layer
            .shapes
            .iter()
            .take(SHAPES)
            .map(|shape| {
                let mut alone = layer.clone();
                alone.shapes = vec![shape.clone()];
                Rc::new(Drawn::new(font.layer_outline_of(glyph, &alone).unwrap_or_default(), layer.width))
            })
            .collect();
        let made = Rc::new(Shapes { glyph: Arc::clone(glyph), layer: layer.id.clone(), drawn });
        if self.own.shapes.len() >= KEPT {
            self.own.shapes.drain(..KEPT / 2);
        }
        self.own.shapes.push(Rc::clone(&made));
        made
    }

    /// The shapes and parts of the drawing shown, in their order, when there are several.
    pub(super) fn shapes(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &PaneWords) {
        let font = Arc::clone(&cx.view.doc.font);
        let held = Arc::clone(&cx.focus.glyph);
        let Some(glyph) = font.glyph(&held).cloned() else { return };
        if cx.view.weight().is_none_or(|w| w.drawn.is_none()) || cx.old_window().view.edit_background {
            return;
        }
        let Some(shown) = shown(&font, cx, &glyph) else { return };
        let Some(layer) = glyph.layers.iter().find(|l| l.id == shown) else { return };
        if layer.shapes.len() < 2 {
            return;
        }
        cx.section(ui, "layers.shapes", words.shapes.as_str(), Some(layer.shapes.len()), false, |ui, cx| {
            self.shape_list(ui, cx, &font, &glyph, layer, &shown, words);
            if font.masters.len() < 2 {
                return;
            }
            if kit::switch(ui, words.every_weight.as_str(), self.own.every_weight) {
                self.own.every_weight = !self.own.every_weight;
            }
            if !self.own.every_weight {
                return;
            }
            for master in font.masters.iter() {
                let Some(other) = glyph.layer(&master.id).filter(|l| l.id != shown) else { continue };
                ui.add_space(gap::S);
                note(ui, &master.name);
                self.shape_list(ui, cx, &font, &glyph, other, &shown, words);
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Arc<Font>, glyph: &Arc<Glyph>, layer: &Layer, shown: &str, words: &PaneWords) {
        let held = Arc::clone(&cx.focus.glyph);
        let pictures = self.pictures(font, glyph, layer);
        let em = cx.view.em();
        let list: Vec<Row> = layer
            .shapes
            .iter()
            .take(SHAPES)
            .enumerate()
            .map(|(i, shape)| {
                let (name, note) = match shape {
                    Shape::Path(path) => {
                        let name = words.path.as_str().replace("{number}", &(i + 1).to_string());
                        (name, words.points.as_str().replace("{count}", &path.nodes.len().to_string()))
                    }
                    Shape::Component(c) => (words.part.as_str().replace("{name}", &cx.view.doc.show(&c.glyph)), String::new()),
                    Shape::Image(_) => (words.image.as_str().to_string(), String::new()),
                    Shape::Raw(_) => {
                        (words.path.as_str().replace("{number}", &(i + 1).to_string()), words.foreign.as_str().to_string())
                    }
                };
                Row {
                    key: i.to_string(),
                    name,
                    note,
                    picture: pictures.drawn.get(i).map(|d| Picture { drawn: Rc::clone(d), em, color: None }),
                    ..Row::default()
                }
            })
            .collect();
        let chosen = selected_shapes(cx);
        let current = chosen.first().filter(|_| layer.id == shown && chosen.len() == 1).map(usize::to_string);
        for act in rows::list(ui, cx.ink, &layer.id, words.shapes.as_str(), &list, current.as_deref(), true) {
            match act {
                Act::Press(key) => {
                    if layer.id != shown {
                        cx.run("layers.select", json!({ "glyphs": [&*held], "layer": layer.id }));
                    } else if let Ok(i) = key.parse::<usize>() {
                        select(cx, Selection::from_items([Item::Shape(i)]));
                    }
                }
                Act::Move(moved) => {
                    let keys: Vec<String> = list.iter().map(|r| r.key.clone()).collect();
                    let mut order: Vec<usize> = rows::moved(&keys, &moved).iter().filter_map(|k| k.parse().ok()).collect();
                    order.extend(SHAPES..layer.shapes.len());
                    select(cx, Selection::new());
                    cx.run("glyph.setShapeOrder", json!({ "glyph": &*held, "layer": layer.id, "order": order }));
                }
                _ => {}
            }
        }
    }
}
