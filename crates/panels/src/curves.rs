//! 20.1.2 Curves: how round or square the selected curves are. Two fields for the two handles, the button that makes
//! them even, eight shapes, and below them a line for each length, which can be dragged (`rows`).

mod rows;

use std::collections::HashMap;

use egui::epaint::CubicBezierShape;
use egui::{Align, Color32, Layout, Rect, ScrollArea, Sense, Stroke, StrokeKind, pos2, vec2};
use glyphcraft_kit::controls::{fresh, icon_button};
use glyphcraft_kit::engine::cmd::fit_curve::{DEFAULT_RANGE, font_range};
use glyphcraft_kit::engine::model::{Font, Path, Shape};
use glyphcraft_kit::{Cx, Look, Part, Ui, Value, gap, json, size, state};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::{Line, Num};

use crate::target::{side, with};
use rows::{Rows, Track};

/// The room at both sides.
const EDGE: f32 = 12.0;
/// The side of one of the eight pictures, its cell, and how far the handles reach in the first and the last of them.
const PICTURE: f32 = 26.0;
/// The narrowest cell that lets all eight stand in one row.
const NARROWEST: f32 = 20.0;
const CELL: f32 = 34.0;
const ROUND: f32 = 0.4;
const SQUARE: f32 = 0.95;
/// From the sign of a row to its lines.
const SIGN: f32 = size::ICON + 6.0;
/// The first and the second handle: how the commands call them, the icon and the name of the row.
const SIGNS: [(&str, &str, &str); 2] = [("first", "handle-in", "First Handles"), ("second", "handle-out", "Second Handles")];
/// The narrowest field.
const FIELD: f32 = 54.0;
/// Percentages closer than this count as the same.
const SAME: f64 = 0.5;
/// How far rounding to the grid moves a handle along its line, in steps of the grid.
const ROUNDING: f64 = 0.71;

/// A handle of a selected curve.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Handle {
    percent: f64,
    /// How far the grid can have moved it from the length it was given, in percent.
    rounding: f64,
}

/// A selected curve.
#[derive(Clone, Debug, PartialEq)]
struct Curve {
    /// Its path and the node it ends at, as the commands name it.
    end: [usize; 2],
    /// The numbers of its two handles in the path, and where they are.
    nodes: [usize; 2],
    places: [[f64; 2]; 2],
    handles: [Handle; 2],
    /// One of its handles, its path or the letter is locked.
    locked: bool,
}

#[derive(Default)]
pub struct Curves {
    lengths: Asked,
    rows: Rows,
    /// The curves of the last answer, until there is one about what is selected now.
    last: Vec<Curve>,
}

