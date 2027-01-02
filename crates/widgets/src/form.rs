//! The rows of a form: the name at the start in a column of its own, the field after it. A row allocates its full height at
//! once, because craft measures a section before it shows it.

use craft::ui::runtime::measure;
use egui::{Align, Color32, FontId, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{Heading, words};
use glyphcraft_kit::dialog::Labels;
use glyphcraft_kit::tongue::{Label, own};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Cx, Look, gap, icons, message, size};

/// The column of the names in a window. A panel has [`size::LABEL`], a dialog one as wide as its longest name ([`Labels`]).
pub const LABEL: f32 = 136.0;

/// A row one control high.
pub fn row<'l, R>(ui: &mut Ui, name: impl Into<Label<'l>>, add: impl FnOnce(&mut Ui) -> R) -> R {
    tall_row(ui, name, size::control(), add)
}

/// A row whose name has a picture before it.
pub fn signed_row<'l, R>(ui: &mut Ui, icon: &str, name: impl Into<Label<'l>>, add: impl FnOnce(&mut Ui) -> R) -> R {
    let name = name.into();
    let whole = Rect::from_min_size(way::next(ui), vec2(ui.available_width(), size::control()));
    let before = size::ICON + gap::s();
    // The column has room for the picture too before the row is laid out.
    column(ui, ui.available_width(), before + named(ui, &name));
    let out = tall_row(ui, own(""), size::control(), add);
    let row = Rect::from_min_size(whole.min, vec2(indent(ui) - gap::s(), size::control()));
    let (look, way) = (Look::of(ui), Way::of(whole));
    icons::paint(ui.painter(), way.pos(pos2(row.left() + size::ICON / 2.0, row.center().y)), icon, size::ICON, look.quiet);
    words(ui, way.rect(row.with_min_x(row.left() + before)), name, ink(ui));
    out
}

/// A row `height` high; its name stands beside the first line.
pub fn tall_row<'l, R>(ui: &mut Ui, name: impl Into<Label<'l>>, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let name = name.into();
    let width = ui.available_width();
    let align = if height > size::control() { Align::Min } else { Align::Center };
    ui.allocate_ui_with_layout(vec2(width, height), way::from_start(align), |ui| {
        ui.set_min_height(height);
        ui.spacing_mut().item_spacing.x = gap::s();
        let column = column(ui, width, named(ui, &name));
        if column > 0.0 {
            let (rect, response) = ui.allocate_exact_size(vec2(column, size::control()), Sense::hover());
            words(ui, rect, &name, ink(ui));
            response.on_hover_text(name.shown());
        }
        add(ui)
    })
    .inner
}

/// The list at the end of a dialog, and how high its rows are to be. The dialog opens high enough for all rows, up to the
/// height its `Room` allows, and then gives the list what is left of it; the list scrolls by itself, so that only the rows
/// that are seen are drawn. It has `count` rows at least `row` high, for `show_rows`. Those of a list that goes on are a
/// little higher, so that it ends in the middle of one and one sees that it does.
pub fn listing(ui: &Ui, row: f32, count: usize) -> (ScrollArea, f32) {
    listing_above(ui, 0.0, row, count)
}

/// The same for a list with something `foot` high under it, the distance to it included.
pub fn listing_above(ui: &Ui, foot: f32, row: f32, count: usize) -> (ScrollArea, f32) {
    let gap = ui.spacing().item_spacing.y;
    let room = if measure::active(ui.ctx()) {
        // One row stays free where there is none yet, so that the first one doesn't make the dialog jump.
        let all = (count.max(1) as f32 * (row + gap) - gap).ceil();
        all.min(ui.available_height() - foot).max(0.0)
    } else {
        listing_room(ui, foot)
    };
    (ScrollArea::vertical().auto_shrink(false).max_height(room), cut_in_the_middle(room, row, gap, count))
}

/// The height for contents that are `height` high and scroll in the end of a dialog: the dialog opens high enough for all of
/// them, up to the height its `Room` allows, and then gives them what is left of it.
pub fn room_for(ui: &Ui, height: f32) -> f32 {
    room_for_above(ui, 0.0, height)
}

