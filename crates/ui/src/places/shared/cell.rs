//! A letter in a cell of a list. One that is not drawn stands there pale, as the window's own font writes it, or by its
//! name where that font has no such sign or the letter has no character. One whose masters don't match stands pale at the
//! weights between them, as the nearest master has it ([`View::shown`]). Every list of letters draws its cells with this,
//! so that a new font is no page of empty boxes. A space or a joiner, for which nothing is drawn, has a bracket as wide as
//! it, with its width as a number.
//!
//! [`letter`] stands a letter in the middle of a cell on its baseline, and in the middle of its own box where it would leave
//! the cell that way, as a mark far over its letter does ([`stand`]); [`fitted`] a mark by its own box, [`line`] and
//! [`row`] draw letters beside each other, and [`pale`] is for a list that places its drawn letters by itself and asks
//! [`stands`] first.
//!
//! Where a cell has a baseline, and on the canvas of Edit, a sign stands on it as high as the heights of the font say
//! ([`sign_size`]), so that it takes the place of the drawing.

use std::sync::Arc;

use craft::behavior::kurbo;
use egui::emath::TSTransform;
use egui::epaint::TextShape;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, FontId, Galley, Painter, Pos2, Rect, Stroke, pos2, vec2};
use glyphcraft_model::glyphdata::{GeneralCategory, GlyphData};

use super::doc::Doc;
use super::ink::Ink;
use super::line::{Line, Stage};
use super::order::{self, Kind};
use super::scripts::is_drawn;
use super::store::{Drawn, View};
use crate::places::kit::Way;
use crate::places::kit::text::{lay, number};
use crate::places::properties::p02_glyph::shown_code;
use crate::places::tokens::{Look, font, gap, size};

/// How large a sign is in a cell without a baseline, of the height of the cell.
const SIGN: f32 = 0.6;
/// How wide a cell is at least for a space, of the size of its letters.
const WIDE: f32 = 0.35;
/// The heights of the small letters and of the capitals of Inter, the window's font, of its em.
const SMALL: f32 = 0.546;
const CAPITAL: f32 = 0.7275;
/// The largest size the window's font makes pictures of its letters for. A larger sign is the picture of this size drawn
/// larger: pictures as large as the paper would fill the texture that holds the letters of the whole window.
const LARGEST: f32 = 200.0;
/// What a mark stands on in place of its letter.
const RING: char = '\u{25CC}';
/// The most room a name takes beside other letters, and the lines it takes in a cell.
const NAME: f32 = 64.0;
const LINES: usize = 2;
/// The bracket of a space, of the height of its room: how far it stands under the middle, and how high its ends are.
const FOOT: f32 = 0.22;
const ENDS: f32 = 0.14;
/// The room between two glyphs of a row and how far its baseline stands under its middle, of the size of the glyphs.
const APART: f32 = 0.25;
const MIDDLE: f32 = 0.35;
/// How far a line of letters reaches over and under its baseline, of the em.
const OVER: f32 = 0.8;
const UNDER: f32 = 0.2;
/// How far the accent of a capital may reach over a cell, of the height of its room, and how much of that a letter may
/// reach under it.
const HIGHER: f32 = 1.0 / 6.0;
const LOWER: f32 = 0.4;

/// Where a letter stands in a cell: the room it may fill, its baseline, and points per font unit.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub room: Rect,
    pub base: f32,
    pub scale: f32,
}

/// Whether the letter `name` has something to show at the weight of `view`, its own or what the nearest master has. Between
/// two drawings an outline comes a pass later: until then the letter counts as drawn when a drawing of it has something in it.
pub fn stands(view: &View, name: &str) -> bool {
    let (drawn, instead) = view.shown(name);
    if drawn.bounds.is_some() {
        return true;
    }
    if instead.is_some() {
        return false;
    }
    let between = view.weight().is_some_and(|w| w.drawn.is_none());
    between && view.doc.font.glyph(name).is_some_and(|g| is_drawn(g))
}

