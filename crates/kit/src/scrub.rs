//! A drag on the icon or the sign of a number field changes its number. The number depends on where the pointer is against
//! where it was pressed, so the same place always gives the same number; the pointer is never held in place.
//!
//! The field calls [`moved`] before it is drawn, for the number to show, and [`grip`] after it, over its icon. While the drag
//! goes on the field gives each new number as if it had been typed. The shell reads [`take`] after the window is drawn: it
//! shows the commands of a drag as previews and makes them one step of Undo at its end.

use std::cell::Cell;

use craft::behavior::{Cursor, CursorIcon, CursorPriority};
use craft::ui::runtime::cursor;
use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::runtime::keys::escape_places;
use egui::{Color32, Context, Id, LayerId, Modifiers, Order, Pos2, Rect, Sense, Shape, Stroke, Ui, ViewportId, pos2, vec2};

use crate::controls::fresh;

/// How far the pointer goes for one step.
const STEP: f64 = 2.0;
/// How far it goes for twice the number, in a field that grows by its size.
const TWICE: f64 = 100.0;
/// How long a field shows the number of a drag that ended, in seconds: what it reads from the font is a few frames older.
const SETTLES: f64 = 0.25;

/// What a drag may do to a number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drag {
    pub value: f64,
    pub least: f64,
    pub most: f64,
    /// The field shows decimals: with ⌥ a step is a tenth.
    pub tenths: bool,
    /// A fraction stays: 665.5 goes to 666.5. Without it a step gives a whole number.
    pub fraction: bool,
    /// A step is a share of the number, as for a zoom, and a drag upwards counts as one to the right.
    pub grows: bool,
}

/// How far a drag is that went on in the frame just drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// The number is what it was before the drag: nothing is changed.
    pub back: bool,
    /// The drag is over.
    pub over: bool,
}

#[derive(Clone, Copy)]
struct Held {
    drag: Drag,
    /// The number at `from`; each step counts from there.
    base: f64,
    from: Pos2,
    last: Pos2,
    /// How much one step is.
    size: f64,
    now: f64,
    moved: bool,
    /// When the drag ended.
    over: Option<f64>,
}

thread_local! {
    static GOING: Cell<Option<Step>> = const { Cell::new(None) };
    /// The window and the frame a drag was seen in last.
    static SEEN: Cell<Option<(ViewportId, u64)>> = const { Cell::new(None) };
    /// Esc was pressed in a drag whose field may not be drawn in that frame.
    static ESCAPED: Cell<bool> = const { Cell::new(false) };
}

/// The drag that went on in the frame just drawn. The shell takes it once after each window.
pub fn take() -> Option<Step> {
    GOING.take()
}

/// The drag of the field that was just shown, for a part that runs its commands another way than [`crate::Cx::run`].
pub fn now() -> Option<Step> {
    GOING.get()
}

/// Whether a drag goes on in this window: Esc is for it alone then.
pub fn goes_on(ctx: &Context) -> bool {
    SEEN.get().is_some_and(|(window, frame)| window == ctx.viewport_id() && ctx.cumulative_frame_nr().saturating_sub(frame) <= 1)
}

/// For a list whose rows can be dragged: asked in each frame in which one is held. `true` once Esc gave the drag up, and
/// the list forgets what it holds. Esc is for the drag alone then: a dialog around the list stays.
pub fn row_drag_given_up(ui: &Ui) -> bool {
    let ctx = ui.ctx();
    SEEN.set(Some((ctx.viewport_id(), ctx.cumulative_frame_nr())));
    let escaped = ESCAPED.take() || !escape_places(ctx).is_empty() || ui.input(|input| input.key_pressed(egui::Key::Escape));
    if escaped {
        // Letting go after this drops nothing.
        ctx.stop_dragging();
        egui::DragAndDrop::clear_payload(ctx);
    }
    escaped
}

