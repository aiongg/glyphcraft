//! The shapes of the drawing one works in, the front one on top, and the corner components, cap components and brushes on its paths.

use egui::{Rect, pos2, vec2};
use glyphcraft_kit::controls::{fresh, list_row, words};
use glyphcraft_kit::engine::model::attach::{is_brush, is_cap, is_segment};
use glyphcraft_kit::engine::model::corner::is_corner;
use glyphcraft_kit::engine::model::{Layer, Shape};
use glyphcraft_kit::{Cx, Look, Ui, gap, icons, json, size};
use glyphcraft_widgets::shape_menu::{ShapeMenu, What, set_hidden};

use super::{Here, Target, row_icon};
use crate::picture;

/// The most shapes that get a row: a traced letter can have thousands.
const MOST: usize = 500;

/// What a row shows of a shape.
struct Seen {
    name: String,
    icon: &'static str,
    locked: bool,
    mask: bool,
}

fn seen(index: usize, shape: &Shape) -> Seen {
    let (name, icon, locked, mask) = match shape {
        Shape::Path(path) => (format!("Path {}", index.saturating_add(1)), "path", path.info.locked, path.info.attrs.mask.is_some()),
        Shape::Component(part) => (part.glyph.clone(), "part", part.info.locked, part.info.attrs.mask.is_some()),
        Shape::Image(image) => ("Picture".to_owned(), "picture", image.locked, false),
        Shape::Raw(_) => ("Other Shape".to_owned(), "shapes", false, false),
    };
    Seen { name, icon, locked, mask }
}

/// Whether the shape `index` with `nodes` nodes is selected.
fn selected(selection_shapes: bool, points: impl Fn(usize) -> bool, nodes: usize) -> bool {
    selection_shapes || (nodes > 0 && (0..nodes).all(points))
}

pub(super) fn show(ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, dragged: &mut Option<usize>, menu: &ShapeMenu, picked: &mut Option<Target>) {
    let Some(layer) = here.layer(here.open) else { return };
    // The rows from the top: the last shape of the drawing lies in front.
    let shown: Vec<usize> = (0..layer.shapes.len()).rev().take(MOST).collect();
    let mut rows: Vec<Rect> = Vec::with_capacity(shown.len());
    let mut dropped = false;
    for &index in &shown {
        let Some(shape) = layer.shapes.get(index) else { continue };
        let response = row(ui, cx, here, layer, index, &seen(index, shape));
        menu.show(ui, cx, &response, What::Shape(index));
        rows.push(response.rect);
        if response.clicked() && *picked == Some(Target::Picture) {
            *picked = None;
        }
        if response.drag_started() {
            *dragged = Some(index);
        }
        dropped |= response.drag_stopped();
    }
    if let Some(image) = &layer.info.image {
        placed(ui, cx, here, image.locked, menu, picked);
    }
    attachments(ui, cx, layer, menu);
    let Some(from) = *dragged else { return };
    let Some((pointer, top)) = ui.input(|input| input.pointer.latest_pos()).zip(rows.first().copied()) else { return };
    let was = shown.iter().position(|&index| index == from);
    let to = rows.iter().filter(|row| row.center().y < pointer.y).count();
    // Before itself and before its neighbor is where it already stands.
    let moves = was.is_some_and(|was| to != was && to != was.saturating_add(1));
    if moves && !dropped {
        let y = rows.get(to).map_or_else(|| rows.last().map_or(0.0, |row| row.bottom()), |row| row.top());
        ui.painter().hline(top.x_range(), y, egui::Stroke::new(2.0, Look::of(ui).hold));
    }
    if dropped {
        *dragged = None;
        if moves && let Some(was) = was {
            // With ⌥ in every master that matches this one.
            let every = ui.input(|input| input.modifiers.alt);
            reorder(cx, here, layer.shapes.len(), (from, was, to), every);
        }
    } else if !ui.input(|input| input.pointer.any_down()) {
        *dragged = None;
    }
}

