//! What a dialog is asked for with, and the distances every dialog has. The shell draws them all in one frame: a part of the
//! list (`docs/window.md`) without asking, a dialog that a part opens by itself through [`Cx::dialog`](crate::Cx::dialog).

use egui::Ui;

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
