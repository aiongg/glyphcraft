//! The one rule for every window and dialog of the app: it never opens or grows past the edge of its screen. It moves up (or
//! aside) first, and gets lower only where the screen is lower than it; its lists scroll then.

use craft::ui::runtime::windows::WindowHost;
use egui::{Context, Id, Rect, ViewportId, pos2, vec2};

/// The bar of the system at the foot of the screen, where the system doesn't tell which area is free.
const FOOT: f32 = 48.0;
/// What a hint leaves of the width of its window: its own margins and a space to the edges.
const HINT_ROOM: f32 = 32.0;
/// How long, in seconds, after a window opened or changed its size it is put right: the system places it a little later.
/// After that a person can drag it wherever they like.
const SETTLES: f64 = 1.0;
/// The most the title bar of the system takes.
const TITLE: f32 = 40.0;

#[derive(Clone, Copy)]
struct Kept {
    /// The frame of the window it was last put right in. A window that opens again counts its frames from the start.
    frame: u64,
    size: egui::Vec2,
    until: f64,
    /// What the system was asked for last: it is asked once for each, because it can refuse.
    asked: Option<Rect>,
}

/// Draws the content of a window of ours with hints that are no wider than it, so that none is cut off at its edge.
pub(crate) fn hints<R>(ctx: &Context, draw: impl FnOnce() -> R) -> R {
    let before = ctx.global_style().spacing.tooltip_width;
    let narrow = before.min(ctx.content_rect().width() - HINT_ROOM);
    ctx.global_style_mut(|style| style.spacing.tooltip_width = narrow);
    let drawn = draw();
    ctx.global_style_mut(|style| style.spacing.tooltip_width = before);
    drawn
}

/// Called while the window of the system that `ctx` draws is drawn.
pub(crate) fn on_screen(ctx: &Context) {
    if ctx.viewport_id() != ViewportId::ROOT {
        put_right(ctx, true);
    }
}

/// A font's window: one that is larger than its screen gets smaller. One that fits stays where it was put.
pub(crate) fn font_window(ctx: &Context) {
    let full = ctx.input(|input| input.viewport().fullscreen == Some(true) || input.viewport().maximized == Some(true));
    if !full {
        put_right(ctx, false);
    }
}

/// `moves` also brings back a window that fits and is partly off its screen.
fn put_right(ctx: &Context, moves: bool) {
    let viewport = ctx.viewport_id();
    let host = WindowHost::of(ctx);
    let Some(facts) = host.facts(viewport) else { return };
    let Some(monitor) = host.monitor_of(viewport).or_else(|| host.monitors().into_iter().next()) else { return };
    let outer = facts.outer.unwrap_or(facts.inner);
    let now = ctx.input(|input| input.time);
    let id = Id::unique(("fit on screen", viewport));
    let frame = ctx.cumulative_frame_nr();
    let new = Kept { frame, size: vec2(0.0, 0.0), until: 0.0, asked: None };
    let mut kept = ctx.data(|data| data.get_temp::<Kept>(id)).filter(|kept| frame >= kept.frame).unwrap_or(new);
    kept.frame = frame;
    if (kept.size - outer.size()).abs().max_elem() > 1.0 {
        (kept.size, kept.until) = (outer.size(), now + SETTLES);
    }
    if now < kept.until {
        // The facts give the scale of the screen; the window's points are larger by the text size.
        let scale = facts.scale.map_or_else(|| ctx.pixels_per_point(), |scale| scale * ctx.zoom_factor());
        let mut room = monitor.work_points_at(scale);
        if monitor.work_px.is_none() {
            room.max.y -= FOOT / ctx.zoom_factor();
        }
        let size = outer.size().min(room.size());
        let at = outer.min.min(room.max - size).max(room.min);
        let fits = Rect::from_min_size(at, size);
        let larger = (size - outer.size()).abs().max_elem() > 1.0;
        let off = (moves || larger) && ((fits.min - outer.min).abs().max_elem() > 1.0 || larger);
        if off && kept.asked != Some(fits) {
            kept.asked = Some(fits);
            host.set_outer(viewport, fits);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
    ctx.data_mut(|data| data.insert_temp(id, kept));
}

/// A window that lies over the middle of `opener`, where the frame puts one that has no remembered place, goes to the
/// opener's top right instead, `aside` from its edge and `down` from its top. True once it has been asked for.
pub(crate) fn beside(ctx: &Context, opener: ViewportId, aside: f32, down: f32) -> bool {
    let viewport = ctx.viewport_id();
    let host = WindowHost::of(ctx);
    let (Some(window), Some(owner)) = (host.facts(viewport), host.facts(opener)) else { return false };
    let outer = window.outer.unwrap_or(window.inner);
    // The system decorates a window a little after it appears: the middle is off by the height of a title bar at most.
    if (outer.center() - owner.inner.center()).abs().max_elem() > TITLE {
        return false;
    }
    let at = pos2(owner.inner.right() - aside - outer.width(), owner.inner.top() + down);
    host.set_outer(viewport, Rect::from_min_size(at, outer.size()));
    true
}
