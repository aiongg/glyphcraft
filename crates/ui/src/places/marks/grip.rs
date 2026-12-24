//! The hand on a mark: taking it with the pointer, and the two numbers beside it. Both are given a [`Stage`] and boxes in
//! font units and say what the person did; what that changes is for whoever shows them.

use craft::behavior::kurbo::Rect as Area;
use egui::{Align2, CursorIcon, Id, Pos2, Rect, Response, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::places::kit::{self, lay, number, press, say};
use crate::places::shared::line::Stage;
use crate::places::tokens::{Look, bold, font, gap, size};

/// How far beside a mark the pointer still takes it, in points.
const REACH: f32 = 7.0;
/// The room of the numbers, and the height of one.
const NUMBERS: f32 = 190.0;
pub const LINE: f32 = 26.0;
const FIELD: f32 = 84.0;

/// What the person did with the pointer in this pass.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Did {
    /// Took this mark, by a click or the start of a drag.
    pub took: Option<usize>,
    /// How far the drag is from where it began, in font units.
    pub by: Option<(f64, f64)>,
    pub ended: bool,
    /// Pressed it twice.
    pub twice: Option<usize>,
}

/// The pointer on the marks.
#[derive(Default)]
pub struct Hand {
    /// Where a drag began, at how many points per unit.
    from: Option<(Pos2, f32)>,
}

impl Hand {
    pub fn is_on(&self) -> bool {
        self.from.is_some()
    }

    /// Lets go: a drag under way moves nothing more.
    pub fn drop_it(&mut self) {
        self.from = None;
    }

    /// Reads the pointer over `marks`, each with a number to know it by and its box.
    pub fn read(&mut self, ui: &Ui, canvas: &Response, stage: &Stage, marks: &[(usize, Area)]) -> Did {
        let on = |p: Pos2| {
            let rect = |b: &Area| Rect::from_two_pos(stage.point(b.x0, b.y0), stage.point(b.x1, b.y1));
            let near = marks.iter().filter(|(_, b)| rect(b).expand(REACH).contains(p));
            near.min_by(|a, b| rect(&a.1).distance_to_pos(p).total_cmp(&rect(&b.1).distance_to_pos(p)).then(a.1.area().total_cmp(&b.1.area())))
                .map(|(i, _)| *i)
        };
        let mut did = Did::default();
        if self.is_on() || canvas.hover_pos().is_some_and(|p| on(p).is_some()) {
            ui.ctx().set_cursor_icon(CursorIcon::Move);
        }
        if canvas.drag_started()
            && let Some(p) = ui.input(|i| i.pointer.press_origin())
            && let Some(mark) = on(p)
            && stage.scale > 0.0
        {
            self.from = Some((p, stage.scale));
            did.took = Some(mark);
        }
        if let Some((from, scale)) = self.from {
            if let Some(p) = canvas.interact_pointer_pos()
                && canvas.dragged()
            {
                let (mut dx, mut dy) = (f64::from((p.x - from.x) / scale).round(), f64::from((from.y - p.y) / scale).round());
                if ui.input(|i| i.modifiers.shift) {
                    if dx.abs() > dy.abs() { dy = 0.0 } else { dx = 0.0 }
                }
                did.by = Some((dx, dy));
            }
            if canvas.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
                self.from = None;
                did.ended = true;
            }
            return did;
        }
        if let Some(mark) = canvas.interact_pointer_pos().and_then(on) {
            if canvas.double_clicked() {
                did.twice = Some(mark);
            } else if canvas.clicked() {
                did.took = Some(mark);
            }
        }
        did
    }
}

/// A coordinate one types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    Height,
    Across,
}

/// The numbers beside a mark. A press on one opens a field; Tab enters what was typed and goes on to the other.
#[derive(Default)]
pub struct Numbers {
    /// The one that is typed; `true` until its field has the keyboard.
    typing: Option<(Axis, bool)>,
}

impl Numbers {
    pub fn is_typed(&self) -> bool {
        self.typing.is_some()
    }

    pub fn close(&mut self) {
        self.typing = None;
    }

    /// Where they begin, for a letter that ends at `right`.
    pub fn left(room: Rect, right: f32) -> f32 {
        (right + gap::L).min(room.right() - NUMBERS)
    }

    /// Shows `values`, each with its words, inside `room` from `right` on, the first at the height of `at`, a point of
    /// the mark. Returns what was entered.
    pub fn show(&mut self, ui: &mut Ui, room: Rect, id: Id, at: Pos2, right: f32, values: &[(Axis, &str, f64)]) -> Option<(Axis, String)> {
        let look = Look::of(ui);
        let from = Self::left(room, right);
        if from > at.x {
            ui.painter().line_segment([at, pos2(from, at.y)], Stroke::new(1.0, look.pale));
        }
        let (mut entered, mut next) = (None, None);
        for (i, (axis, words, value)) in values.iter().enumerate() {
            let middle = at.y + i as f32 * LINE;
            let name = say(ui, pos2(from + 6.0, middle), Align2::LEFT_CENTER, words, font(size::TEXT), look.quiet);
            let text = number(value.round());
            let galley = lay(ui.painter(), &text, bold(size::ON_PAPER), look.ink);
            let rect = Rect::from_min_size(pos2(name.right() + 6.0, middle - 12.5), vec2(galley.size().x + 14.0, 25.0));
            let id = id.with(axis);
            if let Some((_, fresh)) = self.typing.filter(|(typed, _)| typed == axis) {
                let field = Rect::from_min_size(rect.min, vec2(rect.width().max(FIELD), LINE));
                let typed = kit::typed(ui, field, id.with("field"), words, &text, "", fresh);
                if fresh {
                    self.typing = Some((*axis, !typed.has_focus));
                } else if !typed.has_focus {
                    self.typing = None;
                }
                if let Some(text) = typed.entered {
                    self.typing = None;
                    entered = Some((*axis, text));
                }
                if let Some(forward) = typed.left_by_tab {
                    let on = if forward { 1 } else { values.len().saturating_sub(1) };
                    next = values.iter().cycle().nth(i + on).map(|(axis, ..)| *axis);
                }
                continue;
            }
            let response = press(ui, rect, id, &format!("{words} {text}"), true).on_hover_cursor(CursorIcon::Text);
            if response.hovered() {
                ui.painter().rect_stroke(rect, look.radius_chip, look.control_edge(true), StrokeKind::Inside);
            }
            ui.painter().galley(rect.center() - galley.size() / 2.0, galley, look.ink);
            if response.clicked() {
                self.typing = Some((*axis, true));
            }
        }
        if let Some(axis) = next {
            self.typing = Some((axis, true));
            ui.ctx().request_repaint();
        }
        entered
    }
}
