//! Whether the pointer rests on something with a tooltip in a window beside the main one.
//!
//! craft shows a tooltip under the pointer and one at the control the keyboard went to. An app that wants only the first
//! switches tooltips on while [`hovered_hint`] has a text, which can be asked only inside the pass of the window the
//! pointer is in. [`WindowHints`] asks at the end of the pass of every window but the main one, and [`over_hint`] tells
//! the main window's pass, in which the others run.
//!
//! A tooltip in a window that stands above the others is a window itself. X11 gives a new window the keyboard; craft takes
//! the tooltip away as its window loses it, opens it again, and so on, and a press meanwhile falls on the tooltip's window.
//! There [`WindowHints`] says that nothing with a tooltip is under the pointer.
//!
//! Meant for craft-ui-contract, `src/runtime/env/root.rs`: there `RootEnv::tooltips` could be a choice of pointer and
//! keyboard, and no app would have to switch it.

use craft::ui::contract::tooltip::hovered_hint;
use craft::ui::runtime::windows::WindowHost;
use egui::{Context, Event, Id, Plugin, RawInput, Ui, ViewportId, X11WindowType};

/// Has to be added to the context before craft's runtime, which takes the keys out of the input.
#[derive(Default)]
pub struct WindowHints {
    /// The window the pointer was used in, while no key was pressed since.
    pointer: Option<ViewportId>,
}

fn key() -> Id {
    Id::unique("craft_ext.hints.over")
}

fn frame(ctx: &Context) -> u64 {
    ctx.cumulative_frame_nr_for(ViewportId::ROOT)
}

/// Whether the pointer was used last, after `events`; `before` says it of the time before them.
pub fn pointer_after(before: bool, events: &[Event]) -> bool {
    events.iter().fold(before, |pointer, event| match event {
        Event::PointerMoved(_) | Event::PointerButton { .. } => true,
        Event::Key { pressed: true, .. } | Event::Text(_) => false,
        _ => pointer,
    })
}

/// Whether a tooltip in `window` would open and close for ever.
fn tips_flicker(ctx: &Context, window: ViewportId) -> bool {
    let tool = || ctx.viewport_for(window, |state| state.builder.window_type == Some(X11WindowType::Utility));
    cfg!(target_os = "linux") && WindowHost::of(ctx).positions_reported() && tool()
}

/// Whether the pointer, used after the last key press, rests on something with a tooltip in another window than the main
/// one. Ask in the main window's pass, after its content.
pub fn over_hint(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<u64>(key())) == Some(frame(ctx))
}

impl Plugin for WindowHints {
    fn debug_name(&self) -> &'static str {
        "craft_ext window hints"
    }

    fn input_hook(&mut self, _: &Context, input: &mut RawInput) {
        let here = self.pointer == Some(input.viewport_id);
        if pointer_after(here, &input.events) {
            self.pointer = Some(input.viewport_id);
        } else if here || !pointer_after(true, &input.events) {
            self.pointer = None;
        }
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        let window = ctx.viewport_id();
        if window != ViewportId::ROOT && self.pointer == Some(window) && hovered_hint(ctx).is_some() && !tips_flicker(ctx, window) {
            let now = frame(ctx);
            ctx.data_mut(|data| data.insert_temp(key(), now));
        }
    }
}
