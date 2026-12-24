//! The sides on the canvas: every letter shows both, the held one its room and numbers at all its places.

use craft::behavior::kurbo::Point;
use craft::ui::runtime::env::Env;
use egui::{Align2, CursorIcon, Painter, Rangef, Rect, Stroke, Ui, pos2, vec2};

use super::super::Canvas;
use super::sides::{self, Kind};
use super::{Space, SpaceToolWords, Typing, fill, held, side_of};
use crate::places::PlaceCx;
use crate::places::kit::text::say_on;
use crate::places::kit::{self, Icon, lay, number, press};
use crate::places::shared::line::Side;
use crate::places::shared::store::Drawn;
use crate::places::tokens::{Look, bold, font, gap, size};

/// The dashes of a joined side, and the space between them, in points.
const DASH: (f32, f32) = (4.0, 3.0);

/// The small numbers under a letter: over the end of its sides, and how far apart when they have to stand in two rows.
const LOW: f32 = 8.0;
const ROW: f32 = 11.0;
/// The least room between two numbers beside each other, and the narrowest letter that has any.
const APART: f32 = 5.0;
const LEAST: f32 = 14.0;

/// Half the least width of the band that shows which side a press would take, in points.
const GHOST: f32 = 3.0;

/// The room at both sides of a letter in small numbers at the foot of `across`; where they don't fit beside each other the
/// right one stands under the left one.
fn small(painter: &Painter, look: &Look, across: Rangef, bottom: f32, drawn: &Drawn) {
    if across.span() < LEAST {
        return;
    }
    let texts = [drawn.left(), drawn.right()].map(|room| number(room.round()));
    let [left, right] = texts.map(|text| lay(painter, &text, font(size::CAPTION), look.quiet));
    let foot = bottom - LOW;
    let beside = left.size().x + right.size().x + APART + 4.0 <= across.span();
    let places = if beside {
        [(across.min + 2.0, foot), (across.max - 2.0 - right.size().x, foot)]
    } else {
        [(across.center() - left.size().x / 2.0, foot - ROW), (across.center() - right.size().x / 2.0, foot)]
    };
    for (galley, (x, y)) in [left, right].into_iter().zip(places) {
        painter.galley(pos2(x, y - galley.size().y / 2.0), galley, look.quiet);
    }
}

pub(super) fn edges(tool: &Space, painter: &Painter, look: &Look, canvas: &Canvas) {
    let held = canvas.held().map(|(_, letter)| letter.name.clone()).filter(|name| !name.is_empty());
    let spot = canvas.held_spot().and_then(|spot| canvas.laid.find(spot));
    let across = canvas.eye.paper.x_range();
    let seen = canvas.laid.seen(&canvas.eye);
    for (l, line) in canvas.laid.lines.iter().enumerate().skip(seen.start).take(seen.len()) {
        let stage = canvas.eye.stage(line, 0.0);
        let y = |y: f64| canvas.eye.to_screen(Point::new(line.left, y)).y;
        let (top, bottom) = (y(line.top) + 2.0, y(line.bottom) - 2.0);
        let weight = line.view.weight();
        for (i, letter) in line.letters.iter().enumerate().filter(|(_, l)| l.stands() && l.missing.is_none()) {
            let (from, to) = (stage.x(letter.x), stage.x(letter.x + letter.drawn.width));
            if to < across.min || from > across.max {
                continue;
            }
            let ours = held.as_ref() == Some(&letter.name);
            // The held letter has large ones, which one can type into.
            if tool.numbers && spot != Some((l, i)) {
                small(painter, look, Rangef::new(from, to), bottom, &letter.drawn);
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
}

/// The numbers of the held letter under its sides and its width over it, each one a field once it is pressed.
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
    let look = Look::of(ui);
    let words = Env::of(ui).words::<SpaceToolWords>();
    let links = tool.links(cx);
    let kind = tool.kind(&one, cx);
    let shown = cx.view.doc.show(&one.name);
    let middle = (left + right) / 2.0;
    // Narrow letters have no room for both numbers inside.
    let (at_left, at_right) = if right - left > 90.0 { (left, right) } else { (middle - 45.0, middle + 45.0) };
    for what in [Typing::Side(Side::Left), Typing::Side(Side::Right), Typing::Width] {
        let (text, name) = match what {
            Typing::Side(side) if Space::joined(&one, cx, side) => {
                let of = if side == Side::Left { words.left_of.as_str() } else { words.right_of.as_str() };
                (words.joined.as_str().to_string(), fill(of, "letter", &shown))
            }
            Typing::Side(side) => {
                let of = if side == Side::Left { words.left_of.as_str() } else { words.right_of.as_str() };
                (Space::reads(cx, &links, &one, side), fill(of, "letter", &shown))
            }
            Typing::Width => (number(one.drawn.width.round()), fill(words.width_of.as_str(), "letter", &shown)),
        };
        let on = what == Typing::Side(tool.side);
        let face = if on { bold(size::ON_PAPER) } else { font(size::ON_PAPER) };
        let galley = lay(ui.painter(), &text, face, if on { look.on_hold } else { look.ink });
        let wide = galley.size().x + 14.0;
        let at = match what {
            Typing::Side(Side::Left) => pos2(at_left, bottom - 26.0),
            Typing::Side(Side::Right) => pos2(at_right - wide, bottom - 26.0),
            Typing::Width => pos2(middle - wide / 2.0, top + 2.0),
        };
        let rect = Rect::from_min_size(at, vec2(wide, 24.0));
        if let Some((typing, fresh)) = tool.typing
            && typing == what
        {
            let field = Rect::from_min_size(rect.min, vec2(rect.width().max(84.0), 26.0));
            let typed = kit::typed(ui, field, cx.slot.with("edit space typing"), &name, &text, "", fresh);
            if fresh {
                tool.typing = Some((what, !typed.has_focus));
            } else if !typed.has_focus {
                tool.typing = None;
            }
            if let Some(text) = typed.entered {
                tool.typing = None;
                match what {
                    Typing::Side(side) => tool.enter(side, &text, canvas, cx, &words),
                    Typing::Width => tool.enter_width(&text, canvas, cx, &words),
                }
            }
            continue;
        }
        let can = match what {
            Typing::Side(side) => kind.moves(side),
            Typing::Width => matches!(kind, Kind::Free | Kind::Empty),
        };
        let response = press(ui, rect, cx.slot.with(("edit space number", &name)), &format!("{name} {text}"), can).on_hover_cursor(CursorIcon::Text);
        if on {
            ui.painter().rect_filled(rect, look.radius_chip, look.hold);
        } else if response.hovered() {
            ui.painter().rect_stroke(rect, look.radius_chip, look.control_edge(true), egui::StrokeKind::Inside);
        }
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, look.ink);
        if what == Typing::Width && tool.drag.is_some_and(|drag| drag.every) {
            kit::mark(ui, pos2(rect.right() + gap::XS, rect.center().y), Icon::Weights, words.every_weight.as_str(), look.hold);
        }
        // The name of a number that cannot change stands there all the same.
        if response.clicked() && can {
            tool.finish(cx);
            if let Typing::Side(side) = what {
                tool.side = side;
            }
            tool.typing = Some((what, true));
        }
    }
}
