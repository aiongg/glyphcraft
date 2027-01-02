//! The lines: every letter black but the open one, the ground of the line one works in, kerning, and the
//! text cursor.

use egui::{Align2, FontId, Rect, Stroke, Ui, pos2, vec2};
use glyphcraft_components::undrawn::{layer_or_stand_in, nearest_drawn};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::{Glyph, Layer, LayerSide, Shape};
use glyphcraft_kit::faces::{self, Face};
use glyphcraft_kit::{DraggedLine, gap, icons, size, unsorted};
use glyphcraft_widgets::fields::Num;
use glyphcraft_widgets::{color_letters, color_paint};

use crate::open::Open;
use crate::plan::{Flow, Letter, Row};
use crate::{NUMBERS, Page, behind, editing, gaps, matching};

/// The largest size a letter of the window's own font is drawn in; larger ones are that one, stretched.
const LARGEST: f32 = 600.0;

/// The width of the field of a line's size.
const SIZE_FIELD: f32 = 64.0;
/// The sizes a line can have, in points for one em.
const SIZES: std::ops::RangeInclusive<f64> = 8.0..=2000.0;

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, bare: bool) {
    let (Some(doc), Some(tab)) = (page.cx.doc(), page.cx.tab()) else { return };
    let painter = ui.painter();
    let typing = page.cx.types_line();
    let open = tab.open_place().filter(|_| !typing && !bare);
    let (large, inside) = (page.large(), editing::sets_apart(page));
    // Beside an open component or background only that is worked on, and all else is pale.
    let ink = if inside { page.look.ink.gamma_multiply(editing::REST) } else { page.look.ink };
    let mut faint = painter.clone();
    if inside {
        faint.set_opacity(editing::REST);
    }
    if !large && !inside {
        for row in page.plan.rows.iter().filter(|row| Some(row.line) == page.cx.line_now()) {
            painter.rect_filled(page.band(row.top, row.bottom), 0.0, page.look.ground());
        }
    }
    if typing {
        selected(ui, page);
        if let Some(gaps) = page.gaps {
            gaps.rooms(ui, page);
        }
    }
    if let Some(open) = Open::of(page).filter(|_| !bare) {
        behind::ground(painter, &open);
    }
    if let Some(open) = Open::of(page).filter(|open| !bare && is_begun(&open.layer) && crate::open::traced_over(open).is_none()) {
        // Behind an empty background stands the letter itself.
        let letter = (open.glyph.as_ref(), open.master.id.as_str());
        if open.side == LayerSide::Foreground || !is_drawn(page, doc, letter) {
            sample(ui, page, doc, letter, open.origin, open.scale as f32);
        }
    }
    let alone = !bare && matching::is_on(page);
    for row in &page.plan.rows {
        if !page.band(row.head, row.deep).intersects(page.room) {
            continue;
        }
        let columns = page.plan.flow.columns();
        let bottom = page.screen(0.0, row.bottom).y;
        // A letter may stick out of its box by about the width of its row.
        let near = page.room.expand(page.band(row.top, row.bottom).size().min_elem());
        let scale = (row.scale * page.camera.scale) as f32;
        if typing {
            kerning(ui, page, row);
        }
        // The other masters stand where the neighbours of the open letter would.
        let alone = alone && open.is_some_and(|open| open.line == row.line);
        for letter in row.letters.iter().filter(|letter| !alone && letter.part_of.is_none()) {
            let room = page.area((letter.x, row.top), (letter.x + letter.advance, row.bottom));
            if !near.intersects(room) {
                continue;
            }
            let (x, y) = letter.origin();
            let at = page.screen(x, y);
            for more in &letter.more {
                let at = page.screen(more.x, more.baseline);
                if letter.lies() {
                    page.cx.letters.paint_turned(painter, doc, &more.glyph, &letter.master, at, scale, ink);
                } else if !color_letters::colored(&faint, doc, (&more.glyph, &letter.master), at, scale, page.look.ink) {
                    page.cx.letters.paint(painter, doc, &more.glyph, &letter.master, at, scale, ink);
                }
            }
            if Some(letter.at) == open {
                continue;
            }
            let Some(glyph) = doc.font.glyph(&letter.glyph) else {
                let em = scale * f32::from(doc.font.units_per_em);
                // In a column the letter stands in the middle of its height.
                let baseline = if page.plan.flow.columns() { room.center().y + 0.38 * em } else { at.y };
                missing(ui, page, room, (&letter.glyph, baseline, em));
                continue;
            };
            if letter.lies() {
                page.cx.letters.paint_turned(painter, doc, &letter.glyph, &letter.master, at, scale, ink);
                continue;
            }
            let colored =
                glyph.layer(&letter.master).is_some_and(|layer| color_paint::paint(&faint, page.cx, glyph, layer, at, scale, page.look.ink))
                    || color_letters::colored(&faint, doc, (&letter.glyph, &letter.master), at, scale, page.look.ink);
            if !colored && !pale(ui, page, doc, (glyph, &letter.master), at, scale) {
                page.cx.letters.paint(painter, doc, &letter.glyph, &letter.master, at, scale, ink);
            }
        }
        for at in tab.lines().get(row.line).into_iter().flat_map(|line| &line.placeholders) {
            if let Some(letter) = row.letters.iter().find(|letter| letter.at.letter == *at) {
                let mark = page.area((letter.edges[0], row.bottom), (letter.edges[1], row.bottom));
                let inward = if columns { vec2(0.0, 2.0) } else { vec2(2.0, 0.0) };
                let ends = [mark.left_top() + inward, mark.right_bottom() - inward];
                painter.line_segment(ends, Stroke::new(2.0, page.look.hold.gamma_multiply(0.5)));
            }
        }
        for letter in &row.letters {
            if doc.font.glyph(&letter.glyph).is_some_and(|glyph| glyph.info.locked) {
                let middle = page.screen(letter.x + letter.advance / 2.0, row.top);
                let inward = if columns { vec2(-9.0, 0.0) } else { vec2(0.0, 9.0) };
                icons::paint(painter, middle + inward, "lock", 12.0, page.look.quiet);
            }
        }
        let deep = if !page.cx.is_on(NUMBERS) {
            None
        } else if columns {
            numbers_beside(ui, page, doc, row);
            None
        } else {
            Some(numbers(ui, page, doc, row, bottom))
        };
        if columns {
            names_beside(ui, page, doc, row);
        } else if !alone {
            master_names(ui, page, doc, row, (bottom, deep));
        }
    }
    if tab.is_empty()
        && let Some((x, row)) = page.plan.caret(tab.caret().line, 0)
    {
        let across = page.area((x, row.top), (x, row.bottom));
        let (at, align) = if page.plan.flow.columns() {
            (across.center() + vec2(0.0, gap::m()), Align2::CENTER_TOP)
        } else {
            (across.center() + vec2(gap::m(), 0.0), Align2::LEFT_CENTER)
        };
        painter.text(at, align, "Type, or double-click a glyph at the left", FontId::proportional(size::WORDS), page.look.quiet);
    }
    if typing {
        cursor(ui, page);
    }
}

