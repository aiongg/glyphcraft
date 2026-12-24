//! The room of letters at one height: a line across the text in use, which the pointer moves up and down, with the room left
//! and right of the black of each letter where the line crosses it. Letters whose widest part is a serif or a tail are compared
//! at their stems this way. The fields of a side go on meaning the whole letter.

use std::cell::RefCell;
use std::collections::HashMap;

use egui::Pos2;
use glyphcraft_model::{MAX_COORDINATE, metric};
use glyphcraft_spacing::measure;
use serde_json::{Value, json};

use super::super::Canvas;
use super::super::lay::{Letter, Line};
use super::links::{self, Entered};
use super::{Space, SpaceToolWords, held, side_of};
use crate::places::PlaceCx;
use crate::places::kit::number;
use crate::places::shared::line::Side;
use crate::places::shared::store::View;

/// How near the line the pointer takes it, in points.
const NEAR: f32 = 4.0;
/// Most letters measured before the kept ones are dropped.
const MAX_KEPT: usize = 4_000;

/// What the line finds at a letter, in units of the letter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rooms {
    /// Where the black begins and ends.
    pub first: f64,
    pub last: f64,
    /// The room at both sides. In an italic it is measured along the slant, as sides are.
    pub left: f64,
    pub right: f64,
}

impl Rooms {
    pub fn at(&self, side: Side) -> f64 {
        if side == Side::Left { self.left } else { self.right }
    }
}

/// Whether the line shows, and how high. The tool, its options and Properties share it.
#[derive(Default)]
pub struct Height {
    pub on: bool,
    /// In thousandths of the em; `None` for half the x-height of each weight.
    at: Option<f64>,
}

#[derive(Default)]
pub(super) struct Level {
    /// The line of a text at which the pointer has it.
    pub drag: Option<usize>,
    /// By letter as drawn, and the height on it.
    kept: RefCell<HashMap<(u64, u64), Option<Rooms>>>,
}

impl Height {
    /// The height in units of the font at the weight of `view`.
    pub fn of(&self, view: &View) -> f64 {
        let em = view.em();
        if let Some(at) = self.at {
            return (at * em / 1000.0).round();
        }
        let font = &view.doc.font;
        let master = view.weight().and_then(|w| w.nearest()).and_then(|id| font.masters.iter().find(|m| m.id == id));
        (master.map_or(em * 0.5, |m| font.metric_pos(m, metric::X_HEIGHT, em * 0.5)) / 2.0).round()
    }

    pub fn set(&mut self, height: f64, view: &View) {
        if height.is_finite() {
            self.at = Some(height.clamp(-MAX_COORDINATE, MAX_COORDINATE) * 1000.0 / view.em());
        }
    }

    pub fn save(&self) -> Value {
        json!({ "on": self.on, "at": self.at })
    }

    pub fn restore(&mut self, state: Option<&Value>) {
        let of = |key: &str| state.and_then(|s| s.get(key));
        self.on = of("on").and_then(Value::as_bool).unwrap_or(false);
        self.at = of("at").and_then(Value::as_f64).filter(|at| at.is_finite());
    }
}

impl Level {
    /// What the line at `height` finds at a letter; `None` where it does not cross it.
    pub fn rooms(&self, height: &Height, view: &View, letter: &Letter) -> Option<Rooms> {
        let y = height.of(view) - letter.y;
        let key = (letter.drawn.id, y.to_bits());
        if let Some(kept) = self.kept.borrow().get(&key) {
            return *kept;
        }
        let found = || {
            let (first, last) = measure::crossings(&letter.drawn.outline, y)?;
            let font = &view.doc.font;
            let drawing = font.glyph(&letter.name).and_then(|g| Some((g, g.layer(view.weight()?.nearest()?)?)));
            let slant = drawing.map_or(0.0, |(glyph, layer)| measure::slant_at(font, glyph, layer, y));
            Some(Rooms { first, last, left: first - slant, right: letter.drawn.width - last + slant })
        };
        let rooms = found();
        let mut kept = self.kept.borrow_mut();
        if kept.len() >= MAX_KEPT {
            kept.clear();
        }
        kept.insert(key, rooms);
        rooms
    }

    /// The line of a text at which a press at `at` takes the height line.
    pub fn under(&self, at: Pos2, canvas: &Canvas) -> Option<usize> {
        if !canvas.height.on {
            return None;
        }
        let (seen, used) = (canvas.laid.seen(&canvas.eye), canvas.in_use());
        let far = |(i, line): (usize, &Line)| {
            let y = canvas.eye.stage(line, 0.0).point(0.0, canvas.height.of(&line.view)).y;
            ((y - at.y).abs() <= NEAR).then_some((i, (y - at.y).abs()))
        };
        let lines = canvas.laid.lines.iter().enumerate().skip(seen.start).take(seen.len());
        lines.filter(|(_, line)| Some(line.text) == used).filter_map(far).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }

    /// The pointer took the line to `at`.
    pub fn pull(&self, at: Pos2, canvas: &mut Canvas) {
        let Some(line) = self.drag.and_then(|i| canvas.laid.lines.get(i)) else { return };
        let stage = canvas.eye.stage(line, 0.0);
        if stage.scale > 0.0 {
            let view = line.view.clone();
            canvas.height.set(f64::from((stage.origin.y - at.y) / stage.scale).round(), &view);
        }
    }
}

impl Space {
    /// What was typed for the room of the held letter at the line: the side moves by the difference.
    pub(super) fn enter_at_height(&mut self, side: Side, text: &str, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        let (Some(held), Some((_, letter))) = (held(canvas), canvas.held()) else { return };
        let Some(Entered::Value(value)) = links::read(text, side, |_| None) else {
            cx.say(words.unknown_number.as_str());
            return;
        };
        let Some(rooms) = self.level.rooms(&canvas.height, &held.view, letter) else { return };
        let to = side_of(&held.drawn, side) + value - rooms.at(side);
        self.enter(side, &number(to).replace('\u{2212}', "-"), canvas, cx, words);
    }
}
