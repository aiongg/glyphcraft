//! One combination, as large as one likes: the letter, and the mark one moves in the colour of what is held. A move goes
//! to the anchor of the letter, to that of the mark, or to this one ready-made letter. A badge at the mark has the number
//! of letters that are linked to it; the pane has the three moves as pictures, and those letters while the mark moves.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::Vec2;
use egui::{Key, Pos2, Rect, Response, Stroke, Ui, pos2, vec2};
use glyphcraft_model::metric as kinds;

use super::badge::{Badge, anchor, fact, fact_line};
use super::edit::{self, Mover, Reach};
use super::grid::Sign;
use super::grip::{Axis, Hand, LINE, Numbers};
use super::known::{self, Known, Put, Rules, Spot, partner};
use super::shaped::{Shape, State};
use super::sheet::shown;
use super::stand::{Piece, Point, Side, Stand, changed};
use super::{Marks, MarksWords, Mode, SIZE, fill, note, table};
use crate::places::edit::space::links::{self, Entered};
use crate::places::kit::{self, Chip, Icon, press_on};
use crate::places::shared::cell;
use crate::places::shared::line::{Cluster, Stage};
use crate::places::shared::pan::{Scene, key};
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, bold, gap, size};
use crate::places::{PlaceCx, Press, inset};
use glyphcraft_engine::cmd::text_preview_lines::LineText;

/// How far one press moves a mark, in units: plain, with Shift, with Alt.
pub const STEPS: [f64; 3] = [5.0, 20.0, 1.0];
/// Most letters the pane shows, and their size.
const SHOWN: usize = 63;
const LETTER: f32 = 32.0;
/// The height of a picture of a move with its badge, and the size of its letter at most.
const MOVE: f32 = 88.0;
const PICTURE: f32 = 60.0;
/// The room over and under a combination that would else be cut off, in points.
const AIR: f32 = 16.0;

/// Under way: shown on the paper, not yet an undo step.
struct Change {
    line: LineText,
    piece: usize,
    weight: usize,
    reach: Reach,
    side: Side,
    mover: Mover,
    dx: f64,
    dy: f64,
    how: How,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    /// The pointer has the mark.
    Drag,
    /// Arrow presses, the last one at `at` seconds.
    Presses { at: f64 },
}

/// The letters each move changes, for one state of the font.
type Changed = HashMap<(Side, Point), Rc<Vec<Arc<str>>>>;

/// Where a mark would stand that has no anchor yet: worked out once per state of the font, combination and weight.
struct Offer {
    known: Rc<Known>,
    line: LineText,
    weight: usize,
    put: Option<Put>,
}

/// The state of the page.
#[derive(Default)]
pub struct One {
    /// What a move changes, if the held mark can be moved so.
    pub side: Side,
    /// The held mark, by its place among the glyphs of the combination; the last one without it.
    pub mark: Option<usize>,
    /// The name of the mark to hold when the page opens.
    pub want: Option<Arc<str>>,
    pub hand: Hand,
    pub numbers: Numbers,
    change: Option<Change>,
    changed: Option<(Rc<Known>, Changed)>,
    offer: Option<Offer>,
    /// Go on to the combination beside this one once the font has the last change: backwards, and past those already
    /// looked at.
    pub step: Option<(bool, bool)>,
}

impl One {
    /// Forgets the change; whoever calls says what becomes of it.
    pub fn settle(&mut self) {
        self.change = None;
        self.hand.drop_it();
    }

    pub fn is_changing(&self) -> bool {
        self.change.is_some()
    }

    /// When the last press of a run was.
    pub fn pressed(&self) -> Option<f64> {
        match self.change.as_ref()?.how {
            How::Presses { at } => Some(at),
            How::Drag => None,
        }
    }
}

/// The combination as it stands now.
pub(super) struct Opened {
    known: Rc<Known>,
    weight: Weight,
    shape: Rc<Shape>,
    line: LineText,
    /// Before the change under way, and with it.
    pub(super) still: Stand,
    now: Stand,
    /// The held mark.
    pub(super) held: Option<usize>,
}

impl Opened {
    /// The glyph of the held mark.
    pub(super) fn mark(&self) -> Option<Arc<str>> {
        self.still.pieces.get(self.held?).map(|piece| Arc::clone(&piece.name))
    }
}

/// A move: the glyph it is about, its name, and the step in the Edit menu.
#[derive(Default)]
struct Told {
    glyph: Arc<str>,
    choice: String,
    undo: String,
}

