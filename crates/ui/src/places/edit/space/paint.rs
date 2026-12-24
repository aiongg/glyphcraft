//! The sides on the canvas: every letter shows both, the held one its room and numbers at all its places. And the line that
//! measures at a height.

use craft::behavior::kurbo::Point;
use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, CursorIcon, Galley, Painter, Rangef, Rect, Stroke, Ui, pos2, vec2};

use super::super::Canvas;
use super::super::lay::Gap;
use super::sides;
use super::{Space, SpaceToolWords, Typing, fill, held, pane, side_of};
use crate::places::PlaceCx;
use crate::places::kit::text::say_on;
use crate::places::kit::{self, Icon, lay, number, press};
use crate::places::shared::line::Side;
use crate::places::tokens::{Look, bold, font, gap, size};

/// The dashes of a joined side, and the space between them, in points.
const DASH: (f32, f32) = (4.0, 3.0);

/// The small numbers under a letter: how far from the end of its sides, and how far apart the rows are where they do not
/// fit in one.
const LOW: f32 = 8.0;
const ROW: f32 = 11.0;
/// The least room between numbers beside each other, and the narrowest letter that has any.
const APART: f32 = 5.0;
const LEAST: f32 = 14.0;

/// Half the least width of the band that shows which side a press would take, in points.
const GHOST: f32 = 3.0;

/// Small numbers under a letter: its rooms at the ends of `across`, and with `width` its width between them. Where that does not
/// fit in one row the width stands over the rooms, and in a narrow letter the left room over the right one. `foot` is the
/// middle of the lowest row, or with `down` that of the highest. Gives where the left room, the right one and the width stand.
fn small(
    painter: &Painter,
    colour: Color32,
    across: Rangef,
    foot: f32,
    down: bool,
    rooms: [f64; 2],
    width: Option<(f64, Color32)>,
) -> [Option<Rect>; 3] {
    if across.span() < LEAST {
        return [None; 3];
    }
    let put = |value: f64, colour: Color32| lay(painter, &number(value.round()), font(size::CAPTION), colour);
    let [left, right] = rooms.map(|room| put(room, colour));
    let width = width.map(|(width, colour)| put(width, colour));
    let (from, to, middle) = (across.min + 2.0, across.max - 2.0, across.center());
    let beside = from + left.size().x + APART <= to - right.size().x;
    let half = width.as_ref().map_or(0.0, |width| width.size().x / 2.0) + APART;
    let between = beside && middle - half >= from + left.size().x && middle + half <= to - right.size().x;
    // The rows count from the lowest one up, with `down` from the highest one down.
    let row = |row: f32| if down { foot + ROW * row } else { foot - ROW * row };
    let centred = |galley: &Galley| middle - galley.size().x / 2.0;
    let (first, second): (f32, f32) = match (beside, down) {
        (true, _) => (0.0, 0.0),
        (false, true) => (0.0, 1.0),
        (false, false) => (1.0, 0.0),
    };
    let lefts = pos2(if beside { from } else { centred(&left) }, row(first));
    let rights = pos2(if beside { to - right.size().x } else { centred(&right) }, row(second));
    let over = if between { 0.0 } else { first.max(second) + 1.0 };
    let middles = width.map(|width| (pos2(centred(&width), row(over)), width));
    [Some((lefts, left)), Some((rights, right)), middles].map(|one| {
        let (at, galley) = one?;
        let rect = Rect::from_min_size(pos2(at.x, at.y - galley.size().y / 2.0), galley.size());
        painter.galley(rect.min, galley, colour);
        Some(rect)
    })
}

/// A small number on the canvas: a press on it takes its letter and types into it.
pub(super) struct Low {
    /// The line and the letter in it.
    pub at: (usize, usize),
    pub what: Typing,
    pub rect: Rect,
}

/// The room of each letter of a line for its small numbers: the letters from end to end, but two that kerning pushes into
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

/// What `taken` leaves of `across` in the rows between two heights.
pub(super) fn beside(across: Rangef, rows: Rangef, taken: &[Rect]) -> Rangef {
    let over = |rect: &&Rect| rect.top() < rows.max && rect.bottom() > rows.min;
    taken.iter().filter(over).fold(across, |free, rect| {
        if rect.right() <= free.min || rect.left() >= free.max {
            free
        } else if rect.center().x < free.center() {
            Rangef::new(rect.right(), free.max)
        } else {
            Rangef::new(free.min, rect.left())
        }
    })
}

