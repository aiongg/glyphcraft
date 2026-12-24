//! The middle: every letter before and after the change, and which ones need a look.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, Pos2, Rect, Stroke, Ui, Vec2, pos2, vec2};

use super::recipe::Pair;
use super::run::Fault;
use super::{Change, ChangeWords, How, fill};
use crate::places::PlaceCx;
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, Icon, icon, press_on, say};
use crate::places::shared::{cell, pan};
use crate::places::tokens::{Look, bold, font, gap, size};

/// The room above and below a letter, in parts of its size, and under it for its name.
const ABOVE: f32 = 0.95;
const BELOW: f32 = 0.38;
const NAME: f32 = 20.0;
/// The mark that takes a letter in or leaves it out.
const BOX: f32 = 16.0;
/// The strip over the letters that says why the change cannot be done.
const STRIP: f32 = 32.0;
/// Rows above and below the paper whose letters are worked out too.
const AHEAD: f32 = 1.0;

/// What the grid keeps of its layout.
#[derive(Debug)]
pub struct Grid {
    pub columns: usize,
    /// The place of a letter that is brought on the paper.
    pub reveal: Option<usize>,
}

impl Default for Grid {
    fn default() -> Self {
        Grid { columns: 1, reveal: None }
    }
}

/// What was pressed.
enum Hit {
    Hold(Arc<str>),
    Open(Arc<str>),
    Turn(Arc<str>),
}

/// What a fault says.
pub fn told(fault: &Fault, words: &ChangeWords) -> String {
    match fault {
        Fault::Blend => words.blend.as_str().to_string(),
        Fault::Closed(weight) => fill(words.closed.as_str(), "weight", weight),
        Fault::Open(weight) => fill(words.open.as_str(), "weight", weight),
    }
}

