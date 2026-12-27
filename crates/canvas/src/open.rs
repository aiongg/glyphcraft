//! The open letter: its box and heights, the pale fill, the outline, nodes and handles.

use egui::{Align2, FontId, Shape, Stroke, Ui, pos2};
use glyphcraft_kit::engine::model;
use glyphcraft_kit::engine::model::shown_metrics::shown_metrics;
use glyphcraft_kit::letters::flatten;
use glyphcraft_kit::{Tool, size};
use kurbo::Affine;

use crate::hand::Hand;
use crate::{METRICS, Page, marks, nodes};

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, hand: &Hand) {
    let cx = page.cx;
    if cx.tool() == Tool::Text {
        return;
    }
    let (Some(doc), Some(tab)) = (cx.doc(), cx.tab()) else { return };
    let Some((row, letter)) = tab.open_place().and_then(|place| page.plan.letter(place)) else { return };
    let (Some(glyph), Ok(master)) = (doc.font.glyph(&letter.glyph), doc.font.master(&row.master)) else { return };
    let Some(layer) = glyph.layers.iter().find(|layer| layer.id == row.master) else { return };
    let painter = ui.painter();
    let look = &page.look;
    let scale = row.scale * page.camera.scale;
    let origin = page.screen(letter.x, letter.baseline);
    let at = |x: f64, y: f64| pos2(origin.x + (x * scale) as f32, origin.y - (y * scale) as f32);
    let (left, right) = (origin.x, at(layer.width, 0.0).x);

    if cx.is_on(METRICS) {
        let line = Stroke::new(1.0, look.level);
        let heights = shown_metrics(&doc.font, master, glyph, None);
        for metric in &heights {
            let y = at(0.0, metric.y).y;
            painter.hline(left..=right, y, line);
            // The numbers of the heights only where there is room for them.
            if scale > 0.3 {
                let words = format!("{}", metric.y.round());
                painter.text(pos2(left - 4.0, y), Align2::RIGHT_CENTER, words, FontId::proportional(size::SMALL), look.quiet);
            }
        }
        let y = |pick: fn(f64, f64) -> f64| heights.iter().map(|metric| metric.y).reduce(pick);
        if let Some((low, high)) = y(f64::min).zip(y(f64::max)) {
            let sides = at(0.0, high).y..=at(0.0, low).y;
            painter.vline(left, sides.clone(), line);
            painter.vline(right, sides, line);
        }
    }

    cx.letters.paint(painter, doc, &letter.glyph, &row.master, origin, scale as f32, look.ink.gamma_multiply(0.12));
    let placed = Affine::new([scale, 0.0, 0.0, -scale, f64::from(origin.x), f64::from(origin.y)]);
    if let Some(path) = cx.letters.outline(doc, &letter.glyph, &row.master) {
        for contour in flatten(&path, placed) {
            painter.add(Shape::line(contour, Stroke::new(1.0, look.ink)));
        }
    }
    for shape in &layer.shapes {
        if let model::Shape::Path(path) = shape
            && let Some(drawn) = nodes::drawn_way(path)
        {
            for contour in flatten(&drawn, placed) {
                painter.add(Shape::line(contour, Stroke::new(1.0, look.level)));
            }
        }
    }
    painter.extend(nodes::shapes(
        layer,
        &tab.selection,
        hand.focus.as_deref(),
        (page.em(row), page.little_room(row, letter)),
        look,
        &at,
        painter.clip_rect(),
    ));
    marks::paint(ui, page, &hand.overlays, &at);
}
