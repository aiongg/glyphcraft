//! The strip of the axes at the bottom: every axis with its name, its number and a track, and as many as fit open, with the
//! held letter drawn at every stop. The axis the row of weights runs along has the weights as stops; a further axis has the
//! places where something is drawn. The other axes stand closed at the right, two
//! under each other; a press on a head opens its axis and closes the one unused longest. The parts of an axis are in
//! [`super::scales`].

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align, Align2, Galley, Id, Painter, Rect, ScrollArea, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use glyphcraft_model::{Font, axes};
use serde_json::json;

use super::blend::{self, Bad};
use super::scales::{self, Axis, Dot, Stands};
use super::{FrameWords, Places};
use crate::app::GlyphCraftApp;
use crate::places::edit::missing::MissingWords;
use crate::places::kit::controls::shortcut;
use crate::places::kit::text::lay_in;
use crate::places::kit::way::{self, Way};
use crate::places::kit::{Icon, icon, icon_button, lay, part, press_on};
use crate::places::shared::doc::Doc;
use crate::places::shared::line::{Line, Stage};
use crate::places::shared::missing;
use crate::places::shared::part_names::PartWords;
use crate::places::shared::weights::{self, APART, Weight};
use crate::places::tokens::{Look, font, gap, size};
use crate::places::weights::{WeightsWords, add, names};
use crate::places::{Place, PlaceCx, edit};

/// The least room of a stop at the usual size of words, and the room that is asked for it; more stops than fit scroll with
/// the held one.
const COLUMN: f32 = 43.0;
const WIDE: f32 = 66.0;
/// The size of the sign at a style that is missing.
const SIGN: f32 = 12.0;
/// Of an axis with more stops than these the others may scroll.
const MOST: usize = 9;
/// The least width of an open axis, and the width of a closed one.
const OPEN: f32 = 172.0;
const CLOSED: f32 = 168.0;
/// Under this width an open axis has the small head.
const SMALL: f32 = 210.0;
/// The room for the buttons at the right end.
const TOOLS: f32 = 44.0;
/// The margins of an axis: at its sides, over its head and under its track.
const SIDE: f32 = 10.0;
const TOP: f32 = 6.0;
const BOTTOM: f32 = 8.0;
const TRACK: f32 = 18.0;

/// The least room between the labels of two stops, and under them.
const ROOM: f32 = 4.0;
const FOOT: f32 = 4.0;
/// Where the letters stand in a room of this height over the labels; in a lower one they are smaller.
const FULL: f32 = 64.0;
const BASELINE: f32 = 46.0;
/// How long an axis that is animated takes from one end to the other, in seconds, at how many places it stops on the way,
/// and the time between two looks at the clock.
const SWEEP: f64 = 2.0;
const PLACES: f64 = 60.0;
const FRAME: f64 = 1.0 / 30.0;

/// How the stops share an axis.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shares {
    /// How many show, and the room of each.
    fit: usize,
    column: f32,
    /// Every stop shows its name; else every one shows its number. All stops are alike.
    names: bool,
}

impl Shares {
    /// Shares `inside` points among the stops whose names are so wide. `size` is that of the words, in points.
    fn of(widths: &[f32], inside: f32, size: f32) -> Shares {
        let least = COLUMN * size / size::CAPTION;
        let fit = ((inside / least).floor() as usize).clamp(1, widths.len().max(1));
        let column = inside / fit as f32;
        Shares { fit, column, names: widths.iter().all(|name| *name <= column - ROOM) }
    }
}

/// Which axes stand open, and how wide.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    /// The open ones with their widths, in the order of the axes.
    open: Vec<(usize, f32)>,
    closed: Vec<usize>,
}

