//! Space: the sides of every letter, in the weight of its line.
//!
//! | Module | Holds |
//! |---|---|
//! | [`sides`] | what a side can do, and the commands that move it |
//! | [`links`], [`alike`] | which side follows which, and letters with a side alike |
//! | [`compare`] | the two letters one compares with |
//! | [`between`] | the letters it puts between those of the texts |
//! | [`agree`] | the sides that no longer have the room of what they follow |
//! | [`level`] | the line that measures the room of letters at a height |
//! | [`paint`] | the sides and numbers on the canvas |
//! | [`pane`] | the options bar |

mod agree;
pub mod alike;
mod between;
pub mod compare;
mod level;
pub mod links;
mod paint;
mod pane;
pub mod sides;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::Rect as Area;
use craft::keymap::{Chord, Key as CKey, Mods};
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{CursorIcon, Key, Pos2, Ui};
use glyphcraft_engine::shortcuts::Custom;
use glyphcraft_model::Font;
use glyphcraft_tools::{Key as ToolKey, Modifiers as ToolMods};
use serde_json::{Value, json};

use self::agree::Off;
pub use self::agree::asked;
use self::between::Between;
use self::compare::Compare;
pub use self::level::Height;
use self::level::Level;
use self::links::{Entered, Link, Links};
use self::paint::Low;
use self::sides::{Base, Kind, Taken};
use super::lay::{Letter, Line};
use super::texts::Offer;
use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords, item};
use crate::canvas::text::input;
use crate::places::kit::{self, Icon, number};
use crate::places::properties::Thing;
use crate::places::shared::doc::Doc;
use crate::places::shared::line::Side;
use crate::places::shared::store::{Drawn, View, WeightKey};
use crate::places::shared::weights::Weight;
use crate::places::{PlaceCx, Press};

/// Both sides of the letter `name` in whole units, for the list of letters: at a weight between masters they are rarely
/// whole, and a cell has no room for decimals.
pub fn both_sides(view: &View, name: &str) -> String {
    let letter = view.own(name);
    format!("{}  {}", number(letter.left().round()), number(letter.right().round()))
}

pub const DEF: ToolDef = ToolDef {
    id: "space",
    buttons: &[Button::new("space", Icon::Sides, Key::S, |ui| Env::of(ui).words::<EditWords>().space.as_str().to_string())],
    make: || Box::new(Space::default()),
};

craft::ui::words! {
    /// The words of the Space tool.
    pub struct SpaceToolWords {
        left_of: "glyphcraftEditSpace.leftOf" = "Left of {letter}";
        right_of: "glyphcraftEditSpace.rightOf" = "Right of {letter}";
        width_of: "glyphcraftEditSpace.widthOf" = "Width of {letter}";
        joined: "glyphcraftEditSpace.joined" = "joined";
        /// Said of a letter made of parts.
        aligned: "glyphcraftEditSpace.aligned" = "Space comes from {base}";
        /// Said when a change at a weight between drawings begins.
        changed_in: "glyphcraftEditSpace.changedIn" = "Changed in {weights}";
        lacks: "glyphcraftEditSpace.lacks" = "{letter}: no layer in this master";
        space_of: "glyphcraftEditSpace.spaceOf" = "Space of {letter}";
        unknown: "glyphcraftEditSpace.unknown" = "No such glyph";
        /// The switch of the small numbers under all letters.
        numbers: "glyphcraftEditSpace.numbers" = "Show Numbers";
        /// The letters that stand before and after every one.
        glyph_before: "glyphcraftEditSpace.glyphBefore" = "Glyph before";
        glyph_after: "glyphcraftEditSpace.glyphAfter" = "Glyph after";
        left_bearing: "glyphcraftEditSpace.leftSidebearing" = "Left sidebearing";
        advance: "glyphcraftEditSpace.advanceWidth" = "Advance width";
        right_bearing: "glyphcraftEditSpace.rightSidebearing" = "Right sidebearing";
        /// The switch of the line that measures at a height, the field for that height, and the two numbers of the held
        /// letter on it.
        at_height: "glyphcraftEditSpace.atHeight" = "Measure at Height";
        height: "glyphcraftEditSpace.height" = "Height";
        left_at: "glyphcraftEditSpace.leftAt" = "At {height}, left of {letter}";
        right_at: "glyphcraftEditSpace.rightAt" = "At {height}, right of {letter}";
        unknown_number: "glyphcraftEditSpace.unknownNumber" = "Not a number";
        /// The sign at a side that no longer has the room of the one it follows.
        set_to: "glyphcraftEditSpace.setTo" = "Set to {value}";
        /// Beside the held letter while a drag changes all its drawings; and what the keys for it do.
        every_weight: "glyphcraftEditSpace.everyWeight" = "every master";
        loops: "glyphcraftEditSpace.loops" = "Already follows this glyph";
        /// Said of a sum with letters in it that no side can follow.
        kept: "glyphcraftEditSpace.kept" = "Not linked, set to {value}";
        cannot: "glyphcraftEditSpace.cannot" = "Side locked";
    }
}

