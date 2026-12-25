//! The sides on the canvas: in the line in use every letter shows both with the room there, the held one the chosen side as a
//! field. And the line that measures at a height.

use std::sync::Arc;

use craft::behavior::kurbo::Point;
use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, CursorIcon, Galley, Painter, Rangef, Rect, Stroke, Ui, Vec2, pos2, vec2};

use super::super::Canvas;
use super::super::lay::{Gap, Letter, Line};
use super::sides;
use super::{Space, SpaceToolWords, Typing, fill, held, pane, side_of};
use crate::places::PlaceCx;
use crate::places::kit::text::say_on;
use crate::places::kit::{self, Icon, lay, number, press};
use crate::places::shared::line::{Side, Stage};
use crate::places::tokens::{Look, bold, font, size};

/// The dashes of a joined side, and the space between them, in points.
const DASH: (f32, f32) = (4.0, 3.0);

/// The numbers under a line, in points: the middle of their first row under it, how far apart rows are, how far a number is
/// from the side it belongs to, and the least room between two of one letter.
const LOW: f32 = 10.0;
const ROW: f32 = 12.0;
/// From the middle of a row to the end of the field that opens there.
const OPEN: f32 = 20.0;
const INSIDE: f32 = 4.0;
const APART: f32 = 5.0;
/// The narrowest letter that has numbers. The held one has them always.
const LEAST: f32 = 14.0;
/// What a press takes around a number.
const AROUND: Vec2 = vec2(3.0, 2.0);

/// How much of its color the field of the chosen side has.
const FIELD: f32 = 0.18;
/// The least width of that field, and half that of the band that shows which side a press would take, in points.
const THIN: f32 = 1.5;
const GHOST: f32 = 3.0;

/// Where the numbers of both sides of a letter stand, and in how many rows: beside each other, each at its side. In a narrow
/// letter the left one stands over the right one. `across` goes from side to side, `first` is the middle of the upper row.
pub(super) fn places([left, right]: [Vec2; 2], across: Rangef, first: f32) -> ([Rect; 2], f32) {
    let (from, to) = (across.min + INSIDE, across.max - INSIDE);
    if from + left.x + APART <= to - right.x {
        let at = |x: f32, size: Vec2| Rect::from_min_size(pos2(x, first - size.y / 2.0), size);
        return ([at(from, left), at(to - right.x, right)], 1.0);
    }
    let at = |row: f32, size: Vec2| Rect::from_center_size(pos2(across.center(), first + ROW * row), size);
    ([at(0.0, left), at(1.0, right)], 2.0)
}

/// Writes the rooms of a letter under it. Gives where they stand and in how many rows, `None` in a letter too narrow for them.
fn small(painter: &Painter, colour: Color32, across: Rangef, first: f32, rooms: [f64; 2]) -> Option<([Rect; 2], f32)> {
    if across.span() < LEAST {
        return None;
    }
    let galleys = rooms.map(|room| lay(painter, &number(room.round()), font(size::CAPTION), colour));
    let [left, right] = &galleys;
    let (rects, rows) = places([left.size(), right.size()], across, first);
    for (rect, galley) in rects.into_iter().zip(galleys) {
        painter.galley(rect.min, galley, colour);
    }
    Some((rects, rows))
}

/// A number on the canvas under a letter that is not held: a press on it takes its letter and types into it.
pub(super) struct Low {
    /// The line and the letter in it.
    pub at: (usize, usize),
    pub what: Typing,
    pub rect: Rect,
}

/// The room of each letter of a line for its numbers: the letters from end to end, but two that kerning pushes into
/// each other share what they have in common.
pub(super) fn shares(ends: impl Iterator<Item = (f64, f64)>, gaps: &[Gap]) -> Vec<(f64, f64)> {
    let mut all: Vec<(f64, f64)> = ends.collect();
    for gap in gaps.iter().filter(|gap| gap.from > gap.to) {
        let middle = (gap.from + gap.to) / 2.0;
        if let Some(left) = all.get_mut(gap.left) {
            left.1 = middle;
        }
        if let Some(right) = all.get_mut(gap.right) {
            right.0 = middle;
        }
    }
    all
}

