//! The tab Collisions of the panel Kerning (card K3): the pairs that get the kerning of the held one, drawn, the closest
//! first, those that touch in red: only these, those that stand near as well, or all. It works with any tool. An accented
//! letter that collides where the plain one does not is found here.
//!
//! Two groups can have a great many pairs. Each pass measures some more of them ([`Found::go_on`]), and only the pairs
//! that show are drawn.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_model::Font;
use serde_json::json;

use super::super::Canvas;
use super::near::Near;
use super::panel::{draw_pair, over_foot, room};
use super::reading::{joined, reads, to_left};
use super::values::{self, Alone, Pair};
use super::{Kern, KernToolWords, fill, show, signed};
use crate::places::kit::panel::{self, HeadIcon, Section, Segment};
use crate::places::kit::{self, Icon, press_on, say};
use crate::places::shared::line::Side;
use crate::places::shared::store::{Drawn, View};
use crate::places::tokens::{Look, font, part};
use crate::places::{PlaceCx, edit};

/// Most pairs measured in one pass, and most letters asked for in one that the font has to make first.
const SLICE: usize = 3_000;
const MADE: usize = 200;
/// Most pairs in the tab: the closest ones.
const KEPT: usize = 50_000;
/// The height of a pair's cell and the size of its letters. Three stand beside each other in a panel, more in a wide one.
const CELL: f32 = 58.0;
const COLUMNS: usize = 3;
const LETTERS: f32 = 30.0;
const WIDEST: f32 = 110.0;
/// How far apart, in parts of the em, two letters stand near each other.
const NEAR: f64 = 0.03;

/// Which pairs the tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Shows {
    #[default]
    Touching,
    Near,
    All,
}

/// What the tab keeps.
#[derive(Default)]
pub struct Sheet {
    found: Option<Found>,
    /// The same pairs in the font as it is now, while they are measured: until then the ones from before stay.
    next: Option<Found>,
    shows: Shows,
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
    /// The measured pairs, the closest first: their distance, the places of their letters in the two lists, and whether
    /// they touch and should not.
    nearest: Vec<(f64, usize, usize, bool)>,
}

/// The letters that kern as the one of `pair` at `side`, in the order of the font's list.
pub(super) fn letters_of(view: &View, pair: &Pair, side: Side, alone: Alone) -> Vec<Arc<str>> {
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
            // Letters that pass each other at different heights come last.
            self.nearest.push((gap.unwrap_or(f64::INFINITY), l, r, touch(view, gap, left, right)));
        }
        self.done = end;
        self.nearest.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.nearest.truncate(KEPT);
    }

    /// The places in [`Found::nearest`] of the pairs that `shows` asks for.
    fn shown(&self, shows: Shows, em: f64) -> Vec<usize> {
        let near = |far: f64| self.nearest.partition_point(|(gap, ..)| *gap <= far);
        match shows {
            Shows::Touching => {
                let close = self.nearest.iter().take(near(0.0)).enumerate();
                close.filter(|(_, (.., touches))| *touches).map(|(nth, _)| nth).collect()
            }
            Shows::Near => (0..near(em * NEAR)).collect(),
            Shows::All => (0..self.nearest.len()).collect(),
        }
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

    fn whole(&self) -> bool {
        self.next.is_none() && self.found.as_ref().is_none_or(Found::whole)
    }
}

