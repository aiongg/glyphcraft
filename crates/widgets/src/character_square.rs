//! 3.2.5 The square behind a character such as 永: its settings as the parameters give them, and its drawing, the same on the
//! canvas and in the picture of *Font Info › Masters*.

use std::sync::OnceLock;

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2};
use glyphcraft_kit::engine::cmd::widths::CJK_SCRIPTS;
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::model::shown_metrics::{glyph_script, param_number, script_param};
use glyphcraft_kit::engine::model::{Font, Glyph, Master};

/// The face box in percent of the square.
pub const FACE: f64 = 92.0;
/// The columns and the rows of the grid, and the most of each.
pub const GRID: u32 = 8;
const MOST_GRID: f64 = 100.0;
/// The most boxes a `Square Guide` draws.
const MOST_SQUARES: usize = 16;

pub const WIDTH: &str = "CJK Square Width";
pub const HEIGHT: &str = "CJK Square Height";
pub const INSET: &str = "CJK Guide";
pub const SQUARES: &str = "Square Guide";
pub const BOTH: &str = "CJK Grid";
pub const COLUMNS: &str = "CJK Grid Horizontal";
pub const ROWS: &str = "CJK Grid Vertical";
/// The parameters shown as a section of their own.
pub const KEYS: [&str; 7] = [WIDTH, HEIGHT, INSET, SQUARES, BOTH, COLUMNS, ROWS];

/// The script of a glyph whose characters stand in a square.
pub fn script(glyph: &Glyph) -> Option<String> {
    static DATA: OnceLock<Option<GlyphData>> = OnceLock::new();
    let data = DATA.get_or_init(|| GlyphData::new().ok()).as_ref();
    glyph_script(glyph, data).filter(|script| CJK_SCRIPTS.contains(&script.as_str()))
}

/// What is set for the square; what nothing states is as at the start.
pub struct Square {
    pub width: Option<f64>,
    pub height: Option<f64>,
    /// The face box in percent of the square, from `CJK Guide`.
    face: Option<f64>,
    /// The sides of the boxes of a `Square Guide`, in percent of the em.
    pub sides: Vec<f64>,
    pub columns: u32,
    pub rows: u32,
}

impl Square {
    pub fn read(font: &Font, master: &Master, script: Option<&str>) -> Square {
        let text = |name: &str| script_param(font, master, name, script, true);
        let number = |name: &str| text(name).as_deref().and_then(param_number);
        let divisions = |name: &str| number(name).or_else(|| number(BOTH)).filter(|n| (0.0..=MOST_GRID).contains(n));
        let size = |name: &str| number(name).filter(|n| *n >= 1.0);
        let sides = text(SQUARES).unwrap_or_default();
        Square {
            width: size(WIDTH),
            height: size(HEIGHT),
            face: number(INSET).filter(|n| (0.0..50.0).contains(n)).map(|inset| 100.0 - 2.0 * inset),
            sides: sides.split(',').take(MOST_SQUARES).filter_map(param_number).filter(|side| *side > 0.0).collect(),
            columns: divisions(COLUMNS).map_or(GRID, |n| n.round() as u32),
            rows: divisions(ROWS).map_or(GRID, |n| n.round() as u32),
        }
    }

    /// The face box in percent: a `Square Guide` states it where no `CJK Guide` does.
    pub fn face(&self) -> f64 {
        self.face.or_else(|| self.sides.first().copied()).unwrap_or(FACE)
    }

    /// Whether the face box is the first of the `Square Guide`.
    pub fn face_is_a_side(&self) -> bool {
        self.face.is_none() && !self.sides.is_empty()
    }
}

/// The letter the square stands behind, in font units.
pub struct Body {
    pub advance: f64,
    pub ascender: f64,
    pub descender: f64,
    pub em: f64,
}

pub struct Colors {
    pub grid: Color32,
    /// The center lines; the square and the face box are paler.
    pub line: Color32,
}

