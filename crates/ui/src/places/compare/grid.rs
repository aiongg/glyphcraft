//! The letters that differ, in groups by what differs. Only the ones in view are drawn.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align, Align2, Layout, Painter, Pos2, Rect, Response, Stroke, Ui, pos2, vec2};

use super::found::{Kind, Letter};
use super::{Answer, Compare, CompareWords, Way, Wish};
use crate::places::PlaceCx;
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, lay, number, press, press_on, say};
use crate::places::shared::cell;
use crate::places::shared::store::{Drawn, View};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, font, gap, size};

/// The room above and below a letter, in parts of its size, and under it for its name.
const ABOVE: f32 = 0.95;
const BELOW: f32 = 0.38;
const NAME: f32 = 20.0;
/// The room of a group's title.
const TITLE: f32 = 40.0;
/// How far two widths lie apart that count as different, in units.
const APART: f64 = 0.5;

/// What was pressed.
enum Hit {
    Hold(usize),
    Open(usize),
    Take(Kind),
}

/// How high the groups are, one after the other.
fn height(group: &Range<usize>, columns: usize, row: f32) -> f32 {
    TITLE + group.len().div_ceil(columns.max(1)) as f32 * row
}

/// The place in the list one row below (`down`) or above `i`, in the same column where there is one.
pub(super) fn row_beside(groups: &[(Kind, Range<usize>)], columns: usize, i: usize, down: bool) -> usize {
    let columns = columns.max(1);
    let Some(at) = groups.iter().position(|(_, range)| range.contains(&i)) else { return i };
    let Some((_, group)) = groups.get(at) else { return i };
    let from = i - group.start;
    let column = from % columns;
    if down {
        if i + columns < group.end {
            return i + columns;
        }
        // The last row can be shorter than the one before it.
        if from / columns < group.len().saturating_sub(1) / columns {
            return group.end - 1;
        }
        return groups.get(at + 1).map_or(i, |(_, next)| (next.start + column).min(next.end - 1));
    }
    if from >= columns {
        return i - columns;
    }
    let before = at.checked_sub(1).and_then(|at| groups.get(at));
    before.map_or(i, |(_, group)| {
        let last = group.len().saturating_sub(1) / columns;
        (group.start + last * columns + column).min(group.end - 1)
    })
}

/// Words one can press, `at` their left end. `name` tells them from others with the same words.
pub(super) fn link(ui: &Ui, at: Pos2, text: &str, name: &str, enabled: bool) -> Response {
    let look = Look::of(ui);
    let colour = if enabled { look.hold } else { look.pale };
    let galley = lay(ui.painter(), text, font(size::TEXT), colour);
    let rect = Align2::LEFT_CENTER.anchor_size(at, galley.size());
    let response = press(ui, rect.expand(3.0), ui.scope_id().with(("link", name)), &format!("{text}: {name}"), enabled);
    if enabled && response.hovered() {
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, look.hold));
    }
    ui.painter().galley(rect.min, galley, colour);
    response
}

impl Kind {
    /// The title of the group; `kin` when the other font is this one at another time.
    pub(super) fn title(self, words: &CompareWords, kin: bool) -> &str {
        match (self, kin) {
            (Kind::Drawn, _) => words.drawn.as_str(),
            (Kind::Moved, _) => words.moved.as_str(),
            (Kind::Space, _) => words.space.as_str(),
            (Kind::New, true) => words.new_since.as_str(),
            (Kind::New, false) => words.only_here.as_str(),
            (Kind::Gone, true) => words.gone_since.as_str(),
            (Kind::Gone, false) => words.only_there.as_str(),
            (Kind::Parts, _) => words.parts.as_str(),
            (Kind::Anchors, _) => words.anchors.as_str(),
            (Kind::Codes, _) => words.codes.as_str(),
        }
    }
}

/// The letter in both fonts at one weight.
pub(super) struct Both {
    pub then: Option<Rc<Drawn>>,
    pub now: Option<Rc<Drawn>>,
}

