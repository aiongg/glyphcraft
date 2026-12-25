//! The parts every panel, popover and dialog of the window is made of. What a panel needs is here; one that is missing is
//! added here and not beside.
//!
//! | Module | Holds |
//! |---|---|
//! | [`frame`] | the body with its bottom row, sections, what is selected, a bar over a panel, the row of tabs outside the dock |
//! | [`form`] | where fields stand: rows with words before them, two fields and a slot, three fields, position and size |
//! | [`number`] | the field for a number, and the slider with its field and reset |
//! | [`choose`] | list, text with choices, segments, switch, check, chips, color labels, reference point |
//! | [`press`] | the button that is an icon, the one with words, and the menu one of them opens |
//! | [`rows`] | rows of a list, rows of the tree of layers, the strip of glyphs, what an empty list shows |
//! | [`popover`] | a popover, a list with search in one, the body and the bottom row of a dialog |
//!
//! Rules all of them keep:
//!
//! - A control takes the `Rect` it fills, from [`form`], and gives back what the hand did. It changes nothing itself.
//! - A number that is dragged gives a [`Turn`]; [`follow`] makes one undo step of it.
//! - `None` as a value: the things selected differ. The control shows "–", and what is entered goes to all of them.
//! - `off` draws a control at 38 % and lets nobody press it.
//! - The name of a control is its tooltip and what tests and assistive technology find it by. With a key it is
//!   `("Remove Overlap", "Ctrl Shift O")`; keys are written as in [`super::controls::shortcut`].
//! - A `Rect` that goes in or comes out is where the thing stands. Inside, a control counts from the left and turns what it
//!   draws by [`super::way::Way`], so that it also stands right in a window that reads from the right.
//! - Every size is in [`crate::places::tokens::part`], every color in [`Look`].

pub mod choose;
pub mod features;
pub mod form;
pub mod frame;
pub mod number;
pub mod popover;
pub mod press;
pub mod rows;
#[cfg(test)]
mod tests;

pub use choose::{
    Choice, List, Segment, Tag, Text, check, check_at, check_box, check_in_row, chips, labels, reference, segments, swatch, switch, switch_noted,
    switch_off_for, tags,
};
pub use features::{Feature, FeatureWords, feature_chips, short_name};
pub use form::{Position, linked, long, long_row, one, pair, position, row, sides, three};
pub use frame::{
    HeadIcon, Kind, Section, banner, body, body_and_foot, flow, fold_of, fold_picked, fold_rows, fold_tabs, foot, tabs, tabs_over, what,
};
pub use number::{Number, Slider};
pub use popover::{DialogPress, FindPick, dialog, dialog_foot, dialog_room, find_list, in_dialog_room, open, popover, shut};
pub use press::{Button, IconButton, MenuRow, Reach, buttons, context_menu, menu};
pub use rows::{Edge, LayerRow, LayerTurn, Row, RowTurn, Strip, StripPick, drop_zone, empty, list, long_list, over_list};

use craft::ui::runtime::commands::CommandRef;
use egui::{Color32, Response, Ui, UiBuilder};

use super::controls::shortcut;
use super::field::Typed;
use super::way::Way;
use crate::places::PlaceCx;
use crate::places::tokens::{Look, part};

/// What the hand does on a control that changes a `T`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Turn<T> {
    /// A drag begins.
    Begin,
    /// It is at this value now.
    To(T),
    /// The button came up at this value.
    Done(T),
    /// One step without a drag: typed, stepped by an arrow, or picked.
    Put(T),
    /// The drag was given up.
    Back,
}

impl<T> Turn<T> {
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Turn<U> {
        match self {
            Turn::Begin => Turn::Begin,
            Turn::To(v) => Turn::To(f(v)),
            Turn::Done(v) => Turn::Done(f(v)),
            Turn::Put(v) => Turn::Put(f(v)),
            Turn::Back => Turn::Back,
        }
    }
}

/// Carries out `turn` as one undo step called `label`: `command` states the whole change for a value.
pub fn follow<T>(cx: &mut PlaceCx<'_>, label: &str, turn: Turn<T>, command: impl Fn(T) -> CommandRef) {
    match turn {
        Turn::Begin => cx.begin(label),
        Turn::To(to) => cx.preview(command(to)),
        Turn::Done(to) => {
            cx.preview(command(to));
            cx.commit();
        }
        Turn::Put(to) => cx.edit(command(to)),
        Turn::Back => cx.cancel(),
    }
}

/// What stands where the things selected differ.
pub const MIXED: &str = "–";

/// `colour`, or what is left of it while the control is off.
fn faded(colour: Color32, off: bool) -> Color32 {
    if off { colour.gamma_multiply(part::OFF) } else { colour }
}

/// Draws `add` with ids of its own under `salt`, for controls that are given their room. Unlike `push_id` it takes no place in
/// the flow of `ui`, so what shows only under the pointer moves nothing.
pub fn salted<R>(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Ui) -> R) -> R {
    let room = ui.max_rect();
    add(&mut ui.new_child(UiBuilder::new().max_rect(room).id_salt(salt)))
}

/// The tooltip of a control: its name and its key.
fn tip(ui: &Ui, response: Response, name: &str, key: &str) -> Response {
    if name.is_empty() {
        response
    } else if key.is_empty() {
        response.on_hover_text(name)
    } else {
        response.on_hover_text(format!("{name}  {}", shortcut(ui.ctx(), key)))
    }
}

/// Passes a field may take to get the keyboard before it is at rest again.
const PATIENCE: u64 = 8;
/// The edge of a field that has the keyboard. What stands in a field keeps clear of it.
const HELD_EDGE: f32 = 2.0;

/// craft's field, shown by `show`, in the room `rect` of a field here: its own frame is out of sight, and its text begins at
/// `left`. Both are counted from the left and turned by `way`.
fn bare_field(ui: &mut Ui, way: Way, rect: egui::Rect, left: f32, id: egui::Id, show: impl FnOnce(&mut Ui, egui::Rect) -> Typed) -> Typed {
    let (mut clip, mut at) = (rect.shrink(HELD_EDGE), rect.expand(1.0));
    at.min.x = left - part::field_room();
    clip.min.x = clip.min.x.max(at.min.x + HELD_EDGE + 1.0);
    super::part(ui, way.rect(clip), id, egui::Layout::default(), |ui| show(ui, way.rect(at)))
}

/// The ground and the edge of a field in `rect`: the edge is the accent while the field has the keyboard, red while what is
/// in it is wrong.
fn field_frame(ui: &Ui, rect: egui::Rect, (hovered, held, bad, off): (bool, bool, bool, bool)) {
    let look = Look::of(ui);
    let (wide, colour) = match (bad, held, hovered && !off) {
        (true, ..) => (1.0, look.bad),
        (_, true, _) => (HELD_EDGE, look.hold),
        (.., true) => (1.0, look.track),
        _ => (1.0, look.edge),
    };
    let edge = egui::Stroke::new(wide, faded(colour, off));
    ui.painter().rect(rect, look.radius_chip, faded(look.paper, off), edge, egui::StrokeKind::Inside);
}
