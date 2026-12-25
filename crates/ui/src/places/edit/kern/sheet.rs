//! The tab Collisions of the panel Kerning (card K3): pairs with the gap between their letters, the closest first, those
//! that touch in red: only these, those that stand near as well, or all. Or those much too far apart, the widest first. It looks at every pair of the line in use, at the
//! pairs that get the kerning of the held one, or at every kerned pair of the font (`wide.rs`), and works with any tool. An
//! accented letter that collides where the plain one does not is found here.
//!
//! Two groups can have a great many pairs. Each pass measures some more of them ([`Found::go_on`]), and only the pairs
//! that show are drawn.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Ui, pos2, vec2};
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::Direction;
use serde_json::json;

use super::super::Canvas;
use super::super::lay::Line;
use super::gaps::{Gaps, Shows, far_from, touch};
use super::near::Near;
use super::panel::{draw_pair, over_foot, room};
use super::reading::reads;
use super::values::{self, Alone, Pair};
use super::wide::{At, Wide, at_of};
use super::{Kern, KernToolWords, Target, fill, pair_of, show};
use crate::app::plain_text;
use crate::places::kit::panel::{self, Button, Choice, HeadIcon, List, Section, Segment};
use crate::places::kit::{self, Icon, Way, number, press_on, say};
use crate::places::release::parts;
use crate::places::shared::line::Side;
use crate::places::shared::store::{Drawn, View};
use crate::places::tokens::{Look, font, part};
use crate::places::{PlaceCx, edit};

craft::ui::words! {
    /// The words of the tab Collisions that no other part of the panel has.
    pub struct CollisionWords {
        /// Where it looks: at every pair of the line in use, at the held pair with the members of its groups, or at every
        /// kerned pair.
        line: "glyphcraftKernCollisions.line" = "Line";
        pair: "glyphcraftKernCollisions.pair" = "Pair";
        font: "glyphcraftKernCollisions.font" = "Font";
        /// Over the numbers: how far apart the two letters stand, in units.
        gap: "glyphcraftKernCollisions.gap" = "Gap";
        none_in_line: "glyphcraftKernCollisions.noneInLine" = "No collisions in line";
        /// `{pair}` is the pair, such as To.
        none_in_pair: "glyphcraftKernCollisions.noneInPair" = "No collisions in pair {pair}";
        none_in_font: "glyphcraftKernCollisions.noneInFont" = "No collisions in font";
        /// The pairs much too far apart, beside those that touch.
        far: "glyphcraftKernCollisions.far" = "Far";
        none_far: "glyphcraftKernCollisions.noneFar" = "No pairs far apart";
        /// Ends the search in the font; what it found stays.
        stop: "glyphcraftKernCollisions.stop" = "Stop";
    }
}

/// Most pairs measured in one pass, and most letters asked for in one that the font has to make first.
const SLICE: usize = 3_000;
const MADE: usize = 200;
/// The height of a row and the size of its letters.
const ROW: f32 = 36.0;
const LETTERS: f32 = 24.0;
/// The height of the bar that says how far the search is.
const BAR: f32 = 6.0;

/// Where the tab looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    Line,
    Pair,
    Font,
}

/// What the tab keeps.
#[derive(Default)]
pub struct Sheet {
    scope: Scope,
    shows: Shows,
    found: Option<Found>,
    /// The same pairs in the font as it is now, while they are measured: until then the ones from before stay.
    next: Option<Found>,
    wide: Wide,
}

/// Which pairs are measured a part in each pass.
#[derive(Clone, Debug, PartialEq)]
enum Of {
    /// These, which stand in a line.
    Line(Vec<Pair>),
    /// Those of the two groups of a pair, which kerns alone on these sides.
    Pair(Pair, Alone),
}

/// Pairs that are measured at one weight.
struct Found {
    font: Arc<Font>,
    at: At,
    of: Of,
    /// How many pairs are measured.
    done: usize,
    /// How many passes waited for letters.
    waited: usize,
    /// The measured pairs. Those of a line are the letters at the same places in the two lists; those of a pair are every
    /// letter of the one list with every letter of the other.
    gaps: Gaps,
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

/// The pairs of these lines, each once. A character the font lacks has no name.
fn pairs_of<'l>(lines: impl Iterator<Item = &'l Line>) -> Vec<Pair> {
    let mut seen = HashSet::new();
    let all = lines.flat_map(|line| (0..line.gaps.len()).filter_map(move |gap| pair_of(line, gap)));
    all.filter(|pair| !pair.0.is_empty() && !pair.1.is_empty() && seen.insert(pair.clone())).collect()
}

