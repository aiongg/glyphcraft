//! Where the fields of a panel stand. Each function takes its row from the flow of `ui` and gives the rooms in it.

use egui::{Align2, Id, Rect, Ui, pos2, vec2};

use super::super::icon::{self, Icon};
use super::super::text::{lay, say, write_line};
use super::super::way::Way;
use crate::places::tokens::{Look, font, part};

/// The widths of the words before the fields of a panel: what the last pass had, and what this one has so far. All fields
/// of the panel begin after the widest, in every section.
#[derive(Clone, Copy, Debug, Default)]
struct Words {
    last: f32,
    now: f32,
    most: f32,
}

/// Where the id of the panel is kept whose form is drawn.
fn current() -> Id {
    Id::unique("places.panel.form")
}

/// Draws `add` as one form: the words before its fields share a column at most `most` wide. A popover in a panel is a form
/// of its own.
pub(super) fn of<R>(ui: &mut Ui, id: Id, most: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let id = id.with("places.panel.words");
    let before = ui.data_mut(|d| {
        let last = d.get_temp::<Words>(id).map_or(0.0, |words| words.now);
        d.insert_temp(id, Words { last, now: 0.0, most });
        let before = d.get_temp::<Id>(current());
        d.insert_temp(current(), id);
        before
    });
    let out = add(ui);
    let words = ui.data_mut(|d| {
        match before {
            Some(before) => {
                d.insert_temp(current(), before);
            }
            None => {
                d.remove::<Id>(current());
            }
        }
        d.get_temp::<Words>(id).unwrap_or_default()
    });
    if words.now > 0.0 && (words.now - words.last).abs() > 0.5 {
        ui.ctx().request_repaint();
    }
    out
}

/// How wide the column of the words is, with `own` among them.
fn column(ui: &Ui, own: f32) -> f32 {
    ui.data_mut(|d| {
        let Some(id) = d.get_temp::<Id>(current()) else { return own.min(part::WORDS) };
        let mut words = d.get_temp::<Words>(id).unwrap_or(Words { most: part::WORDS, ..Words::default() });
        words.now = words.now.max(own.min(words.most));
        d.insert_temp(id, words);
        if words.last > 0.0 { words.last.max(own.min(words.most)) } else { words.now }
    })
}

/// A row for one control over the whole width.
pub fn one(ui: &mut Ui) -> Rect {
    ui.allocate_space(vec2(ui.available_width(), part::field())).1
}

/// A row for a field of `lines` lines over the whole width ([`super::Text::lines`]).
pub fn long(ui: &mut Ui, lines: usize) -> Rect {
    ui.allocate_space(vec2(ui.available_width(), part::long(lines))).1
}

/// [`long`] with `words` before the field, beside its first line. Gives the room of the field.
pub fn long_row(ui: &mut Ui, words: &str, lines: usize) -> Rect {
    let first = row(ui, words);
    let high = part::long(lines);
    ui.allocate_space(vec2(ui.available_width(), (high - first.height() - ui.spacing().item_spacing.y).max(0.0)));
    Rect::from_min_size(first.min, vec2(first.width(), high.max(first.height())))
}

/// A row with `words` before its control. Gives the room of the control.
pub fn row(ui: &mut Ui, words: &str) -> Rect {
    let rect = one(ui);
    let look = &Look::of(ui);
    let own = lay(ui.painter(), words, font(part::TEXT), look.quiet).size().x.ceil();
    let wide = column(ui, own).min(rect.width() / 2.0);
    let way = Way::of(rect);
    let before = way.rect(Rect::from_min_size(rect.min, vec2(wide, rect.height())));
    if write_line(ui, before.left_center(), words, font(part::TEXT), look.quiet, wide) {
        super::super::controls::tip(ui, ("form.words", words), before, words);
    }
    way.rect(Rect::from_min_max(pos2(rect.left() + wide + part::AFTER_WORDS, rect.top()), rect.max))
}