impl Shown {
    /// Shares `width` points among axes with so many `stops`. `rank` has their places, the one used last first: as many of
    /// them as fit stand open, one at least, and the open ones share what the closed ones leave.
    fn of(stops: &[usize], rank: &[usize], width: f32) -> Shown {
        let count = |i: &usize| stops.get(*i).copied().unwrap_or(1).clamp(1, MOST) as f32;
        let aside = |open: usize| stops.len().saturating_sub(open).div_ceil(2) as f32 * CLOSED;
        let need = |open: usize| rank.iter().take(open).map(|i| OPEN.max(count(i) * COLUMN + 2.0 * SIDE)).sum::<f32>() + aside(open);
        let fit = (1..=rank.len()).rev().find(|open| need(*open) <= width).unwrap_or(1);
        let mut open: Vec<usize> = rank.iter().take(fit).copied().collect();
        open.sort_unstable();
        let closed = (0..stops.len()).filter(|i| !open.contains(i)).collect();
        let room = (width - aside(fit)).max(OPEN.min(width)).max(0.0);
        let all = open.iter().map(count).sum::<f32>().max(1.0);
        let column = ((room - 2.0 * SIDE * fit as f32) / all).min(WIDE);
        let wanted = |i: &usize| OPEN.max(count(i) * column);
        let over = open.iter().map(wanted).sum::<f32>() - room;
        let spare = open.iter().map(|i| wanted(i) - OPEN).sum::<f32>();
        let share = |i: &usize| {
            if over <= 0.0 {
                wanted(i) - over * count(i) / all
            } else if spare >= over {
                wanted(i) - over * (wanted(i) - OPEN) / spare
            } else {
                room / fit as f32
            }
        };
        let open = open.iter().map(|i| (*i, share(i))).collect();
        Shown { open, closed }
    }
}

/// The places of the axes `tags`, those in `used` first, as they stand there.
fn rank(tags: &[&str], used: &[String]) -> Vec<usize> {
    let mut rank: Vec<usize> = (0..tags.len()).collect();
    rank.sort_by_key(|i| used.iter().position(|tag| tags.get(*i) == Some(&tag.as_str())).unwrap_or(usize::MAX));
    rank
}

/// Where the strip was led to: a place on the axis of the font, or a weight of a font without axes.
struct To {
    axis: Option<usize>,
    v: f64,
    /// It is on its way: the button is down, or the axis is animated.
    drag: bool,
}

pub fn show(ui: &mut Ui, row: Rect, places: &mut Places, app: &mut GlyphCraftApp, second: bool) {
    let bad = blend::of(places, app, second);
    let to = places.with(app, second, |made, cx| {
        let tools = Rect::from_min_max(pos2((row.right() - TOOLS).max(row.left()), row.top() + 1.0), row.max);
        let at = made.drawn_at(cx);
        let room = Rect::from_min_max(pos2(row.left(), row.top() + 1.0), pos2(tools.left(), row.bottom()));
        let (room, tools) = (Way::of(row).rect(room), Way::of(row).rect(tools));
        // An axis runs to the right in every language, and so do the weights on it.
        let to = way::as_it_is(|| strip(ui, room, &bad, at.as_deref(), &*made, cx));
        let below = add_style(ui, tools, cx);
        let swept = animate(ui, below, cx, to.is_some());
        to.or(swept).map(|to| (to, at))
    });
    let Some(Some((To { axis, v, drag }, at))) = to else { return };
    let Some(axis) = axis else {
        places.with(app, second, |_, cx| {
            if let Some(to) = cx.view.at(v.round().max(0.0) as usize).weight().map(|weight| weight.stand()) {
                cx.move_to(to);
            }
        });
        return;
    };
    let Some(held) = places.stand_of(&app.view.state, second) else { return };
    // The weight of the drawing that shows is chosen while one between the weights shows in its place.
    if at.as_ref().and_then(|at| at.get(axis)).is_some_and(|at| (at - v).abs() < APART) {
        return;
    }
    let there = held.with(axis, v);
    places.with(app, second, |_, cx| {
        let here = |weight: &&Weight| weight.location.iter().zip(there.values()).all(|(a, b)| (a - b).abs() < APART);
        let master = cx.view.doc.weights.iter().find(here).and_then(|weight| weight.drawn.clone());
        if let Some(id) = master {
            edit::layers::show_own(cx, &id);
            ui.ctx().request_repaint();
        }
    });
    if held.values().get(axis).is_some_and(|at| drag || *at != v) {
        // Edit lays its lines out as soon as one moves, and the canvas is drawn after the row: the letters there are made first.
        places.store.follow(&mut app.session, places.held_places_with(&app.view.state, second, &there));
        if drag {
            places.settle(app);
            places.with(app, second, |_, cx| cx.drag_to(there));
        } else {
            places.move_to(app, second, there);
        }
        ui.ctx().request_repaint();
    }
}

