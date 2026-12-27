//! 18.2 The Glyphs view: every glyph of the font in a grid, the sidebar beside it and the foot below.
#![forbid(unsafe_code)]

mod foot;
mod grid;
mod sidebar;

use egui::Rect;
use glyphcraft_kit::{Cx, Part, Ui, size};

pub fn part() -> Box<dyn Part> {
    Box::new(Glyphs { side: 76.0, details: false, last: None })
}

pub fn sidebar() -> Box<dyn Part> {
    Box::new(sidebar::Sidebar)
}

struct Glyphs {
    /// The side of a cell, from the slider at the foot.
    side: f32,
    /// The cells show Unicode under the name.
    details: bool,
    /// The glyph clicked last, where a selection with Shift begins.
    last: Option<String>,
}

impl Part for Glyphs {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let room = ui.max_rect();
        let (page, foot) = room.split_top_bottom_at_y(room.bottom() - size::FOOT);
        self.grid(ui, page, cx);
        self.foot(ui, Rect::from_min_max(foot.min, room.max), cx);
    }
}