impl Opened {
    pub(super) fn piece(&self) -> Option<&Piece> {
        self.still.pieces.get(self.held?)
    }
}

/// The places of a glyph as they are now, also while one moves.
fn spots_now<'a>(cx: &PlaceCx<'_>, view: &'a View, known: &'a Known, weight: &'a Weight) -> impl Fn(&str) -> Vec<Spot> + 'a {
    let moving = cx.app.session.interaction().is_some();
    move |glyph| if moving { known::live(&view.doc.font, &known.data, weight, glyph) } else { known.spots(weight, glyph) }
}

/// A place by its name without a number: `top` for `top_2`.
fn plain(spot: &str) -> &str {
    spot.rsplit_once('_').filter(|(p, n)| !p.is_empty() && n.chars().all(|c| c.is_ascii_digit())).map_or(spot, |(p, _)| p)
}

impl Marks {
    /// Reads the held combination; `None` until it is shaped, or without one.
    pub(super) fn opened(&mut self, cx: &mut PlaceCx<'_>) -> Option<Opened> {
        let known = self.known(cx)?;
        let weight = cx.view.weight().cloned()?;
        self.sheet.aim(&known, cx);
        self.sheet.grid(&known, cx);
        let line = self.sheet.line();
        self.sheet.shape(vec![line.clone()], &known, cx);
        let shape = self.sheet.shapes.get(&line)?;
        let still = Stand::of(&shape, &known, &known.font, &weight, &|glyph| known.spots(&weight, glyph));
        let now = if cx.app.session.interaction().is_some() {
            Stand::of(&shape, &known, &cx.view.doc.font, &weight, &spots_now(cx, &cx.view, &known, &weight))
        } else {
            still.clone()
        };
        // While the font is being built for it the line stands in for the shaped one, which may have other glyphs.
        let waits = self.sheet.shapes.waiting().contains(&line);
        let want = if waits { self.one.want.clone() } else { self.one.want.take() };
        if let Some(want) = want {
            self.one.mark = still.marks().rev().find(|i| still.pieces.get(*i).is_some_and(|p| p.name == want));
        }
        // The mark typed last, wherever it stands in a line read from right to left.
        let typed = self.sheet.held.get(1..).and_then(<[Sign]>::last).and_then(|s| s.glyph.as_ref());
        let last = || still.marks().rev().find(|i| still.pieces.get(*i).is_some_and(|p| Some(&p.name) == typed));
        let held = self.one.mark.filter(|i| still.marks().any(|m| m == *i)).or_else(last).or_else(|| still.marks().next_back());
        Some(Opened { known, weight, shape, line, still, now, held })
    }

    /// What a move of the held mark can go to, the usual one first.
    fn sides(&self, open: &Opened, cx: &PlaceCx<'_>) -> Vec<Side> {
        let Some(piece) = open.piece() else { return Vec::new() };
        let can = |side: &Side| Mover::of(&open.known, &cx.view.doc.font, &open.weight, self.reach, piece, *side).is_some();
        [Side::Letter, Side::Mark, Side::Only].into_iter().filter(can).collect()
    }

    fn side(&self, open: &Opened, cx: &PlaceCx<'_>) -> Option<Side> {
        if let Some(change) = &self.one.change {
            return Some(change.side);
        }
        let sides = self.sides(open, cx);
        sides.iter().find(|s| **s == self.one.side).or(sides.first()).copied()
    }

    /// The ready-made letters that change with the held mark.
    fn changes(&mut self, open: &Opened, side: Side) -> Rc<Vec<Arc<str>>> {
        let Some(piece) = open.piece() else { return Rc::default() };
        let spots = |glyph: &str| open.known.spots(&open.weight, glyph);
        let point = match (side, &piece.inside) {
            (Side::Only, Some(inside)) => Some(Point { glyph: Arc::clone(&inside.glyph), spot: inside.index.to_string().into() }),
            _ => piece.point(side, &spots),
        };
        let Some(point) = point else { return Rc::default() };
        if !self.one.changed.as_ref().is_some_and(|(seen, _)| Rc::ptr_eq(seen, &open.known)) {
            self.one.changed = Some((Rc::clone(&open.known), HashMap::new()));
        }
        let Some((_, kept)) = &mut self.one.changed else { return Rc::default() };
        let list = kept.entry((side, point)).or_insert_with(|| Rc::new(changed(&open.known, &open.weight, side, piece)));
        Rc::clone(list)
    }

