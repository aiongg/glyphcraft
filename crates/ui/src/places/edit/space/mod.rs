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
//! | [`pane`] | the options row and the page of the right pane |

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
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::Rect as Area;
use craft::keymap::{Chord, Key as CKey, Mods};
use craft::ui::runtime::env::Env;
use egui::{CursorIcon, Key, Pos2, Rect, Ui};
use glyphcraft_engine::shortcuts::Custom;
use glyphcraft_model::Font;
use glyphcraft_textlayout::Item;
use glyphcraft_tools::{Key as ToolKey, Modifiers as ToolMods};
use serde_json::{Value, json};

use self::agree::Off;
use self::between::Between;
use self::compare::Compare;
use self::level::Level;
use self::links::{Entered, Link, Links};
use self::paint::Low;
use self::sides::{Base, Kind, Taken};
use super::lay::{Letter, Line};
use super::texts::Offer;
use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords, item};
use crate::canvas::text::input;
use crate::places::kit::{self, Hint, Icon, number};
use crate::places::properties::Thing;
use crate::places::shared::doc::{Doc, MAX_TEXT};
use crate::places::shared::line::Side;
use crate::places::shared::store::{Drawn, View};
use crate::places::shared::weights::Weight;
use crate::places::shared::words::Words;
use crate::places::{PlaceCx, Press};

/// Both sides of the letter `name`, for the list of letters.
pub fn both_sides(view: &View, name: &str) -> String {
    let letter = view.get(name);
    format!("{}  {}", number(letter.left()), number(letter.right()))
}

pub const DEF: ToolDef = ToolDef {
    id: "space",
    buttons: &[Button::new("space", Icon::Sides, Key::S, |ui| Env::of(ui).words::<EditWords>().space.as_str().to_string())],
    make: || Box::new(Space::default()),
};

