//! What presses, drags, menus and buttons of Layers do. Every change of the font is a command, one undo step.

use std::sync::Arc;

use craft::host::PickRequest;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_engine::cmd::drawing_group;
use glyphcraft_engine::interp::sources::is_inactive;
use glyphcraft_model::{Font, Glyph, Layer, LayerSide, Shape};
use glyphcraft_tools::{Item as Picked, Selection};
use serde_json::{Value, json};

use super::behind::{self, Source};
use super::special::{self, TAG};
use super::tree::{Item, Key, versions};
use super::{Layers, PaneWords, Peek, StepWords, batch, edit_sketch, has_place, joined, name_of, note, shown, step, take, trace};
use crate::app::targets::no_drawing;
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::doors::{self, Part, Rows};
use crate::places::edit::Edit;
use crate::places::edit::color::gaps;
use crate::places::kit::panel::{self, Edge, IconButton, MenuRow, RowTurn, Strip, StripPick, Text};
use crate::places::kit::{Icon, Way};
use crate::places::properties::Thing as Chosen;
use crate::places::tokens::{Look, part};
use crate::places::used::{self, Thing};

/// Most other masters a drawing is copied to, and most users of a glyph listed.
const MASTERS: usize = 64;
const USERS: usize = 200;

/// A second thing to drop: the version of the layer to copy that does not exist yet.
const COMING: &str = "";

/// Whether the shape `i` of the layer `id` can go to another layer: a path, and one that is locked only as a copy.
fn leaves(glyph: &Glyph, id: &str, i: usize, copy: bool) -> bool {
    matches!(layer(glyph, id).and_then(|l| l.shapes.get(i)), Some(Shape::Path(path)) if copy || !path.info.locked)
}

/// Whether `from` can be dropped at `edge` of `to`, and where it then lands. `copy`: it stays where it is, too.
pub(super) fn lands(glyph: &Glyph, master: &str, from: &Key, to: &Key, edge: Edge, copy: bool) -> Option<Edge> {
    let between = if edge == Edge::Into { Edge::Below } else { edge };
    // A glyph has one drawing of these kinds for a size: there is no second one.
    if copy
        && let Key::Color(id) = from
        && layer(glyph, id).is_some_and(|l| l.info.attrs.svg || l.info.attrs.sbix_size.is_some())
    {
        return None;
    }
    match (from, to) {
        _ if from == to => None,
        (Key::Version(_), Key::Version(_)) | (Key::Free(_), Key::Free(_)) | (Key::Color(_), Key::Color(_)) => Some(between),
        (Key::Version(_), Key::Drawing) => Some(between),
        (Key::Behind(_), Key::Behind(_)) => Some(between),
        (Key::Shape(a, _), Key::Shape(b, _)) if a == b => Some(between),
        (Key::Shape(a, i), Key::Shape(..)) => leaves(glyph, a, *i, copy).then_some(between),
        // Into another drawing, at its end.
        (Key::Shape(a, i), Key::Version(b)) if a != b => leaves(glyph, a, *i, copy).then_some(Edge::Into),
        (Key::Shape(a, i), Key::Drawing) if a != master => leaves(glyph, a, *i, copy).then_some(Edge::Into),
        // A layer to draw on stands under Background: the path leaves the glyph. A locked one takes nothing, since one path
        // that is not locked would unlock it.
        (Key::Shape(a, i), Key::Free(_)) => (!is_locked(glyph, master, a, to) && leaves(glyph, a, *i, copy)).then_some(Edge::Into),
        // Under the drawing's own row a locked shape stays where it is; from a version only a path leaves.
        (Key::Shape(a, i), Key::Background | Key::Outline) => {
            let goes = if a == master { copy || !is_locked(glyph, master, a, from) } else { leaves(glyph, a, *i, copy) };
            goes.then_some(if *to == Key::Background { Edge::Into } else { between })
        }
        // Into a group, or out of every group.
        (Key::Free(_) | Key::Behind(_), Key::Group(_) | Key::Background) => Some(Edge::Into),
        (Key::Outline, Key::Drawing) => Some(between),
        _ => None,
    }
}

/// Whether the row `to` holds places for what is dragged, so that it opens while that is over it.
pub(super) fn holds(from: &Key, to: &Key) -> bool {
    matches!(
        (from, to),
        (Key::Shape(..), Key::Drawing | Key::Version(_) | Key::Background | Key::Group(_))
            | (Key::Free(_) | Key::Behind(_), Key::Group(_) | Key::Background)
    )
}

/// `list` with `from` taken out and put above or below `to`.
fn moved<T: Clone + PartialEq>(list: &[T], from: &T, to: &T, edge: Edge) -> Vec<T> {
    let mut out: Vec<T> = list.iter().filter(|x| *x != from).cloned().collect();
    let at = out.iter().position(|x| x == to).map_or(out.len(), |i| if edge == Edge::Above { i } else { i + 1 });
    out.insert(at.min(out.len()), from.clone());
    out
}

/// Where the layer `id` goes among its master's layers to stand on top, or above or below `onto`, as the rows show
/// them: the newest first, against the order in the font.
fn under(glyph: &Glyph, master: &str, id: &str, onto: Option<&str>, edge: Edge) -> Option<usize> {
    let rows = glyph.layers.iter().filter(|l| l.master == master && !l.is_master_layer()).rev();
    let mut rows: Vec<String> = rows.map(|l| l.id.clone()).collect();
    let id = id.to_string();
    match onto {
        Some(onto) => rows = moved(&rows, &id, &onto.to_string(), edge),
        None => {
            rows.retain(|l| *l != id);
            rows.insert(0, id.clone());
        }
    }
    let at = rows.iter().position(|l| *l == id)?;
    Some(rows.len() - 1 - at)
}

fn layer<'a>(glyph: &'a Glyph, id: &str) -> Option<&'a Layer> {
    glyph.layers.iter().find(|l| l.id == id)
}

/// The id of the layer a row stands for.
pub(super) fn layer_of<'a>(key: &'a Key, master: &'a str) -> Option<&'a str> {
    match key {
        Key::Drawing => Some(master),
        Key::Version(id) | Key::Special(id) | Key::Color(id) | Key::Free(id) => Some(id),
        _ => None,
    }
}

/// Whether `key` is a row under Background.
fn in_background(key: &Key) -> bool {
    matches!(key, Key::Group(_) | Key::Free(_) | Key::Behind(_) | Key::Outline | Key::Picture)
}

pub(super) fn is_color(layer: &Layer) -> bool {
    let a = &layer.info.attrs;
    a.color_palette.is_some() || a.full_color || a.svg || a.sbix_size.is_some()
}

fn select_layer(cx: &mut PlaceCx<'_>, glyph: &Glyph, id: &str) {
    let font = Arc::clone(&cx.view.doc.font);
    if shown(&font, cx, glyph).is_some_and(|on| on != id) {
        cx.run("layers.select", json!({ "glyphs": [glyph.name], "layer": id }));
    }
}

/// Runs `command`, after which nothing is selected: undo brings back what is selected now.
fn edit_selecting_none(cx: &mut PlaceCx<'_>, command: CommandRef) {
    cx.old_window().select_image(false);
    cx.edit_selecting(command, Selection::new());
}

pub(super) fn select(cx: &mut PlaceCx<'_>, selection: Selection) {
    cx.old_window().edit_selected(|selected| {
        selected.image = false;
        selected.selection = selection;
    });
}

fn shapes_of(glyph: &Glyph, master: &str, side_background: bool) -> Vec<usize> {
    let Some(own) = glyph.layer(master) else { return Vec::new() };
    let count = if side_background { own.info.background.as_ref().map_or(0, |b| b.shapes.len()) } else { own.shapes.len() };
    (0..count).collect()
}

