//! What opens over the window: a popover, a list with search in one, and the body and the bottom row of a dialog.

use craft::ui::contract::{Bind, LeastWidth, Props as _, ShowContainer as _, Sizing};
use craft::ui::layout_components::Stack;
use craft::ui::popover::Popover;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::windows::WindowHost;
use egui::{Id, Key, Modifiers, Rect, Response, ScrollArea, Ui, pos2, vec2};

use super::super::field::{end_typing, find as search};
use super::super::way::Way;
use super::{Button, form, list};
use crate::app::appearance::in_window;
use crate::dialogs::windows;
use crate::places::tokens::{Look, part};

/// Where it is kept whether the popover of `opener` is open.
fn open_key(opener: &Response) -> Id {
    opener.id.with("panel.popover")
}

/// Opens the popover of `opener` without a press on it, before [`popover`] is called.
pub fn open(ui: &Ui, opener: &Response) {
    ui.data_mut(|d| d.insert_temp(open_key(opener), true));
}

/// Closes the popover of `opener`, after something in it was picked.
pub fn shut(ui: &Ui, opener: &Response) {
    ui.data_mut(|d| d.remove::<bool>(open_key(opener)));
}

/// The popover called `name` that a press on `opener` opens and closes, `width` points wide inside. Call it in every pass
/// the opener shows. Gives what `add` gave, `None` while it is closed. Escape and a press elsewhere close it; [`shut`] does
/// after a pick. `add` may run twice in a pass, so act on what it gave and not in it.
pub fn popover<R>(ui: &mut Ui, opener: &Response, name: &str, width: f32, add: impl FnMut(&mut Ui) -> R) -> Option<R> {
    hung(ui, opener, name, width, false, add)
}

/// [`popover`]. One that `covers` slides over its opener where the window has no room for it below or above.
fn hung<R>(ui: &mut Ui, opener: &Response, name: &str, width: f32, covers: bool, mut add: impl FnMut(&mut Ui) -> R) -> Option<R> {
    // A dialog measures its body with a run of its own, in which the press on the opener would count a second time.
    if ui.is_sizing_pass() {
        return None;
    }
    let key = open_key(opener);
    let was = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    let mut open = was != opener.clicked();
    // Escape is the open popover's, whatever has the keyboard: passed on, it would also close the glyph on the canvas. A
    // field one types in hears it first.
    let escape = |ui: &Ui| ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    if open && !WindowHost::of(ui.ctx()).typing() && escape(ui) {
        open = false;
    }
    let shows = open;
    // The rows stand in a body of this width: in one as wide as its content a field is as wide as its text, not as its frame.
    let wide = Sizing::RoleWidth(LeastWidth::Points(width.round() as u16));
    let out = if open {
        let popover = Popover::new(name.to_string(), Bind::bound(&mut open)).opened_by(opener).overlay(|overlay| {
            let place = overlay.place.clone();
            if covers { overlay.place(place.covering_anchor()) } else { overlay }
        });
        in_window(ui, opener.id.with("popover"), |ui| {
            popover.show(ui, |ui, _| {
                Stack::new()
                    .sizing(wide)
                    .show(ui, |ui, _| {
                        ui.set_width(width);
                        form::of(ui, key, part::WORDS, |ui| {
                            ui.spacing_mut().item_spacing = vec2(part::M, part::S);
                            add(ui)
                        })
                    })
                    .inner
            })
        })
        .inner
        .flatten()
    } else {
        None
    };
    if shows && !open {
        escape(ui);
    }
    // `add` may have closed it by `shut`.
    ui.data_mut(|d| {
        if !open {
            d.remove::<bool>(key);
        } else if !was || d.get_temp::<bool>(key).is_some() {
            d.insert_temp(key, true);
        }
    });
    out
}

/// What was picked in a [`find_list`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindPick<R> {
    Row(R),
    /// The button under the list, with what stands in the search: a name for something new.
    Foot(String),
}

