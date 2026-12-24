//! One combination, as large as one likes: the letter, and the mark one moves in the colour of what is held. A move goes
//! to the anchor of the letter, to that of the mark, or to this one ready-made letter; the pane says how many letters
//! change and shows them while the mark moves.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Align2, Key, Response, Stroke, Ui, pos2, vec2};
use glyphcraft_model::metric as kinds;
use serde_json::json;

use super::edit::{self, Mover, Reach};
use super::grid::Sign;
use super::grip::{Axis, Hand, Numbers};
use super::known::{self, Known, Put, Rules, Spot, partner};
use super::pane::note;
use super::shaped::{Shape, State};
use super::sheet::shown;
use super::stand::{Piece, Point, Side, Stand, changed};
use super::{Marks, MarksWords, Mode, fill, table};
use crate::places::kit::{self, Chip, say};
use crate::places::shared::line::{Cluster, Stage};
use crate::places::shared::pan::{Scene, key};
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;
use crate::places::space::links::{self, Entered};
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, Press, inset};
use glyphcraft_engine::cmd::text_preview_lines::LineText;

/// How far one press moves a mark, in units: plain, with Shift, with Alt.
pub const STEPS: [f64; 3] = [5.0, 20.0, 1.0];
/// Most letters the pane shows, and their size.
const SHOWN: usize = 63;
const LETTER: f32 = 32.0;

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
struct Opened {
    known: Rc<Known>,
    weight: Weight,
    shape: Rc<Shape>,
    line: LineText,
    /// Before the change under way, and with it.
    still: Stand,
    now: Stand,
    /// The held mark.
    held: Option<usize>,
}

