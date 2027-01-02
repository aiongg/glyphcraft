//! The two rows below the shapes: the lengths of the first handles above, of the second below, a line for each length. A line is
//! dragged to change every handle of that length.

use std::ops::RangeInclusive;

use egui::{CursorIcon, Modifiers, Rect, Sense, pos2, vec2};
use glyphcraft_kit::controls::fresh;
use glyphcraft_kit::{Cx, Look, Ui, Value, Way, icons, json, scrub, size, t};
use glyphcraft_widgets::gripped::{Gripped, in_letter, tell_letter};

use super::{Curve, EDGE, Handle, SAME, SIGNS};
use crate::target::with;

/// The height of a row.
const ROW: f32 = 20.0;
/// How far beside a line a press still takes it.
const REACH: f32 = 10.0;
/// How far the pointer goes before a press becomes a drag.
const STARTS: f32 = 2.0;
/// How far apart the lines stand that are beyond the range, at the edge.
const APART: f32 = 4.0;
/// How long the lines stay where they were let go, in seconds, while the font is asked for the new lengths.
const SETTLES: f64 = 0.3;

/// Where a percentage stands: below the shape with that length, others between two shapes or beyond the first and the last, as
/// far as the eight reach.
#[derive(Clone, Copy)]
pub(super) struct Track {
    pub left: f32,
    /// The width of one of the eight.
    pub cell: f32,
    pub range: (f64, f64),
}

impl Track {
    fn right(&self) -> f32 {
        self.left + 8.0 * self.cell
    }

    fn span(&self) -> f64 {
        (self.range.1 - self.range.0).max(SAME)
    }

    fn at(&self, percent: f64) -> f32 {
        let cells = 0.5 + ((percent - self.range.0) / self.span()) as f32 * 7.0;
        self.left + cells.clamp(0.0, 8.0) * self.cell
    }

    fn percent(&self, at: f32) -> f64 {
        let cells = f64::from((at.max(self.left).min(self.right()) - self.left) / self.cell.max(1.0));
        ((self.range.0 + (cells - 0.5) / 7.0 * self.span()) * 10.0).round() / 10.0
    }

    /// The lowest and the highest percentage that have a place of their own.
    fn ends(&self) -> (f64, f64) {
        let half = self.span() / 14.0;
        (self.range.0 - half, self.range.1 + half)
    }

    /// The length of the line that stood at `line`, dragged to `at`. One beyond the range keeps its length until it comes inwards.
    fn dragged(&self, percent: f64, line: f32, at: f32) -> f64 {
        let (low, high) = self.ends();
        let beyond = (percent > high && at >= line) || (percent < low && at <= line);
        if beyond { percent } else { self.percent(at).clamp(1.0, 100.0) }
    }

    /// The shape nearest to a length, and its own length.
    fn nearest(&self, percent: f64) -> (u8, f64) {
        let place = ((percent - self.range.0) / self.span() * 7.0).round().clamp(0.0, 7.0);
        ((place as u8).saturating_add(1), self.range.0 + (self.range.1 - self.range.0) * place / 7.0)
    }
}

/// One line: the curves whose handle has this length, by their places in the list.
#[derive(Clone, Debug, PartialEq)]
struct Mark {
    percent: f64,
    at: f32,
    curves: Vec<usize>,
    locked: bool,
}

