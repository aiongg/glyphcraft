//! Dialogs and panels in windows of the operating system, which leave the app's own window.
//!
//! | What | Function | On first opening | Between openings |
//! |---|---|---|---|
//! | a form or another dialog that is answered first | [`form`], [`dialog`] | over the middle of the main window, at the size of its content | its place |
//! | a dialog around a long list | [`listing`] | over the middle of the main window, at the size the caller says | its place and size |
//! | a question with a few buttons | [`question`] | as a form, at a fixed size | nothing: it comes up over the font each time |
//! | a dialog one works beside | [`tool`] | over the main window, at the size of its content | its place and size |
//! | the same around a long list | [`tool_listing`] | over the main window, at the size the caller says | its place and size |
//! | a panel of the window with places | [`panel`] | where the caller says | its place and size |
//!
//! In a browser, in full screen and in a maximised window under Wayland [`WindowHost::opens_windows`] says no: each
//! function then gives the dialog back as it was, and it stands inside the main window.
//!
//! Tool windows and panels stand above the main window while the app is active, and the font can be worked on beside
//! them. While the search of the main window is open they are out of its way ([`waits`]). Their undo and the other
//! shortcuts of the app reach the font as from the main window. Close and Close Tab are the exception: they close the
//! window that has the keyboard ([`closes_window`]).
//!
//! A window that opens, or takes the size of its content just after, stands wholly on its screen ([`keep_on_screen`]).
//! Afterwards the person may push it over the edge. A window at the size of its content grows with it, when the body says how
//! much there is ([`fits`]).
//!
//! What opens in such a window has all of it for itself, however low it is ([`own_room`]).
//!
//! A window one works beside opens once the menu it was chosen from, or a question over the main window, has faded
//! ([`waits`]). The window that had the keyboard when a question came up has it again after the question
//! ([`note_question`]).
//!
//! What is typed from the command that opens a window until the window has the keyboard is for its field, and never for
//! what is behind it (`craft_ext`, `keys::gate`).
//!
//! Places are kept where the main window's is (`window.json`, handed over by [`keep_places`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use craft::behavior::placement::Placement;
use craft::host::target::WindowState;
use craft::ui::contract::overlay::PopupRegion;
use craft::ui::contract::{BodyCx, SaveKey};
use craft::ui::dialog::Dialog;
use craft::ui::runtime::commands::{CommandRef, FireSource};
use craft::ui::runtime::env::{Env, WindowKey, with_values};
use craft::ui::runtime::focus;
use craft::ui::runtime::keys;
use craft::ui::runtime::overlay;
use craft::ui::runtime::windows::{WindowAction, WindowHost};
use craft::ui::shell::WindowDialogs;
use craft::window::restore::Store;
use craft_ext::ui::runtime::keys::gate::opens_window;
use egui::{Context, Event, Id, Key, Modifiers, Rect, Ui, Vec2, ViewportId, vec2};

use crate::app::GlyphCraftApp;
use crate::places::frame::search;

/// The command that closes the font, and with a dialog or a panel in front that window.
pub const CLOSE: &str = "file.close";
const CLOSE_TAB: &str = "view.closeTab";

/// The least a panel's window may be made, in points.
const PANEL_MIN: Vec2 = vec2(200.0, 140.0);
/// The least the window of a list may be made, in points.
const LISTING_MIN: Vec2 = vec2(360.0, 280.0);
/// The least size of a dialog whose list takes what its texts leave ([`filled_listing`]): below it, no row of the list may show.
const FILLED_LISTING_MIN: Vec2 = vec2(360.0, 340.0);
/// Where a tool window's corner stands in the main window at first, as shares of its width and height.
const TOOL_CORNER: Vec2 = vec2(0.24, 0.16);

/// How long after it opened a window is moved onto the screen when it grows, in seconds.
const SETTLES: f64 = 1.5;

/// How long after it opened a window is looked at once for whether it is high enough, in seconds: by then it has the size it
/// asked for.
const LOOKS: f64 = 0.15;
/// The most a window that opened is made higher then, in points. craft measures some rows a little too low before they show;
/// a body that lacks more than this is longer than the screen and scrolls.
const SLIP: f32 = 48.0;

