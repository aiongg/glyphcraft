//! Typed text and numbers: craft's text field, laid into the place it is given.

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::text::TextField;
use egui::{Id, Rect, Ui};

use super::part;

/// Most characters a field of the window takes.
const LIMIT: usize = 4_000;

/// What typing in a field gave.
#[derive(Debug, Default)]
pub struct Typed {
    /// The text when it was committed: Enter, Tab or leaving the field, and only when it differs.
    pub entered: Option<String>,
    /// The field, for asking the keyboard into it.
    pub id: Option<Id>,
    pub has_focus: bool,
}

/// A field in `rect` that shows `text` and gives what was typed once it is entered. Escape puts the text back.
pub fn typed(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &str, placeholder: &str) -> Typed {
    part(ui, rect, id, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let out = TextField::new(name.to_string(), Bind::given(text.to_string()))
            .placeholder(placeholder.to_string())
            .select_on_focus()
            .limit(LIMIT)
            .id_salt(id)
            .sizing(Sizing::FillWidth)
            .show(ui);
        let entered = out.events.committed().filter(|t| *t != text).cloned();
        Typed { entered, id: Some(out.response.id), has_focus: out.response.has_focus() }
    })
}

/// A field in `rect` that changes `text` as one types. Returns the field's id.
pub fn find(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &mut String) -> Typed {
    part(ui, rect, id, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        let before = text.clone();
        let out = TextField::search(name.to_string(), Bind::bound(&mut *text))
            .placeholder(name.to_string())
            .limit(LIMIT)
            .id_salt(id)
            .sizing(Sizing::FillWidth)
            .show(ui);
        let entered = (before != *text).then(|| text.clone());
        Typed { entered, id: Some(out.response.id), has_focus: out.response.has_focus() }
    })
}
