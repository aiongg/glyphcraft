//! What a click, a drag or a button in Layers does. The font is changed by engine commands only, each act one step of Undo.

use std::collections::BTreeMap;

use egui::Modifiers;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::{Font, Glyph, Layer, Shape};
use glyphcraft_kit::state::{Desk, Drawing, Front, PictureAt, Refused, Stand};
use glyphcraft_kit::{Cx, Tool, Value, json, plain};
use glyphcraft_tools::Selection;
use glyphcraft_widgets::adjustments;

use super::tree::{Key, Line, Place, Sort, What};
use super::{Here, Layers, editor};

const BACKGROUND: &str = "view.show-background";
const ANCHORS: &str = "view.show-anchors";

/// `params` with the glyph, the layer and the side of `place`.
pub(super) fn at(here: &Here<'_>, place: &Place, mut params: Value) -> Value {
    if let Some(map) = params.as_object_mut() {
        map.insert("glyph".to_owned(), json!(here.glyph.name));
        map.insert("layer".to_owned(), json!(place.layer));
        if !place.side().is_outline() {
            map.insert("side".to_owned(), json!(place.side().as_str()));
        }
    }
    params
}

/// The picture of `place`.
pub(super) fn picture_at(here: &Here<'_>, place: &Place) -> PictureAt {
    PictureAt { glyph: here.glyph.name.clone(), layer: place.layer.clone(), background: place.background }
}