/// Where the words over the line one works in end, when they stand between the heights `top` and `bottom` of the screen.
pub(crate) fn heading_end(ui: &Ui, page: &Page<'_>, top: f32, bottom: f32) -> Option<f32> {
    let (doc, line) = (page.cx.doc()?, page.cx.line_now()?);
    let row = page.plan.rows.iter().find(|row| row.line == line)?;
    let foot = page.screen(0.0, row.head).y - gap::xs();
    if page.plan.flow.columns() || page.large() || foot - size::control() >= bottom || foot <= top {
        return None;
    }
    let name = doc.font.master(&row.master).map_or("", |master| master.name.as_str());
    let words = ui.fonts_mut(|fonts| fonts.layout_no_wrap(name.to_owned(), FontId::proportional(size::SMALL), page.look.text)).size().x;
    Some(page.room.left() + gap::m() + words + gap::m() + size::ICON + gap::xs() + SIZE_FIELD)
}

/// The turning ring behind each row that is still to be set anew by itself, once the features are read.
pub(crate) fn waiting(ui: &Ui, page: &Page<'_>, compiled: &crate::features::Compiled) {
    for row in page.plan.rows.iter().filter(|row| !row.letters.is_empty() && compiled.waits(&row.master)) {
        let (left, right) = row.ends();
        let end = page.screen(if row.right_to_left { left } else { right }, (row.top + row.foot) / 2.0);
        let beside = egui::pos2(end.x + if row.right_to_left { -size::ICON } else { size::ICON }, end.y);
        // A long row ends outside of the window.
        let room = page.room.shrink(size::ICON);
        let place = beside.clamp(room.min, room.max);
        if (beside.y - place.y).abs() < 1.0 {
            glyphcraft_widgets::blocks::turning(ui, place);
        }
    }
}

