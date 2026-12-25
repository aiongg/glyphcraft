//! Agents in the open window: Settings › AI Agents › Let AI agents use this window.
//!
//! The server, its token, its sign-in and the file by which `glyphcraft-cli` finds the window are the suite's
//! (`craft::automation::agents`). Its requests go through `calls.rs` to the same queue as those of `--control`, and run
//! inside the folders chosen for agents. [`Agents::follow`] runs before the requests of each frame.
//!
//! `agents.json` in the settings folder says what agents may do, for every open window: each reads it again while it goes
//! on, so that turning agents off in one of them turns them off in all.
//!
//! Only the person changes what agents may do: no command does it, and a click that a request queued is refused
//! ([`change`]). Turning agents off is always taken.
//!
//! The way the link is followed is after DesignCraft's `agents.rs` (MIT OR Apache-2.0).

use craft::automation::agents::WhenAppClosed;
use serde_json::{Value, json};

use super::Method;
use crate::app::GlyphCraftApp;

#[cfg(not(target_arch = "wasm32"))]
pub use link::Agents;

pub const METHODS: &[(&str, Method)] = &[("agent.folders", folders)];

/// `{}` → `{read_folder, write_folder}`, as every app of the suite answers; without folders `unrestricted` too.
fn folders(app: &mut GlyphCraftApp, _: &Value) -> Result<Value, String> {
    let shown = |path: Option<&std::path::Path>| path.map(|p| p.to_string_lossy().into_owned());
    Ok(match &app.control.roots {
        Some(roots) => json!({"read_folder": shown(roots.read_root()), "write_folder": shown(roots.write_root())}),
        None => json!({
            "read_folder": null,
            "write_folder": null,
            "unrestricted": true,
            "note": "The app was started with --control and without automation roots: files are opened and saved wherever the person can.",
        }),
    })
}

/// A change on the page AI Agents.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Allow(bool),
    /// 0 is any free port. One that is none is kept too: the status says that agents can't connect on it.
    Port(u32),
    /// The folder agents open from; empty is the default one.
    Read(String),
    /// The folder agents save to; empty is the default one.
    Write(String),
    Closed(WhenAppClosed),
}

/// Carries out `change` for whoever this thread works for.
pub fn change(app: &mut GlyphCraftApp, change: Change) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(agents) = &mut app.control.agents {
        let done = agents.change(change);
        if let Some(ctx) = &app.window {
            ctx.request_repaint();
        }
        return done;
    }
    let _ = (app, change);
    Err("agents can't use this window".into())
}

/// Settings opened: what Cancel puts back is what stands now.
pub fn opened(app: &mut GlyphCraftApp) {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(agents) = &mut app.control.agents {
        agents.opened();
    }
    let _ = app;
}

/// Whether Cancel in Settings can put everything back. It can't for a request where the person changed what agents may do.
pub fn may_cancel(app: &mut GlyphCraftApp) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(agents) = &mut app.control.agents {
        return agents.may_cancel();
    }
    let _ = app;
    Ok(())
}

/// Settings closed. With `cancel` everything is as it was when they opened, and agents let in since then are out.
pub fn closed(app: &mut GlyphCraftApp, cancel: bool) -> Result<(), String> {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(agents) = &mut app.control.agents {
        let done = agents.closed(cancel);
        if let Some(ctx) = &app.window {
            ctx.request_repaint();
        }
        return done;
    }
    let _ = (app, cancel);
    Ok(())
}

/// Before the requests of a frame: starts, moves or stops the server as the settings and the launcher say.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn follow(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    let Some(mut agents) = app.control.agents.take() else { return };
    // The window with panels has no page to turn them off.
    agents.follow(&mut app.control, ctx, app.places.is_some());
    app.control.agents = Some(agents);
}

#[cfg(not(target_arch = "wasm32"))]
mod link {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use craft::automation::agents::{AgentLink, AgentLinkStatus, AgentSwitch, LinkProblem};
    use craft::ui::runtime::motion;
    use craft::ui::runtime::windows::WindowHost;
    use glyphcraft_engine::file_access::{self, AutomationRoots};
    use glyphcraft_host::agents::{self, Saved, suite};

    use super::super::server::Server;
    use super::super::{By, Control, Input};
    use super::Change;

    const WHOLE_PATH: &str = "type the whole path of the folder";
    /// What a request gets that would change what agents may do.
    const PERSON_ONLY: &str = "only the person at the computer changes what agents may do, in Settings › AI Agents";

    /// How long what was read of the file counts. A request wakes the window, which reads before it answers.
    const READ_AGAIN: Duration = Duration::from_secs(1);
    /// How long agents are kept out once their folders could not be made sure of.
    const TRY_AGAIN: Duration = Duration::from_secs(5);

