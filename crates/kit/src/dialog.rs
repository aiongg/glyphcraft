//! What a dialog is asked for with, and the distances every dialog has. The shell draws them all in one frame: a part of the
//! list (`docs/window.md`) without asking, a dialog that a part opens by itself through [`Cx::dialog`](crate::Cx::dialog).

use egui::{Context, Id, Key, Ui};

use crate::controls::{field_escape, fresh};
use crate::part::Room;

/// The space on all sides.
pub const PAD: f32 = 20.0;
/// Between two rows.
pub const ROWS: f32 = 8.0;
/// Between two groups, and between the content and the buttons.
pub const GROUPS: f32 = 16.0;
/// The least width of the content.
pub const LEAST: f32 = 200.0;
/// The width of the content of a short question.
pub const QUESTION: f32 = 340.0;

/// What a button at the foot does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Cancel,
    Other,
    /// The blue one, on Return.
    Action,
    /// Loses something: red, at the left, away from the others.
    Loses,
}

/// A button at the foot.
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub words: String,
    pub role: Role,
    /// Whether it can be pressed; otherwise it is gray.
    pub ready: bool,
}

impl Button {
    pub fn new(words: impl Into<String>, role: Role) -> Button {
        Button { words: words.into(), role, ready: true }
    }

    pub fn cancel() -> Button {
        Button::new("Cancel", Role::Cancel)
    }

    pub fn action(words: impl Into<String>) -> Button {
        Button::new(words, Role::Action)
    }

    pub fn ready(self, ready: bool) -> Button {
        Button { ready, ..self }
    }
}

/// A dialog, or a question.
#[derive(Clone, Debug)]
pub struct Dialog {
    /// Tells it from the others that can be open in the same window. It stays the same while the title changes.
    pub key: &'static str,
    /// What the title bar says; a question has it as its first line, in bold.
    pub title: String,
    /// It has no title bar and hangs in the window it is about.
    pub question: bool,
    pub room: Room,
    pub buttons: Vec<Button>,
}

impl Dialog {
    /// A dialog `width` wide and as high as its content.
    pub fn new(key: &'static str, title: impl Into<String>, width: f32, buttons: Vec<Button>) -> Dialog {
        Dialog { key, title: title.into(), question: false, room: Room::Wide(width), buttons }
    }

    /// A question `width` wide and as high as its content.
    pub fn question(key: &'static str, title: impl Into<String>, width: f32, buttons: Vec<Button>) -> Dialog {
        Dialog { question: true, ..Dialog::new(key, title, width, buttons) }
    }
}

/// What a person did with a dialog in this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Given {
    Nothing,
    /// Pressed the button with this place among those given.
    Button(usize),
    /// Closed it with Esc or its close button.
    Closed,
}

/// Shows a dialog for one frame. The shell gives it to every part, because the parts don't know the shell.
pub type Show = fn(&mut Ui, &Dialog, &mut dyn FnMut(&mut Ui)) -> Given;

fn passed() -> Id {
    Id::unique("keys passed on to the dialog")
}

/// Leaves Return and Esc to the dialog. A block that has the keys itself, such as a list one goes through with the arrows, calls
/// it in each frame in which it has them: craft gives both keys to what has the focus of egui, and to nobody else.
pub fn pass_on(ui: &Ui) {
    if !fresh(ui) {
        return;
    }
    let key = if field_escape(ui) {
        Key::Escape
    } else if ui.input(|input| input.key_pressed(Key::Enter) && input.modifiers.is_none()) {
        Key::Enter
    } else {
        return;
    };
    ui.data_mut(|data| data.insert_temp(passed(), Some(key)));
}

/// Leaves a Return to the dialog that a field took itself, such as one of several lines.
pub fn pass_return(ui: &Ui) {
    if fresh(ui) {
        ui.data_mut(|data| data.insert_temp(passed(), Some(Key::Enter)));
    }
}

/// The key a block passed on since the last call. The frame of the dialogs answers it.
pub fn passed_on(ctx: &Context) -> Option<Key> {
    ctx.data_mut(|data| data.remove_temp::<Option<Key>>(passed())).flatten()
}