/// Over the line one works in: its master, and its size, which is typed in place or dragged by its sign.
pub(crate) fn heading(ui: &mut Ui, page: &Page<'_>) {
    let (Some(doc), Some(tab)) = (page.cx.doc(), page.cx.tab()) else { return };
    let row = page.plan.rows.iter().find(|row| Some(row.line) == page.cx.line_now());
    let Some((row, line)) = row.and_then(|row| Some((row, tab.lines().get(row.line)?))).filter(|_| !page.large()) else { return };
    let name = doc.font.master(&row.master).map_or("", |master| master.name.as_str());
    let columns = page.plan.flow.columns();
    // Over a line, and over a column.
    let above = page.area((row.start, row.head), (row.start, row.bottom));
    let bottom = if columns { above.top() } else { page.screen(0.0, row.head).y } - gap::xs();
    let top = bottom - size::control();
    if top < page.room.top() + editing::height(page) || bottom > page.room.bottom() {
        return;
    }
    let font = FontId::proportional(size::SMALL);
    let left = if columns {
        let words = ui.fonts_mut(|fonts| fonts.layout_no_wrap(name.to_owned(), font.clone(), page.look.text)).size().x;
        let whole = words + gap::m() + size::ICON + gap::xs() + SIZE_FIELD;
        above.left().min(page.room.right() - whole - gap::xs()).max(page.room.left() + gap::m())
    } else {
        page.room.left() + gap::m()
    };
    let middle = pos2(left, bottom - size::control() / 2.0);
    let words = ui.painter().text(middle, Align2::LEFT_CENTER, name, font, page.look.text);
    let sign = Rect::from_min_size(pos2(words.right() + gap::m(), top), vec2(size::ICON, size::control()));
    icons::paint(ui.painter(), sign.center(), "font-size", size::ICON, page.look.icon);
    let room = Rect::from_min_size(pos2(sign.right() + gap::xs(), top), vec2(SIZE_FIELD, size::control()));
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(room).id_salt("line size"));
    let field = Num::new("Line Size", line.size).held(sign).between(*SIZES.start(), *SIZES.end()).unit("pt").tip("Size of the Line").hands_back();
    if let Some(new) = field.show(&mut inner, SIZE_FIELD).filter(|new| new.is_finite()) {
        let (at, new) = (row.line, new.clamp(*SIZES.start(), *SIZES.end()));
        page.cx.change_tab(move |tab| tab.set_size(at, new));
    }
}

/// Whether there is nothing but paths that are still being drawn: what one draws after stands behind them until one is closed.
fn is_begun(layer: &Layer) -> bool {
    layer.shapes.iter().all(|shape| matches!(shape, Shape::Path(path) if !path.closed && path.info.attrs.is_empty()))
}

fn is_drawn(page: &Page<'_>, doc: &DocState, (glyph, master): (&Glyph, &str)) -> bool {
    page.cx.letters.outline(doc, &glyph.name, master).is_some_and(|path| !path.elements().is_empty())
}

/// A letter without a drawing in its master: a [`sample`]. `false` for one that has a drawing.
fn pale(ui: &Ui, page: &Page<'_>, doc: &DocState, letter: (&Glyph, &str), at: egui::Pos2, scale: f32) -> bool {
    !is_drawn(page, doc, letter) && sample(ui, page, doc, letter, at, scale)
}

