//! What Kern paints in the line in use: a field in every kerned gap with its value under it, the held gap in more color with
//! what there is to say about it, the gap a press would take, and where a letter kerns without its group.

use craft::behavior::kurbo::Point;
use craft::ui::runtime::env::Env;
use egui::{Align2, CursorIcon, Painter, Pos2, Rangef, Rect, Stroke, Ui, Vec2, pos2, vec2};

use super::super::Canvas;
use super::super::lay::{Gap, Line};
use super::reading::{joined, reads, to_left};
use super::values::{alone, letter};
use super::{BY_CODE, Kern, KernToolWords, call, drawings_beside, fill, locked, pair_of, signed, value};
use crate::places::PlaceCx;
use crate::places::kit::{self, Icon, lay, press, say};
use crate::places::shared::ink::Ink;
use crate::places::shared::line::Side;
use crate::places::tokens::{Look, bold, font, gap, size};

/// How much of its color the field of a kerned gap has, and that of the held one.
const FIELD: f32 = 0.14;
const CHOSEN: f32 = 0.35;
/// The least width of such a field, and that of an empty gap which a press would take, in points.
const THIN: f32 = 1.5;
const GHOST: f32 = 6.0;

/// How far under a line the values stand, and under them what is said about the held one, in points.
const LOW: f32 = 10.0;
const ROW: f32 = 16.0;
/// From the middle of a value to the end of what is written under it.
const UNDER: f32 = ROW + 8.0;
/// The least room between two values, and what a press takes around one.
const APART: f32 = 3.0;
const AROUND: Vec2 = vec2(4.0, 2.0);

/// Most letters painted behind each letter of the pair, and how much of their color shows: where letters of both groups
/// lie over each other it is darker.
const BEHIND: usize = 80;
const FAINT: f32 = 0.45;

/// The top and the foot of a line on the screen.
fn high(canvas: &Canvas, line: &Line) -> Rangef {
    let y = |y: f64| canvas.eye.to_screen(Point::new(line.left, y)).y;
    Rangef::new(y(line.top), y(line.bottom))
}

/// The middle of the value of a gap on the screen.
pub(super) fn value_at(canvas: &Canvas, line: &Line, gap: &Gap) -> Pos2 {
    let stage = canvas.eye.stage(line, 0.0);
    pos2((stage.x(gap.from) + stage.x(gap.to)) / 2.0, canvas.uncovered(high(canvas, line).max + LOW, UNDER))
}

impl Canvas {
    /// Whether the text of a line has its kerning turned off.
    pub(super) fn unkerned(&self, line: &Line) -> bool {
        let text = self.texts().get(line.text);
        text.is_some_and(|t| t.features_of(line.row).iter().any(|f| f == "-kern" || f == "kern=0"))
    }

    /// What feature code adds to a gap beside its kerning.
    pub(super) fn by_code(&self, line: &Line, gap: &Gap) -> Option<f64> {
        let more = gap.to - gap.from - gap.kern;
        (!self.unkerned(line) && more.abs() > BY_CODE).then(|| more.round())
    }
}

impl Kern {
    pub(super) fn bands(&self, painter: &Painter, look: &Look, canvas: &Canvas) {
        let held = self.target(canvas);
        let across = canvas.eye.paper.x_range();
        let (seen, used) = (canvas.laid.seen(&canvas.eye), canvas.in_use());
        let mut low = Vec::new();
        let lines = canvas.laid.lines.iter().enumerate().skip(seen.start).take(seen.len());
        for (l, line) in lines.filter(|(_, line)| Some(line.text) == used) {
            let (stage, high) = (canvas.eye.stage(line, 0.0), high(canvas, line));
            let chosen = held.as_ref().filter(|t| t.line == l);
            // The value of the held gap is written over the letters ([`Kern::at_gap`]). The others give way to it.
            let first = chosen.and_then(|t| line.gaps.get(t.gap).map(|gap| (t, gap))).map(|(t, gap)| {
                let galley = lay(painter, &signed(value(&t.view, &t.pair)), bold(size::CAPTION), look.hold);
                Rect::from_center_size(value_at(canvas, line, gap), galley.size())
            });
            let mut last: Option<Rect> = None;
            for (i, beside) in line.gaps.iter().enumerate() {
                let (from, to) = (stage.x(beside.from), stage.x(beside.to));
                if from.max(to) < across.min || from.min(to) > across.max {
                    continue;
                }
                let Some(pair) = pair_of(line, i) else { continue };
                let middle = (from + to) / 2.0;
                let (on, kerned) = (chosen.is_some_and(|t| t.gap == i), beside.kern != 0.0);
                let ghost = !on && self.ghost == Some((l, i));
                if on || kerned || ghost {
                    let wide = (to - from).abs().max(if ghost && !kerned { GHOST } else { THIN });
                    let field = Rect::from_x_y_ranges(middle - wide / 2.0..=middle + wide / 2.0, high);
                    let [.., wider] = look.marks;
                    let colour = if beside.kern > 0.0 { wider } else { look.hold };
                    painter.rect_filled(field, 0.0, colour.gamma_multiply(if on { CHOSEN } else { FIELD }));
                }
                if ghost || (kerned && !on && !self.bare) {
                    let galley = lay(painter, &signed(value(&line.view, &pair)), font(size::CAPTION), look.quiet);
                    let rect = Rect::from_center_size(value_at(canvas, line, beside), galley.size());
                    let near = rect.expand2(vec2(APART, 0.0));
                    if ![first, last].into_iter().flatten().any(|other| other.intersects(near)) {
                        painter.galley(rect.min, galley, look.quiet);
                        low.push(((l, i), rect.expand2(AROUND)));
                        last = Some(rect);
                    }
                }
                let own = alone(&line.view, &pair);
                let dot = pos2(middle, high.min + 5.0);
                if own.left || own.right {
                    painter.circle_filled(dot, 2.5, look.warn);
                }
                if canvas.by_code(line, beside).is_some() {
                    painter.circle_stroke(dot, 3.5, Stroke::new(1.0, look.quiet));
                }
            }
        }
        self.low.replace(low);
    }

