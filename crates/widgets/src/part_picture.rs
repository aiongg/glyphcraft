//! The pictures of the components and strokes of Han characters, from the data of `glyphdata::han_parts`.

use egui::{Color32, Painter, Rect, pos2};
use glyphcraft_geom::{BezPath, Point};
use glyphcraft_kit::engine::model::glyphdata::han_parts::{self, PICTURE, Picture};

/// Fills a picture into the largest square of `rect`. `false` when it is empty.
pub fn paint_of(painter: &Painter, picture: &Picture, rect: Rect, colour: Color32) -> bool {
    let mut path = BezPath::new();
    for outline in picture {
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

/// The picture of the stroke with this code point, else of the component whose glyph has this name. `false` when there is
/// none.
pub fn paint(painter: &Painter, name: &str, code_point: Option<u32>, rect: Rect, colour: Color32) -> bool {
    if let Some(picture) = code_point.and_then(han_parts::stroke_picture) {
        return paint_of(painter, picture, rect, colour);
    }
    // Every name of a component without a character has one of these forms.
    if !(name.starts_with("_part.cns") || han_parts::is_form(name)) {
        return false;
    }
    let list = han_parts::parts();
    list.named(name).and_then(|at| list.components.get(at)).is_some_and(|part| paint_of(painter, &part.picture, rect, colour))
}