/// The longest a window waits for a menu to fade, in seconds.
const FADES: f64 = 0.5;
/// How long after a question the window that had the keyboard before it is looked for, and how long after it first had
/// the keyboard it is given it again, in seconds. craft hands the keyboard back to the main window up to 0.5 s after it
/// shows a window again.
const RETURNS: f64 = 1.0;
/// How long the main window has the keyboard before it is taken from it again, in seconds: a press that gave it the keyboard
/// has arrived by then.
const RESTS: f64 = 0.1;

type Places = Arc<Mutex<Store>>;

/// Keeps the windows' places in `store`, the one the main window's is in. Call it once, as the window is made.
pub fn keep_places(ctx: &Context, store: Places) {
    ctx.data_mut(|data| data.insert_temp(Id::unique("glyphcraft.windowPlaces"), store));
}

fn places(ctx: &Context) -> Option<Places> {
    ctx.data(|data| data.get_temp(Id::unique("glyphcraft.windowPlaces")))
}

/// Whether a dialog shown in `ui` gets a window of its own.
fn opens(ui: &Ui) -> bool {
    WindowHost::of(ui.ctx()).opens_windows()
}

/// What [`dialog`] does, for the forms that take it with `shaped`.
pub fn form<'a>(ui: &Ui, name: &str) -> Box<dyn FnOnce(Dialog<'a>) -> Dialog<'a> + 'a> {
    if !opens(ui) {
        return Box::new(|dialog| dialog);
    }
    let key = prepare(ui.ctx(), name, None, false);
    Box::new(move |dialog| dialog.resizable(true).remember(key).viewport())
}

/// `dialog`, which is answered before the work goes on, in a window of its own that one can enlarge. `name` is what
/// its place is kept under.
pub fn dialog<'a>(ui: &Ui, name: &str, dialog: Dialog<'a>) -> Dialog<'a> {
    form(ui, name)(dialog)
}

/// A dialog around a list of any length, which is answered before the work goes on: it opens at `size`, inside the main
/// window too, and one can enlarge it.
pub fn listing<'a>(ui: &Ui, name: &str, size: Vec2) -> Box<dyn FnOnce(Dialog<'a>) -> Dialog<'a> + 'a> {
    let sized = move |dialog: Dialog<'a>| dialog.resizable(true).overlay(move |overlay| overlay.size(size).min_size(LISTING_MIN));
    if !opens(ui) {
        return Box::new(sized);
    }
    let key = prepare(ui.ctx(), name, None, true);
    Box::new(move |dialog| sized(dialog).remember(key).viewport())
}

/// [`listing`] for a dialog with a `collection_body`, whose list takes what the texts above it leave: they need room too.
pub fn filled_listing<'a>(ui: &Ui, name: &str, size: Vec2) -> Box<dyn FnOnce(Dialog<'a>) -> Dialog<'a> + 'a> {
    let listing = listing(ui, name, size);
    Box::new(move |dialog| listing(dialog).overlay(|overlay| overlay.min_size(FILLED_LISTING_MIN)))
}

/// A short question in a window of its own.
pub fn question<'a>(ui: &Ui) -> Box<dyn FnOnce(Dialog<'a>) -> Dialog<'a> + 'a> {
    let own = opens(ui);
    Box::new(move |dialog| if own { dialog.viewport() } else { dialog })
}

/// The modeless `dialog` in a window of its own that stands above the main one.
pub fn tool<'a>(ui: &Ui, name: &str, dialog: Dialog<'a>) -> Dialog<'a> {
    if !opens(ui) {
        return dialog;
    }
    // Its content gives the size, which is not known yet; only the corner counts.
    beside(ui, name, dialog, Vec2::splat(1.0))
}

/// [`tool`] for a dialog around a list of any length: it opens at `size`, inside the main window too, and its texts wrap
/// there instead of making it wider.
pub fn tool_listing<'a>(ui: &Ui, name: &str, dialog: Dialog<'a>, size: Vec2) -> Dialog<'a> {
    let sized = dialog.resizable(true).overlay(|overlay| overlay.size(size).min_size(LISTING_MIN));
    if opens(ui) { beside(ui, name, sized, size) } else { sized }
}

/// `dialog` in a window that stands at [`TOOL_CORNER`] at first, `size` large.
fn beside<'a>(ui: &Ui, name: &str, dialog: Dialog<'a>, size: Vec2) -> Dialog<'a> {
    let main = ui.ctx().content_rect();
    let first = Rect::from_min_size(main.min + main.size() * TOOL_CORNER, size);
    let key = prepare(ui.ctx(), name, Some(first), true);
    dialog.resizable(true).escape_leaves_fields(true).remember(key).viewport()
}

