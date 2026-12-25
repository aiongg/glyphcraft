//! The sections Components and Anchors of one glyph. On the canvas a press on a row selects the thing there, which has a form
//! of its own; elsewhere the row is selected for the trash can.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui};
use glyphcraft_engine::cmd::every_master::blends_with;
use glyphcraft_engine::components::default_anchors::{default_anchor_names, usual_place};
use glyphcraft_model::{Component, Glyph, Layer, Shape, ShapeId};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use super::super::p28_groups::picture;
use super::{GlyphFormWords, Way, batch, step};
use crate::places::PlaceCx;
use crate::places::edit::drawing::{DrawWords, build};
use crate::places::kit::panel::{HeadIcon, MenuRow, Row, RowTurn, Section, list};
use crate::places::kit::{Icon, number};
use crate::places::tokens::{part, size};
use crate::places::used::{self, Thing};
use crate::shell::every_master::{self, EveryMasterWords};

/// The anchors the menu names.
const ANCHORS: [&str; 6] = ["top", "bottom", "center", "ogonek", "topright", "_top"];
/// The name of one that is to get another.
const OTHER: &str = "anchor";

/// What the sections keep from pass to pass.
#[derive(Default)]
pub(crate) struct Parts {
    /// The component that is selected here. An anchor is not selected then: Delete is for one
    /// thing.
    component: Option<ShapeId>,
    /// What the glyph can be built from while nothing is drawn.
    recipe: Option<build::Kept>,
    anchor: Option<String>,
    /// An anchor that was added and is to be selected once it is there.
    fresh: Option<String>,
}

/// Selects `item` on the canvas, in the drawing in front.
fn select(cx: &mut PlaceCx<'_>, item: Item) {
    let app = cx.old_window();
    if !app.view.edit_background {
        app.tools.selection = Selection::from_items([item]);
    }
}

/// Whether a row was pressed, once or twice.
fn is_press(turn: Option<RowTurn>) -> bool {
    matches!(turn, Some(RowTurn::Press(_) | RowTurn::Open))
}

/// The drawings of `glyph` that change with `layer`: those it is calculated together with, whether they match or not.
fn drawings<'f>(glyph: &'f Glyph, layer: &'f Layer) -> impl Iterator<Item = &'f Layer> {
    std::iter::once(layer).chain(blends_with(glyph, layer))
}

