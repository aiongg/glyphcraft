//! The panel Kerning Preview: every pair that gets the kerning of the held one, drawn, the closest first, those that touch
//! in red. It works with any tool. An accented letter that collides where the plain one does not is found here.
//!
//! Two groups can have a great many pairs. Each pass measures some more of them ([`Found::go_on`]), and only the pairs
//! that show are drawn.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::overlay::Anchor;
use craft::ui::contract::{Bind, Entry as Choice, Props as _, ShowContainer as _};
use craft::ui::menu::{Menu, entry_rows};
use craft::ui::runtime::env::Env;
use egui::{Align2, Pos2, Rect, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::Font;
use serde_json::json;

use super::super::Canvas;
use super::pane::wrapped;
use super::{Kern, KernToolWords, call, fill, show, signed};
use crate::places::kern::near::Near;
use crate::places::kern::reading::{joined, reads, to_left};
use crate::places::kern::values::{self, Alone, Pair};
use crate::places::kit::{self, Icon, press_on, say};
use crate::places::shared::cell;
use crate::places::shared::line::{Line, Side, Stage};
use crate::places::shared::store::{Drawn, View};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, edit, inset};

/// Most pairs measured in one pass, and most letters asked for in one that the font has to make first.
const SLICE: usize = 3_000;
const MADE: usize = 200;
/// Most pairs in the panel: the closest ones. Those that touch are counted among all.
const KEPT: usize = 50_000;
/// The least size of a pair's cell, where its letters stand in it, and their size.
const CELL: egui::Vec2 = vec2(92.0, 78.0);
const BASE: f32 = 46.0;
const LETTERS: f32 = 46.0;
/// The height of the row over the pairs.
const HEAD: f32 = 28.0;
/// How long a pair may take to stand on the canvas after it was asked for, in seconds.
const COMING: f64 = 0.5;

/// What the panel keeps.
#[derive(Default)]
pub struct Sheet {
    found: Option<Found>,
    /// The same pairs in the font as it is now, while they are measured: until then the ones from before stay.
    next: Option<Found>,
    /// Where the menu of a right click stands, and its pair.
    menu: Option<(Pos2, Pair)>,
    /// The side of a pair that is to kern alone once the canvas holds it, and since when it is asked for.
    only: Option<(Pair, Side, f64)>,
}

/// The pairs of two groups at one weight.
struct Found {
    font: Arc<Font>,
    /// The place of the weight on the axes.
    at: Vec<f64>,
    /// The held pair, and the sides on which it kerns alone.
    pair: Pair,
    alone: Alone,
    lefts: Vec<Arc<str>>,
    rights: Vec<Arc<str>>,
    /// How many pairs are measured.
    done: usize,
    /// How many passes waited for letters.
    waited: usize,
    touching: usize,
    /// The measured pairs, the closest first: their distance, and the places of their letters in the two lists.
    nearest: Vec<(f64, usize, usize)>,
}

/// The letters that kern as the one of `pair` at `side`, in the order of the font's list.
fn letters_of(view: &View, pair: &Pair, side: Side, alone: Alone) -> Vec<Arc<str>> {
    if alone.has(side) {
        return vec![Arc::clone(values::letter(pair, side))];
    }
    let mut names = values::members(view, pair, side);
    names.sort_by_cached_key(|name| (view.doc.order.at.get(name).copied().unwrap_or(usize::MAX), Arc::clone(name)));
    names
}

impl Found {
    fn new(view: &View, pair: &Pair, alone: Alone) -> Found {
        Found {
            font: Arc::clone(&view.doc.font),
            at: view.weight().map(|w| w.location.clone()).unwrap_or_default(),
            pair: pair.clone(),
            alone,
            lefts: letters_of(view, pair, Side::Left, alone),
            rights: letters_of(view, pair, Side::Right, alone),
            done: 0,
            waited: 0,
            touching: 0,
            nearest: Vec::new(),
        }
    }

    fn count(&self) -> usize {
        self.lefts.len().saturating_mul(self.rights.len())
    }

    fn whole(&self) -> bool {
        self.done >= self.count()
    }

    fn is_of(&self, view: &View, pair: &Pair, alone: Alone) -> bool {
        self.pair == *pair && self.alone == alone && view.weight().is_some_and(|w| w.location == self.at)
    }

    fn has_the_letters_of(&self, other: &Found) -> bool {
        self.at == other.at && Arc::ptr_eq(&self.font, &other.font) && self.lefts == other.lefts && self.rights == other.rights
    }

