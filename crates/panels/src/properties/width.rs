//! 1.4.2 The selected width point of a stroke: the stroke's width there, on both sides of the path, and its place along the
//! segment. Each value is one step of Undo.

use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::engine::model::Layer;
use glyphcraft_kit::engine::model::width_points::WidthPoint;
use glyphcraft_kit::{Cx, Ui, Value, json};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::form::row;

use super::path::short;

/// The selected width point of the open letter.
pub struct Chosen<'a> {
    pub glyph: &'a str,
    pub layer: &'a Layer,
    /// The shape, the node that ends the segment, and the point's number there.
    pub place: (usize, usize, usize),
    pub point: WidthPoint,
}

pub fn show(ui: &mut Ui, cx: &Cx<'_>, chosen: &Chosen<'_>) {
    let (shape, node, index) = chosen.place;
    let run = |command: &'static str, more: Value| {
        let mut params = json!({"glyph": chosen.glyph, "layer": chosen.layer.id});
        if let (Some(params), Value::Object(more)) = (params.as_object_mut(), more) {
            params.extend(more);
        }
        cx.run(command, params);
    };
    let set = |mut more: Value| {
        more["widthPoint"] = json!([shape, node, index]);
        run("path.setPenPoint", more);
    };
    let [left, right] = chosen.point.sides;
    row(ui, "Width", |ui| {
        if let Some(new) = Num::shared("Width", Some(left + right)).decimals(1).show(ui, short(ui)) {
            // Both sides by as much; what one side can't give, the other does.
            let new = new.max(0.0);
            let one = (left + (new - left - right) / 2.0).clamp(0.0, new);
            set(json!({"left": one, "right": new - one}));
        }
        if icon_button(ui, "trash", "Remove Width Point", true) {
            run("path.removePenPoints", json!({"widthPoints": [[shape, node, index]]}));
        }
    });
    for (label, key, value) in [("Left Here", "left", left), ("Right Here", "right", right)] {
        row(ui, label, |ui| {
            if let Some(new) = Num::shared(label, Some(value)).decimals(1).show(ui, short(ui)) {
                set(json!({ key: new.max(0.0) }));
            }
        });
    }
    // The share of the segment before the point.
    row(ui, "Place", |ui| {
        if let Some(new) = Num::shared("Place", Some(chosen.point.at * 100.0)).decimals(1).unit("%").show(ui, short(ui)) {
            set(json!({"t": (new / 100.0).clamp(0.0, 1.0)}));
        }
    });
}
