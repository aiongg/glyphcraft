//! Writing a large font holds the window still for seconds. A save the person asked for waits until the window with
//! places has said so (`places::frame::said`), and what they did after it waits behind it, in order.

use egui::ViewportId;
use glyphcraft_engine::file_access::{self, Scope};

use super::front::{self, Posted};
use super::{GlyphCraftApp, Msg, files};

/// The commands that write the font or the project itself.
const SAVES: &[&str] = &["file.save", "file.saveAs", "project.save"];
/// The frames that show the words before the save runs: the first may only measure them.
const FRAMES: u64 = 2;
/// A window that draws nothing (minimized) saves at this many drains.
const MOST_DRAINS: u8 = 8;

/// A save that waits, and everything posted after it.
#[derive(Default)]
pub struct Held {
    msgs: Vec<Posted>,
    /// Whose it is: it runs as theirs, whoever acts meanwhile.
    scope: Scope,
    /// The window's frame it began to wait at.
    since: u64,
    drains: u8,
}

impl Held {
    pub fn waits(&self) -> bool {
        !self.msgs.is_empty()
    }
}

/// Before the messages of a frame run: takes a save out of them, or gives it back once the window showed the words.
pub(super) fn hold(app: &mut GlyphCraftApp) {
    if app.held.scope != file_access::scope() {
        run_waiting(app);
    }
    let ctx = match &app.window {
        Some(ctx) if app.places.is_some() => ctx.clone(),
        _ => return release(app),
    };
    let frame = ctx.cumulative_frame_nr_for(ViewportId::ROOT);
    if app.held.waits() {
        app.held.drains = app.held.drains.saturating_add(1);
        if frame.saturating_sub(app.held.since) >= FRAMES || app.held.drains >= MOST_DRAINS {
            return release(app);
        }
        app.held.msgs.append(&mut app.posted);
    } else {
        // The question before closing follows its own save.
        if app.closing.is_open() {
            return;
        }
        let Some(at) = app.posted.iter().position(|posted| writes(app, &posted.msg)) else { return };
        app.held = Held { msgs: app.posted.split_off(at), scope: file_access::scope(), since: frame, drains: 0 };
        // What is pressed while it waits runs after it, on the font it is about: that one shows meanwhile. It comes to the
        // front behind what was pressed before, which was for the font in front until now.
        if let Some(Msg::For(about, _)) = app.held.msgs.first().map(|posted| &posted.msg) {
            app.posted.push(Posted::free(Msg::Show(about.clone())));
        }
    }
    ctx.request_repaint();
}

/// Puts what waits back in front of what was posted since.
pub(super) fn release(app: &mut GlyphCraftApp) {
    if app.held.waits() {
        let mut msgs = std::mem::take(&mut app.held.msgs);
        msgs.append(&mut app.posted);
        app.posted = msgs;
    }
}

/// Runs what waits, before what was posted since, in the scope it was posted in.
pub(super) fn run_waiting(app: &mut GlyphCraftApp) {
    if app.held.waits() {
        front::claim(app);
        let later = std::mem::take(&mut app.posted);
        let scope = app.held.scope.clone();
        crate::control::within(app, &scope, |app| app.drain_with(release));
        front::claim(app);
        app.posted.extend(later);
    }
}

/// Runs a save that waits now: what comes next asks whether work is unsaved.
pub(super) fn finish(app: &mut GlyphCraftApp) {
    if app.held.waits() {
        app.drain();
    }
}

/// Whether `msg` writes a file now, and does not first ask where.
fn writes(app: &GlyphCraftApp, msg: &Msg) -> bool {
    match msg {
        Msg::For(_, inner) => writes(app, inner),
        Msg::Run(command) => SAVES.contains(&command.id.as_str()) && !files::asks(&app.session, command),
        _ => false,
    }
}
