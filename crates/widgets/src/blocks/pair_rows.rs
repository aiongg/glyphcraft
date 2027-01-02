//! Kerning pairs one under the other: the two letters as they will stand, the names of both sides, and the value before and after.
//! With boxes to tick, ↑ and ↓ go through them and Space ticks; with ⌥ a click or Space ticks all of them, or none.

use egui::{Align2, FontId, Key, Rangef, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Face, fresh, words, words_in};
use glyphcraft_kit::{Look, gap, size, unsorted};

use super::pick_list::{BOX, tick};
use super::{Drawn, Paper, advance, before_after, letter_at, lines_seen, number, whole_rows, wide};
use crate::form::room_for;
use crate::kern_pairs;

/// How many rows a dialog opens with at most.
const SEEN: usize = 5;
/// How many rows Page Up and Page Down go.
const PAGE: usize = 5;
/// Where the letters stand in a row, as a part of its height.
const FOOT: f32 = 0.72;

/// One side of a pair: a glyph's name, or `@group`.
#[derive(Clone, Debug, Default)]
pub struct Side {
    pub name: String,
    /// The font has no such glyph any more: red and crossed out.
    pub gone: bool,
}

impl Side {
    pub fn new(name: impl Into<String>) -> Side {
        Side { name: name.into(), gone: false }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Kern {
    At(f64),
    /// What it was, and what it becomes.
    To(f64, f64),
}

#[derive(Clone, Debug)]
pub struct PairRow {
    /// The letters it is shown with, in the order they are read.
    pub letters: [Option<String>; 2],
    /// The master they are drawn in.
    pub master: String,
    pub right_to_left: bool,
    /// The two sides, as the font has the pair.
    pub sides: [Side; 2],
    pub kern: Kern,
    /// The group whose value is the same.
    pub same_as: String,
    /// What stands in gray before the value, such as the name of a master.
    pub note: String,
}

/// What was ticked or unticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turned {
    One(usize),
    All,
}

pub struct PairRows<'a> {
    pairs: &'a [PairRow],
    ticks: Option<&'a dyn Fn(usize) -> bool>,
    named: bool,
    bare: bool,
    empty: &'a str,
    waiting: usize,
}

/// The room of the parts of all rows.
struct Columns {
    ticks: bool,
    named: bool,
    note: f32,
    value: f32,
}

impl<'a> PairRows<'a> {
    pub fn new(pairs: &'a [PairRow]) -> PairRows<'a> {
        PairRows { pairs, ticks: None, named: true, bare: false, empty: "", waiting: 1 }
    }

    /// A box to tick in each row; `ticked` says which are.
    pub fn ticks(self, ticked: &'a dyn Fn(usize) -> bool) -> PairRows<'a> {
        PairRows { ticks: Some(ticked), ..self }
    }

    /// Without the names of the sides.
    pub fn unnamed(self) -> PairRows<'a> {
        PairRows { named: false, ..self }
    }

    /// Without paper, for a question. Three rows are seen; the rest scrolls.
    pub fn bare(self) -> PairRows<'a> {
        PairRows { bare: true, ..self }
    }

    /// What stands on the paper while there are no pairs.
    pub fn empty(self, words: &'a str) -> PairRows<'a> {
        PairRows { empty: words, ..self }
    }

    /// The room is kept for so many rows while there are none yet.
    pub fn waiting(self, rows: usize) -> PairRows<'a> {
        PairRows { waiting: rows, ..self }
    }

