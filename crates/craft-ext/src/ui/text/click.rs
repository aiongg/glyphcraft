//! The caret stays where the press that brings a field the keyboard puts it.
//!
//! Meant for craft-ui-contract: there `arrive` (`src/contract/text.rs`) puts the caret of a plain text field after its
//! text whenever the keyboard arrives, also when a press on the text brought it. It leaves a bound caret alone, so this
//! stand-in binds the caret to where the field has it, only in the passes around such a press. At other times nothing is
//! bound: the keyboard that arrives by key or request finds the caret where craft puts it.
//!
//! A press in the room around the text goes to the field and not to its text, which then gets the keyboard without a caret.
//! It counts as one on the nearest character, as craft has it in a field that had the keyboard before.

use egui::text_edit::TextEditState;
use egui::{Context, Galley, Id, Pos2, Rect, Response, Ui, Vec2};

use super::{FieldSelection as _, TextSelection, field_layout};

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
    /// The press of this pass that brings the keyboard, and how many characters the text has.
    pressed: Option<Pos2>,
    len: usize,
}

impl ClickCaret {
    /// For the field kept under `key`, which shows `text`.
    pub fn begin(ctx: &Context, key: Id, text: &str) -> Self {
        let key = key.with("craftExtClickCaret");
        let Some(kept) = ctx.data(|data| data.get_temp::<Kept>(key)) else { return ClickCaret { key, left: 0, at: 0, pressed: None, len: 0 } };
        let pressed = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
        let pressed = pressed.filter(|at| !kept.focused && kept.rect.contains(*at));
        let left = if pressed.is_some() { PASSES } else { kept.left };
        let caret =
            TextEditState::load(ctx, super::text_widget(kept.field)).and_then(|state| state.cursor.char_range()).map(|range| range.primary.index.0);
        let at = caret.and_then(|caret| text.char_indices().nth(caret)).map_or(text.len(), |(byte, _)| byte);
        ClickCaret { key, left, at, pressed, len: text.chars().count() }
    }

    /// The caret to bind (`TextField::caret`), as a byte of the text; `None` when craft places it.
    pub fn caret(&mut self) -> Option<&mut usize> {
        (self.left > 0).then_some(&mut self.at)
    }

    /// Notes how the field showed, from its response.
    pub fn end(self, ui: &Ui, field: &Response) {
        let ctx = ui.ctx();
        if let Some(at) = self.pressed
            && let Some((from, galley)) = field_layout(ui, field)
            && !galley.rect.translate(from.to_vec2()).contains(at)
        {
            field.select(ctx, TextSelection::caret_at(nearest(&galley, at - from, self.len)));
        }
        let focused = super::text_focused(ctx, field.id);
        let kept = Kept { field: field.id, rect: field.rect, focused, left: self.left.saturating_sub(1) };
        ctx.data_mut(|data| data.insert_temp(self.key, kept));
    }
}

/// The caret at the character of `galley` nearest to `at`, from its origin on, in a text of `len` characters. The galley can
/// be a line cut to the field, or the placeholder: its end is the end of the text.
fn nearest(galley: &Galley, at: Vec2, len: usize) -> usize {
    let near = at.to_pos2().clamp(galley.rect.min, galley.rect.max);
    let caret = galley.cursor_from_pos(near.to_vec2()).index.0;
    if caret >= galley.end().index.0 { len } else { caret.min(len) }
}

#[cfg(test)]
mod tests {
    use egui::{Color32, FontId, vec2};

    use super::*;

    #[test]
    fn a_press_beside_the_text_counts_as_one_on_the_nearest_character() {
        let ctx = Context::default();
        let mut out = Vec::new();
        let mut shown = ctx.run_ui(egui::RawInput::default(), |ui| {
            let galley = ui.painter().layout_no_wrap("ab\ncd".into(), FontId::monospace(20.0), Color32::BLACK);
            let (size, end) = (galley.size(), galley.size() + vec2(50.0, 50.0));
            let at = [vec2(-4.0, -3.0), vec2(-4.0, size.y - 2.0), vec2(end.x, 3.0), end];
            out = at.iter().map(|at| nearest(&galley, *at, 5)).collect();
            // The placeholder of an empty field.
            out.push(nearest(&galley, end, 0));
        });
        // Nobody draws this; egui wants to be told that its textures are not needed.
        shown.textures_delta.clear();
        assert_eq!(out, [0, 3, 2, 5, 0]);
    }
}