/// The gap between two letters as they are kerned at the weight of `view`.
fn gap_of(near: &Near, view: &View, (left, first): (&str, &Drawn), (right, second): (&str, &Drawn)) -> Option<f64> {
    let to_left = view.doc.order.reads(left, right).is_some_and(|reads| reads.direction == Direction::Rtl);
    near.gap(first, second, view.kern(left, right), view.em(), to_left)
}

impl Found {
    fn new(near: &Near, view: &View, of: Of) -> Found {
        let (lefts, rights) = match &of {
            Of::Line(pairs) => pairs.iter().cloned().unzip(),
            Of::Pair(pair, alone) => (letters_of(view, pair, Side::Left, *alone), letters_of(view, pair, Side::Right, *alone)),
        };
        let gaps = Gaps { apart_from: far_from(near, view), ..Gaps::of(lefts, rights) };
        Found { font: Arc::clone(&view.doc.font), at: at_of(view), of, done: 0, waited: 0, gaps }
    }

    fn count(&self) -> usize {
        match self.of {
            Of::Line(_) => self.gaps.lefts.len(),
            Of::Pair(..) => self.gaps.lefts.len().saturating_mul(self.gaps.rights.len()),
        }
    }

    /// The places in the two lists of the letters of a pair.
    fn place(&self, nth: usize) -> (usize, usize) {
        let wide = self.gaps.rights.len().max(1);
        match self.of {
            Of::Line(_) => (nth, nth),
            Of::Pair(..) => (nth / wide, nth % wide),
        }
    }

    fn whole(&self) -> bool {
        self.done >= self.count()
    }

    fn is_of(&self, view: &View, of: &Of) -> bool {
        self.of == *of && self.at == at_of(view)
    }

    /// Whether these are the same pairs as those of `other`, for two pairs of the same groups.
    fn has_the_letters_of(&self, other: &Found) -> bool {
        matches!((&self.of, &other.of), (Of::Pair(..), Of::Pair(..)))
            && self.at == other.at
            && Arc::ptr_eq(&self.font, &other.font)
            && self.gaps.lefts == other.gaps.lefts
            && self.gaps.rights == other.gaps.rights
    }

    /// Measures some more pairs.
    fn go_on(&mut self, near: &Near, view: &View) {
        if self.whole() {
            return;
        }
        // Between two drawings a letter is there one pass after it was asked for.
        let letters = self.gaps.lefts.len() + self.gaps.rights.len();
        let late: Vec<&Arc<str>> = self.gaps.lefts.iter().chain(&self.gaps.rights).filter(|name| !view.ready(name)).take(MADE).collect();
        if !late.is_empty() && self.waited <= letters / MADE + 2 {
            for name in late {
                view.get(name);
            }
            self.waited += 1;
            return;
        }
        let end = self.done.saturating_add(SLICE).min(self.count());
        let rights: Vec<Rc<Drawn>> = self.gaps.rights.iter().map(|name| view.get(name)).collect();
        let mut row: Option<(usize, Rc<Drawn>)> = None;
        for i in self.done..end {
            let (l, r) = self.place(i);
            let (Some(left), Some(right), Some(second)) = (self.gaps.lefts.get(l), self.gaps.rights.get(r), rights.get(r)) else { continue };
            let first = match &row {
                Some((at, drawn)) if *at == l => Rc::clone(drawn),
                _ => {
                    let drawn = view.get(left);
                    row = Some((l, Rc::clone(&drawn)));
                    drawn
                }
            };
            let gap = gap_of(near, view, (left, &first), (right, second));
            // Letters that pass each other at different heights come last.
            let measured = (gap.unwrap_or(f64::INFINITY), l, r, touch(&view.doc, gap, left, right));
            self.gaps.add(measured);
        }
        self.done = end;
        self.gaps.settle();
    }
}