impl Parts {
    pub fn components(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, glyph: &Glyph, layer: &Layer, on_canvas: bool) -> Option<Way> {
        let all: Vec<(usize, &Component)> = layer
            .shapes
            .iter()
            .enumerate()
            .filter_map(|(nth, shape)| match shape {
                Shape::Component(component) => Some((nth, component)),
                _ => None,
            })
            .collect();
        let selected = self.component.and_then(|id| all.iter().find(|(_, component)| component.id == id)).map(|(at, _)| *at);
        let component = |nth: Option<usize>| {
            let which = nth.and_then(|nth| all.iter().find(|(at, _)| *at == nth)).map(|(_, component)| (component.id, &component.glyph));
            Thing::of(("component", &glyph.name, &layer.id, which))
        };
        let (mut way, mut picked) = (None, None);
        // Building replaces what every master has, so it is offered only while none has an outline.
        if on_canvas && layer.shapes.is_empty() && build::wanted(&cx.view.doc.font, glyph) {
            let doc = Rc::clone(&cx.view.doc);
            let held = Arc::from(glyph.name.as_str());
            self.recipe = Some(build::Kept::renew(self.recipe.take(), &cx.old_window().session, &doc, &held));
        } else {
            self.recipe = None;
        }
        let recipe = self.recipe.as_ref().map(|kept| &kept.recipe);
        let words = Env::of(ui).words::<GlyphFormWords>();
        let only = every_master::at_hand(cx.old_window())
            .map(|(_, name)| craft::i18n::fmt(Env::of(ui).words::<EveryMasterWords>().only_in.as_str(), &[("master", name.as_str())]));
        let mut section = Section::new("glyph.components", words.components.as_str())
            .empty(all.is_empty() && recipe.is_none())
            .icon(HeadIcon::new("add", Icon::Plus, words.add_component.as_str()).only("add only", only.as_deref()))
            .icon(
                HeadIcon::new("delete", Icon::Trash, words.delete_component.as_str()).key("Del").off(selected.is_none()).deletes(component(selected)),
            );
        if !all.is_empty() {
            section = section.count(all.len());
        }
        let pressed = section.show(ui, cx, |ui, cx| {
            let doc = Rc::clone(&cx.view.doc);
            let (view, ink) = (cx.view.clone(), cx.ink);
            if let Some(recipe) = recipe {
                let draw = Env::of(ui).words::<DrawWords>();
                build::show(ui, cx, recipe, &draw);
            }
            list(ui, |ui| {
                for (nth, component) in &all {
                    let name: Arc<str> = Arc::from(component.glyph.as_str());
                    let there = doc.font.glyph(&name).is_some();
                    let users = words.show_using.fill(&[("glyph", &doc.show(&name))]);
                    let paint = |ui: &Ui, rect: Rect| picture(ui, &view, ink, &name, (rect, part::STRIP_GLYPH));
                    let icons = vec![
                        HeadIcon::new("users", Icon::Grid, &users),
                        HeadIcon::new("open", Icon::OpenGlyph, words.edit_base.as_str()).off(!there),
                    ];
                    let row = Row::new(("component", *nth), &name).paint(size::icon(), &paint).icons(icons).on(selected == Some(*nth));
                    match row.show(ui).1 {
                        Some(RowTurn::Icon("users")) => way = Some(Way::users(&doc, &name)),
                        Some(RowTurn::Icon("open")) => way = Some(Way::Part { host: glyph.name.clone(), layer: layer.id.clone(), shape: *nth }),
                        turn if is_press(turn) => picked = Some(*nth),
                        _ => {}
                    }
                }
            });
        });
        if let Some(nth) = picked {
            if on_canvas {
                select(cx, Item::Shape(nth));
                // It is selected on the canvas, and one goes on there.
                cx.uses_middle(ui.ctx());
            } else {
                let id = all.iter().find(|(at, _)| *at == nth).map(|(_, component)| component.id);
                (self.component, self.anchor) = (id.filter(|id| selected != Some(nth) && !id.is_none()), None);
                if self.component.is_some() {
                    used::picks(ui.ctx(), component(Some(nth)));
                }
            }
        }
        match (pressed, selected) {
            // Without a glyph to add it asks for one.
            (Some("add"), _) => cx.fire(CommandRef::new("glyph.addComponent")),
            (Some("add only"), _) => cx.fire(CommandRef::with_params(every_master::ONLY, json!({ "command": "glyph.addComponent" }))),
            (Some("delete"), Some(nth)) => {
                self.component = None;
                cx.run("edit.delete", json!({ "glyph": glyph.name, "layer": layer.id, "shapes": [nth] }));
            }
            _ => {}
        }
        way
    }