/// The sign the window's own font has for `name`. A mark stands on the ring that takes the place of its letter.
pub fn sign(doc: &Doc, name: &str) -> Option<String> {
    let code = shown_code(&doc.font.glyph(name)?.unicodes)?;
    let c = char::from_u32(code).filter(|c| !order::blank(u32::from(*c)) && doc.writes(*c))?;
    let mark = doc.order.entry(name).is_some_and(|e| e.kind == Kind::Mark);
    Some(if mark { format!("{RING}{c}") } else { c.to_string() })
}

/// The sign of the character `c`, which the font lacks: as [`sign`] has it for a letter, or the number of one the window's
/// own font does not have. `None` for one that shows nothing.
pub fn sign_of(doc: &Doc, data: Option<&GlyphData>, c: char) -> Option<String> {
    use GeneralCategory::{Mc, Me, Mn};
    let code = u32::from(c);
    if order::blank(code) {
        return None;
    }
    if !doc.writes(c) {
        return Some(number_of(c));
    }
    let mark = data.is_some_and(|data| matches!(data.general_category(code), Mn | Mc | Me));
    Some(if mark { format!("{RING}{c}") } else { c.to_string() })
}

/// What stands in a text for the letter `name`, which is not drawn and has no [`sign`]: the number of its character, or its
/// name when it has none. `None` for one that shows nothing.
pub fn told(doc: &Doc, name: &str) -> Option<String> {
    match shown_code(&doc.font.glyph(name)?.unicodes) {
        Some(code) if order::blank(code) => None,
        Some(code) => char::from_u32(code).map(number_of),
        None => Some(name.to_string()),
    }
}

fn number_of(c: char) -> String {
    format!("U+{:04X}", u32::from(c))
}

/// Whether [`sign_of`] gave a number.
pub fn is_number(sign: &str) -> bool {
    sign.starts_with("U+") && sign.len() > "U+".len()
}

/// How a character with this `sign` is called in words: by its number where it shows nothing.
pub fn called(sign: Option<&str>, c: char) -> String {
    sign.map_or_else(|| number_of(c), str::to_string)
}

/// Whether a sign goes by the small letters of a font: all others go by its capitals.
pub fn is_small(sign: &str) -> bool {
    sign.chars().next().is_some_and(|c| c == RING || c.is_lowercase())
}

/// The points per em at which the letters a sign goes by are `high` points high.
pub fn size_of_high(sign: &str, high: f32) -> f32 {
    high / if is_small(sign) { SMALL } else { CAPITAL }
}

/// The points per em of `sign` beside letters that take `scale` points per font unit.
pub fn sign_size(view: &View, sign: &str, scale: f32) -> f32 {
    size_of_high(sign, view.letter_height(is_small(sign)) as f32 * scale)
}

/// A sign laid out, and how many times as large it is drawn.
fn laid(painter: &Painter, sign: &str, size: f32, colour: Color32) -> (Arc<Galley>, f32) {
    let size = if size.is_finite() { size } else { 1.0 };
    let at = size.clamp(1.0, LARGEST);
    (lay(painter, sign, FontId::proportional(at), colour), size / at)
}

/// Writes `sign` at `size` points per em, or as much smaller as it takes to be at most `most` wide; `foot` is on its
/// baseline, in the middle of its width.
pub fn put_sign(painter: &Painter, sign: &str, foot: Pos2, size: f32, most: f32, colour: Color32) {
    if !(foot.is_finite() && size.is_finite() && size >= 1.0) {
        return;
    }
    let (galley, by) = laid(painter, sign, size, colour);
    let fits = most / (galley.size().x * by).max(1.0);
    if fits < 1.0 {
        put_sign(painter, sign, foot, size * fits, f32::INFINITY, colour);
        return;
    }
    let base = galley.rows.first().and_then(|row| Some(row.pos.y + row.glyphs.first()?.pos.y));
    let Some(base) = base else { return };
    let at = foot - vec2(galley.size().x / 2.0, base) * by;
    if by > 1.0 {
        let mut shape = TextShape::new(Pos2::ZERO, galley, colour);
        shape.transform(TSTransform::new(at.to_vec2(), by));
        painter.add(shape);
    } else {
        painter.galley(at, galley, colour);
    }
}