    /// Measures some more pairs.
    fn go_on(&mut self, near: &Near, view: &View) {
        if self.whole() {
            return;
        }
        // Between two drawings a letter is there one pass after it was asked for.
        let late: Vec<&Arc<str>> = self.lefts.iter().chain(&self.rights).filter(|name| !view.ready(name)).take(MADE).collect();
        if !late.is_empty() && self.waited <= (self.lefts.len() + self.rights.len()) / MADE + 2 {
            for name in late {
                view.get(name);
            }
            self.waited += 1;
            return;
        }
        let (em, deep) = (view.em(), to_left(view, &self.pair));
        let wide = self.rights.len().max(1);
        let end = self.done.saturating_add(SLICE).min(self.count());
        let rights: Vec<Rc<Drawn>> = self.rights.iter().map(|name| view.get(name)).collect();
        let mut row: Option<(usize, Rc<Drawn>)> = None;
        for i in self.done..end {
            let (l, r) = (i / wide, i % wide);
            let (Some(left), Some(right), Some(second)) = (self.lefts.get(l), self.rights.get(r), rights.get(r)) else { continue };
            let first = match &row {
                Some((at, drawn)) if *at == l => Rc::clone(drawn),
                _ => {
                    let drawn = view.get(left);
                    row = Some((l, Rc::clone(&drawn)));
                    drawn
                }
            };
            let gap = near.gap(&first, second, view.kern(left, right), em, deep);
            if touch(view, gap, left, right) {
                self.touching += 1;
            }
            // Letters that pass each other at different heights come last.
            self.nearest.push((gap.unwrap_or(f64::INFINITY), l, r));
        }
        self.done = end;
        self.nearest.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.nearest.truncate(KEPT);
    }
}

/// Whether two letters at this distance touch and should not: joined ones may.
fn touch(view: &View, gap: Option<f64>, left: &Arc<str>, right: &Arc<str>) -> bool {
    gap.is_some_and(|gap| gap <= 0.0) && !joined(&view.doc, &(Arc::clone(left), Arc::clone(right)))
}

impl Sheet {
    /// Has the pairs that share the kerning of `pair`, and measures some more of them. While a value `changes`, a long
    /// list stays in the order it had: what shows is drawn as it is now all the same.
    fn follow(&mut self, near: &Near, view: &View, pair: &Pair, alone: Alone, changes: bool) {
        let font = &view.doc.font;
        if self.found.as_ref().is_none_or(|found| !found.is_of(view, pair, alone)) {
            let mut new = Found::new(view, pair, alone);
            // Another pair of the same groups keeps what is measured.
            if let Some(found) = self.found.take().filter(|found| found.has_the_letters_of(&new)) {
                new = Found { pair: new.pair, alone, ..found };
            }
            self.found = Some(new);
            self.next = None;
        }
        let Some(found) = &mut self.found else { return };
        if Arc::ptr_eq(&found.font, font) {
            self.next = None;
            found.go_on(near, view);
            return;
        }
        if changes && found.count() > SLICE {
            return;
        }
        let next = self.next.take().filter(|next| next.is_of(view, pair, alone) && Arc::ptr_eq(&next.font, font));
        let mut next = next.unwrap_or_else(|| Found::new(view, pair, alone));
        next.go_on(near, view);
        if next.whole() {
            self.found = Some(next);
        } else {
            self.next = Some(next);
        }
    }

    /// Another tool is on.
    pub(super) fn leave(&mut self) {
        self.only = None;
    }

    fn whole(&self) -> bool {
        self.next.is_none() && self.found.as_ref().is_none_or(Found::whole)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// The letter at this side kerns alone, or with its group again.
    Only(Side),
    Copy,
    Delete,
    DeleteAll,
    Auto,
    Distance,
}

impl Kern {
    pub(super) fn sheet_panel(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        let Some(t) = self.target(canvas) else {
            inset(ui, gap::M, |ui| {
                ui.add_space(gap::M);
                wrapped(ui, words.no_pair.as_str(), font(size::SMALL), Look::of(ui).quiet);
            });
            return;
        };
        let (alone, changes) = (self.alone(&t.view, &t.pair), self.changing());
        self.sheet.follow(&self.near, &t.view, &t.pair, alone, changes);
        if !self.sheet.whole() && !changes {
            ui.ctx().request_repaint();
        }
        self.sheet_head(ui, cx, &t.view, &t.pair, &words);
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Look::of(ui).rule());
        ui.add_space(1.0);
        let ground = ui.interact(ui.available_rect_before_wrap(), cx.slot.with("kern preview"), Sense::hover());
        if let Some((pair, second)) = self.sheet_cells(ui, cx, &t.view, &t.pair, &words) {
            if second {
                self.sheet.menu = ui.input(|i| i.pointer.interact_pos()).map(|at| (at, pair));
            } else {
                Self::sheet_go(&t.view, &pair, cx);
            }
        }
        if let Some((act, pair)) = self.sheet_menu(ui, &ground, &t.view, &words) {
            self.sheet_act(act, &pair, &t.view, cx, &words);
        }
    }