/// The axes in `rect`, each at its place of `at` where the drawing that shows stands between the weights.
/// Returns where one of them was led to.
fn strip(ui: &mut Ui, rect: Rect, bad: &[Bad], at: Option<&[f64]>, made: &dyn Place, cx: &mut PlaceCx<'_>) -> Option<To> {
    let look = Look::of(ui);
    let words = Env::of(ui).words::<FrameWords>();
    let doc = std::rc::Rc::clone(&cx.view.doc);
    let mut list = scales::of(ui, &doc, cx.view.weight, bad, words.axis.as_str());
    for axis in list.iter_mut().filter(|axis| axis.numbers) {
        axis.scale.at = at.and_then(|at| at.get(axis.scale.axis)).copied().unwrap_or(axis.scale.at);
    }
    let used_id = cx.slot.with("axes used");
    let mut used: Vec<String> = ui.data(|d| d.get_temp(used_id)).unwrap_or_default();
    let tags: Vec<&str> = list.iter().map(|axis| axis.scale.tag.as_str()).collect();
    let stops: Vec<usize> = list.iter().map(|axis| axis.stops.len()).collect();
    // While something is dragged every axis of the font stays where it is: the row can have more weights at another width.
    let shown_id = cx.slot.with(("axes shown", doc.id));
    let still = ui.data(|d| d.get_temp::<(f32, usize, Shown)>(shown_id)).filter(|_| ui.input(|i| i.pointer.any_down()));
    let still = still.filter(|(width, count, _)| *width == rect.width() && *count == list.len());
    let shown = still.map_or_else(|| Shown::of(&stops, &rank(&tags, &used), rect.width()), |(_, _, shown)| shown);
    ui.data_mut(|d| d.insert_temp(shown_id, (rect.width(), list.len(), shown.clone())));
    let can = !shown.closed.is_empty();
    let mut to = None;
    // The axis that was used in this pass.
    let mut now: Option<&str> = None;
    let drag = ui.input(|i| i.pointer.any_down());
    let mut led = |axis: &Axis, v: f64| to = Some(To { axis: axis.numbers.then_some(axis.scale.axis), v, drag });

    let mut x = rect.left();
    for (i, width) in &shown.open {
        let Some(axis) = list.get(*i) else { continue };
        let room = Rect::from_x_y_ranges(x..=x + width, rect.y_range());
        x = room.right();
        let id = cx.slot.with(("axis", &axis.scale.tag));
        let inside = room.shrink2(vec2(SIDE.min(width / 2.0), 0.0));
        let top = Rect::from_min_size(pos2(inside.left(), room.top() + TOP), vec2(inside.width(), size::control()));
        let did = scales::head(ui, top, id, axis, Stands { open: true, can, small: *width < SMALL }, &words);
        let below = Rect::from_min_max(pos2(inside.left(), top.bottom().min(room.bottom())), pos2(inside.right(), room.bottom()));
        let went = columns(ui, below, id, axis, bad, made, cx);
        if did.pressed || did.to.is_some() || went.is_some() {
            now = Some(axis.scale.tag.as_str());
        }
        if let Some(v) = did.to.or(went) {
            led(axis, v);
        }
        ui.painter().vline(room.right() - 0.5, room.y_range(), look.rule());
    }
    if can {
        let room = Rect::from_min_max(pos2(x, rect.top()), rect.max);
        let all = vec2(shown.closed.len().div_ceil(2) as f32 * CLOSED, rect.height());
        let mut closed = |ui: &mut Ui, left: f32| {
            for (n, i) in shown.closed.iter().enumerate() {
                let Some(axis) = list.get(*i) else { continue };
                let half = vec2(CLOSED, all.y / 2.0);
                let cell = Rect::from_min_size(pos2(left + (n / 2) as f32 * CLOSED, room.top() + (n % 2) as f32 * half.y), half);
                let (pressed, v) = closed_axis(ui, cell, cx.slot.with(("axis", &axis.scale.tag)), axis, &words);
                if pressed {
                    now = Some(axis.scale.tag.as_str());
                }
                if let Some(v) = v {
                    led(axis, v);
                }
                ui.painter().vline(cell.right() - 0.5, room.y_range(), look.rule());
                if n % 2 == 0 {
                    ui.painter().hline(cell.x_range(), cell.bottom() - 0.5, look.rule());
                }
            }
        };
        part(ui, room, (cx.slot, "axes closed"), egui::Layout::left_to_right(Align::Min), |ui| {
            if all.x <= room.width() + 0.5 {
                closed(ui, room.left());
            } else {
                ScrollArea::horizontal().id_salt("axes closed").auto_shrink([false, false]).show(ui, |ui| {
                    let left = ui.allocate_space(all).1.left();
                    closed(ui, left);
                });
            }
        });
    }
    if let Some(tag) = now {
        used.retain(|other| other != tag);
        used.insert(0, tag.to_string());
        ui.data_mut(|d| d.insert_temp(used_id, used));
        ui.ctx().request_repaint();
    }
    to
}

