//! Typed text and numbers: craft's text field, laid into the place it is given.

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::focus::{self, FocusRequest};
use craft::ui::text::TextField;
use egui::{Id, Rect, Response, Ui};

use super::part;

/// Most characters a field of the window takes.
const LIMIT: usize = 4_000;

/// What typing in a field gave.
#[derive(Debug, Default)]
pub struct Typed {
    /// The text when it was committed: Enter, Tab or leaving the field, and only when it differs.
    pub entered: Option<String>,
    /// It has the keyboard, whether or not the window is in front.
    pub has_focus: bool,
}

/// Whether the field that gave `response` has the keyboard.
fn holds(ui: &Ui, response: &Response) -> bool {
    response.has_focus() || focus::has(ui.ctx(), response.id)
}

/// A field in `rect` that shows `text` and gives what was typed once it is entered. Escape puts the text back. `take`
/// asks the keyboard into it: pass it until [`Typed::has_focus`] says it is there.
pub fn typed(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &str, placeholder: &str, take: bool) -> Typed {
    part(ui, rect, id, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let mut field = TextField::new(name.to_string(), Bind::given(text.to_string()))
            .placeholder(placeholder.to_string())
            .select_on_focus()
            .limit(LIMIT)
            .id_salt(id)
            .sizing(Sizing::FillWidth);
        if take {
            field = field.request_focus(FocusRequest::Take);
            ui.ctx().request_repaint();
        }
        let out = field.show(ui);
        let entered = out.events.committed().filter(|t| *t != text).cloned();
        Typed { entered, has_focus: holds(ui, &out.response) }
    })
}

/// A field in `rect` that changes `text` as one types; `take` as in [`typed`].
pub fn find(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &mut String, take: bool) -> Typed {
    part(ui, rect, id, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let before = text.clone();
        let mut field = TextField::search(name.to_string(), Bind::bound(&mut *text))
            .placeholder(name.to_string())
            .limit(LIMIT)
            .id_salt(id)
            .sizing(Sizing::FillWidth);
        if take {
            field = field.request_focus(FocusRequest::Take);
            ui.ctx().request_repaint();
        }
        let out = field.show(ui);
        let entered = (before != *text).then(|| text.clone());
        Typed { entered, has_focus: holds(ui, &out.response) }
    })
}
