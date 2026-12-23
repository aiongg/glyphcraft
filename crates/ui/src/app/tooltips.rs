//! When tooltips show: while the pointer rests on what they explain, not because a field has the keyboard.
//!
//! craft shows a component's tooltip on keyboard focus too, for people who do not use a pointer. A dialog gives its first
//! field the focus when it opens, so there the tooltip would cover the next field, the buttons or an error. Tooltips are
//! therefore on only while the pointer, used after the last key press, is on something that has one. They stay as craft
//! shows them while a screen reader reads the window: it takes the text from the tooltip that shows.

use craft::ui::contract::tooltip::hovered_hint;
use egui::{Context, Event};

/// What the last pass said about tooltips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tooltips {
    /// The pointer moved or pressed after the last key press.
    pointer: bool,
    /// Tooltips show in the next frame.
    pub show: bool,
}

impl Tooltips {
    /// Reads the pass that `ctx` is in, after its window was shown. A change asks for the frame that acts on it.
    pub fn after_pass(&mut self, ctx: &Context) {
        self.pointer = ctx.input(|input| pointer_after(self.pointer, &input.events));
        // The pointer over a floating window is not seen from here: its tooltips stay as craft shows them.
        let elsewhere = ctx.input(|input| input.raw.viewports.len() > 1 && input.pointer.latest_pos().is_none());
        let show = screen_reader(ctx) || elsewhere || (self.pointer && hovered_hint(ctx).is_some());
        if self.show != show {
            self.show = show;
            ctx.request_repaint();
        }
    }
}

/// Whether the pointer was used last, after `events`; `before` says it of the time before them.
fn pointer_after(before: bool, events: &[Event]) -> bool {
    events.iter().fold(before, |pointer, event| match event {
        Event::PointerMoved(_) | Event::PointerButton { .. } => true,
        Event::Key { pressed: true, .. } | Event::Text(_) => false,
        _ => pointer,
    })
}

/// Whether assistive technology asked for the window's elements. The control channel asks for them as well, which is
/// no reader.
fn screen_reader(ctx: &Context) -> bool {
    ctx.with_accesskit_parents(|_| ()).is_some() && !crate::control::reads_elements(ctx)
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers, pos2};

    use super::pointer_after;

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
}