/// An axis with head and track only. Returns whether its head was pressed, and where it was led to.
fn closed_axis(ui: &mut Ui, cell: Rect, id: Id, axis: &Axis, words: &FrameWords) -> (bool, Option<f64>) {
    let inside = cell.shrink2(vec2(SIDE, 0.0));
    let top = Rect::from_min_size(pos2(inside.left(), cell.top() + TOP - 1.0), vec2(inside.width(), size::control()));
    let did = scales::head(ui, top, id, axis, Stands { open: false, can: true, small: true }, words);
    let area = Rect::from_min_size(pos2(inside.left(), top.bottom() + 2.0), vec2(inside.width(), TRACK));
    let (from, to) = (area.left() + 7.0, area.right() - 7.0);
    let (low, high) = axis.scale.ends();
    let x = |v: f64| if high > low { from + (to - from) * ((v - low) / (high - low)) as f32 } else { from };
    let dots: Vec<Dot> = axis.stops.iter().map(|stop| Dot { v: stop.v, x: x(stop.v), drawn: stop.drawn, bad: stop.bad }).collect();
    let (_, went) = scales::track(ui, area, id.with("track"), axis, &dots, scales::Line { filled: true, ..scales::Line::default() });
    (did.pressed, did.to.or(went))
}

/// The held letter at the stops of an open axis, and the track under them. Returns where the axis was led to.
fn columns(ui: &mut Ui, rect: Rect, id: Id, axis: &Axis, bad: &[Bad], made: &dyn Place, cx: &mut PlaceCx<'_>) -> Option<f64> {
    let look = Look::of(ui);
    let count = axis.stops.len();
    let held = cx.view.weight().cloned()?;
    let on = |v: f64| (v - axis.scale.at).abs() < APART;
    // Measured for every stop, so that the labels stay as they are when the axis scrolls.
    let face = font(size::CAPTION);
    let laid: Vec<Arc<Galley>> = axis.stops.iter().map(|stop| lay(ui.painter(), &stop.name, face.clone(), look.quiet)).collect();
    let widths: Vec<f32> = laid.iter().map(|name| name.size().x).collect();
    let Shares { fit, column, names: named } = Shares::of(&widths, rect.width(), face.size);
    // While the track is dragged the stops stand still under the pointer.
    let track_id = id.with("track");
    let place = scales::along(axis.stops.iter().enumerate().map(|(i, stop)| (stop.v, i as f64)), axis.scale.at);
    let shows = |first: &usize| place >= *first as f64 && place <= (*first + fit - 1) as f64;
    let still = ui.data(|d| d.get_temp::<usize>(track_id)).filter(shows);
    let first = still.unwrap_or_else(|| (place.round() as usize).saturating_sub(fit / 2)).min(count.saturating_sub(fit));

    let track = Rect::from_min_max(pos2(rect.left(), (rect.bottom() - BOTTOM - TRACK).max(rect.top())), pos2(rect.right(), rect.bottom() - BOTTOM));
    let high = track.top() - rect.top();
    // The letters have what the labels leave.
    let line = laid.iter().map(|name| name.size().y).fold(0.0, f32::max);
    let over = high - FOOT - line;
    let part = (over / FULL).clamp(0.2, 1.0);
    let mut to = None;
    let mut dots = Vec::with_capacity(fit);
    let stacks = made.weight_cluster(&held, cx).is_some();
    let frame = Env::of(ui).words::<FrameWords>();
    let told = missing::of(ui.ctx(), cx.slot, &cx.glyph).filter(|_| cx.place == edit::DEF.id);
    let named_master = told.as_ref().and_then(|told| told.cause.as_ref()).map(|cause| cause.master.as_str());
    for (n, (i, stop)) in axis.stops.iter().enumerate().skip(first).take(fit).enumerate() {
        let on = on(stop.v);
        let cell = Rect::from_min_size(pos2(rect.left() + n as f32 * column, rect.top()), vec2(column, high));
        dots.push(Dot { v: stop.v, x: cell.center().x, drawn: stop.drawn, bad: stop.bad });
        let (press_id, called) = match stop.weight {
            Some(weight) => (cx.slot.with(("weight", weight)), cx.view.doc.weights.get(weight).map_or_else(|| stop.name.clone(), |w| w.name.clone())),
            None => (id.with(("stop", i)), format!("{} {}", axis.name, stop.name)),
        };
        let mut response = press_on(ui, cell, press_id, &called, true, on);
        if on {
            ui.painter().rect_filled(cell, look.radius, look.soft);
        } else if response.hovered() {
            ui.painter().rect_filled(cell, look.radius, look.hover);
        }
        let names = made.weight_letters(cx);
        let view = stop.weight.map_or_else(|| cx.view.clone(), |weight| cx.view.at(weight));
        let mut weight = match stop.weight {
            Some(_) => view.weight().cloned()?,
            None => weights::moved(&view.doc.font, &held, axis.scale.axis, stop.v),
        };
        if stacks && stop.weight.is_none() {
            // What stands on a letter stands where the drawings of this place have it, not those of the held one.
            weight.blend = weight.drawn.clone().map_or_else(|| cx.blend(&weight.location), |id| vec![(id, 1.0)]);
        }
        let cluster = if stacks { made.weight_cluster(&weight, cx) } else { None };
        let letters = match (&cluster, stop.weight) {
            (Some(_), _) => Line::default(),
            (None, Some(_)) => Line::of(&view, &names),
            // A place that need not stand in the row has the kerning of the held one.
            (None, None) => Line::kerned(&view, &weight, &names, |left, right| view.kern(left, right)),
        };
        let stacked = cluster.iter().flat_map(|c| &c.glyphs).map(|(name, x, y)| (view.shown_at(&weight, name), (*x, *y)));
        let stacked: Vec<_> = stacked.collect();
        // A style that can't be calculated shows as the nearest master has it.
        let blocked = letters.letters.iter().find_map(|placed| placed.instead.clone());
        let blocked = blocked.or_else(|| stacked.iter().find_map(|((_, instead), _)| instead.clone()));
        let width = cluster.as_ref().map_or(letters.width, |c| c.width);
        let scale = (size::WEIGHT_LETTER * part / (view.em() as f32 * 1.14)).min((column - 6.0).max(6.0) / width.max(1.0) as f32);
        let wide = width as f32 * scale;
        let ink = if on || stop.drawn { look.ink } else { look.between };
        let clip = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
        let stage = Stage { origin: pos2(cell.center().x - wide / 2.0, cell.top() + BASELINE * part), scale };
        stage.draw(&clip, look, cx.ink, &letters, ink);
        for ((letter, instead), (x, y)) in &stacked {
            let colour = if instead.is_some() { look.pale } else { ink };
            cx.ink.letter(&clip, letter, stage.point(*x, *y), scale, colour);
        }
        let most = column - ROOM / 2.0;
        let words = if named || stop.short.is_empty() { stop.name.as_str() } else { stop.short.as_str() };
        let drawn = stop.weight.and_then(|weight| view.doc.weights.get(weight)).and_then(|w| w.drawn.as_deref());
        let key = drawn.and_then(|id| view.doc.font.masters.iter().position(|m| m.id == id)).filter(|nth| *nth < 9);
        let whose = named_master.or(bad.first().map(|bad| bad.master.as_str()));
        // A style that comes out broken shows as it is calculated.
        let distorted = told.as_ref().is_some_and(|told| told.distorts && is_one_of(&view.doc.font, &told.distorted, &weight));
        if blocked.is_some() || distorted {
            let sign = Rect::from_min_size(pos2(cell.right() - SIGN - gap::XS, cell.top() + gap::XS), Vec2::splat(SIGN));
            icon::paint(&clip, sign, Icon::Warning, SIGN, look.warn);
        }
        if let Some(part) = &blocked {
            let why = match &told {
                Some(told) => Env::of(ui).words::<MissingWords>().style(&Env::of(ui).words::<PartWords>(), &called, told, &view.doc),
                None => unpoled(&frame, &view.doc, &called, part).unwrap_or_else(|| {
                    let whose = whose.and_then(|id| view.doc.font.master(id).ok()).map_or_else(|| view.doc.show(part), |master| master.name.clone());
                    frame.style_missing.fill(&[("style", called.as_str()), ("master", whose.as_str())])
                }),
            };
            response = response.on_hover_text(why);
            around(&clip, cell, Stroke::new(1.0, look.edge));
        } else if let Some(told) = told.as_ref().filter(|_| distorted) {
            let why = Env::of(ui).words::<MissingWords>().style(&Env::of(ui).words::<PartWords>(), &called, told, &view.doc);
            response = response.on_hover_text(why);
        } else if let Some(nth) = key {
            response = response.on_hover_text(format!("{called} {}", shortcut(ui.ctx(), &format!("Ctrl {}", nth + 1))));
        } else if words != stop.name || widths.get(i).is_some_and(|name| *name > most) {
            response = response.on_hover_text(&called);
        }
        let name = lay_in(&clip, words, face.clone(), if on { look.hold } else { look.quiet }, most);
        let at = pos2(cell.center().x, cell.bottom() - FOOT - line / 2.0);
        clip.galley(Align2::CENTER_CENTER.anchor_size(at, name.size()).min, name, look.quiet);
        if told.is_some() {
            // The row over the strip says what is wrong with it, and repairs it.
            if named_master.is_some() && drawn == named_master {
                clip.rect_stroke(cell.shrink(1.0), look.radius, Stroke::new(1.0, look.warn), StrokeKind::Inside);
            }
        } else if let Some(bad) = bad.iter().find(|bad| drawn == Some(bad.master.as_str())) {
            blend::sign(ui, cell, cx.slot.with(("blend", i)), bad, made, cx);
        }
        if response.clicked() {
            to = Some(stop.v);
        }
    }
    let more = [first > 0, first + fit < count];
    let (response, went) = scales::track(ui, track, track_id, axis, &dots, scales::Line { filled: false, more });
    ui.data_mut(|d| {
        if response.is_some_and(|response| response.dragged()) {
            d.insert_temp(track_id, first);
        } else {
            d.remove::<usize>(track_id);
        }
    });
    went.or(to)
}

