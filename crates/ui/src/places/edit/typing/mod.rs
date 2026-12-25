//! Text: typing in any line, the caret and the selection. With no line in use, what one types begins a new one. Enter breaks a
//! line in two, Backspace at its beginning joins it to the one over it. Alt with an arrow kerns the pair at the caret, which
//! the Kerning tool does ([`super::kern::caret`]).

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use craft::keymap::{Chord, Key as CKey, Mods};
use craft::ui::runtime::env::Env;
use egui::{CursorIcon, Key, Painter, Rect, Stroke, Ui};
use glyphcraft_textlayout::Item;

use super::hit::Hit;
use super::lay::Line;
use super::texts::{LEADS, MAX_LINE, SIZES, Spot, Text, TextId, spell};
use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords, bar};
use crate::places::kit::Icon;
use crate::places::kit::panel::{IconButton, Number, Segment};
use crate::places::properties::Thing;
use crate::places::shared::doc::Doc;
use crate::places::shared::turned;
use crate::places::tokens::Look;
use crate::places::{PlaceCx, Press};

craft::ui::words! {
    pub struct TextBarWords {
        size: "glyphcraftTextBar.size" = "Size";
        lead: "glyphcraftTextBar.lineSpacing" = "Line spacing";
        left_to_right: "glyphcraftTextBar.leftToRight" = "Left to right";
        right_to_left: "glyphcraftTextBar.rightToLeft" = "Right to left";
        top_to_bottom: "glyphcraftTextBar.topToBottom" = "Top to bottom";
        add_line: "glyphcraftTextBar.addLine" = "Add Line";
    }
}

pub const DEF: ToolDef = ToolDef {
    id: "typing",
    buttons: &[Button::new("text", Icon::Type, Key::T, |ui| Env::of(ui).words::<EditWords>().text.as_str().to_string())],
    make: || Box::new(Typing::default()),
};

const ALT_SHIFT: Mods = Mods { shift: true, ..Mods::ALT };
const CMD_SHIFT: Mods = Mods { shift: true, ..Mods::CMD };
/// The kerning commands' keys: Ctrl and Cmd are two on the Mac and one elsewhere.
const CMD_ALT: Mods = Mods { alt: true, ..Mods::CMD };
const CTRL_ALT: Mods = Mods { alt: true, ..Mods::CTRL };
const CMD_ALT_SHIFT: Mods = Mods { shift: true, ..CMD_ALT };
const CTRL_ALT_SHIFT: Mods = Mods { shift: true, ..CTRL_ALT };

/// What moves the caret or kerns there and has a command elsewhere, for spacing or for the letter shown. Cmd+Down is not
/// among them: it has a row in a menu, which would do nothing.
const CARET_KEYS: &[Chord] = &[
    Chord::new(Mods::SHIFT, CKey::Home),
    Chord::new(Mods::SHIFT, CKey::End),
    Chord::new(Mods::CMD, CKey::Home),
    Chord::new(Mods::CMD, CKey::End),
    Chord::new(Mods::CMD, CKey::Left),
    Chord::new(Mods::CMD, CKey::Right),
    Chord::new(CMD_SHIFT, CKey::Home),
    Chord::new(CMD_SHIFT, CKey::End),
    Chord::new(CMD_SHIFT, CKey::Left),
    Chord::new(CMD_SHIFT, CKey::Right),
    Chord::new(Mods::ALT, CKey::Left),
    Chord::new(Mods::ALT, CKey::Right),
    Chord::new(ALT_SHIFT, CKey::Left),
    Chord::new(ALT_SHIFT, CKey::Right),
    Chord::new(CMD_ALT, CKey::Left),
    Chord::new(CMD_ALT, CKey::Right),
    Chord::new(CMD_ALT, CKey::Home),
    Chord::new(CMD_ALT, CKey::End),
    Chord::new(CTRL_ALT, CKey::Left),
    Chord::new(CTRL_ALT, CKey::Right),
    Chord::new(CMD_ALT_SHIFT, CKey::Left),
    Chord::new(CMD_ALT_SHIFT, CKey::Right),
    Chord::new(CMD_ALT_SHIFT, CKey::Home),
    Chord::new(CMD_ALT_SHIFT, CKey::End),
    Chord::new(CTRL_ALT_SHIFT, CKey::Left),
    Chord::new(CTRL_ALT_SHIFT, CKey::Right),
    // Duplicate Line, which the place does.
    Chord::new(Mods::CMD, CKey::D),
];