impl Change {
    pub(super) fn paper(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ChangeWords) {
        let look = Look::of(ui);
        let mut room = ui.max_rect();
        let shown = self.shown();
        if let Some(error) = self.looks.error.clone().filter(|_| self.done.is_none() && !self.recipe.idle() && !shown.is_empty()) {
            let strip = Rect::from_min_size(room.min, vec2(room.width(), STRIP));
            let galley = lay_in(ui.painter(), &error, font(size::SMALL), look.bad, strip.width() - 2.0 * gap::L);
            let at = Align2::LEFT_CENTER.anchor_size(strip.left_center() + vec2(gap::L, 0.0), galley.size()).min;
            ui.painter().galley(at, galley, look.bad);
            ui.painter().hline(strip.x_range(), strip.bottom(), look.rule());
            room.min.y = strip.bottom();
        }
        if shown.is_empty() {
            let there = self.listed.as_ref().is_some_and(|l| l.pairs.there + l.pairs.locked > 0);
            let text = if self.recipe.makes_new() || there { words.nothing_made.as_str() } else { words.nothing.as_str() };
            say(ui, room.center(), Align2::CENTER_CENTER, text, font(size::TITLE), look.quiet);
            return;
        }
        let wide = if self.how == How::Beside { 2.3 } else { 1.2 };
        let cell = vec2((self.size * wide).max(64.0) + gap::S, self.size * (ABOVE + BELOW) + NAME + gap::S);
        let columns = ((room.width() - 2.0 * gap::M) / cell.x).floor().max(1.0) as usize;
        self.grid.columns = columns;
        let target = self.grid.reveal.take().map(|i| (i / columns) as f32 * cell.y + gap::S);
        let mut hits = Vec::new();
        let mut on: Vec<Pair> = Vec::new();
        kit::part(ui, room, "change.letters", egui::Layout::top_down(egui::Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("change").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
                pan::pages(ui, cx);
                let origin = ui.max_rect().min + vec2(gap::M, gap::S);
                ui.set_height(shown.len().div_ceil(columns) as f32 * cell.y + 2.0 * gap::S);
                if let Some(y) = target
                    && (y < seen.top() || y + cell.y > seen.bottom())
                {
                    let rect = Rect::from_min_size(ui.max_rect().min + vec2(0.0, y), vec2(1.0, cell.y));
                    ui.scroll_to_rect_animation(rect, Some(egui::Align::Center), egui::style::ScrollAnimation::none());
                }
                let first = ((seen.top() / cell.y - AHEAD).floor().max(0.0) as usize).saturating_mul(columns);
                let rows = (seen.height() / cell.y + 2.0 * AHEAD).ceil().max(1.0) as usize + 1;
                for (i, pair) in shown.iter().enumerate().skip(first).take(rows.saturating_mul(columns)) {
                    on.push(pair.clone());
                    let at = vec2((i % columns) as f32 * cell.x, (i / columns) as f32 * cell.y);
                    let rect = Rect::from_min_size(origin + at, cell).shrink(gap::XS / 2.0);
                    if ui.is_rect_visible(rect) {
                        self.letter(ui, cx, rect, pair, words, &mut hits);
                    }
                }
            });
        });
        if self.done.is_none()
            && !self.recipe.idle()
            && let Some(listed) = &self.listed
        {
            let (order, going) = (Rc::clone(&listed.order), Rc::clone(&listed.going));
            on.retain(|p| !self.out.contains(&p.to));
            // While the change itself is worked out, the pictures wait.
            if self.work.is_none() {
                self.looks.keep(cx, &order, &going, &on);
            }
        }
        for hit in hits {
            match hit {
                Hit::Hold(name) => self.hold(&name, cx),
                Hit::Turn(name) => self.leave_out(&name),
                Hit::Open(name) => {
                    self.hold(&name, cx);
                    self.open_in_edit(cx);
                }
            }
        }
    }

    /// One letter: as it is and as it will be, with its name and what is wrong with it.
    fn letter(&self, ui: &mut Ui, cx: &PlaceCx<'_>, rect: Rect, pair: &Pair, words: &ChangeWords, hits: &mut Vec<Hit>) {
        let look = Look::of(ui);
        let held = self.at.as_ref() == Some(&pair.to);
        let out = self.done.is_none() && self.out.contains(&pair.to);
        let id = ui.scope_id().with(("change", &pair.to));
        let response = press_on(ui, rect, id, &pair.to, true, held);
        if held || response.hovered() {
            ui.painter().rect_filled(rect, look.radius, if held { look.soft } else { look.hover });
        }
        let scale = self.size / cx.view.em() as f32;
        let base = rect.top() + gap::XS + self.size * ABOVE;
        let old = cx.view.get(&pair.from);
        let same_now = self.done.is_some() || self.recipe.idle() || out;
        let new = if same_now { None } else { self.looks.of(&pair.to) };
        let changed = self.done.is_some().then(|| cx.view.get(&pair.to));
        let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        // Without a picture yet, the letter as it is stands in pale.
        let (letter, colour) = match (&new, &changed) {
            (Some(seen), _) => (&seen.drawn, look.ink),
            (None, Some(now)) => (&**now, look.ink),
            (None, None) => (&*old, if self.recipe.idle() && !out { look.ink } else { look.pale }),
        };
        // What is far over or under its line stands in the middle of the cell, both drawings alike.
        let base = cell::baseline([old.bounds, letter.bounds].into_iter().flatten(), rect.with_max_y(rect.bottom() - NAME), (base, scale), 0.0);
        let from = |x: f32, width: f64| -> Pos2 { pos2(x - width as f32 * scale / 2.0, base) };
        // After a change of the letters themselves nothing is known of the ones before.
        let before = !out && (new.is_some() || (self.done.is_some() && pair.from != pair.to));
        // The letter that stands here while nothing new is worked out. One that is not drawn has nothing to compare.
        let shown = if self.done.is_some() { &pair.to } else { &pair.from };
        let empty = letter.bounds.is_none() && !cell::stands(&cx.view, shown);
        match self.how {
            _ if empty => {
                let room = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - NAME)).shrink(2.0);
                cell::pale(&painter, look, &cx.view, shown, room);
            }
            How::Beside if before => {
                let half = rect.width() / 4.0;
                cx.ink.letter(&painter, &old, from(rect.center().x - half, old.width), scale, look.between);
                cx.ink.letter(&painter, letter, from(rect.center().x + half, letter.width), scale, colour);
            }
            How::Over if before => {
                // Both begin at the same place, so that one sees where the change goes.
                let at = from(rect.center().x, old.width.max(letter.width));
                cx.ink.letter(&painter, letter, at, scale, colour);
                cx.ink.outline(&painter, &old, at, scale, Stroke::new(1.0, look.hold));
            }
            _ => cx.ink.letter(&painter, letter, from(rect.center().x, letter.width), scale, colour),
        }
        let ink = if out {
            look.pale
        } else if held {
            look.hold
        } else {
            look.quiet
        };
        let name = lay_in(ui.painter(), &pair.to, font(size::CAPTION), ink, rect.width() - gap::S);
        ui.painter().galley(Align2::CENTER_CENTER.anchor_size(pos2(rect.center().x, rect.bottom() - NAME / 2.0), name.size()).min, name, ink);
        let fault = self.fault(&pair.to).filter(|_| !out);
        if fault.is_some() {
            ui.painter().circle_filled(pos2(rect.right() - 10.0, rect.top() + 10.0), 4.0, look.bad);
        }
        let over = response.hovered() || ui.rect_contains_pointer(rect);
        if self.done.is_none() && self.work.is_none() && (held || over || out) {
            let mark = Rect::from_min_size(rect.min + Vec2::splat(gap::XS), Vec2::splat(BOX));
            let title = if out { words.take_in.as_str() } else { words.leave_out.as_str() };
            let turn = press_on(ui, mark, id.with("in"), &format!("{title}: {}", pair.to), true, !out);
            let fill = if out { look.paper } else { look.hold };
            ui.painter().rect(mark, gap::XS, fill, look.control_edge(turn.hovered()), egui::StrokeKind::Inside);
            if !out {
                icon::paint(ui.painter(), mark, Icon::Check, BOX, look.on_hold);
            }
            if turn.on_hover_text(title).clicked() {
                hits.push(Hit::Turn(Arc::clone(&pair.to)));
                return;
            }
        }
        if response.double_clicked() {
            hits.push(Hit::Open(Arc::clone(&pair.to)));
        } else if response.clicked() {
            hits.push(Hit::Hold(Arc::clone(&pair.to)));
        }
        if let Some(fault) = fault {
            let _ = response.on_hover_text(told(fault, words));
        }
    }

    /// The title of the letter one holds, for the pane.
    pub(super) fn held_pair(&self) -> Option<Pair> {
        let shown = self.shown();
        self.place(&shown).and_then(|i| shown.get(i)).cloned()
    }

    /// Writes a small title.
    pub(super) fn small_title(ui: &mut Ui, text: &str) {
        let look = Look::of(ui);
        let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
        say(ui, rect.left_center(), Align2::LEFT_CENTER, text, bold(size::TEXT), look.text);
    }
}
