//! One glyph alone: Edit shows the held letter of a line and nothing else of the lines, which stay the only record of what one
//! works on. All of them stay laid out; what is painted, what a click is on and what the view goes by is the held letter's.

use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{Point, Rect as Area};
use egui::{Key, Modifiers, Pos2, Rect, pos2, vec2};
use glyphcraft_textlayout::Item;
use glyphcraft_tools::{Key as ToolKey, KeyEvent};

use super::eye::{Eye, ZOOM};
use super::hit::Hit;
use super::lay::{Laid, Letter, Line};
use super::texts::{Spot, TextId};
use super::{Canvas, NUMBERS, drop_inside, item, letter_area, whole_glyph};
use crate::app::Msg;
use crate::canvas::tools::ToolInput;
use crate::places::shared::cell;
use crate::places::tokens::gap;
use crate::places::{PlaceCx, Press};

/// The view of one letter ([`Canvas::is_alone`]).
#[derive(Clone, Debug, Default)]
pub struct Alone {
    /// The view of the lines, for the way back, and the letter held in them as it stood then.
    lines: Eye,
    from: Option<Stood>,
    /// The letter as it stood in the last pass; `None` until the view was fitted to it.
    stood: Option<Stood>,
}

/// Where a letter stands on the canvas.
#[derive(Clone, Debug)]
pub(super) struct Stood {
    pub spot: Spot,
    pub name: Arc<str>,
    pub origin: Point,
    /// The scale of its line.
    pub scale: f64,
    /// The part of the paper that was free.
    desk: Rect,
}

/// The letters of a line one goes through, from left to right: every glyph but spaces.
pub(super) fn glyphs(line: &Line) -> impl DoubleEndedIterator<Item = usize> + '_ {
    let some = |letter: &Letter| letter.missing.is_none() && !letter.is_around() && !letter.name.is_empty();
    line.letters.iter().enumerate().filter(move |(_, l)| some(l) && !cell::is_blank(&line.view, &l.name)).map(|(i, _)| i)
}

/// Where the origin of a letter stands on the canvas.
fn origin(line: &Line, letter: &Letter) -> Point {
    Point::new(line.left + letter.x * line.scale, line.base - letter.y * line.scale)
}

/// Whether a key goes to the letter at the right (`true`) or the left of the held one: an arrow with Alt.
pub(super) fn along(key: &KeyEvent) -> Option<bool> {
    let alt = key.pressed && key.mods.alt && !(key.mods.shift || key.mods.cmd || key.mods.ctrl);
    arrow(key).filter(|_| alt)
}

fn arrow(key: &KeyEvent) -> Option<bool> {
    match key.key {
        ToolKey::Left => Some(false),
        ToolKey::Right => Some(true),
        _ => None,
    }
}

impl Canvas {
    /// Whether the held letter shows alone.
    pub fn is_alone(&self) -> bool {
        self.alone.is_some()
    }

    /// Whether the view is that of the letter alone, and no longer the one of the lines.
    pub(super) fn is_apart(&self) -> bool {
        self.alone.as_ref().is_some_and(|alone| alone.stood.is_some())
    }

    /// The view of the lines, also while a letter shows alone.
    pub(super) fn lines_eye(&self) -> Eye {
        self.alone.as_ref().filter(|alone| alone.stood.is_some()).map_or(self.eye, |alone| alone.lines)
    }

    /// Gives the lines another view for the way back. `false` while they show.
    pub(super) fn keep_lines_eye(&mut self, eye: Eye) -> bool {
        let Some(alone) = self.alone.as_mut().filter(|alone| alone.stood.is_some()) else { return false };
        alone.lines = eye;
        true
    }

    /// Whether a letter shows, by its line and its place there: all do, or the held one alone.
    pub fn shows_letter(&self, line: usize, letter: usize) -> bool {
        !self.is_alone() || self.held.and_then(|spot| self.laid.find(spot)) == Some((line, letter))
    }

    /// Whether a line has a letter that shows.
    pub fn shows_line(&self, line: usize) -> bool {
        !self.is_alone() || self.held.and_then(|spot| self.laid.find(spot)).is_some_and(|(l, _)| l == line)
    }