/// [`shares`] of the letters of a line.
fn shares_of(line: &Line) -> Vec<(f64, f64)> {
    shares(line.letters.iter().map(|letter| (letter.x, letter.x + letter.drawn.width)), &line.gaps)
}

/// A letter whose sides are painted.
struct Sided<'a> {
    /// The line, and the letter in it.
    at: (usize, usize),
    line: &'a Line,
    letter: &'a Letter,
    stage: Stage,
    /// From the top of the line to its foot.
    high: Rangef,
    /// The middle of the first row of numbers under it.
    first: f32,
}

/// Paints both sides of a letter: a line each, and of the held one the room of the chosen side.
fn sides_of(one: &Sided<'_>, held: bool, tool: &Space, painter: &Painter, look: &Look) {
    let (letter, view) = (one.letter, &one.line.view);
    let weight = view.weight();
    for (side, x) in [(Side::Left, letter.x), (Side::Right, letter.x + letter.drawn.width)] {
        let edge = one.stage.x(x);
        let room = side_of(&letter.drawn, side);
        let inner = edge + (if side == Side::Left { room } else { -room }) as f32 * one.stage.scale;
        let (low, high) = (edge.min(inner), edge.max(inner));
        let joins = weight.is_some_and(|w| sides::joined(&view.doc.font, w, &letter.name, letter.to_left, side));
        if held && tool.side == side && letter.drawn.bounds.is_some() {
            let field = Rect::from_x_y_ranges(low..=high.max(low + THIN), one.high);
            painter.rect_filled(field, 0.0, look.hold.gamma_multiply(FIELD));
        }
        let ghost = !held && tool.ghost == Some((one.at.0, one.at.1, side));
        if ghost {
            let band = Rect::from_x_y_ranges(low.min(edge - GHOST)..=high.max(edge + GHOST), one.high);
            painter.rect_filled(band, 0.0, look.side_rest);
            if !joins && !tool.numbers {
                let (x, anchor) = if side == Side::Left { (edge + INSIDE, Align2::LEFT_CENTER) } else { (edge - INSIDE, Align2::RIGHT_CENTER) };
                say_on(painter, pos2(x, one.first), anchor, &number(room.round()), font(size::CAPTION), look.quiet);
            }
        }
        let colour = match (held, ghost) {
            (true, _) => look.hold,
            (_, true) => look.quiet,
            _ => look.side,
        };
        let ends = [pos2(edge, one.high.min), pos2(edge, one.high.max)];
        if joins {
            painter.extend(egui::Shape::dashed_line(&ends, Stroke::new(1.0, colour), DASH.0, DASH.1));
        } else {
            painter.line_segment(ends, Stroke::new(1.0, colour));
        }
    }
}