/// How far one press moves a side, in units: plain, and with Shift.
const STEPS: [f64; 2] = [1.0, 10.0];
/// How much of the width of a letter, at its left and at its right, a press takes for that side.
const GRIP: f64 = 0.35;
/// The keys of the engine's spacing commands that have a use elsewhere: the canvas keeps them. Off the Mac Ctrl is Cmd, and
/// Home and End stand for the right side and for the drawing.
const SIDE_KEYS: &[Chord] = &[
    Chord::new(Mods::CMD, CKey::Left),
    Chord::new(Mods::CMD, CKey::Right),
    Chord::new(CMD_SHIFT, CKey::Left),
    Chord::new(CMD_SHIFT, CKey::Right),
    Chord::new(Mods::CMD, CKey::Home),
    Chord::new(Mods::CMD, CKey::End),
    Chord::new(CMD_SHIFT, CKey::Home),
    Chord::new(CMD_SHIFT, CKey::End),
    Chord::new(Mods::ALT, CKey::Home),
    Chord::new(Mods::ALT, CKey::End),
    Chord::new(ALT_SHIFT, CKey::Home),
    Chord::new(ALT_SHIFT, CKey::End),
];
const CMD_SHIFT: Mods = Mods { shift: true, ..Mods::CMD };
const ALT_SHIFT: Mods = Mods { shift: true, ..Mods::ALT };
/// How long after the last press a run of presses is one undo step.
const RUN: f64 = 0.7;
/// How near the line of a side of the held letter the pointer takes it, whichever letter it is on, in points.
const ON_LINE: f64 = 3.0;

/// `text` with `{name}` filled in, to be drawn.
fn fill(text: &str, name: &str, value: &str) -> String {
    craft::i18n::fmt(text, &[(name, value)])
}

/// The undo step of a change to the room of `letter`, in English.
fn step_name(letter: &str) -> String {
    craft::i18n::fmt_plain(SpaceToolWords::english().space_of.as_str(), &[("letter", letter)])
}

/// Which way a side gets more room, with 1.0 for the right: what the pointer has goes along with it. A line that is read
/// from right to left keeps its right end where it is.
fn wider(to_left: bool) -> f64 {
    if to_left { -1.0 } else { 1.0 }
}

pub fn side_of(letter: &Drawn, side: Side) -> f64 {
    if side == Side::Left { letter.left() } else { letter.right() }
}

/// What the engine's spacing command `id` moves, and by how many units one press of its key does; `None` for any other
/// command.
fn moved_by(id: &str) -> Option<(What, f64)> {
    let (plain, units) = id.strip_suffix("By10").map_or((id, 1.0), |plain| (plain, 10.0));
    let (what, way) = match plain {
        "spacing.increaseLeftSidebearing" => (What::Side(Side::Left), 1.0),
        "spacing.decreaseLeftSidebearing" => (What::Side(Side::Left), -1.0),
        "spacing.increaseRightSidebearing" => (What::Side(Side::Right), 1.0),
        "spacing.decreaseRightSidebearing" => (What::Side(Side::Right), -1.0),
        "spacing.shiftOutlineLeft" => (What::Drawing, -1.0),
        "spacing.shiftOutlineRight" => (What::Drawing, 1.0),
        _ => return None,
    };
    Some((what, way * units))
}

/// Whether the key of the engine command `id` works in this tool.
pub fn has_key(custom: &Custom, id: &str) -> bool {
    moved_by(id).is_some() && input::on_line_key(custom, id)
}

/// What a press moves that is the key of one of the engine's spacing commands.
fn spaced(press: Press, cx: &mut PlaceCx<'_>) -> Option<(What, f64)> {
    line_command(press, cx).and_then(moved_by)
}