/// Most letters that one paste puts in.
const PASTE: usize = 10_000;

/// The Text tool. The caret and the selection are those of the text ([`Text::items`]); the held letter follows them.
#[derive(Default)]
struct Typing {
    /// The text and the place where a drag that selects began.
    anchor: Option<(TextId, usize)>,
    /// The caret and the state of the texts when the caret was last seen to be in view.
    seen: Option<Seen>,
}

/// A text, its caret and the state of what stands in the texts ([`super::texts::Stack::rewritten`]).
pub(super) type Seen = (TextId, usize, u64);

pub(super) fn caret_now(canvas: &Canvas) -> Option<Seen> {
    in_use(canvas).map(|text| (text.id, text.items.cursor(), canvas.stack.rewritten()))
}

/// The text with the caret.
fn in_use(canvas: &Canvas) -> Option<&Text> {
    canvas.stack.get(canvas.in_use()?)
}

fn here(canvas: &Canvas) -> Option<TextId> {
    canvas.in_use()
}

/// Puts the caret into a text, with the selection from `anchor`, and holds the letter beside it.
pub(super) fn put(canvas: &mut Canvas, cx: &mut PlaceCx<'_>, id: TextId, anchor: usize, caret: usize) {
    canvas.stack.caret(id, anchor, caret);
    follow(canvas, cx, id);
}

/// Holds the letter before the caret, else the one after it: the letter that opens when one goes on to draw.
fn follow(canvas: &mut Canvas, cx: &mut PlaceCx<'_>, id: TextId) {
    let Some(text) = canvas.stack.get(id) else { return };
    let caret = text.items.cursor();
    let start = text.rows().get(text.row_of(caret)).map_or(0, |row| row.start);
    let item = if caret > start { caret - 1 } else { caret };
    canvas.hold(Spot { text: id, item, nth: 0 }, cx);
}

/// What typed or pasted characters become.
fn items(doc: &Doc, text: &str) -> Vec<Item> {
    let item = |c: char| match c {
        '\n' => Some(Item::LineBreak),
        '\t' => doc.letter(' ').map(|name| Item::Glyph { name: Arc::clone(name), typed: Some(' ') }),
        c if c.is_control() => None,
        c => Some(match doc.letter(c) {
            Some(name) => Item::Glyph { name: Arc::clone(name), typed: Some(c) },
            None => Item::Missing(c),
        }),
    };
    text.chars().take(PASTE).filter_map(item).collect()
}

/// Breaks every line that is longer than a line can be, at its last space within reach.
pub(super) fn wrap(text: &mut Text) {
    let caret = text.items.cursor();
    while let Some(long) = text.rows().into_iter().find(|row| row.len() > MAX_LINE) {
        let room = text.items.items().get(long.start..long.start + MAX_LINE).unwrap_or_default();
        let space = room.iter().rposition(|item| matches!(item, Item::Glyph { typed: Some(' '), .. } | Item::Missing(' ')));
        let (cut, gone) = space.filter(|at| *at > 0).map_or((long.start + MAX_LINE, 0), |at| (long.start + at, 1));
        if !text.replace(cut..cut + gone, vec![Item::LineBreak]) {
            break;
        }
    }
    let caret = caret.min(text.items.len());
    text.items.set_cursor(caret);
}

/// Puts `new` in the place of the selection of the text with the caret; with `forward` set and nothing new, takes out
/// the selection or the item beside the caret.
fn write(canvas: &mut Canvas, cx: &mut PlaceCx<'_>, new: Vec<Item>, forward: Option<bool>) {
    let Some(id) = here(canvas) else { return };
    let Some(text) = canvas.stack.get(id) else { return };
    let (caret, mut range, len) = (text.items.cursor(), text.items.selection(), text.items.len());
    if range.is_empty() {
        range = match forward {
            Some(true) => caret..(caret + 1).min(len),
            Some(false) => caret.saturating_sub(1)..caret,
            None => caret..caret,
        };
    }
    if range.is_empty() && new.is_empty() {
        return;
    }
    canvas.write(id, cx, |text| {
        if text.replace(range, new) {
            wrap(text);
        }
    });
    follow(canvas, cx, id);
}