/// The marks that have a character of their own for standing alone. The window's fonts have those, and no combining marks.
const ALONE: [(char, char); 13] = [
    ('\u{300}', '\u{60}'),
    ('\u{301}', '\u{B4}'),
    ('\u{302}', '\u{2C6}'),
    ('\u{303}', '\u{2DC}'),
    ('\u{304}', '\u{AF}'),
    ('\u{306}', '\u{2D8}'),
    ('\u{307}', '\u{2D9}'),
    ('\u{308}', '\u{A8}'),
    ('\u{30A}', '\u{2DA}'),
    ('\u{30B}', '\u{2DD}'),
    ('\u{30C}', '\u{2C7}'),
    ('\u{327}', '\u{B8}'),
    ('\u{328}', '\u{2DB}'),
];

/// How the window's font writes `c` in a box where its place says what it is: the character, that of the mark standing
/// alone, or its number.
pub fn boxed(painter: &Painter, c: char) -> String {
    let writes = |c: &char| painter.ctx().fonts_mut(|f| f.has_glyph(&font(size::TEXT), *c));
    let alone = ALONE.iter().find(|(mark, _)| *mark == c).map(|(_, alone)| *alone);
    Some(c).filter(writes).or(alone.filter(writes)).map_or_else(|| number_of(c), |c| c.to_string())
}

/// Writes `sign`, `size` points per em or as much smaller as it takes to fit, with the middle of its ink in the middle of
/// `room`.
pub fn put_middle(painter: &Painter, sign: &str, room: Rect, size: f32, colour: Color32) {
    if !(room.is_finite() && room.is_positive() && size.is_finite() && size >= 1.0) {
        return;
    }
    let inked = |size: f32| {
        let (galley, by) = laid(painter, sign, size, colour);
        let ink = galley.mesh_bounds;
        (ink.is_finite() && ink.is_positive()).then_some((galley, by, ink))
    };
    let Some((_, by, ink)) = inked(size) else { return };
    let fits = (room.width() / (ink.width() * by)).min(room.height() / (ink.height() * by)).min(1.0);
    // Laid out anew at that size: a large picture drawn small is ragged.
    let Some((galley, by, ink)) = inked(size * fits) else { return };
    let mut shape = TextShape::new(Pos2::ZERO, galley, colour);
    shape.transform(TSTransform::new(room.center().to_vec2() - ink.center().to_vec2() * by, by));
    painter.add(shape);
}

/// Writes the `number` of a character in the middle of `room`, `size` points per em, where the room has air around it at that
/// size. A smaller one could not be read: the room stays empty.
pub fn put_number(painter: &Painter, number: &str, room: Rect, size: f32, colour: Color32) {
    let room = room.shrink(gap::XS);
    let (galley, by) = laid(painter, number, size, colour);
    let ink = galley.mesh_bounds;
    if ink.width() * by <= room.width() && ink.height() * by <= room.height() {
        put_middle(painter, number, room, size, colour);
    }
}

/// Writes `sign` on the baseline of its cell, no wider than the cell.
pub fn stand_sign(painter: &Painter, view: &View, sign: &str, cell: Cell, colour: Color32) {
    let foot = pos2(cell.room.center().x, cell.base);
    put_sign(painter, sign, foot, sign_size(view, sign, cell.scale), cell.room.width(), colour);
}

/// `name` in small letters, on two lines where it is wider than `width`, and cut with … after these.
fn named(painter: &Painter, name: &str, width: f32, colour: Color32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(name.to_string(), TextFormat::simple(font(size::CAPTION), colour));
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    job.wrap.max_rows = LINES;
    painter.layout_job(job)
}

/// Whether nothing is to be drawn for `name`: a space, a joiner.
pub fn is_blank(view: &View, name: &str) -> bool {
    view.doc.order.entry(name).is_some_and(|e| e.kind == Kind::Blank)
}