pub(super) fn edges(tool: &Space, painter: &Painter, look: &Look, canvas: &Canvas) {
    let used = canvas.in_use();
    let spot = canvas.held_spot().and_then(|spot| canvas.laid.find(spot));
    let across = canvas.eye.paper.x_range();
    let seen = canvas.laid.seen(&canvas.eye);
    let mut low = Vec::new();
    let lines = canvas.laid.lines.iter().enumerate().skip(seen.start).take(seen.len());
    for (l, line) in lines.filter(|(_, line)| Some(line.text) == used) {
        let stage = canvas.eye.stage(line, 0.0);
        let y = |y: f64| canvas.eye.to_screen(Point::new(line.left, y)).y;
        let high = Rangef::new(y(line.top), y(line.bottom));
        let level = canvas.height.on.then(|| stage.point(0.0, canvas.height.of(&line.view)).y);
        if let Some(level) = level {
            painter.hline(across, level, Stroke::new(1.0, look.good));
        }
        let shares = if tool.numbers || level.is_some() { shares_of(line) } else { Vec::new() };
        let rows = if tool.numbers && level.is_some() { 2.0 } else { 1.0 };
        let under = canvas.uncovered(high.max + LOW, ROW * (rows - 1.0) + OPEN);
        let mut held = None;
        for (i, letter) in line.letters.iter().enumerate().filter(|(_, l)| l.stands() && l.missing.is_none() && !l.is_around()) {
            let (from, to) = (stage.x(letter.x), stage.x(letter.x + letter.drawn.width));
            if to < across.min || from > across.max {
                continue;
            }
            let ours = spot == Some((l, i));
            let own = shares.get(i).map_or(Rangef::new(from, to), |(from, to)| Rangef::new(stage.x(*from), stage.x(*to)));
            let mut first = under;
            // The numbers of the held letter are fields ([`numbers`]).
            if tool.numbers && !ours {
                if letter.drawn.bounds.is_some() {
                    if let Some((rects, rows)) = small(painter, look.quiet, own, first, [letter.drawn.left(), letter.drawn.right()]) {
                        let whats = [Typing::Side(Side::Left), Typing::Side(Side::Right)];
                        low.extend(whats.into_iter().zip(rects).map(|(what, rect)| Low { at: (l, i), what, rect: rect.expand2(AROUND) }));
                        first += ROW * rows;
                    }
                } else if own.span() >= LEAST {
                    let width = number(letter.drawn.width.round());
                    let rect = say_on(painter, pos2(own.center(), first), Align2::CENTER_CENTER, &width, font(size::CAPTION), look.quiet);
                    low.push(Low { at: (l, i), what: Typing::Width, rect: rect.expand2(AROUND) });
                }
            }
            if let Some(level) = level
                && let Some(rooms) = tool.level.rooms(&canvas.height, &line.view, letter)
            {
                for (edge, ink) in [(from, rooms.first), (to, rooms.last)] {
                    let ink = stage.x(letter.x + ink);
                    painter.hline(edge.min(ink)..=edge.max(ink), level, Stroke::new(3.0, look.good));
                }
                if !ours && let Some((rects, _)) = small(painter, look.good, own, first, [rooms.left, rooms.right]) {
                    let whats = [Side::Left, Side::Right].map(Typing::Level);
                    low.extend(whats.into_iter().zip(rects).map(|(what, rect)| Low { at: (l, i), what, rect: rect.expand2(AROUND) }));
                }
            }
            for (side, edge) in [(Side::Left, from + 4.0), (Side::Right, to - 4.0)] {
                if tool.off(&letter.name, &line.view, side).is_some() {
                    painter.circle_filled(pos2(edge, high.min - 4.0), 2.5, look.warn);
                }
            }
            let one = Sided { at: (l, i), line, letter, stage, high, first: under };
            if ours {
                held = Some(one);
            } else {
                sides_of(&one, false, tool, painter, look);
            }
        }
        // Where two letters meet the side of the held one shows.
        if let Some(one) = held {
            sides_of(&one, true, tool, painter, look);
        }
    }
    tool.low.replace(low);
}

/// What a letter has to have for the signs under both its sides, and how high they are.
const SIGNS: f32 = 90.0;
const HIGH: f32 = 24.0;