impl Part for Curves {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let target = selected(cx);
        let answer = target.as_ref().and_then(|target| self.lengths.get(ui, cx, "fitCurve.getHandleLength", target));
        let percents = answer.as_deref().map(percents).unwrap_or_default();
        let on = !percents.is_empty();
        // An answer can be older than the selection; its places would name other nodes then.
        let fresh_answer = answer.as_ref().filter(|answer| target.as_ref() == Some(&*answer.asked));
        let now = fresh_answer.is_some();
        match fresh_answer {
            Some(answer) => self.last = curves(cx, &answer.value),
            None if !on => self.last.clear(),
            None => {}
        }
        let step_now = cx.font().filter(|_| now).and_then(|font| step_of(font, &self.last));
        let range = cx.font().and_then(font_range).unwrap_or(DEFAULT_RANGE);
        ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.add_space(EDGE);
            let wide = (ui.available_width() - 2.0 * EDGE).max(0.0);
            let of = target.as_ref().map(Value::to_string).unwrap_or_default();
            let top = ui.cursor().top();
            // The shapes and the lines below them begin beside the signs of the rows.
            let room = (wide - SIGN).max(0.0);
            let track = Track { left: ui.cursor().left() + EDGE + SIGN, cell: room / 8.0, range };
            self.rows.go_on(ui, cx, target.as_ref(), track, self.lengths.is_current());
            let step_now = self.rows.step().or(step_now);
            line(ui, size::control(), |ui| {
                ui.spacing_mut().item_spacing.x = gap::xs();
                let field = ((wide - size::control() - 2.0 * gap::xs()) / 2.0).max(FIELD);
                handle_field(ui, cx, target.as_ref(), &percents, 0, &of, field, self.rows.drags(0));
                if icon_button(ui, "compare", "Balance Handles", on)
                    && let Some(target) = &target
                {
                    cx.run("fitCurve.balanceHandles", target.clone());
                }
                handle_field(ui, cx, target.as_ref(), &percents, 1, &of, field, self.rows.drags(1));
            });
            if !on {
                let fields = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top());
                let over = ui.interact(fields, ui.scope_id().with("nothing to fit"), Sense::hover());
                over.on_hover_text("Select a handle, or the nodes at both ends of a curve");
            }
            ui.add_space(8.0);
            // The eight shapes spread over the width, in rows of four where eight have no room.
            let per_row: u8 = if room >= 8.0 * NARROWEST { 8 } else { 4 };
            let cell = room / f32::from(per_row);
            for first in (1..=8_u8).step_by(usize::from(per_row)) {
                line(ui, CELL, |ui| {
                    ui.add_space(SIGN);
                    for step in first..first.saturating_add(per_row) {
                        let length = range.0 + (range.1 - range.0) * f64::from(step.saturating_sub(1)) / 7.0;
                        if picture(ui, step, length, cell, on, step_now == Some(step))
                            && let Some(target) = &target
                        {
                            cx.run("fitCurve.applyStep", with(target.clone(), json!({"step": step})));
                        }
                    }
                });
            }
            self.rows.show(ui, target.as_ref(), &self.last, track, now);
            ui.add_space(EDGE - 4.0);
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
    (!tab.selection.points.is_empty()).then(|| json!({"glyph": glyph, "layer": layer, "side": side(cx), "points": tab.selection.points}))
}

/// The two percentages of each curve of the answer.
fn percents(answer: &Value) -> Vec<[f64; 2]> {
    let segments = answer["segments"].as_array().map(Vec::as_slice).unwrap_or_default();
    segments.iter().filter_map(|segment| Some([segment["percents"][0].as_f64()?, segment["percents"][1].as_f64()?])).collect()
}

/// The shortest and the longest handle of one side, in whole percent.
fn ends(percents: &[[f64; 2]], which: usize) -> Option<(f64, f64)> {
    let all = || percents.iter().filter_map(|pair| pair.get(which).copied());
    Some((all().reduce(f64::min)?.round(), all().reduce(f64::max)?.round()))
}

/// What was typed into a field of several percentages, as one number.
fn typed(words: &str) -> Option<f64> {
    let number = words.trim().trim_end_matches('%').trim().replace(',', ".");
    number.parse::<f64>().ok().filter(|number| number.is_finite())
}

/// The field for the first or the second handle of every selected curve: a number, or the shortest and the longest where they
/// differ. `lit`: a line of it is being dragged.
#[allow(clippy::too_many_arguments)]
fn handle_field(ui: &mut Ui, cx: &Cx<'_>, target: Option<&Value>, percents: &[[f64; 2]], which: usize, of: &str, width: f32, lit: bool) {
    let name = if which == 0 { "First Handle" } else { "Second Handle" };
    let Some((handle, icon, _)) = SIGNS.get(which).copied() else { return };
    let place = Rect::from_min_size(pos2(ui.cursor().left(), ui.max_rect().center().y - size::control() / 2.0), vec2(width, size::control()));
    let ends = ends(percents, which);
    // The grid can part handles that are dragged together: the field stays the same one until the button is let go.
    let entered = match ends {
        Some((low, high)) if low != high && !Num::dragged(ui, name) => {
            let words = format!("{low}–{high} %");
            let entered = Line::new(name, Some(&words)).icon(icon).of(of).show(ui, width);
            entered.filter(|entered| *entered != words).as_deref().and_then(typed)
        }
        _ => {
            let field = Num::maybe(name, ends.map(|ends| ends.0)).icon(icon).between(1.0, 100.0);
            field.decimals(0).unit("%").enabled(ends.is_some()).of(of).show(ui, width)
        }
    };
    if lit {
        ui.painter().rect_stroke(place, size::RADIUS, Stroke::new(1.0, Look::of(ui).hold), StrokeKind::Inside);
    }
    if let Some((percent, target)) = entered.zip(target) {
        cx.run("fitCurve.setHandleLength", with(target.clone(), json!({"percent": percent.clamp(1.0, 100.0), "handle": handle})));
    }
}

