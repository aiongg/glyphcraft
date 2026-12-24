//! What Kern paints: a band for every kerned gap, the held gap with its value, the gap a press would take, the other places of its pair, and where a
//! letter kerns without its group.

use craft::ui::runtime::env::Env;
use egui::{Align2, CursorIcon, Painter, Rect, Stroke, Ui, pos2, vec2};

use super::super::Canvas;
use super::super::lay::{Gap, Line};
use super::reading::{joined, reads, to_left};
use super::values::{alone, letter};
use super::{BY_CODE, Kern, KernToolWords, call, drawings_beside, fill, locked, pair_of, signed, value};
use crate::places::PlaceCx;
use crate::places::kit::text::say_on;
use crate::places::kit::{self, Icon, lay, press, say};
use crate::places::shared::ink::Ink;
use crate::places::shared::line::{Side, Stage};
use crate::places::tokens::{Look, bold, font, gap, size};

/// Half the least width of the band that shows which gap a press would take, in points.
const GHOST: f32 = 3.0;

/// How far under the foot of the letters the values stand, the room the field of the held one takes to each side, and the
/// least room between two values.
const UNDER: f32 = 16.0;
const FIELD: f32 = 34.0;
const APART: f32 = 4.0;

/// Most letters painted behind each letter of the pair, and how much of their color shows: where letters of both groups
/// lie over each other it is darker.
const BEHIND: usize = 80;
const FAINT: f32 = 0.45;

/// The top and the foot of the letters of a line, in units.
fn levels(line: &Line) -> (f64, f64) {
    let em = line.view.em();
    let top = line.heights.iter().map(|h| h.y).reduce(f64::max).unwrap_or(em * 0.74);
    let foot = line.heights.iter().map(|h| h.y).reduce(f64::min).unwrap_or(em * -0.26);
    (top, foot)
}

impl Canvas {
    /// Whether the text of a line has its kerning turned off.
    pub(super) fn unkerned(&self, line: &Line) -> bool {
        let text = self.stack.get(line.text);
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
        for (l, line) in canvas.laid.lines.iter().enumerate().skip(canvas.laid.seen(&canvas.eye).start).take(canvas.laid.seen(&canvas.eye).len()) {
            let stage = canvas.eye.stage(line, 0.0);
            let (top, foot) = levels(line);
            let (top, foot) = (stage.point(0.0, top).y, stage.point(0.0, foot).y);
            self.values(painter, look, canvas, l, foot);
            for (i, beside) in line.gaps.iter().enumerate() {
                let Some(pair) = pair_of(line, i) else { continue };
                let (from, to) = (stage.x(beside.from), stage.x(beside.to));
                let (low, high) = (from.min(to), from.max(to));
                if beside.kern != 0.0 {
                    let band = Rect::from_x_y_ranges(low..=high.max(low + 1.5), top..=foot);
                    painter.rect_filled(band, 0.0, if beside.kern < 0.0 { look.side } else { look.wider });
                }
                let on = held.as_ref().is_some_and(|t| (t.line, t.gap) == (l, i));
                if !on && self.ghost == Some((l, i)) {
                    let middle = (from + to) / 2.0;
                    if beside.kern == 0.0 {
                        let band = Rect::from_x_y_ranges(low.min(middle - GHOST)..=high.max(middle + GHOST), top..=foot);
                        painter.rect_filled(band, 0.0, look.side_rest);
                    }
                    painter.vline(middle, top..=foot + 4.0, Stroke::new(1.0, look.quiet));
                    let text = signed(value(&line.view, &pair));
                    say_on(painter, pos2(middle, foot + 16.0), Align2::CENTER_CENTER, &text, font(size::SMALL), look.quiet);
                }
                if on {
                    painter.vline((from + to) / 2.0, top..=foot + 4.0, Stroke::new(1.5, look.hold));
                } else if held.as_ref().is_some_and(|t| t.pair == pair) {
                    painter.hline(low - 3.0..=high + 3.0, foot + 2.0, Stroke::new(2.0, look.pale));
                }
                let own = alone(&line.view, &pair);
                if own.left || own.right {
                    painter.circle_filled(pos2((from + to) / 2.0, top - 4.0), 2.5, look.warn);
                }
                if canvas.by_code(line, beside).is_some() {
                    painter.circle_stroke(pos2((from + to) / 2.0, top - 4.0), 3.5, Stroke::new(1.0, look.quiet));
                }
            }
        }
    }

