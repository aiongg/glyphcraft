//! Which part of the window was used last: the canvas of a place, a pane, a panel. Delete and Backspace act there and
//! nowhere else, and in a pane or panel only on what the person picked in it.
//!
//! The frames wrap every part they show in [`part`], which notes a press on it. Of the parts beside the middle only the last
//! one is kept, and none while the middle is what was used last. It is forgotten once it is no longer drawn: closed, behind
//! another tab, in another place, or of another font. The middle is used too with
//! [`PlaceCx::uses_middle`](super::PlaceCx::uses_middle), as while one types on the canvas, and by every command of the
//! person's that selects there ([`SELECTS`], [`fired`]). The bars of the window (the menus, the places, the row of weights),
//! the edges one drags and what stands over it (menus, popovers, dialogs) are no parts: whatever was used before stays it.
//!
//! A part says with [`picks`] that a row was pressed in it, and with [`PlaceCx::picks_in`](super::PlaceCx::picks_in) that a
//! key went along its rows. Any other press, a field that is typed in and the deletion itself forget that. So a selection
//! that is always there, or one that shows what the canvas has selected, is never deleted from a panel by the key.
//!
//! In the middle, Delete is a key like any other ([`Place::key`](super::Place::key)). In every other part it presses the
//! trash can of what was picked there: [`IconButton::deletes`](super::kit::panel::IconButton::deletes) and
//! [`HeadIcon::deletes`](super::kit::panel::HeadIcon::deletes). With nothing picked, without such a trash can, or with one
//! that is off, it does nothing.

use craft::ui::runtime::windows::WindowHost;
use egui::{Context, Event, Id, Key, Order, Rect, Ui};
use glyphcraft_tools::Selection;

/// The name of the middle of a place, and of everything that belongs to it.
pub const MIDDLE: &str = "middle";
/// The names of the panes at its sides.
pub const LEFT: &str = "left";
pub const RIGHT: &str = "right";

/// The commands with keys of their own that delete on the canvas, whatever was used last.
pub const DELETES: [&str; 5] =
    ["edit.deleteInAllMasters", "path.deleteAndBreak", "path.deleteAndBreakInAllMasters", "annotation.delete", "hoi.removeCurve"];

/// The commands that do nothing but select on the canvas. It is used by them also where they leave the selection as it was.
pub const SELECTS: [&str; 11] = [
    "edit.selectAll",
    "edit.deselectAll",
    "edit.invertSelection",
    "edit.recallSelection",
    "selection.selectNext",
    "selection.selectPrevious",
    "selection.set",
    "selection.selectInRegion",
    "annotation.selectAll",
    "hint.ps.selectNextHint",
    "hint.ps.selectPreviousHint",
];

/// For how many passes after a command ran a selection that changes on the canvas is still taken for its doing.
const PASSES: u8 = 3;

/// A part of the window: the slot it stands in, the place that shows there, and its name in that place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub slot: Id,
    pub place: &'static str,
    pub name: &'static str,
}

/// The part beside the middle that was used last, and whether something was picked in it since.
#[derive(Clone, Copy)]
struct Last {
    part: Part,
    picked: bool,
}

/// A Delete on its way to the trash can of a part.
#[derive(Clone, Copy)]
struct Given {
    part: Part,
    /// It came in this pass.
    new: bool,
    /// It came by a command, which says so when it does nothing.
    tells: bool,
}

/// What is selected on the canvas, and whether its picture is.
pub type Held<'a> = (&'a Selection, bool);

/// A command of the person's that may select something on the canvas: what was selected before it, and for how many more
/// passes to look.
#[derive(Clone)]
struct Fired {
    before: (Selection, bool),
    passes: u8,
}

#[derive(Clone, Default)]
struct Used {
    /// `None` for the middle.
    last: Option<Last>,
    font: Option<u64>,
    /// The part that is being drawn.
    drawn: Option<Part>,
    /// The parts beside the middle that were drawn in this pass.
    shown: Vec<Part>,
    /// A press of this pass is on a part.
    pressed: bool,
    /// The press of this pass is on no part.
    passed: bool,
    /// What was used last before the button went down that is down now.
    before: Option<Option<Last>>,
    given: Option<Given>,
    fired: Option<Fired>,
}

fn with<R>(ctx: &Context, act: impl FnOnce(&mut Used) -> R) -> R {
    ctx.data_mut(|data| act(data.get_temp_mut_or_default::<Used>(Id::unique("places.used"))))
}

/// How the window stands as a pass begins.
pub struct Begin<'a> {
    /// The slot that has the keys, and its place.
    pub slot: Id,
    pub place: &'static str,
    pub font: Option<u64>,
    /// Panels in floating windows may wait behind the search.
    pub waits: bool,
    /// `None` while a command is still to run.
    pub held: Option<Held<'a>>,
}

