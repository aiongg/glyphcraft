//! 20.2.3 Path: the stroke and the mask of the selected shapes, and the stroke's width at selected nodes. Each value is one
//! step of Undo.

use std::collections::HashMap;

use egui::Id;
use glyphcraft_kit::controls::{check, icon_button};
use glyphcraft_kit::engine::model::nib::{self, Kind};
use glyphcraft_kit::engine::model::node_width::{self, Pen};
use glyphcraft_kit::engine::model::{Dimension, Family, Layer, Path, Shape, ShapeAttrs, width_points};
use glyphcraft_kit::{Cx, Now, Ui, Value, gap, json, size, way};
use glyphcraft_tools::node_facts::between_lines;
use glyphcraft_widgets::blocks::{Tabs, line as rule};
use glyphcraft_widgets::fields::Num;

use super::{shared, width};
use crate::head::{GAP, NUMBER, from_left, plain_row, row, sign};
use crate::layers::act::as_one;
use crate::target::with;

/// The width of one of several small pictures.
pub(super) const SEGMENT: f32 = 25.0;

/// The selected paths of the open letter.
pub struct Chosen<'a> {
    pub glyph: &'a str,
    pub layer: &'a Layer,
    /// The shapes of the side one works on, and that side.
    pub shapes: &'a [Shape],
    pub side: &'static str,
    /// The places of the paths among them.
    pub paths: Vec<usize>,
    /// The selected nodes: shape and node.
    pub nodes: Vec<(usize, usize)>,
    /// Each path is selected as a whole.
    pub whole: bool,
}

/// The names of the choices, their icons, the engine's words for them and the numbers a source stores them as.
const CAPS: [(&str, &str, &str, u8); 5] = [
    ("Flat", "cap-butt", "butt", 0),
    ("Square", "cap-square", "square", 2),
    ("Round", "cap-round", "round", 1),
    ("Round Inside", "cap-inset", "roundInset", 3),
    ("Level or Upright", "cap-aligned", "axisAligned", 4),
];
const CORNERS: [(&str, &str, &str, u8); 4] = [
    ("Pointed", "corner-sharp", "miter", 0),
    ("Cut Off", "corner-cut", "bevel", 2),
    ("Round", "corner-round", "round", 1),
    ("Round Inside", "cap-inset", "roundFull", 3),
];
const MASKS: [&str; 3] = ["Not a Mask", "Subtract", "Intersect"];
const MASK_ICONS: [&str; 3] = ["fill", "pf-subtract", "pf-intersect"];
/// Where the stroke lies, and the share of it to the right of the line, in percent.
const POSITIONS: [&str; 3] = ["Left of the Line", "On the Line", "Right of the Line"];
const POSITION_ICONS: [&str; 3] = ["stroke-left", "stroke-center", "stroke-right"];
const SHARES: [f64; 3] = [-100.0, 0.0, 100.0];

/// What a path is drawn with: name, icon, and the engine's word for it.
const TIPS: [(Kind, &str, &str, &str); 4] = [
    (Kind::Off, "No Stroke", "gone", ""),
    (Kind::Even, "Even Stroke", "tip-round", "even"),
    (Kind::Oval, "Oval Nib", "nib-oval", "oval"),
    (Kind::Flat, "Flat Nib", "nib-flat", "flat"),
];

/// How wide the strokes were that were selected last, by the ids of the masters: a new one begins so.
pub type Widths = HashMap<String, f64>;

type Read = fn(&ShapeAttrs) -> Option<u8>;
/// The ends of an open path: name, icon, the command's parameter, and where it is stored.
const ENDS: [(&str, &str, &str, Read); 2] =
    [("Start", "node-start", "capStart", |attrs| attrs.line_cap_start), ("End", "node-end", "capEnd", |attrs| attrs.line_cap_end)];

pub fn show(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>, last: &mut Widths) {
    let paths: Vec<&Path> = chosen.paths.iter().filter_map(|at| path(chosen.shapes, *at)).collect();
    let target = json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "shapes": chosen.paths});
    let set = |command: &'static str, more: Value| cx.run(command, with(target.clone(), more));
    if !chosen.whole {
        kinds(ui, cx, chosen);
    }
    remember(cx, chosen, last);
    stroke(ui, &paths, chosen.whole, last, &set, &|ui| add_point(ui, cx, chosen));
    widths(ui, cx, chosen);
    if !chosen.whole {
        return;
    }
    rule(ui);
    let version = cx.font().and_then(|font| font.source.glyphs_version).unwrap_or(3);
    let now = shared(paths.iter().map(|path| mask(&path.info.attrs, version)));
    match Tabs::new("Mask", &MASKS, now).icons(&MASK_ICONS).each(SEGMENT).show(ui) {
        Some(0) => set("path.setMask", json!({"mask": false})),
        Some(1) => set("path.setMask", json!({"mode": "subtract"})),
        Some(_) => set("path.setMask", json!({"mode": "intersect"})),
        None => {}
    }
}