craft::ui::words! {
    /// The words of the Space tool.
    pub struct SpaceToolWords {
        left: "glyphcraftEditSpace.left" = "Left side";
        right: "glyphcraftEditSpace.right" = "Right side";
        width: "glyphcraftEditSpace.width" = "Width";
        left_short: "glyphcraftEditSpace.leftShort" = "Left";
        right_short: "glyphcraftEditSpace.rightShort" = "Right";
        left_of: "glyphcraftEditSpace.leftOf" = "Left of {letter}";
        right_of: "glyphcraftEditSpace.rightOf" = "Right of {letter}";
        width_of: "glyphcraftEditSpace.widthOf" = "Width of {letter}";
        value: "glyphcraftEditSpace.value" = "{side} value";
        joined: "glyphcraftEditSpace.joined" = "joined";
        /// Over a side that meets the next letter.
        joined_tip: "glyphcraftEditSpace.joinedTip" = "Alt drags it";
        /// What a press on the sign of the letters with the same side does. `{count}` letters are to move together, or that many
        /// more, or none of them any longer, which the window says too.
        tie: "glyphcraftEditSpace.tie" = "Tie {count}";
        tie_more: "glyphcraftEditSpace.tieMore" = "Tie {count} more";
        untie: "glyphcraftEditSpace.untie" = "Untie {letter}";
        untie_all: "glyphcraftEditSpace.untieAll" = "Untie all {count}";
        untied: "glyphcraftEditSpace.untied" = "Untied: {count}";
        same_left: "glyphcraftEditSpace.sameLeft" = "Same left side";
        same_right: "glyphcraftEditSpace.sameRight" = "Same right side";
        followers: "glyphcraftEditSpace.followers" = "Followers";
        stop: "glyphcraftEditSpace.stop" = "Stop following";
        add: "glyphcraftEditSpace.add" = "Add glyphs";
        compare: "glyphcraftEditSpace.compare" = "Compare between";
        compare_first: "glyphcraftEditSpace.compareFirst" = "First glyph to compare with";
        compare_second: "glyphcraftEditSpace.compareSecond" = "Second glyph to compare with";
        show_line: "glyphcraftEditSpace.showLine" = "Show the line";
        words: "glyphcraftEditSpace.words" = "Words";
        words_with: "glyphcraftEditSpace.wordsWith" = "Words with {letter}";
        /// Signs over the sides, for letters that have none of their own to move, and their tooltips.
        mark: "glyphcraftEditSpace.mark" = "Mark";
        mark_tip: "glyphcraftEditSpace.markTip" = "Marks have no sides";
        aligned: "glyphcraftEditSpace.aligned" = "Space comes from {base}";
        empty: "glyphcraftEditSpace.empty" = "Width only";
        empty_tip: "glyphcraftEditSpace.emptyTip" = "Nothing is drawn";
        missing: "glyphcraftEditSpace.missing" = "Not in font";
        mono: "glyphcraftEditSpace.mono" = "One width";
        mono_tip: "glyphcraftEditSpace.monoTip" = "Sides move the drawing";
        /// Beside the names of the weights a change at a weight between them goes to.
        calculated: "glyphcraftEditSpace.calculated" = "Weights that change";
        /// Said when such a change begins.
        changed_in: "glyphcraftEditSpace.changedIn" = "Changed in {weights}";
        space_of: "glyphcraftEditSpace.spaceOf" = "Space of {letter}";
        followed: "glyphcraftEditSpace.followed" = "Follow {letter}";
        released: "glyphcraftEditSpace.released" = "{letter} on its own";
        unknown: "glyphcraftEditSpace.unknown" = "No such glyph";
        /// The switch of the small numbers under all letters.
        numbers: "glyphcraftEditSpace.numbers" = "Numbers under glyphs";
        /// The choice of the letters that stand before and after every letter of the texts, what it reads while there are none,
        /// and its row for none.
        between: "glyphcraftEditSpace.between" = "Glyphs between";
        between_off: "glyphcraftEditSpace.betweenOff" = "Between";
        between_none: "glyphcraftEditSpace.betweenNone" = "None";
        /// The switch of the line that measures at a height, the field for that height, and the two numbers of the held
        /// letter on it.
        at_height: "glyphcraftEditSpace.atHeight" = "Space at a height";
        height: "glyphcraftEditSpace.height" = "Height";
        left_at: "glyphcraftEditSpace.leftAt" = "At {height}, left of {letter}";
        right_at: "glyphcraftEditSpace.rightAt" = "At {height}, right of {letter}";
        unknown_number: "glyphcraftEditSpace.unknownNumber" = "Not a number";
        /// The sign at a side that no longer has the room of the one it follows.
        set_to: "glyphcraftEditSpace.setTo" = "Set to {value}";
        /// Beside the held letter while a drag changes all its drawings; and what the keys for it do.
        every_weight: "glyphcraftEditSpace.everyWeight" = "every weight";
        alt_drag: "glyphcraftEditSpace.altDrag" = "Alt + drag";
        loops: "glyphcraftEditSpace.loops" = "It follows this one already";
        /// Said of a sum with letters in it that no side can follow.
        kept: "glyphcraftEditSpace.kept" = "Kept as a number: {value}";
        cannot: "glyphcraftEditSpace.cannot" = "This side is locked";
        key_move: "glyphcraftEditSpace.keyMove" = "move this side";
        key_other: "glyphcraftEditSpace.keyOther" = "other side";
        key_left: "glyphcraftEditSpace.keyLeft" = "left side";
        /// While a number is typed.
        key_number: "glyphcraftEditSpace.keyNumber" = "next number";
        key_next: "glyphcraftEditSpace.keyNext" = "next glyph";
        key_follow: "glyphcraftEditSpace.keyFollow" = "follow a glyph";
    }
}

/// How far one press moves a side, in thousandths of the em: plain, with Shift, with Alt.
const STEPS: [f64; 3] = [1.0, 5.0, 0.5];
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
/// Arrows with the Control key, as the line with the keys writes them.
const CONTROL_ARROWS: &str = if cfg!(target_os = "macos") { "\u{2303} \u{2190} \u{2192}" } else { "Ctrl \u{2190} \u{2192}" };
/// How long after the last press a run of presses is one undo step.
const RUN: f64 = 0.7;
/// Most words offered in the strip.
const OFFERED: usize = 8;
/// How near the line of a side of the held letter the pointer takes it, whichever letter it is on, in points.
const ON_LINE: f64 = 3.0;