impl Opened {
    fn piece(&self) -> Option<&Piece> {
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
    fn opened(&mut self, cx: &mut PlaceCx<'_>) -> Option<Opened> {
        let known = self.known(cx)?;
        let weight = cx.view.weight().cloned()?;
        self.sheet.single = true;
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
        if let Some(want) = self.one.want.take() {
            self.one.mark = still.marks().rev().find(|i| still.pieces.get(*i).is_some_and(|p| p.name == want));
        }
        let held = self.one.mark.filter(|i| still.marks().any(|m| m == *i)).or_else(|| still.marks().next_back());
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

    /// What a move by `side` changes, as a choice and as the beginning of a sentence.
    fn told(open: &Opened, side: Side, cx: &PlaceCx<'_>, words: &MarksWords) -> (String, String) {
        let Some(piece) = open.piece() else { return Default::default() };
        let mark = Self::in_words_of(open, &piece.name, cx);
        let point = piece.point(side, &|glyph| open.known.spots(&open.weight, glyph));
        let (choice, said, letter) = match (side, &piece.inside, &point) {
            (Side::Only, Some(inside), _) => (&words.only, &words.moves_only, Arc::clone(&inside.glyph)),
            (Side::Mark, ..) => (&words.everywhere, &words.moves_everywhere, Arc::clone(&piece.name)),
            (_, _, Some(point)) => {
                let (choice, said) = match plain(&point.spot) {
                    "top" => (&words.all_above, &words.moves_above),
                    "bottom" => (&words.all_below, &words.moves_below),
                    _ => (&words.all_here, &words.moves_here),
                };
                (choice, said, Arc::clone(&point.glyph))
            }
            _ => return Default::default(),
        };
        let letter = Self::in_words_of(open, &letter, cx);
        let filled = |text: &str| fill(&fill(text, "mark", &mark), "letter", &letter);
        (filled(choice.as_str()), filled(said.as_str()))
    }

    fn count(count: usize, words: &MarksWords) -> String {
        match count {
            0 => words.change_none.as_str().to_string(),
            1 => words.change_one.as_str().to_string(),
            n => fill(words.change_many.as_str(), "count", &n.to_string()),
        }
    }

    /// What a move does, in one sentence.
    fn sentence(&mut self, open: &Opened, cx: &PlaceCx<'_>, words: &MarksWords) -> String {
        let spots = |glyph: &str| open.known.spots(&open.weight, glyph);
        match open.shape.state {
            State::Loose => match open.shape.loose(&open.known).and_then(|(letter, mark)| open.known.lack(&letter, &mark)) {
                Some((glyph, spot)) => {
                    let letter = Self::in_words_of(open, &glyph, cx);
                    return fill(&fill(words.lacks_place.as_str(), "letter", &letter), "place", &words.place(&spot));
                }
                None => return words.mark_loose.as_str().to_string(),
            },
            State::Lacks => return words.not_all.as_str().to_string(),
            State::Unwritten => return words.unwritten_text.as_str().to_string(),
            State::Sits => {}
        }
        let Some(side) = self.side(open, cx) else {
            let fixed = open.piece().and_then(|p| p.point(Side::Letter, &spots)).is_some();
            return if fixed { words.not_here.as_str() } else { words.one_drawing.as_str() }.to_string();
        };
        let (_, moves) = Self::told(open, side, cx, words);
        let count = self.changes(open, side).len();
        fill(&fill(words.says.as_str(), "moves", &moves), "change", &Self::count(count, words))
    }

    fn label(open: &Opened, side: Side, cx: &PlaceCx<'_>, words: &MarksWords) -> String {
        let (choice, _) = Self::told(open, side, cx, words);
        fill(words.move_undo.as_str(), "what", &choice)
    }

    /// The held mark stands `dx` and `dy` units off where it was when this drag or run of presses began.
    fn move_by(&mut self, open: &Opened, dx: f64, dy: f64, how: How, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(piece) = open.held else { return };
        if !self.goes_on(open, piece, cx, how == How::Drag) {
            self.close(cx);
            let Some(side) = self.side(open, cx) else { return };
            let mover = open.piece().and_then(|p| Mover::of(&open.known, &cx.view.doc.font, &open.weight, self.reach, p, side));
            let Some(mover) = mover else { return };
            cx.begin(&Self::label(open, side, cx, words));
            let line = open.line.clone();
            self.one.change = Some(Change { line, piece, weight: cx.focus.weight, reach: self.reach, side, mover, dx: 0.0, dy: 0.0, how });
        }
        let Some(side) = self.one.change.as_ref().map(|c| c.side) else { return };
        let label = Self::label(open, side, cx, words);
        if let Some(change) = &mut self.one.change {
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
            cx.edit(mover.command(dx, dy, &Self::label(open, side, cx, words)));
        }
    }

    /// Where the mark that has no anchor would stand once the letter gets one.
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
            let (glyph, spot) = open.known.lack(&letter, &mark).filter(|(glyph, _)| *glyph == letter)?;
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
            say(ui, room.center(), Align2::CENTER_CENTER, words.no_combination.as_str(), font(size::TEXT), look.quiet);
            return;
        };
        let master = open.weight.nearest().and_then(|id| cx.view.doc.font.master(id).ok());
        let metric = |kind: &str, or: f64| master.map_or(or, |m| cx.view.doc.font.metric_pos(m, kind, or));
        let em = cx.view.em();
        let high = metric(kinds::ASCENDER, em * 0.74);
        let low = metric(kinds::DESCENDER, em * -0.26);
        let x_height = metric(kinds::X_HEIGHT, em * 0.5);
        let width = open.still.width;
        let scale = self.size / em as f32;
        // Above the letter there is room for what stands on it.
        let middle = (high * 1.25 + low) / 2.0;
        let start = room.center().x - width as f32 * scale / 2.0;
        let usual = Stage { origin: pos2(start, (room.center().y + middle as f32 * scale).round()), scale };
        let held = key(&open.line);
        let (all, letter) = ((0.0, width), (0.0, width));
        let scene = Scene { stage: usual, size: self.size, mark: 0.0, text: held, held, all, letter, high, low };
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
            let twice = did.twice.or_else(|| canvas.double_clicked().then(|| (0..open.now.pieces.len()).find(|i| !boxes.iter().any(|b| b.0 == *i))).flatten());
            if let Some(piece) = twice.and_then(|i| open.now.pieces.get(i)) {
                self.finish(cx);
                cx.go(crate::places::draw::DEF.id, json!({ "glyph": &*piece.name }));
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
            // A mark without an anchor stands nowhere yet.
            if loose && open.known.stands_on(&piece.name) {
                continue;
            }
            let colour = if held { look.hold } else { look.ink };
            cx.ink.letter(&clip, &cx.view.get(&piece.name), stage.point(piece.dx, piece.dy), scale, colour);
        }
        if let Some(put) = self.offered(&open, cx).filter(|_| open.shape.state == State::Loose) {
            cx.ink.letter(&clip, &cx.view.get(&put.name), stage.point(put.dx, put.dy), scale, look.pale);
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
            ui.set_clip_rect(whole);
            if let Some((axis, text)) = entered {
                self.enter(&open, axis, &text, cx, words);
            }
        }
        let said = self.sentence(&open, cx, words);
        say(ui, pos2(room.center().x, room.bottom() - gap::XL), Align2::CENTER_CENTER, &said, font(size::TEXT), look.text);
    }