/// The modeless `dialog` of a panel in a window of its own, at first at `first`, in points of the main window.
pub fn panel<'a>(ui: &Ui, name: &str, dialog: Dialog<'a>, first: Rect) -> Dialog<'a> {
    if !opens(ui) {
        return dialog;
    }
    let key = prepare(ui.ctx(), name, Some(first), true);
    dialog.resizable(true).escape_leaves_fields(true).overlay(|overlay| overlay.size(first.size()).min_size(PANEL_MIN)).remember(key).viewport()
}

/// The key the place of the window `name` is kept under, for a craft window that opens by itself; `None` where it stays
/// inside the main window.
pub fn place_key(ui: &Ui, name: &str) -> Option<SaveKey> {
    opens(ui).then(|| prepare(ui.ctx(), name, None, true))
}

/// The key of the window `name`. As the window opens, what is kept under it is made ready: `first` stands in for a
/// place nothing is known of, and a window that takes its size from its content each time forgets the last one.
fn prepare(ctx: &Context, name: &str, first: Option<Rect>, keeps_size: bool) -> SaveKey {
    let key = SaveKey::named(format!("glyphcraft.{name}"));
    ctx.data_mut(|data| data.insert_temp(prepared(), key.as_str().to_string()));
    if !is_opening(ctx, name) {
        return key;
    }
    opens_window(ctx);
    let Some(store) = places(ctx) else { return key };
    let first = first.and_then(|rect| placement(ctx, rect));
    let mut store = store.lock().unwrap_or_else(PoisonError::into_inner);
    let ready = match store.get(key.as_str()) {
        // craft never opens a window smaller than its content.
        Some(mut kept) if !keeps_size => {
            kept.normal.size = [1.0; 2];
            kept.maximized = false;
            Some(kept)
        }
        Some(_) => None,
        None => first,
    };
    if let Some(ready) = ready {
        store.set(key.as_str(), &ready);
    }
    key
}

/// Where the key [`prepare`] gave last is kept: its window's body runs right after.
fn prepared() -> Id {
    Id::unique("glyphcraft.windowPrepared")
}

/// The keys of the windows whose bodies called [`note_key`].
type Keys = HashMap<ViewportId, String>;

fn keys_of_windows() -> Id {
    Id::unique("glyphcraft.windowKeys")
}

/// Notes under which key the place of the window around `ui` is kept. craft sends a window one works beside back to its
/// kept place in every frame, so [`keep_on_screen`] has to move both. Call it in the body of such a window.
pub fn note_key(ui: &Ui) {
    if !is_apart(ui) {
        return;
    }
    let window = ui.ctx().viewport_id();
    ui.ctx().data_mut(|data| {
        if let Some(key) = data.get_temp::<String>(prepared()) {
            data.get_temp_mut_or_default::<Keys>(keys_of_windows()).insert(window, key);
        }
    });
}

/// Moves the kept place of `window` to `to`, in points of that window.
fn move_kept(ctx: &Context, window: ViewportId, to: Rect) {
    let key = ctx.data(|data| data.get_temp::<Keys>(keys_of_windows())).and_then(|mut keys| keys.remove(&window));
    let (Some(key), Some(store)) = (key, places(ctx)) else { return };
    let mut store = store.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(mut kept) = store.get(key.as_str()) else { return };
    let zoom = ctx.zoom_factor().max(f32::EPSILON);
    let at = to.min * zoom;
    kept.normal.size = (to.size() * zoom).into();
    kept.normal.pos = at.into();
    kept.position_px = Some([(at.x * kept.scale).round() as i32, (at.y * kept.scale).round() as i32]);
    store.set(key.as_str(), &kept);
}

/// The frame in which the window `name` showed last.
fn shown_in(name: &str) -> Id {
    Id::unique(("glyphcraft.windowShown", name))
}

/// Whether the window `name` did not show in the frame before this one.
fn is_away(ctx: &Context, name: &str) -> bool {
    let last = ctx.data(|data| data.get_temp::<u64>(shown_in(name)));
    last.is_none_or(|last| last.saturating_add(1) < ctx.cumulative_frame_nr())
}

