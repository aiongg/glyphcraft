//! Where the pointer is while files are dragged over the window. winit's file drops carry no position and the window
//! gets no pointer events during a drag of the system, so it is asked for here.
//!
//! Windows and X11: the pointer on the screen, less where the window's content starts. macOS: the pointer in the
//! frontmost window of the app under it. Elsewhere (Wayland, web): no place.
//!
//! Adapted from PhotoCraft (apps/photocraft/src/cursor.rs), MIT OR Apache-2.0.

use egui::Pos2;

/// The pointer in the points of the current window, where the system tells it.
pub fn pointer(ctx: &egui::Context) -> Option<Pos2> {
    system::pointer(ctx)
}

/// A place on the screen in pixels, in the points of the window whose content starts at the point `start`.
#[cfg(any(target_os = "linux", target_os = "windows"))]
fn in_window(ctx: &egui::Context, (x, y): (f32, f32)) -> Option<Pos2> {
    let start = ctx.input(|input| input.viewport().inner_rect)?.min;
    let scale = ctx.pixels_per_point();
    Some(((egui::pos2(x, y) - start * scale) / scale).to_pos2())
}

#[cfg(target_os = "linux")]
mod system {
    use std::cell::RefCell;

    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt;
    use x11rb::rust_connection::RustConnection;

    thread_local! {
        /// Opened on first use and kept: the pointer is asked for in every frame of a drag.
        static SERVER: RefCell<Option<(RustConnection, usize)>> = const { RefCell::new(None) };
    }

    pub(super) fn pointer(ctx: &egui::Context) -> Option<egui::Pos2> {
        let at = SERVER.with_borrow_mut(|server| {
            if server.is_none() {
                *server = RustConnection::connect(None).ok();
            }
            let (connection, screen) = server.as_ref()?;
            let root = connection.setup().roots.get(*screen)?.root;
            let reply = connection.query_pointer(root).ok()?.reply().ok()?;
            reply.same_screen.then_some((f32::from(reply.root_x), f32::from(reply.root_y)))
        })?;
        // A window of Wayland has no place on a screen, so none comes out there.
        super::in_window(ctx, at)
    }
}

#[cfg(target_os = "windows")]
mod system {
    pub(super) fn pointer(ctx: &egui::Context) -> Option<egui::Pos2> {
        let at = winsafe::GetCursorPos().ok()?;
        super::in_window(ctx, (at.x as f32, at.y as f32))
    }
}

#[cfg(target_os = "macos")]
mod system {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSWindow};

    pub(super) fn pointer(ctx: &egui::Context) -> Option<egui::Pos2> {
        let main = MainThreadMarker::new()?;
        let at = NSEvent::mouseLocation();
        let holds = |window: &NSWindow| {
            let frame = window.frame();
            (frame.origin.x..frame.origin.x + frame.size.width).contains(&at.x)
                && (frame.origin.y..frame.origin.y + frame.size.height).contains(&at.y)
        };
        let window = NSApplication::sharedApplication(main).orderedWindows().iter().find(|window| window.isVisible() && holds(window))?;
        let view = window.contentView()?;
        let place = view.convertPoint_fromView(window.convertPointFromScreen(at), None);
        let y = if view.isFlipped() { place.y } else { view.bounds().size.height - place.y };
        Some(egui::pos2(place.x as f32, y as f32) / ctx.zoom_factor())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
mod system {
    pub(super) fn pointer(_: &egui::Context) -> Option<egui::Pos2> {
        None
    }
}
