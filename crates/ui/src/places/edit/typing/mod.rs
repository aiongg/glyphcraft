//! Text: typing in any text, the caret and the selection, and starting another text with a click under the last one.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::Point;
use craft::ui::runtime::env::Env;
use egui::{CursorIcon, Key, Painter, Rect, Stroke, Ui};
use glyphcraft_textlayout::Item;

use super::hit::Hit;
use super::lay::Line;
use super::texts::{MAX_LINE, Spot, Text, TextId, spell};
use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords};
use crate::places::kit::{Hint, Icon};
use crate::places::shared::doc::Doc;
use crate::places::tokens::Look;
use crate::places::{PlaceCx, Press};

pub const DEF: ToolDef = ToolDef {
    id: "typing",
    buttons: &[Button::new("text", Icon::Type, Key::T, |ui| Env::of(ui).words::<EditWords>().text.as_str().to_string())],
    make: || Box::new(Typing::default()),
};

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

/// A text, its caret and the revision of the texts.
type Seen = (TextId, usize, u64);

fn caret_now(canvas: &Canvas) -> Option<Seen> {
    canvas.text().map(|text| (text.id, text.items.cursor(), canvas.stack.revision))
}

/// The text with the caret.
fn here(canvas: &Canvas) -> Option<TextId> {
    canvas.text().map(|text| text.id)
}