/// [`is_away`], of a window that shows in this frame.
fn is_opening(ctx: &Context, name: &str) -> bool {
    let away = is_away(ctx, name);
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| data.insert_temp(shown_in(name), frame));
    away
}

/// `rect`, in points of the main window, as the record of a window on the desktop. `None` where the platform does not say
/// where the main window is.
fn placement(ctx: &Context, rect: Rect) -> Option<Placement> {
    let host = WindowHost::of(ctx);
    if !host.positions_reported() {
        return None;
    }
    let main = host.facts(ViewportId::ROOT)?;
    // Points are at the zoom of the interface, the record's at zoom 1.
    let zoom = ctx.zoom_factor().max(f32::EPSILON);
    let scale = main.scale?;
    let at = (main.inner.min + rect.min.to_vec2()) * zoom;
    let mut place = Placement::new((rect.size() * zoom).into(), scale);
    place.zoom = zoom;
    place.normal.pos = at.into();
    place.position_px = Some([(at.x * scale).round() as i32, (at.y * scale).round() as i32]);
    place.monitor = host.monitor_of(ViewportId::ROOT).map(|monitor| monitor.key);
    Some(place)
}

/// Whether the body of `ui` runs in a window of its own.
pub fn is_apart(ui: &Ui) -> bool {
    ui.ctx().viewport_id() != ViewportId::ROOT
}

/// Draws `add` so that the lists, menus and popovers it opens have the whole window `ui` is in. craft keeps them under the
/// bars of the main window, and in the body of another window it still keeps them below that line, in points of the
/// other window: a low one would be left with a strip at its foot.
pub fn own_room<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    if !is_apart(ui) || Env::of(ui).get::<PopupRegion>().0.is_none() {
        return add(ui);
    }
    let whole = PopupRegion::new(None);
    with_values(
        ui,
        |values| {
            values.set(whole);
        },
        add,
    )
}

/// The keys in the window of a dialog one works beside, and [`note_key`]. Call it after the body. Escape in a text field
/// leaves the field, and any other one closes the window: craft does neither in a dialog without buttons. The keys of the
/// search and of Undo and Redo go to the main window ([`passed_on`]) unless something here took them.
pub fn own_keys(ui: &Ui, cx: &mut BodyCx<'_>) {
    if !is_apart(ui) || ui.is_sizing_pass() {
        return;
    }
    note_key(ui);
    let ctx = ui.ctx();
    let left = keys::unclaimed_events(ctx);
    escape_closes(ui, cx, &left);
    let steps = |key: Key, mods: Modifiers| key == Key::Z && mods.command && !mods.alt;
    let main = |key: Key, mods: Modifiers| search::is_key(key, mods) || steps(key, mods);
    let mains = |event: &Event| matches!(event, Event::Key { key, pressed: true, modifiers, .. } if main(*key, *modifiers));
    let passed: Vec<Event> = left.into_iter().filter(mains).collect();
    if !passed.is_empty() {
        let pass = ctx.cumulative_pass_nr_for(ViewportId::ROOT);
        ctx.data_mut(|data| data.insert_temp(passed_keys(), (pass, passed)));
        ctx.request_repaint_of(ViewportId::ROOT);
    }
}

/// Escape for a dialog of the dialog stack that is built of the kit's widgets: none of them is a stop of craft's, so the
/// keyboard stays on what had it under the dialog, and craft's Escape does not reach it. Call it after the body.
pub fn kit_escape(ui: &Ui, cx: &mut BodyCx<'_>) {
    if !ui.is_sizing_pass() {
        escape_closes(ui, cx, &keys::unclaimed_events(ui.ctx()));
    }
}

/// Closes the dialog on an Escape that nothing took, `left` being the events nothing claimed. In a text field it leaves
/// the field instead. While the pointer is down, Escape is the drag's.
fn escape_closes(ui: &Ui, cx: &mut BodyCx<'_>, left: &[Event]) {
    let ctx = ui.ctx();
    if ctx.input(|input| input.pointer.any_down()) {
        return;
    }
    let escape = |event: &Event| matches!(event, Event::Key { key: Key::Escape, pressed: true, repeat: false, modifiers, .. } if *modifiers == Modifiers::NONE);
    let host = WindowHost::of(ctx);
    if host.typing() && host.key_window() == ctx.viewport_id() {
        if !keys::escape_places(ctx).is_empty() {
            focus::release_keyboard(ctx);
        }
    } else if keys::with_window_intents(ctx, false, |window| window.take(keys::Intent::Cancel)) || left.iter().any(escape) {
        // craft gives an Escape to the window, and leaves it among the events only while a canvas or a widget of egui has
        // the keyboard.
        cx.request_close();
    }
}