    /// The combination by name, what a move changes, and those letters as they are now.
    pub(super) fn one_pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let look = Look::of(ui);
        let Some(open) = self.opened(cx) else { return };
        let signs: Vec<Sign> = self.sheet.held.clone();
        let known = Rc::clone(&open.known);
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::M);
            let rect = ui.allocate_space(vec2(ui.available_width(), 22.0)).1;
            kit::text::lay_line(ui, rect.left_center(), &shown(&signs, &known, &cx.view.doc), bold(size::TITLE), look.text, rect.width());
            let codes: Vec<String> = signs.iter().filter_map(|s| s.code).map(|c| format!("U+{c:04X}")).collect();
            note(ui, &codes.join(" + "));
        });
        match open.shape.state {
            State::Sits => {}
            State::Loose => self.no_place(ui, cx, &known, open.shape.loose(&known), words),
            State::Lacks => self.not_there(ui, cx, &known, &signs, words),
            State::Unwritten => {}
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
                note(ui, words.one_drawing.as_str());
                if let Some(glyph) = glyph.filter(|_| kit::button(ui, words.draw.as_str(), true, true).clicked()) {
                    cx.go(crate::places::draw::DEF.id, json!({ "glyph": &*glyph }));
                }
            });
            return;
        };
        let now = self.side(open, cx);
        let sides = self.sides(open, cx);
        let (mut choose, mut again, mut remove) = (None, false, false);
        cx.section(ui, "marks moves", words.moves.as_str(), None, false, |ui, cx| {
            for side in &sides {
                let count = self.changes(open, *side).len();
                let end = if count == 0 { String::new() } else { fill(words.letters.as_str(), "count", &count.to_string()) };
                let (choice, _) = Self::told(open, *side, cx, words);
                if kit::row(ui, None, &choice, &end, now == Some(*side)).clicked() {
                    choose = Some(*side);
                }
            }
            ui.add_space(gap::S);
            if piece.inside.is_some() && piece.hold.is_some() && !piece.follows() {
                note(ui, words.by_hand.as_str());
                again = kit::button(ui, words.follow_again.as_str(), true, true).clicked();
            }
            // The word in fonts, for those who look for it.
            let spots = spots_now(cx, &cx.view, &open.known, &open.weight);
            let point = now.and_then(|side| piece.point(side, &spots));
            let there = point.as_ref().and_then(|p| Some((p, spots(&p.glyph).into_iter().find(|s| s.name == p.spot)?)));
            if let Some((point, spot)) = there {
                let text = fill(&fill(words.anchor_at.as_str(), "anchor", &point.spot), "letter", &point.glyph);
                note(ui, &fill(&fill(&text, "across", &kit::number(spot.x)), "height", &kit::number(spot.y)));
                if now == Some(Side::Letter) {
                    remove = kit::button(ui, words.remove.as_str(), true, true).clicked();
                }
            }
        });
        if let Some(side) = choose {
            self.finish(cx);
            self.one.side = side;
            self.one.numbers.close();
        }
        if let Some(inside) = piece.inside.as_ref().filter(|_| again) {
            self.finish(cx);
            if let Some(command) = edit::follow(&cx.view.doc.font, &inside.glyph, inside.index, words.follow_again.as_str()) {
                cx.edit(command);
            }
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
        if list.is_empty() {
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
    pub(super) fn to_one(&mut self, side: Option<Side>, mark: Option<Arc<str>>, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        if self.sheet.held.len() < 2 {
            self.sheet.first_mark(cx, &self.keeper);
        }
        self.mode = Mode::One;
        self.one.side = side.unwrap_or(self.one.side);
        (self.one.mark, self.one.want) = (None, mark);
        self.one.numbers.close();
    }

    /// Opens `letter` with `mark`, whether or not the sheet has a cell for them.
    pub(super) fn open_pair(&mut self, letter: &Arc<str>, mark: &Arc<str>, side: Side, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let Some(known) = self.known(cx) else { return };
        cx.hold(letter);
        self.sheet.hold(&known, letter, mark, cx);
        self.to_one(Some(side), Some(Arc::clone(mark)), cx);
    }

    /// Back to every letter with every mark, at the same cell.
    pub(super) fn overview(&mut self, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.mode = Mode::Sheet;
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

/// The room the paper leaves the keys for: whether the canvas has the keyboard and no number is typed.
pub fn rests(ui: &Ui, canvas: &Response, one: &One) -> bool {
    ui.ctx().memory(|m| m.focused()).is_none_or(|id| id == canvas.id) && !one.numbers.is_typed()
}

