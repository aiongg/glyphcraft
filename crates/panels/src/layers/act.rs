//! What a click, a drag or a button in Layers does. The font is changed by engine commands only, each act one step of Undo.

use std::collections::BTreeMap;

use egui::Modifiers;
use glyphcraft_kit::engine::model::{Layer, Shape};
use glyphcraft_kit::engine::{BaseSession, Session};
use glyphcraft_kit::state::{Desk, Drawing, Front, Refused, Stand};
use glyphcraft_kit::{Cx, Value, json, plain};
use glyphcraft_tools::Selection;

use super::tree::{Key, Line, Place, Sort, What};
use super::{Here, Layers, editor};

const BACKGROUND: &str = "view.show-background";
const ANCHORS: &str = "view.show-anchors";

/// `params` with the glyph, the layer and the side of `place`.
fn at(here: &Here<'_>, place: &Place, mut params: Value) -> Value {
    if let Some(map) = params.as_object_mut() {
        map.insert("glyph".to_owned(), json!(here.glyph.name));
        map.insert("layer".to_owned(), json!(place.layer));
        if place.background {
            map.insert("side".to_owned(), json!("background"));
        }
    }
    params
}

/// Runs the commands as one step of Undo.
fn as_one(cx: &Cx<'_>, label: &'static str, mut steps: Vec<(&'static str, Value)>) {
    if steps.len() < 2 {
        if let Some((command, params)) = steps.pop() {
            cx.run(command, params);
        }
        return;
    }
    cx.work(move |session, _, _| {
        let done = session.one_step(label, |session| steps.iter().try_for_each(|(command, params)| session.execute(command, params).map(|_| ())));
        done.err().map(|error| plain(&error))
    });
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
        tab.open_drawing(Drawing { layer, background: place.background });
    }
}