/// Whether one of the `styles`, by their place in the font, stands at `weight`.
fn is_one_of(font: &Font, styles: &[usize], weight: &Weight) -> bool {
    let here = |location: &[f64]| weight.location.iter().enumerate().all(|(i, v)| (axes::design_value(location, i) - v).abs() < APART);
    styles.iter().filter_map(|i| font.instances.get(*i)).any(|style| here(&style.location.in_order(&font.axes)))
}

/// A dashed frame in `cell`.
fn around(painter: &Painter, cell: Rect, stroke: Stroke) {
    let cell = cell.shrink(1.5);
    let corners = [cell.left_top(), cell.right_top(), cell.right_bottom(), cell.left_bottom(), cell.left_top()];
    painter.extend(Shape::dashed_line(&corners, stroke, 3.0, 3.0));
}

/// The command that makes the held place a style; `None` where one is, and in a font without axes.
fn style_here(doc: &Doc, held: &Weight) -> Option<CommandRef> {
    let font = &doc.font;
    let here = |location: &[f64]| held.location.iter().enumerate().all(|(i, v)| (axes::design_value(location, i) - v).abs() < APART);
    if font.axes.is_empty() || font.instances.iter().any(|style| style.kind.is_none() && here(&style.location.in_order(&font.axes))) {
        return None;
    }
    let weight = font.axes.iter().position(|axis| axis.tag == "wght");
    let class = weight.map_or(400.0, |i| axes::mapping(font, i).to_user(axes::design_value(&held.location, i)));
    let own = held.drawn.as_ref().and_then(|id| font.master(id).ok()).map(|master| font.master_name(master).to_string());
    // The first style brings one for every drawing, this one among them.
    let mut steps = add::of_drawings(font);
    let place = add::places(font, &held.location);
    // A drawing has its name and its number already.
    let name = match own {
        Some(name) => {
            let name = names::of_drawing(font, &name);
            if steps.is_empty() {
                steps.push(add::style(font, &name, place, class));
            }
            name
        }
        None => {
            let name = names::suggest(font, class);
            steps.extend(add::named_style(font, &name, place, class.round()));
            name
        }
    };
    let label = craft::i18n::fmt_plain(WeightsWords::english().add_step.as_str(), &[("name", &name)]);
    Some(CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps })))
}

