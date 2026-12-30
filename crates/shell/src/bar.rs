//! The control bar: at the left the letter, at the right the selection or the tool. What stands in each half is the app's.

use craft::ui::contract::BodyCx;
use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::cx::canvas_room;
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Cx, Look, Registry, gap, size};

use crate::app::App;
use crate::window::Parts;

/// The widest the floating bar is.
const WIDEST: f32 = 1040.0;
/// What it takes of the foot of the page: the bar and the room around it.
pub fn floating_high() -> f32 {
    size::bar() + 2.0 * gap::s()
}

pub fn show(ui: &mut Ui, _: &mut BodyCx<'_>, app: &mut App) {
    app.draw(|part| {
        let look = Look::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::bar()), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, look.pane);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
        halves(ui, rect, &mut part.window.parts, part.registry, &part.cx);
    });
}

fn halves(ui: &mut Ui, rect: Rect, parts: &mut Parts, registry: &Registry, cx: &Cx<'_>) {
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(gap::m(), 0.0))).layout(Layout::left_to_right(Align::Center)));
    row.set_clip_rect(rect);
    row.spacing_mut().item_spacing.x = 0.0;
    if let Some(letter) = parts.letter_bar(registry) {
        timed("bar: the letter", || letter.show(&mut row, cx));
    }
    if let Some(bar) = parts.bar(registry, cx) {
        timed("bar: the selection", || bar.show(&mut row, cx));
    }
}

/// The bar over the foot of `page`: that of the canvas while it draws lines, else of the page itself.
pub fn floating(ui: &mut Ui, page: Rect, lines: bool, parts: &mut Parts, registry: &Registry, cx: &Cx<'_>) {
    let room = canvas_room(ui).filter(|_| lines).map_or(page, |room| room.intersect(page)).shrink(gap::s());
    let width = room.width().min(WIDEST);
    let top = (room.bottom() - size::bar()).max(room.top());
    let rect = Rect::from_min_size(pos2(room.center().x - width / 2.0, top), vec2(width, size::bar()));
    let look = Look::of(ui);
    ui.painter().add(egui::Shadow { offset: [0, 2], blur: 10, spread: 0, color: look.ink.gamma_multiply(0.15) }.as_shape(rect, size::RADIUS_MENU));
    ui.painter().rect(rect, size::RADIUS_MENU, look.pane, look.rule(), egui::StrokeKind::Inside);
    // What lies behind the bar takes none of its clicks.
    let _ = ui.interact(rect, egui::Id::unique("floating control bar"), Sense::click_and_drag());
    halves(ui, rect, parts, registry, cx);
}