    pub fn show(self, ui: &mut Ui, drawn: Option<Drawn<'_>>) -> Option<Turned> {
        let (row, count) = (size::glyph_row(), self.pairs.len());
        let pad = if self.bare { 0.0 } else { gap::xs() };
        let kept = if count == 0 { self.waiting } else { count };
        let rows = if self.bare { lines_seen(kept) } else { kept.clamp(1, SEEN) as f32 };
        let room = room_for(ui, rows * row + 2.0 * pad);
        let height = if self.bare { room.min(rows * row) } else { whole_rows(room, pad, row) };
        let any = |has: fn(&PairRow) -> bool| self.pairs.iter().any(has);
        let columns = Columns {
            ticks: self.ticks.is_some(),
            named: self.named,
            note: if any(|pair| !pair.note.is_empty() || !pair.same_as.is_empty()) { size::LABEL } else { 0.0 },
            value: if any(|pair| matches!(pair.kern, Kern::To(..))) { size::NUMBERS } else { size::CODE },
        };
        let step = self.ticks.is_none().then_some(row);
        let mut paper = Paper { name: "pairs", height, total: count as f32 * row + 2.0 * pad, step, bare: self.bare, ..Paper::default() };
        let id = paper.stop(ui);
        let kept = id.with("in hand");
        let has = self.ticks.is_some() && ui.memory(|memory| memory.has_focus(id));
        let mut hand = ui.data(|data| data.get_temp::<usize>(kept)).unwrap_or(0).min(count.saturating_sub(1));
        let mut turned = None;
        if has && fresh(ui) && count > 0 {
            let before = hand;
            let (space, all) = ui.input(|input| {
                let pressed = |key: Key| input.num_presses(key);
                hand = hand.saturating_add(pressed(Key::ArrowDown) + PAGE * pressed(Key::PageDown));
                hand = hand.saturating_sub(pressed(Key::ArrowUp) + PAGE * pressed(Key::PageUp)).min(count - 1);
                if input.key_pressed(Key::Home) {
                    hand = 0;
                }
                if input.key_pressed(Key::End) {
                    hand = count - 1;
                }
                (input.key_pressed(Key::Space), input.modifiers.alt)
            });
            if hand != before {
                let top = hand as f32 * row;
                paper.reveal = Some(Rangef::new(top, top + row + 2.0 * pad));
            }
            turned = space.then_some(if all { Turned::All } else { Turned::One(hand) });
        }
        let keys = paper.show(ui, |ui, all, seen| {
            if count == 0 {
                let middle = Rect::from_min_size(all.min, vec2(all.width(), height - 2.0));
                words_in(ui, middle, unsorted(self.empty), FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::CENTER_CENTER);
                return;
            }
            let first = ((seen.min - pad) / row).floor().max(0.0) as usize;
            let last = (((seen.max - pad) / row).ceil().max(0.0) as usize).min(count);
            for at in first..last {
                let Some(pair) = self.pairs.get(at) else { continue };
                let place = Rect::from_min_size(pos2(all.left() + pad, all.top() + pad + at as f32 * row), vec2(all.width() - 2.0 * pad, row));
                let ticked = self.ticks.map(|ticked| ticked(at));
                let response = ui.interact(place, id.with(at), if ticked.is_some() { Sense::CLICK } else { Sense::HOVER });
                response.widget_info(|| {
                    let said = said(pair);
                    match ticked {
                        Some(on) => WidgetInfo::selected(Role::CheckBox, true, on, said),
                        None => WidgetInfo::labeled(Role::ListItem, true, said),
                    }
                });
                if has && at == hand {
                    ui.painter().rect_filled(place, size::RADIUS, Look::of(ui).chosen);
                } else if ticked.is_some() && response.hovered() {
                    ui.painter().rect_filled(place, size::RADIUS, Look::of(ui).hover);
                }
                let cut = draw(ui, place, pair, &columns, ticked, drawn);
                if response.clicked() && fresh(ui) {
                    hand = at;
                    turned = Some(if ui.input(|input| input.modifiers.alt) { Turned::All } else { Turned::One(at) });
                }
                if cut {
                    response.on_hover_text(names(pair));
                }
            }
        });
        if turned.is_some() && !has {
            keys.take(ui, false);
        }
        if fresh(ui) {
            ui.data_mut(|data| data.insert_temp(kept, hand));
        }
        if turned.is_some() {
            // The number on the button was drawn before.
            ui.ctx().request_repaint();
        }
        turned
    }
}

fn names(pair: &PairRow) -> String {
    let [left, right] = &pair.sides;
    let mut said = format!("{}  {}", left.name, right.name);
    if !pair.same_as.is_empty() {
        said.push_str(&format!(" = {}", pair.same_as));
    }
    if !pair.note.is_empty() {
        said.push_str(&format!("\n{}", pair.note));
    }
    said
}