/// Keeps the width of the selected stroke, in each master.
fn remember(cx: &Cx<'_>, chosen: &Chosen<'_>, last: &mut Widths) {
    let (Some(at), Some(glyph)) = (chosen.paths.first(), cx.font().and_then(|font| font.glyph(chosen.glyph))) else { return };
    for layer in glyph.layers.iter().filter(|layer| layer.id == layer.master) {
        let width = path(&layer.shapes, *at).filter(|path| Kind::of(&path.info.attrs) != Kind::Off);
        if let Some(width) = width.and_then(|path| path.info.attrs.stroke_width.as_ref()?.number())
            && last.get(&layer.master) != Some(&width)
        {
            last.insert(layer.master.clone(), width);
        }
    }
}

/// Without a stroke, an even one, an oval nib or a flat one, in every master that matches; then the angle of a nib.
fn tip(ui: &mut Ui, paths: &[&Path], now: Option<Kind>, last: &Widths, set: &dyn Fn(&'static str, Value)) {
    plain_row(ui, size::control(), |ui| {
        let pressed = now.and_then(|now| TIPS.iter().position(|tip| tip.0 == now));
        let tabs = Tabs::new("Stroke", &TIPS.map(|tip| tip.1), pressed).icons(&TIPS.map(|tip| tip.2)).each(SEGMENT).show(ui);
        match tabs.and_then(|at| TIPS.get(at)) {
            Some((Kind::Off, ..)) => set("path.setStroke", removed()),
            Some((.., word)) => set("path.setStroke", json!({"tip": word, "startWidths": last, "matchLayers": true})),
            None => {}
        }
        if paths.iter().all(|path| matches!(Kind::of(&path.info.attrs), Kind::Oval | Kind::Flat)) {
            sign(ui, "angle", "Angle", size::ICON);
            width::angle(ui, "Angle", Now::of(paths.iter().map(|path| Some(nib::stored(&path.info.attrs).angle))), &|angle| {
                set("path.setStroke", angle)
            });
        }
    });
}

/// What takes the stroke away, in every master that matches.
fn removed() -> Value {
    json!({"width": null, "matchLayers": true})
}

/// The kind of the selected nodes: none is pressed where they differ.
fn kinds(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
    let nodes: Vec<((usize, usize), usize)> = chosen
        .nodes
        .iter()
        .filter_map(|&(shape, node)| {
            let here = path(chosen.shapes, shape)?.nodes.get(node).filter(|node| node.on_curve())?;
            let kind = if here.is_super_smooth() { 2 } else { usize::from(here.smooth) };
            Some(((shape, node), kind))
        })
        .collect();
    if nodes.is_empty() {
        return;
    }
    const KINDS: [&str; 3] = ["Corner", "Smooth", "Super-smooth"];
    let now = shared(nodes.iter().map(|node| node.1));
    if let Some(kind) = Tabs::new("Node Type", &KINDS, now).icons(&["node-corner", "node-smooth", "node-star"]).each(SEGMENT).show(ui) {
        // Smooth between two straight lines: the node gets both handles. They go last, since they move the numbers of the nodes.
        let bare = |(shape, node): &(usize, usize)| kind == 1 && path(chosen.shapes, *shape).is_some_and(|path| between_lines(path, *node));
        let (bare, others): (Vec<_>, Vec<_>) = nodes.iter().map(|node| node.0).partition(bare);
        let of = |points: Vec<(usize, usize)>, more: Value| {
            with(json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "points": points}), more)
        };
        let to = if kind == 0 { "corner" } else { "smooth" };
        let mut steps = Vec::new();
        if !others.is_empty() {
            steps.push(("path.toggleNodeType", of(others, json!({"to": to, "superSmooth": kind == 2}))));
        }
        if !bare.is_empty() {
            steps.push(("path.convertNodes", of(bare, json!({"to": to, "matchLayers": true}))));
        }
        as_one(cx, "Smooth", steps);
    }
}

