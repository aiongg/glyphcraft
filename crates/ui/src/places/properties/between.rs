//! How the node that is selected travels between two masters (the tool Curve Interpolation): the section after the ones of
//! any form, while that tool is on or the node does not travel straight.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use egui::{Rect, Sense, Ui, vec2};
use serde_json::{Value, json};

use crate::app::models::hoi::HoiBox;
use crate::panels::hoi_timing;
use crate::places::PlaceCx;
use crate::places::kit::panel::{Button, Choice, List, Number, Section, follow, one, pair, row};
use crate::places::tokens::Look;

craft::ui::words! {
    /// The words of the way of a node between masters.
    pub struct BetweenWords {
        title: "glyphcraftBetweenForm.title" = "Curve Interpolation";
        kind: "glyphcraftBetweenForm.kind" = "Type";
        linear: "glyphcraftBetweenForm.linear" = "Linear";
        point: "glyphcraftBetweenForm.point" = "Intermediate point";
        handles: "glyphcraftBetweenForm.handles" = "Handles";
        rotation: "glyphcraftBetweenForm.rotation" = "Rotation";
        point_x: "glyphcraftBetweenForm.pointX" = "Horizontal position of point";
        point_y: "glyphcraftBetweenForm.pointY" = "Vertical position of point";
        lower_x: "glyphcraftBetweenForm.lowerX" = "Horizontal position of lower handle";
        lower_y: "glyphcraftBetweenForm.lowerY" = "Vertical position of lower handle";
        upper_x: "glyphcraftBetweenForm.upperX" = "Horizontal position of upper handle";
        upper_y: "glyphcraftBetweenForm.upperY" = "Vertical position of upper handle";
        center_x: "glyphcraftBetweenForm.centerX" = "Horizontal position of center";
        center_y: "glyphcraftBetweenForm.centerY" = "Vertical position of center";
        direction: "glyphcraftBetweenForm.direction" = "Direction";
        automatic: "glyphcraftBetweenForm.automatic" = "Automatic";
        clockwise: "glyphcraftBetweenForm.clockwise" = "Clockwise";
        counterclockwise: "glyphcraftBetweenForm.counterclockwise" = "Counterclockwise";
        center: "glyphcraftBetweenForm.center" = "Center in Path";
        timing: "glyphcraftBetweenForm.timing" = "Timing";
        /// The step in the history.
        change: "glyphcraftBetweenForm.change" = "Change Curve Interpolation";
    }
}

/// The widest the graph of the timing gets.
const GRAPH: f32 = 160.0;

/// `id` with `extra` on the node of `curve`.
fn on(curve: &HoiBox, id: &str, extra: &Value) -> CommandRef {
    let mut params = json!({ "glyph": curve.glyph, "layer": curve.layer, "points": [[curve.shape, curve.node]], "axis": curve.axis });
    if let (Some(params), Some(extra)) = (params.as_object_mut(), extra.as_object()) {
        params.extend(extra.clone());
    }
    CommandRef::with_params(id, params)
}

/// A list of `choices`, each with its words, that stands at `now`. Gives the other one that was picked.
fn choose(ui: &mut Ui, rect: Rect, name: &str, now: &str, choices: &[(&str, &Label)]) -> Option<String> {
    let now = now.to_string();
    let choices: Vec<Choice<String>> = choices.iter().map(|(id, words)| Choice::new((*id).to_string(), words.as_str())).collect();
    List::new(name, Some(&now), &choices).show(ui, rect).filter(|picked| *picked != now)
}

pub fn show(ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let app = cx.old_window();
    let tool = app.view.tool == glyphcraft_tools::hoi::ID;
    let clock = app.models.sweep_position();
    let Some(curve) = app.models.palette.info_box.hoi.clone().filter(|curve| tool || curve.kind != "linear") else { return };
    let words = Env::of(ui).words::<BetweenWords>();
    let words: &BetweenWords = &words;
    Section::new("node.between", words.title.as_str()).show(ui, cx, |ui, cx| {
        let kinds = [("linear", &words.linear), ("intermediatePoint", &words.point), ("handles", &words.handles), ("rotation", &words.rotation)];
        let rect = row(ui, words.kind.as_str());
        if let Some(kind) = choose(ui, rect, words.kind.as_str(), &curve.kind, &kinds) {
            cx.edit(on(&curve, "hoi.setInterpolationType", &json!({ "type": kind })));
        }
        knobs(ui, cx, &curve, words);
        if curve.kind == "rotation" {
            let turns = [("automatic", &words.automatic), ("clockwise", &words.clockwise), ("counterclockwise", &words.counterclockwise)];
            let rect = row(ui, words.direction.as_str());
            if let Some(way) = choose(ui, rect, words.direction.as_str(), &curve.direction, &turns) {
                cx.edit(on(&curve, "hoi.setRotationDirection", &json!({ "direction": way })));
            }
            let rect = one(ui);
            if Button::new(words.center.as_str()).show(ui, rect).clicked() {
                cx.edit(on(&curve, "hoi.centerRotation", &json!({})));
            }
        }
        let side = ui.available_width().min(GRAPH);
        let graph = ui.allocate_response(vec2(side, side), Sense::hover());
        hoi_timing::paint(ui.painter(), Look::of(ui).text, graph.rect, &curve.graph.points, clock);
        let _ = graph.on_hover_text(words.timing.as_str());
    });
}

/// The positions of the point, the two handles or the center. None shows for a position that is no number.
fn knobs(ui: &mut Ui, cx: &mut PlaceCx<'_>, curve: &HoiBox, words: &BetweenWords) {
    let names: Vec<[&Label; 2]> = match curve.kind.as_str() {
        "intermediatePoint" => vec![[&words.point_x, &words.point_y]],
        "handles" => vec![[&words.lower_x, &words.lower_y], [&words.upper_x, &words.upper_y]],
        "rotation" => vec![[&words.center_x, &words.center_y]],
        _ => Vec::new(),
    };
    if names.len() != curve.knobs.len() {
        return;
    }
    for (nth, ([across, up], [x, y])) in names.iter().zip(&curve.knobs).enumerate() {
        let (rects, _) = pair(ui);
        for (axis, (rect, (name, letter, now))) in rects.into_iter().zip([(across, "X", *x), (up, "Y", *y)]).enumerate() {
            let Some(turn) = Number::new(name.as_str(), Some(now)).letter(letter).show(ui, rect) else { continue };
            follow(cx, words.change.as_str(), turn, |to| {
                let mut positions = curve.knobs.clone();
                if let Some(value) = positions.get_mut(nth).and_then(|knob| knob.get_mut(axis)) {
                    *value = to;
                }
                on(curve, "hoi.setControlPoints", &json!({ "positions": positions }))
            });
        }
    }
}