/// The lines of the row `which`, without the curves `gone`. Handles whose lengths differ only as the grid rounds them share a line.
fn marks(curves: &[Curve], which: usize, gone: &[usize], track: Track) -> Vec<Mark> {
    let own = |(index, curve): (usize, &Curve)| Some((index, *curve.handles.get(which)?, curve.locked));
    let mut all: Vec<(usize, Handle, bool)> = curves.iter().enumerate().filter(|(index, _)| !gone.contains(index)).filter_map(own).collect();
    all.sort_by(|(_, a, own), (_, b, other)| own.cmp(other).then(a.percent.total_cmp(&b.percent)));
    let mut out: Vec<Mark> = Vec::new();
    // The lengths that every handle of the last line could have been given before the grid rounded it.
    let (mut low, mut high) = (f64::MIN, f64::MAX);
    for (index, handle, locked) in all {
        let (from, to) = (handle.percent - handle.rounding, handle.percent + handle.rounding);
        match out.last_mut() {
            Some(last) if last.locked == locked && from <= high && to >= low => {
                last.curves.push(index);
                (low, high) = (low.max(from), high.min(to));
            }
            _ => {
                out.push(Mark { percent: handle.percent, at: track.at(handle.percent), curves: vec![index], locked });
                (low, high) = (from, to);
            }
        }
    }
    let (first, last) = track.ends();
    side_by_side(out.iter_mut().filter(|mark| mark.percent < first).collect(), track, true);
    side_by_side(out.iter_mut().filter(|mark| mark.percent > last).collect(), track, false);
    out
}

/// Lines beyond the range stand side by side at the edge, the farthest outermost, so that each can be taken. They stay beyond the
/// first and the last shape.
fn side_by_side(mut beyond: Vec<&mut Mark>, track: Track, left: bool) {
    beyond.sort_by(|a, b| if left { a.percent.total_cmp(&b.percent) } else { b.percent.total_cmp(&a.percent) });
    let step = APART.min(track.cell / 2.0 / beyond.len().max(1) as f32);
    let mut at = if left { track.left } else { track.right() };
    for mark in beyond {
        mark.at = at;
        at += if left { step } else { -step };
    }
}

/// A line that is held.
struct Held {
    /// What the commands name: the letter and its drawing.
    target: Value,
    /// All curves as they were at the press.
    start: Vec<Curve>,
    row: usize,
    /// The curves whose handle is dragged.
    curves: Vec<usize>,
    percent: f64,
    line: f32,
    from: f32,
    moved: bool,
    /// The new length, and whether both handles of each curve get it. `None`: nothing is changed.
    now: Option<(f64, bool)>,
    /// What was shown last.
    sent: Option<(f64, bool)>,
    /// The shape ⇧ found.
    step: Option<u8>,
    frame: u64,
    /// When the button went up.
    over: Option<f64>,
}

impl Held {
    fn both(&self) -> bool {
        self.now.is_some_and(|(_, both)| both)
    }

    fn moves(&self, row: usize) -> bool {
        self.row == row || self.both()
    }

    fn params(&self, percent: f64, both: bool) -> Value {
        let ends: Vec<[usize; 2]> = self.curves.iter().filter_map(|curve| self.start.get(*curve)).map(|curve| curve.end).collect();
        let mut params = with(self.target.clone(), json!({"segments": ends, "percent": percent}));
        if let Some(params) = params.as_object_mut() {
            // The selected nodes would name the other curves too.
            params.remove("points");
            if let Some((handle, ..)) = SIGNS.get(self.row).filter(|_| !both) {
                params.insert("handle".to_owned(), (*handle).into());
            }
        }
        params
    }
}

#[derive(Default)]
pub(super) struct Rows {
    held: Option<Held>,
}