/// The engine's spacing or kerning command that a press is the key of, by the user's own keys and the built-in ones.
pub fn line_command(press: Press, cx: &mut PlaceCx<'_>) -> Option<&'static str> {
    let key = match press.key {
        Key::ArrowLeft => ToolKey::Left,
        Key::ArrowRight => ToolKey::Right,
        Key::Home => ToolKey::Home,
        Key::End => ToolKey::End,
        _ => return None,
    };
    let mods = ToolMods { shift: press.mods.shift, alt: press.mods.alt, cmd: press.mods.command, ctrl: press.mods.ctrl };
    if !(mods.cmd || mods.ctrl || mods.alt) {
        return None;
    }
    input::text_mode_command(cx.old_window().catalog.custom(), key, mods)
}

/// The glyph for a character or a name that was typed.
pub fn letter_of(doc: &Doc, typed: &str) -> Option<Arc<str>> {
    let one = typed.chars().next().filter(|_| typed.chars().count() == 1).and_then(|c| doc.letter(c)).cloned();
    one.or_else(|| doc.font.glyph(typed).map(|g| g.name.as_str().into()))
}

/// How a link reads in a field for `side`: `= n + 10`, or `== n + 10` for one of the held weight alone.
pub fn reads_link(doc: &Doc, link: &Link, side: Side) -> String {
    let sign = if link.local { "==" } else { "=" };
    if link.scaled {
        return format!("{sign}{}", link.key.trim().trim_start_matches('='));
    }
    let mut out = format!("{sign} {}", doc.show(&link.to.0));
    if link.to.1 != side {
        out.push_str(if link.to.1 == Side::Left { " left" } else { " right" });
    }
    if link.extra != 0.0 {
        out.push_str(if link.extra > 0.0 { " + " } else { " \u{2212} " });
        out.push_str(&number(link.extra.abs()));
    }
    out
}

/// The letters of the text on a line that the font has, in the order one reads.
fn reading(line: &Line) -> Vec<usize> {
    let mut letters: Vec<usize> =
        line.letters.iter().enumerate().filter(|(_, letter)| letter.missing.is_none() && !letter.is_around()).map(|(i, _)| i).collect();
    if line.to_left {
        letters.reverse();
    }
    letters
}

/// The held letter as the tool reads it, at the weight of its line.
struct Held {
    name: Arc<str>,
    view: View,
    drawn: Rc<Drawn>,
    stands: bool,
    missing: bool,
    to_left: bool,
}

fn held(canvas: &Canvas) -> Option<Held> {
    let (line, letter) = canvas.held()?;
    Some(Held {
        name: Arc::clone(&letter.name),
        view: line.view.clone(),
        drawn: Rc::clone(&letter.drawn),
        stands: letter.stands(),
        missing: letter.missing.is_some(),
        to_left: letter.to_left,
    })
}

/// What a press takes.
#[derive(Clone, Copy)]
struct Grip {
    /// The line, the letter in it, and the side.
    at: (usize, usize, Side),
    /// The pointer is on the outer part of the letter, where a drag moves the side.
    outer: bool,
}

/// What a press at `pointer` takes: the letter there and the side of the half it is on, beside all letters a side within
/// reach. On the line between two letters the held one goes first: its number and its colour stand there.
fn grip(pointer: &Pointer, canvas: &Canvas) -> Option<Grip> {
    if let Some(at) = own_side(pointer, canvas) {
        return Some(Grip { at, outer: true });
    }
    let hit = pointer.hit.as_ref()?;
    let letters = &canvas.laid.lines.get(hit.line)?.letters;
    let under = hit.letter.and_then(|i| Some((i, letters.get(i)?))).filter(|(_, letter)| !letter.is_around());
    let Some((i, letter)) = under else {
        return hit.side.map(|(i, side)| Grip { at: (hit.line, i, side), outer: true });
    };
    let part = (hit.x - letter.x) / letter.drawn.width;
    Some(Grip { at: (hit.line, i, hit.half), outer: !(GRIP..=1.0 - GRIP).contains(&part) })
}

/// The side of the held letter whose line the pointer is on, if it can be moved.
fn own_side(pointer: &Pointer, canvas: &Canvas) -> Option<(usize, usize, Side)> {
    let hit = pointer.hit.as_ref()?;
    let (at, i) = canvas.laid.find(canvas.held_spot()?)?;
    let line = canvas.laid.lines.get(at).filter(|_| hit.line == at)?;
    let letter = line.letters.get(i).filter(|l| l.stands())?;
    let far = [(Side::Left, letter.x), (Side::Right, letter.x + letter.drawn.width)].map(|(side, x)| ((hit.x - x).abs(), side));
    let (off, side) = far.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    let own = (at, i, side);
    (off * line.scale * canvas.eye.zoom <= ON_LINE && moves(canvas, own, true)).then_some(own)
}

/// Whether `grip` is the middle of the held letter, where a drag moves the drawing inside the width. A letter that joins its
/// neighbours counts with `joined`.
fn on_drawing(grip: Grip, canvas: &Canvas, joined: bool) -> bool {
    let (line, i, _) = grip.at;
    let held = canvas.held_spot().and_then(|spot| canvas.laid.find(spot)) == Some((line, i));
    held && !grip.outer && [Side::Left, Side::Right].into_iter().all(|side| moves(canvas, (line, i, side), joined))
}

/// Whether the side can be moved there. One that joins the next letter counts with `joined`.
fn moves(canvas: &Canvas, (line, letter, side): (usize, usize, Side), joined: bool) -> bool {
    let Some(line) = canvas.laid.lines.get(line) else { return false };
    let Some((letter, weight)) = line.letters.get(letter).zip(line.view.weight()) else { return false };
    let font = &line.view.doc.font;
    // A font of one width moves its sides as others do.
    letter.missing.is_none()
        && sides::kind(font, line.view.doc.data.as_deref(), weight, &letter.name, letter.stands(), false).moves(side)
        && (joined || !sides::joined(font, weight, &letter.name, letter.to_left, side))
}

/// What moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Side(Side),
    /// The drawing, inside its width.
    Drawing,
}

impl What {
    fn moves(self, kind: &Kind) -> bool {
        match self {
            What::Side(side) => kind.moves(side),
            What::Drawing => matches!(kind, Kind::Free | Kind::Mono),
        }
    }

    /// Whether the number of it can be typed.
    fn takes(self, kind: &Kind) -> bool {
        match self {
            What::Side(side) => kind.takes(side),
            What::Drawing => self.moves(kind),
        }
    }
}

/// A change under way: shown on the canvas, not yet an undo step.
struct Change {
    name: Arc<str>,
    weight: WeightKey,
    what: What,
    /// It goes to every drawing of the letter.
    every: bool,
    delta: f64,
    /// Arrow presses, the last one at this many seconds; `None` for a drag.
    pressed: Option<f64>,
    base: Base,
    kind: Kind,
}

/// The pointer has a side or the drawing.
#[derive(Clone, Copy)]
struct Drag {
    what: What,
    /// Alt was down at the press.
    every: bool,
    /// Points on the screen per font unit.
    scale: f64,
    /// The letter is read from right to left.
    to_left: bool,
}

/// A number one types into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Typing {
    Side(Side),
    Width,
    /// The room at the height of the line that measures.
    Level(Side),
}

/// The Space tool of one canvas.
struct Space {
    side: Side,
    change: Option<Change>,
    drag: Option<Drag>,
    /// The line, the letter and the side a press would take: set by the pointer in each pass it rests on the canvas.
    ghost: Option<(usize, usize, Side)>,
    /// The number on the canvas that is being typed; `true` until the field has the keyboard.
    typing: Option<(Typing, bool)>,
    links: Option<(Arc<Font>, Option<String>, Rc<Links>)>,
    mono: Option<(Arc<Font>, bool)>,
    compare: Compare,
    /// Under every letter of the line in use stand the rooms at its sides, not only under the held one.
    numbers: bool,
    /// Where the numbers of the letters that are not held stand, as they were painted last.
    low: RefCell<Vec<Low>>,
    /// The one of these the last press was on, and the one the press before it was on.
    on_number: [Option<Typing>; 2],
    between: Between,
    off: Off,
    level: Level,
}

