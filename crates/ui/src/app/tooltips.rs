//! When tooltips show: while the pointer rests on what they explain, not because a field has the keyboard.
//!
//! craft shows a component's tooltip on keyboard focus too, for people who do not use a pointer. A dialog gives its first
//! field the focus when it opens, so there the tooltip would cover the next field, the buttons or an error. Tooltips are
//! therefore on only while the pointer, used after the last key press, is on something that has one, in the main window or
//! in one of the others. They stay as craft shows them while a screen reader reads the window: it takes the text from the
//! tooltip that shows.

use craft::ui::contract::tooltip::hovered_hint;
use craft_ext::ui::runtime::hints::{over_hint, pointer_after};
use egui::Context;

/// What the last pass said about tooltips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tooltips {
    /// The pointer moved or pressed in the main window after the last key press there.
    pointer: bool,
    /// Tooltips show in the next frame.
    pub show: bool,
}

impl Tooltips {
    /// Reads the pass that `ctx` is in, after its window was shown. A change asks for the frame that acts on it.
    pub fn after_pass(&mut self, ctx: &Context) {
        self.pointer = ctx.input(|input| pointer_after(self.pointer, &input.events));
        let show = screen_reader(ctx) || over_hint(ctx) || (self.pointer && hovered_hint(ctx).is_some());
        if self.show != show {
            self.show = show;
            ctx.request_repaint();
        }
    }
}

/// Whether assistive technology asked for the window's elements. The control channel asks for them as well, which is
/// no reader.
fn screen_reader(ctx: &Context) -> bool {
    ctx.with_accesskit_parents(|_| ()).is_some() && !crate::control::reads_elements(ctx)
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers, pos2};
    use serde_json::json;

    use super::pointer_after;
    use crate::testing::native::NativeApp;

    /// A key press takes tooltips away until the pointer moves again; its release does not count.
    #[test]
    fn a_key_press_ends_the_pointers_turn() {
        let key = |pressed| Event::Key { key: Key::A, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        let moved = Event::PointerMoved(pos2(1.0, 1.0));
        assert!(!pointer_after(false, &[]), "a dialog opened before the pointer was used");
        assert!(pointer_after(false, &[key(true), moved.clone()]));
        assert!(!pointer_after(true, &[moved, key(true)]));
        assert!(pointer_after(true, &[key(false)]));
    }

    /// A form is a window of its own. Its first field has the keyboard, and its hint would lie over the next field.
    #[test]
    fn a_form_shows_hints_under_the_pointer_and_not_at_the_field_with_the_keyboard() {
        let mut t = NativeApp::places();
        // Asked for by a request, the trees of the windows are no sign of a screen reader.
        t.ok("ui.elements", json!({}));
        t.ok("ui.menu.invoke", json!({"command": "glyph.addGlyphs", "params": {}}));
        t.frames(4);
        let form = *t.windows().first().expect("the form has a window");
        assert!(!t.app.tooltips.show, "the form has just opened");
        t.window_frame(form, vec![Event::PointerMoved(pos2(2.0, 2.0))]);
        t.frames(2);
        assert!(!t.app.tooltips.show, "nothing is under the pointer");
        let size = t.place(form).size();
        let rows = (1..).map(|n| n as f32 * 8.0).take_while(|y| *y < size.y);
        let spots = rows.flat_map(|y| [0.2, 0.5, 0.8].map(|x| pos2(size.x * x, y)));
        let mut found = false;
        for spot in spots {
            t.window_frame(form, vec![Event::PointerMoved(spot)]);
            t.frames(1);
            found = t.app.tooltips.show;
            if found {
                break;
            }
        }
        assert!(found, "a field shows its hint under the pointer");
        t.press(form, Key::Tab, Modifiers::NONE);
        assert!(!t.app.tooltips.show, "a key takes the hints away");
    }
}
