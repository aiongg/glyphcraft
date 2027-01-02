//! 1.4.2, 20.2.3 The stroke's width at the selected width point or at selected nodes: the width or its two sides, the angle of
//! the line across the path, a point's place along the path and the rates before and after. Each value is one step of Undo.

use egui::Id;
use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::engine::model::Layer;
use glyphcraft_kit::engine::model::node_width::{MAX_ANGLE, MAX_RATE, MIN_RATE};
use glyphcraft_kit::engine::model::width_points::{self, WidthPoint};
use glyphcraft_kit::{Cx, Now, Ui, Value, json, size};
use glyphcraft_widgets::fields::Num;

use super::path::{path, sides};
use crate::head::{NUMBER, from_left, plain_row, row, sign, sign_wide};

/// Sides that differ by less than this are the same width.
const SAME: f64 = 0.05;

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
    let id = Id::new(("width point sides", chosen.glyph, chosen.place));
    width(ui, id, [left, right].map(|side| Now::One(Some(side))), &set, |ui| {
        ui.add_space((ui.available_width() - size::control()).max(0.0));
        if icon_button(ui, "trash", "Remove Width Point", true) {
            run("path.removePenPoints", json!({"widthPoints": [[shape, node, index]]}));
        }
    });
    row(ui, "angle", "Angle Here", |ui| {
        angle(ui, "Angle Here", Now::One(Some(chosen.point.pen.angle)), &set);
        // The share of the path's length before the point.
        let along = path(&chosen.layer.shapes, shape).and_then(|path| width_points::along(&path.resolved(), node, chosen.point.at));
        let place = sign(ui, "arrows-across", "Place on the Path", sign_wide());
        let field = Num::shared("Place", along.map(|along| along * 100.0)).decimals(1).unit("%").tip("Place on the Path");
        if let Some(new) = field.held(place).between(0.0, 100.0).show(ui, NUMBER) {
            set(json!({"along": (new / 100.0).clamp(0.0, 1.0)}));
        }
    });
    rates(ui, chosen.point.pen.rates.map(|rate| Now::One(Some(rate))), &set);
}

/// The width with its chain, or the two sides while the chain is broken. It is broken from the start where they differ.
/// `end` puts what stands at the end of the row.
pub(super) fn width(ui: &mut Ui, id: Id, now: [Now; 2], set: &dyn Fn(Value), end: impl FnOnce(&mut Ui)) {
    let [left, right] = now.map(Now::one);
    let differ = !matches!((left, right), (Some(left), Some(right)) if (left - right).abs() < SAME);
    let open = differ || ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(false);
    plain_row(ui, size::control(), |ui| {
        if open {
            if let Some((key, new)) = sides(ui, now) {
                set(json!({ key: new }));
            }
        } else {
            let place = sign(ui, "stroke-width", "Width", sign_wide());
            let field = Num::maybe("Width", left.zip(right).map(|(left, right)| left + right));
            if let Some(new) = field.held(place).between(0.0, f64::MAX).decimals(1).tip("Width").show(ui, NUMBER) {
                let side = new.max(0.0) / 2.0;
                set(json!({"left": side, "right": side}));
            }
        }
        let (icon, tip) = if open { ("link-broken", "Same on Both Sides") } else { ("link", "Each Side on Its Own") };
        if icon_button(ui, icon, tip, true) {
            ui.data_mut(|data| data.insert_temp(id, !open));
            // Linking the sides shares the width out evenly.
            if open
                && differ
                && let Some((left, right)) = left.zip(right)
            {
                let side = (left + right) / 2.0;
                set(json!({"left": side, "right": side}));
            }
        }
        end(ui);
    });
}

/// The angle's field, after its icon. The nib's and that of a place on the path show together, so each has its own `name`.
pub(super) fn angle(ui: &mut Ui, name: &'static str, now: Now, set: &dyn Fn(Value)) {
    let field = Num::now(name, now).decimals(1).unit("°").between(-MAX_ANGLE, MAX_ANGLE).tip(name);
    if let Some(new) = field.show(ui, NUMBER) {
        set(json!({"angle": new.clamp(-MAX_ANGLE, MAX_ANGLE)}));
    }
}

/// How the width changes before and after.
pub(super) fn rates(ui: &mut Ui, now: [Now; 2], set: &dyn Fn(Value)) {
    let [before, after] = now;
    // The icons show the left and the right half of a stroke.
    let fields = [("rate-before", "Rate Before", "rateBefore", before), ("rate-after", "Rate After", "rateAfter", after)];
    plain_row(ui, size::control(), |ui| {
        for (icon, name, key, value) in from_left(fields) {
            let place = sign(ui, icon, name, sign_wide());
            let field = Num::now(name, value).decimals(2).held(place).between(MIN_RATE, MAX_RATE).tip(name);
            if let Some(new) = field.show(ui, NUMBER) {
                set(json!({ key: new.clamp(MIN_RATE, MAX_RATE) }));
            }
        }
    });
}