    /// What a point of the screen is on, of what shows.
    pub fn hit(&self, at: Pos2) -> Option<Hit> {
        let hit = Hit::of(&self.laid, &self.eye, at)?;
        let shows = |hit: &Hit| hit.letter.is_some_and(|letter| self.shows_letter(hit.line, letter));
        (!self.is_alone() || shows(&hit)).then_some(hit)
    }

    /// The field of the held letter on the screen, with the numbers under it.
    pub(super) fn field(&self) -> Option<Rect> {
        let (line, letter) = self.held()?;
        let room = self.on_screen(letter_area(line, letter).union(whole_glyph(line, letter)));
        Some(Rect::from_min_max(room.min, pos2(room.right(), room.bottom() + NUMBERS)).expand2(vec2(gap::M, 0.0)))
    }

    /// The first glyph of the line in use, in the order one reads it.
    fn first_in_line(&self) -> Option<Spot> {
        let (id, row) = self.line_in_use()?;
        let row = self.stack.get(id)?.row_with(row)?;
        let line = self.laid.lines.iter().find(|line| (line.text, line.row) == (id, row))?;
        let first = if line.to_left { glyphs(line).next_back() } else { glyphs(line).next() };
        line.spot(first?)
    }

    /// Whether there is a letter for [`Canvas::go_alone`].
    pub(super) fn can_go_alone(&self) -> bool {
        self.is_alone() || self.held().is_some() || self.first_in_line().is_some()
    }

    /// Shows the held letter alone, else the first one of the line in use. `false` when that line has none.
    pub fn go_alone(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        if self.is_alone() {
            return true;
        }
        if self.held().is_none() {
            let Some(spot) = self.first_in_line() else { return false };
            self.hold(spot, cx);
        }
        (self.away, self.still) = (None, None);
        self.alone = Some(Alone::default());
        true
    }

    /// Shows a letter alone as it did before another font showed. `ids`: the numbers its texts had then, in their order.
    pub(super) fn alone_again(&mut self, mut alone: Alone, eye: Eye, ids: &[TextId]) {
        let texts = self.stack.mine();
        let now = |spot: Spot| {
            let nth = ids.iter().position(|id| *id == spot.text)?;
            Some(Spot { text: texts.get(nth)?.id, ..spot })
        };
        // The spot of a text that is gone is met by no letter, so that the held one comes to the middle.
        for stood in alone.from.iter_mut().chain(&mut alone.stood) {
            stood.spot = now(stood.spot).unwrap_or(stood.spot);
        }
        self.frame(eye);
        self.alone = Some(alone);
    }

    /// Goes back to the lines, at the zoom and place they had. Where they were laid out anew meanwhile, as when Undo takes another line
    /// spacing back, the letter one came from stands where it did on the screen. A letter one went to meanwhile comes into view.
    pub fn among_lines(&mut self) {
        let Some(alone) = self.alone.take() else { return };
        if alone.stood.is_none() {
            return;
        }
        self.away = None;
        let mut eye = alone.lines;
        if let Some(from) = &alone.from
            && let Some((l, i)) = self.laid.find(from.spot)
            && let Some(now) = self.laid.lines.get(l).and_then(|line| Some(origin(line, line.letters.get(i)?)))
        {
            let at = eye.at + (now - from.origin);
            if at.x.is_finite() && at.y.is_finite() {
                eye.at = at;
            }
        }
        self.frame(eye);
        if self.held != alone.from.map(|from| from.spot) {
            self.reveal_held();
        }
    }

    /// The held letter, where it stands.
    pub(super) fn stood(&self) -> Option<Stood> {
        self.stood_at(self.held?)
    }

    pub(super) fn stood_at(&self, spot: Spot) -> Option<Stood> {
        let (line, letter) = self.letter_at(spot)?;
        Some(Stood { spot, name: Arc::clone(&letter.name), origin: origin(line, letter), scale: line.scale, desk: self.desk() })
    }

