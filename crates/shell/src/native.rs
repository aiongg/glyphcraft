//! The menu bar at the top of a Mac's screen: the same menus, laid out by craft the way Mac apps are. Elsewhere there is
//! none, and the menus stand in the window.

use craft::keymap::Chord;
use craft::menu::{Gate, Layout, LayoutOptions, MenuBar, NativeMenu, Node, mac_layout};
use craft::ui::runtime::commands::{chord, holder, keymap_generation};
use craft::ui::runtime::windows::WindowHost;
use egui::Context;

use crate::app::App;

fn with_keys(nodes: &mut [Node], ctx: &Context) {
    for node in nodes {
        match node {
            Node::Item(item) => item.shortcut = chord(ctx, &item.command),
            Node::Submenu { children, .. } => with_keys(children, ctx),
            _ => {}
        }
    }
}

fn laid_out(menu: &MenuBar, ctx: &Context) -> Layout {
    let mut bar = menu.clone();
    for menu in &mut bar.menus {
        with_keys(&mut menu.children, ctx);
    }
    let keys = |keys: &Chord| holder(ctx, keys);
    mac_layout(&bar, &LayoutOptions::new("GlyphCraft").keys(&keys))
}

/// Puts the menu bar up as the window is made.
pub fn install(menu: &MenuBar, ctx: &Context) -> Option<NativeMenu> {
    let options = craft::menu::mac::MacOptions::default().window_list(false).update_while_open(true);
    craft::menu::mac::install_with(ctx, &laid_out(menu, ctx).bar, options)
}

/// Runs the rows chosen since the last frame, then brings the bar in step with the menus.
pub fn update(app: &mut App, ctx: &Context) {
    let Some(native) = &mut app.native else { return };
    native.set_gate(Gate::default().text_editing(WindowHost::of(ctx).typing()));
    let _ = native.take_opened();
    let clicks = native.take_clicks(ctx);
    let menu = &app.window.menu;
    native.sync_with(&(app.window.id, menu.revision(), keymap_generation(ctx)), || laid_out(menu, ctx));
    for command in clicks {
        app.run_row(&command.id);
    }
}