    /// The held pair, how many share its kerning, and how many of them touch.
    fn sheet_head(&self, ui: &mut Ui, cx: &PlaceCx<'_>, view: &View, pair: &Pair, words: &KernToolWords) {
        let look = Look::of(ui);
        let Some(found) = &self.sheet.found else { return };
        let row = ui.allocate_space(vec2(ui.available_width(), HEAD)).1;
        let y = row.center().y;
        let name = say(ui, pos2(row.left() + gap::M, y), Align2::LEFT_CENTER, &show(view, pair), bold(size::TEXT), look.text);
        let count = found.count().to_string();
        let all = kit::mark(ui, pos2(name.right() + gap::L, y), Icon::Kerning, &count, look.quiet);
        let response = ui.interact(all, cx.slot.with("kern shared"), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {count}", words.same.as_str())));
        response.on_hover_text(words.same.as_str());
        let done = self.sheet.whole();
        if found.touching > 0 || !done {
            let touching = format!("{}{}", found.touching, if done { "" } else { "\u{2026}" });
            let colour = if found.touching > 0 { look.bad } else { look.quiet };
            let bad = kit::mark(ui, pos2(all.right() + gap::L, y), Icon::Warning, &touching, colour);
            let response = ui.interact(bad, cx.slot.with("kern touching"), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {touching}", words.touch.as_str())));
            response.on_hover_text(words.touch.as_str());
        }
    }

    /// The pairs that show, as many beside each other as there is room for; returns the one that was pressed, and whether
    /// with the second button.
    fn sheet_cells(&self, ui: &mut Ui, cx: &PlaceCx<'_>, view: &View, held: &Pair, words: &KernToolWords) -> Option<(Pair, bool)> {
        let look = Look::of(ui);
        let found = self.sheet.found.as_ref()?;
        let (em, deep) = (view.em(), to_left(view, held));
        let shared = view.kern(&held.0, &held.1);
        let mut picked = None;
        egui::ScrollArea::vertical().id_salt("kern preview").auto_shrink([false, false]).show_viewport(ui, |ui, shown| {
            let origin = ui.max_rect().min + vec2(gap::XS, gap::XS);
            let width = (ui.max_rect().width() - 2.0 * gap::XS).max(1.0);
            let columns = ((width / CELL.x).floor() as usize).max(1);
            let cell_size = vec2(width / columns as f32, CELL.y);
            ui.set_height(found.nearest.len().div_ceil(columns) as f32 * CELL.y + 2.0 * gap::XS);
            let first = (shown.top() / CELL.y).floor().max(0.0) as usize * columns;
            let count = ((shown.height() / CELL.y).ceil().max(0.0) as usize + 1) * columns;
            for (i, (_, l, r)) in found.nearest.iter().enumerate().skip(first).take(count) {
                let (Some(left), Some(right)) = (found.lefts.get(*l), found.rights.get(*r)) else { continue };
                let at = vec2((i % columns) as f32 * cell_size.x, (i / columns) as f32 * cell_size.y);
                let rect = Rect::from_min_size(origin + at, cell_size).shrink(2.0);
                let pair = (Arc::clone(left), Arc::clone(right));
                let on = pair == *held;
                let value = view.kern(left, right);
                let bad = touch(view, self.near.gap(&view.get(left), &view.get(right), value, em, deep), left, right);
                let mut name = format!("{} {}", show(view, &pair), signed(value.round()));
                if bad {
                    name = format!("{name}, {}", words.touch.as_str());
                }
                // Named by its letters: while the pairs are measured they still change their places.
                let response = press_on(ui, rect, ui.scope_id().with(("pair", left, right)), &name, true, on);
                if on || response.hovered() {
                    ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
                }
                let line = Line::of(view, &[left, right]);
                let room = (rect.width() - 2.0 * gap::XS).max(1.0);
                let scale = (LETTERS / em as f32).min(room / (line.width as f32).max(1.0));
                let start = rect.center().x - line.width as f32 * scale / 2.0;
                let clip = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                let stage = Stage { origin: pos2(start, rect.top() + BASE), scale };
                cell::line(&clip, look, view, cx.ink, &line, stage, if bad { look.bad } else { look.ink });
                // A pair with a value of its own says it.
                if (value - shared).abs() > 0.01 {
                    let foot = pos2(rect.center().x, rect.bottom() - gap::S);
                    say(ui, foot, Align2::CENTER_CENTER, &signed(value.round()), font(size::CAPTION), look.quiet);
                }
                if response.clicked() {
                    picked = Some((pair, false));
                } else if response.secondary_clicked() {
                    picked = Some((pair, true));
                }
            }
        });
        picked
    }

    /// Shows a pair on the canvas, with Kern on.
    fn sheet_go(view: &View, pair: &Pair, cx: &mut PlaceCx<'_>) {
        let (first, second) = reads(view, pair).map_or((&*pair.0, &*pair.1), |reads| (reads.first, reads.second));
        cx.go(edit::DEF.id, json!({ "tool": "kern", "pair": [first, second] }));
    }

    fn sheet_menu(&mut self, ui: &mut Ui, ground: &Response, view: &View, words: &KernToolWords) -> Option<(Act, Pair)> {
        let (at, pair) = self.sheet.menu.clone()?;
        let entry = |act: Act, text: &str| Choice::new(act, text.to_string());
        let mut choices = Vec::new();
        let alone = values::alone(view, &pair);
        for side in [Side::Left, Side::Right] {
            if view.doc.kerning.as_ref().and_then(|index| values::group(index, &pair, side)).is_some() {
                let text = if alone.has(side) { &words.back } else { &words.only };
                choices.push(entry(Act::Only(side), &fill(text.as_str(), "letter", &call(view, values::letter(&pair, side)))));
            }
        }
        if !choices.is_empty() {
            choices.push(Choice::separator());
        }
        choices.extend([
            entry(Act::Copy, words.copy.as_str()),
            entry(Act::Delete, words.delete.as_str()),
            entry(Act::DeleteAll, words.delete_all.as_str()),
            Choice::separator(),
            entry(Act::Auto, words.auto.as_str()),
            entry(Act::Distance, words.distance.as_str()),
        ]);
        let mut open = true;
        let shown = Menu::context(words.pairs.as_str().to_string(), ground)
            .id_salt("kern.preview.menu")
            .anchor(Anchor::Point(at))
            .open(Bind::bound(&mut open))
            .show(ui, |ui, _| entry_rows(ui, &choices).and_then(|i| choices.get(i)).and_then(Choice::value).copied());
        let picked = shown.inner.flatten();
        if picked.is_some() || !open || shown.output.closed.is_some() {
            self.sheet.menu = None;
        }
        picked.map(|act| (act, pair))
    }

    fn sheet_act(&mut self, act: Act, pair: &Pair, view: &View, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let rows = std::slice::from_ref(pair);
        match act {
            Act::Only(side) if values::alone(view, pair).has(side) => {
                self.finish(cx);
                let label = fill(words.back.as_str(), "letter", &call(view, values::letter(pair, side)));
                if let Some(command) = values::back(view, pair, side, &label) {
                    cx.edit(command);
                }
            }
            Act::Only(side) => {
                self.sheet.only = Some((pair.clone(), side, cx.now()));
                Self::sheet_go(view, pair, cx);
            }
            Act::Copy => self.copy_rows(rows, cx, words),
            Act::Delete => self.delete_rows(rows, false, cx, words),
            Act::DeleteAll => self.delete_rows(rows, true, cx, words),
            Act::Auto | Act::Distance => {
                // The dialogs take the direction of the pair that is chosen in the list.
                self.list.chosen.only(pair);
                self.ask_for(if act == Act::Auto { "dialog.autoKern" } else { "dialog.kernToDistance" }, true, rows, cx);
            }
        }
    }

    /// Has the letter one chose in the menu kern alone once its pair is held.
    pub(super) fn sheet_only(&mut self, canvas: &Canvas, cx: &PlaceCx<'_>) {
        let Some((pair, side, since)) = self.sheet.only.take() else { return };
        if self.target(canvas).is_some_and(|t| t.pair == pair) {
            self.only.set(side, true);
        } else if cx.now() - since < COMING {
            self.sheet.only = Some((pair, side, since));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_is_measured_in_slices_and_loses_nothing_that_touches() {
        let view = crate::places::kern::tests::view_of(&[("n", 'n'), ("o", 'o')]);
        let names = |n: usize| (0..n).map(|i| Arc::from(if i % 2 == 0 { "n" } else { "o" })).collect::<Vec<Arc<str>>>();
        let pair: Pair = ("n".into(), "o".into());
        let (near, mut found) = (Near::default(), Found::new(&view, &pair, Alone::default()));
        (found.lefts, found.rights) = (names(100), names(65));
        let mut passes = 0;
        while !found.whole() {
            found.go_on(&near, &view);
            passes += 1;
            assert!(found.nearest.is_sorted_by(|a, b| a.0 <= b.0) && passes < 10);
        }
        assert_eq!((passes, found.nearest.len()), (3, 6_500));
        let close = found.nearest.iter().filter(|(gap, ..)| *gap <= 0.0).count();
        assert_eq!(close, found.touching);
        // Nothing to compare ends at once.
        found = Found::new(&view, &pair, Alone::default());
        found.rights.clear();
        found.go_on(&near, &view);
        assert!(found.whole() && found.nearest.is_empty());
    }
}