/// Puts the caret into a text, with the selection from `anchor`, and holds the letter beside it.
fn put(canvas: &mut Canvas, cx: &mut PlaceCx<'_>, id: TextId, anchor: usize, caret: usize) {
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

/// The letters the selection of a text covers, or the word around a caret place.
fn word(text: &Text, at: usize) -> Range<usize> {
    let all = text.items.items();
    let parts = |item: &Item| matches!(item, Item::LineBreak | Item::Missing(' ') | Item::Glyph { typed: Some(' '), .. });
    let from = all.get(..at.min(all.len())).unwrap_or_default().iter().rposition(parts).map_or(0, |i| i + 1);
    let to = all.get(from..).unwrap_or_default().iter().position(parts).map_or(all.len(), |i| from + i);
    from..to
}

/// The line the caret of a text stands in, by its place in the layout.
fn caret_line(canvas: &Canvas, id: TextId, caret: usize) -> Option<usize> {
    canvas.laid.lines.iter().position(|l| l.text == id && l.items.start <= caret && caret <= l.items.end)
}

/// The caret place on the line `by` lines further down that is nearest to where the caret is now.
fn down(canvas: &Canvas, id: TextId, caret: usize, down: bool) -> usize {
    let lines = &canvas.laid.lines;
    let now = caret_line(canvas, id, caret);
    let other = now.and_then(|i| if down { i.checked_add(1) } else { i.checked_sub(1) });
    let other = other.and_then(|i| lines.get(i)).filter(|l| l.text == id);
    match (now.and_then(|i| lines.get(i)), other) {
        (Some(now), Some(to)) => {
            let x = now.left + now.caret_x(caret) * now.scale;
            to.caret_at((x - to.left) / to.scale)
        }
        (Some(now), None) => {
            if down {
                now.items.end
            } else {
                now.items.start
            }
        }
        _ => caret,
    }
}

/// The point of the canvas under `at`, when it is below every text.
fn below(canvas: &Canvas, pointer: &Pointer) -> bool {
    let p: Point = canvas.eye.to_canvas(pointer.at);
    canvas.laid.blocks.last().is_none_or(|block| p.y >= block.bottom)
}

/// Starts a text under the others, or goes to the last one when nothing is written in it.
fn start(canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let empty = canvas.stack.mine().last().filter(|text| text.items.is_empty()).map(|text| text.id);
    let id = match empty {
        Some(id) => Some(id),
        None => canvas.new_text(cx),
    };
    if let Some(id) = id {
        put(canvas, cx, id, 0, 0);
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

    /// The view goes with the caret where keys and typing take it.
    fn pass(&mut self, ui: &Ui, canvas: &mut Canvas, _: &mut PlaceCx<'_>) {
        let now = caret_now(canvas);
        if now == self.seen {
            return;
        }
        if now.is_none_or(|(id, caret, _)| canvas.reveal_caret(id, caret)) {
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

    fn pointer(&mut self, _: &Ui, pointer: &Pointer, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        // What is under the pointer now: during a drag the hit is what was pressed.
        let now = Hit::of(&canvas.laid, &canvas.eye, pointer.at);
        let line_of = |canvas: &Canvas, hit: &Hit| canvas.laid.lines.get(hit.line).map(|l: &Line| l.text);
        match pointer.phase {
            Phase::Press => {
                self.anchor = None;
                let Some(hit) = &pointer.hit else {
                    if below(canvas, pointer) {
                        start(canvas, cx);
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
        if canvas.text().is_none() {
            start(canvas, cx);
        }
        let new = items(&cx.view.doc, text);
        if !new.is_empty() {
            write(canvas, cx, new, None);
        }
    }

    /// The letter goes to the caret, in the place of what is selected.
    fn pick(&mut self, name: &Arc<str>, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if canvas.text().is_none() {
            start(canvas, cx);
        }
        let new = vec![super::item(&cx.view.doc, name)];
        write(canvas, cx, new, None);
    }

    fn copy(&mut self, cut: bool, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> Option<String> {
        let text = canvas.text()?;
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

    fn key(&mut self, _: &Ui, press: Press, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let mods = press.mods;
        let chord = mods.command || mods.ctrl;
        if press.key == Key::Escape {
            return false;
        }
        let Some(id) = here(canvas) else { return !chord };
        let Some(text) = canvas.stack.get(id) else { return !chord };
        let (caret, selection, len) = (text.items.cursor(), text.items.selection(), text.items.len());
        if chord {
            if press.key == Key::A {
                put(canvas, cx, id, 0, len);
                return true;
            }
            return false;
        }
        let row = text.rows().get(text.row_of(caret)).cloned().unwrap_or(0..len);
        let other = if caret == selection.start { selection.end } else { selection.start };
        let line = caret_line(canvas, id, caret).and_then(|i| canvas.laid.lines.get(i));
        let to_left = line.is_some_and(|l| l.to_left);
        let to = match press.key {
            Key::ArrowLeft | Key::ArrowRight => {
                let forward = (press.key == Key::ArrowRight) != to_left;
                if mods.alt {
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
            Key::ArrowUp => Some(down(canvas, id, caret, false)),
            Key::ArrowDown => Some(down(canvas, id, caret, true)),
            Key::Home => Some(row.start),
            Key::End => Some(row.end),
            _ => None,
        };
        if let Some(to) = to {
            put(canvas, cx, id, if mods.shift { other } else { to }, to);
            return true;
        }
        match press.key {
            Key::Backspace => write(canvas, cx, Vec::new(), Some(false)),
            Key::Delete => write(canvas, cx, Vec::new(), Some(true)),
            Key::Enter => write(canvas, cx, vec![Item::LineBreak], None),
            _ => {}
        }
        true
    }

    fn under(&self, painter: &Painter, look: &Look, canvas: &Canvas) {
        let Some(text) = canvas.text() else { return };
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
        let Some(text) = canvas.text() else { return };
        let caret = text.items.cursor();
        let Some(line) = caret_line(canvas, text.id, caret).and_then(|i| canvas.laid.lines.get(i)) else { return };
        let x = canvas.eye.stage(line, 0.0).point(line.caret_x(caret), 0.0).x;
        let y = |y: f64| canvas.eye.to_screen((0.0, y).into()).y;
        ui.painter().vline(x, y(line.top)..=y(line.bottom), Stroke::new(2.0, Look::of(ui).hold));
    }

    fn keys(&self, ui: &Ui, _: &Canvas, _: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<EditWords>();
        vec![Hint::new("Enter", words.new_line.as_str()), Hint::new("Esc", words.select.as_str())]
    }
}