/// Draws the square. A row of the grid gives way where one of the `heights` is close to it, so that the baseline is not taken
/// for the grid, and where a number of a height stands (`written`). The center lines reach `beyond` points past the square.
pub fn paint(
    painter: &Painter,
    square: &Square,
    body: &Body,
    at: &dyn Fn(f64, f64) -> Pos2,
    colors: &Colors,
    heights: &[f64],
    written: &[Rect],
    beyond: f32,
) {
    let width = square.width.unwrap_or(body.advance);
    let height = square.height.unwrap_or(body.ascender - body.descender);
    let (x, y) = (body.advance / 2.0, (body.ascender + body.descender) / 2.0);
    let (left, bottom) = (x - width / 2.0, y - height / 2.0);
    let around = |wide: f64, high: f64| Rect::from_two_pos(at(x - wide / 2.0, y - high / 2.0), at(x + wide / 2.0, y + high / 2.0));
    // The corners of such a box, which leans where `at` does.
    let corners = |wide: f64, high: f64| {
        let [left, right, low, top] = [x - wide / 2.0, x + wide / 2.0, y - high / 2.0, y + high / 2.0];
        [at(left, top), at(right, top), at(right, low), at(left, low), at(left, top)]
    };
    let slants = at(left, bottom).x != at(left, bottom + height).x;
    let outline = |wide: f64, high: f64, stroke: Stroke| {
        if slants {
            painter.add(Shape::line(corners(wide, high).to_vec(), stroke));
        } else {
            painter.rect_stroke(around(wide, high), 0.0, stroke, StrokeKind::Middle);
        }
    };
    let whole = around(width, height);
    if !(width > 0.0 && height > 0.0 && whole.is_finite() && whole.width() < 1e6 && whole.height() < 1e6) {
        return;
    }
    let thin = Stroke::new(1.0, colors.grid);
    // The middle of an even count is a center line.
    for column in (1..square.columns).filter(|column| column * 2 != square.columns) {
        let x = left + width * f64::from(column) / f64::from(square.columns);
        painter.line_segment([at(x, bottom + height), at(x, bottom)], thin);
    }
    for row in (1..square.rows).filter(|row| row * 2 != square.rows) {
        let line = bottom + height * f64::from(row) / f64::from(square.rows);
        if heights.iter().any(|height| (height - line).abs() < body.em / 100.0) {
            continue;
        }
        let (start, end) = (at(left, line), at(left + width, line));
        let past = written.iter().filter(|number| number.y_range().contains(start.y)).map(Rect::right);
        let from = past.fold(start.x, f32::max);
        painter.hline(from..=end.x, start.y, thin);
    }
    let edge = Stroke::new(1.0, colors.line.gamma_multiply(0.6));
    outline(width, height, edge);
    let (wide, high) = if square.face_is_a_side() {
        let side = square.face() / 100.0 * body.em;
        (side, side)
    } else {
        (width * square.face() / 100.0, height * square.face() / 100.0)
    };
    let face = around(wide, high);
    // A box far larger than the window would have too many dashes.
    if face.width() + face.height() < 20_000.0 {
        painter.extend(Shape::dashed_line(&corners(wide, high), edge, 4.0, 3.0));
    }
    for side in square.sides.iter().skip(usize::from(square.face_is_a_side())) {
        let side = side / 100.0 * body.em;
        outline(side, side, edge);
    }
    let center = Stroke::new(1.5, colors.line);
    // The upright one leans with the box, and reaches `beyond` points past it along its own way.
    let (top, foot) = (at(x, y + height / 2.0), at(x, y - height / 2.0));
    let along = (top - foot) / (foot.y - top.y).abs().max(1.0) * beyond;
    painter.line_segment([top + along, foot - along], center);
    let (from, to) = (at(left, y), at(left + width, y));
    painter.line_segment([pos2(from.x - beyond, from.y), pos2(to.x + beyond, to.y)], center);
}

#[cfg(test)]
mod tests {
    use glyphcraft_kit::engine::model::plist::Value;

    use super::*;

    #[test]
    fn the_parameters_of_another_apps_file_are_read() {
        let mut font = Font::new("Test");
        let text = |text: &str| Value::String(text.into());
        std::sync::Arc::make_mut(&mut font.info).params.set(SQUARES, text("80, 92"));
        let read = |font: &Font| {
            let master = font.masters.iter().next().map(|master| Square::read(font, master, Some("han")));
            master.map(|square| (square.face(), square.face_is_a_side(), square.columns, square.rows))
        };
        assert_eq!(read(&font), Some((80.0, true, GRID, GRID)));
        std::sync::Arc::make_mut(&mut font.info).params.set(INSET, text("han:6"));
        std::sync::Arc::make_mut(&mut font.info).params.set(BOTH, text("han: 3"));
        std::sync::Arc::make_mut(&mut font.info).params.set(ROWS, text("0"));
        assert_eq!(read(&font), Some((88.0, false, 3, 0)));
    }
}