    pub fn anchors(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, glyph: &Glyph, layer: &Layer, on_canvas: bool) {
        let has = |name: &str| layer.anchors.iter().any(|anchor| anchor.name == name);
        if let Some(name) = self.fresh.take_if(|name| has(name)) {
            if on_canvas {
                select(cx, Item::Anchor(name));
            } else {
                (self.component, self.anchor) = (None, Some(name));
            }
        }
        self.anchor.take_if(|name| !has(name));
        let thing = |name: &Option<String>| Thing::of(("anchor", &glyph.name, &layer.id, name));
        let doc = Rc::clone(&cx.view.doc);
        let usual = cx.old_window().session.glyph_data().map(|data| default_anchor_names(&doc.font, &data, &glyph.name)).unwrap_or_default();
        let words = Env::of(ui).words::<GlyphFormWords>();
        let mut rows = vec![MenuRow::new("usual", words.usual_anchors.as_str()).off(usual.iter().all(|name| has(name))), MenuRow::Line];
        rows.extend(ANCHORS.map(|name| MenuRow::new(name, name).off(has(name))));
        // Only the canvas has the form in which it gets its name.
        rows.extend([MenuRow::Line, MenuRow::new("other", words.other_anchor.as_str()).off(!on_canvas)]);
        let mut section = Section::new("glyph.anchors", words.anchors.as_str())
            .empty(layer.anchors.is_empty())
            .icon(HeadIcon::new("add", Icon::Plus, words.add_anchor.as_str()).rows(rows))
            .icon(
                HeadIcon::new("delete", Icon::Trash, words.delete_anchor.as_str()).key("Del").off(self.anchor.is_none()).deletes(thing(&self.anchor)),
            );
        if !layer.anchors.is_empty() {
            section = section.count(layer.anchors.len());
        }
        let mut picked = None;
        let pressed = section.show(ui, cx, |ui, _| {
            list(ui, |ui| {
                for anchor in &layer.anchors {
                    let at = format!("{}, {}", number(anchor.x), number(anchor.y));
                    let on = self.anchor.as_ref() == Some(&anchor.name);
                    let row = Row::new(("anchor", &anchor.name), &anchor.name).icon(Icon::Anchor).quiet(&at).on(on);
                    if is_press(row.show(ui).1) {
                        picked = Some(anchor.name.clone());
                    }
                }
            });
        });
        if let Some(name) = picked {
            if on_canvas {
                select(cx, Item::Anchor(name));
                cx.uses_middle(ui.ctx());
            } else {
                (self.component, self.anchor) = (None, if self.anchor.as_ref() == Some(&name) { None } else { Some(name) });
                if self.anchor.is_some() {
                    used::picks(ui.ctx(), thing(&self.anchor));
                }
            }
        }
        match pressed {
            Some("usual") if layer.is_master_layer() => cx.run("glyph.setAnchorsForAllMasters", json!({ "glyph": glyph.name })),
            Some("usual") => cx.run("glyph.setAnchors", json!({ "glyph": glyph.name, "layer": layer.id })),
            Some("other") => {
                let name = std::iter::once(OTHER.to_string()).chain((2..).map(|n| format!("{OTHER}{n}"))).find(|name| !has(name));
                self.add(cx, glyph, layer, &name.unwrap_or_default());
            }
            Some("delete") => {
                if let Some(name) = self.anchor.take() {
                    let there = drawings(glyph, layer).filter(|one| one.anchors.iter().any(|anchor| anchor.name == name));
                    let on = |one: &Layer| json!({ "glyph": glyph.name, "layer": one.id, "anchors": [&name] });
                    let steps: Vec<Value> = there.map(|one| step("anchor.remove", on(one))).collect();
                    cx.edit(every_master::for_chosen(batch(GlyphFormWords::english().delete_anchor.as_str(), &steps)));
                }
            }
            Some(name) if ANCHORS.contains(&name) => self.add(cx, glyph, layer, name),
            _ => {}
        }
    }

    /// Adds the anchor `name` at its usual place in every drawing that lacks it.
    fn add(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, layer: &Layer, name: &str) {
        let doc = Rc::clone(&cx.view.doc);
        let data = cx.old_window().session.glyph_data().ok();
        let steps: Vec<Value> = drawings(glyph, layer)
            .filter(|one| !one.anchors.iter().any(|anchor| anchor.name == name))
            .map(|one| {
                let usual = data.as_ref().and_then(|data| usual_place(&doc.font, data, &glyph.name, &one.id, name));
                let (x, y) = usual.unwrap_or(((one.width / 2.0).round(), 0.0));
                step("anchor.add", json!({ "glyph": glyph.name, "layer": one.id, "name": name, "x": x, "y": y }))
            })
            .collect();
        if !steps.is_empty() {
            self.fresh = Some(name.to_string());
            cx.edit(every_master::for_chosen(batch(GlyphFormWords::english().add_anchor.as_str(), &steps)));
        }
    }
}