impl Rows {
    /// Goes on with the drag, before the panel is drawn. `current`: the lengths of the font as it is now are known.
    pub fn go_on(&mut self, ui: &Ui, cx: &Cx<'_>, target: Option<&Value>, track: Track, current: bool) {
        let Some(held) = &mut self.held else { return };
        let frame = ui.ctx().cumulative_frame_nr();
        let (down, at, modifiers, time) = ui.input(|input| (input.pointer.primary_down(), input.pointer.interact_pos(), input.modifiers, input.time));
        if let Some(over) = held.over {
            if frame > held.frame.saturating_add(1) && (current || time - over > SETTLES) {
                self.held = None;
            } else {
                ui.ctx().request_repaint();
            }
            return;
        }
        if !fresh(ui) {
            return;
        }
        // The panel was not there for a while: the window has ended the drag.
        if frame.saturating_sub(held.frame) > 1 {
            self.held = None;
            return;
        }
        held.frame = frame;
        let same = target == Some(&held.target);
        if let Some(at) = at.filter(|_| same && !scrub::own_drag_waits(ui.ctx())) {
            held.moved |= (at.x - held.from).abs() >= STARTS;
            if held.moved {
                (held.now, held.step) = wanted(track, (held.percent, held.line), held.line + at.x - held.from, modifiers);
            }
        }
        let over = !down || !same;
        let escaped = scrub::own_drag(ui, held.now.is_none(), over);
        if escaped {
            (held.now, held.step) = (None, None);
        }
        if over || escaped {
            held.over = Some(time);
            ui.ctx().request_repaint();
        }
        if held.now != held.sent {
            held.sent = held.now;
            if let Some((percent, both)) = held.now {
                cx.run("fitCurve.setHandleLength", held.params(percent, both));
            }
        }
    }

    /// The shape that ⇧ found.
    pub fn step(&self) -> Option<u8> {
        self.held.as_ref()?.step
    }

    /// Whether the field of the first or the second handle shows what is dragged.
    pub fn drags(&self, row: usize) -> bool {
        self.held.as_ref().is_some_and(|held| held.over.is_none() && held.now.is_some() && held.moves(row))
    }

