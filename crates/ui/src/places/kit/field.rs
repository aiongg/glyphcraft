//! Typed text and numbers: craft's text field, laid into the place it is given.

use craft::ui::contract::{Bind, Props as _, Show as _, Sizing};
use craft::ui::runtime::focus::{self, FocusRequest};
use craft::ui::runtime::keys;
use craft::ui::text::TextField;
use egui::{Context, Id, Key, Rect, Response, Ui, vec2};

use super::part;
use crate::places::tokens::size;

/// Most characters a field of the window takes.
const LIMIT: usize = 4_000;

/// What typing in a field gave.
#[derive(Debug, Default)]
pub struct Typed {
    /// The text when it was committed: Enter, Tab or leaving the field, and only when it differs.
    pub entered: Option<String>,
    /// It has the keyboard, whether or not the window is in front.
    pub has_focus: bool,
    /// Tab (`true`) or Shift+Tab (`false`) ended the typing in this pass, whether or not the text differs.
    pub left_by_tab: Option<bool>,
}

/// Whether the field that gave `response` has the keyboard.
fn holds(ui: &Ui, response: &Response) -> bool {
    response.has_focus() || focus::has(ui.ctx(), response.id)
}

/// Where the pass is kept in which a key ended the typing in a field.
fn ended() -> Id {
    Id::unique("places.field.ended")
}

/// `typed`, noted when a key that ends the typing was pressed in its field.
fn noted(ui: &Ui, ends: bool, typed: Typed) -> Typed {
    if ends && typed.has_focus {
        let pass = ui.ctx().cumulative_pass_nr();
        ui.ctx().data_mut(|d| d.insert_temp(ended(), pass));
    }
    typed
}

/// Whether typing ended in this pass by Enter in a field of one line, or by Escape in an empty search field. The field
/// keeps the keyboard by itself; the window gives it back to the paper.
pub fn typing_ended(ctx: &Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(ended())) == Some(pass)
}

/// The room of a field in `rect`: never lower than the field, which is as high as a control in every size of the interface.
fn room(rect: Rect) -> Rect {
    Rect::from_center_size(rect.center(), vec2(rect.width(), rect.height().max(size::control())))
}

/// A field in `rect` that shows `text` and gives what was typed once it is entered. Escape puts the text back. `take`
/// asks the keyboard into it: pass it until [`Typed::has_focus`] says it is there.
pub fn typed(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &str, placeholder: &str, take: bool) -> Typed {
    part(ui, room(rect), id, egui::Layout::left_to_right(egui::Align::Center), |ui| {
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
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let out = field.show(ui);
        let entered = out.events.committed().filter(|t| *t != text).cloned();
        noted(ui, enter, Typed { entered, has_focus: holds(ui, &out.response), left_by_tab: out.left_by_tab })
    })
}

/// A field in `rect` that changes `text` as one types; `take` as in [`typed`]. Escape empties it, and leaves it when it
/// is empty.
pub fn find(ui: &mut Ui, rect: Rect, id: Id, name: &str, text: &mut String, take: bool) -> Typed {
    part(ui, room(rect), id, egui::Layout::left_to_right(egui::Align::Center), |ui| {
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
        let leaves = before.is_empty() && !keys::escape_places(ui.ctx()).is_empty();
        let ends = leaves || ui.input(|i| i.key_pressed(Key::Enter));
        let out = field.show(ui);
        let entered = (before != *text).then(|| text.clone());
        noted(ui, ends, Typed { entered, has_focus: holds(ui, &out.response), left_by_tab: out.left_by_tab })
    })
}