/// The command that makes the held place a style, for a button elsewhere; `None` where it is one.
pub fn new_style(cx: &PlaceCx<'_>) -> Option<CommandRef> {
    cx.view.weight().and_then(|held| style_here(&cx.view.doc, held))
}

/// The button at the right end that makes a style of the held weight. Gives the room under it.
fn add_style(ui: &mut Ui, rect: Rect, cx: &mut PlaceCx<'_>) -> Rect {
    let frame = Env::of(ui).words::<FrameWords>();
    let command = new_style(cx);
    let inside = Rect::from_min_max(pos2(rect.left(), (rect.top() + TOP).min(rect.bottom())), rect.max);
    let pressed = part(ui, inside, (cx.slot, "axes tools"), egui::Layout::top_down(Align::Center), |ui| {
        icon_button(ui, Icon::Plus, frame.add_style.as_str(), "", None, command.is_some()).clicked()
    });
    if let Some(command) = command.filter(|_| pressed) {
        cx.edit(command);
    }
    Rect::from_min_max(pos2(inside.left(), (inside.top() + size::control()).min(inside.bottom())), inside.max)
}

/// An axis that goes to its end, to the other one, and back to where it began.
#[derive(Clone, Debug, PartialEq)]
struct Sweep {
    doc: u64,
    tag: String,
    /// Where it began, 0 to 1 from the low end to the high one, and when.
    from: f64,
    since: f64,
    /// The last frame that drew its strip.
    seen: u64,
}