impl Kern {
    pub(super) fn collisions(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let target = self.target(canvas);
        let (over, foot) = over_foot(ui);
        room(ui, over, "kern.over", |ui| {
            ui.add_space(part::M);
            let Some(t) = &target else {
                Section::bare(ui, "kern.none", |ui| panel::empty(ui, words.no_pair.as_str()));
                return;
            };
            let (alone, changes) = (values::alone(&t.view, &t.pair), self.changing());
            self.sheet.follow(&self.near, &t.view, &t.pair, alone, changes);
            let whole = self.sheet.whole();
            if !whole && !changes {
                ui.ctx().request_repaint();
            }
            let shown = self.sheet.found.as_ref().map(|found| found.shown(self.sheet.shows, t.view.em())).unwrap_or_default();
            Section::bare(ui, "kern.shows", |ui| {
                let all = [
                    Segment::words(Shows::Touching, words.touch.as_str()),
                    Segment::words(Shows::Near, words.near.as_str()),
                    Segment::words(Shows::All, words.every.as_str()),
                ];
                let line = panel::one(ui);
                if let Some(shows) = panel::segments(ui, line, Some(self.sheet.shows), &all) {
                    self.sheet.shows = shows;
                }
                // Whose pairs these are, and how many so far.
                let count = format!("{}{}", shown.len(), if whole { "" } else { "\u{2026}" });
                panel::over_list(ui, &show(&t.view, &t.pair), &count);
            });
            if shown.is_empty() && whole {
                let free = fill(words.no_collisions.as_str(), "pair", &show(&t.view, &t.pair));
                Section::bare(ui, "kern.free", |ui| panel::empty(ui, &free));
            } else if let Some(pair) = self.cells(ui, cx, &t.view, &t.pair, &shown, words) {
                Self::sheet_go(&t.view, &pair, cx);
            }
        });
        let update = HeadIcon::new("update", Icon::Refresh, words.update.as_str()).off(target.is_none());
        if room(ui, foot, "kern.foot", |ui| panel::foot(ui, Vec::new(), vec![update])).is_some() {
            (self.sheet.found, self.sheet.next) = (None, None);
        }
    }

    /// The pairs `shown` that one sees, as many beside each other as there is room for; returns the one that was pressed.
    fn cells(&self, ui: &mut Ui, cx: &PlaceCx<'_>, view: &View, held: &Pair, shown: &[usize], words: &KernToolWords) -> Option<Pair> {
        let look = Look::of(ui);
        let found = self.sheet.found.as_ref()?;
        let (em, deep) = (view.em(), to_left(view, held));
        let shared = view.kern(&held.0, &held.1);
        let mut picked = None;
        kit::bare_scroll(ui);
        egui::ScrollArea::vertical().id_salt("kern collisions").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
            let origin = ui.max_rect().min + vec2(part::M, 0.0);
            let width = (ui.max_rect().width() - 2.0 * part::M).max(1.0);
            let columns = ((width / WIDEST) as usize).max(COLUMNS);
            let cell = vec2(width / columns as f32, CELL);
            ui.set_height(shown.len().div_ceil(columns) as f32 * CELL + part::M);
            let first = (seen.top() / CELL).floor().max(0.0) as usize * columns;
            let count = ((seen.height() / CELL).ceil().max(0.0) as usize + 1) * columns;
            for (i, nth) in shown.iter().enumerate().skip(first).take(count) {
                let Some((_, l, r, _)) = found.nearest.get(*nth) else { continue };
                let (Some(left), Some(right)) = (found.lefts.get(*l), found.rights.get(*r)) else { continue };
                let at = vec2((i % columns) as f32 * cell.x, (i / columns) as f32 * cell.y);
                let rect = Rect::from_min_size(origin + at, cell).shrink(0.5);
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
                    ui.painter().rect_filled(rect, look.radius_chip, if on { look.soft } else { look.hover });
                }
                draw_pair(ui, view, cx.ink, &pair, (rect.shrink2(vec2(part::XS, 0.0)), LETTERS, true), if bad { look.bad } else { look.ink });
                // A pair with a value of its own says it.
                if (value - shared).abs() > 0.01 {
                    let foot = pos2(rect.center().x, rect.bottom() - part::S);
                    say(ui, foot, egui::Align2::CENTER_CENTER, &signed(value.round()), font(part::OVER_LIST), look.quiet);
                }
                if response.clicked() {
                    picked = Some(pair);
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
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_is_measured_in_slices_and_loses_nothing_that_touches() {
        let view = crate::places::edit::kern::tests::view_of(&[("n", 'n'), ("o", 'o')]);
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
        assert_eq!(found.shown(Shows::Touching, view.em()).len(), close);
        let (some, all) = (found.shown(Shows::Near, view.em()).len(), found.shown(Shows::All, view.em()).len());
        assert!(close <= some && some <= all && all == 6_500);
        // Nothing to compare ends at once.
        found = Found::new(&view, &pair, Alone::default());
        found.rights.clear();
        found.go_on(&near, &view);
        assert!(found.whole() && found.nearest.is_empty());
    }
}