/// The sign of a space or a joiner in `room`, as high as an em: a bracket as wide as the glyph, or a stroke for one without
/// a width. With `told` its width stands over it where it has room.
pub fn blank(painter: &Painter, look: &Look, view: &View, name: &str, room: Rect, told: bool) {
    let width = view.get(name).width;
    let wide = (width as f32 * room.height() / view.em() as f32).min(room.width()).max(0.0);
    let (middle, foot, ends) = (room.center().x, room.center().y + FOOT * room.height(), (ENDS * room.height()).max(3.0));
    let stroke = Stroke::new(1.0, look.quiet);
    if wide < 2.0 {
        painter.vline(middle, foot - 2.0 * ends..=foot, stroke);
    } else {
        let (left, right) = (middle - wide / 2.0, middle + wide / 2.0);
        painter.hline(left..=right, foot, stroke);
        painter.vline(left, foot - ends..=foot, stroke);
        painter.vline(right, foot - ends..=foot, stroke);
    }
    if told {
        let galley = lay(painter, &number(width.round()), font(size::CAPTION), look.quiet);
        let at = pos2(middle - galley.size().x / 2.0, foot - 2.0 * ends - galley.size().y);
        if galley.size().x <= room.width() && at.y >= room.top() {
            painter.galley(at, galley, look.quiet);
        }
    }
}

/// The letter `name`, which is not drawn, in the middle of `room`.
pub fn pale(painter: &Painter, look: &Look, view: &View, name: &str, room: Rect) {
    if !(room.width() > 1.0 && room.height() > 1.0) {
        return;
    }
    if is_blank(view, name) {
        blank(painter, look, view, name, room, true);
        return;
    }
    let (galley, colour) = match sign(&view.doc, name) {
        Some(sign) => {
            let high = room.height() * SIGN;
            let galley = lay(painter, &sign, font(high), look.pale);
            let fits = room.width() / galley.size().x.max(1.0);
            (if fits < 1.0 { lay(painter, &sign, font(high * fits), look.pale) } else { galley }, look.pale)
        }
        None => (named(painter, name, room.width(), look.quiet), look.quiet),
    };
    painter.galley(room.center() - galley.size() / 2.0, galley, colour);
}

/// How wide `name` is beside other letters `size` points to the em, `scale` points per font unit.
pub fn width(painter: &Painter, look: &Look, view: &View, name: &str, size: f32, scale: f32) -> f32 {
    if stands(view, name) {
        view.shown(name).0.width as f32 * scale
    } else if is_blank(view, name) {
        (view.get(name).width as f32 * scale).max(size * WIDE)
    } else if let Some(sign) = sign(&view.doc, name) {
        let (galley, by) = laid(painter, &sign, sign_size(view, &sign, scale), look.pale);
        galley.size().x * by
    } else {
        named(painter, name, NAME, look.quiet).size().x
    }
}

/// The baseline for outlines with these boxes in `room`: `base`, so that letters beside each other stand on one line. Where
/// they would reach more than `over` points over the room that way, or some way under it, their middle is in its middle.
pub fn baseline(boxes: impl IntoIterator<Item = kurbo::Rect>, room: Rect, (base, scale): (f32, f32), over: f32) -> f32 {
    let Some(all) = boxes.into_iter().reduce(|a, b| a.union(b)) else { return base };
    let (top, bottom) = (base - all.y1 as f32 * scale, base - all.y0 as f32 * scale);
    if top >= room.top() - over && bottom <= room.bottom() + over * LOWER { base } else { room.center().y + all.center().y as f32 * scale }
}

/// Where a letter begins on its baseline, and its points per font unit: in the middle of its width, as large as `cell`
/// says. A drawing that is larger than the room is made smaller, and one that would stand outside it, more than `over`
/// points, stands with the middle of its own box in the middle of the room.
pub fn stand(drawn: &Drawn, cell: Cell, over: f32) -> (Pos2, f32) {
    let Cell { room, base, scale } = cell;
    let middle = |scale: f32| room.center().x - drawn.width as f32 * scale / 2.0;
    let Some(b) = drawn.bounds.filter(|_| room.width() > 1.0 && room.height() > 1.0) else { return (pos2(middle(scale), base), scale) };
    let fits = |has: f64, room: f32, more: f32| if has as f32 * scale <= room + more { scale } else { room / has as f32 };
    let scale = fits(b.width(), room.width(), 2.0 * over).min(fits(b.height(), room.height(), over * (1.0 + LOWER)));
    let x = middle(scale);
    let inside = x + b.x0 as f32 * scale >= room.left() - over && x + b.x1 as f32 * scale <= room.right() + over;
    let x = if inside { x } else { room.center().x - b.center().x as f32 * scale };
    (pos2(x, baseline([b], room, (base, scale), over)), scale)
}

