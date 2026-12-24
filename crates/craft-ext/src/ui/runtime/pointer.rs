//! Ends a press whose release its control never heard.
//!
//! Meant for craft-ui-contract, `src/runtime/lazy.rs`: a memoized view runs while one of its roots holds an open press.
//! There `pressed` asks only whether the point the press began at lies in the view as it stands now. A dock's divider
//! takes the drag of a press on it and leaves the click to the header under it. The header moves away with the divider,
//! so its tab row replays, is never stepped again and keeps its press open, and while a press is open no other control
//! of craft shows hover or a tooltip.

use craft::behavior::PartKey;
use craft::ui::primitives::hand_over_press;
use egui::{Context, Id, Pos2};

/// The part of no control that a lost press goes to. Nothing shows it, so craft drops it at the end of the pass.
const NOBODY: PartKey = PartKey::new("nobody");

/// Ends a press that is still open in the pass after its button came up. Every control that runs has stepped by then, so
/// it is one that was lost. Call it in every pass of each window that shows a dock; more than once a pass does no harm.
pub fn end_lost_press(ctx: &Context) {
    let released = Id::unique("craft_ext.pointer.released").with(ctx.viewport_id());
    let (came_up, down) = ctx.input(|i| (i.pointer.primary_released(), i.pointer.primary_down()));
    if came_up {
        ctx.data_mut(|d| d.insert_temp(released, true));
        ctx.request_repaint();
    } else if !down && ctx.data_mut(|d| d.remove_temp::<bool>(released)).is_some() {
        hand_over_press(ctx, Id::unique("craft_ext.pointer.nobody"), NOBODY.into(), Pos2::ZERO);
        ctx.request_repaint();
    }
}