impl Default for Space {
    fn default() -> Self {
        Space {
            side: Side::Left,
            change: None,
            drag: None,
            ghost: None,
            typing: None,
            links: None,
            mono: None,
            compare: Compare::default(),
            numbers: true,
            low: RefCell::default(),
            on_number: [None; 2],
            between: Between::default(),
            off: Off::default(),
            level: Level::default(),
        }
    }
}

impl Space {
    /// The links of the drawings at the held weight; while a change is open, those it began with.
    fn links(&mut self, cx: &PlaceCx<'_>) -> Rc<Links> {
        if let Some(change) = &self.change {
            return Rc::clone(&change.base.links);
        }
        let font = &cx.view.doc.font;
        let master = cx.view.weight().and_then(Weight::nearest);
        match &self.links {
            Some((seen, of, links)) if Arc::ptr_eq(seen, font) && of.as_deref() == master => Rc::clone(links),
            _ => {
                let links = Rc::new(Links::read_at(font, cx.view.doc.data.as_deref(), master));
                self.links = Some((Arc::clone(font), master.map(str::to_string), Rc::clone(&links)));
                links
            }
        }
    }

    fn mono(&mut self, cx: &PlaceCx<'_>) -> bool {
        let font = &cx.view.doc.font;
        match &self.mono {
            Some((seen, mono)) if Arc::ptr_eq(seen, font) || self.change.is_some() => *mono,
            _ => {
                let mono = sides::monospaced(font);
                self.mono = Some((Arc::clone(font), mono));
                mono
            }
        }
    }

    fn kind(&mut self, held: &Held, cx: &PlaceCx<'_>) -> Kind {
        if held.missing {
            return Kind::Missing;
        }
        let mono = self.mono(cx);
        held.view
            .weight()
            .map_or(Kind::Missing, |weight| sides::kind(&cx.view.doc.font, cx.view.doc.data.as_deref(), weight, &held.name, held.stands, mono))
    }

    fn joined(held: &Held, cx: &PlaceCx<'_>, side: Side) -> bool {
        held.view.weight().is_some_and(|w| sides::joined(&cx.view.doc.font, w, &held.name, held.to_left, side))
    }

    /// Makes what is under way an undo step now.
    fn finish(&mut self, cx: &mut PlaceCx<'_>) {
        cx.commit();
        self.change = None;
        self.drag = None;
    }

    /// Shows the held side or drawing `delta` units from where the change began: more room for a side, to the right for the
    /// drawing. `pressed` is the time of an arrow press.
    fn move_by(
        &mut self,
        (what, every): (What, bool),
        delta: f64,
        pressed: Option<f64>,
        canvas: &Canvas,
        cx: &mut PlaceCx<'_>,
        words: &SpaceToolWords,
    ) {
        let Some(held) = held(canvas) else { return };
        let Some(weight) = held.view.weight().cloned() else { return };
        let same = |c: &Change| c.name == held.name && (c.what, c.every) == (what, every) && c.weight == held.view.key();
        let goes_on = cx.changing() && self.change.as_ref().is_some_and(|c| same(c) && c.pressed.is_some() == pressed.is_some());
        if !goes_on {
            if self.change.take().is_some() {
                cx.commit();
            }
            let kind = self.kind(&held, cx);
            if !what.takes(&kind) {
                Self::refuse(&kind, cx, words);
                return;
            }
            let base = Base { font: Arc::clone(&cx.view.doc.font), data: cx.view.doc.data.clone(), links: self.links(cx) };
            let at = if every { sides::every(&base.font, &weight) } else { weight.clone() };
            let sides: &[Side] = match what {
                What::Side(Side::Left) => &[Side::Left],
                What::Side(Side::Right) => &[Side::Right],
                What::Drawing => &[Side::Left, Side::Right],
            };
            if Self::stops(sides::stopped(&base, &kind, &at, &held.name, sides), cx, words) {
                return;
            }
            Self::tell_between(&held.name, &weight, cx, words);
            cx.begin(&step_name(&cx.view.doc.show(&held.name)));
            self.change = Some(Change { name: held.name, weight: held.view.key(), what, every, delta: 0.0, pressed, base, kind });
        }
        let Some(change) = self.change.as_mut() else { return };
        (change.delta, change.pressed) = (delta, pressed);
        let label = step_name(&cx.view.doc.show(&change.name));
        let weight = if every { sides::every(&change.base.font, &weight) } else { weight };
        cx.preview(match what {
            What::Side(side) => sides::shift(&change.base, &change.kind, &weight, &change.name, side, delta, &label),
            What::Drawing => sides::slide(&change.base, &change.kind, &weight, &change.name, delta, &label),
        });
    }

    /// Says why the room of a letter cannot be changed, or whose it is.
    fn refuse(kind: &Kind, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        let why = match kind {
            Kind::Aligned(bases) => {
                let shown: Vec<String> = bases.iter().map(|base| cx.view.doc.show(base).to_string()).collect();
                fill(words.aligned.as_str(), "base", &shown.join(", "))
            }
            _ => words.cannot.as_str().to_string(),
        };
        cx.say(why);
    }