/// Where along the axis a sweep from `from` stands after `passed` seconds; `None` once it is back.
fn swept(from: f64, passed: f64) -> Option<f64> {
    let gone = (passed / SWEEP).max(0.0);
    if !gone.is_finite() || gone >= 2.0 {
        return None;
    }
    let way = (from.clamp(0.0, 1.0) + gone).rem_euclid(2.0);
    let there = if way > 1.0 { 2.0 - way } else { way };
    Some((there * PLACES).round() / PLACES)
}

/// The button that leads the axis used last once along its whole length and back, with everything that follows the held
/// weight. It ends where it began, or where it is as soon as something else is pressed, an axis is `led` by hand, or the
/// strip is no longer drawn.
fn animate(ui: &mut Ui, rect: Rect, cx: &mut PlaceCx<'_>, led: bool) -> Option<To> {
    let words = Env::of(ui).words::<FrameWords>();
    let id = cx.slot.with("axes animated");
    let frame = ui.ctx().cumulative_frame_nr();
    let running: Option<Sweep> = ui.data(|d| d.get_temp(id)).filter(|sweep: &Sweep| frame <= sweep.seen + 1);
    let doc = std::rc::Rc::clone(&cx.view.doc);
    let list = scales::of(ui, &doc, cx.view.weight, &[], "");
    let far = |axis: &&Axis| {
        let (low, high) = axis.scale.ends();
        axis.numbers && high - low > APART
    };
    let used: Vec<String> = ui.data(|d| d.get_temp(cx.slot.with("axes used"))).unwrap_or_default();
    let last = || used.iter().find_map(|tag| list.iter().filter(far).find(|axis| axis.scale.tag == *tag)).or_else(|| list.iter().find(far));
    let response = part(ui, rect, (cx.slot, "axes animate"), egui::Layout::top_down(Align::Center), |ui| {
        icon_button(ui, Icon::Play, words.animate.as_str(), "", Some(running.is_some()), last().is_some())
    });
    let now = ui.input(|i| i.time);
    if response.clicked() {
        let next = last().filter(|_| running.is_none()).map(|axis| {
            let (low, high) = axis.scale.ends();
            Sweep { doc: doc.id, tag: axis.scale.tag.clone(), from: (axis.scale.at - low) / (high - low), since: now, seen: frame }
        });
        ui.data_mut(|d| {
            d.remove::<Sweep>(id);
            if let Some(next) = next {
                d.insert_temp(id, next);
            }
        });
        ui.ctx().request_repaint();
        return None;
    }
    let sweep = running?;
    let pressed = ui.input(|i| i.pointer.any_pressed() || i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. })));
    let axis = list.iter().filter(far).find(|axis| axis.scale.tag == sweep.tag);
    let Some(axis) = axis.filter(|_| sweep.doc == doc.id && !led && (!pressed || response.is_pointer_button_down_on())) else {
        ui.data_mut(|d| d.remove::<Sweep>(id));
        return None;
    };
    let along = swept(sweep.from, now - sweep.since);
    ui.data_mut(|d| match along {
        Some(_) => {
            d.insert_temp(id, Sweep { seen: frame, ..sweep.clone() });
        }
        None => d.remove::<Sweep>(id),
    });
    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(FRAME));
    let (low, high) = axis.scale.ends();
    Some(To { axis: Some(axis.scale.axis), v: low + (high - low) * along.unwrap_or(sweep.from), drag: true })
}