    /// Keeps the view with the letter that shows alone, once in a pass: the same letter stays where it is on the screen, whatever
    /// moves it in its line, and another one comes to the middle at the same zoom. So does the same one when a smaller paper would
    /// leave it out of sight.
    pub(super) fn settle_alone(&mut self, cx: &PlaceCx<'_>) {
        if !self.is_alone() || self.fresh.is_some() || !self.desk().is_positive() {
            return;
        }
        let Some((now, (line, letter))) = self.stood().zip(self.held()) else {
            // Lines that are still being shaped have other letters for a pass.
            if self.whole && !cx.changing() {
                self.among_lines();
            }
            return;
        };
        let area = whole_glyph(line, letter);
        let Some(mut alone) = self.alone.take() else { return };
        let eye = match &alone.stood {
            None => {
                (alone.lines, alone.from) = (self.eye, Some(now.clone()));
                self.filled(area, f64::INFINITY)
            }
            Some(before) => {
                let zoom = (self.eye.zoom * before.scale / now.scale).clamp(*ZOOM.start(), *ZOOM.end());
                let same = (before.spot, &before.name) == (now.spot, &now.name);
                let stays = self.anchored(before.origin, now.origin, zoom);
                // A paper that became smaller, as beside a second place, must not leave the letter out of sight.
                let lost = before.desk != now.desk && !now.desk.contains(stays.to_screen(area.center()));
                Some(if same && !lost { stays } else { self.centered(area, zoom) })
            }
        };
        if let Some(eye) = eye.filter(|eye| eye.zoom.is_finite() && eye.at.x.is_finite() && eye.at.y.is_finite()) {
            self.frame(eye);
            alone.stood = Some(now);
        }
        self.alone = Some(alone);
    }

    /// The view in which `to` stands on the screen where `from` does now.
    fn anchored(&self, from: Point, to: Point, zoom: f64) -> Eye {
        let by = (from - self.eye.at) * self.eye.zoom / zoom;
        Eye { at: to - by, zoom, ..self.eye }
    }

    pub(super) fn centered(&self, area: Area, zoom: f64) -> Eye {
        let by = self.desk().center() - self.eye.paper.min;
        let middle = area.center();
        Eye { at: Point::new(middle.x - f64::from(by.x) / zoom, middle.y - f64::from(by.y) / zoom), zoom, ..self.eye }
    }

    /// The letter beside the held one in its line, spaces left out; `None` at the end of the line.
    pub(super) fn beside_held(&self, right: bool) -> Option<Spot> {
        let (l, i) = self.laid.find(self.held?)?;
        let line = self.laid.lines.get(l)?;
        let next = if right { glyphs(line).find(|n| *n > i) } else { glyphs(line).rev().find(|n| *n < i) };
        line.spot(next?)
    }

    /// Goes to the letter at the right or the left in the line. `false` at the end of the line. What is open inside the held one
    /// closes, and the view is that from before ([`Canvas::hold`]).
    pub fn step_in_line(&mut self, right: bool, cx: &mut PlaceCx<'_>) -> bool {
        let Some(spot) = self.beside_held(right) else { return false };
        self.hold(spot, cx);
        if !self.is_alone() {
            self.reveal_held();
        }
        true
    }

    /// Where a press that no tool heard goes along the line. Without Alt an arrow does it while nothing else has a use for it: with one
    /// letter alone (`free`: nothing in it is selected).
    pub(super) fn step_key(&self, press: Press, free: bool) -> Option<bool> {
        let right = match press.key {
            Key::ArrowLeft => false,
            Key::ArrowRight => true,
            _ => return None,
        };
        let goes = press.mods == Modifiers::ALT || (press.mods == Modifiers::NONE && free && self.is_alone());
        (goes && !press.control).then_some(right)
    }

    /// Takes the arrows that go along the line from what today's canvas heard in this pass. Whether it went anywhere. The keys are
    /// those of the side one works in: another Edit beside it leaves them alone.
    pub(super) fn walk(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        if !cx.active {
            return false;
        }
        let app = cx.old_window();
        let free = self.is_alone() && app.tools.selection.is_empty() && !app.tools.image;
        let mut steps = Vec::new();
        app.sent.retain(|msg| {
            let Msg::Tool(ToolInput::Key(key)) = msg else { return true };
            let plain = || arrow(key).filter(|_| free && key.pressed && !(key.mods.shift || key.mods.alt || key.mods.cmd || key.mods.ctrl));
            let Some(right) = along(key).or_else(plain) else { return true };
            steps.push(right);
            false
        });
        steps.into_iter().fold(false, |went, right| self.step_in_line(right, cx) | went)
    }