pub(super) fn edges(tool: &Space, painter: &Painter, look: &Look, canvas: &Canvas) {
    let held = canvas.held().map(|(_, letter)| letter.name.clone()).filter(|name| !name.is_empty());
    let spot = canvas.held_spot().and_then(|spot| canvas.laid.find(spot));
    let across = canvas.eye.paper.x_range();
    let seen = canvas.laid.seen(&canvas.eye);
    let mut low = Vec::new();
    for (l, line) in canvas.laid.lines.iter().enumerate().skip(seen.start).take(seen.len()) {
        let stage = canvas.eye.stage(line, 0.0);
        let y = |y: f64| canvas.eye.to_screen(Point::new(line.left, y)).y;
        let (top, bottom) = (y(line.top) + 2.0, y(line.bottom) - 2.0);
        let weight = line.view.weight();
        let level = canvas.height.on.then(|| stage.point(0.0, canvas.height.of(&line.view)).y);
        if let Some(level) = level {
            painter.hline(across, level, Stroke::new(1.0, look.good));
        }
        let ends = line.letters.iter().map(|letter| (letter.x, letter.x + letter.drawn.width));
        let shares = if tool.numbers || level.is_some() { shares(ends, &line.gaps) } else { Vec::new() };
        for (i, letter) in line.letters.iter().enumerate().filter(|(_, l)| l.stands() && l.missing.is_none() && !l.is_around()) {
            let (from, to) = (stage.x(letter.x), stage.x(letter.x + letter.drawn.width));
            if to < across.min || from > across.max {
                continue;
            }
            let ours = held.as_ref() == Some(&letter.name);
            let own = shares.get(i).map_or(Rangef::new(from, to), |(from, to)| Rangef::new(stage.x(*from), stage.x(*to)));
            // The held letter has large ones, which the small ones of its neighbours give way to.
            if tool.numbers && spot != Some((l, i)) {
                let own = beside(own, Rangef::new(bottom - LOW - ROW * 2.5, bottom), &tool.taken);
                if letter.drawn.bounds.is_none() {
                    let galley = lay(painter, &number(letter.drawn.width.round()), font(size::CAPTION), look.text);
                    if own.span() > 0.0 {
                        let rect = Align2::CENTER_CENTER.anchor_size(pos2(own.center(), bottom - LOW), galley.size());
                        painter.galley(rect.min, galley, look.text);
                        low.push(Low { at: (l, i), what: Typing::Width, rect });
                    }
                } else {
                    let rooms = [letter.drawn.left(), letter.drawn.right()];
                    let rects = small(painter, look.quiet, own, bottom - LOW, false, rooms, Some((letter.drawn.width, look.text)));
                    let whats = [Typing::Side(Side::Left), Typing::Side(Side::Right), Typing::Width];
                    low.extend(whats.into_iter().zip(rects).filter_map(|(what, rect)| Some(Low { at: (l, i), what, rect: rect? })));
                }
            }
            if let Some(level) = level
                && let Some(rooms) = tool.level.rooms(&canvas.height, &line.view, letter)
            {
                for (edge, ink) in [(from, rooms.first), (to, rooms.last)] {
                    let ink = stage.x(letter.x + ink);
                    painter.hline(edge.min(ink)..=edge.max(ink), level, Stroke::new(3.0, look.good));
                }
                if spot != Some((l, i)) {
                    let own = beside(own, Rangef::new(bottom, bottom + LOW + ROW * 1.5), &tool.taken);
                    let rects = small(painter, look.good, own, bottom + LOW, true, [rooms.left, rooms.right], None);
                    let whats = [Side::Left, Side::Right].map(Typing::Level);
                    low.extend(whats.into_iter().zip(rects).filter_map(|(what, rect)| Some(Low { at: (l, i), what, rect: rect? })));
                }
            }
            for (side, edge) in [(Side::Left, from + 4.0), (Side::Right, to - 4.0)] {
                if tool.off(&letter.name, &line.view, side).is_some() {
                    painter.circle_filled(pos2(edge, top - 6.0), 2.5, look.warn);
                }
            }
            for (side, edge) in [(Side::Left, from), (Side::Right, to)] {
                let on = ours && tool.side == side;
                let ghost = !ours && tool.ghost == Some((l, i, side));
                if ours {
                    let room = side_of(&letter.drawn, side) as f32 * stage.scale;
                    let inner = if side == Side::Left { edge + room } else { edge - room };
                    let band = Rect::from_x_y_ranges(edge.min(inner)..=edge.max(inner).max(edge.min(inner) + 1.5), top..=bottom);
                    painter.rect_filled(band, 0.0, if on { look.side } else { look.side_rest });
                }
                let joins = weight.is_some_and(|w| sides::joined(&line.view.doc.font, w, &letter.name, letter.to_left, side));
                if ghost {
                    let room = side_of(&letter.drawn, side);
                    let inward = (if side == Side::Left { room } else { -room }) as f32 * stage.scale;
                    let (low, high) = (edge.min(edge + inward).min(edge - GHOST), edge.max(edge + inward).max(edge + GHOST));
                    painter.rect_filled(Rect::from_x_y_ranges(low..=high, top..=bottom), 0.0, look.side_rest);
                    if !joins {
                        let (x, anchor) = if side == Side::Left { (edge + 4.0, Align2::LEFT_CENTER) } else { (edge - 4.0, Align2::RIGHT_CENTER) };
                        say_on(painter, pos2(x, bottom - 14.0), anchor, &number(room.round()), font(size::SMALL), look.quiet);
                    }
                }
                let stroke = match (on, ours || ghost) {
                    (true, _) => Stroke::new(2.0, look.hold),
                    (false, true) => Stroke::new(1.0, look.quiet),
                    _ => Stroke::new(1.0, look.hair),
                };
                let ends = [pos2(edge, top), pos2(edge, bottom)];
                if joins {
                    painter.extend(egui::Shape::dashed_line(&ends, stroke, DASH.0, DASH.1));
                } else {
                    painter.line_segment(ends, stroke);
                }
            }
        }
    }
    tool.low.replace(low);
}

