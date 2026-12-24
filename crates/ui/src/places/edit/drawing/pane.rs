//! What Properties shows of a glyph that is drawn: its components and anchors, the glyphs that change with it, and faults.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusTarget};
use egui::{Align, Align2, Layout, Rect, Response, Ui, pos2, vec2};
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use super::behind::related;
use super::{Draw, DrawWords, build};
use crate::app::timing::time;
use crate::places::edit::space::links::{self, Entered};
use crate::places::kit::{self, Chip, number, press_on};
use crate::places::shared::line::Side;
use crate::places::shared::order::Order;
use crate::places::shared::store::Drawn;
use crate::places::shared::{cell, heading};
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, inset};
use crate::shell::masters;

/// Most letters, parts, anchors and related letters.
const USERS: usize = 28;
const PARTS: usize = 24;
const ANCHORS: usize = 32;
const RELATED: usize = 3;
/// Most points of one kind of fault that are selected at once.
const FAULTY: usize = 2_000;
/// The size of letters in the pane, in points per em.
const LETTER: f32 = 34.0;

/// The letters that use a letter, and the letter and the order they were read for.
pub type Users = (Arc<str>, Rc<Order>, Vec<Arc<str>>);

/// Points of a letter that look like slips.
#[derive(Default)]
pub struct Faults {
    seen: Option<(Arc<Glyph>, String)>,
    /// Points that lie on each other, and the ends of lines that are nearly straight.
    doubled: Vec<(usize, usize)>,
    slanted: Vec<(usize, usize)>,
    /// How many places each of them are.
    counts: (usize, usize),
}

/// A number or a sum somebody typed.
pub fn value(text: &str) -> Option<f64> {
    match links::read(text, Side::Left, |_| None) {
        Some(Entered::Value(value)) => Some(value),
        _ => None,
    }
}

pub fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

pub fn batch(label: &str, steps: Vec<Value>) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}

fn version_name(layer: &Layer) -> &str {
    layer.info.name.as_deref().unwrap_or_default()
}

/// The layers of the weights in which every one of `shapes` is what `like` asks for, so that a change can go to all of
/// them.
fn drawings(font: &Font, glyph: &Glyph, shapes: &[usize], like: fn(&Shape) -> bool) -> Vec<String> {
    let fits = |layer: &&Layer| shapes.iter().all(|i| layer.shapes.get(*i).is_some_and(like));
    font.masters.iter().filter_map(|m| glyph.layer(&m.id)).filter(fits).map(|l| l.id.clone()).collect()
}

/// Enter in a field gives the keyboard back to the paper: Space, the arrows and the keys of the tools work there at once.
/// Tab and a press elsewhere went on to where they lead, and a number moved by Up or Down is still being typed.
pub fn back_to_paper(ui: &Ui, cx: &PlaceCx<'_>, typed: &kit::Typed) {
    if typed.entered.is_some() && typed.has_focus && !typed.stepped {
        let _ = focus::request(ui.ctx(), FocusTarget::Id(cx.slot.with("canvas")));
    }
}

/// A letter with words under it: `at` tells it from others of its name.
fn tile(ui: &mut Ui, cx: &PlaceCx<'_>, at: usize, drawn: &Drawn, name: &str, on: bool) -> Response {
    let look = Look::of(ui);
    let scale = LETTER / (cx.view.em() as f32 * 1.14);
    let wide = drawn.width as f32 * scale;
    let under = kit::text::lay_in(ui.painter(), name, font(size::CAPTION), look.quiet, 84.0);
    let rect = ui.allocate_space(vec2((wide + 10.0).max(28.0).max(under.size().x + 6.0), LETTER + 17.0)).1;
    let response = press_on(ui, rect, ui.scope_id().with(("tile", at)), name, true, on);
    if on || response.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS_CHIP, if on { look.soft } else { look.hover });
    }
    let room = Rect::from_min_size(rect.min, vec2(rect.width(), LETTER)).shrink(2.0);
    let (at, scale) = cell::stand(drawn, cell::Cell { room, base: rect.top() + LETTER * 0.72, scale }, 4.0);
    cx.ink.letter(ui.painter(), drawn, at, scale, look.ink);
    let below = Align2::CENTER_BOTTOM.anchor_size(pos2(rect.center().x, rect.bottom() - 3.0), under.size());
    ui.painter().galley(below.min, under, look.quiet);
    response
}

