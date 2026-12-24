//! The caret stays where the press that brings a field the keyboard puts it.
//!
//! Meant for craft-ui-contract: there `arrive` (`src/contract/text.rs`) puts the caret of a plain text field after its
//! text whenever the keyboard arrives, also when a press on the text brought it. It leaves a bound caret alone, so this
//! stand-in binds the caret to where the field has it, only in the passes around such a press. At other times nothing is
//! bound: the keyboard that arrives by key or request finds the caret where craft puts it.

use egui::text_edit::TextEditState;
use egui::{Context, Id, Rect, Response};

/// Passes the caret is bound for: that of the press, and those in which the keyboard can arrive after it.
const PASSES: u8 = 3;

/// What is known of a field from one pass to the next.
#[derive(Clone, Copy)]
struct Kept {
    /// The field's component id and its place.
    field: Id,
    rect: Rect,
    /// Its text had the keyboard at the end of the pass.
    focused: bool,
    /// Passes the caret is still bound for.
    left: u8,
}

/// The caret of one field in one pass: [`ClickCaret::begin`] before the field shows, [`ClickCaret::end`] after it.
pub struct ClickCaret {
    key: Id,
    left: u8,
    at: usize,
}

impl ClickCaret {
    /// For the field kept under `key`, which shows `text`.
    pub fn begin(ctx: &Context, key: Id, text: &str) -> Self {
        let key = key.with("craftExtClickCaret");
        let Some(kept) = ctx.data(|data| data.get_temp::<Kept>(key)) else { return ClickCaret { key, left: 0, at: 0 } };
        let pressed = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| kept.rect.contains(at)));
        let left = if pressed && !kept.focused { PASSES } else { kept.left };
        let caret =
            TextEditState::load(ctx, super::text_widget(kept.field)).and_then(|state| state.cursor.char_range()).map(|range| range.primary.index.0);
        let at = caret.and_then(|caret| text.char_indices().nth(caret)).map_or(text.len(), |(byte, _)| byte);
        ClickCaret { key, left, at }
    }

    /// The caret to bind (`TextField::caret`), as a byte of the text; `None` when craft places it.
    pub fn caret(&mut self) -> Option<&mut usize> {
        (self.left > 0).then_some(&mut self.at)
    }

    /// Notes how the field showed, from its response.
    pub fn end(self, ctx: &Context, field: &Response) {
        let focused = super::text_focused(ctx, field.id);
        let kept = Kept { field: field.id, rect: field.rect, focused, left: self.left.saturating_sub(1) };
        ctx.data_mut(|data| data.insert_temp(self.key, kept));
    }
}
