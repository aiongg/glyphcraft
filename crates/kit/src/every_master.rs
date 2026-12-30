//! While a panel changes all masters, the canvas shows the other masters behind the open letter. The panel says so in every
//! frame in which that is so, so that it ends with the panel.

use egui::{Context, Id, ViewportId};

fn said() -> Id {
    Id::unique("every master shown")
}

pub fn show_every_master(ctx: &Context) {
    let now = ctx.cumulative_frame_nr_for(ViewportId::ROOT);
    let before = ctx.data_mut(|data| {
        let before = data.get_temp::<u64>(said());
        data.insert_temp(said(), now);
        before
    });
    // The canvas may have been drawn before the panel.
    if before.is_none_or(|before| now.saturating_sub(before) > 1) {
        ctx.request_repaint();
    }
}

pub fn every_master_shown(ctx: &Context) -> bool {
    let now = ctx.cumulative_frame_nr_for(ViewportId::ROOT);
    ctx.data(|data| data.get_temp::<u64>(said())).is_some_and(|then| now.saturating_sub(then) <= 1)
}

fn switch() -> Id {
    Id::unique("all masters are changed")
}

/// The switch All Masters, the same one wherever it stands: in Transform and beside the place of an anchor.
pub fn all_masters(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(switch())).unwrap_or(false)
}

pub fn set_all_masters(ctx: &Context, on: bool) {
    ctx.data_mut(|data| data.insert_temp(switch(), on));
}
