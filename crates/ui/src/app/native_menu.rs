//! The menu bar at the top of the Mac's screen.
//!
//! It shows the same tree as the menus drawn in the window (`Catalog::menu`), laid out by craft's
//! `craft::menu::mac_layout` the way Mac apps are: About, Settings, Services, Hide and Quit in the menu named after the
//! app, Minimize, Zoom and Bring All to Front in Window, the system's search in Help. craft's driver
//! (`craft::menu::NativeMenu`) talks to AppKit; this module gives it the tree, the shortcuts and what may run now.
//!
//! | When | What |
//! |---|---|
//! | the window is made ([`install`]) | the bar replaces the one the window toolkit put up |
//! | before each frame ([`poll`]) | a shortcut the bar took goes back to the window as the key it was, so a text field keeps Cmd+C, V, X, A and Z and every other key follows the app's own rules |
//! | the start of `logic` ([`run_clicks`]) | a chosen item is fired as the same row of a drawn menu is |
//! | the end of `logic` ([`sync`]) | titles, greyed rows, check marks and shortcuts follow the app |
//!
//! While no menu is open every item with a shortcut is enabled, since AppKit keeps the key of a greyed item to itself:
//! the key reaches the window, which knows whether its command can run. The greyed rows show as a menu opens.
//!
//! Only shortcuts with Command or Control stand beside the native items (craft's rule); a tool's letter does not. A row
//! runs its Option alternate while Option is held but keeps its own name.
//!
//! Off the Mac [`install`] gives `None` and the menus are drawn in the window. Tests drive the rest with a stand-in for
//! AppKit.

use craft::keymap::Chord;
use craft::menu::{Gate, Item, ItemRole, Layout, LayoutOptions, MenuBar, MenuRole, ModalRules, Node, mac_layout};
use craft::ui::runtime::commands::{CommandRef, FireSource, chord, fire, holder, keymap_generation};
use craft::ui::runtime::windows::WindowHost;
use craft_ext::ui::runtime::keys::drafts;
use egui::Context;

use super::tongue::Tongue;
use super::{APP, GlyphCraftApp};

const ABOUT: &str = "app.about";
const SETTINGS: &str = "app.settings";
const QUIT: &str = "app.quit";

/// What the layouts look for: which menus and which items have a place of their own on the Mac.
fn tagged(bar: &MenuBar) -> MenuBar {
    let mut bar = bar.clone();
    for (title, role) in
        [("File", MenuRole::File), ("Edit", MenuRole::Edit), ("View", MenuRole::View), ("Window", MenuRole::Window), ("Help", MenuRole::Help)]
    {
        bar.tag_menu(title, role);
    }
    for (id, role) in [(ABOUT, ItemRole::About), (SETTINGS, ItemRole::Settings), (QUIT, ItemRole::Quit)] {
        bar.tag_item(&CommandRef::new(id), role);
    }
    bar
}

pub(super) fn each_item(nodes: &mut [Node], change: &mut impl FnMut(&mut Item)) {
    for node in nodes {
        match node {
            Node::Item(item) => change(item),
            Node::Submenu { children, .. } => each_item(children, change),
            _ => {}
        }
    }
}

/// The app's menus as the Mac shows them. The rows of the drawn menus ask the keymap for their shortcut as they are
/// drawn; here each item gets the same one. Settings
/// has the name it has in every Mac app.
pub fn laid_out(menu: &MenuBar, t: &Tongue, ctx: &Context) -> Layout {
    let mut bar = tagged(menu);
    for menu in &mut bar.menus {
        each_item(&mut menu.children, &mut |item| {
            if let Some(keys) = chord(ctx, &item.command) {
                item.shortcut = Some(keys);
            }
            if item.command.id == SETTINGS {
                item.label = t.name("Settings…").into_owned();
            }
        });
    }
    let keys = |keys: &Chord| holder(ctx, keys);
    let label = |english: &'static str| t.name(english).into_owned();
    mac_layout(&bar, &LayoutOptions::new(APP.name).keys(&keys).label(&label))
}