/// Draws the letter `name` in the middle of its cell in `colour`; pale when it is not drawn or another weight stands in.
pub fn letter(painter: &Painter, look: &Look, view: &View, ink: &Ink, name: &str, cell: Cell, colour: Color32) {
    if stands(view, name) {
        let (drawn, instead) = view.shown(name);
        let colour = if instead.is_some() { look.pale } else { colour };
        let (at, scale) = stand(&drawn, cell, cell.room.height() * HIGHER);
        ink.letter(painter, &drawn, at, scale, colour);
    } else if let Some(sign) = sign(&view.doc, name).filter(|_| !is_blank(view, name)) {
        stand_sign(painter, view, &sign, cell, look.pale);
    } else {
        pale(painter, look, view, name, cell.room);
    }
}

/// Draws `name` with the middle of its outline in the middle of `room`, at most `most` points per font unit and as small
/// as it takes to fit; pale when it is not drawn. For marks, whose place over a letter says nothing in a list.
pub fn fitted(painter: &Painter, look: &Look, view: &View, ink: &Ink, name: &str, (room, most): (Rect, f32), colour: Color32) {
    if !stands(view, name) {
        pale(painter, look, view, name, room);
        return;
    }
    let (drawn, instead) = view.shown(name);
    let colour = if instead.is_some() { look.pale } else { colour };
    let Some(b) = drawn.bounds else { return };
    let fits = (room.width() / b.width().max(1.0) as f32).min(room.height() / b.height().max(1.0) as f32);
    let (scale, middle) = (most.min(fits), b.center());
    let origin = pos2(room.center().x - middle.x as f32 * scale, room.center().y + middle.y as f32 * scale);
    ink.letter(painter, &drawn, origin, scale, colour);
}

/// Draws the glyphs `names` beside each other, `size` points to the em, from the end of `room` where one begins to read and
/// around its middle: as many as fit, then an ellipsis for the others. They are a list; [`line`] draws a text.
pub fn row<'n>(
    painter: &Painter,
    look: &Look,
    view: &View,
    ink: &Ink,
    names: impl IntoIterator<Item = &'n str>,
    (room, size): (Rect, f32),
    colour: Color32,
) {
    let scale = size / view.em() as f32;
    let base = room.center().y + size * MIDDLE;
    let apart = size * APART;
    let dots = lay(painter, "\u{2026}", font(size), colour);
    let mut names = names.into_iter().peekable();
    let way = Way::of(room);
    let mut left = room.left();
    while let Some(name) = names.next() {
        let wide = width(painter, look, view, name, size, scale);
        let after = if names.peek().is_some() { apart + dots.size().x } else { 0.0 };
        if left + wide + after > room.right() {
            if left + dots.size().x <= room.right() {
                let at = way.rect(Rect::from_min_size(pos2(left, room.center().y - dots.size().y / 2.0), dots.size()));
                painter.galley(at.min, dots, colour);
            }
            return;
        }
        let cell = way.rect(Rect::from_min_max(pos2(left, room.top()), pos2(left + wide, room.bottom())));
        letter(painter, look, view, ink, name, Cell { room: cell, base, scale }, colour);
        left += wide + apart;
    }
}

