//! The window is as high as its page.

use std::time::Duration;

use egui::{Frame, Margin, ScrollArea, Ui, ViewportCommand, vec2};
use glyphcraft_kit::gap;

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
        let (frame, now) = (ctx.cumulative_frame_nr(), ui.input(|input| input.time));
        if frame < self.frame {
            *self = Fit::default();
        }
        self.frame = frame;
        let first = self.asked == 0.0;
        let given = ui.available_height();
        let page = |ui: &mut Ui| {
            Frame::new().inner_margin(Margin::same(gap::S as i8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                draw(ui);
            })
        };
        let needs = if !first && self.needs > given + 1.0 && now > self.at + TAKES {
            ScrollArea::vertical().auto_shrink(false).show(ui, page).content_size.y
        } else {
            page(ui).response.rect.height()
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