    /// Whether the keys leave a side or the drawing of the held letter alone, which is said. A letter made of parts has the
    /// room of its parts: one gives it another by typing a number.
    fn refuses(&mut self, what: What, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) -> bool {
        let Some(held) = held(canvas) else { return false };
        let kind = self.kind(&held, cx);
        if what.moves(&kind) {
            return false;
        }
        Self::refuse(&kind, cx, words);
        true
    }

    /// Says why no change gives the number, where one of these stands in the way.
    fn stops(stop: Option<sides::Stop>, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) -> bool {
        match stop {
            Some(sides::Stop::Locked) => cx.say(words.cannot.as_str().to_string()),
            Some(sides::Stop::Lacks(name)) => cx.say(fill(words.lacks.as_str(), "letter", &cx.view.doc.show(&name))),
            None => return false,
        }
        true
    }

    /// At a weight between the drawings, says which of them a change goes to.
    fn tell_between(name: &str, weight: &Weight, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        let names = links::named(&cx.view.doc.font, weight, name).join(", ");
        if !names.is_empty() {
            cx.say(fill(words.changed_in.as_str(), "weights", &names));
        }
    }

    /// The same for a link of one weight.
    fn tell_link(key: &str, name: &str, weight: &Weight, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        if links::of_one_weight(key) {
            Self::tell_between(name, weight, cx, words);
        }
    }

    /// One more press of a key gives `side` of the held letter `by` units more room.
    fn press_by(&mut self, side: Side, by: f64, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        self.press(What::Side(side), by, canvas, cx, words);
    }

    /// One more press of a key moves a side or the drawing as [`Space::move_by`] does; presses that follow each other are
    /// one step.
    fn press(&mut self, what: What, by: f64, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        let held = held(canvas);
        let run = match (&self.change, &held) {
            (Some(c), Some(h)) if c.pressed.is_some() && c.what == what && c.name == h.name && c.weight == h.view.key() => c.delta,
            _ => 0.0,
        };
        let at = cx.now();
        self.move_by((what, false), run + by, Some(at), canvas, cx, words);
    }

    /// What a field for a number of the held letter gave.
    fn typed_value(&mut self, what: Typing, typed: &kit::Typed, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        let Some(text) = &typed.entered else { return };
        if typed.stepped {
            self.step_to(what, text, canvas, cx, words);
            return;
        }
        match what {
            Typing::Side(side) => self.enter(side, text, canvas, cx, words),
            Typing::Width => self.enter_width(text, canvas, cx, words),
            Typing::Level(side) => self.enter_at_height(side, text, canvas, cx, words),
        }
    }

    /// Up or Down moved a number of the held letter to `text`: as the arrows that move a side, a run of them is one step.
    fn step_to(&mut self, what: Typing, text: &str, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        let (Some(held), Some((_, letter))) = (held(canvas), canvas.held()) else { return };
        let Some(Entered::Value(to)) = links::read(text, self.side, |_| None) else { return };
        let (side, now) = match what {
            Typing::Side(side) => (side, side_of(&held.drawn, side)),
            Typing::Level(side) => {
                let Some(rooms) = self.level.rooms(&canvas.height, &held.view, letter) else { return };
                (side, rooms.at(side))
            }
            Typing::Width if self.has_width(&held, cx) => (Side::Right, held.drawn.width),
            Typing::Width => {
                cx.say(words.cannot.as_str());
                return;
            }
        };
        if what != Typing::Width {
            self.side = side;
        }
        self.press_by(side, to - now, canvas, cx, words);
    }

    /// The letter and the number under it at a place on the screen.
    fn low_at(&self, at: Pos2) -> Option<((usize, usize), Typing)> {
        self.low.borrow().iter().find(|low| low.rect.contains(at)).map(|low| (low.at, low.what))
    }

    /// Types into a number of the held letter, if it can change.
    fn type_into(&mut self, what: Typing, canvas: &Canvas, cx: &PlaceCx<'_>) {
        let Some(held) = held(canvas) else { return };
        let can = match what {
            Typing::Side(side) | Typing::Level(side) => self.kind(&held, cx).takes(side),
            Typing::Width => self.has_width(&held, cx),
        };
        if can {
            self.typing = Some((what, true));
        }
    }

    /// Whether the width of the held letter can be given: it is the sum of the letter and its sides.
    fn has_width(&mut self, held: &Held, cx: &PlaceCx<'_>) -> bool {
        self.kind(held, cx).has_width()
    }

    /// How a side reads in its field: its number, or what it follows.
    fn reads(cx: &PlaceCx<'_>, links: &Links, held: &Held, side: Side) -> String {
        links.of(&held.name, side).map_or_else(|| number(side_of(&held.drawn, side).round()), |link| reads_link(&cx.view.doc, link, side))
    }

    /// The same for the width.
    fn reads_width(cx: &PlaceCx<'_>, links: &Links, held: &Held) -> String {
        links.width(&held.name).map_or_else(|| number(held.drawn.width.round()), |link| reads_link(&cx.view.doc, link, Side::Right))
    }