/// Changes the selection in `place`, which is opened first.
fn select_in(cx: &Cx<'_>, here: &Here<'_>, place: &Place, change: impl FnOnce(&mut Selection) + 'static) {
    if *place == here.place() {
        cx.change_tab(move |tab| change(&mut tab.selection));
        return;
    }
    let Some(master) = here.layer(&place.layer).map(|layer| layer.master.clone()) else { return };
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
    match (&line.key, &line.what) {
        (Key::Layer(master), What::Master(..)) => {
            let master = master.clone();
            cx.desk(move |desk, stand| go(desk, stand, &master, &Place::front(&master)));
        }
        (Key::Layer(_) | Key::Background(_), What::Drawing(layer, _) | What::Background(layer)) => {
            let (Some(place), master) = (line.place(), layer.master.clone()) else { return };
            cx.desk(move |desk, stand| go(desk, stand, &master, &place));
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
        (Key::Picture(place), _) => select_in(cx, here, place, Selection::clear),
        _ => {}
    }
}

// ── The eye and the lock ────────────────────────────────────────────────────────────────────────

/// Whether a drawing is seen on the canvas: the one that is worked on, or behind it.
fn layer_seen(cx: &Cx<'_>, here: &Here<'_>, layer: &Layer) -> bool {
    layer.id == here.open || if layer.is_master_layer() { cx.desk.compared.contains(&layer.id) } else { layer.info.visible }
}

fn place_seen(cx: &Cx<'_>, here: &Here<'_>, place: &Place) -> bool {
    let current = place.layer == here.open;
    if place.background {
        current && (here.background || cx.is_on(BACKGROUND))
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
            // The lock of a drawing is that of all its shapes.
            What::Master(_, Some(layer)) | What::Drawing(layer, _) | What::Background(layer) => {
                let mut locks = layer.parts(line.place()?.side()).shapes.iter().filter_map(is_locked).peekable();
                locks.peek()?;
                Some(locks.all(|locked| locked))
            }
            _ => None,
        };
    }
    match &line.what {
        What::Shape(shape) => {
            let place = line.place().filter(|place| !place.background && place_seen(cx, here, place));
            place.map(|_| !cx.desk.hidden.contains(&shape.id()))
        }
        What::Master(_, Some(layer)) | What::Drawing(layer, _) => (layer.id != here.open).then(|| layer_seen(cx, here, layer)),
        What::Background(layer) => (layer.id == here.open && !here.background).then(|| cx.is_on(BACKGROUND)),
        What::Anchors => (line.place() == Some(here.place())).then(|| cx.is_on(ANCHORS)),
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
            (_, What::Master(_, Some(layer)) | What::Drawing(layer, _) | What::Background(layer)) if lock => {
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
        let place = Place { layer, background };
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
    let like = |other: &&Line<'_>| {
        other.key != line.key
            && if shape { matches!(other.key, Key::Shape(..)) && other.place() == line.place() } else { matches!(other.key, Key::Layer(_)) }
            && column(cx, here, other, lock).is_some()
    };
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
    let (glyph, source, target) = (here.glyph.name.clone(), from == here.place(), to == here.place());
    let label = if copies { "Copy to Layer" } else { "Move to Layer" };
    cx.work(move |session, _, _| match session.one_step(label, |session| carry(session, &glyph, (&from, &shapes), &to, at, copies)) {
        Ok(_) => None,
        Err(error) => Some(plain(&error)),
    });
    // What is selected names shapes by their places, which change.
    if source || target {
        cx.change_tab(|tab| tab.selection.clear());
    }
}

/// Copies shapes into another drawing and takes them out of their own unless they are to stay.
fn carry(
    session: &mut BaseSession,
    glyph: &str,
    (from, shapes): (&Place, &[usize]),
    to: &Place,
    at: Option<usize>,
    copies: bool,
) -> glyphcraft_kit::engine::Result<()> {
    let mut params = json!({
        "glyph": glyph, "layer": from.layer, "side": from.side().as_str(), "shapes": shapes, "to": to.layer, "toSide": to.side().as_str(),
    });
    if let (Some(at), Some(params)) = (at, params.as_object_mut()) {
        params.insert("at".to_owned(), json!(at));
    }
    session.execute("layers.copyShapes", &params)?;
    if !copies {
        session.execute("edit.delete", &json!({"glyph": glyph, "layer": from.layer, "side": from.side().as_str(), "shapes": shapes}))?;
    }
    Ok(())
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

pub(super) fn add_color(cx: &Cx<'_>, here: &Here<'_>) {
    let params = json!({"glyph": here.glyph.name, "layer": here.master, "add": true});
    add_and_open(cx, here, move |session| session.execute("layer.convertToColor", &params));
}

/// Works on the background of the drawing in hand.
pub(super) fn open_background(cx: &Cx<'_>, here: &Here<'_>) {
    let (master, place) = (here.master.to_owned(), Place { layer: here.open.to_owned(), background: true });
    cx.desk(move |desk, stand| go(desk, stand, &master, &place));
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
        if !selection.hints.is_empty() && !here.background {
            map.insert("hints".to_owned(), json!(selection.hints));
        }
        (!map.is_empty()).then(|| vec![("edit.delete", at(here, &place, params))])
    };
    match &panel.picked {
        None | Some(Key::Shape(..) | Key::Attached(..) | Key::Anchor(..)) => {
            let open = || here.layer(here.open).filter(|layer| panel.picked.is_none() && !layer.is_master_layer());
            selected().or_else(|| layers(vec![open()?.id.as_str()]))
        }
        Some(Key::Layer(id)) => {
            // The drawing of a master goes with its master.
            let layer = here.layer(id).filter(|layer| !layer.is_master_layer());
            selected().filter(|_| *id == here.open).or_else(|| layers(vec![layer?.id.as_str()]))
        }
        Some(Key::Background(id)) => {
            let layer = here.layer(id).filter(|layer| layer.info.background.is_some())?;
            selected().filter(|_| *id == here.open).or_else(|| Some(vec![("path.clearBackground", json!({"glyph": glyph, "layer": layer.id}))]))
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

pub(super) fn delete(panel: &mut Layers, cx: &Cx<'_>, here: &Here<'_>) {
    let Some(steps) = deletion(panel, cx, here) else { return };
    let selected = steps.iter().any(|(command, _)| *command == "edit.delete");
    as_one(cx, "Delete", steps);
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
    } else {
        delete(panel, cx, here);
    }
    panel.picked = None;
}

/// Runs `add`, which is one step of Undo and names the new `layer` in its answer, and opens that drawing of the master in hand.
pub(super) fn add_and_open(cx: &Cx<'_>, here: &Here<'_>, add: impl FnOnce(&mut Session) -> glyphcraft_kit::engine::Result<Value> + 'static) {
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

/// Whether `rows` may offer to keep a drawing's own numbers: a version or a drawing between masters has them.
pub(super) fn can_calculate(here: &Here<'_>, sort: Sort) -> bool {
    here.font.masters.len() > 1 && matches!(sort, Sort::Version | Sort::Between | Sort::Alternate)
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
        session.one_step("Move to Layer", |session| carry(session, "A", (&front, &[0, 2]), &back, None, false)).unwrap();
        let moved = layer(&session);
        assert_eq!((moved.shapes.len(), moved.parts(back.side()).shapes.len()), (1, 2));
        run(&mut session, "edit.undo", json!({}));
        assert_eq!(layer(&session), before, "one step brings all of it back");
        // A move that can't be finished changes nothing.
        run(&mut session, "path.lockPath", json!({"glyph": "A", "shapes": [1]}));
        let locked = layer(&session);
        if session.one_step("Move to Layer", |session| carry(session, "A", (&front, &[1]), &back, None, false)).is_err() {
            assert_eq!(layer(&session), locked);
        }
    }
}