    /// `folder` as it is saved. A part of a path would mean another folder with each start of the app.
    fn whole(folder: String) -> Result<String, String> {
        let folder = folder.trim();
        if folder.is_empty() || Path::new(folder).is_absolute() { Ok(folder.to_string()) } else { Err(WHOLE_PATH.into()) }
    }

    fn apply(saved: &mut Saved, change: Change) {
        match change {
            Change::Allow(on) => saved.consent = on,
            Change::Port(port) => saved.settings.control_port = port,
            Change::Read(folder) => saved.settings.read_root = folder,
            Change::Write(folder) => saved.settings.write_root = folder,
            Change::Closed(choice) => saved.settings.when_app_closed = choice,
        }
    }

    /// What Settings began with, and what this window made of it since.
    struct Opened {
        before: Saved,
        left: Saved,
    }

    impl Opened {
        /// `now` with the changes of this window taken back. What another one changed after it stays.
        fn taken_back(&self, now: &Saved) -> Saved {
            fn back<T: PartialEq>(before: T, left: &T, now: &mut T) {
                if now == left {
                    *now = before;
                }
            }
            let Opened { before, left } = self;
            let before = before.clone();
            let mut next = now.clone();
            back(before.consent, &left.consent, &mut next.consent);
            let (to, was, from) = (&mut next.settings, &left.settings, before.settings);
            back(from.control_port, &was.control_port, &mut to.control_port);
            back(from.read_root, &was.read_root, &mut to.read_root);
            back(from.write_root, &was.write_root, &mut to.write_root);
            back(from.when_app_closed, &was.when_app_closed, &mut to.when_app_closed);
            next
        }
    }

    pub struct Agents {
        /// `None` while `--control` runs the control channel.
        link: Option<AgentLink>,
        /// What the page says while `--control` does.
        launched: AgentLinkStatus,
        switch: AgentSwitch,
        /// What the file says, as of `read_at`.
        saved: Saved,
        read_at: motion::Instant,
        /// Agents were turned off here and it could not be saved: for this window they are, whatever the file says.
        off: bool,
        /// While Settings are open.
        opened: Option<Opened>,
        /// The settings folder.
        dir: Option<PathBuf>,
        default_folder: Option<PathBuf>,
        /// The folders agents had last. The same ones stay one `Arc`: what is kept for agents is kept by it.
        roots: Option<Arc<AutomationRoots>>,
        /// Why the folders could not be made sure of, and since when agents are kept out for it.
        unsure: Option<(String, motion::Instant)>,
    }

    impl Agents {
        /// The agents of a window with the settings folder `dir`. With `launched`, the port of `--control`, that channel is
        /// the only one of this run.
        pub fn new(dir: Option<PathBuf>, launched: Option<u16>, ctx: &egui::Context) -> Agents {
            let ctx = ctx.clone();
            let switch = match &dir {
                Some(_) => AgentSwitch::watch(agents::LAUNCHER_ID, move || ctx.request_repaint()),
                None => AgentSwitch::fixed(false, false),
            };
            let mut status = AgentLinkStatus::default();
            (status.port, status.launch_flags) = (launched, launched.is_some());
            let version = format!("{} {}", agents::APP_NAME, env!("CARGO_PKG_VERSION"));
            Agents {
                link: launched.is_none().then(|| AgentLink::new(dir.clone(), version)),
                launched: status,
                switch,
                saved: dir.as_deref().map(Saved::read).unwrap_or_default(),
                read_at: motion::now(),
                off: false,
                opened: None,
                dir,
                default_folder: suite::default_folder(agents::APP_NAME),
                roots: None,
                unsure: None,
            }
        }

        /// `folder` in place of the one in Documents.
        #[cfg(test)]
        pub fn with_default_folder(mut self, folder: PathBuf) -> Agents {
            self.default_folder = Some(folder);
            self
        }

        pub fn saved(&self) -> &Saved {
            &self.saved
        }

        pub fn status(&self) -> &AgentLinkStatus {
            self.link.as_ref().map_or(&self.launched, AgentLink::status)
        }

        /// The launcher has the switch, by the suite's `AI-MCP` flag.
        pub fn launcher_decides(&self) -> bool {
            self.switch.mcp_flag()
        }

        /// The folder an empty setting stands for.
        pub fn default_folder(&self) -> Option<&Path> {
            self.default_folder.as_deref()
        }

        fn allowed(&self) -> bool {
            self.switch.allows(self.saved.consent)
        }