    /// A press on the letter `name` in Glyphs while one shows alone: the line goes to it where it has it, the next one after the
    /// held letter before the first, and else gets it behind the held one. Nothing is replaced.
    pub(super) fn pick_alone(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> bool {
        let laid = Rc::clone(&self.laid);
        let found = self.held.and_then(|spot| laid.find(spot)).and_then(|(l, i)| {
            let line = laid.lines.get(l)?;
            // A space is found too, though the arrows pass over it.
            let is = |letter: &Letter| letter.name == *name && letter.missing.is_none() && !letter.is_around();
            let mut same: Vec<usize> = line.letters.iter().enumerate().filter(|(_, letter)| is(letter)).map(|(n, _)| n).collect();
            if line.to_left {
                same.reverse();
            }
            let after = |n: &&usize| if line.to_left { **n < i } else { **n > i };
            line.spot(*same.iter().find(after).or_else(|| same.first())?)
        });
        match found {
            Some(spot) => {
                self.hold(spot, cx);
                true
            }
            None => self.put_behind(name, cx),
        }
    }

    /// The base glyph `name` of a component of the held letter comes behind that in its line and is held, so that one sees both
    /// change. Where it stands there already it is only held. `false` when no letter is held or the line is full.
    pub fn bring_behind(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> bool {
        let next = self.held().map(|(line, _)| !line.to_left).and_then(|right| self.beside_held(right));
        let there = |laid: &Laid, spot: Spot| laid.find(spot).and_then(|(l, i)| laid.lines.get(l)?.letters.get(i)).is_some_and(|l| l.name == *name);
        if let Some(spot) = next.filter(|spot| there(&self.laid, *spot)) {
            self.hold(spot, cx);
            self.reveal_held();
            return true;
        }
        self.put_behind(name, cx)
    }

    /// Puts the letter `name` behind the held one, as a step of its own, and holds it.
    fn put_behind(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> bool {
        let Some((text, items)) = self.held().map(|(line, letter)| (line.text, letter.items.clone())) else { return false };
        if items.is_empty() {
            return false;
        }
        let (at, new, mut done) = (items.end, item(&cx.view.doc, name), false);
        self.stack.rest();
        let written = self.write(text, cx, |text| done = text.replace(at..at, vec![new]));
        if !(written && done) {
            self.stack.rest();
            return false;
        }
        let spot = Spot { text, item: at, nth: 0 };
        self.hold(spot, cx);
        self.behind = Some((spot, Arc::clone(name)));
        self.find_behind(cx);
        self.reveal_held();
        true
    }

    /// Once the line is shaped, holds the letter that was put behind another one also where it is a mark on that. Where the font
    /// makes something else of it there, a ligature or a joined form, it gets a space on both sides, in the same step.
    pub(super) fn find_behind(&mut self, cx: &mut PlaceCx<'_>) {
        if !self.whole {
            return;
        }
        let Some((spot, name)) = self.behind.take() else { return };
        if self.held == Some(spot) {
            let laid = Rc::clone(&self.laid);
            let line = laid.lines.iter().find(|line| line.text == spot.text && line.items.contains(&spot.item));
            let there = line.and_then(|line| line.letters.iter().position(|l| l.name == name && l.items.contains(&spot.item)));
            match line.zip(there).and_then(|(line, at)| line.spot(at)) {
                Some(mark) if mark != spot => self.by_itself(|canvas| canvas.hold(mark, cx)),
                Some(_) => {}
                None => self.set_apart(spot, cx),
            }
        }
        self.stack.rest();
    }

    /// Puts a space before and behind a letter, so that it shows as itself. Without a space in the font it stays as it is.
    fn set_apart(&mut self, spot: Spot, cx: &mut PlaceCx<'_>) {
        let Some(space) = cx.view.doc.letter(' ').cloned().map(|name| Item::Glyph { name, typed: Some(' ') }) else { return };
        let (at, mut done) = (spot.item, false);
        let written = self.write(spot.text, cx, |text| {
            let item = text.items.items().get(at).cloned();
            done = item.is_some_and(|item| text.replace(at..at + 1, vec![space.clone(), item, space]));
        });
        if written && done {
            self.by_itself(|canvas| canvas.hold(Spot { item: at + 1, nth: 0, ..spot }, cx));
        }
    }

    /// A click beside the field of the letter that shows alone lets go of what is selected in it; the second of two goes back
    /// to the lines.
    pub(super) fn click_beside_field(&mut self, twice: bool, cx: &mut PlaceCx<'_>) {
        if twice {
            self.among_lines();
        } else {
            drop_inside(cx);
        }
    }
}
