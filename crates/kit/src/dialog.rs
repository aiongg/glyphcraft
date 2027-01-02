//! What a dialog is asked for with, and the distances every dialog has. The shell draws them all in one frame: a part of the
//! list (`docs/window.md`) without asking, a dialog that a part opens by itself through [`Cx::dialog`](crate::Cx::dialog).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use egui::{Context, Id, Key, Ui};

use crate::controls::{field_escape, fresh};
use crate::look::gap;
use crate::part::Room;
use crate::tongue::Label;

/// The space on all sides.
pub const PAD: f32 = 20.0;
/// Between two rows.
pub fn rows_apart() -> f32 {
    gap::s()
}
/// Between two groups, and between the content and the buttons.
pub fn groups_apart() -> f32 {
    gap::l()
}
/// The least width of the content.
pub const LEAST: f32 = 200.0;
/// The width of the content of a short question.
pub const QUESTION: f32 = 340.0;

/// What a button at the foot does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Cancel,
    Other,
    /// The filled one, on Return.
    Action,
    /// Loses something: red, at the left, away from the others.
    Loses,
    /// At the left, away from the others, and loses nothing.
    Aside,
}

/// A button at the foot.
#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub words: Label<'static>,
    pub role: Role,
    /// Whether it can be pressed; otherwise it is gray.
    pub ready: bool,
}

impl Button {
    pub fn new(words: impl Into<Label<'static>>, role: Role) -> Button {
        Button { words: words.into(), role, ready: true }
    }

    pub fn cancel() -> Button {
        Button::new("Cancel", Role::Cancel)
    }

    pub fn action(words: impl Into<Label<'static>>) -> Button {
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
    pub title: Label<'static>,
    /// It has no title bar and hangs in the window it is about.
    pub question: bool,
    /// The other windows of the app can be used while it is open.
    pub aside: bool,
    pub room: Room,
    pub buttons: Vec<Button>,
}

impl Dialog {
    /// A dialog `width` wide and as high as its content.
    pub fn new(key: &'static str, title: impl Into<Label<'static>>, width: f32, buttons: Vec<Button>) -> Dialog {
        Dialog { key, title: title.into(), question: false, aside: false, room: Room::Wide(width), buttons }
    }

    /// A question `width` wide and as high as its content.
    pub fn question(key: &'static str, title: impl Into<Label<'static>>, width: f32, buttons: Vec<Button>) -> Dialog {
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

/// The column of the labels in the rows of one dialog. It is as wide as the longest label the dialog has shown since it opened, so
/// that the fields stand close to their labels and don't jump when rows come and go. The frame keeps one for each open dialog.
#[derive(Clone, Default)]
pub struct Labels(Arc<AtomicU32>);

/// Puts back what was in force before, also after a panic in the content.
struct Around<'a>(&'a Context, Option<Labels>);

impl Drop for Around<'_> {
    fn drop(&mut self) {
        let before = self.1.take();
        self.0.data_mut(|data| data.insert_temp(labels(), before));
    }
}

fn labels() -> Id {
    Id::unique("labels of the dialog that is drawn")
}

impl Labels {
    /// Draws the content of the dialog; its rows share this column.
    pub fn share<R>(&self, ctx: &Context, content: impl FnOnce() -> R) -> R {
        let before = ctx.data_mut(|data| {
            let before = data.get_temp::<Option<Labels>>(labels()).flatten();
            data.insert_temp(labels(), Some(self.clone()));
            before
        });
        let _around = Around(ctx, before);
        content()
    }

    /// The column of the dialog that is drawn now; `None` in a panel and in a window.
    pub fn of(ctx: &Context) -> Option<Labels> {
        ctx.data(|data| data.get_temp::<Option<Labels>>(labels())).flatten()
    }

    /// The width with room for a label `wide`.
    pub fn with(&self, wide: f32) -> f32 {
        let width = self.width().max(wide);
        self.0.store(width.to_bits(), Ordering::Relaxed);
        width
    }

    pub fn width(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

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