/// What a letter without a drawing is to look like, pale: its drawing in the nearest master, else its character in a font of the
/// app, else the code of that.
fn sample(ui: &Ui, page: &Page<'_>, doc: &DocState, (glyph, master): (&Glyph, &str), at: egui::Pos2, scale: f32) -> bool {
    if let Some(near) = nearest_drawn(&doc.font, glyph, master).filter(|near| is_drawn(page, doc, (glyph, &near.id))) {
        page.cx.letters.paint(ui.painter(), doc, &glyph.name, &near.id, at, scale, page.look.pale);
        return true;
    }
    let character = glyph.unicodes.first().and_then(|code| char::from_u32(*code)).filter(|c| !c.is_control() && !c.is_whitespace());
    let code = glyph.unicodes.first().copied();
    let stroke = code.and_then(glyphcraft_kit::engine::model::glyphdata::han_parts::stroke_picture).is_some();
    let Some(character) = character.filter(|_| !stroke) else {
        // A stroke, or a component no character stands for: its picture, in the square of the em.
        let side = scale * f32::from(doc.font.units_per_em);
        let square = egui::Rect::from_min_size(egui::pos2(at.x, at.y - side * 0.88), vec2(side, side));
        return glyphcraft_widgets::part_picture::paint(ui.painter(), &glyph.name, code, square, page.look.pale.gamma_multiply(0.6));
    };
    let units = f64::from(doc.font.units_per_em);
    let em = scale * units as f32;
    let layer = layer_or_stand_in(&doc.font, behind::data(), glyph, master);
    let face = Face::of(ui, character, Some(&doc.font));
    let width = layer.as_deref().map_or(0.0, |layer| layer.width as f32 * scale);
    match face {
        // It comes in a moment.
        Face::Waiting => return true,
        Face::Nowhere => {
            let middle = egui::pos2(at.x + width / 2.0, at.y - em * 0.35);
            let room = egui::Rect::from_center_size(middle, vec2(width.abs().max(em * 0.5), em));
            faces::code(ui, room, character, page.look.pale);
            return true;
        }
        Face::Own | Face::File(..) => {}
    }
    let words = face.text(character);
    let combines = behind::data().is_some_and(|data| data.canonical_combining_class(u32::from(character)) > 0);
    let stands = match layer.as_deref().and_then(|layer| Mark::of(layer, units)) {
        Some(mark) => Stands::At(mark, scale),
        None if combines || width.abs() < 1.0 => Stands::Around(width / 2.0),
        // In the middle of its box, whose width was set without looking at this face.
        None => Stands::Within(width),
    };
    in_window_font(ui, page, (&words, &face), at, em, stands)
}

/// Where an accent belongs by the anchor it hangs on.
#[derive(Clone, Copy)]
struct Mark {
    x: f64,
    y: f64,
    /// Which part of its ink is at that height.
    part: Edge,
}

#[derive(Clone, Copy)]
enum Edge {
    Top,
    Middle,
    Bottom,
}

impl Mark {
    /// Between its own anchor and the one for the next accent; with its own anchor alone a little past that.
    fn of(layer: &Layer, units: f64) -> Option<Mark> {
        /// How far from its anchor an accent begins, in parts of the em.
        const PAST: f64 = 0.05;
        let own = |begins: &str| layer.anchors.iter().find(|anchor| anchor.name.starts_with(begins));
        let anchor = own("_top").or_else(|| own("_bottom")).or_else(|| own("_"))?;
        let next = anchor.name.strip_prefix('_').and_then(|name| layer.anchors.iter().find(|other| other.name == name));
        let (y, part) = match next.filter(|next| next.y != anchor.y) {
            Some(next) => ((anchor.y + next.y) / 2.0, Edge::Middle),
            None if anchor.name.starts_with("_top") => (anchor.y + PAST * units, Edge::Bottom),
            None if anchor.name.starts_with("_bottom") => (anchor.y - PAST * units, Edge::Top),
            None => (anchor.y, Edge::Middle),
        };
        (anchor.x.is_finite() && y.is_finite()).then_some(Mark { x: anchor.x, y, part })
    }
}

/// Where the ink of a sample letter stands, from its origin on.
#[derive(Clone, Copy)]
enum Stands {
    /// In the middle of a box this wide, and made smaller where it is wider.
    Within(f32),
    /// To both sides of this place.
    Around(f32),
    /// At the anchor of an accent; the second value is the scale.
    At(Mark, f32),
}