/// `text` with `{name}` filled in.
fn fill(text: &str, name: &str, value: &str) -> String {
    text.replace(&format!("{{{name}}}"), value)
}

/// A step in units: at least one.
fn units(part: f64, em: f64) -> f64 {
    (part * em / 1000.0).round().max(1.0)
}

fn side_of(letter: &Drawn, side: Side) -> f64 {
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
    input::text_mode_command(cx.old_window().catalog.custom(), key, mods).and_then(moved_by)
}

/// The glyph for a character or a name that was typed.
fn letter_of(doc: &Doc, typed: &str) -> Option<Arc<str>> {
    let one = typed.chars().next().filter(|_| typed.chars().count() == 1).and_then(|c| doc.letter(c)).cloned();
    one.or_else(|| doc.font.glyph(typed).map(|g| g.name.as_str().into()))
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

/// What can be done to the letters with the same side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tie {
    /// Those that do not follow yet follow from now on.
    Together,
    /// The held letter goes its own way, the others stay together.
    Alone,
    /// Each goes its own way. The held letter is the one the others follow.
    Apart,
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

/// The line, the letter and the side that a press at `pointer` takes: a side within reach, else that of the half it is on.
/// On the line between two letters the held one goes first: its number and its colour stand there.
fn side_under(pointer: &Pointer, canvas: &Canvas) -> Option<(usize, usize, Side)> {
    if let Some(own) = own_side(pointer, canvas) {
        return Some(own);
    }
    let hit = pointer.hit.as_ref()?;
    let (letter, side) = hit.side.or_else(|| hit.letter.map(|i| (i, hit.half)))?;
    canvas.laid.lines.get(hit.line)?.letters.get(letter).filter(|letter| !letter.is_around())?;
    Some((hit.line, letter, side))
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

/// Whether the pointer is on the held letter, away from its sides, where a drag moves the drawing inside the width. A
/// letter that joins its neighbours counts with `joined`.
fn on_drawing(pointer: &Pointer, canvas: &Canvas, joined: bool) -> bool {
    let Some(hit) = pointer.hit.as_ref().filter(|hit| hit.side.is_none()) else { return false };
    let Some((at, i)) = canvas.held_spot().and_then(|spot| canvas.laid.find(spot)) else { return false };
    let here = hit.line == at && hit.letter == Some(i);
    here && [Side::Left, Side::Right].into_iter().all(|side| moves(canvas, (at, i, side), joined))
}

/// Whether the pointer has a side in reach, which a drag moves.
fn on_side(pointer: &Pointer) -> bool {
    pointer.hit.as_ref().is_some_and(|hit| hit.side.is_some())
}

/// Whether the side can be moved there. One that joins the next letter counts with `joined`.
fn moves(canvas: &Canvas, (line, letter, side): (usize, usize, Side), joined: bool) -> bool {
    let Some(line) = canvas.laid.lines.get(line) else { return false };
    let Some((letter, weight)) = line.letters.get(letter).zip(line.view.weight()) else { return false };
    let font = &line.view.doc.font;
    // A font of one width moves its sides as others do.
    letter.missing.is_none()
        && sides::kind(font, weight, &letter.name, letter.stands(), false).moves(side)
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
    weight: usize,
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
}

/// A number one types into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Typing {
    Side(Side),
    Width,
    /// The room at the height of the line that measures.
    Level(Side),
}

/// The letters that look alike, by a letter and one of its sides.
type BySide = HashMap<(Arc<str>, Side), Rc<Vec<Arc<str>>>>;

/// The letters whose side looks like the held one, kept while nothing but a drag happens.
#[derive(Default)]
struct Alike {
    revision: u64,
    weight: usize,
    kept: BySide,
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
    links: Option<(Arc<Font>, Rc<Links>)>,
    mono: Option<(Arc<Font>, bool)>,
    alike: Alike,
    compare: Compare,
    words: Words,
    /// Small numbers stand under all letters: the room at both sides and the width.
    numbers: bool,
    /// Where the small numbers stand, and the large ones of the held letter, each as it was painted last.
    low: RefCell<Vec<Low>>,
    taken: Vec<Rect>,
    /// The small number the last press was on, and the one the press before it was on.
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
            alike: Alike::default(),
            compare: Compare::default(),
            words: Words::default(),
            numbers: false,
            low: RefCell::default(),
            taken: Vec::new(),
            on_number: [None; 2],
            between: Between::default(),
            off: Off::default(),
            level: Level::default(),
        }
    }
}