/// Tiles beside each other in rows.
fn tiles(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    let area = Rect::from_min_max(pos2(ui.max_rect().left() - 5.0, ui.cursor().top()), pos2(ui.max_rect().right() + 5.0, f32::INFINITY));
    let layout = Layout::left_to_right(Align::Min).with_main_wrap(true);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(layout).id_salt(name));
    child.spacing_mut().item_spacing = vec2(2.0, 2.0);
    add(&mut child);
    let used = child.min_rect().height();
    ui.allocate_space(vec2(ui.available_width(), used));
}

/// A button on the full width with air above it.
pub fn wide(ui: &mut Ui, words: &str) -> bool {
    ui.add_space(gap::XS + 2.0);
    kit::button(ui, words, true, true).clicked()
}

fn select(cx: &mut PlaceCx<'_>, selection: Selection) {
    let app = cx.old_window();
    app.tools.image = false;
    app.tools.selection = selection;
}

impl Draw {
    pub fn pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<DrawWords>();
        ui.add_space(gap::M + 2.0);
        heading::show(ui, cx);
        let doc = Rc::clone(&cx.view.doc);
        let held = Arc::clone(&cx.focus.glyph);
        let Some(glyph) = doc.font.glyph(&held) else { return };
        let shown = masters::shown_layer(&doc.font, &cx.old_window().view.layers, glyph);
        let Some(layer) = shown else { return };
        self.way_back(ui, cx, layer, &words);
        time("parts", || self.parts(ui, cx, glyph, layer, &words));
        time("anchors", || self.anchors(ui, cx, layer, &words));
        time("changes_with", || self.changes_with(ui, cx, &words));
        time("clean_up", || self.clean_up(ui, cx, glyph, layer, &words));
        ui.add_space(gap::XL);
    }

    /// The canvas shows another drawing than the one of the held weight: what it is, and the way back.
    fn way_back(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, layer: &Layer, words: &DrawWords) {
        // The Layers panel says on which color layer one draws.
        if layer.is_master_layer() || glyphcraft_engine::color::layers::kind(layer).is_some() {
            return;
        }
        let Some((name, master)) = cx.view.weight().and_then(|w| Some((w.name.clone(), w.drawn.clone()?))) else { return };
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::S);
            let own = Some(version_name(layer)).filter(|n| !n.is_empty()).unwrap_or(words.between.as_str());
            let rect = ui.allocate_space(vec2(ui.available_width(), 20.0)).1;
            let look = Look::of(ui);
            kit::lay_line(ui, rect.left_center(), &words.beside.as_str().replace("{name}", own), font(size::SMALL), look.quiet, rect.width());
            if wide(ui, &words.back_to.as_str().replace("{weight}", &name)) {
                let held = Arc::clone(&cx.focus.glyph);
                self.at_layer = None;
                cx.run("layers.select", json!({ "glyphs": [&*held], "layer": master }));
            }
        });
    }

    /// The letters this one is made of.
    fn parts(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, glyph: &Glyph, layer: &Layer, words: &DrawWords) {
        let held = Arc::clone(&cx.focus.glyph);
        let parts: Vec<(usize, Arc<str>)> = layer
            .shapes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| if let Shape::Component(c) = s { Some((i, c.glyph.as_str().into())) } else { None })
            .collect();
        let empty = layer.shapes.is_empty();
        if parts.is_empty() && !empty {
            return;
        }
        // Building replaces what every weight has, so it is offered only while none has an outline.
        if parts.is_empty() && build::wanted(&cx.view.doc.font, glyph) {
            let doc = Rc::clone(&cx.view.doc);
            self.recipe = Some(build::Kept::renew(self.recipe.take(), &cx.old_window().session, &doc, &held));
        } else {
            self.recipe = None;
        }
        let recipe = self.recipe.as_ref().map(|kept| &kept.recipe);
        let chosen = cx.old_window().tools.selection.shapes.clone();
        let title = (words.parts.as_str(), words.part_tip.as_str());
        cx.told_section(ui, "parts", title, (!parts.is_empty()).then_some(parts.len()), |ui, cx| {
            if parts.is_empty() {
                // Nothing is drawn yet: an accented letter can be put together from its letter and its accent.
                if let Some(recipe) = recipe {
                    build::show(ui, cx, recipe, words);
                }
                if wide(ui, words.add_part.as_str()) {
                    add_part(cx, words);
                }
                return;
            }
            let (mut pressed, mut opened) = (None, None);
            tiles(ui, "parts", |ui| {
                for (i, base) in parts.iter().take(PARTS) {
                    let response = tile(ui, cx, *i, &cx.view.get(base), base, chosen.contains(i));
                    if !cell::stands(&cx.view, base) {
                        let room = Rect::from_min_size(response.rect.min, vec2(response.rect.width(), LETTER)).shrink(2.0);
                        cell::pale(ui.painter(), Look::of(ui), &cx.view, base, room);
                    }
                    if response.double_clicked() {
                        opened = Some(Arc::clone(base));
                    } else if response.clicked() {
                        pressed = Some(*i);
                    }
                }
            });
            if let Some(i) = pressed {
                select(cx, Selection::from_items([Item::Shape(i)]));
            }
            let on: Vec<usize> = parts.iter().map(|(i, _)| *i).filter(|i| chosen.contains(i)).collect();
            if let Some((_, base)) = parts.iter().find(|(i, _)| on.first() == Some(i)) {
                if wide(ui, &words.open_part.as_str().replace("{name}", &cx.view.doc.show(base))) {
                    opened = Some(Arc::clone(base));
                }
                if wide(ui, words.other_part.as_str()) {
                    let params =
                        json!({ "purpose": "baseGlyph", "glyph": &*held, "layer": layer.id, "components": on, "title": words.other_part.as_str() });
                    cx.fire(CommandRef::with_params("editView.chooseGlyph", params));
                }
                if wide(ui, words.dissolve.as_str()) {
                    let doc = Rc::clone(&cx.view.doc);
                    let all = drawings(&doc.font, glyph, &on, |s| matches!(s, Shape::Component(_)));
                    let layers = if layer.is_master_layer() { all } else { vec![layer.id.clone()] };
                    let steps = layers.iter().map(|l| step("component.decompose", json!({ "glyph": &*held, "layer": l, "components": on })));
                    cx.edit(batch(words.dissolve.as_str(), steps.collect()));
                }
            } else if wide(ui, words.add_part.as_str()) {
                add_part(cx, words);
            }
            if let Some(name) = opened {
                cx.hold(&name);
            }
        });
    }

    /// The points where accents attach.
    fn anchors(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, layer: &Layer, words: &DrawWords) {
        if layer.shapes.is_empty() {
            return;
        }
        let held = Arc::clone(&cx.focus.glyph);
        let chosen: BTreeSet<String> = cx.old_window().tools.selection.anchors.clone();
        let count = (!layer.anchors.is_empty()).then_some(layer.anchors.len());
        cx.told_section(ui, "anchors", (words.anchors.as_str(), words.anchor_tip.as_str()), count, |ui, cx| {
            for anchor in layer.anchors.iter().take(ANCHORS) {
                let at = format!("{}, {}", number(anchor.x), number(anchor.y));
                if kit::row(ui, None, &anchor.name, &at, chosen.contains(&anchor.name)).clicked() {
                    select(cx, Selection::from_items([Item::Anchor(anchor.name.clone())]));
                }
            }
            if wide(ui, words.usual_anchors.as_str()) {
                cx.run("glyph.setAnchorsForAllMasters", json!({ "glyph": &*held }));
            }
        });
    }

    /// The letters whose strokes are like those of the held one.
    pub(super) fn kin(cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        let doc = &cx.view.doc;
        let entry = doc.order.entry(&cx.focus.glyph);
        // An accented letter is judged by its letter.
        let base = entry.and_then(|e| doc.order.entry(&e.base)).or(entry);
        let Some(c) = base.and_then(|e| e.code).and_then(char::from_u32) else { return Vec::new() };
        related(c).filter_map(|c| doc.letter(c)).filter(|n| cx.view.get(n).width > 0.0).take(RELATED).cloned().collect()
    }

    /// The letters made with this one.
    fn changes_with(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &DrawWords) {
        let held = Arc::clone(&cx.focus.glyph);
        let order = Rc::clone(&cx.view.doc.order);
        if !self.users.as_ref().is_some_and(|(name, of, _)| *name == held && Rc::ptr_eq(of, &order)) {
            let reply = cx.query("glyph.listComposites", &json!({ "glyph": &*held, "recursive": true })).unwrap_or_default();
            let names = reply.get("composites").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            self.users = Some((Arc::clone(&held), order, names.iter().filter_map(Value::as_str).map(Arc::from).collect()));
        }
        let Some((_, _, users)) = &self.users else { return };
        if users.is_empty() {
            return;
        }
        let mut picked = None;
        cx.section(ui, "users", words.changes_with.as_str(), Some(users.len()), false, |ui, cx| {
            let list: Vec<Chip> = users.iter().take(USERS).map(|n| Chip { name: Arc::clone(n), ..Chip::default() }).collect();
            picked = kit::chips(ui, "users", &cx.view, cx.ink, &list, LETTER, |_| ());
        });
        if let Some(name) = picked {
            cx.hold(&name);
        }
    }

    /// Reads the slips of the letter again once it changed, but not while the button is down.
    fn find_faults(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, glyph: &Arc<Glyph>, layer: &Layer) {
        if let Some((seen, on)) = &self.faults.seen
            && *on == layer.id
            && (Arc::ptr_eq(seen, glyph) || (seen.name == glyph.name && ui.input(|i| i.pointer.any_down())))
        {
            return;
        }
        let reply = cx.query("audit.quickOutlineErrors", &json!({ "glyph": glyph.name, "layer": layer.id })).unwrap_or_default();
        let point = |p: &Value| {
            let at = |i: usize| p.get(i).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
            at(0).zip(at(1))
        };
        let read = |key: &str| {
            let places = reply.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
            let points: Vec<(usize, usize)> =
                places.iter().filter_map(|p| p.get("points")?.as_array()).flatten().filter_map(point).take(FAULTY).collect();
            (points, places.len())
        };
        let ((doubled, first), (slanted, second)) = (read("overlappingPoints"), read("nearSegments"));
        self.faults = Faults { seen: Some((Arc::clone(glyph), layer.id.clone())), doubled, slanted, counts: (first, second) };
    }

    /// Slips in the outline, and what puts it in order.
    fn clean_up(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, glyph: &Arc<Glyph>, layer: &Layer, words: &DrawWords) {
        if !layer.shapes.iter().any(|s| matches!(s, Shape::Path(_))) {
            return;
        }
        self.find_faults(ui, cx, glyph, layer);
        let held = Arc::clone(&cx.focus.glyph);
        let faults = &self.faults;
        cx.section(ui, "clean", words.clean_up.as_str(), None, false, |ui, cx| {
            let found = [(&faults.doubled, faults.counts.0, words.doubled.as_str()), (&faults.slanted, faults.counts.1, words.slanted.as_str())];
            for (points, count, name) in found {
                if count > 0 && kit::row(ui, None, name, &count.to_string(), false).clicked() {
                    select(cx, Selection::from_items(points.iter().map(|(s, n)| Item::Point(*s, *n))));
                }
            }
            if wide(ui, words.tidy.as_str()) {
                let on = json!({ "glyph": &*held });
                let steps = vec![step("path.tidyUpPathsForAllMasters", on.clone()), step("path.correctPathDirectionForAllMasters", on)];
                cx.edit(batch(words.tidy.as_str(), steps));
            }
            if wide(ui, words.extremes.as_str()) {
                let layers: Vec<&str> = glyph.layers.iter().filter(|l| l.is_master_layer()).map(|l| l.id.as_str()).collect();
                cx.run("path.addExtremes", json!({ "glyphs": [&*held], "layers": layers }));
            }
            if wide(ui, words.merge.as_str()) {
                cx.run("path.removeOverlapForAllMasters", json!({ "glyph": &*held }));
            }
        });
    }
}

/// Asks for a letter and puts it into the held one, in every weight.
pub fn add_part(cx: &mut PlaceCx<'_>, words: &DrawWords) {
    let held = Arc::clone(&cx.focus.glyph);
    let params = json!({ "purpose": "addComponentAllMasters", "glyph": &*held, "title": words.add_part.as_str() });
    cx.fire(CommandRef::with_params("editView.chooseGlyph", params));
}

/// Asks for a picture and puts it under the drawing `layer` of the held letter.
pub fn choose_picture(cx: &mut PlaceCx<'_>, layer: &str) {
    let held = Arc::clone(&cx.focus.glyph);
    cx.fire(CommandRef::with_params("glyph.addImage", json!({ "glyphs": [&*held], "layer": layer })));
}
