//! A word in every weight, one row each: the rhythm of the family at a glance.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, CursorIcon, Rect, Response, Stroke, Ui, pos2, vec2};
use glyphcraft_textlayout::Item;

use super::axis::Axis;
use super::{Mode, Weights, WeightsWords};
use crate::places::kit::{self, say};
use crate::places::shared::doc::MAX_TEXT;
use crate::places::shared::line::{Line, Placed, Stage};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, Seen};

/// The least height of a row; more of them than fit scroll with the held one.
const ROW: f32 = 58.0;
/// Where the word begins, after the names.
const NAMES: f32 = 150.0;

/// A weight with its word. `at` is its place in the row of weights; `None` for a place between the styles.
struct Row {
    weight: Weight,
    at: Option<usize>,
    drawn: bool,
    line: Line,
}

/// The word at a place that is no weight of the row.
pub(super) fn between(cx: &PlaceCx<'_>, weight: &Weight, names: &[Arc<str>]) -> Line {
    let doc = &cx.view.doc;
    // Its kerning lies between the kerning of the drawings beside it.
    let beside: Vec<_> = weight
        .blend
        .iter()
        .filter_map(|(id, part)| Some((cx.view.at(doc.weights.iter().position(|w| w.drawn.as_ref() == Some(id))?), *part)))
        .collect();
    let mut line = Line::default();
    for name in names {
        let kern = line.letters.last().map_or(0.0, |before: &Placed| beside.iter().map(|(view, part)| view.kern(&before.name, name) * part).sum());
        let letter = cx.view.letter_at(weight, name);
        let x = line.width + kern;
        line.width = x + letter.width;
        line.letters.push(Placed { name: Arc::clone(name), letter, x, kern });
    }
    line
}

impl Weights {
    /// The letters of the word as it is typed, or the held letter when the font has none of them. `at` follows the held
    /// letter when the word has it.
    pub(super) fn word(&mut self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        let held = Arc::clone(&cx.focus.glyph);
        let names = cx.view.doc.letters(&self.shown_word(cx));
        if names.is_empty() {
            return vec![held];
        }
        self.at = self.at.min(names.len() - 1);
        if names.get(self.at) != Some(&held)
            && let Some(at) = names.iter().position(|n| *n == held)
        {
            self.at = at;
        }
        names
    }

