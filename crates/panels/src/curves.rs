//! 20.1.2 Curves: how round or square the selected curves are. Dragging the slider is one step of Undo.

use egui::epaint::CubicBezierShape;
use egui::{Color32, ScrollArea, Sense, Stroke, pos2, vec2};
use glyphcraft_kit::controls::{Slide, button_if, fresh, slider};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::{Ask, Cx, Look, Part, Ui, Value, gap, json, size, state};
use glyphcraft_widgets::Asked;

use crate::target::with;

/// The side of one of the eight pictures, and how far the handles reach in the first and the last of them.
const PICTURE: f32 = 24.0;
const ROUND: f32 = 0.3;
const SQUARE: f32 = 0.98;
/// Percentages closer than this count as the same.
const SAME: f64 = 0.5;

#[derive(Default)]
pub struct Curves {
    lengths: Asked,
}

impl Part for Curves {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let target = selected(cx);
        let answer = target.as_ref().and_then(|target| self.lengths.get(ui, cx, "fitCurve.getHandleLength", target));
        let percents = answer.as_deref().map(percents).unwrap_or_default();
        let on = !percents.is_empty();
        let mean = answer.as_deref().and_then(|answer| answer["percent"].as_f64()).filter(|_| on);
        ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_space(gap::S);
            ui.spacing_mut().item_spacing = vec2(gap::XS, gap::S);
            for slide in slider(ui, "Tension", mean.unwrap_or(55.0).round(), 1.0..=100.0, on) {
                drag(cx, target.as_ref(), slide);
            }
            if let Some(note) = differs(&percents) {
                ui.label(egui::RichText::new(note).size(size::SMALL).color(Look::of(ui).quiet));
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                for step in 1..=8_u8 {
                    if picture(ui, step, on)
                        && let Some(target) = &target
                    {
                        cx.run("fitCurve.applyStep", with(target.clone(), json!({"step": step})));
                    }
                }
            });
            if button_if(ui, "Balance Handles", on)
                && let Some(target) = &target
            {
                cx.run("fitCurve.balanceHandles", target.clone());
            }
        });
    }
}

/// The open letter's selected nodes, as the commands for curves name them.
fn selected(cx: &Cx<'_>) -> Option<Value> {
    if cx.tool() == state::Tool::Text {
        return None;
    }
    let tab = cx.tab()?;
    let (glyph, layer) = (tab.open_letter()?, cx.layer()?);
    (!tab.selection.points.is_empty()).then(|| json!({"glyph": glyph, "layer": layer, "points": tab.selection.points}))
}

/// The two percentages of each curve of the answer.
fn percents(answer: &Value) -> Vec<[f64; 2]> {
    let segments = answer["segments"].as_array().map(Vec::as_slice).unwrap_or_default();
    segments.iter().filter_map(|segment| Some([segment["percents"][0].as_f64()?, segment["percents"][1].as_f64()?])).collect()
}

/// What to say under the slider when it can't stand for every handle: both values of one curve, else that they differ.
fn differs(percents: &[[f64; 2]]) -> Option<String> {
    let first = percents.first()?[0];
    let same = percents.iter().flatten().all(|value| (value - first).abs() < SAME);
    match (same, percents) {
        (true, _) => None,
        (false, [[a, b]]) => Some(format!("Handles differ: {a:.0} % and {b:.0} %")),
        (false, _) => Some("Several Values".to_owned()),
    }
}

fn drag(cx: &Cx<'_>, target: Option<&Value>, slide: Slide) {
    let Some(target) = target else { return };
    let set = |percent: f64| with(target.clone(), json!({"percent": percent}));
    let live = |live| cx.ask(Ask::Live(live));
    match slide {
        Slide::Begin => live(Live::Begin("Set Handle Length".to_owned())),
        Slide::To(percent) => live(Live::Preview("fitCurve.setHandleLength".to_owned(), set(percent))),
        Slide::End => live(Live::Commit),
        Slide::Cancel => live(Live::Cancel),
        Slide::Set(percent) => cx.run("fitCurve.setHandleLength", set(percent)),
    }
}

/// One of the eight pictures: a quarter curve, the rounder the lower its step. `true` when it was pressed.
fn picture(ui: &mut Ui, step: u8, enabled: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(PICTURE, PICTURE), if enabled { Sense::click() } else { Sense::hover() });
    let name = format!("Step {step}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name.clone()));
    let look = Look::of(ui);
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS, look.hover);
    }
    let inner = rect.shrink(5.0);
    let reach = ROUND + (SQUARE - ROUND) * f32::from(step.saturating_sub(1)) / 7.0;
    let points = [
        inner.left_bottom(),
        pos2(inner.left(), inner.bottom() - reach * inner.height()),
        pos2(inner.right() - reach * inner.width(), inner.top()),
        inner.right_top(),
    ];
    let colour = if enabled { look.text } else { look.edge };
    ui.painter().add(CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, Stroke::new(1.5, colour)));
    let clicked = enabled && response.clicked() && fresh(ui);
    response.on_hover_text(name);
    clicked
}