/// As [`write`] for letters with line breaks: each begins a line of its own, as Enter does, and all of it is one step.
fn write_lines(canvas: &mut Canvas, cx: &mut PlaceCx<'_>, new: Vec<Item>) {
    let Some((id, from)) = in_use(canvas).map(|text| (text.id, text.items.selection().start)) else { return };
    let least = from + new.len();
    canvas.stack.rest();
    write(canvas, cx, new, None);
    // Where the canvas has no room for so many letters nothing was written.
    let to = canvas.stack.get(id).map(|text| text.items.cursor()).filter(|to| *to >= least);
    if let Some(last) = to.and_then(|to| canvas.part_text(id, from..to, cx)) {
        follow(canvas, cx, last);
    }
    canvas.stack.rest();
}

/// The letters the selection of a text covers, or the word around a caret place.
fn word(text: &Text, at: usize) -> Range<usize> {
    let all = text.items.items();
    let parts = |item: &Item| matches!(item, Item::LineBreak | Item::Missing(' ') | Item::Glyph { typed: Some(' '), .. });
    let from = all.get(..at.min(all.len())).unwrap_or_default().iter().rposition(parts).map_or(0, |i| i + 1);
    let to = all.get(from..).unwrap_or_default().iter().position(parts).map_or(all.len(), |i| from + i);
    from..to
}

/// The line the caret of a text stands in, by its place in the layout.
pub(super) fn caret_line(canvas: &Canvas, id: TextId, caret: usize) -> Option<usize> {
    canvas.laid.lines.iter().position(|l| l.text == id && l.items.start <= caret && caret <= l.items.end)
}

/// The caret place on the line under or over the one with the caret that is nearest to where the caret is now. With `stay`
/// set it is one of the same text, as a selection ends where its text does.
fn down(canvas: &Canvas, id: TextId, caret: usize, down: bool, stay: bool) -> (TextId, usize) {
    let lines = &canvas.laid.lines;
    let now = caret_line(canvas, id, caret);
    let other = now.and_then(|i| if down { i.checked_add(1) } else { i.checked_sub(1) });
    let other = other.and_then(|i| lines.get(i)).filter(|l| !stay || l.text == id);
    match (now.and_then(|i| lines.get(i)), other) {
        (Some(now), Some(to)) => {
            let x = now.left + now.caret_x(caret) * now.scale;
            (to.text, to.caret_at((x - to.left) / to.scale))
        }
        (Some(now), None) => (id, if down { now.items.end } else { now.items.start }),
        _ => (id, caret),
    }
}

/// Starts a line under the others, or goes to the last one when nothing is written in it. `false` when the canvas is full.
pub(super) fn start(canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
    let empty = canvas.stack.mine().last().filter(|text| text.items.is_empty()).map(|text| text.id);
    let id = match empty {
        Some(id) => Some(id),
        None => canvas.new_text(cx),
    };
    if let Some(id) = id {
        put(canvas, cx, id, 0, 0);
    }
    id.is_some()
}

/// Sees to it that there is a line to write in: the words a font is shown with give way to what is typed, and with no line
/// in use a new one begins.
fn own(canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let used = here(canvas);
    let shown = canvas.stack.mine().first().filter(|text| !canvas.stack.made() && used.is_none_or(|id| id == text.id));
    let shown = shown.map(|text| (text.id, text.items.len()));
    if let Some((id, len)) = shown {
        put(canvas, cx, id, 0, len);
    } else if used.is_none() {
        start(canvas, cx);
    }
}

impl Tool for Typing {
    fn take(&mut self, _: &'static str, canvas: &mut Canvas, _: &mut PlaceCx<'_>) {
        // The caret goes after the letter that is held.
        if let Some(spot) = canvas.held_spot().filter(|_| canvas.held().is_some()) {
            let at = canvas.stack.get(spot.text).map_or(0, |text| (spot.item + 1).min(text.items.len()));
            canvas.stack.caret(spot.text, at, at);
        }
        // Choosing the tool moves nothing.
        self.seen = caret_now(canvas);
    }