/// Characters in a font of the app, pale, on the baseline at `at` or where `stands` says.
fn in_window_font(ui: &Ui, page: &Page<'_>, (characters, face): (&str, &Face), at: egui::Pos2, em: f32, stands: Stands) -> bool {
    if !(em > 4.0 && em.is_finite()) {
        return false;
    }
    let points = em.min(LARGEST);
    let mut em = em;
    let galley = ui.painter().layout_no_wrap(characters.to_owned(), face.font(points), page.look.pale);
    let ascent = galley.rows.first().and_then(|row| row.glyphs.first()).map_or(points * 0.8, |glyph| glyph.pos.y);
    let mut letter = egui::Shape::galley(egui::Pos2::ZERO - vec2(0.0, ascent), galley, page.look.pale);
    let ink = letter.visual_bounding_rect();
    let drawn = ink.width() * em / points;
    // A wide character is made smaller, so that it doesn't reach over its neighbours.
    if let Stands::Within(width) = stands
        && width > 0.0
        && drawn > width
    {
        em *= width / drawn;
    }
    // The ink stands in the middle of its place, wherever the window's font has it in its own.
    let by = em / points;
    let (middle, up) = match stands {
        Stands::Within(width) => (width / 2.0, 0.0),
        Stands::Around(middle) => (middle, 0.0),
        Stands::At(mark, scale) => {
            let part = match mark.part {
                Edge::Top => ink.top(),
                Edge::Middle => ink.center().y,
                Edge::Bottom => ink.bottom(),
            };
            (mark.x as f32 * scale, mark.y as f32 * scale + part * by)
        }
    };
    let place = vec2(middle - ink.center().x * by, -up);
    let place = if place.x.is_finite() && place.y.is_finite() { place } else { egui::Vec2::ZERO };
    letter.transform(egui::emath::TSTransform::new(at.to_vec2() + place, by));
    ui.painter().add(letter);
    true
}

/// Pale bars where kerning moved two letters: blue closer, yellow wider. The pair at the cursor is stronger and says its value.
fn kerning(ui: &Ui, page: &Page<'_>, row: &Row) {
    let caret = page.cx.tab().map(|tab| tab.caret()).filter(|caret| caret.line == row.line);
    for letter in row.letters.iter().filter(|letter| letter.kern != 0.0) {
        // Closer: the letters share this room. Wider: it is empty.
        let ([edge, _], back) = (letter.edges, if letter.right_to_left() { -letter.kern } else { letter.kern });
        let (from, to) = (edge - back, edge);
        let here = caret.is_some_and(|caret| caret.at == letter.at.letter);
        let color = if letter.kern < 0.0 { page.look.side } else { page.look.wider };
        let tilt = page.tilt(row, letter);
        let color_here = if here { color } else { color.gamma_multiply(0.45) };
        if tilt.leans() {
            ui.painter().add(page.leaning(tilt, (from, to), (row.top, row.bottom), color_here));
        } else {
            let mut bar = page.area((from, row.top), (to, row.bottom));
            // At least a point thick.
            bar.max = bar.max.max(bar.min + vec2(1.0, 1.0));
            ui.painter().rect_filled(bar, 0.0, color_here);
        }
        if here && row.scale > 0.0 && page.cx.tab().is_some_and(|tab| tab.text_selection().is_none()) {
            let words = format!("{}", (letter.kern / row.scale).round());
            let (at, align) = page.under((from + to) / 2.0 + tilt.at(row.bottom), row, 2.0);
            // Where the three numbers of the gap stand, this one is among them.
            let place = align.anchor_size(at, vec2(28.0, 14.0));
            if !page.gaps.is_some_and(|gaps| gaps.covers(caret, place)) {
                ui.painter().text(at, align, words, FontId::proportional(size::SMALL), page.look.hand);
            }
        }
    }
}