/// Puts the menu bar up on the Mac. Call it once, as the window is made; elsewhere it does nothing.
pub fn install(app: &mut GlyphCraftApp, ctx: &Context) {
    // The Window menu lists the open fonts itself; AppKit would add the one window that holds them.
    let options = craft::menu::mac::MacOptions::default().window_list(false).update_while_open(true);
    app.native_menu = craft::menu::mac::install_with(ctx, &laid_out(app.catalog.drawn_menu(), &app.tongue, ctx).bar, options);
    if let Some(native) = &mut app.native_menu {
        native.set_modal_rules(ModalRules::default().in_dialogs([crate::dialogs::windows::CLOSE]));
        app.window = Some(ctx.clone());
        if app.places.is_some() {
            // The window was made for a row of menus of its own.
            app.dress(true);
        }
    } else if cfg!(target_os = "macos") {
        log::warn!("the menu bar could not be put up; the menus are drawn in the window");
    }
}

/// Before a frame's input is read: the shortcuts the bar took since the last frame go to the window as key presses.
pub fn poll(app: &mut GlyphCraftApp) {
    if let (Some(native), Some(ctx)) = (app.native_menu.as_mut(), app.window.as_ref()) {
        native.poll(ctx);
    }
}

/// What may run from the bar now.
fn gate(app: &GlyphCraftApp, ctx: &Context) -> Gate {
    let shortcuts = &app.view.settings.shortcuts;
    Gate::default()
        .modal(app.dialogs.modal || app.picks.waiting())
        .recording_shortcut(shortcuts.open && shortcuts.recording)
        .text_editing(WindowHost::of(ctx).typing())
}

/// Fires the items chosen since the last frame, and brings what the rows say up to date as a menu opens.
pub fn run_clicks(app: &mut GlyphCraftApp, ctx: &Context) {
    if app.native_menu.is_none() {
        return;
    }
    let gate = gate(app, ctx);
    let Some(native) = app.native_menu.as_mut() else { return };
    native.set_gate(gate);
    let opened = native.take_opened();
    let mut clicks = std::mem::take(&mut app.control.menu_waits);
    clicks.extend(native.take_clicks(ctx));
    if opened {
        // The rows must speak of the letter the window with places shows.
        crate::places::frame::outside_command(app);
    }
    let for_text = clicks.iter().all(|command| super::clipboard::is_for_text(&command.id));
    if !clicks.is_empty() && !(for_text && WindowHost::of(ctx).typing()) && (drafts::stand(ctx) || drafts::entering(ctx)) {
        // What an agent typed is entered first, or the command would enter it as the person's.
        drafts::enter(ctx);
        app.control.menu_waits = clicks;
        return;
    }
    if !clicks.is_empty() {
        // The keys of an item never reach the window: what is typed after them waits for the field it may open.
        craft_ext::ui::runtime::keys::gate::moved(ctx);
        craft_ext::ui::runtime::keys::gate::acted(ctx);
        app.control.chosen = clicks.clone();
        if WindowHost::of(ctx).typing() && clicks.iter().any(|command| !super::clipboard::is_for_text(&command.id)) {
            crate::places::kit::field::enter_typed(ctx);
        }
    }
    for command in clicks {
        // Refused when the command cannot run now, as a greyed row of a drawn menu is.
        fire(ctx, command, FireSource::Menu);
    }
}

/// Brings the bar in step with the app's menus. They are laid out again only when they or the shortcuts changed.
pub fn sync(app: &mut GlyphCraftApp, ctx: &Context) {
    if app.native_menu.is_none() {
        return;
    }
    let gate = gate(app, ctx);
    let Some(native) = app.native_menu.as_mut() else { return };
    native.set_gate(gate);
    let (menu, tongue) = (app.catalog.drawn_menu(), &app.tongue);
    for clash in native.sync_with(&(app.catalog.menu.revision(), tongue.generation(), keymap_generation(ctx)), || laid_out(menu, tongue, ctx)) {
        log::info!("menu bar: {} is the Mac's {} and the app's {}; {}", clash.shortcut.portable(), clash.system, clash.command.id, clash.resolution);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[path = "native_menu_tests.rs"]
mod tests;