fn said(pair: &PairRow) -> String {
    match pair.kern {
        Kern::At(value) => format!("{} {}", names(pair), number(value)),
        Kern::To(was, then) => format!("{} {} → {}", names(pair), number(was), number(then)),
    }
}

/// One row; `true` when a name had to be cut.
fn draw(ui: &Ui, place: Rect, pair: &PairRow, columns: &Columns, ticked: Option<bool>, drawn: Option<Drawn<'_>>) -> bool {
    let look = Look::of(ui);
    let mut rest = place.shrink2(vec2(gap::s(), 0.0));
    if let Some(on) = ticked.filter(|_| columns.ticks) {
        tick(ui, Rect::from_center_size(pos2(rest.left() + BOX / 2.0, rest.center().y), vec2(BOX, BOX)), on, false);
        rest.min.x += BOX + gap::m();
    }
    let (was, then) = match pair.kern {
        Kern::At(value) => (None, value),
        Kern::To(was, then) => (Some(was), then),
    };
    if let Some(drawn) = drawn {
        let master = if pair.master.is_empty() { drawn.master } else { &pair.master };
        let room = rest.with_max_x(rest.left() + size::PAIR);
        // A row without names says what it is about also where the letters can't be drawn.
        if !picture(ui, room, pair, then, Drawn { master, ..drawn }) && !columns.named {
            words(ui, room, unsorted(&names(pair)), look.text);
        }
    }
    rest.min.x += size::PAIR + gap::m();
    before_after(ui, rest.with_min_x(rest.right() - columns.value), was, then);
    rest.max.x -= columns.value + gap::s();
    let mut cut = false;
    if columns.note > 0.0 {
        let own = rest.with_min_x(rest.right() - columns.note);
        rest.max.x = own.left() - gap::s();
        if pair.same_as.is_empty() {
            words_in(ui, own, unsorted(&pair.note), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
            cut |= wide(ui, &pair.note, Face::Plain, size::SMALL) > own.width();
        } else {
            words(ui, own, "=", look.quiet);
            let group = own.with_min_x(own.left() + wide(ui, "= ", Face::Plain, size::WORDS) + 1.0);
            kern_pairs::side(ui, group, &pair.same_as);
            cut |= wide(ui, &pair.same_as, Face::Plain, size::WORDS) > group.width();
        }
    }
    if !columns.named {
        return cut;
    }
    let half = ((rest.width() - gap::s()) / 2.0).max(0.0);
    for (at, side) in pair.sides.iter().enumerate() {
        let own = Rect::from_min_size(pos2(rest.left() + at as f32 * (half + gap::s()), rest.top()), vec2(half, rest.height()));
        let long = wide(ui, &side.name, Face::Plain, size::WORDS);
        if side.gone {
            words(ui, own, unsorted(&side.name), look.bad);
            ui.painter().hline(own.left()..=own.left() + long.min(half), own.center().y, Stroke::new(1.0, look.bad));
        } else {
            kern_pairs::side(ui, own, &side.name);
        }
        cut |= long > half;
    }
    cut
}

/// The two letters from the left of `room` on with `value` between them; `false`, and nothing, when the font lacks one of them.
fn picture(ui: &Ui, room: Rect, pair: &PairRow, value: f64, drawn: Drawn<'_>) -> bool {
    let [first, second] = &pair.letters;
    let (left, right) = if pair.right_to_left { (second, first) } else { (first, second) };
    let (Some(left), Some(right)) = (left.as_deref(), right.as_deref()) else { return false };
    let (Some(one), Some(other)) = (advance(drawn, left), advance(drawn, right)) else { return false };
    let upm = f32::from(drawn.doc.font.units_per_em.max(1));
    let em = size::LETTER_ROW.min(room.width() * upm / (one + value + other).max(1.0) as f32);
    let painter = ui.painter().with_clip_rect(room.expand2(vec2(gap::xs(), 0.0)).intersect(ui.clip_rect()));
    let foot = room.top() + room.height() * FOOT;
    letter_at(&painter, drawn, left, pos2(room.left(), foot), em, Look::of(ui).ink);
    letter_at(&painter, drawn, right, pos2(room.left() + (one + value) as f32 * em / upm, foot), em, Look::of(ui).ink);
    true
}