/// Two fields side by side, and the slot at the end of the row for one icon (link, lock, reset, delete), which is at the
/// same place in every panel. In the order one reads: from the right the first field is the right one. For two fields that are
/// the left and the right of a glyph there is [`sides`].
pub fn pair(ui: &mut Ui) -> ([Rect; 2], Rect) {
    let rect = one(ui);
    let end = rect.right() + part::OUT;
    let slot = Rect::from_center_size(pos2(end - part::slot() / 2.0, rect.center().y), vec2(part::slot(), part::slot()));
    let half = ((slot.left() - part::M - rect.left() - part::M) / 2.0).max(0.0);
    let first = Rect::from_min_size(rect.min, vec2(half, rect.height()));
    let way = Way::of(rect);
    ([first, first.translate(vec2(half + part::M, 0.0))].map(|field| way.rect(field)), way.rect(slot))
}

/// [`pair`] for what is at the left and at the right of a glyph: the first field is the left one in every language.
pub fn sides(ui: &mut Ui) -> ([Rect; 2], Rect) {
    let ([first, second], slot) = pair(ui);
    (if first.left() > second.left() { [second, first] } else { [first, second] }, slot)
}

/// Three fields side by side, in the order one reads.
pub fn three(ui: &mut Ui) -> [Rect; 3] {
    let rect = one(ui);
    let third = ((rect.width() - 2.0 * part::M) / 3.0).max(0.0);
    let first = Rect::from_min_size(rect.min, vec2(third, rect.height()));
    let way = Way::of(rect);
    [0.0, 1.0, 2.0].map(|nth| way.rect(first.translate(vec2(nth * (third + part::M), 0.0))))
}

/// The rooms of the block Position: the reference point, X and Y, W and H, and the link of W with H.
#[derive(Clone, Copy, Debug)]
pub struct Position {
    pub reference: Rect,
    pub x: Rect,
    pub y: Rect,
    pub w: Rect,
    pub h: Rect,
    pub link: Rect,
}

/// The block with the reference point and four fields.
pub fn position(ui: &mut Ui) -> Position {
    let high = part::field() * 2.0 + part::S;
    let rect = ui.allocate_space(vec2(ui.available_width(), high)).1;
    let reference = Rect::from_min_size(rect.min, vec2(part::REFERENCE.min(high), high));
    let end = rect.right() + part::OUT;
    let link = Rect::from_center_size(pos2(end - part::slot() / 2.0, rect.center().y), vec2(part::slot(), part::slot()));
    let left = reference.right() + part::M;
    let half = ((link.left() - part::M - left - part::M) / 2.0).max(0.0);
    let x = Rect::from_min_size(pos2(left, rect.top()), vec2(half, part::field()));
    let across = vec2(half + part::M, 0.0);
    let down = vec2(0.0, part::field() + part::S);
    let [reference, x, y, w, h, link] =
        [reference, x, x.translate(down), x.translate(across), x.translate(across + down), link].map(|at| Way::of(rect).rect(at));
    Position { reference, x, y, w, h, link }
}

/// Says under the field in `field` what its value comes from: a chain and `= a`. Takes a row of the flow; call it once for
/// all fields of the row above it.
pub fn linked(ui: &mut Ui, fields: &[(Rect, &str)]) {
    let row = ui.allocate_space(vec2(ui.available_width(), part::L + part::XS)).1;
    let look = &Look::of(ui);
    for (field, from) in fields {
        let way = Way::of(*field);
        let sign = Rect::from_center_size(pos2(field.left() + part::S + part::L / 2.0, row.center().y), vec2(part::L, part::L));
        icon::paint(ui.painter(), way.rect(sign), Icon::Chain, part::L, look.hold);
        let (at, anchor) = (way.pos(pos2(sign.right() + part::XS, row.center().y)), way.anchor(Align2::LEFT_CENTER));
        say(ui, at, anchor, &format!("= {from}"), font(part::TEXT), look.hold);
    }
}
