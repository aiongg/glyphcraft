//! 20.2.3 Path: the stroke and the mask of the selected shapes, and the stroke's width at selected nodes. Each value is one
//! step of Undo.

use glyphcraft_kit::controls::{check, icon_button};
use glyphcraft_kit::engine::model::{Dimension, Family, Layer, Path, Shape, ShapeAttrs, node_width};
use glyphcraft_kit::{Cx, Ui, Value, gap, json, size};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::row;

use super::{choice, shared};

/// The selected paths of the open letter.
pub struct Chosen<'a> {
    pub glyph: &'a str,
    pub layer: &'a Layer,
    /// Their places among the drawing's shapes.
    pub paths: Vec<usize>,
    /// The selected nodes: shape and node.
    pub nodes: Vec<(usize, usize)>,
}

/// The names of the choices, the engine's words for them and the numbers a source stores them as.
const CAPS: [(&str, &str, u8); 5] =
    [("Flat", "butt", 0), ("Square", "square", 2), ("Round", "round", 1), ("Round Inside", "roundInset", 3), ("Level or Upright", "axisAligned", 4)];
const CORNERS: [(&str, &str, u8); 4] = [("Pointed", "miter", 0), ("Cut Off", "bevel", 2), ("Round", "round", 1), ("Round Inside", "roundFull", 3)];
const MASKS: [&str; 3] = ["Not a Mask", "Subtract", "Intersect"];

pub fn show(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
    let paths: Vec<&Path> = chosen.paths.iter().filter_map(|at| path(chosen.layer, *at)).collect();
    let set = |command: &'static str, more: Value| {
        let mut params = json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "shapes": chosen.paths});
        if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
            params.extend(more);
        }
        cx.run(command, params);
    };
    stroke(ui, &paths, &set);
    widths(ui, cx, chosen);

    let version = cx.font().and_then(|font| font.source.glyphs_version).unwrap_or(3);
    let mask = shared(paths.iter().map(|path| mask(&path.info.attrs, version)));
    row(ui, "Mask", |ui| match choice(ui, "Mask", mask, &MASKS) {
        Some(0) => set("path.setMask", json!({"mask": false})),
        Some(1) => set("path.setMask", json!({"mode": "subtract"})),
        Some(_) => set("path.setMask", json!({"mode": "intersect"})),
        None => {}
    });
}

fn stroke(ui: &mut Ui, paths: &[&Path], set: &dyn Fn(&'static str, Value)) {
    let number =
        |read: fn(&ShapeAttrs) -> &Option<Dimension>| shared(paths.iter().map(|path| read(&path.info.attrs).as_ref().and_then(Dimension::number)));
    let width = number(|attrs| &attrs.stroke_width);
    let height = number(|attrs| &attrs.stroke_height);
    let stroked = paths.iter().any(|path| path.info.attrs.stroke_width.is_some());

    row(ui, "Stroke Width", |ui| {
        if let Some(new) = field("Stroke Width", width).entered(ui, short(ui)) {
            set("path.setStroke", json!({"width": new}));
        }
    });
    if !stroked {
        return;
    }
    // Empty: the pen is as high as it is wide.
    row(ui, "Stroke Height", |ui| {
        if let Some(new) = field("Stroke Height", height).entered(ui, short(ui)) {
            set("path.setStroke", json!({"height": new}));
        }
    });
    // The share of the stroke to the right of the line, from −100 (all left of it) to 100.
    let position = shared(paths.iter().map(|path| path.info.attrs.stroke_pos.as_ref().and_then(Dimension::number).unwrap_or(0.0) * 100.0));
    row(ui, "Position", |ui| {
        if let Some(new) = Num::shared("Position", position).decimals(0).unit("%").show(ui, short(ui)) {
            set("path.setStroke", json!({"position": new.clamp(-100.0, 100.0)}));
        }
    });
    if paths.iter().any(|path| !path.closed) {
        let caps: [(&str, &str, fn(&ShapeAttrs) -> Option<u8>); 2] =
            [("Start", "capStart", |attrs| attrs.line_cap_start), ("End", "capEnd", |attrs| attrs.line_cap_end)];
        for (label, key, read) in caps {
            let now = shared(paths.iter().map(|path| read(&path.info.attrs).unwrap_or(0)));
            let now = now.map(|code| CAPS.iter().position(|cap| cap.2 == code).unwrap_or(0));
            row(ui, label, |ui| {
                if let Some(cap) = choice(ui, label, now, &CAPS.map(|cap| cap.0)).and_then(|at| CAPS.get(at)) {
                    set("path.setStroke", json!({ key: cap.1 }));
                }
            });
        }
    }
    let now = shared(paths.iter().map(|path| path.info.attrs.line_join.unwrap_or(0)));
    let now = now.map(|code| CORNERS.iter().position(|corner| corner.2 == code).unwrap_or(0));
    // The fourth is offered only where a path has it already.
    let shown = if now == Some(3) { 4 } else { 3 };
    let names: Vec<&str> = CORNERS.iter().take(shown).map(|corner| corner.0).collect();
    row(ui, "Corners", |ui| {
        if let Some(corner) = choice(ui, "Corners", now, &names).and_then(|at| CORNERS.get(at)) {
            set("path.setStroke", json!({"join": corner.1}));
        }
    });
    if paths.iter().any(|path| path.closed) {
        let fill = paths.iter().all(|path| path.info.attrs.fill);
        row(ui, "", |ui| {
            if let Some(on) = check(ui, "Fill", fill) {
                set("path.setStroke", json!({"fill": on}));
            }
        });
    }
}

/// The stroke's width left and right of the selected nodes, for those on a path with a stroke.
fn widths(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
    let nodes: Vec<((usize, usize), [f64; 2], bool)> = chosen
        .nodes
        .iter()
        .filter_map(|&(shape, node)| {
            let path = path(chosen.layer, shape)?;
            let (width, position) = node_width::path_stroke(path)?;
            let node_here = path.nodes.get(node).filter(|node| node.on_curve())?;
            Some(((shape, node), node_width::resolved(node_here, width, position), node_width::get(node_here).is_some()))
        })
        .collect();
    if nodes.is_empty() {
        return;
    }
    let points: Vec<(usize, usize)> = nodes.iter().map(|node| node.0).collect();
    let set = |more: Value| {
        let mut params = json!({"glyph": chosen.glyph, "layer": chosen.layer.id, "points": points});
        if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
            params.extend(more);
        }
        cx.run("path.setNodeWidths", params);
    };
    for (label, key, side) in [("Left Here", "left", 0), ("Right Here", "right", 1)] {
        let value = shared(nodes.iter().filter_map(|node| node.1.get(side).copied()));
        row(ui, label, |ui| {
            if let Some(new) = Num::shared(label, value).decimals(1).show(ui, short(ui)) {
                set(json!({ key: new.max(0.0) }));
            }
            if side == 1 && icon_button(ui, "reset", "Use the Path’s Width", nodes.iter().any(|node| node.2)) {
                set(json!({"clear": true}));
            }
        });
    }
}

/// The width of a field for a number, with room for one button after it.
pub(super) fn short(ui: &Ui) -> f32 {
    (ui.available_width() - size::CONTROL - gap::S).clamp(size::CONTROL, size::CONTROL * 3.0)
}

/// A field for a size: empty without one, and saying so where the paths differ.
fn field(name: &str, value: Option<Option<f64>>) -> Num<'_> {
    match value {
        Some(value) => Num::maybe(name, value),
        None => Num::shared(name, None),
    }
}

fn path(layer: &Layer, at: usize) -> Option<&Path> {
    match layer.shapes.get(at) {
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