/// Moves `shapes` of the layer `layer` from one side to the other.
pub(super) fn across(glyph: &Glyph, layer: &str, from_background: bool, shapes: &[usize]) -> Vec<Value> {
    let side = if from_background { "background" } else { "foreground" };
    let on = json!({ "glyph": glyph.name, "layer": layer, "side": side, "shapes": shapes });
    // What goes to the background goes to that of this layer alone. So it is taken away here alone, also with Edit All
    // Masters on.
    let taken = json!({ "glyph": glyph.name, "layer": layer, "side": side, "shapes": shapes, "matchLayers": false });
    vec![step("path.addSelectionToBackground", on), step("edit.delete", taken)]
}

/// The next free "Layer n". What the app writes into the font is English in every language.
fn layer_name(glyph: &Glyph) -> String {
    let word = PaneWords::english().layer;
    let taken = |name: &str| glyph.layers.iter().any(|l| name_of(l) == name);
    let all = (1..=glyph.layers.len() + 1).map(|n| word.fill(&[("number", n.to_string().as_str())]));
    all.into_iter().find(|n| !taken(n)).unwrap_or_default()
}

/// Whether the row `key` is locked; `on` is the layer on the canvas.
pub(super) fn is_locked(glyph: &Glyph, master: &str, on: &str, key: &Key) -> bool {
    match key {
        Key::Shape(id, i) => layer(glyph, id).and_then(|l| l.shapes.get(*i)).is_some_and(|s| match s {
            Shape::Path(p) => p.info.locked,
            Shape::Component(c) => c.info.locked,
            _ => false,
        }),
        Key::Group(name) => glyph.layers.iter().filter(|l| drawing_group(l) == Some(name.as_str())).all(|l| super::tree::locked(l) != Some(false)),
        Key::Picture => layer(glyph, on).and_then(|l| l.info.image.as_ref()).is_some_and(|i| i.locked),
        _ => layer_of(key, master).and_then(|id| layer(glyph, id)).and_then(super::tree::locked) == Some(true),
    }
}

/// Whether the row `key` stays: the glyph and its background always, and a shape, a picture or a layer to draw on while
/// it is locked.
fn stays(glyph: &Glyph, master: &str, on: &str, key: &Key) -> bool {
    match key {
        Key::Drawing | Key::Background => true,
        Key::Shape(..) | Key::Picture | Key::Free(_) => is_locked(glyph, master, on, key),
        _ => false,
    }
}

/// Puts the shape `i` of the layer `from` into the layer `to`, on its side `side`, before the shape `at` (else at the
/// end). Without `copy` it is taken away where it was, in the same step.
#[allow(clippy::too_many_arguments)]
fn carry_shape(cx: &mut PlaceCx<'_>, glyph: &Glyph, from: &str, i: usize, to: &str, side: &str, at: Option<usize>, copy: bool) {
    let mut params = json!({ "glyph": glyph.name, "layer": from, "shapes": [i], "to": to, "toSide": side });
    if let (Some(at), Some(params)) = (at, params.as_object_mut()) {
        params.insert("at".into(), json!(at));
    }
    let mut steps = vec![step("layers.copyShapes", params)];
    if !copy {
        // Of this layer alone, also with Edit All Masters on.
        let taken = json!({ "glyph": glyph.name, "layer": from, "side": "foreground", "shapes": [i], "matchLayers": false });
        steps.push(step("edit.delete", taken));
    }
    let words = StepWords::english();
    let label = if copy { words.copy_path.as_str() } else { words.move_path.as_str() };
    if let Some(command) = joined(label, steps) {
        edit_selecting_none(cx, command);
    }
}

/// A copy of the layer to draw on `id` in the group `group`, at `to` among its master's layers, else on top.
fn copy_layer(cx: &mut PlaceCx<'_>, glyph: &Glyph, id: &str, group: Option<&str>, to: Option<usize>) {
    let mut params = json!({ "glyph": glyph.name, "layer": id, "group": group });
    if let (Some(to), Some(params)) = (to, params.as_object_mut()) {
        params.insert("toIndex".into(), json!(to));
    }
    cx.run("layers.copy", params);
}

/// A copy of the version `id` in every weight that has it, the one of `master` at `to` among its layers.
fn copy_version(cx: &mut PlaceCx<'_>, glyph: &Glyph, master: &str, id: &str, to: Option<usize>) {
    let name = special::next_name(glyph);
    let copies = special::together(&cx.view.doc.font, glyph, id).into_iter().map(|from| {
        let held = layer(glyph, &from).is_some_and(|l| l.master == master);
        let mut params = json!({ "glyph": glyph.name, "layer": from, "name": name });
        if let (Some(to), Some(params)) = (to.filter(|_| held), params.as_object_mut()) {
            params.insert("toIndex".into(), json!(to));
        }
        step("layers.copy", params)
    });
    let steps = copies.collect();
    batch(cx, PaneWords::english().duplicate_version.as_str(), steps);
}

impl Layers {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn press(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, master: &str, items: &[Item], key: Key, keys: egui::Modifiers) {
        if self.renaming.as_ref() != Some(&key) {
            self.renaming = None;
        }
        let path = matches!(key, Key::Shape(..));
        // The rows of paths are lit by what the canvas selects, so Ctrl and Shift change that.
        if path && (keys.command || keys.shift) && self.press_shapes(cx, glyph, master, items, &key, keys.command) {
            return;
        }
        self.shapes.clear();
        if keys.command && !path {
            // Rows held together are not what the canvas selects.
            if self.rows.is_empty() {
                select(cx, Selection::new());
            }
            if let Some(at) = self.rows.iter().position(|k| *k == key) {
                self.rows.remove(at);
            } else {
                self.rows.push(key);
            }
            return;
        }
        if keys.shift
            && !path
            && let Some(first) = self.rows.iter().find(|k| !matches!(k, Key::Shape(..))).cloned()
        {
            let at = |k: &Key| items.iter().position(|i| i.key == *k);
            if let Some((a, b)) = at(&first).zip(at(&key)) {
                let range = items.iter().skip(a.min(b)).take(a.abs_diff(b) + 1).map(|i| i.key.clone());
                let range = range.filter(|k| *k != first && !matches!(k, Key::Shape(..)));
                self.rows = std::iter::once(first.clone()).chain(range).collect();
                return;
            }
        }
        self.selected = match &key {
            Key::Picture => Some(Chosen::Picture),
            Key::Special(id) => layer(glyph, id).is_some_and(has_place).then(|| Chosen::Range(id.clone())),
            Key::Behind(i) => Some(Chosen::Behind(i.to_string())),
            Key::Color(id) => Some(Chosen::Color(id.clone())),
            _ => None,
        };
        self.led = None;
        // The drawing and its shapes are lit by what is selected on the canvas.
        self.rows = if matches!(key, Key::Drawing | Key::Shape(..)) { Vec::new() } else { vec![key.clone()] };
        self.shapes = path.then(|| key.clone()).into_iter().collect();
        match &key {
            Key::Drawing => {
                edit_sketch(cx, false);
                select_layer(cx, glyph, master);
            }
            Key::Version(id) | Key::Special(id) | Key::Color(id) | Key::Free(id) => {
                edit_sketch(cx, false);
                select_layer(cx, glyph, id);
                select(cx, Selection::new());
            }
            Key::Shape(layer, i) => {
                let font = Arc::clone(&cx.view.doc.font);
                // Showing another drawing drops what is selected, so there the path is selected in a later pass.
                let later = cx.old_window().view.edits_background() || shown(&font, cx, glyph).is_some_and(|on| on != *layer);
                edit_sketch(cx, false);
                select_layer(cx, glyph, layer);
                // A locked one is lit here alone: the canvas selects nothing that is locked.
                let free = (!is_locked(glyph, master, layer, &key)).then_some(*i);
                self.pick = free.filter(|_| later).map(|i| (Arc::clone(&cx.glyph), layer.clone(), i));
                select(cx, Selection::from_items(free.filter(|_| !later).map(Picked::Shape)));
            }
            Key::Outline => {
                select_layer(cx, glyph, master);
                edit_sketch(cx, true);
                select(cx, Selection::new());
            }
            Key::Picture => crate::canvas::images::select(cx.old_window()),
            Key::Behind(_) | Key::Group(_) | Key::Colors | Key::Background => select(cx, Selection::new()),
        }
    }