    pub(super) fn one_word(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let words = Env::of(ui).words::<WeightsWords>();
        let paper = ui.max_rect();
        if cx.view.doc.font.glyph(&cx.focus.glyph).is_none() {
            say(ui, paper.center(), Align2::CENTER_CENTER, words.no_letters.as_str(), font(size::TEXT), look.quiet);
            return;
        }
        let names = self.word(cx);
        let mut rows: Vec<Row> = Vec::new();
        for (i, weight) in cx.view.doc.weights.iter().enumerate() {
            rows.push(Row { weight: weight.clone(), at: Some(i), drawn: weight.drawn.is_some(), line: Line::of(&cx.view.at(i), &names) });
        }
        // A place one looks at stands among them.
        if let Some((axis, v)) = Axis::of(&cx.view.doc).zip(self.place_shown())
            && rows.iter().all(|r| (axis.value(&r.weight) - v).abs() >= super::axis::APART)
        {
            let weight = axis.weight(v);
            let line = between(cx, &weight, &names);
            rows.push(Row { weight, at: None, drawn: false, line });
            rows.sort_by(|a, b| axis.value(&a.weight).total_cmp(&axis.value(&b.weight)));
        }
        let inside = paper.shrink2(vec2(0.0, gap::S));
        let fit = ((inside.height() / ROW).floor() as usize).clamp(1, rows.len().max(1));
        let held = rows.iter().position(|r| r.at == Some(cx.focus.weight)).unwrap_or(0);
        let first = held.saturating_sub(fit / 2).min(rows.len().saturating_sub(fit));
        let tall = inside.height() / fit as f32;
        let em = cx.view.em() as f32;
        let widest = rows.iter().map(|r| r.line.width).fold(1.0, f64::max) as f32;
        let scale = ((inside.width() - NAMES - 2.0 * gap::XL).max(40.0) / widest).min(tall * 0.72 / em);
        let zooms = self.read_view(ui, canvas, cx, 1.0 / scale.max(f32::EPSILON));
        // The words stand beside the names, each in the room of its row, and move and zoom alike.
        let room = |rect: Rect| Rect::from_min_max(pos2((rect.left() + NAMES).min(rect.right()), rect.top()), rect.max);
        let row_at = |i: usize| Rect::from_min_size(pos2(inside.left(), inside.top() + i as f32 * tall), vec2(inside.width(), tall));
        let usual = |rect: Rect| Stage { origin: pos2(rect.left() + NAMES, rect.center().y + em * 0.26 * scale), scale };
        {
            let (one, stage) = (room(row_at(0)), usual(row_at(0)));
            let all = Rect::from_two_pos(stage.point(0.0, f64::from(em) * 0.5), stage.point(f64::from(widest), 0.0));
            let under = |p: egui::Pos2| (0..fit).map(row_at).find(|r| r.contains(p)).map(|r| room(r).center());
            let from_middle = -one.center().to_vec2();
            self.pan.place_cells(zooms, one.translate(from_middle), all.translate(from_middle), under);
        }
        let clicked = (canvas.clicked() || canvas.double_clicked()) && !self.pan.busy();
        let pointer = canvas.interact_pointer_pos().filter(|_| clicked);
        let mut picked: Option<(Option<usize>, Option<usize>)> = None;
        for (i, row) in rows.iter().skip(first).take(fit).enumerate() {
            let rect = row_at(i);
            let on = row.at == Some(cx.focus.weight);
            if on {
                ui.painter().rect_filled(rect, 0.0, look.soft.gamma_multiply(0.45));
            }
            let y = rect.center().y;
            let left = rect.left() + gap::XL;
            let face = if on { bold(size::TEXT) } else { font(size::TEXT) };
            kit::text::lay_line(ui, pos2(left, y - 8.0), &row.weight.name, face, if on { look.hold } else { look.text }, NAMES - gap::XL - gap::S);
            let note = if row.drawn { words.drawn.as_str() } else { words.calculated.as_str() };
            kit::text::lay_line(ui, pos2(left, y + 9.0), note, font(size::SMALL), look.quiet, NAMES - gap::XL - gap::S);
            let stage = self.pan.in_cell(usual(rect), room(rect).center(), zooms.1);
            let painter = if self.pan.moved() { ui.painter().with_clip_rect(ui.clip_rect().intersect(room(rect))) } else { ui.painter().clone() };
            let ink = if row.drawn || on { look.ink } else { look.between };
            stage.draw(&painter, cx.ink, &row.line, |_| ink);
            // A held letter that is not in the word leaves it unmarked.
            if on && let Some(p) = row.line.letters.get(self.at).filter(|p| p.name == cx.focus.glyph) {
                let foot = (rect.bottom() - 6.0).round();
                painter.hline(stage.x(p.x)..=stage.x(p.end()), foot, Stroke::new(2.0, look.hold));
            }
            if let Some(p) = pointer.filter(|p| rect.contains(*p)) {
                let hit = stage.hit(&row.line, p.x).filter(|_| !self.pan.moved() || room(rect).contains(p));
                picked = Some((row.at, hit.map(|(i, _)| i)));
            }
        }
        if canvas.hovered() && !self.pan.busy() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let Some((weight, letter)) = picked else { return };
        self.finish(cx);
        if let Some(weight) = weight {
            cx.hold_weight(weight);
        }
        if let Some((i, name)) = letter.and_then(|i| Some((i, names.get(i)?))) {
            self.at = i;
            cx.hold(name);
        }
        if canvas.double_clicked() {
            let seen = self.as_seen(cx);
            cx.open_in_edit(seen);
        }
    }

    /// The held letter as one sees it here: in its word, while the word shows.
    pub(super) fn as_seen(&mut self, cx: &PlaceCx<'_>) -> Seen {
        let mut seen = Seen::letter(&cx.focus.glyph);
        if self.mode != Mode::Word || self.word(cx).get(self.at) != Some(&cx.focus.glyph) {
            return seen;
        }
        let (text, doc) = (self.shown_word(cx), &cx.view.doc);
        // `at` counts the letters the font has.
        let has = |item: &Item| matches!(item, Item::Glyph { name, .. } if doc.font.glyph(name).is_some());
        let place = doc.items(&text, MAX_TEXT).iter().enumerate().filter(|(_, item)| has(item)).map(|(i, _)| i).nth(self.at);
        seen.word = place.map(|place| (text, place));
        seen
    }

    /// The letter `by` places on in the word.
    pub(super) fn step_in_word(&mut self, cx: &mut PlaceCx<'_>, by: isize) {
        let names = self.word(cx);
        // From a letter that is not in the word one comes back to where one was in it.
        let by = if names.get(self.at) == Some(&cx.focus.glyph) { by } else { 0 };
        let at = self.at.saturating_add_signed(by).min(names.len().saturating_sub(1));
        if let Some(name) = names.get(at) {
            self.finish(cx);
            self.at = at;
            cx.hold(name);
        }
    }
}