/// The height of a number of the held letter, and what the letter has to leave free for it.
const HIGH: f32 = 24.0;
const FREE: f32 = 26.0;

/// The width of a number of the held letter, in the wider of its two faces.
fn wide(ui: &Ui, text: &str) -> f32 {
    lay(ui.painter(), text, bold(size::ON_PAPER), Look::of(ui).ink).size().x
}

/// The numbers of the held letter under its sides and its width over it, each one a field once it is pressed. Where the
/// letter itself reaches into their room they stand outside of the line. Under them: the sign at a side that no longer
/// follows, and the rooms at the line that measures.
pub(super) fn numbers(tool: &mut Space, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    let Some(one) = held(canvas) else { return };
    if !one.stands || one.missing {
        return;
    }
    let Some((line, letter)) = canvas.held() else { return };
    let stage = canvas.eye.stage(line, 0.0);
    let y = |y: f64| canvas.eye.to_screen(Point::new(line.left, y)).y;
    let (top, bottom) = (y(line.top), y(line.bottom));
    let (left, right) = (stage.x(letter.x), stage.x(letter.x + letter.drawn.width));
    let ink = |y: f64| stage.point(0.0, y + letter.y).y;
    let (ink_top, ink_foot) = letter.drawn.bounds.map_or((bottom, top), |b| (ink(b.y1), ink(b.y0)));
    let look = Look::of(ui);
    let words = Env::of(ui).words::<SpaceToolWords>();
    let links = tool.links(cx);
    let kind = tool.kind(&one, cx);
    let shown = cx.view.doc.show(&one.name);
    let middle = (left + right) / 2.0;
    // Narrow letters have no room for both numbers inside.
    let need = |side: Side| {
        let joined = Space::joined(&one, cx, side);
        let text = if joined { words.joined.as_str().to_string() } else { Space::reads(cx, &links, &one, side) };
        let has = Space::has(&links, &one, side).filter(|_| !joined).map_or(0.0, |has| gap::S + wide(ui, &has));
        wide(ui, &text) + has + 14.0
    };
    let both = (need(Side::Left) + need(Side::Right) + gap::S).max(90.0);
    let (at_left, at_right) = if right - left > both { (left, right) } else { (middle - both / 2.0, middle + both / 2.0) };
    let sides_at = if ink_foot > bottom - FREE { bottom + 2.0 } else { bottom - FREE };
    let width_at = if ink_top < top + FREE { top - FREE } else { top + 2.0 };
    let mut foot = bottom.max(sides_at + HIGH) + 2.0;
    let (mut agreed, mut tabbed) = (None, None);
    let off = [Side::Left, Side::Right].map(|side| (side, tool.off(&one.name, &one.view, side)));
    for (side, to) in off.into_iter().filter_map(|(side, to)| Some((side, to?))) {
        let room = pane::set_to_size(ui, to);
        let x = if side == Side::Left { at_left } else { at_right - room.x };
        let id = cx.slot.with(("edit space set to", side == Side::Left));
        let rect = Rect::from_min_size(pos2(x, foot), room);
        tool.taken.push(rect);
        if pane::set_to(ui, rect, id, to, &words) {
            agreed = Some(side);
        }
    }
    if off.iter().any(|(_, to)| to.is_some()) {
        foot += HIGH;
    }
    let rooms = canvas.height.on.then(|| tool.level.rooms(&canvas.height, &one.view, letter)).flatten();
    let height = number(canvas.height.of(&one.view));
    let mut whats = vec![Typing::Side(Side::Left), Typing::Side(Side::Right), Typing::Width];
    if rooms.is_some() {
        whats.extend([Typing::Level(Side::Left), Typing::Level(Side::Right)]);
    }
    for what in whats {
        let (text, name) = match what {
            Typing::Side(side) if Space::joined(&one, cx, side) => {
                let of = if side == Side::Left { words.left_of.as_str() } else { words.right_of.as_str() };
                (words.joined.as_str().to_string(), fill(of, "letter", &shown))
            }
            Typing::Side(side) => {
                let of = if side == Side::Left { words.left_of.as_str() } else { words.right_of.as_str() };
                (Space::reads(cx, &links, &one, side), fill(of, "letter", &shown))
            }
            Typing::Width => (Space::reads_width(cx, &links, &one), fill(words.width_of.as_str(), "letter", &shown)),
            Typing::Level(side) => {
                let of = if side == Side::Left { words.left_at.as_str() } else { words.right_at.as_str() };
                let room = rooms.map_or(0.0, |rooms| rooms.at(side));
                (number(room.round()), fill(&fill(of, "height", &height), "letter", &shown))
            }
        };
        let on = what == Typing::Side(tool.side);
        let face = if on { bold(size::ON_PAPER) } else { font(size::ON_PAPER) };
        let colour = match what {
            _ if on => look.on_hold,
            Typing::Level(_) => look.good,
            _ => look.ink,
        };
        let galley = lay(ui.painter(), &text, face, colour);
        // Beside the letter it follows stands the room it has.
        let has = match what {
            Typing::Side(side) if !Space::joined(&one, cx, side) => Space::has(&links, &one, side),
            Typing::Width => Space::has_wide(&links, &one),
            _ => None,
        };
        let has = has.map(|has| lay(ui.painter(), &has, font(size::ON_PAPER), if on { look.on_hold } else { look.quiet }));
        let more = has.as_ref().map_or(0.0, |has| gap::S + has.size().x);
        let wide = galley.size().x + more + 14.0;
        let at = match what {
            Typing::Side(Side::Left) => pos2(at_left, sides_at),
            Typing::Side(Side::Right) => pos2(at_right - wide, sides_at),
            Typing::Width => pos2(middle - wide / 2.0, width_at),
            Typing::Level(Side::Left) => pos2(at_left, foot),
            Typing::Level(Side::Right) => pos2(at_right - wide, foot),
        };
        let rect = Rect::from_min_size(at, vec2(wide, HIGH));
        kit::text::take_room(ui.ctx(), cx.slot, rect);
        tool.taken.push(rect);
        if let Some((typing, fresh)) = tool.typing
            && typing == what
        {
            let field = Rect::from_min_size(rect.min, vec2(rect.width().max(84.0), 26.0));
            let typed = kit::typed_number(ui, field, cx.slot.with(("edit space typing", &name)), &name, &text, "", fresh);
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
        let can = match what {
            Typing::Side(side) | Typing::Level(side) => kind.takes(side),
            Typing::Width => kind.has_width(),
        };
        let response = press(ui, rect, cx.slot.with(("edit space number", &name)), &format!("{name} {text}"), can).on_hover_cursor(CursorIcon::Text);
        if on {
            ui.painter().rect_filled(rect, look.radius_chip, look.hold);
        } else if response.hovered() {
            ui.painter().rect_stroke(rect, look.radius_chip, look.control_edge(true), egui::StrokeKind::Inside);
        }
        let start = |high: f32, along: f32| pos2(rect.left() + 7.0 + along, rect.center().y - high / 2.0);
        if let Some(has) = has {
            ui.painter().galley(start(has.size().y, galley.size().x + gap::S), has, look.quiet);
        }
        ui.painter().galley(start(galley.size().y, 0.0), galley, look.ink);
        if what == Typing::Width && tool.drag.is_some_and(|drag| drag.every) {
            kit::mark(ui, pos2(rect.right() + gap::XS, rect.center().y), Icon::Weights, words.every_weight.as_str(), look.hold);
        }
        // The name of a number that cannot change stands there all the same.
        if response.clicked() && can {
            tool.finish(cx);
            if let Typing::Side(side) | Typing::Level(side) = what {
                tool.side = side;
            }
            tool.typing = Some((what, true));
        }
    }
    if let Some(side) = agreed {
        tool.agree(side, canvas, cx, &words);
    }
    if let Some((from, forward)) = tabbed {
        tool.next_number(from, forward, canvas, cx);
        if tool.typing.is_none() {
            // After the last number the keys are the canvas's again.
            kit::end_typing(ui.ctx());
        }
    }
}