    /// Selects the path whose row was pressed while the canvas showed another drawing, once it shows that of the path.
    pub(super) fn follow_pick(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let Some((name, layer, shape)) = &self.pick else { return };
        let font = Arc::clone(&cx.view.doc.font);
        let glyph = font.glyph(name).filter(|_| *name == cx.glyph);
        if !cx.old_window().view.edits_background() && glyph.and_then(|g| shown(&font, cx, g)).as_ref() == Some(layer) {
            select(cx, Selection::from_items([Picked::Shape(*shape)]));
            self.pick = None;
        } else if glyph.is_none() || ui.input(|i| i.pointer.any_pressed()) {
            // One goes on with something else before the drawing shows.
            self.pick = None;
        }
    }

    /// Ctrl (`toggle`) or Shift on the row of a path or a component: the canvas selects them together. Returns whether the press
    /// is done with: not when no shape of that drawing is lit, so that it is a press as any other.
    fn press_shapes(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, master: &str, items: &[Item], key: &Key, toggle: bool) -> bool {
        let Key::Shape(on, _) = key else { return false };
        // The canvas selects in one drawing, and nothing that is locked.
        let joins = |k: &Key| matches!(k, Key::Shape(layer, _) if layer == on) && !is_locked(glyph, master, on, k);
        let font = Arc::clone(&cx.view.doc.font);
        let held: Vec<Key> = self.lit(cx, &font, glyph, master).into_iter().filter(|k| joins(k)).collect();
        let Some(first) = held.first() else { return false };
        if !joins(key) {
            return true;
        }
        let next: Vec<Key> = if !toggle {
            let from = self.shapes.first().filter(|k| held.contains(k)).unwrap_or(first).clone();
            let at = |k: &Key| items.iter().position(|i| i.key == *k);
            let Some((a, b)) = at(&from).zip(at(key)) else { return false };
            let range = items.iter().skip(a.min(b)).take(a.abs_diff(b) + 1).map(|i| i.key.clone());
            let range = range.filter(|k| *k != from && joins(k));
            std::iter::once(from.clone()).chain(range).collect()
        } else if held.contains(key) {
            held.iter().filter(|k| *k != key).cloned().collect()
        } else {
            std::iter::once(key.clone()).chain(held.iter().cloned()).collect()
        };
        let picked = next.iter().filter_map(|k| if let Key::Shape(_, i) = k { Some(Picked::Shape(*i)) } else { None });
        edit_sketch(cx, false);
        select(cx, Selection::from_items(picked));
        self.rows.clear();
        (self.selected, self.led) = (None, None);
        self.shapes = next;
        true
    }

    pub(super) fn eye(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, key: &Key, on: bool) {
        match key {
            Key::Version(id) => self.behind.compare(id, on),
            Key::Special(id) => cx.run("layers.toggleVisibility", json!({ "glyphs": [glyph.name], "layer": id, "visible": on })),
            Key::Colors => glyph.layers.iter().filter(|l| is_color(l)).for_each(|l| self.color.hide(l.id.clone(), !on)),
            Key::Color(id) => self.color.hide(id.clone(), !on),
            Key::Background => self.background = on,
            Key::Group(name) => {
                for member in self.members(glyph, name) {
                    self.eye(cx, glyph, &member, on);
                }
            }
            Key::Free(id) if on => {
                self.hidden.remove(id);
            }
            Key::Free(id) => {
                self.hidden.insert(id.clone());
            }
            Key::Behind(i) => {
                if let Some(entry) = self.behind.entries.get_mut(*i) {
                    entry.on = on;
                }
            }
            Key::Outline => self.sketch = on,
            Key::Picture => self.picture = on,
            Key::Drawing | Key::Shape(..) => {}
        }
        // What is to be seen in the background needs the background to show.
        self.background |= on && in_background(key);
    }

    /// Whether the eye of the row `key` is on: of a row in the background only while that shows. `None` for one without an eye.
    fn seen_row(&self, glyph: &Glyph, key: &Key) -> Option<bool> {
        let own = match key {
            Key::Version(id) => self.behind.compares(id),
            Key::Special(id) => layer(glyph, id).is_some_and(|l| l.info.visible),
            Key::Colors => glyph.layers.iter().any(|l| is_color(l) && !self.color.hides(&l.id)),
            Key::Color(id) => !self.color.hides(id),
            Key::Background => self.background,
            Key::Group(name) => self.members(glyph, name).iter().any(|member| self.seen_row(glyph, member) == Some(true)),
            Key::Free(id) => !self.hidden.contains(id),
            Key::Behind(i) => self.behind.entries.get(*i).is_some_and(|e| e.on),
            Key::Outline => self.sketch,
            Key::Picture => self.picture,
            Key::Drawing | Key::Shape(..) => return None,
        };
        Some(own && (self.background || !in_background(key)))
    }

    pub(super) fn lock(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, master: &str, key: &Key, on: bool) {
        let command = if on { "path.lockPath" } else { "path.unlockPath" };
        if let Key::Group(name) = key {
            let steps = glyph
                .layers
                .iter()
                .filter(|l| drawing_group(l) == Some(name.as_str()))
                .filter(|l| super::tree::locked(l).is_some())
                .map(|l| step(command, json!({ "glyph": glyph.name, "layer": l.id, "shapes": (0..l.shapes.len()).collect::<Vec<_>>() })))
                .collect();
            let words = PaneWords::english();
            batch(cx, if on { words.lock_layer.as_str() } else { words.unlock_layer.as_str() }, steps);
        } else if let Some(id) = layer_of(key, master) {
            let shapes: Vec<usize> = layer(glyph, id).map_or_else(Vec::new, |l| {
                l.shapes.iter().enumerate().filter(|(_, s)| matches!(s, Shape::Path(_) | Shape::Component(_))).map(|(i, _)| i).collect()
            });
            if !shapes.is_empty() {
                cx.run(command, json!({ "glyph": glyph.name, "layer": id, "shapes": shapes }));
            }
        } else if let Key::Shape(id, i) = key {
            cx.run(command, json!({ "glyph": glyph.name, "layer": id, "shapes": [i] }));
        } else if *key == Key::Picture {
            let font = Arc::clone(&cx.view.doc.font);
            if let Some(id) = shown(&font, cx, glyph) {
                cx.run(if on { "image.lock" } else { "image.unlock" }, json!({ "glyph": glyph.name, "layer": id }));
            }
        }
    }