pub(crate) type Step = (&'static str, Value);

/// The commands as one: one step of Undo, and when one of them is refused none takes effect.
pub(crate) fn batch(label: &str, steps: &[Step]) -> Value {
    let steps: Vec<Value> = steps.iter().map(|(command, params)| json!({"command": command, "params": params})).collect();
    json!({"label": label, "steps": steps})
}

pub(crate) fn as_one(cx: &Cx<'_>, label: &'static str, mut steps: Vec<Step>) {
    if steps.len() > 1 {
        cx.run("command.batch", batch(label, &steps));
    } else if let Some((command, params)) = steps.pop() {
        cx.run(command, params);
    }
}

// ── The selection ───────────────────────────────────────────────────────────────────────────────

/// Whether the shape `index` is selected: a path is by its nodes, as with the Select tool.
pub(super) fn is_selected(selection: &Selection, index: usize, nodes: usize) -> bool {
    selection.shapes.contains(&index) || (nodes > 0 && (0..nodes).all(|node| selection.points.contains(&(index, node))))
}

fn nodes_of(shape: &Shape) -> usize {
    match shape {
        Shape::Path(path) => path.nodes.len(),
        _ => 0,
    }
}

/// The shapes that are selected as a whole, from the back.
pub(super) fn selected_shapes(cx: &Cx<'_>, here: &Here<'_>) -> Vec<usize> {
    let (Some(tab), Some(layer)) = (cx.tab(), here.layer(here.open)) else { return Vec::new() };
    let shapes = layer.parts(here.place().side()).shapes.iter().enumerate();
    shapes.filter(|(at, shape)| is_selected(&tab.selection, *at, nodes_of(shape))).map(|(at, _)| at).collect()
}

fn select_shape(selection: &mut Selection, index: usize, nodes: usize) {
    if nodes > 0 {
        selection.points.extend((0..nodes).map(|node| (index, node)));
    } else {
        selection.shapes.insert(index);
    }
}

/// Shows the letter in `master` and works on `place` of it.
fn go(desk: &mut Desk, stand: &mut Stand, master: &str, place: &Place) {
    desk.show_letter_master(stand, master);
    if let Front::Tab(id) = stand.front
        && let Some(tab) = desk.tab_mut(id)
    {
        let layer = (place.layer != master).then(|| place.layer.clone());
        tab.open_drawing(Drawing { layer, background: place.background, mask: place.mask });
    }
}

/// [`go`] by a click on the row of a drawing: what was selected in the letter lets go, so that Cmd-C copies the drawing that
/// was clicked.
fn go_and_drop(desk: &mut Desk, stand: &mut Stand, master: &str, place: &Place) {
    go(desk, stand, master, place);
    if let Front::Tab(id) = stand.front
        && let Some(tab) = desk.tab_mut(id)
    {
        tab.selection.clear();
    }
}

/// Opens the drawing `layer` of the letter in `master`, with `shapes` of it selected.
pub(crate) fn show_drawing(desk: &mut Desk, stand: &mut Stand, master: &str, layer: &str, shapes: &[usize]) {
    go(desk, stand, master, &Place::front(layer));
    if let Front::Tab(id) = stand.front
        && let Some(tab) = desk.tab_mut(id)
    {
        tab.selection.shapes.extend(shapes);
    }
}

/// Changes the selection in `place`, which is opened first.
pub(super) fn select_in(cx: &Cx<'_>, here: &Here<'_>, place: &Place, change: impl FnOnce(&mut Selection) + 'static) {
    if *place == here.place() {
        cx.change_tab(move |tab| change(&mut tab.selection));
        return;
    }
    let Some(layer) = here.layer(&place.layer) else { return };
    let master = if layer.is_for_all_masters() { here.master } else { layer.master.as_str() }.to_owned();
    let place = place.clone();
    cx.desk(move |desk, stand| {
        go(desk, stand, &master, &place);
        if let Front::Tab(id) = stand.front
            && let Some(tab) = desk.tab_mut(id)
        {
            change(&mut tab.selection);
        }
    });
}

/// A click on a row: opens its drawing or selects what it stands for.
pub(super) fn click(panel: &mut Layers, cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, modifiers: Modifiers) {
    let more = modifiers.command || modifiers.shift;
    if cx.stand.adjustment.is_some() {
        cx.desk(|_, stand| stand.adjustment = None);
    }
    match (&line.key, &line.what) {
        (Key::Layer(master), What::Master(..)) => {
            let master = master.clone();
            cx.desk(move |desk, stand| go_and_drop(desk, stand, &master, &Place::front(&master)));
        }
        (Key::Layer(_) | Key::Background(_), What::Drawing(layer, _) | What::Background(layer)) => {
            // A background of all masters is worked on in the master in hand.
            let master = if layer.is_for_all_masters() { here.master } else { layer.master.as_str() }.to_owned();
            let Some(place) = line.place() else { return };
            cx.desk(move |desk, stand| go_and_drop(desk, stand, &master, &place));
        }
        (Key::Shape(place, index), What::Shape(shape)) => {
            if cx.desk.hidden.contains(&shape.id()) {
                return;
            }
            let index = *index;
            let from = panel.lead.as_ref().filter(|(lead, _)| modifiers.shift && lead == place).map_or(index, |(_, from)| *from);
            if !modifiers.shift {
                panel.lead = Some((place.clone(), index));
            }
            let Some(layer) = here.layer(&place.layer) else { return };
            let shapes = layer.parts(place.side()).shapes.iter().enumerate();
            let reach = from.min(index)..=from.max(index);
            let picked: Vec<(usize, usize)> = shapes
                .filter(|(at, shape)| reach.contains(at) && !cx.desk.hidden.contains(&shape.id()))
                .map(|(at, shape)| (at, nodes_of(shape)))
                .collect();
            let toggles = modifiers.command && !modifiers.shift;
            select_in(cx, here, place, move |selection| {
                if !more {
                    selection.clear();
                }
                for (at, nodes) in picked {
                    if toggles && is_selected(selection, at, nodes) {
                        selection.shapes.remove(&at);
                        selection.points.retain(|&(shape, _)| shape != at);
                    } else {
                        select_shape(selection, at, nodes);
                    }
                }
            });
        }
        (Key::Attached(place, index), _) => {
            let index = *index;
            select_in(cx, here, place, move |selection| {
                if !more {
                    selection.clear();
                }
                selection.hints.insert(index);
            });
        }
        (Key::Anchor(place, name), _) => {
            let name = name.clone();
            select_in(cx, here, place, move |selection| {
                if !more {
                    selection.clear();
                }
                if !(more && selection.anchors.remove(&name)) {
                    selection.anchors.insert(name);
                }
            });
        }
        (Key::Picture(place), _) => {
            select_in(cx, here, place, Selection::clear);
            cx.desk(|_, stand| stand.wish = Some("edit.select-picture"));
        }
        (Key::Adjustment(place, id), _) => {
            // Properties is about the line while the Text tool is on.
            if cx.tool() == Tool::Text {
                leave_text(cx);
            }
            adjustments::select(cx, picture_at(here, place), *id);
        }
        _ => {}
    }
}

/// Selects what the color of a row belongs to, the shape or all paths of the layer, and shows Color.
pub(super) fn show_color(panel: &mut Layers, cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>) {
    const COLOR: &str = "20.1.1";
    // Color works on a selection, which the Text tool has none of.
    if cx.tool() == Tool::Text {
        leave_text(cx);
    }
    match (&line.key, line.place()) {
        (Key::Shape(..), _) => click(panel, cx, here, line, Modifiers::default()),
        (_, Some(place)) => {
            let Some(layer) = here.layer(&place.layer) else { return };
            let paths = layer.shapes.iter().enumerate().filter(|(_, shape)| matches!(shape, Shape::Path(_)));
            let picked: Vec<(usize, usize)> = paths.map(|(at, shape)| (at, nodes_of(shape))).collect();
            select_in(cx, here, &place, move |selection| {
                selection.clear();
                for (at, nodes) in picked {
                    select_shape(selection, at, nodes);
                }
            });
        }
        _ => return,
    }
    if !cx.stand.panels.contains(&COLOR) {
        cx.open(COLOR);
    }
}

fn leave_text(cx: &Cx<'_>) {
    cx.desk(|desk, stand| {
        stand.tool = Tool::Select;
        if let Front::Tab(id) = stand.front
            && let Some(tab) = desk.tab_mut(id)
        {
            tab.leave_text();
        }
    });
}

/// Opens the component or path of a row alone, in the drawing it is in.
pub(super) fn isolate(cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>) {
    let (Key::Shape(place, index), What::Shape(shape)) = (&line.key, &line.what) else { return };
    let Some(layer) = here.layer(&place.layer) else { return };
    let index = *index;
    // What is opened alone is to be edited: the Text tool can't.
    if cx.tool() == Tool::Text {
        leave_text(cx);
    }
    // Its drawing is opened first.
    select_in(cx, here, place, Selection::clear);
    match shape {
        Shape::Component(part) if cx.font().is_some_and(|font| font.glyph(&part.glyph).is_some()) => {
            let glyph = part.glyph.clone();
            cx.change_tab(move |tab| tab.go_inside(index, glyph));
        }
        Shape::Path(_) => {
            let shapes: Vec<Shape> = layer.parts(place.side()).shapes.to_vec();
            cx.change_tab(move |tab| {
                glyphcraft_widgets::isolate::path(tab, &shapes, index);
            });
        }
        _ => {}
    }
}

// ── The eye and the lock ────────────────────────────────────────────────────────────────────────

/// Whether the letter `layer` is the one behind which the open background lies: it is seen as long as that is open.
fn before_open(here: &Here<'_>, layer: &str) -> bool {
    layer == here.master && here.layer(here.open).is_some_and(Layer::is_background_layer)
}

/// Whether a drawing is seen on the canvas: the one that is worked on, or behind it.
fn layer_seen(cx: &Cx<'_>, here: &Here<'_>, layer: &Layer) -> bool {
    layer.id == here.open
        || before_open(here, &layer.id)
        || if layer.is_master_layer() { cx.desk.compared.contains(&layer.id) } else { layer.info.visible }
}

fn place_seen(cx: &Cx<'_>, here: &Here<'_>, place: &Place) -> bool {
    let current = place.layer == here.open;
    if place.background {
        (current && here.background) || ((current || before_open(here, &place.layer)) && cx.is_on(BACKGROUND))
    } else {
        here.layer(&place.layer).is_some_and(|layer| layer_seen(cx, here, layer))
    }
}

/// Whether what a row stands for is seen. For rows whose eye can't be switched.
pub(super) fn is_seen(cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>) -> bool {
    match &line.what {
        What::Set(layers) => layers.iter().any(|layer| layer_seen(cx, here, layer)),
        What::Anchors | What::Anchor => line.place() == Some(here.place()) && cx.is_on(ANCHORS),
        _ => line.place().is_some_and(|place| place_seen(cx, here, &place)),
    }
}

fn is_locked(shape: &Shape) -> Option<bool> {
    match shape {
        Shape::Path(path) => Some(path.info.locked),
        Shape::Component(part) => Some(part.info.locked),
        Shape::Image(_) | Shape::Raw(_) => None,
    }
}

/// The state of a row in the column of the eye or the lock; `None` where there is nothing to switch.
pub(super) fn column(cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, lock: bool) -> Option<bool> {
    if lock {
        return match &line.what {
            What::Shape(shape) => is_locked(shape),
            What::Picture(image) => line.place().is_some_and(|place| !place.background).then_some(image.locked),
            What::Master(_, Some(layer)) | What::Drawing(layer, _) => Some(layer.is_held()),
            // The lock of a background is that of all its shapes.
            What::Background(layer) => {
                let mut locks = layer.parts(line.place()?.side()).shapes.iter().filter_map(is_locked).peekable();
                locks.peek()?;
                Some(locks.all(|locked| locked))
            }
            _ => None,
        };
    }
    match &line.what {
        What::Shape(shape) => {
            let place = line.place().filter(|place| place_seen(cx, here, place));
            place.map(|_| !cx.desk.hidden.contains(&shape.id()))
        }
        What::Master(_, Some(layer)) | What::Drawing(layer, _) => {
            (layer.id != here.open && !before_open(here, &layer.id)).then(|| layer_seen(cx, here, layer))
        }
        What::Background(layer) => {
            let behind = (layer.id == here.open && !here.background) || before_open(here, &layer.id);
            behind.then(|| cx.is_on(BACKGROUND))
        }
        What::Anchors => (line.place() == Some(here.place())).then(|| cx.is_on(ANCHORS)),
        What::Adjustment(one, _) => Some(!one.hidden),
        _ => None,
    }
}

/// Sets the eye or the lock of several rows.
pub(super) fn set_column(cx: &Cx<'_>, here: &Here<'_>, lines: &[&Line<'_>], lock: bool, on: bool) {
    let mut steps: Vec<(&'static str, Value)> = Vec::new();
    let mut shapes: BTreeMap<(String, bool), Vec<usize>> = BTreeMap::new();
    for line in lines {
        let Some(place) = line.place() else { continue };
        let of = shapes.entry((place.layer.clone(), place.background));
        match (&line.key, &line.what) {
            (Key::Shape(_, index), _) => of.or_default().push(*index),
            (Key::Picture(_), _) if lock => steps.push((if on { "image.lock" } else { "image.unlock" }, at(here, &place, json!({})))),
            // The letter's own value where it has one, else that of the page.
            (Key::Adjustment(_, id), _) if !lock => {
                steps.push(("image.setAdjustment", at(here, &place, json!({"adjustment": id, "hidden": !on}))));
            }
            (_, What::Master(_, Some(layer)) | What::Drawing(layer, _)) if lock => {
                steps.push(("layers.setLocked", json!({"glyph": here.glyph.name, "layer": layer.id, "locked": on})));
            }
            (_, What::Background(layer)) if lock => {
                let own = layer.parts(place.side()).shapes.iter().enumerate();
                of.or_default().extend(own.filter(|(_, shape)| is_locked(shape).is_some_and(|locked| locked != on)).map(|(at, _)| at));
            }
            (_, What::Master(master, _)) => {
                let master = (*master).to_owned();
                cx.desk(move |desk, _| {
                    if on {
                        desk.compared.insert(master);
                    } else {
                        desk.compared.remove(&master);
                    }
                });
            }
            (_, What::Drawing(layer, _)) => {
                steps.push(("layers.toggleVisibility", json!({"glyphs": [here.glyph.name], "layer": layer.id, "visible": on})));
            }
            (_, What::Background(_)) => cx.switch(BACKGROUND, on),
            (_, What::Anchors) => cx.switch(ANCHORS, on),
            _ => {}
        }
    }
    for ((layer, background), mut own) in shapes {
        own.sort_unstable();
        own.dedup();
        if own.is_empty() {
            continue;
        }
        let place = Place { background, ..Place::front(&layer) };
        if lock {
            steps.push((if on { "path.lockPath" } else { "path.unlockPath" }, at(here, &place, json!({"shapes": own}))));
            continue;
        }
        cx.run("view.setShapeHidden", at(here, &place, json!({"shapes": own, "hidden": !on})));
        if place == here.place() && !on {
            // What isn't seen is not selected.
            cx.change_tab(move |tab| {
                tab.selection.shapes.retain(|shape| !own.contains(shape));
                tab.selection.points.retain(|(shape, _)| !own.contains(shape));
            });
        }
    }
    as_one(cx, if lock { "Lock" } else { "Show Layers" }, steps);
}

/// ⌥ click: all the others of the same kind go on, or off when one of them is on.
pub(super) fn set_others(cx: &Cx<'_>, here: &Here<'_>, lines: &[Line<'_>], line: &Line<'_>, lock: bool) {
    let shape = matches!(line.key, Key::Shape(..));
    let adjustment = matches!(line.key, Key::Adjustment(..));
    let kind = |other: &Line<'_>| match other.key {
        Key::Shape(..) => shape && other.place() == line.place(),
        Key::Adjustment(..) => adjustment && other.place() == line.place(),
        Key::Layer(_) => !shape && !adjustment,
        _ => false,
    };
    let like = |other: &&Line<'_>| other.key != line.key && kind(other) && column(cx, here, other, lock).is_some();
    let others: Vec<&Line<'_>> = lines.iter().filter(like).collect();
    let on = others.iter().any(|other| column(cx, here, other, lock) == Some(true));
    set_column(cx, here, &others, lock, !on);
}

// ── Moving ──────────────────────────────────────────────────────────────────────────────────────

/// Puts shapes of one drawing into another, or elsewhere in their own: before the shape `at` counted from the back, or on top.
pub(super) fn put(cx: &Cx<'_>, here: &Here<'_>, from: Place, shapes: Vec<usize>, to: Place, at: Option<usize>, copies: bool) {
    let Some(layer) = here.layer(&from.layer).filter(|_| !shapes.is_empty()) else { return };
    if from == to && !copies {
        let count = layer.parts(from.side()).shapes.len();
        return reorder(cx, here, from, count, &shapes, at.unwrap_or(count));
    }
    let (source, target) = (from == here.place(), to == here.place());
    as_one(cx, if copies { "Copy to Layer" } else { "Move to Layer" }, carry(&here.glyph.name, (&from, &shapes), &to, at, copies));
    // What is selected names shapes by their places, which change.
    if source || target {
        cx.change_tab(|tab| tab.selection.clear());
    }
}

/// Copies shapes into another drawing and takes them out of their own unless they are to stay.
fn carry(glyph: &str, (from, shapes): (&Place, &[usize]), to: &Place, at: Option<usize>, copies: bool) -> Vec<Step> {
    let (side, to_side) = (from.side().as_str(), to.side().as_str());
    let mut params = json!({"glyph": glyph, "layer": from.layer, "side": side, "shapes": shapes, "to": to.layer, "toSide": to_side});
    if let (Some(at), Some(params)) = (at, params.as_object_mut()) {
        params.insert("at".to_owned(), json!(at));
    }
    let mut steps = vec![("layers.copyShapes", params)];
    if !copies {
        steps.push(("edit.delete", json!({"glyph": glyph, "layer": from.layer, "side": side, "shapes": shapes})));
    }
    steps
}

fn reorder(cx: &Cx<'_>, here: &Here<'_>, place: Place, count: usize, moved: &[usize], to: usize) {
    let stays = |at: &usize| !moved.contains(at);
    let mut order: Vec<usize> = (0..to.min(count)).filter(stays).collect();
    order.extend((0..count).filter(|at| moved.contains(at)));
    order.extend((to.min(count)..count).filter(stays));
    if order.iter().copied().eq(0..count) {
        return;
    }
    cx.run("glyph.setShapeOrder", at(here, &place, json!({"order": order})));
    if place != here.place() {
        return;
    }
    // The selection names shapes by their places, which have changed.
    cx.change_tab(move |tab| {
        let now = |old: usize| order.iter().position(|&at| at == old).unwrap_or(old);
        tab.selection.points = tab.selection.points.iter().map(|&(shape, node)| (now(shape), node)).collect();
        tab.selection.shapes = tab.selection.shapes.iter().map(|&shape| now(shape)).collect();
    });
}

/// The place a background dropped on `onto` gets: a master, or `None` for all of them.
fn behind<'h>(here: &'h Here<'_>, onto: Option<&Place>) -> Option<&'h str> {
    let layer = here.layer(&onto?.layer)?;
    (!layer.is_for_all_masters()).then_some(layer.master.as_str())
}

/// Whether a drop on `onto`, or below all rows, changes where the background `from` lies.
pub(super) fn carries(here: &Here<'_>, from: &Place, onto: Option<&Place>, copies: bool) -> bool {
    // What a drawing holds itself lies behind its master.
    let now = if from.background { here.layer(&from.layer).map(|layer| layer.master.as_str()) } else { behind(here, Some(from)) };
    copies || now != behind(here, onto)
}

/// Moves or copies a background and opens it where it lands, so that it is seen and marked. Gives the master it went
/// to, whose row is to be open.
pub(super) fn put_background(cx: &Cx<'_>, here: &Here<'_>, from: &Place, onto: Option<&Place>, copies: bool) -> Option<String> {
    if !carries(here, from, onto, copies) {
        return None;
    }
    let mut params = json!({"glyph": here.glyph.name, "layer": from.layer, "copy": copies});
    if let Some(map) = params.as_object_mut() {
        if from.background {
            map.insert("side".to_owned(), json!("background"));
        }
        match behind(here, onto) {
            Some(master) => map.insert("master".to_owned(), json!(master)),
            None => map.insert("allMasters".to_owned(), json!(true)),
        };
    }
    let to = behind(here, onto).map(str::to_owned);
    send_background(cx, here, params, to.clone().unwrap_or_else(|| here.master.to_owned()));
    to
}

/// The backgrounds of `master` as they are listed, the one it holds itself first.
pub(super) fn backgrounds_of(here: &Here<'_>, master: &str) -> Vec<Place> {
    let holds = here.layer(master).is_some_and(|layer| layer.info.background.as_ref().is_some_and(|held| !held.is_empty()));
    let held = holds.then(|| Place { background: true, ..Place::front(master) });
    let further = here.drawings(Sort::Background).filter(|layer| layer.master == master && !layer.is_for_all_masters());
    held.into_iter().chain(further.map(|layer| Place::front(&layer.id))).collect()
}

/// Moves the background `from` to the place `at` among those of its master, and opens it there.
pub(super) fn order_background(cx: &Cx<'_>, here: &Here<'_>, from: &Place, master: &str, at: usize) {
    let mut params = json!({"glyph": here.glyph.name, "layer": from.layer, "master": master, "at": at});
    if from.background
        && let Some(map) = params.as_object_mut()
    {
        map.insert("side".to_owned(), json!("background"));
    }
    send_background(cx, here, params, master.to_owned());
}

fn send_background(cx: &Cx<'_>, here: &Here<'_>, params: Value, master: String) {
    let field = editor::field_of(here);
    cx.work(move |session, desk, stand| {
        match session.execute("layers.moveBackground", &params) {
            Ok(done) => {
                stand.refused = None;
                if let Some(layer) = done.get("layer").and_then(Value::as_str) {
                    go(desk, stand, &master, &Place::front(layer));
                }
            }
            Err(error) => stand.refused = Some(Refused { field, words: plain(&error) }),
        }
        None
    });
}

pub(super) fn use_as_master(cx: &Cx<'_>, here: &Here<'_>, layer: &str) {
    cx.run("layers.useAsMaster", json!({"glyphs": [here.glyph.name], "layer": layer}));
}

// ── The foot and the menus ──────────────────────────────────────────────────────────────────────

/// Keeps a version of the master in hand, or one of every master the letter is drawn in.
pub(super) fn keep(cx: &Cx<'_>, here: &Here<'_>, every: bool) {
    let drawn = here.font.masters.iter().filter(|master| here.layer(&master.id).is_some() && (every || master.id == here.master));
    let steps = drawn.map(|master| ("layers.addBackupLayer", json!({"glyphs": [here.glyph.name], "master": master.id})));
    as_one(cx, "Keep Version", steps.collect());
}

/// One step for each master the letter is drawn in and has no color drawing for, so that the colors are in every weight.
pub(crate) fn color_steps(font: &Font, glyph: &Glyph) -> Vec<Step> {
    let lacks = |master: &str| !glyph.layers.iter().any(|own| own.master == master && own.info.attrs.full_color);
    (font.masters.iter())
        .filter(|master| glyph.layer(&master.id).is_some() && lacks(&master.id))
        .map(|master| ("layer.convertToColor", json!({"glyph": glyph.name, "layer": master.id, "add": true})))
        .collect()
}

pub(super) fn add_color(cx: &Cx<'_>, here: &Here<'_>) {
    let steps = color_steps(here.font, here.glyph);
    let (glyph, master) = (here.glyph.name.clone(), here.master.to_owned());
    add_and_open(cx, here, move |session| {
        session.execute("command.batch", &batch("Add Color Layer", &steps))?;
        let own = session.font()?.glyph(&glyph).and_then(|g| g.layers.iter().find(|l| l.master == master && l.info.attrs.full_color));
        Ok(json!({"layer": own.map(|l| l.id.clone())}))
    });
}

/// Whether there is nothing in the background that is worked on, so another one would be of no use.
pub(super) fn in_empty_background(here: &Here<'_>) -> bool {
    here.background && !here.mask && here.layer(here.open).is_none_or(|layer| layer.info.background.as_ref().is_none_or(|held| held.is_empty()))
}

/// Opens a new background. The first one of a drawing is the one it holds itself, which other apps know too.
pub(super) fn add_background(cx: &Cx<'_>, here: &Here<'_>) {
    let layer = here.layer(here.open).filter(|layer| !layer.is_background_layer()).or_else(|| here.layer(here.master));
    let held = layer.is_some_and(|layer| layer.info.background.as_ref().is_some_and(|held| !held.is_empty()));
    let further = here.drawings(Sort::Background).any(|layer| layer.master == here.master && !layer.is_for_all_masters());
    if let Some(layer) = layer.filter(|_| !held && !further) {
        let (master, place) = (here.master.to_owned(), Place { background: true, ..Place::front(&layer.id) });
        cx.desk(move |desk, stand| go(desk, stand, &master, &place));
        return;
    }
    let params = json!({"glyph": here.glyph.name, "master": here.master});
    add_and_open(cx, here, move |session| session.execute("layers.addDrawingLayer", &params));
}

/// Calculates a drawing from the others, or only its width. A version has no place of its own and takes its master's.
pub(super) fn calculate(cx: &Cx<'_>, mut of: Value, width: bool, version: bool) {
    if let Some(params) = of.as_object_mut() {
        if width {
            params.insert("metricsOnly".to_owned(), json!(true));
        }
        if version {
            params.insert("location".to_owned(), json!({}));
        }
    }
    cx.run("layers.reInterpolate", of);
}

/// What **−** takes away: the selection where its rows are marked, else the row that was clicked, else the drawing one works in.
pub(super) fn deletion(panel: &Layers, cx: &Cx<'_>, here: &Here<'_>) -> Option<Vec<(&'static str, Value)>> {
    let glyph = &here.glyph.name;
    let layers = |ids: Vec<&str>| Some(vec![("layers.delete", json!({"glyphs": [glyph], "layers": ids}))]);
    let selected = || {
        let selection = &cx.tab()?.selection;
        let (shapes, place) = (selected_shapes(cx, here), here.place());
        let mut params = json!({});
        let map = params.as_object_mut()?;
        if !shapes.is_empty() {
            map.insert("shapes".to_owned(), json!(shapes));
        }
        if !selection.anchors.is_empty() {
            map.insert("anchors".to_owned(), json!(selection.anchors));
        }
        if !selection.hints.is_empty() && here.place().side().is_outline() {
            map.insert("hints".to_owned(), json!(selection.hints));
        }
        (!map.is_empty()).then(|| vec![("edit.delete", at(here, &place, params))])
    };
    match &panel.picked {
        None | Some(Key::Shape(..) | Key::Attached(..) | Key::Anchor(..)) => {
            let open = || here.layer(here.open).filter(|layer| panel.picked.is_none() && !layer.is_master_layer());
            // The background that is edited, when nothing is selected in it.
            let background = || {
                let open = panel.picked.is_none() && here.background && !here.mask;
                open.then(|| vec![("path.clearBackground", json!({"glyph": glyph, "layer": here.open}))])
            };
            // The mask that is open.
            let mask = || {
                let image = Place { mask: false, ..here.place() };
                here.mask.then(|| vec![("image.deleteMask", at(here, &image, json!({})))])
            };
            selected().or_else(mask).or_else(background).or_else(|| layers(vec![open()?.id.as_str()]))
        }
        Some(Key::Layer(id)) => {
            // The drawing of a master goes with its master.
            let layer = here.layer(id).filter(|layer| !layer.is_master_layer());
            selected().filter(|_| here.place() == Place::front(id)).or_else(|| layers(vec![layer?.id.as_str()]))
        }
        Some(Key::Background(id)) => {
            let layer = here.layer(id).filter(|layer| layer.info.background.is_some() || (here.background && *id == here.open))?;
            selected()
                .filter(|_| *id == here.open && here.background && !here.mask)
                .or_else(|| Some(vec![("path.clearBackground", json!({"glyph": glyph, "layer": layer.id}))]))
        }
        Some(Key::Set(range)) if !range.is_empty() => {
            let own = here.glyph.layers.iter().filter(|layer| !layer.is_master_layer() && super::tree::range_of(here, layer) == *range);
            layers(own.map(|layer| layer.id.as_str()).collect()).filter(|_| here.glyph.layers.len() > 1)
        }
        Some(Key::Picture(place)) => {
            let layer = here.layer(&place.layer)?;
            let image = if place.background { layer.info.background.as_ref()?.image.as_ref()? } else { layer.info.image.as_ref()? };
            // A locked picture stays.
            (!image.locked).then(|| vec![("edit.delete", at(here, place, json!({"image": true})))])
        }
        Some(Key::Adjustment(place, id)) => Some(vec![("image.deleteAdjustment", at(here, place, json!({"adjustment": id})))]),
        Some(Key::Axis(axis)) => {
            // The drawings that are only for this axis go with it.
            let only = |layer: &&Layer| {
                let poles = &layer.info.attrs.smart_poles;
                !layer.is_master_layer() && !poles.is_empty() && poles.iter().all(|pole| pole.property == *axis)
            };
            let own: Vec<&str> = here.glyph.layers.iter().filter(only).map(|layer| layer.id.as_str()).collect();
            here.glyph.info.parts.iter().find(|part| part.name == *axis)?;
            let mut steps = vec![("smartGlyph.removeProperty", json!({"glyph": glyph, "property": axis}))];
            if !own.is_empty() {
                steps.extend(layers(own).unwrap_or_default());
            }
            Some(steps)
        }
        Some(Key::Set(_) | Key::Versions(_) | Key::Anchors(_)) => None,
    }
}

/// Why [`deletion`] finds nothing to delete, for the hint of the gray button.
pub(super) fn why_not(panel: &Layers, here: &Here<'_>) -> &'static str {
    match &panel.picked {
        Some(Key::Picture(_)) => "This picture is locked",
        Some(Key::Set(_) | Key::Versions(_) | Key::Anchors(_)) => "Select one of the rows under this heading to delete it",
        Some(Key::Background(_)) => "There is no background here yet",
        Some(Key::Layer(id)) if here.layer(id).is_some_and(|layer| layer.is_master_layer()) => {
            "A master's drawing can't be deleted: it goes with its master"
        }
        None if here.layer(here.open).is_some_and(|layer| layer.is_master_layer()) => "A master's drawing can't be deleted: it goes with its master",
        _ => "Select what to delete",
    }
}

pub(super) fn delete(panel: &mut Layers, cx: &Cx<'_>, here: &Here<'_>) {
    let Some(steps) = deletion(panel, cx, here) else { return };
    let selected = steps.iter().any(|(command, _)| *command == "edit.delete");
    if matches!(panel.picked, Some(Key::Adjustment(..))) {
        cx.desk(|_, stand| stand.adjustment = None);
    }
    let cleared = steps.iter().any(|(command, params)| *command == "path.clearBackground" && params["layer"] == here.open);
    let unmasked = here.mask && steps.iter().any(|(command, _)| *command == "image.deleteMask");
    as_one(cx, "Delete", steps);
    if unmasked {
        cx.change_tab(|tab| {
            tab.go_out();
        });
    }
    if cleared {
        leave_background(cx, here);
    }
    if selected {
        cx.change_tab(|tab| tab.selection.clear());
    }
    panel.picked = None;
}

/// Deletes the row `key`, whatever is selected.
pub(super) fn delete_row(panel: &mut Layers, cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>) {
    panel.picked = Some(line.key.clone());
    if let What::Drawing(layer, _) = &line.what {
        cx.run("layers.delete", json!({"glyphs": [here.glyph.name], "layers": [layer.id]}));
    } else if let What::Background(layer) = &line.what {
        cx.run("path.clearBackground", json!({"glyph": here.glyph.name, "layer": layer.id}));
        if layer.id == here.open {
            leave_background(cx, here);
        }
    } else {
        delete(panel, cx, here);
    }
    panel.picked = None;
}

/// The background that was edited is gone: the drawing in front of it is edited again.
fn leave_background(cx: &Cx<'_>, here: &Here<'_>) {
    if here.background {
        let (master, place) = (here.master.to_owned(), Place::front(here.open));
        cx.desk(move |desk, stand| go(desk, stand, &master, &place));
    }
}

/// Runs `add`, which is one step of Undo and names the new `layer` in its answer, and opens that drawing of the master in hand.
pub(super) fn add_and_open(cx: &Cx<'_>, here: &Here<'_>, add: impl FnOnce(&mut Session) -> glyphcraft_kit::engine::Result<Value> + Clone + 'static) {
    let (glyph, field) = (here.glyph.name.clone(), editor::field_of(here));
    cx.work(move |session, desk, stand| {
        let added = match add(session) {
            Ok(added) => added,
            Err(error) => {
                stand.refused = Some(Refused { field, words: plain(&error) });
                return None;
            }
        };
        stand.refused = None;
        let layer = added.get("layer").and_then(Value::as_str)?;
        let master = session.font().ok()?.glyph(&glyph)?.layers.iter().find(|own| own.id == layer)?.master.clone();
        go(desk, stand, &master, &Place::front(layer));
        None
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moving shapes between a master and its background, and undoing it, keeps every one of them.
    #[test]
    fn undo_brings_moved_shapes_back() {
        let mut session = Session::new();
        let run = |session: &mut Session, command: &str, params: Value| session.execute(command, &params).unwrap();
        run(&mut session, "file.new", json!({"glyphs": "none"}));
        run(&mut session, "glyph.newGlyph", json!({"name": "A"}));
        for x in [0, 100, 200] {
            run(&mut session, "path.addRectangle", json!({"glyph": "A", "x": x, "y": 0, "width": 50, "height": 50 + x}));
        }
        let layer = |session: &Session| session.font().unwrap().glyph("A").unwrap().layers.first().unwrap().clone();
        let before = layer(&session);
        let front = Place::front(&before.id);
        let back = Place { background: true, ..front.clone() };
        run(&mut session, "command.batch", batch("Move to Layer", &carry("A", (&front, &[0, 2]), &back, None, false)));
        let moved = layer(&session);
        assert_eq!((moved.shapes.len(), moved.parts(back.side()).shapes.len()), (1, 2));
        run(&mut session, "edit.undo", json!({}));
        assert_eq!(layer(&session), before, "one step brings all of it back");
        // A move that can't be finished changes nothing.
        run(&mut session, "path.lockPath", json!({"glyph": "A", "shapes": [1]}));
        let locked = layer(&session);
        let refused = session.execute("command.batch", &batch("Move to Layer", &carry("A", (&front, &[1]), &back, None, false)));
        assert!(refused.is_err(), "a locked shape stays");
        assert_eq!(layer(&session), locked);
    }

    /// Layers, +, Color gives every master the drawing, as one step of Undo, and until then the export names the letter.
    #[test]
    fn the_color_drawing_is_added_in_every_master() {
        let mut session = Session::new();
        let run = |session: &mut Session, command: &str, params: Value| session.execute(command, &params).unwrap();
        run(&mut session, "file.new", json!({"glyphs": "none"}));
        run(&mut session, "glyph.newGlyph", json!({"name": "A"}));
        run(&mut session, "font.master.add", json!({"name": "Bold"}));
        let colored = |session: &Session| {
            let glyph = session.font().unwrap().glyph("A").unwrap().clone();
            glyph.layers.iter().filter(|layer| layer.info.attrs.full_color).count()
        };
        let named = |session: &mut Session| {
            let found = session.query("file.exportFontsCheck", &json!({"static": [{}]})).unwrap();
            found["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("`A` has a color drawing in some masters only"))
        };
        let first = session.font().unwrap().masters.first().unwrap().id.clone();
        run(&mut session, "layer.convertToColor", json!({"glyph": "A", "layer": first, "add": true}));
        assert!(named(&mut session));
        run(&mut session, "edit.undo", json!({}));
        let font = session.font().unwrap();
        let steps = color_steps(font, font.glyph("A").unwrap());
        run(&mut session, "command.batch", batch("Add Color Layer", &steps));
        assert_eq!(colored(&session), 2);
        assert!(!named(&mut session));
        run(&mut session, "edit.undo", json!({}));
        assert_eq!(colored(&session), 0);
    }

    /// A copied color drawing goes into every master of every chosen glyph, as one step of Undo, and painted as it was.
    #[test]
    fn a_color_drawing_pasted_into_glyphs_is_in_every_master() {
        let mut session = Session::new();
        let run = |session: &mut Session, command: &str, params: Value| session.execute(command, &params).unwrap();
        run(&mut session, "file.new", json!({"glyphs": "none"}));
        for name in ["A", "B", "C"] {
            run(&mut session, "glyph.newGlyph", json!({"name": name}));
            run(&mut session, "path.addRectangle", json!({"glyph": name, "x": 0, "y": 0, "width": 50, "height": 50}));
        }
        run(&mut session, "font.master.add", json!({"name": "Bold"}));
        let first = session.font().unwrap().masters.first().unwrap().id.clone();
        let made = run(&mut session, "layer.convertToColor", json!({"glyph": "A", "layer": first, "add": true}));
        let layer = made["layer"].as_str().unwrap().to_owned();
        let copied = session.query("edit.copy", &json!({"glyph": "A", "layer": layer})).unwrap();
        let colors = |session: &Session, name: &str| {
            let glyph = session.font().unwrap().glyph(name).unwrap().clone();
            glyph.layers.iter().filter(|layer| layer.info.attrs.full_color).map(|layer| layer.shapes.len()).collect::<Vec<_>>()
        };
        let before = session.font().unwrap().glyph("B").unwrap().clone();
        run(&mut session, "edit.pasteColorDrawing", json!({"json": copied["json"], "glyphs": ["B", "C"]}));
        assert_eq!((colors(&session, "B"), colors(&session, "C")), (vec![1, 1], vec![1, 1]));
        run(&mut session, "edit.undo", json!({}));
        assert_eq!(*session.font().unwrap().glyph("B").unwrap(), before);
        assert!(colors(&session, "C").is_empty());
    }
}