    /// What was typed for a side: a number moves it, a letter is followed.
    fn enter(&mut self, side: Side, text: &str, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        self.finish(cx);
        self.side = side;
        let Some(held) = held(canvas) else { return };
        let Some(weight) = held.view.weight().cloned() else { return };
        let kind = self.kind(&held, cx);
        if !kind.takes(side) {
            Self::refuse(&kind, cx, words);
            return;
        }
        let doc = Rc::clone(&cx.view.doc);
        let base = Base { font: Arc::clone(&doc.font), data: doc.data.clone(), links: self.links(cx) };
        let label = step_name(&doc.show(&held.name));
        let now = side_of(&held.drawn, side);
        let (delta, kept) = match sides::take(&base, &weight, &held.name, Some(side), text, kind == Kind::Free, |n| letter_of(&doc, n)) {
            Taken::Number { value, named } => (value - now, named.then_some(value)),
            Taken::More(more) => (more - links::offset(&doc.font, &base.links, &weight, &held.name, side).unwrap_or(now), None),
            Taken::Link(key) => {
                Self::tell_link(&key, &held.name, &weight, cx, words);
                cx.edit(links::hold(&doc.font, &base.links, &weight, &[(Arc::clone(&held.name), side)], &key, &label));
                return;
            }
            Taken::Loops => return cx.say(words.loops.as_str()),
            Taken::Cannot => return Self::refuse(&kind, cx, words),
            Taken::Unknown => return cx.say(words.unknown.as_str()),
        };
        // A number takes the place of a multiple, also one that is the same.
        if delta.abs() > 1e-6 || base.links.of(&held.name, side).is_some_and(|link| link.scaled) {
            if Self::stops(sides::stopped(&base, &kind, &weight, &held.name, &[side]), cx, words) {
                return;
            }
            Self::tell_between(&held.name, &weight, cx, words);
            cx.edit(sides::shift(&base, &kind, &weight, &held.name, side, delta, &label));
        }
        Self::tell_kept(kept, cx, words);
    }

    /// Says that a sum with letters is a number from now on, which does not go on with them.
    fn tell_kept(value: Option<f64>, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        if let Some(value) = value {
            cx.say(fill(words.kept.as_str(), "value", &number(value)));
        }
    }

    /// What was typed for the width: a number is given by the room on the right, the width of a letter is followed.
    fn enter_width(&mut self, text: &str, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        self.finish(cx);
        let Some(held) = held(canvas) else { return };
        let Some(weight) = held.view.weight().cloned() else { return };
        let doc = Rc::clone(&cx.view.doc);
        let kind = self.kind(&held, cx);
        let base = Base { font: Arc::clone(&doc.font), data: doc.data.clone(), links: self.links(cx) };
        let label = step_name(&doc.show(&held.name));
        let can = matches!(kind, Kind::Free | Kind::Empty);
        let taken = sides::take(&base, &weight, &held.name, None, text, can, |n| letter_of(&doc, n));
        if taken != Taken::Unknown && !kind.has_width() {
            return Self::refuse(&kind, cx, words);
        }
        let (value, kept) = match taken {
            Taken::Number { value, named } => (value, named.then_some(value)),
            Taken::More(value) => (value, None),
            Taken::Link(key) => {
                Self::tell_link(&key, &held.name, &weight, cx, words);
                cx.edit(links::hold_width(&doc.font, &base.links, &weight, &[Arc::clone(&held.name)], &key, &label));
                return;
            }
            Taken::Loops => return cx.say(words.loops.as_str()),
            Taken::Cannot => return Self::refuse(&kind, cx, words),
            Taken::Unknown => return cx.say(words.unknown.as_str()),
        };
        let more = value - held.drawn.width;
        if base.links.width(&held.name).is_some() {
            Self::tell_between(&held.name, &weight, cx, words);
            cx.edit(links::set_width(&doc.font, &base.links, &weight, &held.name, more, &label));
        } else {
            let side = self.side;
            self.enter(Side::Right, &number(held.drawn.right() + more).replace('\u{2212}', "-"), canvas, cx, words);
            self.side = side;
        }
        Self::tell_kept(kept, cx, words);
    }

    /// Offers the held letter, or `name`, between the two letters one compares with.
    fn line(&mut self, name: &Arc<str>, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let doc = Rc::clone(&cx.view.doc);
        if doc.font.glyph(name).is_none() {
            return;
        }
        let [a, b] = self.compare.of(&doc, name);
        let names = [&a, &a, name, &a, &b, name, &b, &b];
        let text = canvas.like(names.into_iter().map(|n| item(&doc, n)).collect(), cx);
        canvas.offer(Offer { by: "space", name: doc.show(name), text, hold: Some(2) }, cx);
        canvas.want(name, cx);
    }

    /// The numbers of a letter that one can type and that stand in the row of `like`, in the order one reads. A side that joins
    /// its neighbour has none. A letter in which nothing is drawn has its width in place of the sides.
    fn numbers_of(&self, height: &Height, line: &Line, letter: &Letter, like: Typing, mono: bool) -> Vec<Typing> {
        let Some(weight) = line.view.weight().filter(|_| letter.missing.is_none()) else { return Vec::new() };
        let font = &line.view.doc.font;
        let kind = sides::kind(font, line.view.doc.data.as_deref(), weight, &letter.name, letter.stands(), mono);
        let drawn = kind.takes(Side::Left);
        let mut both = [Side::Left, Side::Right];
        if letter.to_left {
            both.reverse();
        }
        let free = both.into_iter().filter(|side| drawn && !sides::joined(font, weight, &letter.name, letter.to_left, *side));
        match like {
            Typing::Side(_) | Typing::Width if letter.drawn.bounds.is_none() => {
                if kind.has_width() {
                    vec![Typing::Width]
                } else {
                    Vec::new()
                }
            }
            Typing::Side(_) | Typing::Width => free.map(Typing::Side).collect(),
            Typing::Level(_) if self.level.rooms(height, &line.view, letter).is_some() => free.map(Typing::Level).collect(),
            _ => Vec::new(),
        }
    }