fn passed_keys() -> Id {
    Id::unique("glyphcraft.windowPassedKeys")
}

/// The keys pressed just now in a window one works beside that are for the main window. Each is given once.
pub fn passed_on(ctx: &Context) -> Vec<Event> {
    let (at, keys) = ctx.data_mut(|data| data.remove_temp::<(u64, Vec<Event>)>(passed_keys())).unwrap_or_default();
    // The window with panels takes none.
    if ctx.cumulative_pass_nr_for(ViewportId::ROOT).saturating_sub(at) <= 1 { keys } else { Vec::new() }
}

fn search_pass() -> Id {
    Id::unique("glyphcraft.searchShows")
}

/// Notes that the search of the main window shows in this pass. Call it before the dialogs.
pub fn note_search(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(search_pass(), pass));
}

fn popups() -> Id {
    Id::unique("glyphcraft.popups")
}

/// What had the keyboard while no question was open.
#[derive(Clone, Copy)]
struct Before {
    window: ViewportId,
    /// The question that is open or fades, and since when it is answered.
    question: Option<Id>,
    answered: Option<f64>,
    /// When `window` first had the keyboard after the question, or was given it.
    given: Option<f64>,
    /// Since when the main window has the keyboard, counted from the last time `window` was given it.
    main_since: Option<f64>,
}