        /// Reads the file, which another window may have written.
        fn read(&mut self) {
            self.read_at = motion::now();
            let Some(dir) = &self.dir else { return };
            self.saved = Saved::read(dir);
            self.saved.consent &= !self.off;
        }

        pub(super) fn change(&mut self, change: Change) -> Result<(), String> {
            let change = match change {
                Change::Read(folder) => Change::Read(whole(folder)?),
                Change::Write(folder) => Change::Write(whole(folder)?),
                other => other,
            };
            self.read();
            let mut next = self.saved.clone();
            apply(&mut next, change.clone());
            self.put(next)?;
            if let Some(opened) = &mut self.opened {
                apply(&mut opened.left, change);
            }
            Ok(())
        }

        /// Whether `next` only turns agents off, which a request may do too. Anything else is refused to it.
        fn may_put(&self, next: &Saved) -> Result<bool, String> {
            let only_off = !next.consent && next.settings == self.saved.settings;
            if file_access::scope().is_request() && !only_off && *next != self.saved {
                return Err(PERSON_ONLY.into());
            }
            Ok(only_off)
        }

        pub(super) fn may_cancel(&mut self) -> Result<(), String> {
            self.read();
            let Some(opened) = &self.opened else { return Ok(()) };
            self.may_put(&opened.taken_back(&self.saved)).map(|_| ())
        }

        /// Saves `next`, which was made of what [`Self::read`] just read.
        fn put(&mut self, next: Saved) -> Result<(), String> {
            if next == self.saved {
                return Ok(());
            }
            let only_off = self.may_put(&next)?;
            let dir = self.dir.as_deref().ok_or("the app has no settings folder, so agents can't be let in")?;
            let written = next.write(dir);
            if written.is_ok() || only_off {
                self.off = written.is_err();
                self.saved = next;
            }
            written.map_err(|e| format!("what agents may do was not saved: {e}"))
        }

        pub(super) fn opened(&mut self) {
            self.read();
            self.opened = Some(Opened { before: self.saved.clone(), left: self.saved.clone() });
        }

        pub(super) fn closed(&mut self, cancel: bool) -> Result<(), String> {
            match self.opened.take() {
                Some(opened) if cancel => {
                    self.read();
                    self.put(opened.taken_back(&self.saved))
                }
                _ => Ok(()),
            }
        }

        pub(super) fn follow(&mut self, control: &mut Control, ctx: &egui::Context, has_page: bool) {
            let now = motion::now();
            if now.saturating_duration_since(self.read_at) >= READ_AGAIN {
                self.read();
            }
            if let Some((_, since)) = &self.unsure {
                match TRY_AGAIN.checked_sub(now.saturating_duration_since(*since)).filter(|left| !left.is_zero()) {
                    // Each frame asks again: a window at rest forgets it with the next one.
                    Some(left) => ctx.request_repaint_after(left),
                    None => self.unsure = None,
                }
            }
            let allowed = self.allowed() && has_page && self.unsure.is_none();
            let Some(link) = &mut self.link else { return };
            let update = link.sync(allowed.then_some(&self.saved.settings), &WindowHost::of(ctx));
            if update.stopped {
                control.close();
            }
            if update.changed
                && let Some((why, _)) = &self.unsure
            {
                link.note(LinkProblem::App(why.clone()));
            }
            if link.status().port.is_none() {
                // What a request began may still go on (a dialog's answer some frames later), and without the folders it
                // would run as the person's.
                if control.roots.is_some() && control.by == By::Person && control.input == Input::Idle {
                    control.roots = None;
                }
                return;
            }
            if update.changed {
                let folders = self.saved.settings.folders_with(self.default_folder.as_deref());
                let roots = agents::roots(&folders, self.dir.as_deref()).or_else(|why| {
                    link.note(LinkProblem::App(format!("Agents can't open or save files: {why}")));
                    AutomationRoots::for_agents(None, None, self.dir.as_deref())
                });
                match roots {
                    Ok(roots) if self.roots.as_ref().is_some_and(|old| **old == *roots) => {}
                    Ok(roots) => self.roots = Some(roots),
                    // Not even no folder at all could be made sure of: no request runs, and the next frame stops the server.
                    Err(why) => {
                        control.close();
                        self.unsure = Some((why, now));
                        ctx.request_repaint();
                        return;
                    }
                }
            }
            let Some(roots) = &self.roots else { return };
            // Before a request can be answered.
            control.roots = Some(Arc::clone(roots));
            if let Some(requests) = update.requests {
                match Server::agents(requests, ctx.clone()) {
                    Ok(server) => control.server = Some(server),
                    Err(why) => link.note(LinkProblem::App(format!("Agents can't connect: {why}"))),
                }
            }
        }
    }
}
