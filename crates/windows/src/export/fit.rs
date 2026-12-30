//! The window is as high as its page.

use std::time::Duration;

use craft::ui::runtime::measure;
use egui::{Frame, Margin, Rect, ScrollArea, Ui, UiBuilder, ViewportCommand, ViewportId, pos2, vec2};
use glyphcraft_kit::gap;
use glyphcraft_kit::{Look, size};

/// The width the window opens with, and the least height it can be given.
const WIDE: f32 = 670.0;
const LEAST: f32 = 160.0;
/// What the title bar and the bars of the system take of the height of the screen, and that height where the system doesn't tell.
const BARS: f32 = 100.0;
const SCREEN: f32 = 800.0;
/// How long, in seconds, the page is lower before the window gets lower, and how long the system takes to resize a window.
const STILL: f64 = 0.1;
const TAKES: f64 = 0.5;

#[derive(Clone, Copy, Default)]
pub struct Fit {
    /// The frame it was last shown in. A window that opens again counts from the start.
    frame: u64,
    /// The height the system was asked for last, and when. It is asked once for each, because it can refuse.
    asked: f32,
    at: f64,
    /// The height of the page, and since when.
    needs: f32,
    since: f64,
}

impl Fit {
    /// Draws the page with the distances around it. It scrolls where the window can't be as high as it.
    pub fn show(&mut self, ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
        let ctx = ui.ctx().clone();
        // craft also draws the page unseen to measure it, and at first inside the main window, whose size is none of this.
        if measure::active(&ctx) || ctx.viewport_id() == ViewportId::ROOT {
            page(ui, draw);
            return;
        }
        let (frame, now) = (ctx.cumulative_frame_nr(), ui.input(|input| input.time));
        if frame < self.frame {
            *self = Fit::default();
        }
        self.frame = frame;
        let first = self.asked == 0.0;
        let given = ui.available_height();
        let needs = if !first && self.needs > given + 1.0 && now > self.at + TAKES {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| page(ui, draw)).content_size.y
        } else {
            page(ui, draw)
        };
        if (needs - self.needs).abs() > 1.0 {
            (self.needs, self.since) = (needs, now);
        }
        let window = ctx.content_rect().size();
        let screen = ui.input(|input| input.viewport().monitor_size).map_or(SCREEN, |size| size.y);
        let fits = (window.y + needs - given).min((screen - BARS).max(LEAST)).round();
        if (self.asked - fits).abs() <= 1.0 || (!first && (window.y - fits).abs() <= 1.0) {
            return;
        }
        let wait = self.since + STILL - now;
        if !first && fits < window.y && wait > 0.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
            return;
        }
        if first {
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(WIDE, LEAST)));
        }
        (self.asked, self.at) = (fits, now);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(if first { WIDE } else { window.x }, fits)));
        ctx.request_repaint_after(Duration::from_secs_f64(TAKES));
    }
}

/// The page with the distances around it. Gives its height.
fn page(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) -> f32 {
    let shown = Frame::new().inner_margin(Margin::same(gap::s() as i8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        draw(ui);
    });
    shown.response.rect.height()
}

/// Draws the buttons under the page. Where the window is lower than the page, they stay at its foot, over what scrolls.
pub fn foot<R>(ui: &mut Ui, draw: impl FnOnce(&mut Ui) -> R) -> R {
    let here = ui.cursor().top();
    let lowest = ui.clip_rect().bottom() - gap::m() - size::control();
    let top = if measure::active(ui.ctx()) { here } else { here.min(lowest) };
    let place = Rect::from_min_size(pos2(ui.cursor().left(), top), vec2(ui.available_width(), size::control()));
    if top < here {
        let ground = Rect::from_min_max(pos2(ui.clip_rect().left(), top - gap::s()), ui.clip_rect().max);
        ui.painter().rect_filled(ground, 0.0, Look::of(ui).pane);
    }
    let out = draw(&mut ui.new_child(UiBuilder::new().max_rect(place).id_salt("foot")));
    ui.allocate_space(place.size());
    out
}