/// Gives the keyboard back to the window that had it when a question, or another dialog that is answered first, came up over the
/// main one. craft hides the windows one works beside meanwhile. When it shows one again it gives the keyboard to the window
/// that has it at that moment, the main one, as soon as the shown window reports it. So the window is given it again
/// until that is over ([`RETURNS`]). A press in the main window leaves the keyboard there. Who goes to it in that time in
/// another way, with F6, Alt+Tab or a press on its title bar, is not told from craft and comes back to the window.
/// Returns the open question.
fn note_question(ctx: &Context) -> Option<Id> {
    let id = Id::unique("glyphcraft.keyboardBefore");
    let host = WindowHost::of(ctx);
    let open = if overlay::any_open(ctx, overlay::OpenFilter::AnyModal) { overlay::top(ctx) } else { None };
    let now = Before { window: host.key_window(), question: None, answered: None, given: None, main_since: None };
    let mut before = ctx.data(|data| data.get_temp::<Before>(id)).unwrap_or(now);
    if open.is_some() {
        before = Before { window: before.window, question: open, ..now };
    } else if let Some(question) = before.question {
        let (time, pressed) = ctx.input(|i| (i.time, i.pointer.any_pressed()));
        let since = before.given.unwrap_or(*before.answered.get_or_insert(time));
        if before.window == ViewportId::ROOT || pressed || time - since > RETURNS {
            before = now;
        } else if overlay::entry(ctx, question).is_none() && host.is_open(before.window) {
            if host.key_window() == ViewportId::ROOT && host.any_focused() {
                let rested = time - *before.main_since.get_or_insert(time) >= RESTS;
                // Wayland lets no app take the keyboard: each try asks for the person's attention there.
                if before.given.is_none() || (rested && host.positions_reported()) {
                    host.act(before.window, WindowAction::Focus);
                    before.given.get_or_insert(time);
                    before.main_since = Some(time);
                }
            } else {
                before.main_since = None;
                if host.key_window() == before.window {
                    before.given.get_or_insert(time);
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(RESTS));
        } else {
            ctx.request_repaint();
        }
    } else {
        before = now;
    }
    ctx.data_mut(|data| data.insert_temp(id, before));
    open
}

/// Notes the menus, lists, popovers and questions of the main window that are open or fading, and gives the keyboard back after
/// a question. Call it once in a pass of that window, before the dialogs.
pub fn note_popups(ctx: &Context) {
    let question = note_question(ctx);
    let mut noted: Vec<Id> = ctx.data(|data| data.get_temp(popups())).unwrap_or_default();
    noted.retain(|id| overlay::entry(ctx, *id).is_some());
    for id in overlay::open_popups(ctx).into_iter().map(|(id, ..)| id).chain(question) {
        if !noted.contains(&id) {
            noted.push(id);
        }
    }
    ctx.data_mut(|data| data.insert_temp(popups(), noted));
}

/// Whether the window `name`, which one works beside, is not shown in this pass, though it stays open: while the search is
/// open, over which it would lie, and as it opens until the menu it was chosen from, or a question, has faded. craft lifts
/// what fades under a new window into a window of its own and then gives the main window the keyboard, which the new one had.
pub fn waits(ui: &Ui, name: &str) -> bool {
    let ctx = ui.ctx();
    if !opens(ui) {
        return false;
    }
    if ctx.data(|data| data.get_temp::<u64>(search_pass())) == Some(ctx.cumulative_pass_nr()) {
        return true;
    }
    is_away(ctx, name) && waits_for_menu(ctx, name)
}

/// The part of [`waits`] about menus. In the first frame a menu that closes still counts as open, so any that is open is
/// waited for; after it only what fades, for a panel out of its icon stays open.
fn waits_for_menu(ctx: &Context, name: &str) -> bool {
    let id = Id::unique(("glyphcraft.windowWaits", name));
    let (now, frame) = (ctx.input(|i| i.time), ctx.cumulative_frame_nr());
    // Since when it waits, the frame that began in, and the last one.
    let since = ctx.data(|data| data.get_temp::<(f64, u64, u64)>(id)).filter(|(.., last)| last.saturating_add(1) >= frame);
    let (began, first, _) = since.unwrap_or((now, frame, frame));
    let noted: Vec<Id> = ctx.data(|data| data.get_temp(popups())).unwrap_or_default();
    let counts = |popup: &Id| overlay::entry(ctx, *popup).is_some_and(|entry| first == frame || entry.exiting);
    if now - began > FADES || !noted.iter().any(counts) {
        return false;
    }
    if since.is_none() {
        // What is typed from now on is for the window.
        opens_window(ctx);
    }
    ctx.data_mut(|data| data.insert_temp(id, (began, first, frame)));
    ctx.request_repaint();
    true
}

/// Whether `command` is Close or Close Tab.
pub fn is_close(command: &CommandRef) -> bool {
    command.id == CLOSE || command.id == CLOSE_TAB
}

/// Close or Close Tab was chosen or pressed. It is for the window that has the keyboard, when that is not the main one.
/// While a dialog inside the main window waits for an answer it does nothing. `true` when the font stays open.
pub fn closes_window(app: &GlyphCraftApp, command: &CommandRef, source: FireSource) -> bool {
    if !is_close(command) {
        return false;
    }
    if let Some(ctx) = app.window.as_ref().filter(|_| matches!(source, FireSource::Key | FireSource::Menu)) {
        let host = WindowHost::of(ctx);
        let window = host.key_window();
        if window != ViewportId::ROOT {
            host.act(window, WindowAction::Close);
            return true;
        }
    }
    app.dialogs.modal
}

/// What the body of a window holds, in points.
#[derive(Clone, Copy)]
struct Content {
    height: f32,
    /// How much of the height does not show.
    hidden: f32,
}

type Contents = HashMap<ViewportId, Content>;

fn contents() -> Id {
    Id::unique("glyphcraft.windowContents")
}

/// Call it at the end of the body of a [`form`] or [`dialog`] whose content gets more while it is open, such as rows one
/// adds: its window grows then ([`keep_on_screen`]). craft measures the content of an open window in the room the window
/// has, and says nothing of what it lacks.
pub fn fits(ui: &Ui, cx: &BodyCx<'_>) {
    fits_with(ui, cx, 0.0);
}

/// [`fits`] for a body that scrolls a part of itself, of which `lacks` points do not show.
pub fn fits_with(ui: &Ui, cx: &BodyCx<'_>, lacks: f32) {
    if !is_apart(ui) || ui.is_sizing_pass() {
        return;
    }
    let height = ui.min_rect().height() + lacks;
    let content = Content { height, hidden: (height - cx.rect.height()).max(0.0) };
    let window = ui.ctx().viewport_id();
    ui.ctx().data_mut(|data| data.get_temp_mut_or_default::<Contents>(contents()).insert(window, content));
}

/// A window beside the main one, as it was last looked at.
#[derive(Clone, Copy)]
struct Seen {
    /// When it opened, or grew.
    since: f64,
    size: Vec2,
    /// The height of its content.
    content: f32,
    /// Whether it was looked at after it opened ([`LOOKS`]).
    looked: bool,
}

type Windows = HashMap<ViewportId, Seen>;

/// After the main window's pass: enlarges the windows whose content needs more room than they have, and brings those that
/// just opened or grew wholly onto their screen, so that the cross of each is in reach. Nothing is known of the size of
/// a window's content before it shows, and craft leaves an open window at its size when the content grows ([`fits`]).
pub fn keep_on_screen(ctx: &Context) {
    let host = WindowHost::of(ctx);
    let positions = host.positions_reported();
    let id = Id::unique("glyphcraft.windowsOpened");
    let last: Windows = ctx.data(|data| data.get_temp(id)).unwrap_or_default();
    let (now, open) = ctx.input(|i| (i.time, i.raw.viewports.keys().copied().filter(|id| *id != ViewportId::ROOT).collect::<Vec<_>>()));
    let mut seen = Windows::new();
    let held: Contents = ctx.data_mut(|data| data.remove_temp(contents())).unwrap_or_default();
    for window in open {
        let Some(facts) = host.facts(window) else { continue };
        let outer = facts.outer.unwrap_or(facts.inner);
        let content = held.get(&window).copied();
        let height = content.map(|content| content.height);
        let before = last.get(&window).copied().unwrap_or(Seen { since: now, size: Vec2::ZERO, content: height.unwrap_or(0.0), looked: false });
        let content = content.unwrap_or(Content { height: before.content, hidden: 0.0 });
        // Once for each time the content grows: a window that got less room than it needs keeps what it got.
        let looks = !before.looked && now - before.since >= LOOKS;
        if !before.looked && !looks {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(LOOKS));
        }
        let opened_low = looks && content.hidden <= SLIP;
        let grows = (opened_low || content.height > before.content + 0.5) && content.hidden > 0.5;
        let missing = vec2(0.0, if grows { content.hidden.ceil() } else { 0.0 });
        let since = if grows { now } else { before.since };
        seen.insert(window, Seen { since, size: outer.size(), content: content.height, looked: before.looked || looks });
        if facts.state != WindowState::Normal || !(grows || (now - since <= SETTLES && before.size != outer.size())) {
            continue;
        }
        if !positions {
            if grows {
                host.act(window, WindowAction::SetInnerSize(facts.inner.size() + missing));
            }
            continue;
        }
        let outer = Rect::from_min_size(outer.min, outer.size() + missing);
        let screen = host.monitor_of(window).or_else(|| host.monitor_of(ViewportId::ROOT)).zip(facts.scale);
        let moved = screen.and_then(|(screen, scale)| onto(outer, screen.work_points_at(scale)));
        if let Some(to) = moved.or(grows.then_some(outer)) {
            host.set_outer(window, to);
            move_kept(ctx, window, to);
        }
    }
    ctx.data_mut(|data| data.insert_temp(id, seen));
}

/// Where a window at `outer` goes to stand wholly on `screen`, no larger than it; `None` when it does already.
fn onto(outer: Rect, screen: Rect) -> Option<Rect> {
    if screen.expand(1.0).contains_rect(outer) {
        return None;
    }
    let size = outer.size().min(screen.size());
    Some(Rect::from_min_size(outer.min.clamp(screen.min, screen.max - size), size))
}

/// After the main window's pass: notes whether a dialog waits for an answer, in whichever window it stands.
pub fn note_modal(ctx: &Context) -> bool {
    let waits = inside(ctx) || WindowDialogs::of(ctx, &WindowKey::main()).with(|host| host.shows_modal());
    ctx.data_mut(|data| data.insert_temp(Id::unique("glyphcraft.dialogWaits"), waits));
    waits
}

/// Whether a dialog waits for an answer, in whichever window it stands: the keys and the pointer are not the font's.
pub fn modal_open(ctx: &Context) -> bool {
    inside(ctx) || ctx.data(|data| data.get_temp(Id::unique("glyphcraft.dialogWaits"))).unwrap_or(false)
}

fn inside(ctx: &Context) -> bool {
    ctx.memory(|memory| memory.top_modal_layer().is_some())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
#[path = "windows_tests.rs"]
mod tests;
