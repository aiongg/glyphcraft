//! Metric lines, alignment zones and their names, behind the outlines (View › Show Metrics, View › Show More › Show Metrics Names).
//! A metric whose glyph scope leaves out the edited glyph is not drawn (`fontInfo.metrics.scopeHidesLine`); the
//! projection drops it.

use egui::{Align2, FontId, Pos2, Rect, Stroke};
use glyphcraft_geom::Point;

use super::super::layers::PaintCx;
use super::super::tokens::Tokens;

pub fn paint(cx: &PaintCx<'_>) {
    let Some(glyph) = cx.glyph().filter(|_| cx.display.metrics) else { return };
    let (rect, t) = (cx.rect, cx.tokens);
    let y = |v: f64| cx.camera.to_screen(Point::new(0.0, v)).y;
    let x = |v: f64| cx.camera.to_screen(Point::new(v, 0.0)).x;
    for (lo, hi) in &glyph.zones {
        let band = Rect::from_x_y_ranges(rect.x_range(), y(*hi)..=y(*lo));
        cx.painter.rect_filled(band.intersect(rect), 0.0, t.zone_fill);
    }
    let stroke = Stroke::new(t.metric_line_width, t.metric_line);
    for (name, at) in &glyph.lines {
        let at_y = y(*at);
        cx.painter.line_segment([Pos2::new(rect.left(), at_y), Pos2::new(rect.right(), at_y)], stroke);
        if let Some((name_y, align)) = name_at(at_y, rect.top(), t).filter(|_| cx.display.metrics_names) {
            cx.painter.text(
                Pos2::new(rect.left() + t.metric_name_inset + t.label_gap, name_y),
                align,
                if t.hollow.is_some() { name.clone() } else { format!("{name} {at}") },
                FontId::proportional(t.label_size),
                t.metric_name,
            );
        }
    }
    for side in [0.0, glyph.width] {
        cx.painter.line_segment([Pos2::new(x(side), y(glyph.descender)), Pos2::new(x(side), y(glyph.ascender))], stroke);
    }
}

/// Where the name of a line at `y` stands on a canvas whose upper edge is `top`: over the line, or under it where the
/// ruler at the top would cover the name. A line the ruler covers has none.
fn name_at(y: f32, top: f32, t: &Tokens) -> Option<(f32, Align2)> {
    let gap = t.label_gap / 2.0;
    let over = Some((y - gap, Align2::LEFT_BOTTOM));
    let ruler = top + t.metric_name_inset;
    if t.metric_name_inset <= 0.0 || y - 2.0 * gap - t.label_size >= ruler { over } else { (y >= ruler).then_some((y + gap, Align2::LEFT_TOP)) }
}