/// For something a part of the window drags itself, such as a mark on a line that stands for a number: called in each frame of the
/// drag, once, while [`fresh`]. The commands the part runs in that frame are shown as previews then, and are one step of Undo at the
/// end. `back`: nothing is changed against the start; `over`: the button is up. `true` once Esc gave the drag up: the part forgets it.
pub fn own_drag(ui: &Ui, back: bool, over: bool) -> bool {
    let ctx = ui.ctx();
    let escaped = ESCAPED.take() || !escape_places(ctx).is_empty();
    GOING.set(Some(Step { back: back || escaped, over: over || escaped }));
    SEEN.set(Some((ctx.viewport_id(), ctx.cumulative_frame_nr())));
    escaped
}

/// Forgets an Esc from before the press: called where [`own_drag`] begins.
pub fn own_drag_begins() {
    ESCAPED.set(false);
}

/// Keeps an Esc for the drag that goes on. For a place that closes itself on Esc: it may leave the field out in that very frame.
pub fn hear_escape(ctx: &Context) {
    if goes_on(ctx) && !escape_places(ctx).is_empty() {
        ESCAPED.set(true);
    }
}

/// Whether the Esc that a dialog was closed with is for a drag in it, which then ends. A dialog can be a window of its own, so `ctx`
/// may be at another one.
pub fn keep_escape(ctx: &Context) -> bool {
    let kept = !lost(ctx);
    if kept {
        ESCAPED.set(true);
    }
    kept
}

/// Whether the field that was dragged last is gone: its window was drawn without it. A window is drawn part by part, so the
/// parts before the field say nothing about it.
pub fn lost(ctx: &Context) -> bool {
    SEEN.get().is_none_or(|(window, frame)| ctx.cumulative_frame_nr_for(window).saturating_sub(frame) > 1)
}

impl Drag {
    fn size(&self, modifiers: Modifiers) -> f64 {
        match modifiers {
            _ if self.grows => 1.0,
            keys if keys.shift => 10.0,
            keys if keys.alt && self.tenths => 0.1,
            _ => 1.0,
        }
    }
}

impl Held {
    fn number(&self, at: Pos2) -> f64 {
        let (right, up) = (f64::from(at.x - self.from.x), f64::from(self.from.y - at.y));
        let new = if self.drag.grows {
            let along = right + up;
            if along == 0.0 {
                return self.base;
            }
            (self.base * (along / TWICE).exp2()).round()
        } else {
            let steps = (right / STEP).trunc();
            if steps == 0.0 {
                return self.base;
            }
            let new = self.base + steps * self.size;
            match self.size {
                size if size < 1.0 => (new * 10.0).round() / 10.0,
                _ if self.drag.fraction => new,
                _ => new.round(),
            }
        };
        let start = self.drag.value;
        if self.drag.grows && new == start.round() {
            return start;
        }
        // A number outside the limits stays until it is dragged inwards.
        let new = new.clamp(self.drag.least.min(start), self.drag.most.max(start));
        if new.is_finite() { new + 0.0 } else { self.now }
    }
}

/// Whether the field `id` shows the number of a drag.
pub fn holds(ui: &Ui, id: Id) -> bool {
    ui.data(|data| data.get_temp::<Held>(id)).is_some()
}