/// A row `height` high, in from the left edge.
fn line(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(height);
        ui.add_space(EDGE);
        add(ui);
    });
}

/// Where each curve of a path begins, and its handles, by the node it ends at.
type Ends = HashMap<usize, (usize, Vec<usize>)>;

/// The curves of the answer.
fn curves(cx: &Cx<'_>, answer: &Value) -> Vec<Curve> {
    let open = || {
        let (id, font) = (cx.layer()?, cx.font()?);
        let glyph = font.glyph(cx.tab()?.open_letter()?)?;
        Some((glyph.info.locked, glyph.layers.iter().find(|layer| layer.id == id)?, grid(font)))
    };
    let Some((locked, layer, grid)) = open() else { return Vec::new() };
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
        let handle = |node: usize, percent: &Value, own: usize| {
            let (percent, length) = (percent.as_f64()?, (place(node)? - place(own)?).hypot());
            let rounding = if length > 0.0 { ROUNDING * grid * percent / length } else { 0.0 };
            Some(Handle { percent, rounding })
        };
        let percents = &segment["percents"];
        let fixed = |node: usize| path.nodes.get(node).is_some_and(|node| node.locked);
        Some(Curve {
            end: [shape, end],
            nodes: [first, second],
            places: [first, second].map(|node| place(node).map_or([0.0; 2], |at| [at.x, at.y])),
            handles: [handle(first, &percents[0], *start)?, handle(second, &percents[1], end)?],
            locked: locked || path.info.locked || fixed(first) || fixed(second),
        })
    };
    answer["segments"].as_array().into_iter().flatten().filter_map(&mut one).collect()
}

/// The step of the grid that nodes are rounded to.
fn grid(font: &Font) -> f64 {
    let settings = &font.info.settings;
    settings.grid_length.unwrap_or(1.0) / settings.grid_sub_division.unwrap_or(1.0).max(1.0)
}

/// Which of the eight steps every one of the handles is on, but for the rounding to the grid.
fn step_of(font: &Font, curves: &[Curve]) -> Option<u8> {
    let all = || curves.iter().flat_map(|curve| &curve.handles);
    let mean = all().map(|handle| handle.percent).sum::<f64>() / (2 * curves.len()) as f64;
    let (low, high) = font_range(font).unwrap_or(DEFAULT_RANGE);
    let percent = |step: u8| low + (high - low) * f64::from(step.saturating_sub(1)) / 7.0;
    let nearest = (1..=8_u8).min_by(|a, b| (percent(*a) - mean).abs().total_cmp(&(percent(*b) - mean).abs()))?;
    let on = |handle: &Handle| (handle.percent - percent(nearest)).abs() <= handle.rounding.max(SAME);
    (!curves.is_empty() && all().all(on)).then_some(nearest)
}

/// One of the eight pictures in a cell `width` wide: a quarter curve, the rounder the lower its step; `on` for the one
/// the curves are on. `true` when it was pressed.
fn picture(ui: &mut Ui, step: u8, length: f64, width: f32, enabled: bool, on: bool) -> bool {
    let (cell, response) = ui.allocate_exact_size(vec2(width, CELL), if enabled { Sense::click() } else { Sense::hover() });
    let name = format!("Step {step}");
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, name.clone()));
    let look = Look::of(ui);
    let ground = Rect::from_center_size(cell.center(), vec2(width.min(30.0), CELL));
    if on {
        ui.painter().rect_filled(ground, size::RADIUS, look.chosen);
    } else if enabled && response.hovered() {
        ui.painter().rect_filled(ground, size::RADIUS, look.hover);
    }
    let side = (PICTURE - 4.0).min(width - 4.0);
    let inner = Rect::from_center_size(cell.center(), vec2(side, side));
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
    response.on_hover_text(format!("{} %", length.round()));
    clicked
}
