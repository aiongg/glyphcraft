//! The names that fit at the cursor of the code, in a list under the cursor. Up and Down move in it, Tab, Return and a
//! click take one, Esc closes it. Return is not taken while the word at the cursor is a whole name: it starts a line.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use craft::keymap::{Chord, Key as Pressed};
use craft::ui::runtime::keys;
use egui::text::CCursor;
use egui::{Align2, FontId, Id, Order, Rect, Response, Sense, TextStyle, Ui, pos2, vec2};
use glyphcraft_kit::{Cx, Look, Value, gap, json, size};

use crate::features::Key;

/// The most names seen at once, and the width of the list.
const ROWS: usize = 8;
const WIDE: f32 = 220.0;

#[derive(Clone)]
struct Names {
    /// The code and the byte of the cursor they were asked for.
    text: String,
    caret: usize,
    /// The bytes a name takes the place of.
    replace: Range<usize>,
    names: Vec<String>,
}

impl Names {
    /// Whether what is typed is one of the names already.
    fn whole(&self) -> bool {
        self.text.get(self.replace.start..self.caret).is_some_and(|word| self.names.iter().any(|name| name == word))
    }
}

/// A name that was taken: the bytes it stands in place of, and itself.
pub struct Taken {
    pub replace: Range<usize>,
    pub name: String,
    /// It was clicked: the field has to get the cursor back.
    pub clicked: bool,
}

#[derive(Default)]
pub struct Suggest {
    /// Where the engine puts its answer.
    answer: Rc<RefCell<Option<Names>>>,
    open: Option<Names>,
    at: usize,
    /// Where the list is, to see a click on it.
    place: Option<Rect>,
}

impl Suggest {
    pub fn close(&mut self) {
        self.open = None;
        self.place = None;
        self.answer.borrow_mut().take();
    }

    /// Asks the engine for the names that fit at the byte `caret`.
    pub fn ask(&mut self, cx: &Cx<'_>, ctx: &egui::Context, key: &Key, text: &str, caret: usize) {
        let answer = Rc::clone(&self.answer);
        let params = key.with(&[("code", json!(text)), ("position", json!(caret))]);
        let (text, ctx) = (text.to_owned(), ctx.clone());
        cx.look(move |session, _, _| {
            let reply = session.query("font.features.complete", &params).ok()?;
            let list = reply.get("completions")?.as_array()?;
            let names: Vec<String> = list.iter().filter_map(|name| name.get("label").and_then(Value::as_str).map(str::to_owned)).collect();
            let place = |at: usize| list.first()?.get("replace")?.get(at)?.as_u64().and_then(|at| usize::try_from(at).ok());
            let replace = place(0).zip(place(1)).map_or(caret..caret, |(from, to)| from..to);
            *answer.borrow_mut() = Some(Names { text, caret, replace, names });
            ctx.request_repaint();
            None
        });
    }

    /// Takes the keys of the list, before the field's own. `caret` is the byte of the cursor, `None` without one.
    pub fn keys(&mut self, ui: &Ui, field: Id, text: &str, caret: Option<usize>) -> Option<Taken> {
        if let Some(names) = self.answer.borrow_mut().take() {
            self.at = 0;
            self.open = (!names.names.is_empty()).then_some(names);
        }
        let pointer_on_it = ui.input(|input| input.pointer.latest_pos()).zip(self.place).is_some_and(|(at, place)| place.contains(at));
        let stays = self.open.as_ref().is_some_and(|open| open.text == text && (caret == Some(open.caret) || pointer_on_it));
        if !stays {
            // An answer for what is typed now may still come.
            self.open = None;
            self.place = None;
            return None;
        }
        let open = self.open.as_ref()?;
        let count = open.names.len();
        let mut chords = vec![Chord::plain(Pressed::Down), Chord::plain(Pressed::Up), Chord::plain(Pressed::Escape), Chord::plain(Pressed::Tab)];
        if !open.whole() {
            chords.push(Chord::plain(Pressed::Enter));
        }
        let ctx = ui.ctx();
        chords.iter().for_each(|chord| keys::claim(ctx, field, *chord));
        match chords.iter().position(|chord| keys::take_claimed(ctx, field, *chord))? {
            0 => self.at = self.at.saturating_add(1).checked_rem(count).unwrap_or(0),
            1 => self.at = self.at.checked_sub(1).unwrap_or(count.saturating_sub(1)),
            2 => self.close(),
            _ => return self.take(self.at, false),
        }
        ctx.request_repaint();
        None
    }

    fn take(&mut self, at: usize, clicked: bool) -> Option<Taken> {
        let open = self.open.take()?;
        self.place = None;
        Some(Taken { replace: open.replace, name: open.names.get(at)?.clone(), clicked })
    }

    /// Draws the list under the cursor, over it where there is no room under it.
    pub fn show(&mut self, ui: &Ui, field: &Response, cursor: Rect) -> Option<Taken> {
        let open = self.open.as_ref()?;
        let look = Look::of(ui);
        let font: FontId = TextStyle::Monospace.resolve(ui.style());
        let seen = open.names.len().min(ROWS);
        let first = self.at.saturating_add(1).saturating_sub(seen);
        let high = seen as f32 * size::control() + 2.0 * gap::xs();
        let screen = ui.ctx().content_rect();
        let under = cursor.bottom() + 2.0;
        let top = if under + high > screen.bottom() { cursor.top() - 2.0 - high } else { under };
        let left = cursor.left().min(screen.right() - WIDE).max(screen.left());
        let mut chosen = None;
        let shown = egui::Area::new(field.id.with("names")).order(Order::Foreground).fixed_pos(pos2(left, top)).show(ui.ctx(), |ui| {
            let (place, _) = ui.allocate_exact_size(vec2(WIDE, high), Sense::hover());
            ui.painter().rect(place, size::RADIUS_MENU, look.paper, look.rule(), egui::StrokeKind::Inside);
            for (row, (at, name)) in open.names.iter().enumerate().skip(first).take(seen).enumerate() {
                let inside = place.shrink(gap::xs());
                let line =
                    Rect::from_min_size(pos2(inside.left(), inside.top() + row as f32 * size::control()), vec2(inside.width(), size::control()));
                let response = ui.interact(line, field.id.with(("name", at)), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if at == self.at || response.hovered() {
                    ui.painter().rect_filled(line, size::RADIUS, if at == self.at { look.soft } else { look.hover });
                }
                let words = ui.painter().with_clip_rect(line);
                words.text(line.left_center() + vec2(gap::s(), 0.0), Align2::LEFT_CENTER, name, font.clone(), look.text);
                if response.clicked() {
                    chosen = Some(at);
                }
            }
            place
        });
        self.place = Some(shown.inner);
        chosen.and_then(|at| self.take(at, true))
    }

    /// The cursor's box in the laid out code.
    pub fn cursor(pos: egui::Pos2, galley: &egui::Galley, letters: usize) -> Rect {
        galley.pos_from_cursor(CCursor::new(letters)).translate(pos.to_vec2())
    }
}
