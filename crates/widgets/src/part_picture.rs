//! The official pictures of the components of Han characters, from the data of `glyphdata::han_parts`.

use egui::{Color32, Painter, Rect, pos2};
use glyphcraft_geom::{BezPath, Point};
use glyphcraft_kit::engine::model::glyphdata::han_parts::{self, Component, PICTURE};

/// Fills the picture of `part` into the largest square of `rect`. `false` when it has none.
pub fn paint_of(painter: &Painter, part: &Component, rect: Rect, colour: Color32) -> bool {
    let mut path = BezPath::new();
    for outline in &part.picture {
        // y goes up in the outlines of a font, which is what is filled.
        let mut points = outline.iter().map(|&[x, y]| Point::new(f64::from(x), -f64::from(y)));
        let Some(first) = points.next() else { continue };
        path.move_to(first);
        points.for_each(|point| path.line_to(point));
        path.close_path();
    }
    if path.elements().is_empty() {
        return false;
    }
    let side = rect.width().min(rect.height());
    let corner = rect.center() - egui::vec2(side, side) / 2.0;
    glyphcraft_kit::letters::fill(painter, &path, pos2(corner.x, corner.y), side / PICTURE, colour);
    true
}

/// The picture of the component whose glyph has this name. `false` when there is none.
pub fn paint(painter: &Painter, name: &str, rect: Rect, colour: Color32) -> bool {
    // Every name of a component without a character has one of these forms.
    if !(name.starts_with("_part.cns") || han_parts::is_form(name)) {
        return false;
    }
    let list = han_parts::parts();
    list.named(name).and_then(|at| list.components.get(at)).is_some_and(|part| paint_of(painter, part, rect, colour))
}