/// The button that puts a width point into the middle of the selected segment, else of the path.
fn add_point(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
    let [shape] = chosen.paths.as_slice() else { return };
    let Some(path) = path(chosen.shapes, *shape) else { return };
    if node_width::path_stroke(path).is_none() || !icon_button(ui, "width-add", "Add Width Point", true) {
        return;
    }
    let resolved = path.resolved();
    let chosen_node = |end: &usize| chosen.nodes.contains(&(*shape, *end));
    let selected = (!chosen.whole)
        .then(|| width_points::runs(&resolved))
        .and_then(|runs| runs.iter().find(|run| chosen_node(&run.start) && chosen_node(&run.end)).map(|run| (run.end, 0.5)));
    if let Some((end, at)) = selected.or_else(|| width_points::on_path(&resolved, 0.5)) {
        let params =
            json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "segment": [shape, end], "t": at, "matchLayers": true});
        cx.run("path.addPenPoint", params);
    }
}

fn stroke(ui: &mut Ui, paths: &[&Path], whole: bool, last: &Widths, set: &dyn Fn(&'static str, Value), add: &dyn Fn(&mut Ui)) {
    let number =
        |read: fn(&ShapeAttrs) -> &Option<Dimension>| Now::of(paths.iter().map(|path| read(&path.info.attrs).as_ref().and_then(Dimension::number)));
    let width = number(|attrs| &attrs.stroke_width);
    let height = number(|attrs| &attrs.stroke_height);
    let kind = shared(paths.iter().map(|path| Kind::of(&path.info.attrs)));
    tip(ui, paths, kind, last, set);
    if kind == Some(Kind::Off) {
        return;
    }
    row(ui, "stroke-width", "Stroke", |ui| {
        if let Some(new) = field("Stroke Width", width).held(ui.min_rect()).entered(ui, NUMBER) {
            set("path.setStroke", new.filter(|new| *new > 0.0).map_or_else(removed, |new| json!({"width": new})));
        }
        // Without a height of its own the pen is as high as it is wide.
        let (height, follows) = if height == Now::One(None) { (width, width.one().is_some()) } else { (height, false) };
        // Its icon takes a part of the width, and a range needs the whole.
        let room = if height.several().is_some() { NUMBER + size::ICON + gap::xs() } else { NUMBER };
        if let Some(new) = field("Stroke Height", height).icon("heights").follows(follows).entered(ui, room) {
            set("path.setStroke", json!({"height": new}));
        }
        add(ui);
    });
    // A flat nib makes the ends and the corners, and lies on the line.
    if kind != Some(Kind::Flat) {
        shape(ui, paths, whole, set);
    }
    if whole && paths.iter().any(|path| path.closed) {
        let fill = paths.iter().all(|path| path.info.attrs.fill);
        if let Some(on) = check(ui, "Fill", fill) {
            set("path.setStroke", json!({"fill": on}));
        }
    }
}

/// Where the stroke lies, and its ends and corners.
fn shape(ui: &mut Ui, paths: &[&Path], whole: bool, set: &dyn Fn(&'static str, Value)) {
    // The share of the stroke to the right of the line, from −100 (all left of it) to 100.
    let position = Now::of(paths.iter().map(|path| Some(path.info.attrs.stroke_pos.as_ref().and_then(Dimension::number).unwrap_or(0.0) * 100.0)));
    plain_row(ui, size::control(), |ui| {
        let now = position.one().and_then(|now| SHARES.iter().position(|share| (share - now).abs() < 0.5));
        let tabs = Tabs::new("Position", &POSITIONS, now).icons(&POSITION_ICONS).each(SEGMENT);
        if let Some(share) = way::as_it_is(|| tabs.show(ui)).and_then(|at| SHARES.get(at)) {
            set("path.setStroke", json!({"position": share}));
        }
        if let Some(new) = Num::now("Position", position).decimals(0).unit("%").by_unit().between(-100.0, 100.0).tip("Position").show(ui, NUMBER) {
            set("path.setStroke", json!({"position": new.clamp(-100.0, 100.0)}));
        }
    });
    if !whole {
        return;
    }
    if paths.iter().any(|path| !path.closed) {
        for (name, icon, key, read) in ENDS {
            let now = shared(paths.iter().map(|path| read(&path.info.attrs).unwrap_or(0)));
            let now = now.map(|code| CAPS.iter().position(|cap| cap.3 == code).unwrap_or(0));
            row(ui, icon, name, |ui| {
                let picked = Tabs::new(name, &CAPS.map(|cap| cap.0), now).icons(&CAPS.map(|cap| cap.1)).each(SEGMENT).show(ui);
                if let Some(cap) = picked.and_then(|at| CAPS.get(at)) {
                    set("path.setStroke", json!({ key: cap.2 }));
                }
            });
        }
    }
    let now = shared(paths.iter().map(|path| path.info.attrs.line_join.unwrap_or(0)));
    let now = now.map(|code| CORNERS.iter().position(|corner| corner.3 == code).unwrap_or(0));
    // The fourth is offered only where a path has it already.
    let shown = if now == Some(3) { 4 } else { 3 };
    let names: Vec<&str> = CORNERS.iter().take(shown).map(|corner| corner.0).collect();
    let icons: Vec<&str> = CORNERS.iter().take(shown).map(|corner| corner.1).collect();
    if let Some(corner) = Tabs::new("Corners", &names, now).icons(&icons).each(SEGMENT).show(ui).and_then(|at| CORNERS.get(at)) {
        set("path.setStroke", json!({"join": corner.2}));
    }
}

/// The stroke's width, angle and rates at the selected nodes, for those on a path with a stroke.
fn widths(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
    let nodes: Vec<((usize, usize), [f64; 2], Pen, bool)> = chosen
        .nodes
        .iter()
        .filter_map(|&(shape, node)| {
            let path = path(chosen.shapes, shape)?;
            let (width, position) = node_width::path_stroke(path)?;
            let here = path.nodes.get(node).filter(|node| node.on_curve())?;
            let pen = node_width::pen(here);
            let own = node_width::get(here).is_some() || pen.is_some();
            Some(((shape, node), node_width::resolved(here, width, position), pen.unwrap_or_default(), own))
        })
        .collect();
    let own = nodes.iter().any(|node| node.3);
    // Of a whole path the widths of its nodes show only where they are not the path's.
    if nodes.is_empty() || (chosen.whole && !own) {
        return;
    }
    rule(ui);
    let points: Vec<(usize, usize)> = nodes.iter().map(|node| node.0).collect();
    let id = Id::new(("node width sides", chosen.glyph, &points));
    let target = json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "points": points});
    let set = |more: Value| cx.run("path.setNodeWidths", with(target.clone(), more));
    let side = |side: usize| Now::of(nodes.iter().map(|node| node.1.get(side).copied()));
    width::width(ui, id, [side(0), side(1)], &set, |ui| {
        if own && icon_button(ui, "reset", "Use the Path’s Width", true) {
            set(json!({"clear": true}));
        }
    });
    row(ui, "angle", "Angle Here", |ui| width::angle(ui, "Angle Here", Now::of(nodes.iter().map(|node| Some(node.2.angle))), &set));
    let rate = |at: usize| Now::of(nodes.iter().map(|node| node.2.rates.get(at).copied()));
    width::rates(ui, [rate(0), rate(1)], &set);
}

