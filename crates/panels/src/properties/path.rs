//! 20.2.3 Path: the stroke and the mask of the selected shapes, and the stroke's width at selected nodes. Each value is one
//! step of Undo.

use glyphcraft_kit::controls::{check, icon_button};
use glyphcraft_kit::engine::model::{Dimension, Family, Layer, Path, Shape, ShapeAttrs, node_width};
use glyphcraft_kit::{Cx, Ui, Value, json, size};
use glyphcraft_widgets::blocks::{Tabs, line as rule};
use glyphcraft_widgets::fields::{Line, Num};

use super::shared;
use crate::head::{GAP, NUMBER, plain_row, row, sign};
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

type Read = fn(&ShapeAttrs) -> Option<u8>;
/// The ends of an open path: name, icon, the command's parameter, and where it is stored.
const ENDS: [(&str, &str, &str, Read); 2] =
    [("Start", "node-start", "capStart", |attrs| attrs.line_cap_start), ("End", "node-end", "capEnd", |attrs| attrs.line_cap_end)];

pub fn show(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
    let paths: Vec<&Path> = chosen.paths.iter().filter_map(|at| path(chosen.shapes, *at)).collect();
    let target = json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "shapes": chosen.paths});
    let set = |command: &'static str, more: Value| cx.run(command, with(target.clone(), more));
    stroke(ui, &paths, chosen.whole, &set);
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

/// The field of shapes without a stroke: a number gives them one.
fn no_stroke(ui: &mut Ui, set: &dyn Fn(&'static str, Value)) {
    row(ui, "stroke-width", "Stroke Width", |ui| {
        let width = ui.available_width();
        if let Some(words) = Line::new("Stroke Width", Some("")).gray("No stroke").show(ui, width)
            && let Ok(new) = words.trim().replace(',', ".").parse::<f64>()
            && new > 0.0
            && new.is_finite()
        {
            set("path.setStroke", json!({"width": new}));
        }
    });
}

fn stroke(ui: &mut Ui, paths: &[&Path], whole: bool, set: &dyn Fn(&'static str, Value)) {
    let number =
        |read: fn(&ShapeAttrs) -> &Option<Dimension>| shared(paths.iter().map(|path| read(&path.info.attrs).as_ref().and_then(Dimension::number)));
    let width = number(|attrs| &attrs.stroke_width);
    let height = number(|attrs| &attrs.stroke_height);
    if paths.iter().all(|path| path.info.attrs.stroke_width.is_none()) {
        no_stroke(ui, set);
        return;
    }
    row(ui, "stroke-width", "Stroke", |ui| {
        if let Some(new) = field("Stroke Width", width).held(ui.min_rect()).entered(ui, NUMBER) {
            set("path.setStroke", json!({"width": new}));
        }
        // Without a height of its own the pen is as high as it is wide.
        let (height, follows) = if height == Some(None) { (width, matches!(width, Some(Some(_)))) } else { (height, false) };
        if let Some(new) = field("Stroke Height", height).icon("heights").follows(follows).entered(ui, NUMBER) {
            set("path.setStroke", json!({"height": new}));
        }
    });
    // The share of the stroke to the right of the line, from −100 (all left of it) to 100.
    let position = shared(paths.iter().map(|path| path.info.attrs.stroke_pos.as_ref().and_then(Dimension::number).unwrap_or(0.0) * 100.0));
    plain_row(ui, size::CONTROL, |ui| {
        let now = position.and_then(|now| SHARES.iter().position(|share| (share - now).abs() < 0.5));
        let tabs = Tabs::new("Position", &POSITIONS, now).icons(&POSITION_ICONS).each(SEGMENT);
        if let Some(share) = tabs.show(ui).and_then(|at| SHARES.get(at)) {
            set("path.setStroke", json!({"position": share}));
        }
        if let Some(new) = Num::shared("Position", position).decimals(0).unit("%").by_unit().between(-100.0, 100.0).tip("Position").show(ui, NUMBER) {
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
    if paths.iter().any(|path| path.closed) {
        let fill = paths.iter().all(|path| path.info.attrs.fill);
        if let Some(on) = check(ui, "Fill", fill) {
            set("path.setStroke", json!({"fill": on}));
        }
    }
}

/// The stroke's width left and right of the selected nodes, for those on a path with a stroke.
fn widths(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
    let nodes: Vec<((usize, usize), [f64; 2], bool)> = chosen
        .nodes
        .iter()
        .filter_map(|&(shape, node)| {
            let path = path(chosen.shapes, shape)?;
            let (width, position) = node_width::path_stroke(path)?;
            let node_here = path.nodes.get(node).filter(|node| node.on_curve())?;
            Some(((shape, node), node_width::resolved(node_here, width, position), node_width::get(node_here).is_some()))
        })
        .collect();
    let own = nodes.iter().any(|node| node.2);
    // Of a whole path the widths of its nodes show only where they are not the path's.
    if nodes.is_empty() || (chosen.whole && !own) {
        return;
    }
    rule(ui);
    let points: Vec<(usize, usize)> = nodes.iter().map(|node| node.0).collect();
    let target = json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "side": chosen.side, "points": points});
    let set = |more: Value| cx.run("path.setNodeWidths", with(target.clone(), more));
    let value = |side: usize| shared(nodes.iter().filter_map(|node| node.1.get(side).copied()));
    plain_row(ui, size::CONTROL, |ui| {
        if let Some((key, new)) = sides(ui, [value(0), value(1)]) {
            set(json!({ key: new }));
        }
        if own && icon_button(ui, "reset", "Use the Path’s Width", true) {
            set(json!({"clear": true}));
        }
    });
}

/// The width left and right of the line at one place; gives the side that was changed. A button has room after them.
pub(super) fn sides(ui: &mut Ui, now: [Option<f64>; 2]) -> Option<(&'static str, f64)> {
    let mut changed = None;
    let room = ((ui.available_width() - size::CONTROL - 4.0 * GAP) / 2.0 - size::ICON).clamp(size::CONTROL, NUMBER);
    for ((icon, name, key), value) in [("stroke-left", "Left Here", "left"), ("stroke-right", "Right Here", "right")].into_iter().zip(now) {
        let sign = sign(ui, icon, name, size::ICON);
        if let Some(new) = Num::shared(name, value).decimals(1).held(sign).between(0.0, f64::MAX).tip(name).show(ui, room) {
            changed = Some((key, new.max(0.0)));
        }
    }
    changed
}

/// A field for a size: empty without one, and saying so where the paths differ.
fn field(name: &str, value: Option<Option<f64>>) -> Num<'_> {
    let field = match value {
        Some(value) => Num::maybe(name, value),
        None => Num::shared(name, None),
    };
    field.between(0.0, f64::MAX).tip(name)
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
