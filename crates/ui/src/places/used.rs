//! Which part of the window was used last: the canvas of a place, a pane, a panel. Delete and Backspace act there and
//! nowhere else, and in a pane or panel only on the very thing the person picked in it.
//!
//! The frames wrap every part they show in [`part`], which notes a press on it. Of the parts beside the middle only the last
//! one is kept, and none while the middle is what was used last. It is forgotten once it is no longer drawn: closed, behind
//! another tab, in another place, or of another font.
//!
//! The middle is used by what is explicit: a press on it, its tools or its options row, and with
//! [`PlaceCx::uses_middle`](super::PlaceCx::uses_middle) what one types there and the key of a tool; and by the commands of
//! the person's that select there or paste ([`is_for_canvas`]). No other command makes it the part used last, whatever
//! it leaves selected. A number or a text of Properties that is entered with Enter gives it back to the canvas of Edit too
//! ([`entered`]).
//!
//! The keyboard goes with it: once the middle is used, and when a panel comes out of its icon or a command opens one, which
//! is no use of that panel yet, the canvas asks for the keyboard ([`canvas_asks`]). A field that is typed in, a menu, a
//! dialog and a list that keeps its keys are left alone. A canvas that has the keyboard while one works in the place beside
//! it loses it to the canvas there.
//!
//! One who goes with Tab, F6 or the arrows to a control of a part uses that part, and the middle once they come to its canvas.
//! While the keyboard is on a control one went to in this way, Delete takes nothing of the drawing, whatever the control
//! belongs to ([`walked`]).
//!
//! A pick is the thing itself, not a mark on the part: a part says with [`picks`] which row was pressed in it, by what
//! names the thing of that row in the font as it is (the id of a master, a glyph, a color with its palette), and with
//! [`PlaceCx::picks_in`](super::PlaceCx::picks_in) which row a key went to. The key deletes only what the part still shows as
//! selected and that is the same thing. The pick is gone after the next press anywhere, once something is typed, once the
//! font changes in any way, and once one looks at another glyph or weight, but for the one the press itself leads to
//! ([`goes`]). A pick that is lost costs a press; one that stands for something else would delete that. The menu bar is no
//! part of the window one goes on to: its commands are for what was picked before, so what is pressed and typed in it
//! leaves the pick ([`menu_bar`]).
//!
//! In the middle, Delete is a key like any other ([`Place::key`](super::Place::key)). In every other part it presses the
//! trash can of what was picked there: [`IconButton::deletes`](super::kit::panel::IconButton::deletes) and
//! [`HeadIcon::deletes`](super::kit::panel::HeadIcon::deletes). With nothing picked, without such a trash can, or with one
//! that is off, it does nothing.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use craft::ui::menu::bar;
use craft::ui::runtime::focus::focus_in_run;
use craft::ui::runtime::keys;
use craft::ui::runtime::overlay;
use craft::ui::runtime::windows::WindowHost;
use egui::{Context, Event, Id, Key, Order, Pos2, Rect, Ui, ViewportId, ViewportIdMap};

use super::kit;
use crate::dialogs::windows::modal_open;

/// The name of the middle of a place, and of everything that belongs to it.
pub const MIDDLE: &str = "middle";
/// The names of the panes at its sides.
pub const LEFT: &str = "left";
pub const RIGHT: &str = "right";

/// By how much the edge of a panel may stand outside of the layer it is shown in.
const EDGE: f32 = 4.0;
/// How many passes a press is remembered once the button is up: the keyboard goes where it leads at the end of a pass.
const AFTER: u8 = 2;
/// For how many passes the canvas goes on asking for the keyboard. A menu the command came from closes meanwhile, and a panel
/// that a command opens takes the keyboard a pass or two after it was asked for.
const ASKS: u8 = 6;

/// The commands with keys of their own that delete on the canvas, whatever was used last.
pub const DELETES: [&str; 5] =
    ["edit.deleteInAllMasters", "path.deleteAndBreak", "path.deleteAndBreakInAllMasters", "annotation.delete", "hoi.removeCurve"];

/// The commands that do nothing but select on the canvas. The person who gives one uses the canvas.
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