/// A popover with a search and a list. `rows` draws the rows for what is searched, with [`super::Row::plain`], and gives the
/// one that was picked; `find` names the search, `foot` the button under the list. A pick closes it.
pub fn find_list<R>(
    ui: &mut Ui,
    opener: &Response,
    name: &str,
    find: &str,
    rows: impl FnMut(&mut Ui, &str) -> Option<R>,
    foot: Option<&str>,
) -> Option<FindPick<R>> {
    find_list_at(ui, opener, name, find, rows, foot, None)
}

/// The least rows of a [`find_list`] that show, in however low a window.
const LEAST_ROWS: f32 = 3.0;

/// How high the rows of a [`find_list`] opened in `ui` may be, with a button under them or without. It stays inside the main
/// window and inside a dialog that waits for an answer, however low that is; from any other window it reaches out.
pub(super) fn find_height(ui: &Ui, foot: bool) -> f32 {
    if windows::is_apart(ui) && !windows::modal_open(ui.ctx()) {
        return part::FIND_HEIGHT;
    }
    let env = Env::of(ui);
    let space = &env.tokens.space;
    let fields = if foot { 2.0 } else { 1.0 };
    let around = 2.0 * (space.inset.screen + space.pad.regular + 1.0) + fields * (part::field() + part::S);
    (ui.ctx().content_rect().height() - around).max(LEAST_ROWS * part::row()).min(part::FIND_HEIGHT)
}

/// [`find_list`] that stands `from` points down its rows in this pass, wherever it was scrolled to.
pub(super) fn find_list_at<R>(
    ui: &mut Ui,
    opener: &Response,
    name: &str,
    find: &str,
    mut rows: impl FnMut(&mut Ui, &str) -> Option<R>,
    foot: Option<&str>,
    from: Option<f32>,
) -> Option<FindPick<R>> {
    if ui.is_sizing_pass() {
        return None;
    }
    let high = find_height(ui, foot.is_some());
    let key = open_key(opener).with("find");
    // What is searched, and whether the field had the keyboard since it opened.
    let (mut text, mut held) = ui.data(|d| d.get_temp::<(String, bool)>(key)).unwrap_or_default();
    let shown = hung(ui, opener, name, part::POPOVER, true, |ui| {
        let rect = super::one(ui);
        let typed = search(ui, rect, key.with("field"), find, &mut text, !held);
        held |= typed.has_focus;
        super::super::bare_scroll(ui);
        let scroll = ScrollArea::vertical().id_salt(super::super::scroll_id(ui, key.with("rows"))).max_height(high).auto_shrink([false, true]);
        let scroll = match from {
            Some(from) => scroll.vertical_scroll_offset(from),
            None => scroll,
        };
        let picked = scroll.show(ui, |ui| list(ui, |ui| rows(ui, &text))).inner;
        let made = foot.is_some_and(|words| {
            let rect = super::one(ui);
            Button::new(words).show(ui, rect).clicked()
        });
        picked.map(FindPick::Row).or_else(|| made.then(|| FindPick::Foot(text.trim().to_string())))
    });
    let is_open = shown.is_some();
    let pick = shown.flatten();
    if pick.is_some() {
        shut(ui, opener);
        end_typing(ui.ctx());
    }
    ui.data_mut(|d| {
        if is_open && pick.is_none() {
            d.insert_temp(key, (text, held));
        } else {
            d.remove::<(String, bool)>(key);
        }
    });
    pick
}

/// Where the room of the dialog that is drawn is kept while it is.
fn dialog_room_key() -> Id {
    Id::unique("panel.dialog.room")
}

/// Where the height is kept that the body of the dialog that is drawn lacks.
fn dialog_lacks_key() -> Id {
    Id::unique("panel.dialog.lacks")
}

