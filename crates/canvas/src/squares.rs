//! 3.2.5 The square behind a character such as 永, with its face box, grid and center lines. *View › Show › Character
//! Square* switches it.

use egui::{FontId, Rect, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::engine::model::metric;
use glyphcraft_kit::engine::model::shown_metrics::shown_metrics;
use glyphcraft_kit::{gap, size};
use glyphcraft_widgets::character_square::{self, Body, Colors, Square};

use crate::open::Open;
use crate::{CHARACTER_SQUARE, METRICS, Page, behind, lean};

/// The room a number of a height takes on the screen.
const NUMBER: egui::Vec2 = vec2(32.0, 15.0);

/// The square the open letter stands in, where one is drawn.
fn square(open: &Open<'_>) -> Option<Square> {
    let script = character_square::script(open.glyph).filter(|_| open.page.cx.is_on(CHARACTER_SQUARE))?;
    let square = Square::read(&open.doc.font, open.master, Some(&script));
    // A mark without a width of its own stands in another character's square.
    let em = f64::from(open.doc.font.units_per_em);
    (!behind::is_thin(open.layer.width, em) || square.width.is_some()).then_some(square)
}

pub(crate) fn shows(open: &Open<'_>) -> bool {
    square(open).is_some()
}

pub(crate) fn paint(ui: &Ui, page: &Page<'_>) {
    let Some(open) = Open::of(page) else { return };
    let Some(square) = square(&open) else { return };
    let (font, master) = (&open.doc.font, open.master);
    let em = f64::from(font.units_per_em);
    let body = Body {
        advance: open.layer.width,
        ascender: font.metric_pos(master, metric::ASCENDER, 800.0),
        descender: font.metric_pos(master, metric::DESCENDER, -200.0),
        em,
    };
    let heights: Vec<f64> =
        if page.cx.is_on(METRICS) { shown_metrics(font, master, open.glyph, behind::data()).iter().map(|line| line.y).collect() } else { Vec::new() };
    // Where the numbers of the heights stand: that of the highest one below its line, the others above theirs.
    let highest = heights.iter().copied().fold(f64::MIN, f64::max);
    let left = open.at(behind::sides(&open).0, 0.0).x;
    let written: Vec<Rect> = heights
        .iter()
        .map(|&height| {
            let y = open.at(0.0, height).y;
            let left = left + (open.shift(height) * open.scale) as f32;
            let top = if height >= highest { y } else { y - NUMBER.y };
            Rect::from_min_size(pos2(left, top), vec2(gap::xs() + NUMBER.x, NUMBER.y))
        })
        .collect();
    let drawn = &page.look.drawn;
    let colors = Colors { grid: drawn.grid, line: drawn.square };
    let beyond = ((em * open.scale) as f32 * 0.025).min(14.0);
    character_square::paint(ui.painter(), &square, &body, &|x, y| open.boxed(x, y), &colors, &heights, &written, beyond);
    // The baseline, told from the grid: a second, gray line along the one of the heights.
    if heights.contains(&0.0) {
        let (from, to, y) = (open.boxed(0.0, 0.0).x, open.boxed(open.layer.width, 0.0).x, open.at(0.0, 0.0).y);
        ui.painter().hline(from..=to, y + 1.0, Stroke::new(1.0, page.look.quiet.gamma_multiply(0.8)));
    }
    let (width, height) = (square.width.unwrap_or(body.advance), square.height.unwrap_or(body.ascender - body.descender));
    let (x, y) = (body.advance / 2.0, (body.ascender + body.descender) / 2.0);
    lean::guides(ui.painter(), &open, &[x - width / 2.0, x + width / 2.0], (y - height / 2.0, y + height / 2.0));
    // A piece of the paper under each number of a height, where one is written, so that no line runs through it.
    let (from, to) = behind::sides(&open);
    let box_wide = open.at(to, 0.0).x - open.at(from, 0.0).x;
    if page.em(open.row) <= behind::ROOMY || box_wide < behind::LEAST_BOX {
        return;
    }
    for (&height, place) in heights.iter().zip(&written) {
        let number = format!("{}", height.round());
        let wide = ui.painter().layout_no_wrap(number, FontId::proportional(size::SMALL), page.look.quiet).size().x;
        let patch =
            Rect::from_min_max(pos2(place.left() + 2.0, place.top() + 1.0), pos2(place.left() + gap::xs() + wide + 1.0, place.bottom() - 1.0));
        ui.painter().rect_filled(patch, 0.0, page.look.paper);
    }
}