    /// Goes from the number `from` of the held letter to the next one, or the one before, through all letters of its text.
    /// After the last one the typing ends.
    fn next_number(&mut self, from: Typing, forward: bool, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.typing = None;
        let mono = self.mono(cx);
        let laid = Rc::clone(&canvas.laid);
        let Some(now) = canvas.held_spot().and_then(|spot| laid.find(spot)) else { return };
        let Some(text) = laid.lines.get(now.0).map(|line| line.text) else { return };
        let mut all: Vec<((usize, usize), Typing)> = Vec::new();
        for (l, line) in laid.lines.iter().enumerate().filter(|(_, line)| line.text == text) {
            for (i, letter) in reading(line).into_iter().filter_map(|i| Some((i, line.letters.get(i)?))) {
                all.extend(self.numbers_of(&canvas.height, line, letter, from, mono).into_iter().map(|what| ((l, i), what)));
            }
        }
        let Some(at) = all.iter().position(|one| *one == (now, from)) else { return };
        let to = if forward { Some(at + 1) } else { at.checked_sub(1) };
        let Some((there, what)) = to.and_then(|to| all.get(to)).copied() else { return };
        if there != now {
            self.hold_letter(there, canvas, cx);
        }
        if let Typing::Side(side) | Typing::Level(side) = what {
            self.side = side;
        }
        self.typing = Some((what, true));
    }

    /// Holds a letter by its line and its place there, and brings it into view.
    fn hold_letter(&mut self, (l, i): (usize, usize), canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let laid = Rc::clone(&canvas.laid);
        let Some(line) = laid.lines.get(l) else { return };
        let (Some(spot), Some(letter)) = (line.spot(i), line.letters.get(i)) else { return };
        canvas.hold(spot, cx);
        let x = |units: f64| line.left + units * line.scale;
        canvas.reveal(Area::new(x(letter.x), line.top, x(letter.x + letter.drawn.width), line.bottom));
    }

    /// Holds the letter `by` places on as one reads, going over the ends of lines.
    fn next(&mut self, by: isize, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let laid = Rc::clone(&canvas.laid);
        let all: Vec<(usize, usize)> = laid.lines.iter().enumerate().flat_map(|(l, line)| reading(line).into_iter().map(move |i| (l, i))).collect();
        let now = canvas.held_spot().and_then(|spot| laid.find(spot));
        let at = now.and_then(|now| all.iter().position(|one| *one == now));
        let to = at.map_or(0, |at| at.saturating_add_signed(by).min(all.len().saturating_sub(1)));
        if let Some(there) = all.get(to) {
            self.hold_letter(*there, canvas, cx);
        }
    }
}

impl Tool for Space {
    fn take(&mut self, _: &'static str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        // Keys work at once on the letter that was asked for; one no text has is offered by the next pass.
        if canvas.held().is_none() {
            let name = Arc::clone(&cx.glyph);
            canvas.go(&name, cx);
        }
    }

    fn thing(&self, canvas: &Canvas) -> Option<Thing> {
        held(canvas).filter(|held| !held.missing).map(|held| Thing::Side { glyph: held.name, side: self.side })
    }

    fn leave(&mut self, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.typing = None;
        canvas.surround(None, cx);
    }