/// Draws a dialog with `add`, whose window has `high` points for [`dialog`] and [`dialog_foot`] together; `None`: as much as
/// they take. With less than that the body scrolls, and the buttons stay in sight. Gives also how much of the body does not
/// show.
pub fn in_dialog_room<R>(ui: &mut Ui, high: Option<f32>, add: impl FnOnce(&mut Ui) -> R) -> (R, f32) {
    let room = high.filter(|high| high.is_finite()).map(|high| (high - part::dialog_foot()).max(part::DIALOG_LEAST));
    ui.data_mut(|d| match room {
        Some(room) => {
            d.insert_temp(dialog_room_key(), room);
        }
        None => d.remove::<f32>(dialog_room_key()),
    });
    let out = add(ui);
    let lacks = ui.data_mut(|d| {
        d.remove::<f32>(dialog_room_key());
        d.remove_temp::<f32>(dialog_lacks_key())
    });
    (out, lacks.unwrap_or(0.0))
}

/// The height the window of the dialog that is drawn has for what stands over the buttons; `None`: as much as it takes.
pub fn dialog_room(ui: &Ui) -> Option<f32> {
    ui.data(|d| d.get_temp(dialog_room_key()))
}

/// The body of a dialog: a form whose words may be longer than in a panel, between the margins of a dialog. It scrolls where
/// its window has less room ([`in_dialog_room`]).
pub fn dialog<R>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Ui) -> R) -> R {
    let id = ui.scope_id().with(("panel.dialog", id));
    let side = part::DIALOG_SIDE as i8;
    let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(side, part::L as i8));
    let show = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing = vec2(part::M, part::S);
        add(ui)
    };
    // The height it took last. The scroll area is there in every pass, or the fields would get other ids as the window
    // gets smaller, and lose the keyboard.
    let took = ui.data(|d| d.get_temp::<f32>(id));
    let room = dialog_room(ui).filter(|room| took.is_some_and(|took| took > room + 1.0));
    let ground = ui.visuals().extreme_bg_color;
    super::super::bare_scroll(ui);
    let body = |ui: &mut Ui| {
        ui.visuals_mut().extreme_bg_color = ground;
        frame.show(ui, |ui| form::of(ui, id, part::DIALOG_WORDS, show)).inner
    };
    let scroll = ScrollArea::vertical()
        .id_salt(super::super::scroll_id(ui, id.with("scroll")))
        .max_height(room.unwrap_or(f32::INFINITY))
        .auto_shrink([false, true]);
    let shown = scroll.show(ui, body);
    ui.visuals_mut().extreme_bg_color = ground;
    ui.data_mut(|d| {
        d.insert_temp(id, shown.content_size.y);
        d.insert_temp(dialog_lacks_key(), (shown.content_size.y - shown.inner_rect.height()).max(0.0));
    });
    shown.inner
}

/// What was pressed in the bottom row of a dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogPress {
    /// The button at the left.
    Other,
    Cancel,
    /// The one that does what the dialog is for.
    Main,
}

/// The bottom row of a dialog: `other` where one begins to read, `cancel` and `main` at the other end.
pub fn dialog_foot(ui: &mut Ui, other: Option<Button<'_>>, cancel: Button<'_>, main: Button<'_>) -> Option<DialogPress> {
    let look = &Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), part::dialog_foot())).1;
    ui.painter().hline(rect.x_range(), rect.top() + 0.5, look.rule());
    let line = Rect::from_center_size(rect.center(), vec2((rect.width() - 2.0 * part::DIALOG_SIDE).max(0.0), part::field()));
    let mut pressed = None;
    let (way, mut right) = (Way::of(line), line.right());
    for (button, what) in [(main.main(), DialogPress::Main), (cancel, DialogPress::Cancel)] {
        let at = Rect::from_min_max(pos2((right - button.width(ui)).max(line.left()), line.top()), pos2(right, line.bottom()));
        right = at.left() - part::M;
        if button.show(ui, way.rect(at)).clicked() {
            pressed = Some(what);
        }
    }
    if let Some(other) = other {
        let wide = other.width(ui).min((right - line.left()).max(0.0));
        if other.show(ui, way.rect(Rect::from_min_size(line.min, vec2(wide, line.height())))).clicked() {
            pressed = Some(DialogPress::Other);
        }
    }
    pressed
}