    /// A glyph in a sentence: a letter by its character, a mark by its name in small letters.
    fn in_words_of(open: &Opened, glyph: &str, cx: &PlaceCx<'_>) -> String {
        if open.known.stands_on(glyph) { table::spoken(&open.known, glyph) } else { cx.view.doc.show(glyph) }
    }

    /// What a move by `side` goes to.
    fn told(open: &Opened, side: Side, cx: &PlaceCx<'_>, words: &MarksWords) -> Told {
        let Some(piece) = open.piece() else { return Told::default() };
        let point = piece.point(side, &|glyph| open.known.spots(&open.weight, glyph));
        let (choice, undo, glyph) = match (side, &piece.inside, &point) {
            (Side::Only, Some(inside), _) => (&words.only, &words.undo_only, Arc::clone(&inside.glyph)),
            (Side::Mark, ..) => (&words.everywhere, &words.undo_mark, Arc::clone(&piece.name)),
            (_, _, Some(point)) => {
                let choice = match plain(&point.spot) {
                    "top" => &words.all_above,
                    "bottom" => &words.all_below,
                    _ => &words.all_here,
                };
                (choice, &words.undo_letter, Arc::clone(&point.glyph))
            }
            _ => return Told::default(),
        };
        let letter = Self::in_words_of(open, &glyph, cx);
        let filled = |text: &str, mark: &str| fill(&fill(text, "mark", mark), "letter", &letter);
        let mark = table::spoken(&open.known, &piece.name);
        Told { choice: filled(choice.as_str(), &table::title(&open.known, &piece.name)), undo: filled(undo.as_str(), &mark), glyph }
    }

    /// What a press can choose for the held mark: the moves there are, and for one that was placed by hand going back to
    /// the anchors.
    fn choices(&self, open: &Opened, cx: &PlaceCx<'_>) -> Vec<Side> {
        let mut sides = self.sides(open, cx);
        if open.piece().is_some_and(Piece::by_hand) {
            sides.insert(0, Side::Letter);
        }
        sides
    }

    /// Chooses what a move goes to. A mark that was placed by hand follows the anchors again unless it stays alone.
    fn choose(&mut self, open: &Opened, side: Side, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        self.finish(cx);
        self.one.numbers.close();
        self.one.side = side;
        let by_hand = open.piece().filter(|p| side != Side::Only && p.by_hand());
        if let Some(inside) = by_hand.and_then(|p| p.inside.as_ref()) {
            let label = fill(words.undo_follow.as_str(), "letter", &cx.view.doc.show(&inside.glyph));
            if let Some(command) = edit::follow(&cx.view.doc.font, &inside.glyph, inside.index, &label) {
                cx.edit(command);
            }
        }
    }

    /// How many letters move along by `side`.
    fn badge(&mut self, open: &Opened, side: Side) -> Option<Badge> {
        if side == Side::Only { Some(Badge::alone()) } else { Badge::linked(self.changes(open, side).len()) }
    }

    /// The moves of the held mark as pictures: the letter, the mark, the ready-made letter, each with the number of
    /// letters that move along. Returns the one that was pressed.
    pub(super) fn moves(&mut self, ui: &mut Ui, cx: &PlaceCx<'_>, open: &Opened, now: Option<Side>, words: &MarksWords) -> Option<Side> {
        let look = Look::of(ui);
        let room = ui.allocate_space(vec2(ui.available_width(), MOVE)).1;
        let wide = room.width() / 3.0;
        let mut pressed = None;
        for (i, side) in self.choices(open, cx).into_iter().enumerate() {
            let rect = Rect::from_min_size(pos2(room.left() + i as f32 * wide, room.top()), vec2(wide - gap::XS, MOVE - gap::XS));
            let told = Self::told(open, side, cx, words);
            let on = now == Some(side);
            let response = press_on(ui, rect, ui.scope_id().with(("move", i)), &told.choice, true, on);
            if on || response.hovered() {
                ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
            }
            let line = rect.bottom() - 26.0;
            let foot = Rect::from_min_max(pos2(rect.left(), line), rect.max);
            let place = Rect::from_min_max(rect.min, pos2(rect.right(), line)).shrink(6.0);
            let most = PICTURE / cx.view.em() as f32;
            cell::fitted(ui.painter(), look, &cx.view, cx.ink, &told.glyph, (place, most), look.ink);
            if let Some(badge) = self.badge(open, side) {
                badge.paint(ui, foot, on);
            }
            if response.on_hover_text(told.choice).clicked() {
                pressed = Some(side);
            }
        }
        pressed
    }

