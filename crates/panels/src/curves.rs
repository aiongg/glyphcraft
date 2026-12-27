//! 20.1.2 Curves: how round or square the selected curves are. Dragging the slider is one step of Undo. The two handles of
//! one curve can be set by themselves when they differ.

use std::collections::HashMap;

use egui::epaint::CubicBezierShape;
use egui::{Color32, ScrollArea, Sense, Stroke, pos2, vec2};
use glyphcraft_kit::controls::{Slide, button_if, field_row, fresh, slider};
use glyphcraft_kit::engine::cmd::fit_curve::{DEFAULT_RANGE, font_range};
use glyphcraft_kit::engine::model::{Font, Path, Shape};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::{Ask, Cx, Look, Part, Ui, Value, gap, json, size, state};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::Num;
use kurbo::Vec2;

use crate::target::with;

/// The side of one of the eight pictures, and how far the handles reach in the first and the last of them.
const PICTURE: f32 = 24.0;
const ROUND: f32 = 0.3;
const SQUARE: f32 = 0.98;
/// Percentages closer than this count as the same.
const SAME: f64 = 0.5;
/// How far rounding to the grid moves a handle along its line, in steps of the grid.
const ROUNDING: f64 = 0.71;

/// A handle of a selected curve.
#[derive(Clone, Copy)]
struct Handle {
    /// Its shape and node.
    at: [usize; 2],
    percent: f64,
    /// From its node to the handle, and from that node to the other end of the curve.
    reach: Vec2,
    chord: Vec2,
}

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
        // An answer can be older than the selection; its places would name other nodes then.
        let fresh_answer = answer.as_ref().filter(|answer| target.as_ref() == Some(&*answer.asked));
        let handles = fresh_answer.map(|answer| handles(cx, &answer.value)).unwrap_or_default();
        let step_now = cx.font().and_then(|font| step_of(font, &handles));
        let mean = answer.as_deref().and_then(|answer| answer["percent"].as_f64()).filter(|_| on);
        ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_space(gap::S);
            ui.spacing_mut().item_spacing = vec2(gap::XS, gap::S);
            for slide in slider(ui, "Tension", mean.unwrap_or(55.0).round(), 1.0..=100.0, on) {
                drag(cx, target.as_ref(), slide);
            }
            if differ(&percents) {
                match (&target, handles.as_slice()) {
                    (Some(target), [pair]) => both(ui, cx, target, pair),
                    _ => {
                        ui.label(egui::RichText::new("Several Values").size(size::SMALL).color(Look::of(ui).quiet));
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                for step in 1..=8_u8 {
                    if picture(ui, step, on, step_now == Some(step))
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
    let side = if cx.in_background() { "background" } else { "foreground" };
    (!tab.selection.points.is_empty()).then(|| json!({"glyph": glyph, "layer": layer, "side": side, "points": tab.selection.points}))
}

/// The two percentages of each curve of the answer.
fn percents(answer: &Value) -> Vec<[f64; 2]> {
    let segments = answer["segments"].as_array().map(Vec::as_slice).unwrap_or_default();
    segments.iter().filter_map(|segment| Some([segment["percents"][0].as_f64()?, segment["percents"][1].as_f64()?])).collect()
}

/// Whether the slider can't stand for every handle.
fn differ(percents: &[[f64; 2]]) -> bool {
    let Some([first, _]) = percents.first() else { return false };
    percents.iter().flatten().any(|value| (value - first).abs() >= SAME)
}

/// Where each curve of a path begins, and its handles, by the node it ends at.
type Ends = HashMap<usize, (usize, Vec<usize>)>;

/// The two handles of each curve of the answer.
fn handles(cx: &Cx<'_>, answer: &Value) -> Vec<[Handle; 2]> {
    let open = || {
        let id = cx.layer()?;
        cx.font()?.glyph(cx.tab()?.open_letter()?)?.layers.iter().find(|layer| layer.id == id)
    };
    let Some(layer) = open() else { return Vec::new() };
    let shapes = match &layer.info.background {
        Some(back) if cx.in_background() => &back.shapes,
        None if cx.in_background() => return Vec::new(),
        _ => &layer.shapes,
    };
    let mut paths: HashMap<usize, (&Path, Ends)> = HashMap::new();
    let number = |value: &Value| value.as_u64().and_then(|number| usize::try_from(number).ok());
    let mut one = |segment: &Value| {
        let (shape, end) = (number(&segment["segment"][0])?, number(&segment["segment"][1])?);
        if let std::collections::hash_map::Entry::Vacant(place) = paths.entry(shape) {
            let Some(Shape::Path(path)) = shapes.get(shape) else { return None };
            place.insert((path, path.segments().into_iter().map(|segment| (segment.end, (segment.start, segment.handles))).collect()));
        }
        let (path, ends) = paths.get(&shape)?;
        let (start, between) = ends.get(&end)?;
        let &[first, second] = between.as_slice() else { return None };
        let place = |node: usize| path.nodes.get(node).map(|node| node.point());
        let handle = |node: usize, percent: &Value, own: usize, other: usize| {
            Some(Handle { at: [shape, node], percent: percent.as_f64()?, reach: place(node)? - place(own)?, chord: place(other)? - place(own)? })
        };
        let percents = &segment["percents"];
        Some([handle(first, &percents[0], *start, end)?, handle(second, &percents[1], end, *start)?])
    };
    answer["segments"].as_array().into_iter().flatten().filter_map(&mut one).collect()
}

/// Which of the eight steps every one of the handles is on, but for the rounding to the grid.
fn step_of(font: &Font, handles: &[[Handle; 2]]) -> Option<u8> {
    let all = || handles.iter().flatten();
    let mean = all().map(|handle| handle.percent).sum::<f64>() / (2 * handles.len()) as f64;
    let (low, high) = font_range(font).unwrap_or(DEFAULT_RANGE);
    let percent = |step: u8| low + (high - low) * f64::from(step.saturating_sub(1)) / 7.0;
    let nearest = (1..=8_u8).min_by(|a, b| (percent(*a) - mean).abs().total_cmp(&(percent(*b) - mean).abs()))?;
    let settings = &font.info.settings;
    let grid = settings.grid_length.unwrap_or(1.0) / settings.grid_sub_division.unwrap_or(1.0).max(1.0);
    let on = |handle: &Handle| {
        let length = handle.reach.hypot();
        let rounding = if length > 0.0 { ROUNDING * grid * handle.percent / length } else { 0.0 };
        (handle.percent - percent(nearest)).abs() <= rounding.max(SAME)
    };
    (!handles.is_empty() && all().all(on)).then_some(nearest)
}

/// A field for each of the two handles of one curve, in the direction of the path.
fn both(ui: &mut Ui, cx: &Cx<'_>, target: &Value, pair: &[Handle; 2]) {
    let of = target.to_string();
    field_row(ui, "Handles", |ui| {
        let width = ((ui.available_width() - gap::XS) / 2.0).max(size::CONTROL);
        for (name, handle) in ["First Handle", "Second Handle"].into_iter().zip(pair) {
            if let Some(percent) = Num::new(name, handle.percent).rest(0).unit("%").of(&of).show(ui, width) {
                set_handle(cx, target, handle, percent.clamp(1.0, 100.0));
            }
        }
    });
}

/// Makes one handle as long as `percent` says, in the direction it has.
fn set_handle(cx: &Cx<'_>, target: &Value, handle: &Handle, percent: f64) {
    let length = handle.reach.hypot();
    let place = if length > 0.0 && handle.percent > 0.0 {
        json!({"length": length * percent / handle.percent})
    } else {
        // A handle on its node goes toward the other end, whose distance is its 100 %.
        json!({"dx": handle.chord.x * percent / 100.0, "dy": handle.chord.y * percent / 100.0})
    };
    let on = json!({"glyph": target["glyph"], "layer": target["layer"], "side": target["side"], "handle": handle.at});
    cx.run("selection.setHandleVector", with(on, place));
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

/// One of the eight pictures: a quarter curve, the rounder the lower its step; `on` for the one the curves are on. `true`
/// when it was pressed.
fn picture(ui: &mut Ui, step: u8, enabled: bool, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(PICTURE, PICTURE), if enabled { Sense::click() } else { Sense::hover() });
    let name = format!("Step {step}");
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name.clone()));
    let look = Look::of(ui);
    if on {
        ui.painter().rect_filled(rect, size::RADIUS, look.soft);
    } else if enabled && response.hovered() {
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
    let colour = match (enabled, on) {
        (false, _) => look.edge,
        (true, true) => look.hold,
        (true, false) => look.text,
    };
    ui.painter().add(CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, Stroke::new(1.5, colour)));
    let clicked = enabled && response.clicked() && fresh(ui);
    response.on_hover_text(name);
    clicked
}