/// The names of the masters under the letters that are shown in another one than their line. A name that has no room is cut;
/// that of the open letter and the one under the pointer stand whole, and the names they reach over are left out.
fn master_names(ui: &Ui, page: &Page<'_>, doc: &DocState, row: &Row, (bottom, deep): (f32, Option<f32>)) {
    const HEIGHT: f32 = 16.0;
    /// The room for the name of a narrow letter that has no named one beside it.
    const LEAST: f32 = 40.0;
    /// The least space between two names.
    const APART: f32 = 8.0;
    // Below the numbers; a letter that is larger than the page has it at the foot.
    let typing = page.cx.types_line();
    let below = if typing { gaps::below(page.cx) } else { deep.unwrap_or(1.0) };
    let top = (bottom + below).min(page.room.bottom() - HEIGHT);
    let named = |letter: &&Letter| letter.part_of.is_none() && letter.master != row.master;
    let mut cells: Vec<(Rect, &Letter)> = Vec::new();
    for letter in row.letters.iter().filter(named) {
        let (left, width) = (page.screen(letter.left(), 0.0).x, (letter.advance * page.camera.scale) as f32);
        cells.push((Rect::from_min_size(pos2(left, top), vec2(width.max(0.0), HEIGHT)), letter));
    }
    cells.sort_by(|(a, _), (b, _)| a.left().total_cmp(&b.left()));
    let pointer = ui.input(|input| input.pointer.latest_pos()).filter(|at| page.room.contains(*at));
    let row_top = page.screen(0.0, row.top).y;
    let pointed = |cell: &Rect| pointer.is_some_and(|at| cell.x_range().contains(at.x) && (row_top..=top + HEIGHT).contains(&at.y));
    let open = page.cx.tab().and_then(|tab| tab.open_place()).filter(|_| !typing);
    let small = || FontId::proportional(size::SMALL);
    // The one under the pointer goes before the open one where both don't fit.
    let mut whole: Vec<Rect> = Vec::new();
    let first = cells.iter().filter(|(cell, _)| pointed(cell)).take(1);
    for (cell, letter) in first.chain(cells.iter().filter(|(_, letter)| Some(letter.at) == open)) {
        let Ok(master) = doc.font.master(&letter.master) else { continue };
        let galley = ui.painter().layout_no_wrap(master.name.clone(), small(), page.look.quiet);
        let at = Align2::CENTER_TOP.align_size_within_rect(galley.size(), *cell);
        if whole.iter().any(|other| other.expand2(vec2(APART, 0.0)).intersects(at)) {
            continue;
        }
        whole.push(at);
        ui.painter().galley(at.min, galley, page.look.quiet);
    }
    for (index, (cell, letter)) in cells.iter().enumerate() {
        let Ok(master) = doc.font.master(&letter.master) else { continue };
        let beside = |at: Option<usize>| at.and_then(|at| cells.get(at)).map(|(cell, _)| *cell);
        let spare = (LEAST - cell.width()).max(0.0) / 2.0;
        let left = beside(index.checked_sub(1)).map_or(cell.left() - spare, |other| (cell.left() - spare).max(other.right()).min(cell.left()));
        let right = beside(index.checked_add(1)).map_or(cell.right() + spare, |other| (cell.right() + spare).min(other.left()).max(cell.right()));
        let room = Rect::from_x_y_ranges(left..=right, cell.y_range()).shrink2(vec2(APART / 2.0, 0.0));
        // Less than this holds no letter beside the sign that says the name is cut.
        if room.width() < 12.0 || whole.iter().any(|other| other.expand2(vec2(APART, 0.0)).intersects(room)) {
            continue;
        }
        glyphcraft_kit::controls::words_in(ui, room, unsorted(&master.name), small(), page.look.quiet, Align2::CENTER_TOP);
    }
}

/// Top, height and bottom beside each letter of a column; of a letter on its side its sides and width.
fn numbers_beside(ui: &Ui, page: &Page<'_>, doc: &DocState, row: &Row) {
    let small = FontId::proportional(size::SMALL);
    for letter in row.letters.iter().filter(|letter| letter.part_of.is_none()) {
        let long = (letter.advance * page.camera.scale) as f32;
        if long < 40.0 || !page.area((letter.x, row.top), (letter.x + letter.advance, row.bottom)).intersects(page.room) {
            continue;
        }
        let say = |along: f64, number: f64, color| {
            let (at, align) = page.under(along, row, 2.0);
            ui.painter().text(at, align, format!("{}", number.round()), small.clone(), color);
        };
        if let Some((before, after)) = gaps::sides(page.cx, doc, letter) {
            let inward = 7.0 / page.camera.scale;
            say(letter.x + inward, before, page.look.text);
            say(letter.x + letter.advance - inward, after, page.look.text);
        }
        if long >= 56.0 {
            say(letter.x + letter.advance / 2.0, letter.advance / row.scale, page.look.quiet);
        }
    }
}

/// In a column: the names of the masters that letters are shown in, where these are not the line's.
fn names_beside(ui: &Ui, page: &Page<'_>, doc: &DocState, row: &Row) {
    for letter in row.letters.iter().filter(|letter| letter.part_of.is_none() && letter.master != row.master) {
        let Ok(master) = doc.font.master(&letter.master) else { continue };
        let at = page.screen(letter.x + letter.advance / 2.0, row.top);
        let (at, align) = if page.plan.flow == (Flow::Columns { rightward: true }) {
            (at - vec2(gap::xs(), 0.0), Align2::RIGHT_CENTER)
        } else {
            (at + vec2(gap::xs(), 0.0), Align2::LEFT_CENTER)
        };
        ui.painter().text(at, align, &master.name, FontId::proportional(size::SMALL), page.look.quiet);
    }
}

