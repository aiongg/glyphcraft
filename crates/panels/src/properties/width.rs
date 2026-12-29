//! 1.4.2 The selected width point of a stroke: the stroke's width there, on both sides of the path, and its place along the
//! segment. Each value is one step of Undo.

use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::engine::model::Layer;
use glyphcraft_kit::engine::model::width_points::WidthPoint;
use glyphcraft_kit::{Cx, Ui, Value, json, size};
use glyphcraft_widgets::fields::Num;

use super::path::sides;
use crate::head::{NUMBER, plain_row, row};

const WIDTH: &str = "Width";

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
    row(ui, "stroke-width", WIDTH, |ui| {
        // A drag shares the width out as it was when the drag began: down to 0 and back it is the same again.
        let kept = ui.scope_id().with("sides before a drag");
        if !Num::dragged(ui, WIDTH) {
            ui.data_mut(|data| data.insert_temp(kept, [left, right]));
        }
        let field = Num::shared(WIDTH, Some(left + right)).held(ui.min_rect()).between(0.0, f64::MAX);
        let [left, right] = ui.data(|data| data.get_temp::<[f64; 2]>(kept)).unwrap_or([left, right]);
        if let Some(new) = field.decimals(1).tip(WIDTH).show(ui, NUMBER) {
            // Both sides by as much; what one side can't give, the other does.
            let new = new.max(0.0);
            let one = (left + (new - left - right) / 2.0).clamp(0.0, new);
            set(json!({"left": one, "right": new - one}));
        }
        ui.add_space((ui.available_width() - size::CONTROL).max(0.0));
        if icon_button(ui, "trash", "Remove Width Point", true) {
            run("path.removePenPoints", json!({"widthPoints": [[shape, node, index]]}));
        }
    });
    plain_row(ui, size::CONTROL, |ui| {
        if let Some((key, new)) = sides(ui, [Some(left), Some(right)]) {
            set(json!({ key: new }));
        }
    });
    // The share of the segment before the point.
    row(ui, "arrows-across", "Place", |ui| {
        let field = Num::shared("Place", Some(chosen.point.at * 100.0)).decimals(1).unit("%").tip("Place on the Segment");
        let field = field.held(ui.min_rect()).between(0.0, 100.0);
        if let Some(new) = field.show(ui, NUMBER) {
            set(json!({"t": (new / 100.0).clamp(0.0, 1.0)}));
        }
    });
}