    /// The held mark stands `dx` and `dy` units off where it was when this drag or run of presses began.
    fn move_by(&mut self, open: &Opened, dx: f64, dy: f64, how: How, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(piece) = open.held else { return };
        if !self.goes_on(open, piece, cx, how == How::Drag) {
            self.close(cx);
            let Some(side) = self.side(open, cx) else { return };
            let mover = open.piece().and_then(|p| Mover::of(&open.known, &cx.view.doc.font, &open.weight, self.reach, p, side));
            let Some(mover) = mover else { return };
            let label = Self::told(open, side, cx, words).undo;
            cx.begin(&label);
            let line = open.line.clone();
            self.one.change = Some(Change { line, piece, weight: cx.focus.weight, reach: self.reach, side, mover, dx: 0.0, dy: 0.0, how });
        }
        let Some(side) = self.one.change.as_ref().map(|c| c.side) else { return };
        let label = Self::told(open, side, cx, words).undo;
        // A pointer that rests asks for nothing new.
        if let Some(change) = self.one.change.as_mut().filter(|c| (c.dx, c.dy) != (dx, dy)) {
            (change.dx, change.dy, change.how) = (dx, dy, how);
            cx.preview(change.mover.command(dx, dy, &label));
        }
    }

    fn goes_on(&self, open: &Opened, piece: usize, cx: &PlaceCx<'_>, drag: bool) -> bool {
        self.one.change.as_ref().is_some_and(|c| {
            c.piece == piece && c.line == open.line && c.weight == cx.focus.weight && c.reach == self.reach && (c.how == How::Drag) == drag
        })
    }

    /// Makes the change under way an undo step; one that ends where it began leaves none.
    pub(super) fn close(&mut self, cx: &mut PlaceCx<'_>) {
        match self.one.change.take() {
            Some(c) if c.dx == 0.0 && c.dy == 0.0 => cx.cancel(),
            _ => cx.commit(),
        }
    }

    /// The numbers beside the held mark: its height, and how far it is off the middle of the letter.
    fn enter(&mut self, open: &Opened, axis: Axis, text: &str, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        self.finish(cx);
        let Some(Entered::Value(to)) = links::read(text, crate::places::shared::line::Side::Left, |_| None) else { return };
        let Some((height, across)) = open.held.and_then(|i| open.now.numbers(i, &cx.view)) else { return };
        let (dx, dy) = match axis {
            Axis::Height => (0.0, to - height),
            Axis::Across => (to - across, 0.0),
        };
        let Some(side) = self.side(open, cx) else { return };
        let mover = open.piece().and_then(|p| Mover::of(&open.known, &cx.view.doc.font, &open.weight, self.reach, p, side));
        if let Some(mover) = mover.filter(|_| dx.abs() > 1e-6 || dy.abs() > 1e-6) {
            let label = Self::told(open, side, cx, words).undo;
            cx.edit(mover.command(dx, dy, &label));
        }
    }

    /// Where the mark that has no anchor would stand once the letter gets one, or where its form for the letter stands.
    fn offered(&mut self, open: &Opened, cx: &PlaceCx<'_>) -> Option<Put> {
        if let Some(offer) = &self.one.offer
            && Rc::ptr_eq(&offer.known, &open.known)
            && offer.line == open.line
            && offer.weight == cx.focus.weight
        {
            return offer.put.clone();
        }
        let find = || {
            let (letter, mark) = open.shape.loose(&open.known)?;
            let Some((glyph, spot)) = open.known.lack(&letter, &mark) else {
                let form = open.known.form_for(&letter, &mark)?;
                let own = open.known.spots(&open.weight, &form);
                let on = open.known.spots(&open.weight, &letter);
                let (at, by) = on.iter().find_map(|at| Some((at, partner(&own, &at.name)?)))?;
                return Some(Put::new(&form, at.x - by.x, at.y - by.y));
            };
            if glyph != letter {
                return None;
            }
            let (x, y) = open.known.proposal(&mut Rules::default(), open.weight.nearest()?, &glyph, &spot);
            let own = open.known.spots(&open.weight, &mark);
            let by = partner(&own, &spot)?;
            Some(Put::new(&mark, x - by.x, y - by.y))
        };
        let put = find();
        self.one.offer = Some(Offer { known: Rc::clone(&open.known), line: open.line.clone(), weight: cx.focus.weight, put: put.clone() });
        put
    }