/// Goes on with the drag of the field `id`: the number to show in it, and the number it gives, once for each change. `drag`
/// is what the field holds now.
pub fn moved(ui: &Ui, id: Id, drag: Option<Drag>) -> (Option<f64>, Option<f64>) {
    let Some(mut held) = ui.data(|data| data.get_temp::<Held>(id)) else { return (None, None) };
    let forget = || ui.data_mut(|data| data.remove::<Held>(id));
    let (down, at, modifiers, time) = ui.input(|input| (input.pointer.primary_down(), input.pointer.interact_pos(), input.modifiers, input.time));
    if let Some(over) = held.over {
        if time - over > SETTLES || drag.is_some_and(|drag| drag.value == held.now) {
            forget();
            return (None, None);
        }
        ui.ctx().request_repaint();
        return (Some(held.now), None);
    }
    if !fresh(ui) {
        return (held.moved.then_some(held.now), None);
    }
    // What was typed before the press is entered by it, a frame later.
    if let Some(drag) = drag.filter(|_| !held.moved) {
        (held.drag, held.base, held.now) = (drag, drag.value, drag.value);
    }
    let (before, start) = (held.now, held.drag.value);
    let size = held.drag.size(modifiers);
    if size != held.size {
        // Another step from here on: what was dragged so far stays.
        (held.size, held.base, held.from) = (size, held.now, held.last);
    }
    held.last = at.unwrap_or(held.last);
    let escaped = ESCAPED.take() || !escape_places(ui.ctx()).is_empty();
    held.now = if escaped { start } else { held.number(held.last) };
    held.moved |= held.now != start;
    let over = escaped || !down;
    GOING.set(Some(Step { back: held.now == start, over }));
    SEEN.set(Some((ui.ctx().viewport_id(), ui.ctx().cumulative_frame_nr())));
    let shown = held.moved.then_some(held.now);
    if over && !held.moved {
        forget();
    } else {
        held.over = over.then_some(time);
        ui.data_mut(|data| data.insert_temp(id, held));
    }
    if over {
        ui.ctx().request_repaint();
    }
    (shown, (held.now != before).then_some(held.now))
}

/// The place `rect` where the number of the field `id` is held, over its icon or sign. A click there puts the cursor into the
/// field, `text`. Without a `drag` it is no such place.
pub fn grip(ui: &Ui, rect: Rect, id: Id, tip: &str, drag: Option<Drag>, text: Option<Id>) {
    let held = ui.data(|data| data.get_temp::<Held>(id));
    let going = held.is_some_and(|held| held.over.is_none());
    if drag.is_none() && !going {
        return;
    }
    let response = ui.interact(rect, id.with("grip"), Sense::click_and_drag());
    let (pressed, down, at, modifiers) =
        ui.input(|input| (input.pointer.primary_pressed(), input.pointer.any_down(), input.pointer.interact_pos(), input.modifiers));
    if let (Some(drag), Some(at), true) = (drag, at, pressed && !going && response.is_pointer_button_down_on() && fresh(ui)) {
        let size = drag.size(modifiers);
        let held = Held { drag, base: drag.value, from: at, last: at, size, now: drag.value, moved: false, over: None };
        ESCAPED.set(false);
        ui.data_mut(|data| data.insert_temp(id, held));
    }
    if response.clicked()
        && held.is_none()
        && let Some(text) = text
    {
        let _ = focus::request(ui.ctx(), FocusTarget::Id(text));
    }
    if going || response.is_pointer_button_down_on() {
        hand(ui, CursorPriority::Drag);
    } else if response.hovered() && !down {
        hand(ui, CursorPriority::Part);
        response.on_hover_text(tip);
    }
}

/// Shows the hand in place of the pointer, inside the window. It is painted: a picture handed to the system has one pixel for each
/// point on a Mac, also on a screen with two.
fn hand(ui: &Ui, priority: CursorPriority) {
    if !ui.is_visible() {
        return;
    }
    let ctx = ui.ctx();
    if let Some(at) = without_pointer(ctx, priority) {
        let pixels = ctx.pixels_per_point();
        let at = pos2((at.x * pixels).round() / pixels, (at.y * pixels).round() / pixels);
        ctx.layer_painter(LayerId::new(Order::Debug, Id::unique("glyphcraft.scrub-hand"))).extend(drawing(at));
    }
}

/// Takes the pointer away inside the window, and says where it is. Outside it is the arrows of the system.
fn without_pointer(ctx: &Context, priority: CursorPriority) -> Option<Pos2> {
    let at = ctx.input(|input| input.pointer.latest_pos()).filter(|at| ctx.content_rect().contains(*at));
    let icon = if at.is_some() { CursorIcon::None } else { CursorIcon::ResizeHorizontal };
    cursor::request(ctx, Cursor::System(icon), priority);
    at
}

/// Hides the pointer in this frame. For a number that is dragged by itself: a pointer on it would cover it.
pub fn hide_pointer(ui: &Ui) {
    let _ = without_pointer(ui.ctx(), CursorPriority::Drag);
}

