//! The window of Font Info: it stands over whatever place shows, stays open beside the work, and is a window of the system
//! where there are any. Its content is a value of the first slot like a place ([`super::Info`]), so that its commands
//! and their answers go the same way.

use craft::behavior::edit_history::Step;
use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
use craft::ui::dialog::Dialog;
use craft::ui::runtime::commands::{CommandRef, Commands as _};
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusTarget, Initial};
use egui::{Align, Align2, Key, Layout, Modifiers, Order, Rect, Sense, Ui, Vec2, vec2};

use super::{ID, Info, InfoWords, Where};
use crate::app::GlyphCraftApp;
use crate::dialogs::windows;
use crate::places::frame::{self, Places};
use crate::places::{Press, kit};

/// How large the content is at first, and at least.
const BODY: Vec2 = vec2(640.0, 480.0);
const LEAST: Vec2 = vec2(440.0, 320.0);
/// What the title and the margins add, in points: only for where the window stands at first.
const AROUND: Vec2 = vec2(24.0, 48.0);

/// Whether the window shows, and whether the plain keys and Escape are for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub open: bool,
    pub(in crate::places) front: bool,
}

/// Opens the window at `at`.
pub fn open(places: &mut Places, app: &mut GlyphCraftApp, at: &Where) {
    places.info = Window { open: true, front: true };
    places.panels.front = None;
    places.first.made.entry(ID).or_insert_with(|| Box::new(Info::default()));
    places.with_place(app, false, ID, |made, cx| made.open(&at.value(), cx));
}

/// A key nothing took, while the window is in front: Escape closes it, and the other plain keys are not the place's behind
/// it. `true` when the key was the window's.
pub fn key(places: &mut Places, press: Press) -> bool {
    if !places.info.open || !places.info.front {
        return false;
    }
    if press.mods == Modifiers::NONE && press.key == Key::Escape {
        places.info = Window::default();
        return true;
    }
    !press.mods.command
}

/// After the places of a pass and the opened panels.
pub fn show(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    if !places.info.open {
        return;
    }
    if places.doc.is_none() {
        places.info = Window::default();
        return;
    }
    if windows::waits(ui, "fontInfo") {
        return;
    }
    let pressed = ui.ctx().input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
    let title = Env::of(ui).words::<InfoWords>().title.clone();
    let screen = ui.ctx().content_rect();
    let body = BODY.min(screen.size() - vec2(80.0, 160.0)).max(LEAST);
    let (at, corner) = (screen.center(), Align2::CENTER_CENTER);
    let mut open = true;
    let mut dialog = Dialog::new(title).id_salt("places.info").opened(Bind::bound(&mut open)).modeless().resizable(true);
    dialog = dialog.default_body_size(body).initial_focus(Initial::Keep);
    dialog = windows::panel(ui, "fontInfo", dialog.first_place(at, corner), corner.anchor_size(at, body + AROUND));
    let mut apart = false;
    let shown = dialog.show(ui, |ui, cx| {
        apart |= windows::is_apart(ui);
        content(ui, places, app);
        windows::own_keys(ui, cx);
        // craft keeps Undo from the font behind a dialog. Here it takes back what one typed in the window, once the field
        // with the keyboard has nothing of its own to take back.
        let can = places.doc.as_ref().map_or((false, false), |doc| (doc.can_undo, doc.can_redo));
        while let Some(step) = cx.take_step(can.0, can.1) {
            let id = if step == Step::Undo { "edit.undo" } else { "edit.redo" };
            frame::fire(places, app, CommandRef::new(id));
        }
    });
    if shown.output.closed.is_some() {
        places.info = Window::default();
        return;
    }
    // A menu or list opened from the window stands over it and is still the window's.
    let behind = |at| ui.ctx().layer_id_at(at).is_none_or(|layer| layer.order == Order::Background);
    if apart {
        // The system gives it its keys.
        places.info.front = false;
    } else if pressed.is_some_and(|at| shown.output.response.rect.contains(at)) {
        places.info.front = true;
        places.panels.front = None;
    } else if pressed.is_some_and(behind) || places.panels.front.is_some() {
        places.info.front = false;
    }
    // As in the places, Enter ends the typing: Undo is the font's again.
    if !apart && kit::typing_ended(ui.ctx()) {
        let _ = focus::request(ui.ctx(), FocusTarget::Id(places.active().id.with("canvas")));
    }
}

fn content(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    if ui.is_sizing_pass() {
        ui.allocate_space(LEAST);
        return;
    }
    let mut room = ui.available_rect_before_wrap();
    if !room.height().is_finite() || room.height() > 4.0 * ui.ctx().content_rect().height() {
        room = Rect::from_min_size(room.min, vec2(room.width(), BODY.y));
    }
    places.with_place(app, false, ID, |made, cx| {
        let ground = ui.interact(room, cx.slot.with((cx.place, "ground")), Sense::hover());
        kit::part(ui, room, (cx.slot, cx.place), Layout::top_down(Align::Min), |ui| made.middle(ui, &ground, cx));
    });
    ui.allocate_rect(room, Sense::hover());
}
