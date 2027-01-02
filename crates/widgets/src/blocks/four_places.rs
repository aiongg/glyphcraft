//! The four places of a small family: Regular, Bold, Italic, Bold Italic. A filled place shows a letter of its style; one
//! without a style is dashed.

use egui::{Align2, Color32, FontId, Painter, Rect, Sense, Shape, Ui, pos2, vec2};
use glyphcraft_kit::controls::{fresh, words_in};
use glyphcraft_kit::{Look, gap, size, t};

const TILE: egui::Vec2 = egui::vec2(88.0, 66.0);
const NAMES: [&str; 4] = ["Regular", "Bold", "Italic", "Bold Italic"];

#[derive(Clone, Copy, Default)]
pub struct FamilyPlace {
    pub filled: bool,
    pub chosen: bool,
}

/// How wide the four places are.
pub fn four_places_wide() -> f32 {
    2.0 * TILE.x + gap::s()
}

/// `letter` draws the letter of a filled place. Gives the filled place that was clicked.
/// Bold is at the right of Regular in every language, as on the map of the masters.
pub fn four_places(ui: &mut Ui, places: [FamilyPlace; 4], letter: &dyn Fn(&Painter, usize, Rect, Color32)) -> Option<usize> {
    let (whole, _) = ui.allocate_exact_size(vec2(four_places_wide(), 2.0 * TILE.y + gap::s()), Sense::hover());
    let look = Look::of(ui);
    let mut clicked = None;
    for (at, (place, name)) in places.iter().zip(NAMES).enumerate() {
        let corner = whole.min + vec2((TILE.x + gap::s()) * (at % 2) as f32, (TILE.y + gap::s()) * (at / 2) as f32);
        let tile = Rect::from_min_size(corner, TILE);
        let response = ui.interact(tile, ui.scope_id().with(("family", at)), if place.filled { Sense::click() } else { Sense::hover() });
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, place.filled, place.chosen, t(name)));
        if place.filled {
            let ground = if place.chosen { look.edge } else { look.paper };
            ui.painter().rect(tile, size::RADIUS_MENU, ground, look.rule(), egui::StrokeKind::Inside);
            if response.has_focus() {
                ui.painter().rect_stroke(tile, size::RADIUS_MENU, egui::Stroke::new(2.0, look.hold), egui::StrokeKind::Inside);
            }
            letter(ui.painter(), at, Rect::from_min_max(tile.min + vec2(0.0, 4.0), pos2(tile.right(), tile.bottom() - 20.0)), look.text);
        } else {
            let edge = tile.shrink(0.5);
            let round = [edge.left_top(), edge.right_top(), edge.right_bottom(), edge.left_bottom(), edge.left_top()];
            ui.painter().extend(Shape::dashed_line(&round, egui::Stroke::new(1.0, look.pale), 4.0, 3.0));
        }
        let under = Rect::from_min_max(pos2(tile.left(), tile.bottom() - 20.0), tile.max);
        words_in(ui, under, name, FontId::proportional(size::WORDS), look.quiet, Align2::CENTER_CENTER);
        if response.clicked() {
            clicked = Some(at);
        }
    }
    clicked.filter(|_| fresh(ui))
}
