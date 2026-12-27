//! The lines: every letter black but the open one, the blue edge of the line one works in, and the text cursor.

use egui::{Align2, FontId, Rect, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::{Tool, View, gap, size};

use crate::Page;

/// The width of the blue edge.
const EDGE: f32 = 3.0;

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, bare: bool) {
    let (Some(doc), Some(tab)) = (page.cx.doc(), page.cx.tab()) else { return };
    let painter = ui.painter();
    let typing = page.cx.tool() == Tool::Text;
    let open = tab.open_place().filter(|_| !typing && !bare);
    for row in &page.plan.rows {
        let (top, bottom) = (page.screen(0.0, row.top).y, page.screen(0.0, row.bottom).y);
        if bottom < page.room.top() || top > page.room.bottom() {
            continue;
        }
        let scale = (row.scale * page.camera.scale) as f32;
        for letter in row.letters.iter().filter(|letter| Some(letter.at) != open) {
            let at = page.screen(letter.x, letter.baseline);
            let advance = (letter.advance * page.camera.scale) as f32;
            // A letter may stick out of its box by about its height.
            if at.x > page.room.right() + (bottom - top) || at.x + advance < page.room.left() - (bottom - top) {
                continue;
            }
            if doc.font.glyph(&letter.glyph).is_none() {
                missing(ui, page, Rect::from_min_max(pos2(at.x, top), pos2(at.x + advance, bottom)), &letter.glyph);
                continue;
            }
            page.cx.letters.paint(painter, doc, &letter.glyph, &row.master, at, scale, page.look.ink);
        }
        if tab.view() == View::AllLines && row.line == tab.line_now() {
            painter.rect_filled(Rect::from_min_max(pos2(page.room.left(), top), pos2(page.room.left() + EDGE, bottom)), 0.0, page.look.hold);
        }
    }
    if tab.view() == View::AllLines
        && let Some(row) = page.plan.rows.iter().find(|row| row.line == tab.line_now())
        && let Some(line) = tab.lines().get(row.line)
    {
        let name = doc.font.master(&row.master).map_or("", |master| master.name.as_str());
        let at = page.screen(0.0, row.top);
        let words = format!("{name}  {}", line.size.round());
        painter.text(
            pos2(page.room.left() + EDGE + gap::S, at.y - gap::XS),
            Align2::LEFT_BOTTOM,
            words,
            FontId::proportional(size::SMALL),
            page.look.quiet,
        );
    }
    if typing {
        cursor(ui, page);
    }
}

/// A glyph the font doesn't have: its name in an empty box.
fn missing(ui: &Ui, page: &Page<'_>, rect: Rect, name: &str) {
    let rect = rect.shrink2(vec2(2.0, rect.height() * 0.2));
    ui.painter().rect_stroke(rect, 2.0, page.look.rule(), egui::StrokeKind::Inside);
    glyphcraft_kit::controls::words_in(ui, rect, name, FontId::proportional(size::SMALL), page.look.quiet, Align2::CENTER_CENTER);
}

fn cursor(ui: &Ui, page: &Page<'_>) {
    let Some(tab) = page.cx.tab() else { return };
    let caret = tab.caret();
    let Some((x, row)) = page.plan.caret(caret.line, caret.at) else { return };
    let (top, bottom) = (page.screen(x, row.top), page.screen(x, row.bottom));
    ui.painter().line_segment([top, bottom], Stroke::new(1.5, page.look.hold));
}