/// Draws the letters of `line` where `stage` stands them, pale those another weight stands in for. One that is not drawn
/// yet shows pale in the room it has.
pub fn line(painter: &Painter, look: &Look, view: &View, ink: &Ink, line: &Line, stage: Stage, colour: Color32) {
    let em = view.em() as f32 * stage.scale;
    for placed in &line.letters {
        let colour = placed.colour(look, colour);
        if stands(view, &placed.name) {
            ink.letter(painter, &placed.letter, stage.point(placed.x, 0.0), stage.scale, colour);
        } else {
            let (top, bottom) = (stage.origin.y - OVER * em, stage.origin.y + UNDER * em);
            let room = Rect::from_min_max(pos2(stage.x(placed.x), top), pos2(stage.x(placed.end()), bottom));
            if is_blank(view, &placed.name) {
                blank(painter, look, view, &placed.name, room, false);
            } else {
                letter(painter, look, view, ink, &placed.name, Cell { room, base: stage.origin.y, scale: stage.scale }, colour);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use craft::behavior::kurbo::{self, Shape as _};
    use egui::{Rect, pos2, vec2};

    use super::{Cell, sign_of, stand};
    use crate::places::shared::doc::Doc;
    use crate::places::shared::store::Drawn;
    use crate::places::testing::font;

    /// Without a window every character has a picture.
    #[test]
    fn the_sign_of_a_mark_stands_on_its_ring() {
        let doc = Doc::read(&mut font(), None).unwrap();
        for (c, sign) in [('\u{301}', Some("\u{25CC}\u{301}")), ('n', Some("n")), (' ', None)] {
            assert_eq!(sign_of(&doc, doc.data.as_deref(), c).as_deref(), sign, "{c:?}");
        }
    }

    /// The cell of a grid 80 points high at an em of 1000: letters stand on one line, and whatever would leave the cell
    /// stands in its middle.
    #[test]
    fn a_drawing_stands_on_the_line_or_in_the_middle_of_its_cell() {
        let room = Rect::from_min_size(pos2(100.0, 200.0), vec2(76.0, 76.0));
        let cell = Cell { room, base: 255.0, scale: 0.07 };
        let over = 12.0;
        // What it is, its box, its width, whether it keeps the line, the middle of its width, and its size.
        for (what, (x0, y0, x1, y1), width, line, middle, whole) in [
            ("a letter", (40.0, 0.0, 460.0, 700.0), 500.0, true, true, true),
            ("a letter with a descender", (40.0, -210.0, 460.0, 500.0), 500.0, true, true, true),
            ("a capital with an accent", (40.0, 0.0, 560.0, 930.0), 600.0, true, true, true),
            ("a capital with two accents", (40.0, 0.0, 560.0, 1080.0), 600.0, false, true, true),
            ("a mark far above", (100.0, 1000.0, 300.0, 1150.0), 400.0, false, true, true),
            ("a mark far below", (100.0, -700.0, 300.0, -550.0), 400.0, false, true, true),
            ("a mark without a width, to the left", (-900.0, 500.0, -700.0, 650.0), 0.0, true, false, true),
            ("a mark above and to the left", (-900.0, 1200.0, -700.0, 1350.0), 0.0, false, false, true),
            ("a long dash", (0.0, 250.0, 2000.0, 320.0), 2000.0, true, true, false),
            ("a tall sign", (0.0, -1100.0, 500.0, 1900.0), 500.0, false, true, false),
        ] {
            let drawn = Drawn::new(kurbo::Rect::new(x0, y0, x1, y1).to_path(0.1), width);
            let (at, scale) = stand(&drawn, cell, over);
            let (left, right) = (at.x + x0 as f32 * scale, at.x + x1 as f32 * scale);
            let (top, bottom) = (at.y - y1 as f32 * scale, at.y - y0 as f32 * scale);
            assert!(left >= room.left() - over - 0.1 && right <= room.right() + over + 0.1, "{what}: {left} to {right}");
            assert!(top >= room.top() - over - 0.1 && bottom <= room.bottom() + over / 2.0, "{what}: {top} to {bottom}");
            let centred = (at.x + width as f32 * scale / 2.0 - room.center().x).abs() < 0.1;
            assert_eq!((at.y == cell.base, centred, scale == cell.scale), (line, middle, whole), "{what}");
        }
        // A letter with nothing in it, and a cell without room.
        let empty = Drawn::new(Default::default(), 500.0);
        assert_eq!(stand(&empty, cell, over), (pos2(room.center().x - 17.5, cell.base), cell.scale));
        let flat = Cell { room: Rect::from_min_size(room.min, vec2(0.0, 76.0)), ..cell };
        assert_eq!(stand(&Drawn::new(kurbo::Rect::new(0.0, 0.0, 9.0, 9.0).to_path(0.1), 0.0), flat, over).1, cell.scale);
    }
}
