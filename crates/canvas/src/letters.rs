//! The lines: every letter black but the open one, the ground and the blue edge of the line one works in, kerning, and the
//! text cursor.

use egui::{Align2, FontId, Rect, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::Glyph;
use glyphcraft_kit::{Tool, View, gap, icons, size};
use glyphcraft_widgets::color_paint;

use crate::open::Open;
use crate::plan::{Letter, Row};
use crate::{NUMBERS, Page, behind, matching};

/// The width of the blue edge.
const EDGE: f32 = 3.0;
/// The largest size a letter of the window's own font is drawn in; larger ones are that one, stretched.
const LARGEST: f32 = 600.0;

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, bare: bool) {
    let (Some(doc), Some(tab)) = (page.cx.doc(), page.cx.tab()) else { return };
    let painter = ui.painter();
    let typing = page.cx.tool() == Tool::Text;
    let open = tab.open_place().filter(|_| !typing && !bare);
    if tab.view() == View::AllLines {
        for row in page.plan.rows.iter().filter(|row| row.line == tab.line_now()) {
            let ground = page.screen(0.0, row.top).y..=page.screen(0.0, row.bottom).y;
            painter.rect_filled(Rect::from_x_y_ranges(page.room.x_range(), ground), 0.0, page.look.pane.gamma_multiply(0.6));
        }
    }
    if let Some(open) = Open::of(page).filter(|_| !bare) {
        behind::ground(painter, &open);
    }
    if let Some(open) = Open::of(page).filter(|open| open.layer.shapes.is_empty() && !bare) {
        pale(ui, page, doc, (open.glyph, &open.master.id), open.origin, open.scale as f32);
    }
    let alone = !bare && matching::is_on(page);
    for row in &page.plan.rows {
        let (top, bottom) = (page.screen(0.0, row.top).y, page.screen(0.0, row.bottom).y);
        if bottom < page.room.top() || top > page.room.bottom() {
            continue;
        }
        let scale = (row.scale * page.camera.scale) as f32;
        let here = tab.view() == View::AllLines && row.line == tab.line_now();
        if typing {
            kerning(ui, page, row, (top, bottom));
        }
        // The other masters stand where the neighbours of the open letter would.
        let alone = alone && open.is_some_and(|open| open.line == row.line);
        for letter in row.letters.iter().filter(|letter| !alone && letter.part_of.is_none()) {
            let at = page.screen(letter.x, letter.baseline);
            let advance = (letter.advance * page.camera.scale) as f32;
            // A letter may stick out of its box by about its height.
            if at.x > page.room.right() + (bottom - top) || at.x + advance < page.room.left() - (bottom - top) {
                continue;
            }
            for (glyph, x) in &letter.more {
                page.cx.letters.paint(painter, doc, glyph, &row.master, page.screen(*x, letter.baseline), scale, page.look.ink);
            }
            if Some(letter.at) == open {
                continue;
            }
            let room = Rect::from_min_max(pos2(at.x, top), pos2(at.x + advance, bottom));
            let Some(glyph) = doc.font.glyph(&letter.glyph) else {
                missing(ui, page, room, &letter.glyph);
                continue;
            };
            let colored = glyph.layer(&row.master).is_some_and(|layer| color_paint::paint(painter, page.cx, glyph, layer, at, scale, page.look.ink));
            if !colored && !pale(ui, page, doc, (glyph, &row.master), at, scale) {
                page.cx.letters.paint(painter, doc, &letter.glyph, &row.master, at, scale, page.look.ink);
            }
        }
        for at in tab.lines().get(row.line).into_iter().flat_map(|line| &line.placeholders) {
            if let Some(letter) = row.letters.iter().find(|letter| letter.at.letter == *at) {
                let (left, right) = (page.screen(letter.edges[0], 0.0).x, page.screen(letter.edges[1], 0.0).x);
                painter.hline(left.min(right) + 2.0..=left.max(right) - 2.0, bottom - 1.0, Stroke::new(2.0, page.look.hold.gamma_multiply(0.5)));
            }
        }
        for letter in &row.letters {
            let at = page.screen(letter.x, letter.baseline);
            if doc.font.glyph(&letter.glyph).is_some_and(|glyph| glyph.info.locked) {
                icons::paint(painter, pos2(at.x + (letter.advance * page.camera.scale) as f32 / 2.0, top + 9.0), "lock", 12.0, page.look.quiet);
            }
        }
        if page.cx.is_on(NUMBERS) {
            numbers(ui, page, doc, row, bottom);
        }
        if here {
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
    if tab.is_empty()
        && let Some((x, row)) = page.plan.caret(tab.caret().line, 0)
    {
        let at = pos2(page.screen(x, row.top).x + gap::M, (page.screen(x, row.top).y + page.screen(x, row.bottom).y) / 2.0);
        painter.text(at, Align2::LEFT_CENTER, "Type, or double-click a glyph at the left", FontId::proportional(size::WORDS), page.look.quiet);
    }
    if typing {
        cursor(ui, page);
    }
}

/// A letter nobody drew yet: its character in the window's own font.
fn pale(ui: &Ui, page: &Page<'_>, doc: &DocState, (glyph, master): (&Glyph, &str), at: egui::Pos2, scale: f32) -> bool {
    if page.cx.letters.outline(doc, &glyph.name, master).is_some_and(|path| !path.elements().is_empty()) {
        return false;
    }
    let character = glyph.unicodes.first().and_then(|code| char::from_u32(*code)).filter(|c| !c.is_control() && !c.is_whitespace());
    let em = scale * f32::from(doc.font.units_per_em);
    let Some(character) = character.filter(|_| em > 4.0 && em.is_finite()) else { return false };
    let points = em.min(LARGEST);
    let galley = ui.painter().layout_no_wrap(character.to_string(), FontId::proportional(points), page.look.pale);
    let ascent = galley.rows.first().and_then(|row| row.glyphs.first()).map_or(points * 0.8, |glyph| glyph.pos.y);
    let mut letter = egui::Shape::galley(egui::Pos2::ZERO - vec2(0.0, ascent), galley, page.look.pale);
    // In the middle of its box, whose width was set without looking at this face.
    let width = glyph.layer(master).map_or(0.0, |layer| layer.width as f32 * scale);
    let beside = (width - letter.visual_bounding_rect().width() * em / points) / 2.0;
    letter.transform(egui::emath::TSTransform::new(at.to_vec2() + vec2(if beside.is_finite() { beside } else { 0.0 }, 0.0), em / points));
    ui.painter().add(letter);
    true
}

/// Pale bars where kerning moved two letters: blue closer, yellow wider. The pair at the cursor is stronger and says its value.
fn kerning(ui: &Ui, page: &Page<'_>, row: &Row, (top, bottom): (f32, f32)) {
    let caret = page.cx.tab().map(|tab| tab.caret()).filter(|caret| caret.line == row.line);
    for letter in row.letters.iter().filter(|letter| letter.kern != 0.0) {
        // Closer: the letters share this room. Wider: it is empty.
        let ([edge, _], back) = (letter.edges, if letter.right_to_left() { -letter.kern } else { letter.kern });
        let (from, to) = (page.screen(edge - back, row.top).x, page.screen(edge, row.top).x);
        let here = caret.is_some_and(|caret| caret.at == letter.at.letter);
        let color = if letter.kern < 0.0 { page.look.side } else { page.look.wider };
        let bar = Rect::from_x_y_ranges(from.min(to)..=from.max(to).max(from.min(to) + 1.0), top..=bottom);
        ui.painter().rect_filled(bar, 0.0, if here { color } else { color.gamma_multiply(0.45) });
        if here && row.scale > 0.0 {
            let words = format!("{}", (letter.kern / row.scale).round());
            ui.painter().text(pos2(bar.center().x, bottom + 2.0), Align2::CENTER_TOP, words, FontId::proportional(size::SMALL), page.look.hold);
        }
    }
}

/// Left side, width and right side under each letter that has room for them.
fn numbers(ui: &Ui, page: &Page<'_>, doc: &DocState, row: &Row, bottom: f32) {
    let small = FontId::proportional(size::SMALL);
    let place = |letter: &Letter| {
        let left = page.screen(letter.left(), row.bottom).x;
        (left, left + (letter.advance * page.camera.scale) as f32)
    };
    for letter in row.letters.iter().filter(|letter| letter.part_of.is_none()) {
        let (left, right) = place(letter);
        if right < page.room.left() || left > page.room.right() {
            continue;
        }
        let width = letter.advance / row.scale;
        let bounds = page.cx.letters.outline(doc, &letter.glyph, &row.master).filter(|path| !path.elements().is_empty());
        let bounds = bounds.map(|path| kurbo::Shape::bounding_box(&*path));
        let words =
            |number: f64, at: Align2, x: f32, y: f32, color| ui.painter().text(pos2(x, y), at, format!("{}", number.round()), small.clone(), color);
        if right - left > 26.0 {
            words(width, Align2::CENTER_TOP, (left + right) / 2.0, bottom + 14.0, page.look.quiet);
        }
        if let Some(bounds) = bounds.filter(|_| right - left > 40.0) {
            words(bounds.x0, Align2::LEFT_TOP, left + 2.0, bottom + 1.0, page.look.text);
            words(width - bounds.x1, Align2::RIGHT_TOP, right - 2.0, bottom + 1.0, page.look.text);
        }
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
