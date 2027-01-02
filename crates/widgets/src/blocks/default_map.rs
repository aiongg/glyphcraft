//! Masters in a grid, each drawn with a letter of its own: the default one has a frame in color, one that is left out is
//! gray. A click on a master says which.

use egui::{Color32, Painter, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::fresh;
use glyphcraft_kit::{Look, fill, gap, own, size};

const CELL: egui::Vec2 = egui::vec2(46.0, 36.0);

pub struct DefaultMaster<'a> {
    pub name: &'a str,
    pub column: usize,
    pub row: usize,
    pub default: bool,
    pub left_out: bool,
}

/// `letter` draws the letter of a master in its place. Gives the master that was clicked; the default one takes no click.
/// The columns go from the left in every language, as on the map of the masters.
pub fn default_map(ui: &mut Ui, masters: &[DefaultMaster<'_>], letter: &dyn Fn(&Painter, usize, Rect, Color32)) -> Option<usize> {
    let columns = masters.iter().map(|master| master.column).max()?.saturating_add(1);
    let rows = masters.iter().map(|master| master.row).max()?.saturating_add(1);
    let inside = vec2(CELL.x * columns as f32, CELL.y * rows as f32);
    let (whole, _) = ui.allocate_exact_size(inside + vec2(2.0 * gap::s(), 2.0 * gap::s()), Sense::hover());
    let look = Look::of(ui);
    ui.painter().rect(whole, size::RADIUS_MENU, look.paper, look.rule(), egui::StrokeKind::Inside);
    let mut clicked = None;
    for (at, master) in masters.iter().enumerate() {
        let corner = whole.min + vec2(gap::s(), gap::s()) + vec2(CELL.x * master.column as f32, CELL.y * master.row as f32);
        let place = Rect::from_min_size(pos2(corner.x, corner.y), CELL).shrink(1.0);
        let sense = if master.default { Sense::hover() } else { Sense::click() };
        let response = ui.interact(place, ui.scope_id().with(("default map", at)), sense);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, !master.default, !master.left_out, master.name));
        if master.default {
            ui.painter().rect_stroke(place, size::RADIUS, egui::Stroke::new(2.0, look.hand), egui::StrokeKind::Inside);
        } else if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(place, size::RADIUS, look.hover);
        }
        letter(ui.painter(), at, place, if master.left_out { look.pale } else { look.text });
        if response.clicked() {
            clicked = Some(at);
        }
        let tip = if master.default {
            fill!("{name}: the default", name = master.name)
        } else if master.left_out {
            fill!("{name}: left out", name = master.name)
        } else {
            own(master.name)
        };
        response.on_hover_text(tip.shown());
    }
    clicked.filter(|_| fresh(ui))
}
