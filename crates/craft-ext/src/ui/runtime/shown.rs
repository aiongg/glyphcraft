//! When and in which window something showed, for what is asked later and in another window's pass.
//!
//! egui counts the passes of each window for itself, and from zero again when a window opens a second time, so a number
//! kept in one window means nothing in another or later. [`passes`] counts those of the main window, in which the others
//! run. egui also answers which widget has the keyboard only for the window whose pass runs; [`Shown`] keeps it.
//!
//! Meant for craft-ui-contract, `src/runtime/egui/pass.rs`.

use craft::ui::runtime::windows::WindowHost;
use egui::{Context, Id, ViewportId};

/// The passes of the main window so far. It never starts anew.
pub fn passes(ctx: &Context) -> u64 {
    ctx.cumulative_pass_nr_for(ViewportId::ROOT)
}

/// Whether `pass`, taken from [`passes`], is this one or the one before.
pub fn is_recent(ctx: &Context, pass: u64) -> bool {
    passes(ctx).saturating_sub(pass) <= 1
}

/// Something that showed: its window, the pass, and what had the keyboard in that window then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    window: ViewportId,
    pass: u64,
    focused: Option<Id>,
}

impl Shown {
    /// In the window whose pass runs.
    pub fn now(ctx: &Context) -> Shown {
        Shown { window: ctx.viewport_id(), pass: passes(ctx), focused: ctx.memory(|m| m.focused()) }
    }

    /// Whether `focus` holds for what has the keyboard in its window. `false` when it shows no more, or when another
    /// window has the keys.
    pub fn has_keys(&self, ctx: &Context, focus: impl FnOnce(Option<Id>) -> bool) -> bool {
        if !is_recent(ctx, self.pass) || WindowHost::of(ctx).key_window() != self.window {
            return false;
        }
        focus(if self.window == ctx.viewport_id() { ctx.memory(|m| m.focused()) } else { self.focused })
    }
}
