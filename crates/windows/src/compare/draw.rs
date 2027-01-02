//! The letters and signs the window draws: two versions on top of each other, a kerning pair, the arrows.

use egui::{Align2, Color32, FontId, Painter, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{Look, size, unsorted};
use kurbo::Shape as _;

use super::data::{ANCHORS, GlyphRow, Made, anchors_of};

/// The first and the second font of two. Both stay apart from a light and from a dark ground.
pub const BLUE: Color32 = Color32::from_rgb(0x4a, 0x90, 0xd9);
pub const ORANGE: Color32 = Color32::from_rgb(0xe0, 0x9a, 0x3e);
const SIDE_COLORS: [Color32; 2] = [BLUE, ORANGE];
/// The em in a tile, and where the letters stand in it, from its top.
const EM: f32 = 112.0;
const BASELINE: f32 = 85.0;
/// The side of an arrow's button.
pub const ARROW: f32 = 22.0;

/// What both letters share.
fn shared(look: &Look) -> Color32 {
    // Opaque: the two colors below must not show through.
    look.paper.lerp_to_gamma(look.text, 0.82)
}

/// The letter of the first two columns in `tile`, one on top of the other.
pub fn overlay(painter: &Painter, look: &Look, made: &Made, row: &GlyphRow, tile: Rect, anchors: bool) {
    let name = row.name.as_str();
    let outlines = [made.outline(0, name), made.outline(1, name)];
    let widths: [f32; 2] = std::array::from_fn(|at| {
        let column = made.columns.get(at);
        column.and_then(|column| column.layer(name).map(|(_, layer)| (layer.width * column.to_em()) as f32)).unwrap_or(0.0)
    });
    // Both stand on one origin, as they would in a text; a wide one is made to fit.
    let wide = widths[0].max(widths[1]);
    let mut across = [0.0_f32, wide];
    let mut up = [0.0_f32, 0.0];
    for path in outlines.iter().flatten().filter(|path| !path.elements().is_empty()) {
        let bounds = path.bounding_box();
        across = [across[0].min(bounds.x0 as f32), across[1].max(bounds.x1 as f32)];
        up = [up[0].min(bounds.y0 as f32), up[1].max(bounds.y1 as f32)];
    }
    let span = (across[1] - across[0]).max(1.0);
    // A tall or a deep glyph is made smaller too: it stays inside the tile and above its name.
    let tall = (BASELINE - 5.0) / up[1].max(1.0);
    let deep = 34.0 / (-up[0]).max(1.0);
    let scale = (EM / 1000.0).min((tile.width() - 10.0) / span).min(tall).min(deep);
    let left = tile.center().x - (across[0] + across[1]) / 2.0 * scale;
    let at = pos2(left, tile.top() + BASELINE);
    let painter = painter.with_clip_rect(painter.clip_rect().intersect(tile));
    let both = row.has.first() == Some(&true) && row.has.get(1) == Some(&true);
    let drawn_alike = outlines[0] == outlines[1];
    match &outlines {
        [Some(a), Some(b)] if both && !drawn_alike => {
            fill(&painter, a, at, scale, BLUE);
            fill(&painter, b, at, scale, ORANGE);
            fill(&painter, &made.common(name), at, scale, shared(look));
        }
        [Some(a), _] if both => fill(&painter, a, at, scale, shared(look)),
        [a, b] => {
            for (path, color) in [a, b].into_iter().zip(SIDE_COLORS) {
                if let Some(path) = path {
                    fill(&painter, path, at, scale, color);
                }
            }
        }
    }
    // The same drawing in another width: the two sides of each.
    if both && drawn_alike && widths[0] != widths[1] {
        let high = tile.top() + 14.0..=tile.top() + BASELINE + 16.0;
        for (width, color) in widths.into_iter().zip(SIDE_COLORS) {
            painter.vline(left + width * scale, high.clone(), Stroke::new(1.0, color));
        }
        painter.vline(left, high, Stroke::new(1.0, shared(look)));
    }
    if anchors && both && row.differs(ANCHORS) {
        let all: [Vec<(&str, f64, f64)>; 2] = std::array::from_fn(|side| {
            let layer = made.columns.get(side).and_then(|column| column.layer(name).map(|(_, layer)| (column.to_em(), layer)));
            layer.map_or_else(Vec::new, |(em, layer)| anchors_of(layer).into_iter().map(|one| (one.0, one.1 * em, one.2 * em)).collect())
        });
        for (side, color) in SIDE_COLORS.into_iter().enumerate() {
            let other = all.get(1 - side.min(1));
            for one in all.get(side).into_iter().flatten().filter(|one| other.is_none_or(|other| !other.contains(one))) {
                painter.circle_filled(pos2(left + one.1 as f32 * scale, at.y - one.2 as f32 * scale), 2.5, color);
            }
        }
    }
}

/// The letter of one column, in the middle of `room`, with `em` points for the em.
pub fn letter(painter: &Painter, made: &Made, column: usize, name: &str, room: Rect, em: f32, color: Color32) {
    let Some(path) = made.outline(column, name).filter(|path| !path.elements().is_empty()) else { return };
    let bounds = path.bounding_box();
    let scale = (em / 1000.0).min(room.width() / (bounds.width() as f32).max(1.0));
    let middle = ((bounds.x0 + bounds.x1) / 2.0) as f32;
    let line = room.center().y + em * 0.26;
    let scale = scale.min((line - room.top() - 1.0) / (bounds.y1 as f32).max(1.0));
    let at = pos2(room.center().x - middle * scale, line);
    fill(&painter.with_clip_rect(painter.clip_rect().intersect(room)), &path, at, scale, color);
}

/// Two letters as the font of the column sets them, `value` of its units apart from where they would stand.
pub fn pair(painter: &Painter, made: &Made, column: usize, pair: &(String, String, f64), room: Rect, color: Color32) {
    let Some(of) = made.columns.get(column) else { return };
    let scale = 34.0 / 1000.0;
    let advance = of.layer(&pair.0).map_or(0.0, |(_, layer)| (layer.width * of.to_em()) as f32);
    let painter = painter.with_clip_rect(painter.clip_rect().intersect(room));
    let line = room.center().y + 10.0;
    let second = (advance + (pair.2 * of.to_em()) as f32) * scale;
    for (name, x) in [(&pair.0, 0.0), (&pair.1, second)] {
        if let Some(path) = made.outline(column, name) {
            fill(&painter, &path, pos2(room.left() + x, line), scale, color);
        }
    }
}

/// The frame of a glyph that a font lacks.
pub fn missing(painter: &Painter, rect: Rect, color: Color32) {
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
    painter.extend(Shape::dashed_line(&corners, Stroke::new(1.5, color), 4.0, 3.0));
}

/// The button with an arrow to the left or right, at `rect`; `tip` names it.
pub fn arrow(ui: &mut Ui, id: egui::Id, rect: Rect, to_right: bool, tip: &str) -> Response {
    let look = Look::of(ui);
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let ground = if response.hovered() { look.hover } else { look.paper };
    let edge = if response.has_focus() { Stroke::new(2.0, look.hold) } else { Stroke::new(1.0, look.edge) };
    ui.painter().rect(rect, size::RADIUS - 1.0, ground, edge, StrokeKind::Inside);
    let middle = rect.center();
    let way = if to_right { 1.0 } else { -1.0 };
    let tip_at = middle + vec2(5.0 * way, 0.0);
    let ink = Stroke::new(1.4, look.text);
    ui.painter().line_segment([middle - vec2(5.0 * way, 0.0), tip_at], ink);
    ui.painter().line(vec![tip_at + vec2(-3.5 * way, -3.5), tip_at, tip_at + vec2(-3.5 * way, 3.5)], ink);
    response.on_hover_text(tip)
}

/// A line of words, cut where it doesn't fit, with all of it under the pointer when it is long.
pub fn line(ui: &Ui, rect: Rect, words: &str, color: Color32) {
    glyphcraft_kit::controls::words_in(ui, rect, unsorted(words), FontId::proportional(size::WORDS), color, Align2::LEFT_CENTER);
}