impl Both {
    /// `there` is the weight of the other font that goes with the one of `view`.
    pub fn of(answer: &Answer, there: Option<&Weight>, view: &View, letter: &Letter) -> Both {
        let then = letter.there.as_deref().zip(there).map(|(name, weight)| answer.other.letter(weight, name));
        Both { then, now: letter.here.then(|| view.get(&letter.name)) }
    }
}

impl Compare {
    /// Draws a letter as it is in both fonts, in the middle of a rectangle: `stand` has that, the baseline and the points
    /// per unit. `at_once` does not wait for a later pass.
    pub(super) fn draw_both(&self, painter: &Painter, look: &Look, cx: &PlaceCx<'_>, both: &Both, stand: (Rect, f32, f32), at_once: bool) {
        let (rect, base, scale) = stand;
        // What is far over or under its line stands in the middle, both drawings alike.
        let boxes = [&both.then, &both.now].into_iter().flatten().filter_map(|drawn| drawn.bounds);
        let base = cell::baseline(boxes, rect, (base, scale), 0.0);
        let ink = |letter: &Drawn, middle: f32, colour| {
            cx.ink.letter(painter, letter, pos2(middle - letter.width as f32 * scale / 2.0, base), scale, colour);
        };
        let middle = rect.center().x;
        let (then, now) = match (&both.then, &both.now) {
            (Some(then), Some(now)) => (then, now),
            (Some(one), None) => {
                ink(one, middle, if self.way_now() == Way::Now { look.pale } else { look.ink });
                return;
            }
            (None, Some(one)) => {
                ink(one, middle, if self.way_now() == Way::Then { look.pale } else { look.ink });
                return;
            }
            (None, None) => return,
        };
        match self.way_now() {
            Way::Then => ink(then, middle, look.ink),
            Way::Now => ink(now, middle, look.ink),
            Way::Beside => {
                let quarter = rect.width() / 4.0;
                ink(then, middle - quarter, look.ink);
                ink(now, middle + quarter, look.ink);
            }
            Way::Over => {
                // Both begin at the same place, so that a letter that moved shows it.
                let at = pos2(middle - then.width.max(now.width) as f32 * scale / 2.0, base);
                match self.overs.of(then, now, at_once) {
                    Some(over) => match &over.both {
                        None => cx.ink.letter(painter, now, at, scale, look.ink),
                        Some(both) => {
                            cx.ink.letter(painter, then, at, scale, look.bad);
                            cx.ink.letter(painter, now, at, scale, look.hold);
                            cx.ink.letter(painter, both, at, scale, look.ink);
                        }
                    },
                    None => {
                        cx.ink.letter(painter, then, at, scale, look.bad);
                        cx.ink.letter(painter, now, at, scale, look.ink);
                    }
                }
                // Another width is seen where the letter ends.
                if (then.width - now.width).abs() > APART {
                    for (width, colour) in [(then.width, look.bad), (now.width, look.hold)] {
                        let x = at.x + width as f32 * scale;
                        painter.vline(x, base - 3.0..=base + 5.0, Stroke::new(1.5, colour));
                    }
                }
            }
        }
    }