    /// The values under the kerned gaps of the line in use. The held gap has its field there, and the one under the pointer
    /// its own number; a value without room beside the one before it is left out.
    fn values(&self, painter: &Painter, look: &Look, canvas: &Canvas, l: usize, foot: f32) {
        let Some(line) = canvas.laid.lines.get(l).filter(|line| self.numbers && canvas.in_use() == Some(line.text)) else { return };
        let stage = canvas.eye.stage(line, 0.0);
        let middle = |gap: &Gap| (stage.x(gap.from) + stage.x(gap.to)) / 2.0;
        let held = self.target(canvas).filter(|t| t.line == l).map(|t| t.gap);
        let field = held.and_then(|gap| line.gaps.get(gap)).map(&middle);
        let mut end = f32::NEG_INFINITY;
        for (i, gap) in line.gaps.iter().enumerate() {
            let x = middle(gap);
            if gap.kern == 0.0 || held == Some(i) || self.ghost == Some((l, i)) || !painter.clip_rect().x_range().contains(x) {
                continue;
            }
            let color = if gap.kern < 0.0 { look.hold } else { look.marks[2] };
            let galley = lay(painter, &signed(gap.kern), font(size::SMALL), color);
            let half = galley.size().x / 2.0;
            if x - half < end + APART || field.is_some_and(|at| (at - x).abs() < FIELD + half) {
                continue;
            }
            end = x + half;
            painter.galley(pos2(x - half, foot + UNDER - galley.size().y / 2.0), galley, color);
        }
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
        let stage: Stage = canvas.eye.stage(line, 0.0);
        let at = pos2((stage.x(beside.from) + stage.x(beside.to)) / 2.0, stage.point(0.0, levels(line).1).y + 16.0);
        if !canvas.eye.paper.contains(at) {
            return;
        }
        if reads(&t.view, &t.pair).is_none() {
            self.typing = None;
            say(ui, at, Align2::CENTER_CENTER, "–", font(size::TEXT), look.quiet);
            return;
        }
        let shown = value(&t.view, &t.pair);
        let text = signed(shown);
        let colour = if shown < 0.0 {
            look.hold
        } else if shown > 0.0 {
            look.warn
        } else {
            look.quiet
        };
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
        let galley = lay(ui.painter(), &text, bold(size::TITLE), colour);
        let rect = Rect::from_center_size(at, vec2(galley.size().x + 14.0, 24.0));
        let name = format!("{text} at the gap");
        let from = locked(&t.view);
        let response = press(ui, rect, cx.slot.with("kern number"), &name, from.is_none());
        let response = match &from {
            Some(from) => response.on_hover_text(fill(words.locked.as_str(), "weight", from)),
            None => response.on_hover_cursor(CursorIcon::Text),
        };
        let edge = if from.is_none() && response.hovered() { look.control_edge(true) } else { look.control_edge(false) };
        ui.painter().rect(rect, look.radius_chip, look.paper, edge, egui::StrokeKind::Inside);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, colour);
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
        let mut x = rect.right() + gap::S;
        for (icon, note, colour) in notes {
            let at = pos2(x, at.y);
            let stands = match icon {
                Some(icon) => kit::mark(ui, at, icon, &note, colour),
                None => say(ui, at, Align2::LEFT_CENTER, &note, font(size::SMALL), colour),
            };
            x = stands.right() + gap::S;
        }
    }
}
