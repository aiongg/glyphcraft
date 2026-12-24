//! Which part of the window was used last: the canvas of a place, a pane, a panel. Delete and Backspace act there and
//! nowhere else.
//!
//! The frames wrap every part they show in [`part`], which notes a press on it. A place says with
//! [`PlaceCx::uses_middle`](super::PlaceCx::uses_middle) that a key went to its middle, as while one types on the canvas.
//! The bars of the window (the menus, the places, the row of weights) and what stands over it (menus, popovers, dialogs)
//! are no parts: whatever was used before stays it.
//!
//! In the middle, Delete is a key like any other ([`Place::key`](super::Place::key)). In every other part it presses the
//! trash can of what is selected there: [`IconButton::deletes`](super::kit::panel::IconButton::deletes) and
//! [`HeadIcon::deletes`](super::kit::panel::HeadIcon::deletes). A part without one, or whose trash can is off, does nothing.

use egui::{Context, Id, Key, Order, Rect, Ui};

/// The name of the middle of a place, and of everything that belongs to it.
pub const MIDDLE: &str = "middle";
/// The name of what stands between the panels of a dock: their tabs, icons and edges.
const EDGES: &str = "edges";

/// The commands that delete what is selected on the canvas.
pub const DELETES: [&str; 6] =
    ["edit.delete", "edit.deleteInAllMasters", "path.deleteAndBreak", "path.deleteAndBreakInAllMasters", "annotation.delete", "hoi.removeCurve"];

/// A part of the window: the slot it stands in, the place that shows there, and its name in that place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub slot: Id,
    pub place: &'static str,
    pub name: &'static str,
}

#[derive(Clone, Default)]
struct Used {
    /// The slot that has the keys, and its place.
    active: Option<(Id, &'static str)>,
    last: Option<Part>,
    /// The press of this pass is known to be on a part, or on none.
    known: bool,
    /// The part that is being drawn.
    drawn: Option<Part>,
    /// A Delete on its way to the trash can of a part, and whether it came in this pass.
    given: Option<(Part, bool)>,
}

impl Used {
    /// The part used last. Where nothing was pressed since the place came, that is its middle.
    fn part(&self) -> Option<Part> {
        let (slot, place) = self.active?;
        Some(self.last.filter(|last| (last.slot, last.place) == (slot, place)).unwrap_or(Part { slot, place, name: MIDDLE }))
    }
}

fn with<R>(ctx: &Context, act: impl FnOnce(&mut Used) -> R) -> R {
    ctx.data_mut(|data| act(data.get_temp_mut_or_default::<Used>(Id::unique("places.used"))))
}

/// A pass begins, in which `place` in `slot` has the keys. A Delete that found no trash can in the pass after it is gone.
pub fn begin(ctx: &Context, slot: Id, place: &'static str) {
    with(ctx, |used| {
        used.active = Some((slot, place));
        used.known = false;
        used.drawn = None;
        used.given = used.given.filter(|(_, new)| *new).map(|(part, _)| (part, false));
    });
}

/// Whether a button of the pointer went down in this pass in `rect` of the layer of `ui`, not on something over it.
pub fn pressed(ui: &Ui, rect: Rect) -> bool {
    let at = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
    let Some(at) = at.filter(|at| rect.contains(*at)) else { return false };
    let ground = ui.layer_id().order == Order::Background;
    ui.ctx().layer_id_at(at).map_or(ground, |layer| layer == ui.layer_id() || (ground && layer.order == Order::Background))
}

/// Draws `part` with `add`. A press in `rect` makes it the one used last.
pub fn part<R>(ui: &mut Ui, rect: Rect, part: Part, add: impl FnOnce(&mut Ui) -> R) -> R {
    let pressed = pressed(ui, rect);
    let around = with(ui.ctx(), |used| {
        if pressed {
            (used.last, used.known) = (Some(part), true);
        }
        used.drawn.replace(part)
    });
    let out = add(ui);
    with(ui.ctx(), |used| used.drawn = around);
    out
}

/// A press in `rect` is on something that is no part.
pub fn passes(ui: &Ui, rect: Rect) {
    if pressed(ui, rect) {
        with(ui.ctx(), |used| used.known = true);
    }
}

/// After the parts of a dock over `rect`: a press that was on none of them was on what stands between them.
pub fn between(ui: &Ui, rect: Rect, slot: Id, place: &'static str) {
    if pressed(ui, rect) {
        with(ui.ctx(), |used| {
            if !used.known {
                (used.last, used.known) = (Some(Part { slot, place, name: EDGES }), true);
            }
        });
    }
}

/// The middle of `place` in `slot` was used, with a key.
pub fn middle(ctx: &Context, slot: Id, place: &'static str) {
    with(ctx, |used| used.last = Some(Part { slot, place, name: MIDDLE }));
}

/// Whether Delete is for the middle of `place` in `slot`.
pub fn is_middle(ctx: &Context, slot: Id, place: &'static str) -> bool {
    with(ctx, |used| used.part()) == Some(Part { slot, place, name: MIDDLE })
}

/// Whether `key` deletes.
pub fn is_delete(key: Key) -> bool {
    matches!(key, Key::Delete | Key::Backspace)
}

/// Delete was pressed: the trash can in the part used last has it in this pass or the next one.
pub fn give(ctx: &Context) {
    with(ctx, |used| used.given = used.part().map(|part| (part, true)));
    ctx.request_repaint();
}

/// Whether Delete was pressed for the part that is being drawn. It is taken then.
pub fn takes(ui: &Ui) -> bool {
    with(ui.ctx(), |used| {
        let here = used.given.is_some_and(|(part, _)| used.drawn == Some(part));
        if here {
            used.given = None;
        }
        here
    })
}

#[cfg(test)]
#[path = "used_tests.rs"]
mod tests;