/// Puts the shape `from`, shown in row `was`, before the row `to`: in this master, with `every` in all that match it.
fn reorder(cx: &Cx<'_>, here: &Here<'_>, count: usize, (from, was, to): (usize, usize, usize), every: bool) {
    let mut front_first: Vec<usize> = (0..count).rev().collect();
    if was >= front_first.len() {
        return;
    }
    front_first.remove(was);
    let to = if to > was { to.saturating_sub(1) } else { to };
    front_first.insert(to.min(front_first.len()), from);
    let order: Vec<usize> = front_first.into_iter().rev().collect();
    cx.run("glyph.setShapeOrder", json!({"glyph": here.glyph.name, "layer": here.open, "order": order, "matchLayers": every}));
    // The selection names shapes by their places, which have changed.
    cx.change_tab(move |tab| {
        let moved = |old: usize| order.iter().position(|&at| at == old).unwrap_or(old);
        tab.selection.points = tab.selection.points.iter().map(|&(shape, node)| (moved(shape), node)).collect();
        tab.selection.shapes = tab.selection.shapes.iter().map(|&shape| moved(shape)).collect();
    });
}

fn row(ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, layer: &Layer, index: usize, seen: &Seen) -> egui::Response {
    // A path is selected by its nodes, as with the Select tool.
    let nodes = match layer.shapes.get(index) {
        Some(Shape::Path(path)) => path.nodes.len(),
        _ => 0,
    };
    let chosen =
        cx.tab().is_some_and(|tab| selected(tab.selection.shapes.contains(&index), |node| tab.selection.points.contains(&(index, node)), nodes));
    let (rect, response) = list_row(ui, ("shape", index), chosen, picture::ROW);
    let look = Look::of(ui);
    let square = vec2(size::ICON, rect.height());
    // The shape in ink over the rest of the letter; what has no outline of its own gets an icon.
    let outline = match layer.shapes.get(index) {
        Some(Shape::Path(path)) => path.to_bez().ok().map(std::sync::Arc::new),
        Some(Shape::Component(part)) => cx.doc().and_then(|doc| cx.letters.outline(doc, &part.glyph, here.master)),
        _ => None,
    };
    let picture_box = picture::frame(ui, rect);
    match &outline {
        Some(outline) if ui.is_rect_visible(picture_box) => {
            picture::paint_glyph(ui, cx, picture_box, layer.width, &here.glyph.name, here.open, look.edge);
            let ink = if cx.desk.hidden.contains(&layer.shapes.get(index).map(Shape::id).unwrap_or_default()) { look.quiet } else { look.ink };
            picture::paint(ui, picture_box, here.font.units_per_em, layer.width, outline, ink);
        }
        Some(_) => {}
        None => icons::paint(ui.painter(), picture_box.center(), seen.icon, size::ICON, look.quiet),
    }
    let lock = Rect::from_min_size(pos2(rect.right() - size::ICON, rect.top()), square);
    // Hiding is for the eye alone: a hidden shape is exported as before.
    let sight = lock.translate(vec2(-size::ICON - gap::XS, 0.0));
    let mut right = sight.left() - gap::XS;
    if seen.mask {
        let mask = Rect::from_min_size(pos2(right - size::ICON, rect.top()), square);
        icons::paint(ui.painter(), mask.center(), "cut-shape", size::ICON, look.quiet);
        right = mask.left() - gap::XS;
    }
    let mut left = picture_box.right() + gap::S;
    if matches!(layer.shapes.get(index), Some(Shape::Component(_))) {
        let sign = Rect::from_min_size(pos2(left, rect.top()), square);
        icons::paint(ui.painter(), sign.center(), seen.icon, size::ICON, look.quiet);
        left = sign.right() + gap::XS;
    }
    let text = Rect::from_min_max(pos2(left, rect.top()), pos2(right, rect.bottom()));
    words(ui, text, &seen.name, look.text);
    let set_lock = |on: bool| {
        let command = if on { "path.lockPath" } else { "path.unlockPath" };
        cx.run(command, json!({"glyph": here.glyph.name, "layer": here.open, "shapes": [index]}));
    };
    let lockable = matches!(layer.shapes.get(index), Some(Shape::Path(_) | Shape::Component(_)));
    // An open lock shows only under the pointer.
    if lockable && (seen.locked || ui.rect_contains_pointer(response.rect)) {
        let (icon, tip, colour) = if seen.locked { ("lock", "Unlock", look.text) } else { ("lock-open", "Lock", look.quiet) };
        if row_icon(ui, lock, index, icon, tip, colour) {
            set_lock(!seen.locked);
        }
    }
    let id = layer.shapes.get(index).map(Shape::id).unwrap_or_default();
    let hidden = cx.desk.hidden.contains(&id);
    if hidden || ui.rect_contains_pointer(response.rect) {
        let (icon, tip, colour) = if hidden { ("eye-off", "Show", look.text) } else { ("eye", "Hide", look.quiet) };
        if row_icon(ui, sight, index, icon, tip, colour) {
            set_hidden(cx, index, !hidden);
        }
    }
    if !hidden && response.clicked() && fresh(ui) {
        let more = ui.input(|input| input.modifiers.shift || input.modifiers.command);
        cx.change_tab(move |tab| {
            let had = selected(tab.selection.shapes.contains(&index), |node| tab.selection.points.contains(&(index, node)), nodes);
            if !more {
                tab.selection.clear();
            }
            if more && had {
                tab.selection.shapes.remove(&index);
                tab.selection.points.retain(|&(shape, _)| shape != index);
            } else if nodes > 0 {
                tab.selection.points.extend((0..nodes).map(|node| (index, node)));
            } else {
                tab.selection.shapes.insert(index);
            }
        });
    }
    response
}