    /// The letters that move with the held pair, behind it: those of the left letter end where it ends, those of the right
    /// one begin where it begins.
    pub(super) fn along(&self, painter: &Painter, look: &Look, ink: &Ink, canvas: &Canvas) {
        let Some(t) = self.target(canvas).filter(|_| self.behind) else { return };
        let Some(reach) = self.reach.as_ref().filter(|reach| reach.is_of(&t)) else { return };
        let Some(line) = canvas.laid.lines.get(t.line) else { return };
        let Some(beside) = line.gaps.get(t.gap) else { return };
        let stage = canvas.eye.stage(line, 0.0);
        for side in [Side::Left, Side::Right] {
            for name in reach.along(side).take(BEHIND) {
                let drawn = t.view.get(name);
                let x = if side == Side::Left { beside.from - drawn.width } else { beside.to };
                ink.letter(painter, &drawn, stage.point(x, 0.0), stage.scale, look.pale.gamma_multiply(FAINT));
            }
        }
    }

    /// The value under the held gap: a press on it lets one type.
    pub(super) fn at_gap(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let Some(t) = self.target(canvas) else { return };
        let laid = std::rc::Rc::clone(&canvas.laid);
        let Some(line) = laid.lines.get(t.line) else { return };
        let Some(beside) = line.gaps.get(t.gap) else { return };
        let words = Env::of(ui).words::<KernToolWords>();
        let look = Look::of(ui);
        let at = value_at(canvas, line, beside);
        if !canvas.eye.paper.contains(at) {
            return;
        }
        if reads(&t.view, &t.pair).is_none() {
            self.typing = None;
            say(ui, at, Align2::CENTER_CENTER, "–", font(size::CAPTION), look.quiet);
            return;
        }
        let text = signed(value(&t.view, &t.pair));
        if let Some(fresh) = self.typing {
            let field = Rect::from_center_size(at, vec2(84.0, 28.0));
            let id = cx.slot.with(("kern value at gap", t.line, t.gap));
            let typed = kit::typed_number(ui, field, id, words.value.as_str(), &text, "", fresh);
            if fresh {
                self.typing = Some(!typed.has_focus);
            } else if !typed.has_focus {
                self.typing = None;
            }
            if typed.entered.is_some() && !typed.stepped {
                self.typing = None;
            }
            self.typed_value(&typed, canvas, cx, &words);
            if let Some(forward) = typed.left_by_tab {
                // On to the value of the next gap, or the one before; at the end the keys are the canvas's again.
                self.next(if forward { 1 } else { -1 }, canvas, cx);
                let there = self.target(canvas).filter(|now| (now.line, now.gap) != (t.line, t.gap));
                self.typing = there.filter(|now| locked(&now.view).is_none()).map(|_| true);
                if self.typing.is_none() {
                    kit::end_typing(ui.ctx());
                }
                ui.ctx().request_repaint();
            }
            return;
        }
        let galley = lay(ui.painter(), &text, bold(size::CAPTION), look.hold);
        let rect = Rect::from_center_size(at, galley.size() + 2.0 * AROUND);
        let name = words.at_gap.fill(&[("value", &text)]);
        let from = locked(&t.view);
        let response = press(ui, rect, cx.slot.with("kern number"), &name, from.is_none());
        let response = match &from {
            Some(from) => response.on_hover_text(fill(words.locked.as_str(), "weight", from)),
            None => response.on_hover_cursor(CursorIcon::Text),
        };
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, look.hold);
        if response.clicked() {
            self.finish(cx);
            self.typing = Some(true);
        }
        let mut notes: Vec<(Option<Icon>, String, egui::Color32)> = Vec::new();
        if from.is_some() {
            notes.push((Some(Icon::Lock), String::new(), look.quiet));
        }
        if let Some((text, _)) = drawings_beside(&t.view, &words).filter(|_| from.is_none()) {
            notes.push((Some(Icon::Bolder), text, look.quiet));
        }
        let own = alone(&t.view, &t.pair);
        for side in [Side::Left, Side::Right] {
            if own.has(side) {
                notes.push((Some(Icon::Unchain), call(&t.view, letter(&t.pair, side)), look.warn));
            }
        }
        if let Some(more) = canvas.by_code(line, beside) {
            notes.push((None, format!("{{ }} {}", signed(more)), look.quiet));
        }
        if let (Some(a), Some(b)) = (line.letters.get(beside.left), line.letters.get(beside.right)) {
            let turned = to_left(&t.view, &t.pair);
            let near = self.near.gap(&a.drawn, &b.drawn, beside.kern, t.view.em(), turned);
            if near.is_some_and(|g| g <= 0.0) && !joined(&t.view.doc, &t.pair) && !turned {
                notes.push((None, words.touch.as_str().to_string(), look.bad));
            }
        }
        // Under the values of the gaps beside it.
        let mut x = rect.left();
        for (icon, note, colour) in notes {
            let at = pos2(x, at.y + ROW);
            let stands = match icon {
                Some(icon) => kit::way::as_it_is(|| kit::mark(ui, at, icon, &note, colour)),
                None => say(ui, at, Align2::LEFT_CENTER, &note, font(size::SMALL), colour),
            };
            x = stands.right() + gap::S;
        }
    }
}