/// Left side, width and right side under each letter that has room for them. A number that would reach into another
/// one stands a row further down. Returns how far below the row they reach.
fn numbers(ui: &Ui, page: &Page<'_>, doc: &DocState, row: &Row, bottom: f32) -> f32 {
    /// The height of a row of numbers, the rows there are, and the least space between two numbers.
    const LINE: f32 = 13.0;
    const ROWS: u8 = 3;
    const APART: f32 = 5.0;
    let small = FontId::proportional(size::SMALL);
    // The numbers follow the slant down to where they stand.
    let place = |letter: &Letter| {
        let left = page.screen(letter.left() + page.tilt(row, letter).at(row.bottom), row.bottom).x;
        (left, left + (letter.advance * page.camera.scale) as f32)
    };
    // The value of the kerning at the cursor has its place already.
    let caret = page.cx.tab().filter(|tab| tab.text_selection().is_none()).map(|tab| tab.caret()).filter(|caret| caret.line == row.line);
    let kerned = row.letters.iter().find(|letter| letter.kern != 0.0 && caret.is_some_and(|caret| caret.at == letter.at.letter));
    let mut taken: Vec<Rect> = kerned
        .map(|letter| {
            let ([edge, _], back) = (letter.edges, if letter.right_to_left() { -letter.kern } else { letter.kern });
            let moved = page.tilt(row, letter).at(row.bottom);
            let middle = (page.screen(edge - back + moved, row.top).x + page.screen(edge + moved, row.top).x) / 2.0;
            Rect::from_min_size(pos2(middle - 14.0, bottom + 2.0), vec2(28.0, LINE - 1.0))
        })
        .into_iter()
        .collect();
    let mut deep = LINE + 1.0;
    let mut words = |number: f64, side: Align2, x: f32, first: u8, color| {
        let galley = ui.painter().layout_no_wrap(format!("{}", number.round()), small.clone(), color);
        let at = |line: u8| side.anchor_size(pos2(x, bottom + 1.0 + LINE * f32::from(line)), galley.size());
        let free = |place: &Rect| !taken.iter().any(|other| other.expand2(vec2(APART, -2.0)).intersects(place.shrink2(vec2(0.0, 2.0))));
        let line = (first..ROWS).find(|line| free(&at(*line))).unwrap_or(ROWS - 1);
        let place = at(line);
        deep = deep.max(1.0 + LINE * f32::from(line + 1));
        taken.push(place);
        ui.painter().galley(place.min, galley, color);
    };
    let shown = || {
        row.letters.iter().filter(|letter| letter.part_of.is_none()).filter(|letter| {
            let (left, right) = place(letter);
            right >= page.room.left() && left <= page.room.right()
        })
    };
    let bounds = |letter: &Letter| {
        let path = page.cx.letters.outline(doc, &letter.glyph, &letter.master).filter(|path| !path.elements().is_empty());
        path.map(|path| kurbo::Shape::bounding_box(&*path))
    };
    // The sides first: they stand at the edges of their letters. The widths fill in below.
    for letter in shown() {
        let (left, right) = place(letter);
        if let Some(bounds) = bounds(letter).filter(|_| right - left > 40.0) {
            words(bounds.x0, Align2::LEFT_TOP, left + 2.0, 0, page.look.text);
            words(letter.advance / row.scale - bounds.x1, Align2::RIGHT_TOP, right - 2.0, 0, page.look.text);
        }
    }
    for letter in shown() {
        let (left, right) = place(letter);
        if right - left > 26.0 {
            words(letter.advance / row.scale, Align2::CENTER_TOP, (left + right) / 2.0, 1, page.look.quiet);
        }
    }
    deep
}

/// A glyph the font doesn't have: its character, pale, or its name in an empty box.
fn missing(ui: &Ui, page: &Page<'_>, rect: Rect, (name, baseline, em): (&str, f32, f32)) {
    let own = behind::character(name).map(String::from);
    let text = own.or_else(|| behind::data().map(|data| data.name_to_text(name))).filter(|text| !text.is_empty() && !text.contains(char::is_control));
    if let Some(text) = text {
        let mut characters = text.chars();
        let one = characters.next().filter(|_| characters.next().is_none());
        let face = one.map_or(Face::Own, |one| Face::of(ui, one, page.cx.font()));
        let text = one.map_or(text, |one| face.text(one));
        let stands = Stands::Within(rect.width());
        if face == Face::Waiting || face != Face::Nowhere && in_window_font(ui, page, (&text, &face), pos2(rect.left(), baseline), em, stands) {
            return;
        }
    }
    let rect = rect.shrink2(vec2(2.0, rect.height() * 0.2));
    ui.painter().rect_stroke(rect, 2.0, page.look.rule(), egui::StrokeKind::Inside);
    glyphcraft_kit::controls::words_in(ui, rect, unsorted(name), FontId::proportional(size::SMALL), page.look.quiet, Align2::CENTER_CENTER);
}