/// The numbers of the held letter, each one a field once it is pressed: the rooms of its sides, or the width of a letter in
/// which nothing is drawn, and under them the rooms at the line that measures. Below stand the signs at sides that no longer
/// follow.
pub(super) fn numbers(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    // What is typed into is a number that shows: with its number gone, the typing has ended.
    let Some(one) = held(canvas).filter(|one| one.stands && !one.missing) else {
        tool.typing = None;
        return;
    };
    let Some((line, letter)) = canvas.held() else {
        tool.typing = None;
        return;
    };
    let stage = canvas.eye.stage(line, 0.0);
    let bottom = canvas.eye.to_screen(Point::new(line.left, line.bottom)).y;
    let at = canvas.held_spot().and_then(|spot| canvas.laid.find(spot)).map(|(_, i)| i);
    let ends = at.and_then(|i| shares_of(line).get(i).copied()).unwrap_or((letter.x, letter.x + letter.drawn.width));
    let own = widened(Rangef::new(stage.x(ends.0), stage.x(ends.1)), LEAST);
    let look = Look::of(ui);
    let words = Env::of(ui).words::<SpaceToolWords>();
    let links = tool.links(cx);
    let kind = tool.kind(&one, cx);
    let shown = cx.view.doc.show(&one.name);
    let rooms = canvas.height.on.then(|| tool.level.rooms(&canvas.height, &one.view, letter)).flatten();
    let height = number(canvas.height.of(&one.view));

    let chosen = |what: Typing| what == Typing::Width || what == Typing::Side(tool.side);
    let colour = |what: Typing| match what {
        _ if chosen(what) => look.hold,
        Typing::Level(_) => look.good,
        _ => look.quiet,
    };
    let text = |what: Typing| {
        let value = match what {
            Typing::Side(side) => side_of(&one.drawn, side),
            Typing::Width => one.drawn.width,
            Typing::Level(side) => rooms.map_or(0.0, |rooms| rooms.at(side)),
        };
        let face = if chosen(what) { bold(size::CAPTION) } else { font(size::CAPTION) };
        lay(ui.painter(), &number(value.round()), face, colour(what))
    };
    let mut stand: Vec<(Typing, Arc<Galley>, Rect)> = Vec::new();
    let start = bottom + LOW;
    let mut first = start;
    if one.drawn.bounds.is_none() {
        let galley = text(Typing::Width);
        let rect = Rect::from_center_size(pos2(own.center(), first), galley.size());
        stand.push((Typing::Width, galley, rect));
        first += ROW;
    } else {
        let level = rooms.map(|_| [Side::Left, Side::Right].map(Typing::Level));
        for whats in [Some([Side::Left, Side::Right].map(Typing::Side)), level].into_iter().flatten() {
            let galleys = whats.map(&text);
            let [left, right] = &galleys;
            let (rects, rows) = places([left.size(), right.size()], own, first);
            stand.extend(whats.into_iter().zip(galleys).zip(rects).map(|((what, galley), rect)| (what, galley, rect)));
            first += ROW * rows;
        }
    }
    // The signs come after the last row, a field that opens there reaches further down than its row.
    let signs = [Side::Left, Side::Right].into_iter().any(|side| tool.off(&one.name, &one.view, side).is_some());
    let need = first - start + if signs { HIGH } else { OPEN - ROW };
    let up = canvas.uncovered(start, need) - start;
    first += up;
    for (.., rect) in &mut stand {
        *rect = rect.translate(vec2(0.0, up));
    }
    let colours: Vec<Color32> = stand.iter().map(|(what, ..)| colour(*what)).collect();

    // The field that is typed into is larger than its number and covers those beside it.
    let open = tool.typing.and_then(|(typing, _)| stand.iter().find(|(what, ..)| *what == typing)).map(|(what, _, rect)| (*what, rect.min));
    if open.is_none() {
        tool.typing = None;
    }
    let field = open.map(|(what, at)| (what, Rect::from_min_size(at, vec2(84.0, 26.0))));
    let foot = field.map_or(0.0, |(_, field)| field.bottom()).max(first - ROW / 2.0) + 2.0;
    let mut tabbed = None;
    for ((what, galley, rect), colour) in stand.into_iter().zip(colours) {
        if field.is_some_and(|(typing, field)| typing != what && field.intersects(rect)) {
            continue;
        }
        let name = match what {
            Typing::Side(Side::Left) => fill(words.left_of.as_str(), "letter", &shown),
            Typing::Side(Side::Right) => fill(words.right_of.as_str(), "letter", &shown),
            Typing::Width => fill(words.width_of.as_str(), "letter", &shown),
            Typing::Level(side) => {
                let of = if side == Side::Left { words.left_at.as_str() } else { words.right_at.as_str() };
                craft::i18n::fmt(of, &[("height", &height), ("letter", &shown)])
            }
        };
        let key = (what, if matches!(what, Typing::Level(_)) { height.as_str() } else { "" }, &shown);
        // What one types into: a side that follows another says which one.
        let reads = match what {
            Typing::Side(side) if Space::joined(&one, cx, side) => words.joined.as_str().to_string(),
            Typing::Side(side) => Space::reads(cx, &links, &one, side),
            Typing::Width => Space::reads_width(cx, &links, &one),
            Typing::Level(side) => number(rooms.map_or(0.0, |rooms| rooms.at(side)).round()),
        };
        if let Some((_, field)) = field.filter(|(typing, _)| *typing == what) {
            let fresh = tool.typing.is_some_and(|(_, fresh)| fresh);
            kit::text::take_room(ui.ctx(), cx.slot, field);
            let typed = kit::typed_number(ui, field, cx.slot.with(("edit space typing", key)), &name, &reads, "", fresh);
            if fresh {
                tool.typing = Some((what, !typed.has_focus));
            } else if !typed.has_focus {
                tool.typing = None;
            }
            if let Some(forward) = typed.left_by_tab {
                tabbed = Some((what, forward));
            }
            if typed.entered.is_some() && !typed.stepped {
                tool.typing = None;
            }
            tool.typed_value(what, &typed, canvas, cx, &words);
            continue;
        }
        let around = rect.expand2(AROUND);
        kit::text::take_room(ui.ctx(), cx.slot, around);
        let can = match what {
            Typing::Side(side) | Typing::Level(side) => kind.takes(side),
            Typing::Width => kind.has_width(),
        };
        let follows = reads != galley.text();
        let response = press(ui, around, cx.slot.with(("edit space number", key)), &format!("{name} {reads}"), can).on_hover_cursor(CursorIcon::Text);
        let response = if follows { response.on_hover_text(reads.as_str()) } else { response };
        ui.painter().galley(rect.min, galley, colour);
        // The name of a number that cannot change stands there all the same.
        if response.clicked() && can {
            tool.finish(cx);
            if let Typing::Side(side) | Typing::Level(side) = what {
                tool.side = side;
            }
            tool.typing = Some((what, true));
        }
    }
    if tool.drag.is_some_and(|drag| drag.every) {
        let at = pos2(own.min + INSIDE, foot + HIGH / 2.0);
        kit::way::as_it_is(|| kit::mark(ui, at, Icon::Weights, words.every_weight.as_str(), look.hold));
    }
    let under = widened(own, SIGNS);
    let mut agreed = None;
    for side in [Side::Left, Side::Right] {
        let Some(to) = tool.off(&one.name, &one.view, side) else { continue };
        let room = pane::set_to_size(ui, to);
        let x = if side == Side::Left { under.min } else { under.max - room.x };
        let rect = Rect::from_min_size(pos2(x, foot), room);
        kit::text::take_room(ui.ctx(), cx.slot, rect);
        if pane::set_to(ui, rect, cx.slot.with(("edit space set to", side == Side::Left)), to, &words) {
            agreed = Some(side);
        }
    }
    if let Some(side) = agreed {
        tool.agree(side, canvas, cx);
    }
    if let Some((from, forward)) = tabbed {
        tool.next_number(from, forward, canvas, cx);
        if tool.typing.is_none() {
            // After the last number the keys are the canvas's again.
            kit::end_typing(ui.ctx());
        }
    }
}

/// `across`, or where it is less than `least` that much around its middle.
fn widened(across: Rangef, least: f32) -> Rangef {
    let half = across.span().max(least) / 2.0;
    Rangef::new(across.center() - half, across.center() + half)
}