/// The commands that paste on the canvas, where what they paste is selected then. They use it as those of [`SELECTS`] do.
pub const PASTES: [&str; 3] = ["edit.paste", "edit.pasteAfter", "edit.pasteAttributes"];

/// Whether the person uses the canvas by giving the command `id`.
pub fn is_for_canvas(id: &str) -> bool {
    SELECTS.contains(&id) || PASTES.contains(&id)
}

/// A part of the window: the slot it stands in, the place that shows there, and its name in that place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub slot: Id,
    pub place: &'static str,
    pub name: &'static str,
}

/// A font by the id of its document, and how often anything changed it.
pub type FontNow = (u64, u64);

/// What a row of a part stands for, by what names it in the font as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thing(u64);

impl Thing {
    /// `names` tells it from everything else one can pick in the same part. Of several rows that are selected it has all.
    pub fn of(names: impl Hash) -> Thing {
        let mut hasher = DefaultHasher::new();
        names.hash(&mut hasher);
        Thing(hasher.finish())
    }
}

/// The glyph and the weight one looks at: the place on the axes, and the master drawn there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Looks {
    pub glyph: Arc<str>,
    pub place: Vec<f64>,
    pub drawn: Option<String>,
}

/// What was picked in the part used last.
#[derive(Clone)]
struct Pick {
    thing: Thing,
    font: Option<FontNow>,
    /// `None` until one looks at what the press leads to.
    looks: Option<Looks>,
    /// It came in this pass.
    new: bool,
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

#[derive(Clone, Default)]
struct Used {
    /// The part beside the middle that was used last. `None` for the middle.
    last: Option<Part>,
    /// What was picked in `last`.
    pick: Option<Pick>,
    font: Option<FontNow>,
    /// The part that is being drawn.
    drawn: Option<Part>,
    /// The parts beside the middle that were drawn in this pass.
    shown: Vec<Part>,
    /// Where the parts over the window stand, of this pass and of the one before: a panel that came out of its icon.
    over: Vec<Rect>,
    over_before: Vec<Rect>,
    /// A press of this pass is on a part.
    pressed: bool,
    /// The press of this pass is on no part.
    passed: bool,
    /// Where the menu bar of the window has its titles, as the last pass drew them.
    titles: Option<Rect>,
    /// The press of this pass is on the menu bar or in a menu of it.
    on_menus: bool,
    /// What was used last before the button went down that is down now.
    before: Option<Option<Part>>,
    given: Option<Given>,
    /// Where the button went down on a part beside the middle, and for how many passes it still counts once it is up.
    began: Option<(Pos2, u8)>,
    /// For how many passes the canvas still asks for the keyboard.
    asks: u8,
    /// A panel opens, which may take the keyboard after the canvas got it: the canvas asks to the end.
    opens: bool,
    /// The canvases that read keys, each with its slot, of this pass and of the one before.
    canvases: Vec<(Id, Id)>,
    canvases_before: Vec<(Id, Id)>,
    /// What had the keyboard of the main window as the pass began, and whether that was something else a pass before.
    focus: Option<Id>,
    turned: bool,
    /// The person went to `focus` with keys, and it is not the canvas of the place that has the keys.
    walked: bool,
    /// A key that goes from control to control came in the pass before: some move the keyboard within the pass.
    steps: bool,
    /// The same of the windows of floating panels, each with a keyboard of its own.
    windows: ViewportIdMap<There>,
}

/// The keyboard in the window of a floating panel.
#[derive(Clone, Copy, Default)]
struct There {
    focus: Option<Id>,
    /// The person went to `focus` with keys.
    walked: bool,
    /// The last pass of the window in which a key came that goes from control to control.
    steps: Option<u64>,
}

/// The keys of a pass that move the keyboard.
struct Steps {
    /// Tab or F6, which have moved it as the pass begins.
    tabs: bool,
    /// One of them, or a key that goes along a row of controls.
    any: bool,
}

impl Steps {
    fn of(ctx: &Context) -> Steps {
        let came = |wanted: &[Key]| {
            let is_wanted = |event: &Event| matches!(event, Event::Key { key, pressed: true, .. } if wanted.contains(key));
            // The framework takes Tab and F6 out of the input of the window.
            keys::pass_events(ctx).iter().any(|(_, event)| is_wanted(event))
        };
        let tabs = came(&[Key::Tab, Key::F6]);
        let along = [Key::ArrowLeft, Key::ArrowRight, Key::ArrowUp, Key::ArrowDown, Key::Home, Key::End, Key::PageUp, Key::PageDown];
        Steps { tabs, any: tabs || came(&along) }
    }
}

impl Used {
    /// The slot whose canvas `focused` is.
    fn slot_of(&self, focused: Id) -> Option<Id> {
        self.canvases.iter().chain(&self.canvases_before).find(|(_, canvas)| *canvas == focused).map(|(slot, _)| *slot)
    }