/// The width left and right of the line at one place; gives the side that was changed. Two buttons have room after them.
pub(super) fn sides(ui: &mut Ui, now: [Now; 2]) -> Option<(&'static str, f64)> {
    let mut changed = None;
    // The lock and one more button come after them.
    let room = ((ui.available_width() - 2.0 * size::control() - 5.0 * GAP) / 2.0 - size::ICON).clamp(size::control(), NUMBER);
    let [left, right] = now;
    for (icon, name, key, value) in from_left([("stroke-left", "Left Here", "left", left), ("stroke-right", "Right Here", "right", right)]) {
        let sign = sign(ui, icon, name, size::ICON);
        if let Some(new) = Num::now(name, value).decimals(1).held(sign).between(0.0, f64::MAX).tip(name).show(ui, room) {
            changed = Some((key, new.max(0.0)));
        }
    }
    changed
}

/// A field for a size: empty without one.
fn field(name: &'static str, now: Now) -> Num<'static> {
    Num::now(name, now).between(0.0, f64::MAX).tip(name)
}

pub(super) fn path(shapes: &[Shape], at: usize) -> Option<&Path> {
    match shapes.get(at) {
        Some(Shape::Path(path)) => Some(path),
        _ => None,
    }
}

/// The place in [`MASKS`] of what the shape does: a source of format 4 stores 2 for an intersecting mask.
fn mask(attrs: &ShapeAttrs, version: u32) -> usize {
    let Some(code) = attrs.mask.filter(|code| *code != 0) else { return 0 };
    match attrs.extra.get(Family::Native, "maskMode").and_then(|mode| mode.as_str()) {
        Some("intersect") => 2,
        Some("subtract") => 1,
        _ if code == 2 && version >= 4 => 2,
        _ => 1,
    }
}