    pub(super) fn letters_page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, room: Rect, words: &CompareWords) {
        let look = Look::of(ui);
        let wide = if self.way_now() == Way::Beside { 2.3 } else { 1.2 };
        let cell = vec2((self.size * wide).max(64.0) + gap::S, self.size * (ABOVE + BELOW) + NAME + gap::S);
        let columns = ((room.width() - 2.0 * gap::L) / cell.x).floor().max(1.0) as usize;
        self.columns = columns;
        let reveal = std::mem::take(&mut self.reveal);
        let ready = self.fresh(cx);
        let Some(answer) = &self.answer else { return };
        if answer.found.letters.is_empty() {
            say(ui, room.center(), Align2::CENTER_CENTER, words.all_same.as_str(), font(size::TITLE), look.quiet);
            return;
        }
        let kin = answer.of.with.kin();
        let there = cx.view.weight().and_then(|w| answer.other.weight(w, &answer.found.masters));
        let mut room = room;
        if there.is_none() {
            let name = cx.view.weight().map(|w| w.name.clone()).unwrap_or_default();
            let text = words.no_weight.fill(&[("weight", name.as_str())]);
            kit::lay_line(ui, pos2(room.left() + gap::XL, room.top() + 10.0), &text, font(size::SMALL), look.warn, room.width() - 2.0 * gap::XL);
            room.min.y += 22.0;
        }
        // Where each group begins.
        let mut tops: Vec<f32> = Vec::with_capacity(answer.groups.len());
        let mut total = 0.0;
        for (_, range) in &answer.groups {
            tops.push(total);
            total += height(range, columns, cell.y);
        }
        let held_top = self.held.filter(|_| reveal).and_then(|i| {
            let at = answer.groups.iter().position(|(_, range)| range.contains(&i))?;
            let (_, range) = answer.groups.get(at)?;
            Some(tops.get(at)? + TITLE + ((i - range.start) / columns) as f32 * cell.y)
        });
        let mut hits: Vec<Hit> = Vec::new();
        kit::part(ui, room, "compare.letters", Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("compare").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
                let origin = ui.max_rect().min;
                ui.set_height(total + gap::XL);
                if let Some(y) = held_top
                    && (y < seen.top() || y + cell.y > seen.bottom())
                {
                    let rect = Rect::from_min_size(origin + vec2(0.0, y), vec2(1.0, cell.y));
                    ui.scroll_to_rect_animation(rect, Some(Align::Center), egui::style::ScrollAnimation::none());
                }
                for ((kind, range), top) in answer.groups.iter().zip(&tops) {
                    if top + height(range, columns, cell.y) < seen.top() || *top > seen.bottom() {
                        continue;
                    }
                    let y = origin.y + top + TITLE / 2.0 + 4.0;
                    let title = kind.title(words, kin);
                    let head = say(ui, pos2(origin.x + gap::XL, y), Align2::LEFT_CENTER, title, bold(size::TEXT), look.text);
                    let count = range.len().to_string();
                    let count = say(ui, pos2(head.right() + gap::S, y), Align2::LEFT_CENTER, &count, font(size::SMALL), look.quiet);
                    if *kind != Kind::New && range.len() > 1 {
                        let template = if kin { &words.back_many } else { &words.take_many };
                        let text = template.fill(&[("n", range.len().to_string().as_str())]);
                        if link(ui, pos2(count.right() + gap::L, y), &text, title, ready).clicked() {
                            hits.push(Hit::Take(*kind));
                        }
                    }
                    let start = top + TITLE;
                    let first = ((seen.top() - start) / cell.y).floor().max(0.0) as usize;
                    let rows = (seen.height() / cell.y).ceil().max(1.0) as usize + 2;
                    for i in range.clone().skip(first.saturating_mul(columns)).take(rows.saturating_mul(columns)) {
                        let Some(letter) = answer.found.letters.get(i) else { continue };
                        let n = i - range.start;
                        let at = vec2(gap::L + (n % columns) as f32 * cell.x, start + (n / columns) as f32 * cell.y);
                        let rect = Rect::from_min_size(origin + at, cell).shrink(gap::XS / 2.0);
                        if ui.is_rect_visible(rect) {
                            self.letter(ui, cx, (answer, there.as_ref()), (i, letter), rect, &mut hits);
                        }
                    }
                }
            });
        });
        for hit in hits {
            match hit {
                Hit::Hold(i) => self.hold(i, cx),
                Hit::Open(i) => {
                    self.hold(i, cx);
                    self.open_in_edit(cx);
                }
                Hit::Take(kind) => self.take_group(kind),
            }
        }
    }

    /// One letter of the grid, with its name or what is to say of it.
    fn letter(
        &self,
        ui: &Ui,
        cx: &PlaceCx<'_>,
        (answer, there): (&Answer, Option<&Weight>),
        (i, letter): (usize, &Letter),
        rect: Rect,
        hits: &mut Vec<Hit>,
    ) {
        let look = Look::of(ui);
        let held = self.held == Some(i);
        let response = press_on(ui, rect, ui.scope_id().with(("compare", i)), &letter.name, true, held);
        if held || response.hovered() {
            ui.painter().rect_filled(rect, look.radius, if held { look.soft } else { look.hover });
        }
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        let both = Both::of(answer, there, &cx.view, letter);
        let scale = self.size / cx.view.em() as f32;
        self.draw_both(&painter, look, cx, &both, (rect, rect.top() + gap::XS + self.size * ABOVE, scale), false);
        let under = match (&both.then, &both.now) {
            (Some(then), Some(now)) if letter.kind == Kind::Space && (then.width - now.width).abs() > APART => {
                format!("{} \u{2192} {}", number(then.width.round()), number(now.width.round()))
            }
            _ => self.elsewhere(cx, letter).unwrap_or_else(|| letter.name.to_string()),
        };
        let ink = if held { look.hold } else { look.quiet };
        let galley = lay_in(ui.painter(), &under, font(size::CAPTION), ink, rect.width() - gap::S);
        let at = Align2::CENTER_CENTER.anchor_size(pos2(rect.center().x, rect.bottom() - NAME / 2.0), galley.size()).min;
        ui.painter().galley(at, galley, ink);
        if response.double_clicked() {
            hits.push(Hit::Open(i));
        } else if response.clicked() {
            hits.push(Hit::Hold(i));
        }
        if response.hovered() {
            let _ = response.on_hover_text(&*letter.name);
        }
    }

    /// The first weight a letter differs at, when it is the same at the drawing one holds.
    fn elsewhere(&self, cx: &PlaceCx<'_>, letter: &Letter) -> Option<String> {
        let drawn = cx.view.weight()?.drawn.as_ref()?;
        let first = letter.masters.first().filter(|_| !letter.masters.contains(drawn))?;
        let font = &cx.view.doc.font;
        font.masters.iter().find(|m| m.id == *first).map(|m| font.master_name(m).to_string())
    }

    /// Asks for all letters of a group.
    fn take_group(&mut self, kind: Kind) {
        let Some(answer) = &self.answer else { return };
        let there: Vec<Arc<str>> = answer.found.letters.iter().filter(|l| l.kind == kind).filter_map(|l| l.there.clone()).collect();
        if !there.is_empty() {
            self.wishes.push(Wish::Letters { there, only: None });
        }
    }

    /// Makes the letters between two drawings that were asked for, and comes back for those left to a later pass.
    pub(super) fn made_later(&mut self, ui: &Ui) {
        let made = self.answer.as_mut().is_some_and(|a| a.other.fulfil());
        if made || self.overs.waiting() {
            ui.ctx().request_repaint();
        }
    }

    /// What the row of weights says of the held letter at the weight of `view`.
    pub(super) fn letter_note(&self, view: &View) -> String {
        let Some((answer, letter)) = self.held_letter() else { return String::new() };
        if !letter.here || letter.there.is_none() {
            return String::new();
        }
        let there = view.weight().and_then(|w| answer.other.weight(w, &answer.found.masters));
        let Both { then: Some(then), now: Some(now) } = Both::of(answer, there.as_ref(), view, letter) else { return "–".to_string() };
        let wider = now.width - then.width;
        if letter.kind == Kind::Space && wider.abs() > APART {
            return super::kerning::signed(wider.round());
        }
        let off = self.overs.of(&then, &now, true).map_or(0.0, |over| over.off);
        if off > 0.0 && off < 0.01 { "<1%".to_string() } else { format!("{:.0}%", off * 100.0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_and_down_keep_the_column_from_group_to_group() {
        // 4 columns: 6 letters, then 3, then 9.
        let groups = [(Kind::Drawn, 0..6), (Kind::Space, 6..9), (Kind::New, 9..18)];
        let to = |i, down| row_beside(&groups, 4, i, down);
        assert_eq!([to(1, true), to(3, true), to(5, true), to(8, true), to(17, true)], [5, 5, 7, 11, 17]);
        assert_eq!([to(5, false), to(7, false), to(12, false), to(2, false), to(13, false)], [1, 5, 8, 2, 9]);
    }
}