    /// Follows the keyboard, which `focused` has now, while `slot` has the keys of the window.
    fn follow(&mut self, focused: Option<Id>, slot: Id, steps: &Steps, pressed: bool) {
        self.turned = focused != self.focus;
        self.focus = focused;
        let stepped = std::mem::replace(&mut self.steps, steps.any);
        if pressed {
            self.walked = false;
            return;
        }
        if !self.turned {
            return;
        }
        // What the control one went to opens with a key is where one goes on. While the canvas asks, the keyboard moves by
        // itself, but for the keys that have just moved it.
        let by_keys = steps.tabs || (self.asks == 0 && (steps.any || stepped || self.walked));
        let canvas = focused.and_then(|focused| self.slot_of(focused));
        self.walked = match canvas {
            Some(there) if there == slot => {
                if steps.tabs {
                    self.turn_to(None);
                }
                false
            }
            Some(_) => steps.tabs,
            None => by_keys && focused.is_some(),
        };
        if self.walked {
            (self.asks, self.opens) = (0, false);
        }
    }

    fn turn_to(&mut self, last: Option<Part>) {
        (self.last, self.pick) = (last, None);
        if last.is_some() {
            self.asks = 0;
        }
    }

    fn pick(&mut self, part: Part, thing: Thing) {
        self.turn_to(Some(part));
        self.pick = Some(Pick { thing, font: self.font, looks: None, new: true });
    }