    /// The paper with the combination.
    pub(super) fn one_paper(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let look = Look::of(ui);
        let room = ui.max_rect();
        if let Some((back, any)) = self.one.step.filter(|_| cx.app.session.interaction().is_none()) {
            self.one.step = None;
            self.go_beside(back, any, cx);
        }
        let Some(mut open) = self.opened(cx) else {
            return;
        };
        let master = open.weight.nearest().and_then(|id| cx.view.doc.font.master(id).ok());
        let metric = |kind: &str, or: f64| master.map_or(or, |m| cx.view.doc.font.metric_pos(m, kind, or));
        let em = cx.view.em();
        let high = metric(kinds::ASCENDER, em * 0.74);
        let low = metric(kinds::DESCENDER, em * -0.26);
        let x_height = metric(kinds::X_HEIGHT, em * 0.5);
        let width = open.still.width;
        // Before the change under way, so that the letter stays while its mark is moved.
        let offer = if open.shape.state == State::Loose { self.offered(&open, cx) } else { None };
        let offered = offer.as_ref().and_then(|put| Some(cx.view.get(&put.name).bounds? + Vec2::new(put.dx, put.dy)));
        let all = open.still.bounds(&cx.view).into_iter().chain(offered).reduce(|a, b| a.union(b)).unwrap_or_default();
        // Above the letter there is room for what stands on it.
        let middle = (high * 1.25 + low) / 2.0;
        let (size, base) = stands(room, em, middle, (all.y0, all.y1), self.size, self.pan.moved());
        let scale = size / em as f32;
        let start = room.center().x - width as f32 * scale / 2.0;
        let usual = Stage { origin: pos2(start, base), scale };
        let held = key(&open.line);
        let (all, letter) = ((0.0, width), (0.0, width));
        let scene = Scene { stage: usual, size, mark: 0.0, text: held, held, all, letter, high, low };
        let stage = self.pan.place(room, &scene);

        let boxes: Vec<_> = open.now.marks().filter_map(|i| Some((i, open.now.pieces.get(i)?.bounds(&cx.view)?))).collect();
        if self.one.hand.is_on() || !self.pan.busy() {
            let did = self.one.hand.read(ui, canvas, &stage, &boxes);
            if let Some(mark) = did.took {
                // A run of presses ends before the drag begins; the hand keeps the mark.
                self.close(cx);
                self.one.mark = Some(mark);
                self.one.numbers.close();
                open.held = Some(mark);
            }
            if let Some((dx, dy)) = did.by {
                self.move_by(&open, dx, dy, How::Drag, cx, words);
            }
            if did.ended {
                self.finish(cx);
            }
            let twice = did
                .twice
                .or_else(|| canvas.double_clicked().then(|| (0..open.now.pieces.len()).find(|i| !boxes.iter().any(|b| b.0 == *i))).flatten());
            if let Some(piece) = twice.and_then(|i| open.now.pieces.get(i)) {
                self.finish(cx);
                cx.open_in_edit(self.as_seen(&piece.name));
            }
        }

        let clip = ui.painter().with_clip_rect(room.intersect(ui.clip_rect()));
        if !self.clean {
            for y in [0.0, x_height] {
                clip.hline(room.x_range(), stage.point(0.0, y).y.round() + 0.5, Stroke::new(1.0, look.hair));
            }
        }
        let loose = open.shape.state != State::Sits;
        for (i, piece) in open.now.pieces.iter().enumerate() {
            let held = !self.clean && !loose && open.held == Some(i);
            // A mark without an anchor stands nowhere yet: it shows where it would, below, or else pale.
            if piece.loose && offer.is_some() {
                continue;
            }
            let colour = match (held, piece.loose) {
                (true, _) => look.hold,
                (_, true) => look.pale,
                _ => look.ink,
            };
            cx.ink.letter(&clip, &cx.view.get(&piece.name), stage.point(piece.dx, piece.dy), scale, colour);
        }
        if let Some(put) = offer {
            let mark = cx.view.get(&put.name);
            cx.ink.letter(&clip, &mark, stage.point(put.dx, put.dy), scale, look.pale);
            let lack = open.shape.loose(&open.known).and_then(|(letter, mark)| open.known.lack(&letter, &mark));
            if let (Some(b), Some((glyph, spot))) = (mark.bounds.filter(|_| !self.clean), lack) {
                let at = stage.point(b.x1 + put.dx, b.center().y + put.dy) + vec2(gap::S, 0.0);
                let give = Badge::missing().button(ui, at, cx.slot.with("marks missing anchor"), words.give_one.as_str(), true).clicked();
                if give {
                    self.give_one(&open.known, glyph, &spot, cx, words);
                }
            }
        }
        if self.clean {
            return;
        }
        let numbers = open.held.filter(|_| !loose).and_then(|i| Some((open.now.pieces.get(i)?.bounds(&cx.view)?, open.now.numbers(i, &cx.view)?)));
        if let Some((mark, (height, across))) = numbers {
            if self.one.hand.is_on() {
                // The middle of the letter, to put the mark over it.
                let x = stage.x(mark.center().x - across);
                clip.vline(x, room.y_range(), Stroke::new(1.0, if across.abs() < 0.5 { look.hold } else { look.hair }));
            }
            let right = stage.x(width).max(stage.x(mark.x1));
            let at = stage.point(mark.x1, height) + vec2(2.0, 0.0);
            // A mark out of sight takes its numbers along.
            let whole = ui.clip_rect();
            ui.set_clip_rect(whole.intersect(room));
            let values = [(Axis::Height, words.height.as_str(), height), (Axis::Across, words.across.as_str(), across)];
            let entered = self.one.numbers.show(ui, room, cx.slot.with("marks number"), at, right, &values);
            let below = pos2(Numbers::left(room, right) + 6.0, at.y + values.len() as f32 * LINE);
            let switched = self.link(ui, below, &open, cx, words);
            ui.set_clip_rect(whole);
            if let Some((axis, text)) = entered {
                self.enter(&open, axis, &text, cx, words);
            } else if let Some(side) = switched {
                self.choose(&open, side, cx, words);
            }
        }
    }