    /// Draws the two rows. `on`: the curves are those selected now, and can be taken.
    pub fn show(&mut self, ui: &mut Ui, target: Option<&Value>, curves: &[Curve], track: Track, on: bool) {
        let look = Look::of(ui);
        let on = on && !curves.is_empty();
        let mut rooms = Vec::new();
        for (row, (_, icon, name)) in SIGNS.into_iter().enumerate() {
            let (room, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::hover());
            let takes = Rect::from_min_max(pos2(track.left - REACH, room.top()), pos2(track.right() + REACH, room.bottom()));
            let response = ui.interact(takes, ui.scope_id().with(("lengths", row)), if on { Sense::click_and_drag() } else { Sense::hover() });
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, on, t(name)));
            rooms.push((row, icon, room, response));
        }
        let held = self.held.as_ref();
        let shown = held.map_or(curves, |held| &held.start);
        // The lines of each row that stay.
        let lines: Vec<Vec<Mark>> = (0..SIGNS.len())
            .map(|row| {
                let gone = held.filter(|held| held.moves(row)).map(|held| held.curves.as_slice()).unwrap_or_default();
                marks(shown, row, gone, track)
            })
            .collect();
        let (pointer, both, down, pressed) =
            ui.input(|input| (input.pointer.latest_pos(), input.modifiers.alt, input.pointer.any_down(), input.pointer.primary_pressed()));
        let under = rooms.iter().filter(|_| on && held.is_none() && (!down || pressed)).find_map(|(row, _, _, response)| {
            let at = pointer.filter(|_| response.contains_pointer())?.x;
            let free = lines.get(*row)?.iter().filter(|mark| !mark.locked && (mark.at - at).abs() <= REACH);
            free.min_by(|a, b| (a.at - at).abs().total_cmp(&(b.at - at).abs())).map(|mark| (*row, mark.clone()))
        });
        let touched = in_letter(ui).filter(|_| held.is_none());
        for (row, icon, room, _) in &rooms {
            let (row, middle) = (*row, room.center().y);
            let live = held.is_some_and(|held| held.over.is_none() && held.now.is_some() && held.moves(row));
            let ink = match (live, shown.is_empty()) {
                (true, _) => look.hold,
                (_, true) => look.edge,
                _ => look.icon,
            };
            let sign = Way::of(*room).pos(pos2(room.left() + EDGE + size::ICON / 2.0, middle));
            icons::paint(ui.painter(), sign, icon, size::ICON, ink);
            ui.painter().hline(track.left..=track.right(), middle, egui::Stroke::new(1.0, look.line));
            let paint = |at: f32, strong: bool, color| {
                let place = Rect::from_center_size(pos2(at, middle), if strong { vec2(4.0, 14.0) } else { vec2(2.0, 10.0) });
                ui.painter().rect_filled(place, place.width() / 2.0, color);
            };
            for mark in lines.get(row).into_iter().flatten() {
                let of_letter = |curve: &usize| {
                    let own = shown.get(*curve).and_then(|curve| Some((curve.end[0], *curve.nodes.get(row)?)));
                    touched.is_some() && own == touched
                };
                let pointed = under.as_ref().is_some_and(|(of, line)| {
                    if *of == row { line == mark } else { both && mark.curves.iter().any(|curve| line.curves.contains(curve)) }
                });
                let color = if mark.locked { look.dot } else { look.hand };
                paint(mark.at, pointed || mark.curves.iter().any(of_letter), color);
            }
            if let Some(held) = held.filter(|held| held.moves(row)) {
                if live && !held.both() {
                    // Where it was.
                    paint(held.line, false, look.hand.gamma_multiply(0.4));
                }
                let beyond = |percent: f64| percent == held.percent;
                let at = held.now.filter(|(percent, _)| !beyond(*percent)).map_or(held.line, |(percent, _)| track.at(percent));
                paint(at, held.over.is_none(), look.hand);
            }
        }
        let mut gripped = None;
        if let Some((row, mark)) = under {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            gripped = Some(grip(shown, &mark.curves, if both { 0..=1 } else { row..=row }, false, false));
            let own = rooms.get(row).is_some_and(|(_, _, _, response)| response.is_pointer_button_down_on());
            if let (Some(at), Some(target), true) = (pointer, target, pressed && own && fresh(ui)) {
                scrub::own_drag_begins(ui.ctx());
                self.held = Some(Held {
                    target: target.clone(),
                    start: curves.to_vec(),
                    row,
                    curves: mark.curves,
                    percent: mark.percent,
                    line: mark.at,
                    from: at.x,
                    moved: false,
                    now: None,
                    sent: None,
                    step: None,
                    frame: ui.ctx().cumulative_frame_nr(),
                    over: None,
                });
            }
        }
        if let Some(held) = self.held.as_ref().filter(|held| held.over.is_none()) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            // A key that is pressed or let go while the pointer rests counts too, and so does a window that takes the panel away.
            ui.ctx().request_repaint();
            let rows = if held.both() { 0..=1 } else { held.row..=held.row };
            gripped = Some(grip(&held.start, &held.curves, rows, true, held.now.is_some()));
        }
        tell_letter(ui, gripped);
    }
}

/// The length for the line dragged to `at`, for one handle or for both, and the shape that ⇧ finds.
fn wanted(track: Track, (percent, line): (f64, f32), at: f32, modifiers: Modifiers) -> (Option<(f64, bool)>, Option<u8>) {
    let new = track.dragged(percent, line, at);
    if modifiers.shift {
        let (step, percent) = track.nearest(new);
        return (Some((percent, modifiers.alt)), Some(step));
    }
    // Back where it was, each handle has its own length again.
    let back = !modifiers.alt && ((at - line).abs() < STARTS / 2.0 || new == percent);
    ((!back).then_some((new, modifiers.alt)), None)
}

fn grip(all: &[Curve], curves: &[usize], rows: RangeInclusive<usize>, held: bool, moved: bool) -> Gripped {
    let of = |curve: &Curve| {
        let handles = curve.nodes.into_iter().zip(curve.places).enumerate().filter(|(row, _)| rows.contains(row));
        handles.map(|(_, (node, place))| ((curve.end[0], node), place)).collect::<Vec<_>>()
    };
    Gripped { handles: curves.iter().filter_map(|curve| all.get(*curve)).flat_map(of).collect(), held, moved }
}
