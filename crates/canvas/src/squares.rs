//! 3.2.5 The square behind a character such as 永, with its face box, grid and center lines. *View › Show › Character
//! Square* switches it.

use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_kit::engine::model::metric;
use glyphcraft_kit::engine::model::shown_metrics::shown_metrics;
use glyphcraft_kit::gap;
use glyphcraft_widgets::character_square::{self, Body, Colors, Square};

use crate::open::Open;
use crate::{CHARACTER_SQUARE, METRICS, Page, behind};

/// The room a number of a height takes on the screen.
const NUMBER: egui::Vec2 = vec2(32.0, 15.0);

pub(crate) fn paint(ui: &Ui, page: &Page<'_>) {
    let Some(open) = Open::of(page).filter(|_| page.cx.is_on(CHARACTER_SQUARE)) else { return };
    let Some(script) = character_square::script(open.glyph) else { return };
    let (font, master) = (&open.doc.font, open.master);
    let square = Square::read(font, master, Some(&script));
    let em = f64::from(font.units_per_em);
    // A mark without a width of its own stands in another character's square.
    if behind::is_thin(open.layer.width, em) && square.width.is_none() {
        return;
    }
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
            let top = if height >= highest { y } else { y - NUMBER.y };
            Rect::from_min_size(pos2(left, top), vec2(gap::XS + NUMBER.x, NUMBER.y))
        })
        .collect();
    let drawn = &page.look.drawn;
    let colors = Colors { grid: drawn.grid, line: drawn.square };
    let beyond = ((em * open.scale) as f32 * 0.025).min(14.0);
    character_square::paint(ui.painter(), &square, &body, &|x, y| open.at(x, y), &colors, &heights, &written, beyond);
}