    pub(super) fn rename(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, key: &Key, name: &str) {
        let one = |id: &str| step("layers.rename", json!({ "glyph": glyph.name, "layer": id, "name": name }));
        let font = Arc::clone(&cx.view.doc.font);
        match key {
            // A version has one name in every master.
            Key::Version(id) => {
                batch(cx, StepWords::english().rename_version.as_str(), special::together(&font, glyph, id).iter().map(|l| one(l)).collect())
            }
            Key::Free(id) => batch(cx, StepWords::english().rename_layer.as_str(), vec![one(id)]),
            Key::Group(old) => {
                let name: Arc<str> = name.into();
                for entry in self.behind.entries.iter_mut().filter(|e| e.group.as_deref() == Some(old.as_str())) {
                    entry.group = Some(Arc::clone(&name));
                }
                if let Some(solo) = &mut self.solo {
                    solo.renamed(old, &name);
                }
                self.rows.clear();
                let ids: Vec<&str> = glyph.layers.iter().filter(|l| drawing_group(l) == Some(old.as_str())).map(|l| l.id.as_str()).collect();
                if !ids.is_empty() {
                    cx.run("layers.setDrawingGroup", json!({ "glyph": glyph.name, "layers": ids, "group": &*name }));
                }
            }
            Key::Shape(id, i) => cx.run("path.nameContour", json!({ "glyph": glyph.name, "layer": id, "path": i, "name": name })),
            _ => {}
        }
    }