    /// Whether the part used last is the one that is being drawn.
    fn draws_last(&self) -> bool {
        self.last.is_some() && self.drawn == self.last
    }
}

fn with<R>(ctx: &Context, act: impl FnOnce(&mut Used) -> R) -> R {
    ctx.data_mut(|data| act(data.get_temp_mut_or_default::<Used>(Id::unique("places.used"))))
}

/// How the window stands as a pass begins.
pub struct Begin {
    /// The slot that has the keys, and its place.
    pub slot: Id,
    pub place: &'static str,
    pub font: Option<FontNow>,
    pub looks: Looks,
    /// Nothing that was asked for is still to run.
    pub ran: bool,
    /// Panels in floating windows may wait behind the search.
    pub waits: bool,
}

/// A pass begins. Whether a command Delete found nothing to delete in the part it was for.
pub fn begin(ctx: &Context, now: Begin) -> bool {
    let (pressed, down) = ctx.input(|i| (i.pointer.any_pressed(), i.pointer.any_down()));
    let pressed_at = pressed_at(ctx);
    let typed = ctx.input(|i| i.raw.events.iter().any(|event| matches!(event, Event::Text(_))));
    // The bar and its menus take the letters of their rows, and Help has a field.
    let typed = (typed || WindowHost::of(ctx).typing()) && !bar::is_open(ctx) && !bar::is_focused(ctx);
    let titles = with(ctx, |used| used.titles.take());
    let on_menus = pressed_at.is_some_and(|at| on_menu_bar(ctx, at, titles));
    let (focused, steps) = (ctx.memory(|m| m.focused()), Steps::of(ctx));
    let (tells, goes_on) = with(ctx, |used| {
        let same = used.font.map(|(doc, _)| doc) == now.font.map(|(doc, _)| doc);
        if !used.last.is_some_and(|last| same && used.shown.contains(&last) && (last.slot, last.place) == (now.slot, now.place)) {
            used.turn_to(None);
        }
        used.font = now.font;
        let stays = |pick: &Pick| pick.font == now.font && pick.looks.as_ref().is_none_or(|looks| *looks == now.looks);
        used.on_menus = on_menus;
        if (pressed_at.is_some() && !on_menus) || typed || !used.pick.as_ref().is_some_and(stays) {
            used.pick = None;
        }
        if let Some(pick) = &mut used.pick {
            pick.new = false;
            if now.ran && pick.looks.is_none() {
                pick.looks = Some(now.looks);
            }
        }
        if !now.waits {
            used.shown.clear();
        }
        (used.drawn, used.pressed, used.passed) = (None, false, false);
        used.canvases_before = std::mem::take(&mut used.canvases);
        // A press says itself where the keyboard goes.
        used.asks = if pressed { 0 } else { used.asks.saturating_sub(1) };
        used.opens &= used.asks > 0;
        used.follow(focused, now.slot, &steps, pressed);
        used.over_before = std::mem::take(&mut used.over);
        used.began = match used.began {
            Some(_) if pressed => None,
            Some((at, passes)) if !down => passes.checked_sub(1).map(|passes| (at, passes)),
            began => began,
        };
        if pressed || !down {
            used.before = None;
        }
        // It has the pass after the one it came in to find its trash can.
        let given = used.given.take();
        used.given = given.filter(|given| given.new).map(|given| Given { new: false, ..given });
        (given.is_some_and(|given| !given.new && given.tells), used.asks > 0 || used.turned)
    });
    if goes_on {
        ctx.request_repaint();
    }
    tells
}

/// Where a button of the pointer went down in this pass. A press beside an open menu counts too: it only closes the menu, and
/// the framework takes it out of the input of the window.
fn pressed_at(ctx: &Context) -> Option<Pos2> {
    let press = |event: &Event| if let Event::PointerButton { pos, pressed: true, .. } = event { Some(*pos) } else { None };
    keys::pass_events(ctx).iter().rev().find_map(|(_, event)| press(event))
}

/// Whether `at` is on one of the `titles` of the menu bar, not on something over them, or in a menu that is open under one.
fn on_menu_bar(ctx: &Context, at: Pos2, titles: Option<Rect>) -> bool {
    let ground = || ctx.layer_id_at(at).is_none_or(|layer| layer.order == Order::Background);
    if titles.is_some_and(|titles| titles.contains(at)) && ground() {
        return true;
    }
    overlay::open_popups(ctx).iter().any(|(id, _, shown)| shown.contains(at) && bar::owns_popup(ctx, *id))
}

/// The window drew its menu bar, with the titles in `titles`. Call it in each pass.
pub fn menu_bar(ctx: &Context, titles: Rect) {
    with(ctx, |used| used.titles = Some(titles));
}

/// Whether a button of the pointer went down in this pass in `rect` of the layer of `ui`, not on something over it.
pub fn pressed(ui: &Ui, rect: Rect) -> bool {
    let at = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
    let Some(at) = at.filter(|at| rect.contains(*at)) else { return false };
    let ground = ui.layer_id().order == Order::Background;
    ui.ctx().layer_id_at(at).map_or(ground, |layer| layer == ui.layer_id() || (ground && layer.order == Order::Background))
}

/// Draws `part` with `add`. A press in `rect` makes it the one used last, with nothing picked in it, and so does a key that goes
/// to one of its controls from elsewhere.
pub fn part<R>(ui: &mut Ui, rect: Rect, part: Part, add: impl FnOnce(&mut Ui) -> R) -> R {
    let here = pressed(ui, rect);
    // In a window of its own the part sees presses that the main window does not.
    let anywhere = pressed_at(ui.ctx()).is_some();
    let over = ui.layer_id().order != Order::Background;
    let at = ui.input(|i| i.pointer.interact_pos());
    // A panel in a window of its own has a pointer and a keyboard of its own.
    let main = ui.ctx().viewport_id() == ViewportId::ROOT;
    let (around, walked) = with(ui.ctx(), |used| {
        if over {
            used.over.push(rect);
        }
        let beside = part.name != MIDDLE;
        if beside && !used.shown.contains(&part) {
            used.shown.push(part);
        }
        if anywhere && !(main && used.on_menus) && used.pick.as_ref().is_some_and(|pick| !pick.new) {
            used.pick = None;
        }
        if here && beside && main {
            used.began = at.map(|at| (at, AFTER));
        }
        if here && !used.passed {
            if !used.pressed {
                (used.pressed, used.before) = (true, Some(used.last));
            }
            used.turn_to(beside.then_some(part));
        }
        (used.drawn.replace(part), used.walked && main && beside)
    });
    let out = if walked {
        let ctx = ui.ctx().clone();
        let (out, inside) = focus_in_run(&ctx, || add(ui));
        with(&ctx, |used| {
            // What the panel did meanwhile with the key counts: it may lead back to the canvas.
            if inside.is_some() && used.walked && used.last != Some(part) {
                used.turn_to(Some(part));
            }
        });
        out
    } else {
        add(ui)
    };
    with(ui.ctx(), |used| used.drawn = around);
    out
}

/// The button that is down holds an edge between the parts, although it went down in one of them: whatever was used before
/// stays it, with nothing picked.
pub fn passes(ctx: &Context) {
    with(ctx, |used| {
        used.passed = true;
        if let Some(before) = used.before.take() {
            used.turn_to(before);
        }
    });
}

/// `thing`, which the trash can of the part being drawn takes, was picked in it with a press.
pub fn picks(ctx: &Context, thing: Thing) {
    with(ctx, |used| {
        if let Some(part) = used.drawn.filter(|part| part.name != MIDDLE) {
            used.pick(part, thing);
        }
    });
}

/// A key went along the rows of `part` and picked `thing`.
pub fn walks(ctx: &Context, part: Part, thing: Thing) {
    with(ctx, |used| used.pick(part, thing));
}

/// What was picked in the part being drawn is still on its way to the canvas: the glyph one looks at next is its doing.
pub fn goes(ctx: &Context) {
    with(ctx, |used| {
        if used.draws_last()
            && let Some(pick) = &mut used.pick
        {
            pick.looks = None;
        }
    });
}

/// The middle of the place that has the keys was used, with a key or a command. Its canvas asks for the keyboard.
pub fn middle(ctx: &Context) {
    with(ctx, |used| {
        used.turn_to(None);
        (used.asks, used.walked) = (ASKS, false);
        // From here on a key in those windows goes on from what was done on the canvas.
        used.windows.values_mut().for_each(|there| there.walked = false);
    });
}

/// Whether the keyboard of the main window is on a control that the person went to with keys.
pub fn walked(ctx: &Context) -> bool {
    let focused = ctx.memory(|m| m.focused());
    with(ctx, |used| used.walked && used.focus == focused)
}

/// [`walked`] for the window of a floating panel, the one that runs. Call it in each of its passes, once a panel is drawn.
pub fn walked_there(ctx: &Context) -> bool {
    let (window, pass, focused) = (ctx.viewport_id(), ctx.cumulative_pass_nr(), ctx.memory(|m| m.focused()));
    let (steps, pressed) = (Steps::of(ctx).any, ctx.input(|i| i.pointer.any_pressed()));
    with(ctx, |used| {
        let there = used.windows.entry(window).or_default();
        if steps {
            there.steps = Some(pass);
        }
        let stepped = there.steps.is_some_and(|at| pass.saturating_sub(at) <= 1);
        if pressed {
            there.walked = false;
        } else if there.focus != focused {
            there.walked = focused.is_some() && (stepped || there.walked);
        }
        there.focus = focused;
        there.walked
    })
}

/// A panel opens or closes beside the canvas, by a command or with a press on its icon. That is no use of the panel: while
/// the middle is what was used last, its canvas asks for the keyboard.
pub fn opens(ctx: &Context) {
    with(ctx, |used| (used.asks, used.opens) = (ASKS, true));
    ctx.request_repaint();
}

/// `canvas`, which is drawn in `slot`, reads the keys of its place.
pub fn reads_keys(ctx: &Context, slot: Id, canvas: Id) {
    with(ctx, |used| {
        if !used.canvases.contains(&(slot, canvas)) {
            used.canvases.push((slot, canvas));
        }
    });
}

/// Whether the canvas of `slot`, the slot that has the keys, asks for the keyboard that something else has: the middle was
/// used since, or it is the canvas of the other slot that has it.
pub fn canvas_asks(ctx: &Context, slot: Id) -> bool {
    let Some(focused) = ctx.memory(|m| m.focused()) else { return false };
    let asks = with(ctx, |used| {
        // Whether a field has the keyboard now is known a pass later.
        if used.turned || used.focus != Some(focused) {
            return false;
        }
        let there = used.slot_of(focused);
        if there == Some(slot) {
            if !used.opens {
                used.asks = 0;
            }
            return false;
        }
        !used.walked && (there.is_some() || (used.asks > 0 && used.last.is_none()))
    });
    // What a press leads to has the keyboard at the end of its pass.
    let held = || ctx.input(|i| i.pointer.any_down() || i.pointer.any_pressed());
    asks && !held() && !WindowHost::of(ctx).typing() && !kit::keeps_keys(ctx, focused) && !menu_open(ctx) && !modal_open(ctx)
}

/// Whether Enter ended the typing in a field in this pass, in the window that runs, and not in one of a menu or popover.
pub fn entered(ctx: &Context) -> bool {
    let enter = |event: &Event| matches!(event, Event::Key { key: Key::Enter, pressed: true, .. });
    kit::typing_ended(ctx) && ctx.input(|i| i.raw.events.iter().any(enter)) && !menu_open(ctx)
}

/// Whether Delete is for the middle of `place` in `slot`.
pub fn is_middle(ctx: &Context, slot: Id, place: &'static str) -> bool {
    with(ctx, |used| used.last.is_none_or(|last| (last.slot, last.place) != (slot, place)))
}

/// Whether a menu, a list or a popover is open. A panel that came out of its icon is none, although the framework shows it as
/// one: it stays open while one works on the canvas.
pub fn menu_open(ctx: &Context) -> bool {
    let popups = overlay::open_popups(ctx);
    with(ctx, |used| {
        let is_panel = |shown: Rect| used.over.iter().chain(&used.over_before).any(|part| shown.contains_rect(part.shrink(EDGE)));
        popups.iter().any(|(_, _, shown)| !is_panel(*shown))
    })
}

/// Where the press began that has just ended, when that was on a part beside the middle: not on a dialog or a menu. Once.
pub fn ended(ctx: &Context) -> Option<Pos2> {
    // The keyboard goes where the press leads at the end of the pass it came in, also when the button is up again by then.
    if ctx.input(|i| i.pointer.any_down() || i.pointer.any_pressed()) {
        return None;
    }
    with(ctx, |used| used.began.take()).map(|(at, _)| at)
}

/// The name of the part beside the middle that was used last.
pub fn name(ctx: &Context) -> Option<&'static str> {
    with(ctx, |used| used.last.map(|last| last.name))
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
    with(ctx, |used| used.given = used.last.map(|part| Given { part, new: true, tells }));
    ctx.request_repaint();
}

/// Whether Delete came for the part that is being drawn and `thing`, which it shows as selected, is what was picked there. It
/// is taken then, and nothing is picked any more.
pub fn takes(ui: &Ui, thing: impl FnOnce() -> Thing) -> bool {
    let came = with(ui.ctx(), |used| used.draws_last() && used.pick.is_some() && used.given.map(|given| given.part) == used.last);
    came && takes_own(ui.ctx(), thing())
}

/// [`takes`] for a list that has the keyboard and was given Delete itself.
pub fn takes_own(ctx: &Context, thing: Thing) -> bool {
    with(ctx, |used| {
        let picked = used.draws_last() && used.pick.as_ref().is_some_and(|pick| pick.thing == thing);
        if picked {
            (used.given, used.pick) = (None, None);
        }
        picked
    })
}

#[cfg(test)]
#[path = "used_tests.rs"]
mod tests;