    fn pass(&mut self, ui: &Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.ghost = None;
        // A drag that ends outside the window has no drop.
        if !ui.input(|i| i.pointer.any_down()) {
            self.level.drag = None;
            if self.drag.is_some() {
                self.finish(cx);
            }
        }
        // A run of presses ends by itself.
        if let Some(at) = self.change.as_ref().and_then(|c| c.pressed) {
            let left = at + RUN - ui.input(|i| i.time);
            if left <= 0.0 {
                self.finish(cx);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left + 0.01));
            }
        }
        canvas.surround(self.between.around(&self.compare), cx);
        self.find_off(canvas, cx);
    }

    fn pointer(&mut self, ui: &Ui, pointer: &Pointer, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        match pointer.phase {
            Phase::Press => {
                self.finish(cx);
                self.typing = None;
                self.level.drag = self.level.under(pointer.at, canvas);
                let low = if self.level.drag.is_none() { self.low_at(pointer.at) } else { None };
                let [last, _] = self.on_number;
                self.on_number = [low.map(|(_, what)| what), last];
                if self.level.drag.is_some() {
                    return;
                }
                let laid = Rc::clone(&canvas.laid);
                if let Some(((line, letter), what)) = low {
                    if let Typing::Side(side) | Typing::Level(side) = what {
                        self.side = side;
                    }
                    if let Some(spot) = laid.lines.get(line).and_then(|line| line.spot(letter)) {
                        canvas.hold(spot, cx);
                    }
                    return;
                }
                let Some(grip) = grip(pointer, canvas) else { return };
                let (at, letter, side) = grip.at;
                let Some(line) = laid.lines.get(at) else { return };
                let Some(spot) = line.spot(letter) else { return };
                self.side = side;
                // The drawing moves once its letter is held, so that a press that takes a letter never does more. A joined
                // side is moved on purpose only: with Alt, which means every weight.
                let every = pointer.mods.alt;
                let what = if grip.outer {
                    moves(canvas, grip.at, every).then_some(What::Side(side))
                } else {
                    on_drawing(grip, canvas, every).then_some(What::Drawing)
                };
                canvas.hold(spot, cx);
                let to_left = line.letters.get(letter).is_some_and(|letter| letter.to_left);
                self.drag = what.map(|what| Drag { what, every, scale: line.scale * canvas.eye.zoom, to_left });
            }
            Phase::Drag if self.level.drag.is_some() => self.level.pull(pointer.at, canvas),
            Phase::Drag => {
                let Some(drag) = self.drag else { return };
                let way = if drag.what == What::Drawing { 1.0 } else { wider(drag.to_left) };
                let delta = (f64::from(pointer.at.x - pointer.from.x) / drag.scale * way).round();
                let was = self.change.as_ref().map_or(0.0, |c| c.delta);
                if delta.is_finite() && delta != was {
                    let words = Env::of(ui).words::<SpaceToolWords>();
                    self.move_by((drag.what, drag.every), delta, None, canvas, cx, &words);
                }
            }
            Phase::Drop | Phase::Click | Phase::Double => {
                self.level.drag = None;
                if self.drag.is_some() {
                    self.finish(cx);
                }
                // The first click of a double one took the letter, whose numbers are fields since.
                let [last, before] = self.on_number;
                match pointer.phase {
                    Phase::Click => last.into_iter().for_each(|what| self.type_into(what, canvas, cx)),
                    Phase::Double => last.or(before).into_iter().for_each(|what| self.type_into(what, canvas, cx)),
                    _ => self.on_number = [None; 2],
                }
            }
            Phase::Hover if self.level.under(pointer.at, canvas).is_some() => {}
            Phase::Hover => self.ghost = grip(pointer, canvas).map(|grip| grip.at).filter(|at| moves(canvas, *at, true)),
        }
    }

    fn cursor(&self, pointer: &Pointer, canvas: &Canvas) -> CursorIcon {
        if self.level.drag.is_some() || (self.drag.is_none() && self.level.under(pointer.at, canvas).is_some()) {
            return CursorIcon::ResizeVertical;
        }
        if self.drag.is_none() && self.low_at(pointer.at).is_some() {
            return CursorIcon::Text;
        }
        let (over, every) = (grip(pointer, canvas), pointer.mods.alt);
        let drawing = self.drag.map_or_else(|| over.is_some_and(|grip| on_drawing(grip, canvas, every)), |drag| drag.what == What::Drawing);
        if drawing {
            CursorIcon::Move
        } else if self.drag.is_some() || over.is_some_and(|grip| grip.outer && moves(canvas, grip.at, every)) {
            CursorIcon::ResizeHorizontal
        } else {
            CursorIcon::Default
        }
    }

    fn key(&mut self, ui: &Ui, press: Press, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let words = Env::of(ui).words::<SpaceToolWords>();
        if let Some((what, by)) = spaced(press, cx) {
            if let What::Side(side) = what {
                self.side = side;
            }
            if !self.refuses(what, canvas, cx, &words) {
                self.press(what, by, canvas, cx, &words);
            }
            return true;
        }
        if press.mods.command || press.mods.ctrl {
            return false;
        }
        match press.key {
            Key::ArrowLeft | Key::ArrowRight => {
                let way = wider(canvas.held().is_some_and(|(_, letter)| letter.to_left));
                let way = if press.key == Key::ArrowRight { way } else { -way };
                let [plain, shift] = STEPS;
                if !self.refuses(What::Side(self.side), canvas, cx, &words) {
                    self.press_by(self.side, way * if press.mods.shift { shift } else { plain }, canvas, cx, &words);
                }
            }
            Key::ArrowUp | Key::ArrowDown => {
                self.finish(cx);
                self.side = self.side.other();
            }
            // A field that is typed into goes on by itself.
            Key::Tab if self.typing.is_some() => {}
            Key::Tab => self.next(if press.mods.shift { -1 } else { 1 }, canvas, cx),
            Key::Equals => {
                self.finish(cx);
                let empty = canvas.held().is_some_and(|(_, letter)| letter.drawn.bounds.is_none());
                self.typing = Some((if empty { Typing::Width } else { Typing::Side(self.side) }, true));
            }
            Key::Escape if self.change.is_some() => {
                self.change = None;
                self.drag = None;
                cx.cancel();
            }
            _ => return false,
        }
        true
    }

    fn claims(&self) -> &'static [Chord] {
        SIDE_KEYS
    }

    fn under(&self, painter: &egui::Painter, look: &crate::places::tokens::Look, canvas: &Canvas) {
        paint::edges(self, painter, look, canvas);
    }

    fn over(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        paint::numbers(self, ui, canvas, cx);
    }

    fn options(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        pane::options(self, ui, canvas, cx);
    }

    fn bring(&mut self, name: &Arc<str>, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        // Before anything is held the tool was just opened at a letter: a text that has it will do.
        if canvas.held_spot().is_none() && canvas.go(name, cx) {
            return;
        }
        self.line(name, canvas, cx);
    }

    fn settle(&mut self) {
        self.change = None;
        self.drag = None;
    }

    fn another_font(&mut self) {
        self.typing = None;
    }

    fn open(&mut self, at: &Value, _: &mut Canvas, _: &mut PlaceCx<'_>) {
        match at.get("side").and_then(Value::as_str) {
            Some("left") => self.side = Side::Left,
            Some("right") => self.side = Side::Right,
            _ => {}
        }
        self.typing = None;
    }

    fn save(&self) -> Value {
        json!({ "showNumbers": self.numbers, "between": self.between.save() })
    }

    fn restore(&mut self, state: &Value) {
        self.numbers = state.get("showNumbers").and_then(Value::as_bool).unwrap_or(true);
        self.between.restore(state.get("between"));
    }

    fn work(&self) -> Vec<(&'static str, Value)> {
        vec![("edit.beside", self.compare.save())]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        if part == "edit.beside" {
            self.compare.restore(Some(value));
        }
    }
}

#[cfg(test)]
mod tests;