/// A line with round ends: from, to, and half its width.
type Bar = ([f32; 2], [f32; 2], f32);
/// The pointing finger, the three folded ones, the thumb and the palm.
const FINGERS: [Bar; 7] = [
    ([0.0, 1.5], [0.0, 12.0], 1.5),
    ([3.0, 8.0], [3.0, 13.0], 1.5),
    ([6.0, 8.5], [6.0, 13.0], 1.5),
    ([8.75, 9.75], [8.75, 13.5], 1.25),
    ([-4.0, 10.0], [0.0, 14.5], 1.5),
    ([1.0, 13.5], [7.5, 13.5], 2.5),
    ([1.5, 16.0], [7.0, 16.0], 2.0),
];
/// Where the folded fingers meet.
const FOLDS: [f32; 3] = [1.5, 4.5, 7.5];
/// An arrow beside the finger: its tip, where its head ends, half the height of the head, and the end of its stem.
const ARROW: [f32; 4] = [9.0, 6.0, 3.0, 4.0];
const ARROW_AT: f32 = 3.5;
/// The width of the white edge.
const EDGE: f32 = 1.0;

/// The hand with its two arrows, black with a white edge; the tip of its finger is at `at`.
fn drawing(at: Pos2) -> Vec<Shape> {
    let place = |[x, y]: [f32; 2]| at + vec2(x, y);
    let [tip, neck, high, stem] = ARROW;
    let mut shapes = Vec::new();
    for (grown, color) in [(EDGE, Color32::WHITE), (0.0, Color32::BLACK)] {
        for (from, to, half) in FINGERS {
            let half = half + grown;
            shapes.push(Shape::line_segment([place(from), place(to)], Stroke::new(2.0 * half, color)));
            shapes.extend([from, to].map(|end| Shape::circle_filled(place(end), half, color)));
        }
        for side in [-1.0, 1.0] {
            let head = [[tip, ARROW_AT], [neck, ARROW_AT - high], [neck, ARROW_AT + high]].map(|[x, y]| place([side * x, y]));
            shapes.push(Shape::convex_polygon(head.to_vec(), color, Stroke::new(2.0 * grown, color)));
            let ends = [[side * neck, ARROW_AT], [side * (stem - grown), ARROW_AT]].map(place);
            shapes.push(Shape::line_segment(ends, Stroke::new(1.0 + 2.0 * grown, color)));
        }
    }
    shapes.extend(FOLDS.map(|x| Shape::line_segment([place([x, 9.0]), place([x, 12.0])], Stroke::new(0.5, Color32::WHITE))));
    shapes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drag gives whole numbers also from a fraction, tenths with ⌥, and its start again where it was pressed.
    #[test]
    fn a_drag_goes_in_whole_steps() {
        let drag = Drag { value: 123.46, least: 0.0, most: 200.0, tenths: true, fraction: false, grows: false };
        let held = |drag: Drag, size: f64| Held {
            drag,
            base: drag.value,
            from: Pos2::ZERO,
            last: Pos2::ZERO,
            size,
            now: drag.value,
            moved: false,
            over: None,
        };
        let to = |held: Held, x: f32| held.number(pos2(x, 0.0));
        assert_eq!([0.0, 1.9, 2.0, 5.0, -40.0, 300.0].map(|x| to(held(drag, 1.0), x)), [123.46, 123.46, 124.0, 125.0, 103.0, 200.0]);
        assert_eq!(to(held(drag, 0.1), 5.0), 123.7);
        assert_eq!(to(held(Drag { value: 665.5, most: 9999.0, fraction: true, ..drag }, 1.0), 5.0), 667.5);
        let zoom = Drag { value: 30.574, least: 1.0, most: 6400.0, tenths: false, fraction: false, grows: true };
        assert_eq!([0.0, 1.0, 100.0, -100.0].map(|x| to(held(zoom, 1.0), x)), [30.574, 30.574, 61.0, 15.0]);
    }
}
