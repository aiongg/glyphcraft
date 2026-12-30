//! 22.2.17 Preview: the strip below the canvas in a window of its own. It follows the tab the window of the font shows.

use egui::{Align, Layout, UiBuilder, vec2};
use glyphcraft_kit::state::Camera;
use glyphcraft_kit::{Cx, Look, Part, Ui, gap, size};

use crate::{Page, features, foot, plan, strip};

/// The line is never broken into rows for this window.
const UNBROKEN: f64 = 1.0e7;

#[derive(Default)]
pub(crate) struct Alone {
    plan: plan::Kept,
    features: features::Shaped,
    strip: strip::Strip,
}

impl Part for Alone {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if let Some(choices) = strip::handed(ui, doc) {
            self.strip.styled.begin_with(choices);
        }
        let all = ui.max_rect();
        let (room, foot) = all.split_top_bottom_at_y(all.bottom() - size::foot());
        let look = Look::of(ui);
        let (ground, _) = self.strip.styled.colors(look.paper, look.ink);
        ui.painter().rect_filled(room, 0.0, ground);
        // The Glyphs view has no line: the one of the tab opened last stands in.
        if let Some(tab) = cx.tab().or_else(|| cx.desk.tabs().last()) {
            let compiled = self.features.of_tab(ui, cx);
            let plan = self.plan.of((doc, &|_, _| None), tab, ((UNBROKEN, UNBROKEN), 0.0), None, compiled.as_ref(), false);
            let page = Page {
                cx,
                plan: &plan,
                camera: tab.camera.unwrap_or(Camera { x: 0.0, y: 0.0, scale: 1.0, room: [0.0, 0.0], covered: [0.0; 2], under: 0.0 }),
                room,
                look,
                stays: None,
                kerning: None,
                gaps: None,
                slanted: false,
            };
            self.strip.show(ui, room, &page, tab, true);
        }
        glyphcraft_kit::theme::as_window(ui, foot, |ui| {
            let look = Look::of(ui);
            ui.painter().rect_filled(foot, 0.0, look.frame);
            ui.painter().hline(foot.x_range(), foot.top() + 0.5, look.rule());
            let inner = foot.shrink2(vec2(gap::s(), 0.0));
            let mut row = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)).id_salt("foot"));
            foot::preview_controls(&mut row, cx, doc, &mut self.strip.styled, 1.0);
        });
    }
}