    /// Size, line spacing and direction of the line with the caret, and a new line.
    fn options(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<TextBarWords>();
        let id = here(canvas);
        let (size, lead, rtl) = in_use(canvas).map_or((None, None, None), |text| (Some(text.size), Some(text.lead), text.rtl));
        let share = |v: f32| f64::from(v) * 100.0;
        let field = Number::new(words.size.as_str(), size.map(f64::from)).icon(Icon::Size).unit("pt").off(id.is_none());
        let field = field.range(f64::from(*SIZES.start())..=f64::from(*SIZES.end()));
        let turn = bar::number(ui, field.common(&[24.0, 36.0, 48.0, 72.0, 96.0, 128.0, 200.0]), 96.0);
        let size_at = cx.slot.with("text bar size");
        let new_size = turn.and_then(|turn| turned::value(ui, size_at, size.map_or(0.0, f64::from), turn));
        let field = Number::new(words.lead.as_str(), lead.map(share)).icon(Icon::LineSpacing).unit("%").decimals(0).off(id.is_none());
        let field = field.range(share(*LEADS.start())..=share(*LEADS.end()));
        let turn = bar::number(ui, field.common(&[100.0, 120.0, 150.0, 200.0]), 90.0);
        let lead_at = cx.slot.with("text bar line spacing");
        let new_lead = turn.and_then(|turn| turned::value(ui, lead_at, lead.map_or(0.0, share), turn));
        if let (Some(id), Some(size), Some(lead)) = (id, size, lead)
            && (new_size.is_some() || new_lead.is_some())
        {
            let lead = new_lead.map_or(lead, |v| v as f32 / 100.0);
            canvas.measure(id, new_size.map_or(size, |v| v as f32), lead, cx);
        }
        bar::line(ui);
        // Without a direction of its own a line goes the way its letters do.
        let now = rtl.or_else(|| canvas.laid.lines.iter().find(|line| Some(line.text) == id).map(|line| line.to_left));
        let ways = [
            Segment::icon(Some(false), Icon::LeftToRight, words.left_to_right.as_str()).off(id.is_none()),
            Segment::icon(Some(true), Icon::RightToLeft, words.right_to_left.as_str()).off(id.is_none()),
            // Lines of the canvas lie.
            Segment::icon(None, Icon::TopToBottom, words.top_to_bottom.as_str()).off(true),
        ];
        if let (Some(id), Some(Some(to))) = (id, bar::icons(ui, now.map(Some), &ways)) {
            canvas.adopt(id, cx);
            canvas.look(id, |text| text.rtl = Some(to));
        }
        bar::line(ui);
        if bar::icon(ui, IconButton::new(Icon::LineAdd, words.add_line.as_str()).key("Enter")) && !start(canvas, cx) {
            cx.say(Env::of(ui).words::<EditWords>().full.as_str());
        }
    }

    fn thing(&self, canvas: &Canvas) -> Option<Thing> {
        here(canvas).map(Thing::Line)
    }

    fn letters(&self, canvas: &Canvas) -> Option<(TextId, Range<usize>)> {
        in_use(canvas).map(|text| (text.id, text.items.selection()))
    }

    fn takes_letters(&self) -> bool {
        true
    }

    /// The view goes with the caret where keys and typing take it, but for a view command that came after them
    /// ([`Canvas::carry_out`]). Another size or weight leaves the caret where it is on the screen ([`Canvas::look`]).
    fn pass(&mut self, ui: &Ui, canvas: &mut Canvas, _: &mut PlaceCx<'_>) {
        let now = caret_now(canvas);
        if now == self.seen {
            return;
        }
        let framed = canvas.framed.is_some() && canvas.framed == now;
        if framed || now.is_none_or(|(id, caret, _)| canvas.reveal_caret(id, caret)) {
            self.seen = now;
        } else {
            ui.ctx().request_repaint();
        }
    }

    fn leave(&mut self, canvas: &mut Canvas, _: &mut PlaceCx<'_>) {
        self.anchor = None;
        canvas.stack.rest();
    }

    fn types(&self) -> bool {
        true
    }