impl Sheet {
    /// Has the pairs `of`, and measures some more of them. While a value `changes`, a long list stays in the order it had:
    /// what shows is drawn as it is now all the same.
    fn follow(&mut self, near: &Near, view: &View, of: Of, changes: bool) {
        let font = &view.doc.font;
        if self.found.as_ref().is_none_or(|found| !found.is_of(view, &of)) {
            let mut new = Found::new(near, view, of.clone());
            // Another pair of the same groups keeps what is measured.
            if let Some(found) = self.found.take().filter(|found| found.has_the_letters_of(&new)) {
                new = Found { of: new.of, ..found };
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
        let next = self.next.take().filter(|next| next.is_of(view, &of) && Arc::ptr_eq(&next.font, font));
        let mut next = next.unwrap_or_else(|| Found::new(near, view, of));
        next.go_on(near, view);
        if next.whole() {
            self.found = Some(next);
        } else {
            self.next = Some(next);
        }
    }

    /// What is measured, and whether that is every pair where it looks. `None` while there is nothing yet.
    fn now(&self, cx: &PlaceCx<'_>, view: &View) -> Option<(&Gaps, bool)> {
        if self.scope == Scope::Font {
            return self.wide.found(cx, view);
        }
        let found = self.found.as_ref()?;
        Some((&found.gaps, self.next.is_none() && found.whole()))
    }

    /// Looks somewhere else. The font is looked at anew after somebody stopped that.
    fn look_at(&mut self, scope: Scope) {
        self.scope = scope;
        if self.wide.stopped() {
            self.wide = Wide::default();
        }
    }

    /// Forgets what is measured, so that the next pass begins anew.
    fn update(&mut self) {
        (self.found, self.next, self.wide) = (None, None, Wide::default());
    }
}

/// The lines of the text in use, that of the held pair, and the font at their weight.
fn in_use(canvas: &Canvas, target: Option<&Target>, cx: &PlaceCx<'_>) -> (View, Vec<Pair>) {
    let held = target.and_then(|t| canvas.laid.lines.get(t.line)).map(|line| line.text);
    let text = held.or_else(|| canvas.text().map(|text| text.id));
    let lines = || canvas.laid.lines.iter().filter(move |line| Some(line.text) == text);
    (lines().next().map_or_else(|| cx.view.clone(), |line| line.view.clone()), pairs_of(lines()))
}

impl Kern {
    pub(super) fn collisions(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let own = Env::of(ui).words::<CollisionWords>();
        let target = self.target(canvas);
        let (view, pairs) = in_use(canvas, target.as_ref(), cx);
        let of = match self.sheet.scope {
            Scope::Line => Some(Of::Line(pairs)),
            Scope::Pair => target.as_ref().map(|t| Of::Pair(t.pair.clone(), values::alone(&t.view, &t.pair))),
            Scope::Font => None,
        };
        // Without a held pair there is none to look at.
        let lacks = self.sheet.scope == Scope::Pair && of.is_none();
        let changes = self.changing();
        if let Some(of) = of {
            self.sheet.follow(&self.near, &view, of, changes);
        } else if self.sheet.scope == Scope::Font && !changes && !cx.changing() {
            if self.sheet.shows == Shows::Far {
                self.sheet.wide.with_far();
            }
            self.sheet.wide.keep(cx, ui.ctx(), &view);
        }
        let (over, foot) = over_foot(ui);
        let picked = if lacks {
            room(ui, over, "kern.over", |ui| {
                ui.add_space(part::M);
                Section::bare(ui, "kern.shows", |ui| self.where_to_look(ui, words, &own));
                Section::bare(ui, "kern.none", |ui| panel::empty(ui, words.no_pair.as_str()));
            });
            None
        } else {
            self.measured(ui, over, cx, (&view, target.as_ref().map(|t| &t.pair)), words, &own)
        };
        if let Some(pair) = picked {
            Self::sheet_go(&view, &pair, cx);
        }
        let part_done = if self.sheet.scope == Scope::Font { self.sheet.wide.progress() } else { None };
        if let Some(part_done) = part_done {
            if room(ui, foot, "kern.foot", |ui| searching(ui, words.collisions.as_str(), part_done, own.stop.as_str())) {
                self.sheet.wide.stop();
            }
        } else {
            let update = HeadIcon::new("update", Icon::Refresh, words.update.as_str()).off(lacks);
            if room(ui, foot, "kern.foot", |ui| panel::foot(ui, Vec::new(), vec![update])).is_some() {
                self.sheet.update();
                ui.ctx().request_repaint();
            }
        }
    }

    /// The list that says where the tab looks.
    fn where_to_look(&mut self, ui: &mut Ui, words: &KernToolWords, own: &CollisionWords) {
        let choices =
            [Choice::new(Scope::Line, own.line.as_str()), Choice::new(Scope::Pair, own.pair.as_str()), Choice::new(Scope::Font, own.font.as_str())];
        let line = panel::one(ui);
        if let Some(scope) = List::new(words.which.as_str(), Some(&self.sheet.scope), &choices).show(ui, line) {
            self.sheet.look_at(scope);
            ui.ctx().request_repaint();
        }
    }

    /// The pairs with their gaps, at the weight of `view`; gives the one that was pressed.
    fn measured(
        &mut self,
        ui: &mut Ui,
        over: Rect,
        cx: &PlaceCx<'_>,
        (view, held): (&View, Option<&Pair>),
        words: &KernToolWords,
        own: &CollisionWords,
    ) -> Option<Pair> {
        let scope = self.sheet.scope;
        let (shown, count, looked_at, whole) = match self.sheet.now(cx, view) {
            Some((gaps, whole)) => {
                let shown = gaps.shown(self.sheet.shows, view.em());
                let count = gaps.count(&shown);
                (shown, count, gaps.nearest.len(), whole)
            }
            None => (Vec::new(), String::from("0"), 0, false),
        };
        if !whole && scope != Scope::Font && !self.changing() {
            ui.ctx().request_repaint();
        }
        room(ui, over, "kern.over", |ui| {
            ui.add_space(part::M);
            Section::bare(ui, "kern.shows", |ui| {
                self.where_to_look(ui, words, own);
                let all = [
                    Segment::words(Shows::Touching, words.touch.as_str()),
                    Segment::words(Shows::Near, words.near.as_str()),
                    Segment::words(Shows::Far, own.far.as_str()),
                    Segment::words(Shows::All, words.every.as_str()),
                ];
                let line = panel::one(ui);
                if let Some(shows) = panel::segments(ui, line, Some(self.sheet.shows), &all) {
                    self.sheet.shows = shows;
                    ui.ctx().request_repaint();
                }
                // How many so far, and what the numbers of the rows are.
                if !whole || !shown.is_empty() {
                    panel::over_list(ui, &format!("{count}{}", if whole { "" } else { "\u{2026}" }), own.gap.as_str());
                }
            });
            if scope != self.sheet.scope {
                return None;
            }
            if !shown.is_empty() {
                return self.gap_rows(ui, cx, (view, held), &shown, words);
            }
            let said = match scope {
                _ if !whole => {
                    plain_text::refusal(&cx.app.tongue, self.sheet.wide.failure().filter(|_| scope == Scope::Font).unwrap_or_default(), None)
                }
                _ if looked_at == 0 => words.no_pairs.as_str().to_string(),
                _ if self.sheet.shows == Shows::Far => own.none_far.as_str().to_string(),
                Scope::Line => own.none_in_line.as_str().to_string(),
                Scope::Pair => fill(own.none_in_pair.as_str(), "pair", &held.map(|pair| show(view, pair)).unwrap_or_default()),
                Scope::Font => own.none_in_font.as_str().to_string(),
            };
            if !said.is_empty() {
                Section::bare(ui, "kern.free", |ui| panel::empty(ui, &said));
            }
            None
        })
    }

    /// The pairs `shown` that one sees; returns the one that was pressed.
    fn gap_rows(&self, ui: &mut Ui, cx: &PlaceCx<'_>, (view, held): (&View, Option<&Pair>), shown: &[usize], words: &KernToolWords) -> Option<Pair> {
        let look = Look::of(ui);
        let (gaps, _) = self.sheet.now(cx, view)?;
        let mut picked = None;
        kit::bare_scroll(ui);
        egui::ScrollArea::vertical().id_salt("kern collisions").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
            let (origin, width) = (ui.max_rect().min, ui.max_rect().width());
            ui.set_height(shown.len() as f32 * ROW);
            let first = (seen.top() / ROW).floor().max(0.0) as usize;
            let count = (seen.height() / ROW).ceil().max(0.0) as usize + 1;
            for (i, nth) in shown.iter().enumerate().skip(first).take(count) {
                let Some(pair) = gaps.pair(*nth) else { continue };
                let rect = Rect::from_min_size(origin + vec2(0.0, i as f32 * ROW), vec2(width, ROW));
                let on = held == Some(&pair);
                // As the font has it now: the list may be from before a change.
                let (left, right) = (&pair.0, &pair.1);
                let gap = gap_of(&self.near, view, (left, &view.get(left)), (right, &view.get(right)));
                let bad = touch(&view.doc, gap, left, right);
                let units = number(gap.map_or(f64::INFINITY, f64::round));
                let mut name = format!("{} {units}", show(view, &pair));
                if bad {
                    name = format!("{name}, {}", words.touch.as_str());
                }
                // Named by its letters: while the pairs are measured they still change their places.
                let response = press_on(ui, rect, ui.scope_id().with(("pair", left, right)), &name, true, on);
                if on || response.hovered() {
                    ui.painter().rect_filled(rect, 0.0, if on { look.soft } else { look.hover });
                }
                let end = pos2(rect.right() - part::SIDE, rect.center().y);
                let (way, ink) = (Way::of(rect), if bad { look.bad } else { look.quiet });
                let said = way.rect(say(ui, way.pos(end), way.anchor(Align2::RIGHT_CENTER), &units, font(part::TEXT), ink));
                let letters = Rect::from_min_max(pos2(rect.left() + part::SIDE, rect.top()), pos2(said.left() - part::M, rect.bottom()));
                draw_pair(ui, view, cx.ink, &pair, (way.rect(letters), LETTERS, false), if bad { look.bad } else { look.ink });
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

/// The bottom row while the font is looked at: how far that is, and Stop. Whether that was pressed.
fn searching(ui: &mut Ui, name: &str, part_done: f32, stop: &str) -> bool {
    let line = ui.available_rect_before_wrap();
    let button = Button::new(stop);
    let size = vec2(button.width(ui), part::field());
    let at = Rect::from_center_size(pos2(line.right() - part::SIDE - size.x / 2.0, line.center().y), size);
    let bar = Rect::from_center_size(line.center(), vec2(line.width(), BAR));
    let bar = Rect::from_min_max(pos2(line.left() + part::SIDE, bar.top()), pos2(at.left() - part::M, bar.bottom()));
    let way = Way::of(line);
    room(ui, way.rect(bar), "kern.bar", |ui| parts::bar(ui, name, part_done));
    button.show(ui, way.rect(at)).clicked()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_is_measured_in_slices_and_loses_nothing_that_touches() {
        let view = crate::places::edit::kern::tests::view_of(&[("n", 'n'), ("o", 'o')]);
        let names = |n: usize| (0..n).map(|i| Arc::from(if i % 2 == 0 { "n" } else { "o" })).collect::<Vec<Arc<str>>>();
        let of = Of::Pair(("n".into(), "o".into()), Alone::default());
        let near = Near::default();
        let mut found = Found::new(&near, &view, of.clone());
        (found.gaps.lefts, found.gaps.rights) = (names(100), names(65));
        let mut passes = 0;
        while !found.whole() {
            found.go_on(&near, &view);
            passes += 1;
            assert!(found.gaps.nearest.is_sorted_by(|a, b| a.0 <= b.0) && passes < 10);
        }
        assert_eq!((passes, found.gaps.nearest.len()), (3, 6_500));
        let close = found.gaps.nearest.iter().filter(|(gap, ..)| *gap <= 0.0).count();
        assert_eq!(found.gaps.shown(Shows::Touching, view.em()).len(), close);
        let (some, all) = (found.gaps.shown(Shows::Near, view.em()).len(), found.gaps.shown(Shows::All, view.em()).len());
        assert!(close <= some && some <= all && all == 6_500);
        // Nothing to compare ends at once.
        found = Found::new(&near, &view, of);
        found.gaps.rights.clear();
        found.go_on(&near, &view);
        assert!(found.whole() && found.gaps.nearest.is_empty());
    }
}