    /// The badge under the numbers: how many letters move along. A press takes this one out, or lets it follow again.
    /// Returns what to choose.
    fn link(&mut self, ui: &Ui, at: Pos2, open: &Opened, cx: &PlaceCx<'_>, words: &MarksWords) -> Option<Side> {
        let now = self.side(open, cx)?;
        let badge = self.badge(open, now)?;
        let choices = self.choices(open, cx);
        let other = choices.iter().find(|s| (**s == Side::Only) != (now == Side::Only)).copied();
        let name = Self::told(open, other.unwrap_or(now), cx, words).choice;
        let pressed = badge.button(ui, at, cx.slot.with("marks link"), &name, other.is_some()).clicked();
        other.filter(|_| pressed)
    }

    /// The combination by name, what a move goes to, and the letters that move along as they are now.
    pub(super) fn one_pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let look = Look::of(ui);
        let Some(open) = self.opened(cx) else { return };
        let signs: Vec<Sign> = self.sheet.held.clone();
        let known = Rc::clone(&open.known);
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::M);
            let rect = ui.allocate_space(vec2(ui.available_width(), size::line(22.0))).1;
            kit::text::lay_line(ui, rect.left_center(), &shown(&signs, &known, &cx.view.doc), bold(size::TITLE), look.text, rect.width());
            let codes: Vec<String> = signs.iter().filter_map(|s| s.code).map(|c| format!("U+{c:04X}")).collect();
            note(ui, &codes.join(" + "));
        });
        let dots = self.keeps_dot(ui, cx, &known, (&open.line, &open.shape), words);
        match open.shape.state {
            State::Sits => {}
            State::Loose if dots => {}
            State::Loose => self.no_place(ui, cx, &known, open.shape.loose(&known), words),
            State::Lacks => self.not_there(ui, cx, &known, &signs, words),
            State::Unwritten => inset(ui, gap::L, |ui| fact(ui, Icon::Warning, words.unwritten.as_str(), "")),
        }
        if open.shape.state == State::Sits {
            self.what_moves(ui, cx, &open, words);
        }
        self.as_one(ui, cx, &known, &signs, &open.shape, words);
        self.in_words(ui, cx, &known, &signs, words);
    }

    fn what_moves(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, open: &Opened, words: &MarksWords) {
        let Some(piece) = open.piece() else {
            let glyph = open.now.pieces.first().map(|p| Arc::clone(&p.name));
            inset(ui, gap::L, |ui| {
                ui.add_space(gap::S);
                fact(ui, Icon::Joined, words.one_drawing.as_str(), "");
                if let Some(glyph) = glyph.filter(|_| kit::button(ui, words.draw.as_str(), true, true).clicked()) {
                    cx.open_in_edit(self.as_seen(&glyph));
                }
            });
            return;
        };
        let now = self.side(open, cx);
        let (mut choose, mut remove) = (None, false);
        cx.section(ui, "marks moves", words.moves.as_str(), None, false, |ui, cx| {
            if self.choices(open, cx).is_empty() {
                let line = fact_line(ui, Icon::Warning, words.not_here.as_str(), "");
                kit::tip(ui, "no anchor", line, words.anchor_tip.as_str());
            } else {
                choose = self.moves(ui, cx, open, now, words);
            }
            // The word in fonts, for those who look for it, and where it stands.
            let spots = spots_now(cx, &cx.view, &open.known, &open.weight);
            let point = now.and_then(|side| piece.point(side, &spots));
            let there = point.as_ref().and_then(|p| Some((p, spots(&p.glyph).into_iter().find(|s| s.name == p.spot)?)));
            if let Some((point, spot)) = there {
                let sign = words.sign(&open.known, &point.spot);
                let line = anchor(ui, cx, Icon::Anchor, &point.spot, sign, &format!("{}, {}", kit::number(spot.x), kit::number(spot.y)));
                kit::tip(ui, "anchor", line, words.anchor_tip.as_str());
                if now == Some(Side::Letter) {
                    remove = kit::button(ui, words.remove.as_str(), true, true).clicked();
                }
            }
        });
        if let Some(side) = choose {
            self.choose(open, side, cx, words);
        }
        if remove && let Some(point) = piece.point(Side::Letter, &|glyph| open.known.spots(&open.weight, glyph)) {
            self.finish(cx);
            let letter = Self::in_words_of(open, &point.glyph, cx);
            let label = fill(&fill(words.removed.as_str(), "place", &words.place(&point.spot)), "letter", &letter);
            if let Some(command) = edit::remove(&cx.view.doc.font, &point.glyph, &point.spot, &label) {
                cx.edit(command);
            }
        }
        let Some(side) = now else { return };
        let list = self.changes(open, side);
        // The one letter that stands alone is on the paper.
        if list.is_empty() || (side == Side::Only && list.len() == 1) {
            return;
        }
        let mut picked = None;
        cx.section(ui, "marks change", words.these_change.as_str(), Some(list.len()), false, |ui, cx| {
            let chips: Vec<Chip> = list.iter().take(SHOWN).map(|n| Chip { name: Arc::clone(n), ..Chip::default() }).collect();
            picked = kit::chips(ui, "marks change", &cx.view, cx.ink, &chips, LETTER, |_| ());
            if list.len() > SHOWN {
                note(ui, &fill(words.and_more.as_str(), "count", &(list.len() - SHOWN).to_string()));
            }
        });
        if let Some(name) = picked {
            self.finish(cx);
            cx.hold(&name);
            self.one.mark = None;
            self.sheet.follow();
        }
    }

    /// The way back to the sheet, to the combinations beside this one, and which weights a move goes to.
    pub(super) fn one_options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        if kit::button(ui, words.all.as_str(), false, true).clicked() {
            self.overview(cx);
        }
        for (back, name) in [(true, words.previous.as_str()), (false, words.next.as_str())] {
            if kit::button(ui, name, false, true).clicked() {
                self.step(back, true, cx);
            }
        }
        if cx.view.doc.weights.len() > 1 {
            let choices = [
                (Reach::Weight, words.this_weight.as_str(), words.this_weight_tip.as_str()),
                (Reach::Every, words.every_weight.as_str(), words.every_weight_tip.as_str()),
            ];
            if let Some(reach) = kit::segments(ui, self.reach, &choices) {
                self.finish(cx);
                self.reach = reach;
            }
        }
    }

    pub(super) fn one_key(&mut self, press: Press, cx: &mut PlaceCx<'_>, words: &MarksWords) -> bool {
        if self.pan.key(press) {
            return true;
        }
        match press.key {
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                let [step, shift, alt] = STEPS;
                let by = if press.mods.shift {
                    shift
                } else if press.mods.alt {
                    alt
                } else {
                    step
                };
                let (dx, dy) = match press.key {
                    Key::ArrowLeft => (-by, 0.0),
                    Key::ArrowRight => (by, 0.0),
                    Key::ArrowUp => (0.0, by),
                    _ => (0.0, -by),
                };
                let Some(open) = self.opened(cx) else { return true };
                let on = open.held.is_some_and(|piece| self.goes_on(&open, piece, cx, false));
                let run = self.one.change.as_ref().filter(|_| on).map_or((0.0, 0.0), |c| (c.dx, c.dy));
                let at = cx.now();
                self.move_by(&open, run.0 + dx, run.1 + dy, How::Presses { at }, cx, words);
            }
            Key::Tab => self.step(press.mods.shift, press.mods.shift, cx),
            Key::Q => {
                self.finish(cx);
                let Some(open) = self.opened(cx) else { return true };
                let sides = self.sides(&open, cx);
                let at = self.side(&open, cx).and_then(|now| sides.iter().position(|s| *s == now));
                if let Some(next) = at.and_then(|at| sides.get((at + 1) % sides.len().max(1))) {
                    self.one.side = *next;
                }
            }
            Key::W => {
                self.finish(cx);
                let Some(open) = self.opened(cx) else { return true };
                let marks: Vec<usize> = open.still.marks().collect();
                let at = marks.iter().position(|m| Some(*m) == open.held).unwrap_or(0);
                self.one.mark = marks.get((at + 1) % marks.len().max(1)).copied();
            }
            Key::E if cx.view.doc.weights.len() > 1 => {
                self.finish(cx);
                self.reach = if self.reach == Reach::Every { Reach::Weight } else { Reach::Every };
            }
            // Held down it shows only the letters; it does nothing by itself.
            Key::Space => {}
            Key::Escape if self.one.is_changing() => {
                self.one.settle();
                cx.cancel();
            }
            Key::Escape => self.overview(cx),
            _ => return false,
        }
        true
    }

    /// Goes to the combination beside this one once the change under way is in the font.
    pub(super) fn step(&mut self, back: bool, any: bool, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.one.step = Some((back, any));
    }

    /// Opens the held combination. A letter by itself takes the first mark that sits on it.
    pub(super) fn turn_to_one(&mut self, side: Option<Side>, mark: Option<Arc<str>>, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let Some(known) = self.known(cx) else { return };
        self.turn(Mode::One);
        self.sheet.aim(&known, cx);
        if self.sheet.bare(&known) {
            self.sheet.first_mark(&known, cx);
        }
        self.one.side = side.unwrap_or_default();
        (self.one.mark, self.one.want, self.one.step) = (None, mark, None);
    }

    /// Opens a letter with marks, whether or not the sheet has a cell for them, and holds the last mark.
    pub(super) fn open_these(&mut self, names: &[Arc<str>], side: Side, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let Some(known) = self.known(cx) else { return };
        let Some(letter) = names.first() else { return };
        cx.hold(letter);
        self.sheet.hold(&known, names, cx);
        self.turn_to_one(Some(side), names.get(1..).and_then(<[Arc<str>]>::last).cloned(), cx);
    }

    /// Back to every letter with every mark, at the same cell.
    pub(super) fn overview(&mut self, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.turn(Mode::Sheet);
        self.sheet.come_back();
    }

    /// The combination at a weight of the row.
    pub(super) fn one_cluster(&self, view: &View, cx: &PlaceCx<'_>) -> Option<Cluster> {
        let (known, weight) = (self.keeper.last()?, view.weight()?);
        let shape = self.sheet.shapes.get(&self.sheet.line())?;
        let stand = Stand::of(&shape, known, &view.doc.font, weight, &spots_now(cx, view, known, weight));
        let glyphs = stand.pieces.into_iter().map(|p| (p.name, p.dx, p.dy)).collect();
        Some(Cluster { glyphs, width: stand.width })
    }
}