/// A pass begins. Whether a command Delete found nothing to delete in the part it was for.
pub fn begin(ctx: &Context, now: &Begin<'_>) -> bool {
    let (pressed, down) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.any_down()));
    let typing = WindowHost::of(ctx).typing();
    with(ctx, |used| {
        let there = |last: Last| used.shown.contains(&last.part) && (last.part.slot, last.part.place) == (now.slot, now.place);
        used.last = used.last.filter(|last| used.font == now.font && there(*last));
        used.font = now.font;
        if typing && let Some(last) = &mut used.last {
            last.picked = false;
        }
        if !now.waits {
            used.shown.clear();
        }
        (used.drawn, used.pressed, used.passed) = (None, false, false);
        if pressed || !down {
            used.before = None;
        }
        if let Some(held) = now.held
            && let Some(mut fired) = used.fired.take()
        {
            let (selection, picture) = held;
            if (!selection.is_empty() || picture) && (&fired.before.0, fired.before.1) != held {
                used.last = None;
            } else if fired.passes > 0 {
                fired.passes -= 1;
                used.fired = Some(fired);
            }
        }
        // It has the pass after the one it came in to find its trash can.
        let given = used.given.take();
        used.given = given.filter(|given| given.new).map(|given| Given { new: false, ..given });
        given.is_some_and(|given| !given.new && given.tells)
    })
}

/// Whether a button of the pointer went down in this pass in `rect` of the layer of `ui`, not on something over it.
pub fn pressed(ui: &Ui, rect: Rect) -> bool {
    let at = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
    let Some(at) = at.filter(|at| rect.contains(*at)) else { return false };
    let ground = ui.layer_id().order == Order::Background;
    ui.ctx().layer_id_at(at).map_or(ground, |layer| layer == ui.layer_id() || (ground && layer.order == Order::Background))
}

/// Draws `part` with `add`. A press in `rect` makes it the one used last, with nothing picked in it.
pub fn part<R>(ui: &mut Ui, rect: Rect, part: Part, add: impl FnOnce(&mut Ui) -> R) -> R {
    let pressed = pressed(ui, rect);
    let around = with(ui.ctx(), |used| {
        let beside = part.name != MIDDLE;
        if beside && !used.shown.contains(&part) {
            used.shown.push(part);
        }
        if pressed && !used.passed {
            if !used.pressed {
                (used.pressed, used.before) = (true, Some(used.last));
            }
            used.last = beside.then_some(Last { part, picked: false });
            used.fired = None;
        }
        used.drawn.replace(part)
    });
    let out = add(ui);
    with(ui.ctx(), |used| used.drawn = around);
    out
}

/// The button that is down holds an edge between the parts, although it went down in one of them: whatever was used before
/// stays it.
pub fn passes(ctx: &Context) {
    with(ctx, |used| {
        used.passed = true;
        if let Some(before) = used.before.take() {
            used.last = before;
        }
    });
}

/// A row, or something else that the trash can of the part being drawn takes, was picked in it with a press.
pub fn picks(ctx: &Context) {
    with(ctx, |used| {
        if let Some(part) = used.drawn.filter(|part| part.name != MIDDLE) {
            used.last = Some(Last { part, picked: true });
        }
    });
}

/// A key went along the rows of `part` and picked one.
pub fn walks(ctx: &Context, part: Part) {
    with(ctx, |used| (used.last, used.fired) = (Some(Last { part, picked: true }), None));
}

/// Whether something is picked in the part that is being drawn, and it was used last.
pub fn picked(ctx: &Context) -> bool {
    with(ctx, |used| used.last.is_some_and(|last| last.picked && used.drawn == Some(last.part)))
}

/// The middle of the place that has the keys was used, with a key or a command.
pub fn middle(ctx: &Context) {
    with(ctx, |used| (used.last, used.fired) = (None, None));
}

/// A command of the person's is about to run, while `held` is selected on the canvas. If something else is selected there
/// once it ran, the canvas was used.
pub fn fired(ctx: &Context, (selection, picture): Held<'_>) {
    with(ctx, |used| used.fired = Some(Fired { before: (selection.clone(), picture), passes: PASSES }));
}

/// Whether Delete is for the middle of `place` in `slot`.
pub fn is_middle(ctx: &Context, slot: Id, place: &'static str) -> bool {
    with(ctx, |used| used.last.is_none_or(|last| (last.part.slot, last.part.place) != (slot, place)))
}

/// The name of the part beside the middle that was used last.
pub fn name(ctx: &Context) -> Option<&'static str> {
    with(ctx, |used| used.last.map(|last| last.part.name))
}

/// Whether `key` deletes.
pub fn is_delete(key: Key) -> bool {
    matches!(key, Key::Delete | Key::Backspace)
}

/// Whether Delete or Backspace went down in this pass, with whatever other keys.
pub fn delete_came(ctx: &Context) -> bool {
    ctx.input(|i| i.raw.events.iter().any(|event| matches!(event, Event::Key { key, pressed: true, .. } if is_delete(*key))))
}

/// Delete is for the part used last: its trash can has it in this pass or the next one. With `tells` the window says so when
/// there is nothing to delete.
pub fn give(ctx: &Context, tells: bool) {
    with(ctx, |used| used.given = used.last.map(|last| Given { part: last.part, new: true, tells }));
    ctx.request_repaint();
}

/// Whether Delete is for what was picked in the part that is being drawn. It is taken then, and nothing is picked any more.
pub fn takes(ui: &Ui) -> bool {
    with(ui.ctx(), |used| {
        let Some(last) = used.last.as_mut().filter(|last| last.picked && used.drawn == Some(last.part)) else { return false };
        let here = used.given.is_some_and(|given| given.part == last.part);
        if here {
            (used.given, last.picked) = (None, false);
        }
        here
    })
}

#[cfg(test)]
#[path = "used_tests.rs"]
mod tests;