/// The picture placed in the drawing (Glyph › Add Image). It lies behind the shapes and is not one of them.
fn placed(ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>, locked: bool, menu: &ShapeMenu, picked: &mut Option<Target>) {
    let (rect, response) = list_row(ui, "placed picture", *picked == Some(Target::Picture), picture::ROW);
    let look = Look::of(ui);
    let frame = picture::frame(ui, rect);
    icons::paint(ui.painter(), frame.center(), "picture", size::ICON, look.quiet);
    let lock = Rect::from_min_size(pos2(rect.right() - size::ICON, rect.top()), vec2(size::ICON, rect.height()));
    let text = Rect::from_min_max(pos2(frame.right() + gap::S, rect.top()), pos2(lock.left() - gap::XS, rect.bottom()));
    words(ui, text, "Picture", look.text);
    if locked || ui.rect_contains_pointer(response.rect) {
        let (icon, tip, colour) = if locked { ("lock", "Unlock", look.text) } else { ("lock-open", "Lock", look.quiet) };
        if row_icon(ui, lock, "placed picture", icon, tip, colour) {
            let command = if locked { "image.unlock" } else { "image.lock" };
            cx.run(command, json!({"glyph": here.glyph.name, "layer": here.open}));
        }
    }
    menu.show(ui, cx, &response, What::Picture);
    if response.clicked() && fresh(ui) {
        *picked = Some(Target::Picture);
        cx.change_tab(|tab| tab.selection.clear());
    }
}

/// The corner components, cap components and brushes: each sits on a path, so it has no place of its own among the shapes.
fn attachments(ui: &mut Ui, cx: &Cx<'_>, layer: &Layer, menu: &ShapeMenu) {
    for (index, hint) in layer.info.hints.iter().enumerate().take(MOST) {
        let kind = if is_corner(hint) {
            "Corner Component"
        } else if is_cap(hint) {
            "Cap Component"
        } else if is_brush(hint) {
            "Brush"
        } else if is_segment(hint) {
            "Segment"
        } else {
            continue;
        };
        let part = hint.value.as_dict().and_then(|entries| entries.get("name")).and_then(|name| name.as_str()).unwrap_or("");
        let chosen = cx.tab().is_some_and(|tab| tab.selection.hints.contains(&index));
        let (rect, response) = list_row(ui, ("hint", index), chosen, size::CONTROL);
        let look = Look::of(ui);
        let square = vec2(size::ICON, rect.height());
        icons::paint(ui.painter(), Rect::from_min_size(rect.min, square).center(), "corner", size::ICON, look.quiet);
        words(ui, rect.with_min_x(rect.left() + size::ICON + gap::S), &format!("{kind} {part}"), look.text);
        menu.show(ui, cx, &response, What::Attachment(index));
        if response.clicked() {
            cx.change_tab(move |tab| {
                tab.selection.clear();
                tab.selection.hints.insert(index);
            });
        }
    }
}