/// The same with something `foot` high under them.
pub fn room_for_above(ui: &Ui, foot: f32, height: f32) -> f32 {
    if measure::active(ui.ctx()) { height.ceil().min(ui.available_height() - foot).max(0.0) } else { listing_room(ui, foot) }
}

/// The height for contents that are `height` high above something at least `foot` high: all of them, or what is left.
pub fn room_above(ui: &Ui, foot: f32, height: f32) -> f32 {
    let room = if measure::active(ui.ctx()) { ui.available_height() - foot } else { listing_room(ui, foot) };
    height.min(room).max(0.0)
}

/// The height of the list with something `foot` high under it; none while craft measures the dialog.
pub fn listing_room(ui: &Ui, foot: f32) -> f32 {
    let left = if measure::active(ui.ctx()) { 0.0 } else { ui.clip_rect().bottom() - ui.cursor().top() };
    (left.min(ui.available_height()) - foot).max(0.0)
}

/// The height of a row with which `room` ends in the middle of one, `gap` between them; `row` itself when all of them fit.
fn cut_in_the_middle(room: f32, row: f32, gap: f32, count: usize) -> f32 {
    let step = row + gap;
    // Room that is short by less than a point comes from rounding.
    if step <= 0.0 || count as f32 * step - gap <= room + 1.0 || room < step * 1.5 {
        return row;
    }
    room / ((room / step - 0.5).floor() + 0.5) - gap
}

/// A sentence, in English, under the field of the row above, in the color of a warning.
pub fn warn(ui: &mut Ui, sentence: &str) {
    note(ui, sentence, Look::of(ui).warn);
}

/// Why something can't be, in English as it was kept, across the whole width and in red.
pub fn refusal(ui: &mut Ui, why: &str) {
    message::under(ui, 0.0, why, Look::of(ui).bad);
}

/// A sentence, in English, under the field of the row above.
pub fn note(ui: &mut Ui, sentence: &str, color: egui::Color32) {
    let indent = indent(ui);
    message::under(ui, indent, sentence, color);
}

/// Why the font refused what was last entered in `field` with `Cx::enter`, under the field of the row above.
pub fn refused(ui: &mut Ui, cx: &Cx<'_>, field: &str) {
    let indent = indent(ui);
    message::refused(ui, cx, field, indent);
}

/// Where the fields of the rows begin.
fn indent(ui: &Ui) -> f32 {
    let column = column(ui, ui.available_width(), 0.0);
    if column > 0.0 { column + gap::s() } else { 0.0 }
}

/// How wide a name, as it shows, is.
fn named(ui: &Ui, name: &str) -> f32 {
    if name.is_empty() { 0.0 } else { ui.painter().layout_no_wrap(name.to_owned(), FontId::proportional(size::WORDS), ink(ui)).size().x.ceil() }
}

/// The width of the column of the names, without the distance to the fields, in a row `width` wide. That of a dialog gets wider for
/// a name `wide` points long; it is 0 while none of its rows has a name.
fn column(ui: &Ui, width: f32, wide: f32) -> f32 {
    let Some(labels) = Labels::of(ui.ctx()) else { return LABEL.min(width * 0.4) };
    let widest = labels.with(wide);
    if widest > 0.0 { (widest + gap::l() - gap::s()).min(width * 0.5) } else { 0.0 }
}

/// The color of the names: those of a dialog are read first, those of a window beside many others.
fn ink(ui: &Ui) -> Color32 {
    let look = Look::of(ui);
    if Labels::of(ui.ctx()).is_some() { look.text } else { look.quiet }
}

/// A section with a **+** at the end of its heading; `true` when it was pressed. `tip` names what it adds.
pub fn section_plus<'l>(ui: &mut Ui, heading: impl Into<Label<'l>>, tip: &'static str, add: impl FnMut(&mut Ui)) -> bool {
    let (heading, plus) = (heading.into(), [("plus", tip, true)]);
    Heading::new(&heading).buttons(&plus).show(ui, add).is_some()
}