    fn claims(&self) -> &'static [Chord] {
        CARET_KEYS
    }

    fn select_all(&mut self, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let Some((id, len)) = in_use(canvas).map(|text| (text.id, text.items.len())) else { return false };
        put(canvas, cx, id, 0, len);
        true
    }

    fn pointer(&mut self, _: &Ui, pointer: &Pointer, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        // What is under the pointer now: during a drag the hit is what was pressed.
        let now = Hit::of(&canvas.laid, &canvas.eye, pointer.at);
        let line_of = |canvas: &Canvas, hit: &Hit| canvas.laid.lines.get(hit.line).map(|l: &Line| l.text);
        match pointer.phase {
            Phase::Press => {
                self.anchor = None;
                let Some(hit) = &pointer.hit else {
                    // A press on a label is the label's.
                    if canvas.is_beside(pointer.at) {
                        canvas.stack.rest();
                        canvas.deselect(cx);
                    }
                    return;
                };
                let Some(id) = line_of(canvas, hit) else { return };
                let kept = canvas.stack.get(id).filter(|_| pointer.mods.shift && here(canvas) == Some(id)).map(|text| {
                    let selection = text.items.selection();
                    if hit.caret < selection.start { selection.end } else { selection.start }
                });
                let anchor = kept.unwrap_or(hit.caret);
                self.anchor = Some((id, anchor));
                put(canvas, cx, id, anchor, hit.caret);
            }
            Phase::Drag | Phase::Drop => {
                if let (Some((id, anchor)), Some(hit)) = (self.anchor, now)
                    && line_of(canvas, &hit) == Some(id)
                {
                    put(canvas, cx, id, anchor, hit.caret);
                }
            }
            Phase::Double => {
                if let Some(hit) = &pointer.hit
                    && let Some(id) = line_of(canvas, hit)
                    && let Some(range) = canvas.stack.get(id).map(|text| word(text, hit.caret))
                {
                    put(canvas, cx, id, range.start, range.end);
                }
            }
            Phase::Hover | Phase::Click => return,
        }
        // Where one points is in view.
        self.seen = caret_now(canvas);
    }

    fn cursor(&self, _: &Pointer, _: &Canvas) -> CursorIcon {
        CursorIcon::Text
    }

    fn typed(&mut self, text: &str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        own(canvas, cx);
        let new = items(&cx.view.doc, &text.replace("\r\n", "\n").replace('\r', "\n"));
        if new.contains(&Item::LineBreak) {
            write_lines(canvas, cx, new);
        } else if !new.is_empty() {
            write(canvas, cx, new, None);
        }
    }

    /// The letter goes to the caret, in the place of what is selected.
    fn pick(&mut self, name: &Arc<str>, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        own(canvas, cx);
        let new = vec![super::item(&cx.view.doc, name)];
        write(canvas, cx, new, None);
    }

    fn copy(&mut self, cut: bool, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> Option<String> {
        let text = in_use(canvas)?;
        let range = text.items.selection();
        if range.is_empty() {
            return None;
        }
        let doc = Rc::clone(&cx.view.doc);
        let chosen = text.items.items().get(range).unwrap_or_default();
        // A glyph that stands for a character is copied as that character, also when it was chosen by name.
        let chosen: Vec<Item> = chosen
            .iter()
            .map(|item| match item {
                Item::Glyph { name, typed: None } => {
                    let code = doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
                    Item::Glyph { name: Arc::clone(name), typed: code.filter(|c| doc.letter(*c) == Some(name)) }
                }
                other => other.clone(),
            })
            .collect();
        if cut {
            write(canvas, cx, Vec::new(), Some(false));
        }
        Some(spell(&chosen))
    }

    fn key(&mut self, ui: &Ui, press: Press, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let mods = press.mods;
        let chord = mods.command || mods.ctrl;
        // Cmd with an arrow goes to the end of the line on a Mac, Ctrl by a word elsewhere; with Home and End both go to
        // the ends of the text.
        let mac = ui.ctx().os().is_mac();
        let far = mods.command && matches!(press.key, Key::ArrowLeft | Key::ArrowRight | Key::Home | Key::End);
        if press.key == Key::Escape {
            return false;
        }
        // The arrows with Alt are keys of the kerning ([`super::kern::caret`]), also where they have none to change.
        if mods.alt && matches!(press.key, Key::ArrowLeft | Key::ArrowRight) {
            return true;
        }
        let Some(id) = here(canvas) else { return !chord };
        let Some(text) = canvas.stack.get(id) else { return !chord };
        let (caret, selection, len) = (text.items.cursor(), text.items.selection(), text.items.len());
        if chord && !far {
            return press.key == Key::A && self.select_all(canvas, cx);
        }
        let row = text.rows().get(text.row_of(caret)).cloned().unwrap_or(0..len);
        let other = if caret == selection.start { selection.end } else { selection.start };
        let line = caret_line(canvas, id, caret).and_then(|i| canvas.laid.lines.get(i));
        let to_left = line.is_some_and(|l| l.to_left);
        if matches!(press.key, Key::ArrowUp | Key::ArrowDown) {
            let (text, to) = down(canvas, id, caret, press.key == Key::ArrowDown, mods.shift);
            put(canvas, cx, text, if mods.shift { other } else { to }, to);
            return true;
        }
        let to = match press.key {
            Key::ArrowLeft | Key::ArrowRight => {
                let forward = (press.key == Key::ArrowRight) != to_left;
                // Past the end of a line the caret goes on in the next one.
                let ends = if forward { caret == len } else { caret == 0 };
                if ends && selection.is_empty() && !mods.shift && !(far && mac) {
                    let next = canvas.stack.beside(id, if forward { 1 } else { -1 });
                    if let Some((next, to)) = next.map(|text| (text.id, if forward { 0 } else { text.items.len() })) {
                        put(canvas, cx, next, to, to);
                    }
                    return true;
                }
                if far && mac {
                    Some(if forward { row.end } else { row.start })
                } else if far {
                    let range = word(text, if forward { (caret + 1).min(len) } else { caret.saturating_sub(1) });
                    Some(if forward { range.end.max(caret + 1).min(len) } else { range.start.min(caret.saturating_sub(1)) })
                } else if !mods.shift && !selection.is_empty() {
                    Some(if forward { selection.end } else { selection.start })
                } else if forward {
                    Some((caret + 1).min(len))
                } else {
                    Some(caret.saturating_sub(1))
                }
            }
            Key::Home => Some(if far { 0 } else { row.start }),
            Key::End => Some(if far { len } else { row.end }),
            _ => None,
        };
        if let Some(to) = to {
            put(canvas, cx, id, if mods.shift { other } else { to }, to);
            return true;
        }
        match press.key {
            Key::Backspace if len == 0 && canvas.stack.beside(id, -1).is_none() => {
                // An empty first line goes, and the caret to the one under it.
                if canvas.stack.beside(id, 1).is_some() {
                    canvas.remove_text(id, cx);
                    if let Some(next) = here(canvas) {
                        put(canvas, cx, next, 0, 0);
                    }
                }
            }
            Key::Backspace if caret == 0 && selection.is_empty() => {
                if let Some((over, to)) = canvas.join_text(id, cx) {
                    put(canvas, cx, over, to, to);
                }
            }
            Key::Delete if caret == len && selection.is_empty() => {
                let next = canvas.stack.beside(id, 1).map(|text| text.id);
                if let Some((over, to)) = next.and_then(|next| canvas.join_text(next, cx)) {
                    put(canvas, cx, over, to, to);
                }
            }
            Key::Backspace => write(canvas, cx, Vec::new(), Some(false)),
            Key::Delete => write(canvas, cx, Vec::new(), Some(true)),
            Key::Enter => match canvas.split_text(id, cx) {
                Some(new) => put(canvas, cx, new, 0, 0),
                None => cx.say(Env::of(ui).words::<EditWords>().full.as_str()),
            },
            _ => {}
        }
        true
    }

    fn under(&self, painter: &Painter, look: &Look, canvas: &Canvas) {
        let Some(text) = in_use(canvas) else { return };
        let range = text.items.selection();
        if range.is_empty() {
            return;
        }
        for line in canvas.laid.lines.get(canvas.laid.seen(&canvas.eye)).unwrap_or_default().iter().filter(|l| l.text == text.id) {
            let stage = canvas.eye.stage(line, 0.0);
            let y = |y: f64| canvas.eye.to_screen((0.0, y).into()).y;
            let covered = |l: &&super::lay::Letter| l.on.is_none() && l.items.start < range.end && l.items.end > range.start;
            for letter in line.letters.iter().filter(covered) {
                let (from, to) = (stage.point(letter.x, 0.0).x, stage.point(letter.x + letter.drawn.width, 0.0).x);
                painter.rect_filled(Rect::from_x_y_ranges(from..=to, y(line.top)..=y(line.bottom)), 0.0, look.soft);
            }
        }
    }

    fn over(&mut self, ui: &mut Ui, canvas: &mut Canvas, _: &mut PlaceCx<'_>) {
        let Some(text) = in_use(canvas) else { return };
        let caret = text.items.cursor();
        let Some(line) = caret_line(canvas, text.id, caret).and_then(|i| canvas.laid.lines.get(i)) else { return };
        let x = canvas.eye.stage(line, 0.0).point(line.caret_x(caret), 0.0).x;
        let y = |y: f64| canvas.eye.to_screen((0.0, y).into()).y;
        ui.painter().vline(x, y(line.top)..=y(line.bottom), Stroke::new(2.0, Look::of(ui).hold));
    }
}