/// How large a combination that reaches from `low` to `high` stands in `room`, and where its baseline is. It stands with
/// `middle` in the middle, or as far from there as it takes for its marks to show. One that is higher than the room is
/// made smaller, unless the person chose a larger `size` or `moved` the view.
pub(super) fn stands(room: Rect, em: f64, middle: f64, (low, high): (f64, f64), size: f32, moved: bool) -> (f32, f32) {
    let (top, bottom) = (room.top() + AIR, room.bottom() - AIR);
    let tall = ((high - low) / em) as f32;
    let fits = (bottom - top) / tall;
    let size = if !moved && size <= SIZE && fits.is_finite() && fits > 0.0 { size.min(fits) } else { size };
    let scale = size / em as f32;
    let base = (room.center().y + middle as f32 * scale).round();
    let (least, most) = (top + high as f32 * scale, bottom + low as f32 * scale);
    // A hair of room for a size that fills the height.
    let base = if least <= most + 1.0 { base.min(most.floor()).max(least.floor()) } else { base };
    (size, base)
}

/// The room the paper leaves the keys for: whether the canvas has the keyboard and no number is typed.
pub fn rests(ui: &Ui, canvas: &Response, one: &One) -> bool {
    ui.ctx().memory(|m| m.focused()).is_none_or(|id| id == canvas.id) && !one.numbers.is_typed()
}