impl Space {
    /// The links of the font; while a change is open, those it began with.
    fn links(&mut self, cx: &PlaceCx<'_>) -> Rc<Links> {
        if let Some(change) = &self.change {
            return Rc::clone(&change.base.links);
        }
        let font = &cx.view.doc.font;
        match &self.links {
            Some((seen, links)) if Arc::ptr_eq(seen, font) => Rc::clone(links),
            _ => {
                let links = Rc::new(Links::read(font));
                self.links = Some((Arc::clone(font), Rc::clone(&links)));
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
        held.view.weight().map_or(Kind::Missing, |weight| sides::kind(&cx.view.doc.font, weight, &held.name, held.stands, mono))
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
        let same = |c: &Change| c.name == held.name && c.weight == held.view.weight && (c.what, c.every) == (what, every);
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
            Self::tell_between(&weight, cx, words);
            let base = Base { font: Arc::clone(&cx.view.doc.font), links: self.links(cx) };
            cx.begin(&fill(words.space_of.as_str(), "letter", &cx.view.doc.show(&held.name)));
            self.change = Some(Change { name: held.name, weight: held.view.weight, what, every, delta: 0.0, pressed, base, kind });
        }
        let Some(change) = self.change.as_mut() else { return };
        (change.delta, change.pressed) = (delta, pressed);
        let label = fill(words.space_of.as_str(), "letter", &cx.view.doc.show(&change.name));
        let weight = if every { sides::every(&change.base.font, &weight, &change.name) } else { weight };
        cx.preview(match what {
            What::Side(side) => sides::shift(&change.base, &change.kind, &weight, &change.name, side, delta, &label),
            What::Drawing => sides::slide(&change.base, &change.kind, &weight, &change.name, delta, &label),
        });
    }

    /// Says why the room of a letter cannot be changed, or whose it is.
    fn refuse(kind: &Kind, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        let why = match kind {
            Kind::Aligned(base) => fill(words.aligned.as_str(), "base", &cx.view.doc.show(base)),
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

    /// At a weight between the drawings, says which of them a change goes to.
    fn tell_between(weight: &Weight, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        let names = weight.between(&cx.view.doc.font).join(", ");
        if !names.is_empty() {
            cx.say(fill(words.changed_in.as_str(), "weights", &names));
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
            (Some(c), Some(h)) if c.pressed.is_some() && c.what == what && c.name == h.name && c.weight == h.view.weight => c.delta,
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
                let Some(rooms) = self.level.rooms(&held.view, letter) else { return };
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

    /// The letter and the small number at a place on the screen.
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

    /// The room of a side at a master.
    fn room(cx: &PlaceCx<'_>, name: &str, master: &str, side: Side) -> Option<f64> {
        let font = &cx.view.doc.font;
        let glyph = font.glyph(name)?;
        let layer = glyph.layer(master)?;
        glyphcraft_spacing::glyph_metric(font, glyph, layer, links::field(side)).ok().flatten()
    }

    /// How a side reads in its field: its number, or what it follows.
    fn reads(cx: &PlaceCx<'_>, links: &Links, held: &Held, side: Side) -> String {
        links.of(&held.name, side).map_or_else(|| number(side_of(&held.drawn, side).round()), |link| Self::follows(cx, link, side))
    }

    /// The same for the width.
    fn reads_width(cx: &PlaceCx<'_>, links: &Links, held: &Held) -> String {
        links.width(&held.name).map_or_else(|| number(held.drawn.width.round()), |link| Self::follows(cx, link, Side::Right))
    }

    fn follows(cx: &PlaceCx<'_>, link: &Link, side: Side) -> String {
        if link.scaled {
            return link.key.clone();
        }
        let mut out = format!("= {}", cx.view.doc.show(&link.to.0));
        if link.to.1 != side {
            out.push_str(if link.to.1 == Side::Left { " left" } else { " right" });
        }
        if link.extra != 0.0 {
            out.push_str(if link.extra > 0.0 { " + " } else { " \u{2212} " });
            out.push_str(&number(link.extra.abs()));
        }
        out
    }

    /// The room that a side which follows another one has: what `reads` leaves out.
    fn has(links: &Links, held: &Held, side: Side) -> Option<String> {
        links.of(&held.name, side).map(|_| number(side_of(&held.drawn, side).round()))
    }

    fn has_wide(links: &Links, held: &Held) -> Option<String> {
        links.width(&held.name).map(|_| number(held.drawn.width.round()))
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
        let base = Base { font: Arc::clone(&doc.font), links: self.links(cx) };
        let label = fill(words.space_of.as_str(), "letter", &doc.show(&held.name));
        let now = side_of(&held.drawn, side);
        let (delta, kept) = match sides::take(&base, &weight, &held.name, Some(side), text, kind == Kind::Free, |n| letter_of(&doc, n)) {
            Taken::Number { value, named } => (value - now, named.then_some(value)),
            Taken::More(more) => (more - links::offset(&doc.font, &weight, &held.name, side).unwrap_or(now), None),
            Taken::Link(key) => {
                cx.edit(links::hold(&doc.font, &base.links, &[(Arc::clone(&held.name), side)], &key, &label));
                return;
            }
            Taken::Loops => return cx.say(words.loops.as_str()),
            Taken::Cannot => return Self::refuse(&kind, cx, words),
            Taken::Unknown => return cx.say(words.unknown.as_str()),
        };
        // A number takes the place of a multiple, also one that is the same.
        if delta.abs() > 1e-6 || base.links.of(&held.name, side).is_some_and(|link| link.scaled) {
            Self::tell_between(&weight, cx, words);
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
        let base = Base { font: Arc::clone(&doc.font), links: self.links(cx) };
        let label = fill(words.space_of.as_str(), "letter", &doc.show(&held.name));
        let can = matches!(kind, Kind::Free | Kind::Empty);
        let taken = sides::take(&base, &weight, &held.name, None, text, can, |n| letter_of(&doc, n));
        if taken != Taken::Unknown && !kind.has_width() {
            return Self::refuse(&kind, cx, words);
        }
        let (value, kept) = match taken {
            Taken::Number { value, named } => (value, named.then_some(value)),
            Taken::More(value) => (value, None),
            Taken::Link(key) => {
                cx.edit(links::hold_width(&doc.font, &base.links, &[Arc::clone(&held.name)], &key, &label));
                return;
            }
            Taken::Loops => return cx.say(words.loops.as_str()),
            Taken::Cannot => return Self::refuse(&kind, cx, words),
            Taken::Unknown => return cx.say(words.unknown.as_str()),
        };
        let more = value - held.drawn.width;
        if base.links.width(&held.name).is_some() {
            Self::tell_between(&weight, cx, words);
            cx.edit(links::set_width(&doc.font, &base.links, &weight, &held.name, more, &label));
        } else {
            let side = self.side;
            self.enter(Side::Right, &number(held.drawn.right() + more).replace('\u{2212}', "-"), canvas, cx, words);
            self.side = side;
        }
        Self::tell_kept(kept, cx, words);
    }

    /// The letters whose side looks the same as the held one and does not follow yet.
    fn alike(&mut self, held: &Held, cx: &PlaceCx<'_>, links: &Links, side: Side) -> Rc<Vec<Arc<str>>> {
        let now = (cx.view.doc.revision, held.view.weight);
        // While a side moves its shape stays.
        if self.change.is_none() && (self.alike.revision, self.alike.weight) != now {
            self.alike = Alike { revision: now.0, weight: now.1, kept: HashMap::new() };
        }
        let found = || Rc::new(alike::alike(&held.view, links, &held.name, side));
        Rc::clone(self.alike.kept.entry((Arc::clone(&held.name), side)).or_insert_with(found))
    }

    /// Lets `names` follow the held side. A small difference goes; a large one stays as part of what they follow.
    fn follow(&mut self, names: &[Arc<str>], side: Side, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        self.finish(cx);
        let Some(held) = held(canvas) else { return };
        let links = self.links(cx);
        let root = links.root(&held.name, side);
        let own = side_of(&held.view.get(&root.0), root.1);
        let kin = links.kin(&held.name, side);
        let mono = self.mono(cx);
        let font = Arc::clone(&cx.view.doc.font);
        let free = |name: &str| held.view.weight().is_some_and(|w| sides::kind(&font, w, name, true, mono) == Kind::Free);
        let mut edges: Vec<links::Edge> = names.iter().filter(|n| free(n)).map(|n| (Arc::clone(n), side)).filter(|e| !kin.contains(e)).collect();
        let some = !edges.is_empty();
        edges.retain(|(name, side)| !links.loops(name, Some(*side), &root));
        let sides: Vec<_> = edges
            .into_iter()
            .map(|e| {
                let off = (side_of(&held.view.get(&e.0), side) - own).round();
                (e, if off.abs() > held.view.em() * 0.012 { off } else { 0.0 })
            })
            .collect();
        if sides.is_empty() {
            cx.say(if some { words.loops.as_str() } else { words.cannot.as_str() });
            return;
        }
        let label = fill(words.followed.as_str(), "letter", &cx.view.doc.show(&root.0));
        cx.edit(links::follow(&font, &links, &sides, &root, &label));
    }

    /// Lets `edges` stand on their own with the room they have.
    fn release(&mut self, edges: &[links::Edge], cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        self.finish(cx);
        let Some((name, _)) = edges.first() else { return };
        let label = match edges.len() {
            1 => fill(words.released.as_str(), "letter", &cx.view.doc.show(name)),
            // With the one they followed.
            count => fill(words.untie_all.as_str(), "count", &(count + 1).to_string()),
        };
        let font = Arc::clone(&cx.view.doc.font);
        let command = links::release(&font, edges, |n, m, s| Self::room(cx, n, m, s), &label);
        cx.edit(command);
    }

    /// The letters that have the same side as the held one, those that follow first; the second list does not follow
    /// yet.
    fn same(&mut self, held: &Held, cx: &PlaceCx<'_>) -> (Vec<links::Edge>, Vec<Arc<str>>) {
        let links = self.links(cx);
        let kin = links.kin(&held.name, self.side);
        let free = if self.kind(held, cx) == Kind::Free {
            let side = self.side;
            self.alike(held, cx, &links, side).iter().take(pane::LINKED).cloned().collect()
        } else {
            Vec::new()
        };
        (kin, free)
    }

    /// What a press on the sign of the letters with the same side does, for what [`Space::same`] found.
    fn tie(&self, held: &Held, kin: &[links::Edge], free: &[Arc<str>]) -> Tie {
        if !free.is_empty() {
            Tie::Together
        } else if kin.first().is_some_and(|(name, side)| *name == held.name && *side == self.side) {
            Tie::Apart
        } else {
            Tie::Alone
        }
    }

    fn set_tie(&mut self, tie: Tie, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        let Some(held) = held(canvas) else { return };
        let (kin, free) = self.same(&held, cx);
        let side = self.side;
        match tie {
            Tie::Together => self.follow(&free, side, canvas, cx, words),
            Tie::Alone => self.release(&[(Arc::clone(&held.name), side)], cx, words),
            Tie::Apart => {
                self.release(kin.get(1..).unwrap_or_default(), cx, words);
                if kin.len() > 2 {
                    cx.say(fill(words.untied.as_str(), "count", &kin.len().to_string()));
                }
            }
        }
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

    /// Offers words from the list that hold the held letter.
    fn words_line(&mut self, canvas: &mut Canvas, cx: &mut PlaceCx<'_>, words: &SpaceToolWords) {
        self.finish(cx);
        let Some(held) = held(canvas) else { return };
        let doc = Rc::clone(&cx.view.doc);
        let Some(c) = doc.order.entry(&held.name).and_then(|e| e.code).and_then(char::from_u32) else { return };
        let found = self.words.holding(cx, c.encode_utf8(&mut [0; 4]));
        let line = found.iter().take(OFFERED).map(String::as_str).collect::<Vec<_>>().join(" ");
        let items = doc.items(&line, MAX_TEXT);
        if items.is_empty() {
            return;
        }
        let hold = items.iter().position(|i| matches!(i, Item::Glyph { name, .. } if **name == *held.name));
        let name = fill(words.words_with.as_str(), "letter", &doc.show(&held.name));
        let text = canvas.like(items, cx);
        canvas.offer(Offer { by: "space", name, text, hold }, cx);
    }

    /// The numbers of a letter that one can type and that are of the kind of `like`, in the order one reads. A side that joins
    /// its neighbour has none, nor has a letter in which nothing is drawn, but for its width.
    fn numbers_of(&self, line: &Line, letter: &Letter, like: Typing, mono: bool) -> Vec<Typing> {
        let Some(weight) = line.view.weight().filter(|_| letter.missing.is_none()) else { return Vec::new() };
        let font = &line.view.doc.font;
        let kind = sides::kind(font, weight, &letter.name, letter.stands(), mono);
        let drawn = kind.takes(Side::Left);
        let mut both = [Side::Left, Side::Right];
        if letter.to_left {
            both.reverse();
        }
        let free = both.into_iter().filter(|side| drawn && !sides::joined(font, weight, &letter.name, letter.to_left, *side));
        match like {
            Typing::Width if kind.has_width() => vec![Typing::Width],
            Typing::Side(_) => free.map(Typing::Side).collect(),
            Typing::Level(_) if self.level.rooms(&line.view, letter).is_some() => free.map(Typing::Level).collect(),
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
                all.extend(self.numbers_of(line, letter, from, mono).into_iter().map(|what| ((l, i), what)));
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
            let name = Arc::clone(&cx.focus.glyph);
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
                let Some((at, letter, side)) = side_under(pointer, canvas) else { return };
                let Some(line) = laid.lines.get(at) else { return };
                let Some(spot) = line.spot(letter) else { return };
                self.side = side;
                // The drawing moves once its letter is held, so that a press that takes a letter never does more. A joined
                // side is moved on purpose only: with Alt, which means every weight.
                let every = pointer.mods.alt;
                let what = if on_side(pointer) {
                    moves(canvas, (at, letter, side), every).then_some(What::Side(side))
                } else {
                    on_drawing(pointer, canvas, every).then_some(What::Drawing)
                };
                canvas.hold(spot, cx);
                self.drag = what.map(|what| Drag { what, every, scale: line.scale * canvas.eye.zoom });
            }
            Phase::Drag if self.level.drag.is_some() => self.level.pull(pointer.at, canvas),
            Phase::Drag => {
                let Some(drag) = self.drag else { return };
                let sign = if drag.what == What::Side(Side::Left) { -1.0 } else { 1.0 };
                let delta = (f64::from(pointer.at.x - pointer.from.x) / drag.scale * sign).round();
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
                // The first click of a double one took the letter, whose small numbers are gone since.
                let [last, before] = self.on_number;
                match pointer.phase {
                    Phase::Click => last.into_iter().for_each(|what| self.type_into(what, canvas, cx)),
                    Phase::Double => last.or(before).into_iter().for_each(|what| self.type_into(what, canvas, cx)),
                    _ => self.on_number = [None; 2],
                }
            }
            Phase::Hover if self.level.under(pointer.at, canvas).is_some() => {}
            Phase::Hover => self.ghost = side_under(pointer, canvas).filter(|at| moves(canvas, *at, true)),
        }
    }

    fn cursor(&self, pointer: &Pointer, canvas: &Canvas) -> CursorIcon {
        if self.level.drag.is_some() || (self.drag.is_none() && self.level.under(pointer.at, canvas).is_some()) {
            return CursorIcon::ResizeVertical;
        }
        if self.drag.is_none() && self.low_at(pointer.at).is_some() {
            return CursorIcon::Text;
        }
        let over = || side_under(pointer, canvas).is_some_and(|at| moves(canvas, at, pointer.mods.alt));
        let drawing = self.drag.map_or_else(|| on_drawing(pointer, canvas, pointer.mods.alt), |drag| drag.what == What::Drawing);
        if drawing {
            CursorIcon::Move
        } else if self.drag.is_some() || (on_side(pointer) && over()) {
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
                let way = if press.key == Key::ArrowRight { 1.0 } else { -1.0 };
                let sign = if self.side == Side::Left { -1.0 } else { 1.0 };
                let [plain, shift, alt] = STEPS;
                let part = if press.mods.shift {
                    shift
                } else if press.mods.alt {
                    alt
                } else {
                    plain
                };
                if !self.refuses(What::Side(self.side), canvas, cx, &words) {
                    self.press_by(self.side, way * sign * units(part, cx.view.em()), canvas, cx, &words);
                }
            }
            Key::ArrowUp => self.next(-1, canvas, cx),
            Key::ArrowDown => self.next(1, canvas, cx),
            // A field that is typed into goes on by itself.
            Key::Tab if self.typing.is_some() => {}
            Key::Tab => {
                self.finish(cx);
                self.side = self.side.other();
            }
            Key::Equals => {
                self.finish(cx);
                self.typing = Some((Typing::Side(self.side), true));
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
        let before = std::mem::take(&mut self.taken);
        paint::numbers(self, ui, canvas, cx);
        // The small numbers around it are painted before these.
        if (self.numbers || self.level.on) && self.taken != before {
            ui.ctx().request_repaint();
        }
    }

    fn options(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        pane::options(self, ui, canvas, cx);
    }

    fn right(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        pane::page(self, ui, canvas, cx);
    }

    fn bring(&mut self, name: &Arc<str>, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        // Before anything is held the tool was just opened at a letter: a text that has it will do.
        if canvas.held_spot().is_none() && canvas.go(name, cx) {
            return;
        }
        self.line(name, canvas, cx);
    }

    fn keys(&self, ui: &Ui, _: &Canvas, cx: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<SpaceToolWords>();
        if self.typing.is_some() {
            return vec![Hint::new("Tab", words.key_number.as_str()), Hint::new("↑ ↓", "1"), Hint::new("Shift ↑ ↓", "10")];
        }
        let step = |by: usize| number(STEPS.get(by).map_or(1.0, |part| units(*part, cx.view.em())));
        vec![
            Hint::new("← →", words.key_move.as_str()),
            Hint::new("Tab", words.key_other.as_str()),
            Hint::new("↑ ↓", words.key_next.as_str()),
            Hint::new("=", words.key_follow.as_str()),
            Hint::new("Shift", step(1)),
            Hint::new("Alt", step(2)),
            Hint::new(CONTROL_ARROWS, words.key_left.as_str()),
            Hint::new(words.alt_drag.as_str(), words.every_weight.as_str()),
        ]
    }

    fn weight_note(&self, view: &View, canvas: &Canvas) -> String {
        let Some((_, letter)) = canvas.held().filter(|(_, l)| l.stands() && l.missing.is_none()) else { return String::new() };
        let drawn = view.get(&letter.name);
        format!("{}  {}", number(drawn.left().round()), number(drawn.right().round()))
    }

    fn weight_off(&self, view: &View, canvas: &Canvas) -> bool {
        let of = |(_, letter): (_, &Letter)| [Side::Left, Side::Right].into_iter().any(|side| self.off(&letter.name, view, side).is_some());
        canvas.held().is_some_and(of)
    }

    fn settle(&mut self) {
        self.change = None;
        self.drag = None;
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
        json!({ "words": self.words.choice(), "numbers": self.numbers, "between": self.between.save(), "level": self.level.save() })
    }

    fn restore(&mut self, state: &Value) {
        if let Some(list) = state.get("words").and_then(Value::as_str) {
            self.words.choose(list);
        }
        self.numbers = state.get("numbers").and_then(Value::as_bool).unwrap_or(false);
        self.between.restore(state.get("between"));
        self.level.restore(state.get("level"));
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