/// The line in hand can be dragged by the left edge of the page: onto another tab the line moves there.
pub(crate) fn edge(ui: &Ui, page: &Page<'_>) {
    /// How far from the edge of the page it can be taken.
    const REACH: f32 = 8.0;
    let Some((tab, line)) = page.cx.tab().zip(page.cx.line_now()).filter(|_| !page.large()) else { return };
    let mut rows = page.plan.rows.iter().filter(|row| row.line == line);
    let Some(first) = rows.next() else { return };
    let bottom = rows.next_back().unwrap_or(first).bottom;
    let (top, bottom) = (page.screen(0.0, first.top).y, page.screen(0.0, bottom).y);
    let own = if page.plan.flow.columns() {
        let across = page.band(first.top, rows_end(page, line).unwrap_or(first.bottom));
        Rect::from_x_y_ranges(across.x_range(), page.room.top()..=page.room.top() + REACH)
    } else {
        Rect::from_min_max(pos2(page.room.left(), top), pos2(page.room.left() + REACH, bottom))
    };
    let own = own.intersect(page.room);
    if !own.is_positive() {
        return;
    }
    let response = ui.interact(own, ui.scope_id().with("edge"), egui::Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
    let response = response.on_hover_text("Drag the line onto another tab");
    response.dnd_set_drag_payload(DraggedLine(tab.id, line));
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
}

/// The far edge of the last row of a line.
fn rows_end(page: &Page<'_>, line: usize) -> Option<f64> {
    page.plan.rows.iter().rfind(|row| row.line == line).map(|row| row.bottom)
}

fn cursor(ui: &Ui, page: &Page<'_>) {
    let Some(tab) = page.cx.tab() else { return };
    // A selection shows by itself where one is.
    if tab.text_selection().is_some() {
        return;
    }
    let caret = tab.caret();
    let Some((x, row)) = page.plan.caret(caret.line, caret.at) else { return };
    let tilt = page.tilt_at(row, caret.at);
    let (top, bottom) = (page.screen(x + tilt.at(row.top), row.top), page.screen(x + tilt.at(row.bottom), row.bottom));
    ui.painter().line_segment([top, bottom], Stroke::new(1.5, page.look.hold));
}

/// The ground of the letters that are selected in the text.
fn selected(ui: &Ui, page: &Page<'_>) {
    let Some((tab, (from, to))) = page.cx.tab().and_then(|tab| Some((tab, tab.text_selection()?))) else { return };
    let color = page.look.soft;
    for row in page.plan.rows.iter().filter(|row| (from.line..=to.line).contains(&row.line)) {
        let start = if row.line == from.line { from.at } else { 0 };
        let end = if row.line == to.line { to.at } else { usize::MAX };
        let mut spans: Vec<(f64, f64)> = Vec::new();
        for letter in row.letters.iter().filter(|letter| (start..end).contains(&letter.at.letter)) {
            let [into, out] = letter.edges;
            spans.push((into.min(out), into.max(out)));
        }
        if row.letters.is_empty() && row.line < to.line && tab.lines().get(row.line).is_some_and(|line| line.letters.is_empty()) {
            // An empty line in between shows that it is taken too.
            spans.push((row.start, row.start + (row.bottom - row.top) / 5.0));
        }
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Letters side by side have one ground: the kerning between them is no gap in it.
        let near = (row.bottom - row.top) / 4.0;
        let mut joined: Vec<(f64, f64)> = Vec::new();
        for (left, right) in spans {
            match joined.last_mut().filter(|last| left - last.1 < near) {
                Some(last) => last.1 = last.1.max(right),
                None => joined.push((left, right)),
            }
        }
        for (left, right) in joined {
            // It leans as the letters at its left end.
            let first = row.letters.iter().find(|letter| letter.edges.contains(&left));
            let tilt = first.map_or_else(|| page.tilt_at(row, 0), |letter| page.tilt(row, letter));
            ui.painter().add(page.leaning(tilt, (left, right), (row.top, row.bottom), color));
        }
    }
}
