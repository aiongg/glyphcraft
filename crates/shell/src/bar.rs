//! The control bar: at the left the letter, at the right the selection or the tool. What stands in each half is the app's.

use craft::ui::contract::BodyCx;
use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::cx::letter_foot;
use glyphcraft_kit::state::View;
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Cx, Look, Registry, Tool, gap, size};

use crate::app::App;
use crate::dock::NUMBERS;
use crate::window::Parts;

/// The widest the bar is under a letter.
const WIDEST: f32 = 1040.0;

/// Whether the workspace puts the bar under the letter, which it can while one is large. With the Text tool there is no
/// letter in hand.
pub fn is_at_letter(workspace: &str, cx: &Cx<'_>) -> bool {
    let large = |tab: &glyphcraft_kit::state::Tab| tab.view() == View::Letter && tab.open_place().is_some();
    workspace == NUMBERS && cx.tool() != Tool::Text && cx.tab().is_some_and(large)
}

pub fn show(ui: &mut Ui, _: &mut BodyCx<'_>, app: &mut App) {
    app.draw(|part| {
        let look = Look::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::BAR), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, look.pane);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
        // The row stays, empty, while its content is at the letter: nothing jumps.
        if !is_at_letter(&part.window.workspace_id, &part.cx) {
            halves(ui, rect, &mut part.window.parts, part.registry, &part.cx);
        }
    });
}

fn halves(ui: &mut Ui, rect: Rect, parts: &mut Parts, registry: &Registry, cx: &Cx<'_>) {
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(gap::M, 0.0))).layout(Layout::left_to_right(Align::Center)));
    row.set_clip_rect(rect);
    row.spacing_mut().item_spacing.x = 0.0;
    if let Some(letter) = parts.letter_bar(registry) {
        timed("bar: the letter", || letter.show(&mut row, cx));
    }
    if let Some(bar) = parts.bar(registry, cx) {
        timed("bar: the selection", || bar.show(&mut row, cx));
    }
}

/// The bar under the large letter, within the `page`.
pub fn at_letter(ui: &mut Ui, page: Rect, parts: &mut Parts, registry: &Registry, cx: &Cx<'_>) {
    let Some(foot) = letter_foot(ui) else { return };
    let room = Rect::from_min_max(page.min, pos2(page.right(), page.bottom() - size::FOOT)).shrink(gap::S);
    let width = room.width().min(WIDEST);
    let left = (foot.x - width / 2.0).min(room.right() - width).max(room.left());
    let top = (foot.y + gap::M).min(room.bottom() - size::BAR).max(room.top());
    let rect = Rect::from_min_size(pos2(left, top), vec2(width, size::BAR));
    let look = Look::of(ui);
    ui.painter().add(egui::Shadow { offset: [0, 2], blur: 10, spread: 0, color: look.ink.gamma_multiply(0.15) }.as_shape(rect, size::RADIUS_MENU));
    ui.painter().rect(rect, size::RADIUS_MENU, look.pane, look.rule(), egui::StrokeKind::Inside);
    // What lies behind the bar takes none of its clicks.
    let _ = ui.interact(rect, egui::Id::unique("bar at the letter"), Sense::click_and_drag());
    halves(ui, rect, parts, registry, cx);
}
