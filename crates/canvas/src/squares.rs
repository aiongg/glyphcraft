//! 3.2.5 The square and the even grid behind a character such as 永, as *Font Info › Masters* sets them. They hide with the
//! heights.

use egui::{Rect, Stroke, StrokeKind, Ui};
use glyphcraft_kit::engine::cmd::widths::CJK_SCRIPTS;
use glyphcraft_kit::engine::model::metric;
use glyphcraft_kit::engine::model::shown_metrics::{glyph_script, param_number, script_param};
use glyphcraft_kit::{Value, json};
use glyphcraft_widgets::Asked;

use crate::open::Open;
use crate::{METRICS, Page, behind};

/// The sides of squares in percent of the em, with commas between them, and the most squares drawn.
const SQUARES: &str = "Square Guide";
const MOST_SQUARES: usize = 16;
/// The settings of a grid, or of a margin in another app's file, and the most rows or columns drawn.
const SETTINGS: [&str; 4] = ["CJK Guide", "CJK Grid", "CJK Grid Horizontal", "CJK Grid Vertical"];
const MOST: f64 = 100.0;

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, asked: &Asked) {
    let Some(open) = Open::of(page).filter(|_| page.cx.is_on(METRICS)) else { return };
    squares(ui, &open);
    let (own, font) = (&open.master.params, &open.doc.font.info.params);
    if !SETTINGS.iter().any(|name| own.all(name).next().is_some() || font.all(name).next().is_some()) {
        return;
    }
    let question = json!({ "glyph": open.glyph.name, "layer": open.layer.id });
    let Some(answer) = asked.get(ui, page.cx, "guide.displayLines", &question).filter(|answer| *answer.asked == question) else { return };
    let Some(square) = answer.get("cjk") else { return };
    let numbers = |key: &str| -> Option<[f64; 4]> {
        let list: Vec<f64> = square.get(key)?.as_array()?.iter().filter_map(|n| param_number(&n.to_string())).collect();
        list.try_into().ok()
    };
    let many = |key: &str| square.get(key).and_then(Value::as_f64).map_or(0.0, |n| n.clamp(0.0, MOST));
    let line = Stroke::new(1.0, page.look.drawn.height);
    let painter = ui.painter();
    if let Some([x0, y0, x1, y1]) = numbers("box") {
        let (whole, columns, rows) = (Rect::from_two_pos(open.at(x0, y0), open.at(x1, y1)), many("columns"), many("rows"));
        for column in 1..columns as u32 {
            let x = open.at(x0 + (x1 - x0) * f64::from(column) / columns, y0).x;
            painter.vline(x, whole.y_range(), line);
        }
        for row in 1..rows as u32 {
            let y = open.at(x0, y0 + (y1 - y0) * f64::from(row) / rows).y;
            painter.hline(whole.x_range(), y, line);
        }
        if columns > 0.0 || rows > 0.0 {
            painter.rect_stroke(whole, 0.0, line, StrokeKind::Middle);
        }
    }
    if let Some([x0, y0, x1, y1]) = numbers("guide") {
        painter.rect_stroke(Rect::from_two_pos(open.at(x0, y0), open.at(x1, y1)), 0.0, line, StrokeKind::Middle);
    }
}

/// Around the middle of the letter's box, between ascender and descender.
fn squares(ui: &Ui, open: &Open<'_>) {
    let (font, master) = (&open.doc.font, open.master);
    let script = glyph_script(open.glyph, behind::data());
    let script = script.as_deref().filter(|script| CJK_SCRIPTS.contains(script));
    let Some(sides) = script.and_then(|script| script_param(font, master, SQUARES, Some(script), true)) else { return };
    let (high, low) = (font.metric_pos(master, metric::ASCENDER, 800.0), font.metric_pos(master, metric::DESCENDER, -200.0));
    let (x, y) = (open.layer.width / 2.0, (high + low) / 2.0);
    let line = Stroke::new(1.0, open.page.look.drawn.height);
    for side in sides.split(',').take(MOST_SQUARES).filter_map(param_number).filter(|side| *side > 0.0) {
        let half = side / 200.0 * f64::from(font.units_per_em);
        let square = Rect::from_two_pos(open.at(x - half, y - half), open.at(x + half, y + half));
        ui.painter().rect_stroke(square, 0.0, line, StrokeKind::Middle);
    }
}