    /// Does what letting go of `from` at `edge` of `to` does. `copy`: a copy of it goes there, and it stays.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn drop_row(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, glyph: &Glyph, master: &str, from: &Key, to: &Key, edge: Edge, copy: bool) {
        // The names of the steps.
        let words = PaneWords::english();
        match (from, to) {
            (Key::Free(id), Key::Group(name)) if copy => copy_layer(cx, glyph, id, Some(name), None),
            (Key::Free(id), Key::Background) if copy => copy_layer(cx, glyph, id, None, None),
            (Key::Behind(a), Key::Group(name)) if copy => self.copy_behind(cx, *a, Some(name)),
            (Key::Behind(a), Key::Background) if copy => self.copy_behind(cx, *a, None),
            (Key::Free(_) | Key::Behind(_), Key::Group(name)) => self.put_in(cx, glyph, std::slice::from_ref(from), Some(name)),
            (Key::Free(_) | Key::Behind(_), Key::Background) => self.put_in(cx, glyph, std::slice::from_ref(from), None),
            (Key::Version(id), Key::Drawing) if edge == Edge::Above && copy => take::copy(cx, glyph, id),
            (Key::Version(id), Key::Drawing) if edge == Edge::Above => take::all(cx, glyph, id),
            (Key::Version(id), Key::Drawing) if copy => {
                copy_version(cx, glyph, master, id, under(glyph, master, COMING, None, edge));
            }
            (Key::Version(id), Key::Drawing) => {
                if let Some(to) = under(glyph, master, id, None, edge) {
                    cx.run("layers.reorder", json!({ "glyph": glyph.name, "layer": id, "toIndex": to }));
                }
            }
            (Key::Version(id), Key::Version(onto)) if copy => {
                copy_version(cx, glyph, master, id, under(glyph, master, COMING, Some(onto.as_str()), edge));
            }
            (Key::Version(id), Key::Version(onto)) => {
                if let Some(to) = under(glyph, master, id, Some(onto.as_str()), edge) {
                    cx.run("layers.reorder", json!({ "glyph": glyph.name, "layer": id, "toIndex": to }));
                }
            }
            // A layer dropped beside one of another group goes into that group.
            (Key::Free(id), Key::Free(onto)) => {
                let group = layer(glyph, onto).and_then(drawing_group);
                let what = if copy { COMING } else { id.as_str() };
                let at = under(glyph, master, what, Some(onto.as_str()), edge);
                if copy {
                    copy_layer(cx, glyph, id, group, at);
                } else if let Some(at) = at {
                    let order = json!({ "glyph": glyph.name, "layer": id, "toIndex": at });
                    if group == layer(glyph, id).and_then(drawing_group) {
                        cx.run("layers.reorder", order);
                    } else {
                        let label = if group.is_some() { words.group_layers.as_str() } else { words.ungroup_layers.as_str() };
                        let into = json!({ "glyph": glyph.name, "layers": [id], "group": group });
                        batch(cx, label, vec![step("layers.setDrawingGroup", into), step("layers.reorder", order)]);
                    }
                }
            }
            (Key::Color(id), Key::Color(onto)) => {
                if let Some(here) = self.color.here(cx, Look::of(ui)) {
                    let shown: Vec<String> = here.layers().iter().rev().map(|(l, _)| l.id.clone()).collect();
                    if copy {
                        let coming = COMING.to_string();
                        let steps = here.copy(&moved(&shown, &coming, onto, edge), COMING, id);
                        batch(cx, StepWords::english().copy_layer.as_str(), steps);
                    } else {
                        batch(cx, words.color.as_str(), here.reorder(&moved(&shown, id, onto, edge), id));
                    }
                }
            }
            (Key::Behind(a), Key::Behind(b)) => {
                let group = self.behind.entries.get(*b).and_then(|e| e.group.clone());
                let a = if copy { self.behind.copy(*a) } else { Some(*a) };
                let Some(a) = a else {
                    cx.say(words.full.as_str());
                    return;
                };
                if let Some(entry) = self.behind.entries.get_mut(a) {
                    entry.group = group;
                }
                let order: Vec<usize> = (0..self.behind.entries.len()).collect();
                self.arrange_behind(&moved(&order, &a, b, edge));
            }
            (Key::Shape(id, a), Key::Shape(onto, b)) => {
                let at = if edge == Edge::Above { *b } else { b.saturating_add(1) };
                if id != onto {
                    carry_shape(cx, glyph, id, *a, onto, "foreground", Some(at), copy);
                } else if copy {
                    carry_shape(cx, glyph, id, *a, id, "foreground", Some(at), true);
                } else {
                    let order: Vec<usize> = (0..layer(glyph, id).map_or(0, |l| l.shapes.len())).collect();
                    let params = json!({ "glyph": glyph.name, "layer": id, "order": moved(&order, a, b, edge) });
                    edit_selecting_none(cx, CommandRef::with_params("glyph.setShapeOrder", params));
                }
            }
            (Key::Shape(id, i), Key::Version(onto)) => carry_shape(cx, glyph, id, *i, onto, "foreground", None, copy),
            (Key::Shape(id, i), Key::Drawing) => carry_shape(cx, glyph, id, *i, master, "foreground", None, copy),
            (Key::Shape(id, i), Key::Free(onto)) => carry_shape(cx, glyph, id, *i, onto, "foreground", None, copy),
            (Key::Shape(id, i), Key::Background | Key::Outline) if id == master => {
                let mut steps = across(glyph, id, false, &[*i]);
                // The first step puts it there, the second takes it away here.
                steps.truncate(if copy { 1 } else { steps.len() });
                if let Some(command) = joined(words.background.as_str(), steps) {
                    edit_selecting_none(cx, command);
                }
            }
            // The rows under Background are those of the drawing, also for a path of a version.
            (Key::Shape(id, i), Key::Background | Key::Outline) => carry_shape(cx, glyph, id, *i, master, "background", None, copy),
            (Key::Outline, Key::Drawing) => {
                let mut steps = across(glyph, master, true, &shapes_of(glyph, master, true));
                steps.truncate(if copy { 1 } else { steps.len() });
                batch(cx, words.outline.as_str(), steps);
            }
            _ => {}
        }
    }

    /// Puts a second one like the thing behind at `at` into the group `name`, or into none.
    fn copy_behind(&mut self, cx: &mut PlaceCx<'_>, at: usize, name: Option<&str>) {
        let Some(at) = self.behind.copy(at) else {
            cx.say(PaneWords::english().full.as_str());
            return;
        };
        if let Some(entry) = self.behind.entries.get_mut(at) {
            entry.group = name.map(Arc::from);
        }
        self.rows.clear();
    }

    /// Deletes what the rows of `keys` stand for, as one step. The drawing that is exported stays.
    pub(super) fn delete(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, glyph: &Glyph, master: &str, keys: &[Key]) {
        let font = Arc::clone(&cx.view.doc.font);
        let on = shown(&font, cx, glyph).unwrap_or_default();
        let mut layers: Vec<String> = Vec::new();
        let mut entries: Vec<usize> = Vec::new();
        let mut shapes: Vec<(String, Vec<usize>)> = Vec::new();
        let mut steps = Vec::new();
        let keys: Vec<Key> = keys
            .iter()
            .flat_map(|key| match key {
                Key::Group(name) => self.members(glyph, name),
                _ => vec![key.clone()],
            })
            .filter(|key| !stays(glyph, master, &on, key))
            .collect();
        for key in &keys {
            match key {
                Key::Version(id) | Key::Special(id) => layers.extend(special::together(&font, glyph, id)),
                Key::Free(id) => layers.push(id.clone()),
                Key::Color(id) => match self.color.here(cx, Look::of(ui)) {
                    Some(here) => layers.extend(here.kin(id).into_iter().map(|l| l.id.clone())),
                    None => layers.push(id.clone()),
                },
                Key::Colors => layers.extend(glyph.layers.iter().filter(|l| l.master == master && is_color(l)).map(|l| l.id.clone())),
                Key::Behind(i) => entries.push(*i),
                Key::Shape(id, i) => match shapes.iter_mut().find(|(l, _)| l == id) {
                    Some((_, list)) => list.push(*i),
                    None => shapes.push((id.clone(), vec![*i])),
                },
                Key::Outline => steps.push(step("path.clearBackground", json!({ "glyph": glyph.name, "layer": master }))),
                Key::Picture => steps.push(step("edit.delete", json!({ "glyph": glyph.name, "layer": on, "image": true }))),
                Key::Drawing | Key::Background | Key::Group(_) => {}
            }
        }
        entries.sort_unstable();
        entries.dedup();
        for i in entries.into_iter().rev() {
            if i < self.behind.entries.len() {
                self.behind.entries.remove(i);
            }
        }
        let of_shapes = !shapes.is_empty();
        for (id, list) in shapes {
            steps.push(step("edit.delete", json!({ "glyph": glyph.name, "layer": id, "side": "foreground", "shapes": list })));
        }
        layers.sort();
        layers.dedup();
        if !layers.is_empty() {
            // The canvas goes back to the drawing before the layer it shows is gone.
            if layers.contains(&on) {
                select_layer(cx, glyph, master);
            }
            steps.push(step("layers.delete", json!({ "glyphs": [glyph.name], "layers": layers })));
        }
        self.rows.clear();
        self.selected = None;
        self.shapes.clear();
        match joined(PaneWords::english().delete_layer.as_str(), steps) {
            Some(command) if of_shapes => edit_selecting_none(cx, command),
            Some(command) => cx.edit(command),
            None => {}
        }
    }

    /// Of the glyphs and styles behind those at the places `order` stay, in this order. The rows that are selected stay on their own
    /// ones, and Properties with them.
    fn arrange_behind(&mut self, order: &[usize]) {
        let old = std::mem::take(&mut self.behind.entries);
        self.behind.entries = order.iter().filter_map(|i| old.get(*i).cloned()).collect();
        let now = |was: usize| order.iter().position(|i| *i == was);
        self.rows = std::mem::take(&mut self.rows)
            .into_iter()
            .filter_map(|key| if let Key::Behind(i) = key { now(i).map(Key::Behind) } else { Some(key) })
            .collect();
        if let Some(Chosen::Behind(i)) = &self.selected {
            self.selected = i.parse().ok().and_then(now).map(|i| Chosen::Behind(i.to_string()));
        }
    }

    fn keep_version(&mut self, cx: &mut PlaceCx<'_>, font: &Font, glyph: &Glyph) {
        let name = special::next_name(glyph);
        let on = font.masters.iter().filter(|m| glyph.layer(&m.id).is_some());
        let steps = on.map(|m| step("layers.addBackupLayer", json!({ "glyphs": [glyph.name], "master": m.id, "name": name }))).collect();
        batch(cx, PaneWords::english().new_version.as_str(), steps);
    }

    fn new_layer(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, master: &str) {
        self.background = true;
        self.turned.remove(&Key::Background);
        let params = json!({ "glyph": glyph.name, "master": master, "name": layer_name(glyph) });
        // Shown once it is there.
        cx.ask(TAG, "layers.addDrawingLayer", params);
    }

    /// What is in the group `name`.
    fn members(&self, glyph: &Glyph, name: &str) -> Vec<Key> {
        let layers = glyph.layers.iter().filter(|l| drawing_group(l) == Some(name)).map(|l| Key::Free(l.id.clone()));
        let behind = self.behind.entries.iter().enumerate().filter(|(_, e)| e.group.as_deref() == Some(name)).map(|(i, _)| Key::Behind(i));
        layers.chain(behind).collect()
    }

    /// Puts the layers and the things behind among `keys` into the group `name`, or out of every group.
    fn put_in(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, keys: &[Key], name: Option<&str>) {
        let mut ids = Vec::new();
        for key in keys {
            match key {
                Key::Free(id) => ids.push(id.clone()),
                Key::Behind(i) => {
                    if let Some(entry) = self.behind.entries.get_mut(*i) {
                        entry.group = name.map(Arc::from);
                    }
                }
                _ => {}
            }
        }
        self.rows.clear();
        if !ids.is_empty() {
            cx.run("layers.setDrawingGroup", json!({ "glyph": glyph.name, "layers": ids, "group": name }));
        }
    }

    /// A new group with the layers and things behind among `keys`.
    fn group(&mut self, cx: &mut PlaceCx<'_>, glyph: &Glyph, keys: &[Key]) {
        let taken = |name: &str| !self.members(glyph, name).is_empty();
        let all = glyph.layers.len() + self.behind.entries.len() + 1;
        let Some(name) = (1..=all).map(|n| format!("Group {n}")).find(|n| !taken(n)) else { return };
        self.put_in(cx, glyph, keys, Some(&name));
        self.renaming = Some(Key::Group(name));
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn row_menu(
        &mut self,
        cx: &mut PlaceCx<'_>,
        glyph: &Glyph,
        master: &str,
        key: &Key,
        item: &Item,
        words: &PaneWords,
        t: &Tongue,
    ) -> Vec<MenuRow> {
        let mut rows = Vec::new();
        if let Some(between) = item.between {
            let why = between.origin.then(|| words.always_between.as_str().to_string());
            rows.push(MenuRow::new("used", words.use_between.as_str()).on(between.active).off_for(why));
            rows.push(MenuRow::Line);
        }
        let above = rows.len();
        match key {
            Key::Drawing => {
                rows.push(MenuRow::new("background", words.copy_to_background.as_str()).key("\u{2318}J"));
                rows.push(MenuRow::new("version", words.new_version.as_str()));
            }
            Key::Version(id) => {
                rows.push(MenuRow::new("top", words.use_letter.as_str()).icon(Icon::Export));
                rows.push(MenuRow::new("duplicate", words.duplicate_version.as_str()));
                let points = glyph.layer(master).and_then(|own| take::points(cx, glyph, own, None, id));
                if let Some(points) = points {
                    rows.push(MenuRow::new("points", points.words(words, t)));
                }
            }
            Key::Special(id) => {
                if layer(glyph, id).is_some_and(has_place) {
                    rows.push(MenuRow::new("turn", words.to_version.as_str()));
                }
            }
            Key::Shape(id, i) => {
                if let Some(Shape::Component(c)) = layer(glyph, id).and_then(|l| l.shapes.get(*i)) {
                    rows.push(MenuRow::new("base", words.edit_base.as_str()));
                    rows.push(MenuRow::new("users", words.show_users.fill(&[("glyph", cx.view.doc.show(&c.glyph).as_str())])).icon(Icon::Grid));
                    let part = Part::at(&cx.view.doc.font, &glyph.name, id, &[*i], &[]);
                    rows.extend(Rows::on(cx.old_window(), LayerSide::Foreground, doors::Kind::Component, part).show(t));
                    rows.push(MenuRow::new("decompose", words.decompose.as_str()));
                }
            }
            Key::Outline => rows.push(MenuRow::new("unbackground", words.to_glyph.as_str())),
            Key::Picture => {
                rows.push(MenuRow::new("trace", words.trace.as_str()));
                rows.push(MenuRow::new("replace", words.replace.as_str()));
            }
            Key::Behind(i) => {
                if self.behind.entries.get(*i).is_some_and(|e| e.from == Source::Here && e.letter.is_some()) {
                    rows.push(MenuRow::new("edit", words.edit_glyph.as_str()));
                }
                rows.push(MenuRow::new("group", words.group_layers.as_str()));
            }
            Key::Free(_) => {
                rows.push(MenuRow::new("group", words.group_layers.as_str()));
            }
            Key::Group(_) => rows.push(MenuRow::new("ungroup", words.ungroup_layers.as_str())),
            Key::Colors | Key::Color(_) | Key::Background => {}
        }
        if rows.len() > above {
            rows.push(MenuRow::Line);
        }
        if item.renames {
            rows.push(MenuRow::new("rename", words.rename.as_str()));
        }
        if let Some(on) = item.eye {
            rows.push(MenuRow::new("eye", if on { words.hide_layer.as_str() } else { words.show_layer.as_str() }));
        }
        if let Some(on) = item.lock {
            rows.push(MenuRow::new("lock", if on { words.unlock_layer.as_str() } else { words.lock_layer.as_str() }));
        }
        let font = Arc::clone(&cx.view.doc.font);
        let on = shown(&font, cx, glyph).unwrap_or_default();
        rows.push(MenuRow::new("delete", words.delete_layer.as_str()).off(stays(glyph, master, &on, key)));
        rows
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn row_picked(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, glyph: &Glyph, master: &str, key: &Key, picked: &str) {
        let font = Arc::clone(&cx.view.doc.font);
        let id = layer_of(key, master).unwrap_or(master);
        match (picked, key) {
            ("background", _) => cx.run("path.selectionToBackground", json!({ "glyph": glyph.name, "layer": master, "side": "foreground" })),
            ("version", _) => self.keep_version(cx, &font, glyph),
            // For this drawing of this glyph alone.
            ("used", Key::Drawing | Key::Special(_)) => {
                if let Some(layer) = layer(glyph, id) {
                    cx.run("glyph.setSourceActive", json!({ "glyph": glyph.name, "source": id, "active": is_inactive(layer) }));
                }
            }
            ("top", _) => take::all(cx, glyph, id),
            ("duplicate", _) => {
                let name = special::next_name(glyph);
                let copy = |from: &String| {
                    let master = &layer(glyph, from)?.master;
                    Some(step("layers.addBackupLayer", json!({ "glyphs": [glyph.name], "master": master, "from": from, "name": name })))
                };
                batch(cx, PaneWords::english().duplicate_version.as_str(), special::together(&font, glyph, id).iter().filter_map(copy).collect());
            }
            ("points", _) => {
                if let Some(own) = glyph.layer(master)
                    && let Some(points) = take::points(cx, glyph, own, None, id)
                {
                    take::some(cx, glyph, master, id, &points);
                }
            }
            ("turn", _) => {
                if let Some(layer) = layer(glyph, id) {
                    special::back_to_version(cx, glyph, layer);
                }
            }
            (doors::ADD | doors::REPLACE, Key::Shape(on, i)) => cx.run(picked, json!({ "glyph": glyph.name, "layer": on, "components": [i] })),
            ("base" | "users" | "decompose", Key::Shape(on, i)) => {
                let Some(Shape::Component(c)) = layer(glyph, on).and_then(|l| l.shapes.get(*i)) else { return };
                match picked {
                    "base" => cx.run("component.editBaseGlyph", json!({ "in": glyph.name, "layer": on, "side": "foreground", "component": i })),
                    "users" => self.users = Some(c.glyph.as_str().into()),
                    _ => cx.run("component.decompose", json!({ "glyph": glyph.name, "layer": on, "components": [i] })),
                }
            }
            ("missing", Key::Colors) => {
                let steps = gaps(&font, glyph).into_iter().flat_map(|gap| gap.steps).collect();
                batch(cx, PaneWords::english().add_missing.as_str(), steps);
            }
            ("unbackground", _) => {
                batch(cx, PaneWords::english().outline.as_str(), across(glyph, master, true, &shapes_of(glyph, master, true)));
            }
            ("trace", _) => {
                self.press(cx, glyph, master, &[], Key::Picture, egui::Modifiers::NONE);
                trace::unfold(cx);
                cx.fire(CommandRef::with_params("window.togglePanel", json!({ "panel": "edit.properties", "show": true })));
            }
            ("replace", _) => {
                if let Some(on) = shown(&font, cx, glyph) {
                    cx.fire(CommandRef::with_params("glyph.addImage", json!({ "glyphs": [glyph.name], "layer": on })));
                }
            }
            ("edit", Key::Behind(i)) => {
                if let Some(letter) = self.behind.entries.get(*i).and_then(|e| e.letter.clone()) {
                    cx.hold(&letter);
                }
            }
            ("rename", _) => self.renaming = Some(key.clone()),
            ("group", _) => {
                let keys = if self.rows.contains(key) { self.rows.clone() } else { vec![key.clone()] };
                self.group(cx, glyph, &keys);
            }
            ("ungroup", Key::Group(name)) => {
                let members = self.members(glyph, name);
                self.put_in(cx, glyph, &members, None);
            }
            ("eye", _) => {
                let Some(on) = self.seen_row(glyph, key) else { return };
                self.eye(cx, glyph, key, !on);
            }
            ("lock", _) => {
                let canvas = shown(&font, cx, glyph).unwrap_or_default();
                self.lock(cx, glyph, master, key, !is_locked(glyph, master, &canvas, key));
            }
            ("delete", _) => {
                let held = self.pressed();
                let keys = if held.contains(key) { held } else { vec![key.clone()] };
                self.delete(ui, cx, glyph, master, &keys);
            }
            _ => {}
        }
    }

    /// What stands under the tree: the glyphs that use a component.
    pub(super) fn under(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Font, words: &PaneWords) {
        let Some(base) = self.users.clone() else { return };
        let users: Vec<Arc<str>> = font
            .glyphs
            .iter()
            .filter(|g| g.layers.iter().any(|l| l.shapes.iter().any(|s| matches!(s, Shape::Component(c) if *c.glyph == *base))))
            .take(USERS)
            .map(|g| Arc::from(g.name.as_str()))
            .collect();
        panel::empty(ui, &words.users_of.fill(&[("glyph", cx.view.doc.show(&base).as_str())]));
        if let Some(StripPick::Glyph(name)) = Strip::new("users", &users).wrap().show(ui, &cx.view, cx.ink) {
            cx.hold(&name);
        }
    }

    /// The row of buttons: first what goes behind and the color layers, at the end versions, layers and the trash.
    pub(super) fn foot(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, here: Option<(&Glyph, &str)>, words: &PaneWords) {
        let lists_styles = std::mem::take(&mut self.lists_styles);
        let line = ui.available_rect_before_wrap();
        let side = part::slot();
        let square = |x: f32| Way::of(line).rect(Rect::from_min_size(pos2(x, line.center().y - side / 2.0), vec2(side, side)));
        let why = here.is_none().then(|| Tongue::of(ui).message(&no_layer(cx)).into_owned());
        let why = why.as_deref();
        let mut x = line.left() + part::S;
        let add = IconButton::new(Icon::Behind, words.add_glyph.as_str()).flies().off_for(why).show(ui, square(x));
        x += side;
        let style = IconButton::new(Icon::Weights, words.add_style.as_str()).flies().off_for(why).show(ui, square(x));
        x += side;
        let picture = IconButton::new(Icon::Picture, words.add_picture.as_str()).off_for(why).show(ui, square(x));
        x += side + part::S;
        let color = IconButton::new(Icon::ColorLayer, words.add_color.as_str()).flies().off_for(why).show(ui, square(x));

        let lit = here.map_or_else(Vec::new, |(glyph, master)| {
            let font = Arc::clone(&cx.view.doc.font);
            self.lit(cx, &font, glyph, master)
        });
        let picked = self.picked(&lit);
        let canvas = here.and_then(|(glyph, _)| {
            let font = Arc::clone(&cx.view.doc.font);
            shown(&font, cx, glyph)
        });
        let canvas = canvas.unwrap_or_default();
        let can_delete = |keys: &[Key]| here.is_some_and(|(glyph, master)| keys.iter().any(|k| !stays(glyph, master, &canvas, k)));
        let mut x = line.right() - part::S - side;
        // The trash can takes what is lit, also by the canvas alone; the key only what one picked here.
        let trash = IconButton::new(Icon::Trash, words.delete_layer.as_str()).key("Del").off(!can_delete(&lit)).show(ui, square(x)).clicked();
        let by_key = can_delete(&picked) && used::takes(ui, || Thing::of(&picked));
        x -= side;
        let layer = IconButton::new(Icon::LayerAdd, words.new_layer.as_str()).off_for(why).show(ui, square(x));
        // A group is made of the rows of the background that are selected.
        let grouped = lit.iter().any(|k| matches!(k, Key::Free(_) | Key::Behind(_)));
        x -= side;
        let group = IconButton::new(Icon::Folder, words.new_group.as_str()).off(!grouped).show(ui, square(x));
        x -= side;
        let version = IconButton::new(Icon::VersionAdd, words.new_version.as_str()).off_for(why).show(ui, square(x));

        let Some((glyph, master)) = here else { return };
        let font = Arc::clone(&cx.view.doc.font);
        if version.clicked() {
            self.keep_version(cx, &font, glyph);
        }
        if group.clicked() {
            self.group(cx, glyph, &lit);
        }
        if layer.clicked() {
            self.new_layer(cx, glyph, master);
        }
        if trash || by_key {
            self.delete(ui, cx, glyph, master, if trash { &lit } else { &picked });
        }
        if picture.clicked() {
            let on = shown(&font, cx, glyph).unwrap_or_else(|| master.to_string());
            cx.fire(CommandRef::with_params("glyph.addImage", json!({ "glyphs": [glyph.name], "layer": on })));
        }
        if let Some(id) = panel::menu(ui, &color, words.add_color.as_str(), &Layers::color_rows(words, false)) {
            self.add_color(ui, cx, id);
        }
        if lists_styles {
            panel::open(ui, &style);
        }
        self.styles(ui, cx, &style, words);
        self.glyphs(ui, cx, &add, words);
    }

    /// The styles one can put behind.
    fn styles(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, opener: &egui::Response, words: &PaneWords) {
        let names: Vec<Arc<str>> = cx.view.doc.weights.iter().map(|w| w.name.as_str().into()).collect();
        let has = |name: &str| self.behind.entries.iter().any(|e| matches!(&e.from, Source::Style(s) if **s == *name));
        let picked = panel::popover(ui, opener, words.add_style.as_str(), 200.0, |ui| {
            let mut picked = None;
            panel::list(ui, |ui| {
                for name in &names {
                    let (_, turn) = panel::Row::new(("style", name), name).check(Some(has(name))).show(ui);
                    // The second press of a quick pair switches as the first one does.
                    if matches!(turn, Some(RowTurn::Check(_) | RowTurn::Press(_) | RowTurn::Open)) {
                        picked = Some(Arc::clone(name));
                    }
                }
            });
            picked
        });
        if let Some(Some(name)) = picked {
            let from = Source::Style(name);
            if let Some(at) = self.behind.entries.iter().position(|e| e.from == from) {
                let others: Vec<usize> = (0..self.behind.entries.len()).filter(|i| *i != at).collect();
                self.arrange_behind(&others);
            } else {
                self.put_behind(ui, cx, (from, None, behind::Edge::Left), (1, false));
            }
        }
    }

    /// The glyphs one can put behind: one that is typed, those alike, the one as saved and those of other fonts.
    fn glyphs(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, opener: &egui::Response, words: &PaneWords) {
        enum Pick {
            Glyph(Arc<str>),
            Typed(String),
            From(Source),
            File,
        }
        let open = opener.clicked();
        if open {
            self.find.clear();
        }
        let others: Vec<(u64, String)> = {
            let session = &cx.old_window().session;
            let active = session.active().map(|d| d.id);
            session.documents().iter().filter(|d| Some(d.id) != active).take(behind::FONTS).map(|d| (d.id, d.title.clone())).collect()
        };
        let alike = self.behind.similar(cx);
        let saved = cx.saved_font().is_some();
        let saved_name = take::saved_name(cx, words).to_string();
        let find = self.find.clone();
        let picked = panel::popover(ui, opener, words.add_glyph.as_str(), 260.0, |ui| {
            let mut picked = None;
            let field = panel::one(ui);
            if let Some(typed) = Text::new(words.find_glyph.as_str(), Some(&find)).placeholder(words.find_glyph.as_str()).show(ui, field) {
                picked = Some(Pick::Typed(typed));
            }
            for ((id, title), list) in
                [("left", &words.same_left), ("right", &words.same_right), ("width", &words.same_width)].into_iter().zip(&alike)
            {
                if list.is_empty() {
                    continue;
                }
                note(ui, title.as_str());
                if let Some(StripPick::Glyph(name)) = Strip::new(id, list).wrap().show(ui, &cx.view, cx.ink) {
                    picked = Some(Pick::Glyph(name));
                }
            }
            panel::list(ui, |ui| {
                if saved && panel::Row::new("saved", &saved_name).show(ui).0.clicked() {
                    picked = Some(Pick::From(Source::Saved));
                }
            });
            note(ui, words.other_fonts.as_str());
            panel::list(ui, |ui| {
                for (id, title) in &others {
                    if panel::Row::new(("font", id), title).show(ui).0.clicked() {
                        picked = Some(Pick::From(Source::Open(*id)));
                    }
                }
                if panel::Row::new("font file", words.font_file.as_str()).show(ui).0.clicked() {
                    picked = Some(Pick::File);
                }
            });
            picked
        });
        let Some(Some(picked)) = picked else { return };
        let (from, letter) = match picked {
            Pick::Glyph(name) => (Source::Here, Some(name)),
            Pick::Typed(typed) => {
                let typed = typed.trim();
                // A glyph's name, else the character that was typed.
                let named = if cx.view.doc.font.glyph(typed).is_some() {
                    Some(typed.into())
                } else {
                    typed.chars().next().and_then(|c| cx.view.doc.letter(c).cloned())
                };
                let Some(named) = named else {
                    cx.say(words.not_in_font.fill(&[("typed", typed)]));
                    return;
                };
                (Source::Here, Some(named))
            }
            Pick::From(from) => (from, None),
            Pick::File => {
                let title = words.font_file.as_str().trim_end_matches('\u{2026}');
                let request = PickRequest::open("document").title(title).filter(words.fonts.as_str(), crate::app::open::OPEN_EXTENSIONS);
                // The last words are for the status line.
                cx.pick_for(request, PaneWords::english().no_window.as_str(), crate::places::edit::BACKGROUND_FONT, json!({}));
                panel::shut(ui, opener);
                return;
            }
        };
        let edge = behind::first_edge(cx, letter.as_deref().unwrap_or(&cx.glyph.clone()));
        if !self.behind.add(from, letter, edge) {
            cx.say(words.full.as_str());
        }
        self.background = true;
        panel::shut(ui, opener);
    }

    /// Adds the range or the intermediate drawing the menu of the panel was asked for, at a drawn or a calculated weight.
    pub(super) fn add_special(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, asked: &str, words: &PaneWords) {
        if asked == "between" && cx.view.weight().is_some_and(|w| w.drawn.is_none()) {
            self.draw_between(ui, cx);
            return;
        }
        let wanted = match asked {
            "between" => words.add_between.as_str(),
            "range" => words.add_alternate.as_str(),
            _ => return,
        };
        let adds = special::adds(cx, &special::reaches(&cx.view.doc.font), words);
        if let Some((add, _)) = adds.iter().find(|(_, name)| name == wanted) {
            self.add_drawing(ui, cx, add);
        }
    }

    /// Does what the menu of the panel was asked for.
    pub(super) fn act_menu(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, asked: &str, glyph: &Glyph, master: &str, words: &PaneWords) {
        let font = Arc::clone(&cx.view.doc.font);
        // What the canvas shows, as with the keys beside these rows.
        let on_canvas = shown(&font, cx, glyph).unwrap_or_else(|| master.to_string());
        let on = json!({ "glyph": glyph.name, "layer": on_canvas });
        if self.add_color(ui, cx, asked) {
            return;
        }
        match asked {
            "background" => cx.run("path.selectionToBackground", json!({ "glyph": glyph.name, "layer": on_canvas, "side": "foreground" })),
            "swap" => cx.run("path.swapWithBackground", on),
            "clear" => cx.run("path.clearBackground", on),
            "version" => self.keep_version(cx, &font, glyph),
            "compare" => versions(glyph, master).iter().for_each(|l| self.behind.compare(&l.id, true)),
            "between" | "range" => self.add_special(ui, cx, asked, words),
            // It takes the place of their drawings, so nothing but the drawing of a master goes there.
            "masters" if on_canvas != master => cx.say(words.only_drawing.as_str()),
            "masters" => {
                let others = font.masters.iter().filter(|m| m.id != master).take(MASTERS);
                let copy = |to: &str| step("edit.copyLayerToLayer", json!({ "glyphs": [glyph.name], "from": master, "to": to }));
                batch(cx, PaneWords::english().to_masters.as_str(), others.map(|m| copy(&m.id)).collect());
            }
            _ => {}
        }
    }
}

/// The rows behind the three dots of the panel.
pub(crate) fn menu_rows(edit: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let (words, t) = (Env::of(ui).words::<PaneWords>(), Tongue::of(ui));
    let words = &*words;
    let blends = edit.canvas.layers.blends;
    let mut rows = vec![
        MenuRow::new("background", words.copy_to_background.as_str()).key("\u{2318}J"),
        MenuRow::new("swap", words.swap.as_str()).key("\u{2303}\u{2318}J"),
        MenuRow::new("clear", words.clear.as_str()),
    ];
    let peeks = Peek::ALL.into_iter().zip(edit.canvas.layers.peeks);
    rows.extend(
        peeks.map(|(peek, (on, off))| MenuRow::new(peek.command(), t.command(peek.command(), peek.label())).key(peek.letter()).on(on).off(off)),
    );
    rows.extend([
        MenuRow::Line,
        MenuRow::new("version", words.new_version.as_str()),
        MenuRow::new("compare", words.compare_versions.as_str()),
        MenuRow::Line,
        MenuRow::new("between", edit.canvas.layers.stands.as_deref().unwrap_or(words.add_between.as_str())).off(!blends),
        MenuRow::new("range", words.add_alternate.as_str()).off(!blends),
        MenuRow::Line,
    ]);
    rows.extend(Layers::color_rows(words, false).into_iter().skip(1));
    rows.extend([MenuRow::Line, MenuRow::new("masters", words.to_masters.as_str())]);
    rows
}

pub(crate) fn menu_picked(edit: &mut Edit, picked: &'static str, _: &mut PlaceCx<'_>) {
    match Peek::of_command(picked) {
        Some(peek) => edit.canvas.layers.want(peek),
        None => edit.canvas.layers.asked = Some(picked),
    }
}

/// Why the panel shows no drawing whose layers could change.
fn no_layer(cx: &PlaceCx<'_>) -> String {
    let weight = cx.view.weight();
    match weight.map(|weight| weight.drawn.as_deref().ok_or(&weight.name)) {
        Some(Err(weight)) => no_drawing(weight),
        Some(Ok(master)) if cx.view.doc.font.glyph(&cx.glyph).is_some_and(|glyph| glyph.layer(master).is_none()) => {
            "the glyph has no drawing in this master".to_string()
        }
        _ => "select a glyph first".to_string(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use glyphcraft_model::{Component, Node, NodeKind, Path};

    use super::*;

    #[test]
    fn background_takes_no_locked_path_and_from_a_version_no_component() {
        let mut locked = Path::new(true, vec![Node::new(0.0, 0.0, NodeKind::Line)]);
        locked.info.locked = true;
        let mut own = Layer::new("m", 500.0);
        own.shapes = vec![Shape::Path(locked)];
        let mut version = own.clone();
        version.id = "v".into();
        version.shapes.push(Shape::Component(Component::new("a", 0.0, 0.0)));
        let mut shut = own.clone();
        shut.id = "k".into();
        let glyph = Glyph { layers: vec![own, version, shut], ..Glyph::new("b") };
        let goes = |from: &str, i: usize, copy: bool| lands(&glyph, "m", &Key::Shape(from.into(), i), &Key::Background, Edge::Into, copy).is_some();
        assert_eq!([goes("m", 0, false), goes("m", 0, true)], [false, true]);
        assert_eq!([goes("v", 0, false), goes("v", 0, true), goes("v", 1, false), goes("v", 1, true)], [false, true, false, false]);
        // A layer to draw on takes the same paths, and no component. A closed group opens for them.
        let onto = |from: &str, i: usize, copy: bool| lands(&glyph, "m", &Key::Shape(from.into(), i), &Key::Free("f".into()), Edge::Above, copy);
        let into = Some(Edge::Into);
        assert_eq!([onto("m", 0, false), onto("m", 0, true), onto("v", 0, true), onto("v", 1, true)], [None, into, into, None]);
        assert!(holds(&Key::Shape("m".into(), 0), &Key::Group("g".into())));
        assert_eq!(lands(&glyph, "m", &Key::Shape("v".into(), 0), &Key::Free("k".into()), Edge::Above, true), None);
    }
}