/// The tooltip of a style that cannot be calculated since a smart part of `glyph` has no drawings for its properties in
/// some masters: the part and those masters. `None` where that is not the reason.
fn unpoled(words: &FrameWords, doc: &Doc, style: &str, glyph: &str) -> Option<String> {
    let glyph = doc.font.glyph(glyph)?;
    let (part, lacking) = glyphcraft_model::smart::parts_without_poles(&doc.font, glyph).into_iter().next()?;
    let masters: Vec<&str> = lacking.iter().filter_map(|id| doc.font.master(id).ok()).map(|master| master.name.as_str()).collect();
    let part = doc.show(part);
    Some(words.style_unpoled.fill(&[("style", style), ("part", &part), ("masters", &masters.join(", "))]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [f32; 7] = [52.0, 26.0, 38.0, 41.0, 48.0, 23.0, 49.0];

    #[test]
    fn an_animated_axis_goes_to_both_ends_and_back_to_where_it_was() {
        let way: Vec<Option<f64>> = [0.0, 1.0, 2.0, 3.0, 4.0].map(|t| swept(0.5, t)).to_vec();
        assert_eq!(way, [Some(0.5), Some(1.0), Some(0.5), Some(0.0), None]);
        assert_eq!((swept(0.0, 2.0), swept(1.0, 2.0)), (Some(1.0), Some(0.0)));
        assert_eq!((swept(0.25, f64::NAN), swept(0.25, -5.0)), (Some(0.25), Some(0.25)));
    }

    #[test]
    fn all_stops_show_their_names_or_all_their_numbers() {
        let look = |names: &[f32], inside: f32| {
            let s = Shares::of(names, inside, 11.0);
            (s.fit, s.names)
        };
        assert_eq!(look(&NAMES, 800.0), (7, true));
        assert_eq!(look(&NAMES, 392.0), (7, true), "the widest name just fits");
        assert_eq!(look(&NAMES, 391.0), (7, false), "one that does not fit turns all into numbers");
        assert_eq!(look(&NAMES, 290.0), (6, false), "fewer show");
        assert_eq!(look(&[], 290.0), (1, true));
    }

    const SIX: [usize; 6] = [7, 3, 3, 3, 3, 3];
    const TAGS: [&str; 6] = ["wght", "opsz", "wdth", "slnt", "GRAD", "XHGT"];

    /// The axes that stand open in a strip `width` points wide after those in `used`, the last one first.
    fn open(count: usize, used: &[&str], width: f32) -> Vec<usize> {
        let used: Vec<String> = used.iter().map(|tag| (*tag).to_string()).collect();
        Shown::of(&SIX[..count], &rank(&TAGS[..count], &used), width).open.iter().map(|(i, _)| *i).collect()
    }

    #[test]
    fn as_many_axes_as_fit_stand_open_and_the_one_unused_longest_closes() {
        assert_eq!(open(2, &[], 828.0), [0, 1], "two axes");
        assert_eq!(open(4, &[], 836.0), [0, 1, 2], "four in a window 900 wide");
        assert_eq!(open(6, &[], 836.0), [0, 1], "six in the same");
        assert_eq!(open(6, &["GRAD"], 836.0), [0, 4], "the head of a closed one pressed");
        assert_eq!(open(6, &["XHGT", "GRAD"], 836.0), [4, 5], "and another");
        assert_eq!(open(6, &[], 2000.0), [0, 1, 2, 3, 4, 5]);
        assert_eq!(open(6, &["GRAD"], 300.0), [4], "one at least");
    }

    #[test]
    fn a_strip_of_any_width_is_filled_and_not_left() {
        for count in 0..=6 {
            for width in (0..2400).step_by(11) {
                let shown = Shown::of(&SIX[..count], &rank(&TAGS[..count], &[]), width as f32);
                assert_eq!(shown.open.len() + shown.closed.len(), count);
                let taken: f32 = shown.open.iter().map(|(_, width)| *width).sum();
                assert!(shown.open.iter().all(|(_, width)| *width >= 0.0) && taken <= width as f32 + 0.01, "{count} {width}: {shown:?}");
                if count > 0 && shown.closed.is_empty() {
                    assert!((taken - width as f32).abs() < 0.01, "{count} {width}: {shown:?}");
                }
            }
        }
    }
}
