//! What `glyphcraft-cli mcp` works on once a person lets agents in (Settings › AI Agents): the open window, else what
//! "When GlyphCraft is closed" says. Where a call goes is settled before each one by the suite's
//! `craft_control::agents::Live`: the window may open, close or move to another port while the agent's program stays
//! connected. A session that began without a window stays without one, so its documents don't move.
//!
//! The way the routes are held is after DesignCraft's `agents.rs` (MIT OR Apache-2.0).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::events::ListQuery;
use glyphcraft_engine::file_access::{self, AutomationRoots, command::always_refused};
use glyphcraft_host::agents::suite::{self, AgentFolders, Consent, HeadlessFolders, LaunchFn, LiveConfig, Route, WhenAppClosed};
use glyphcraft_host::agents::{APP_NAME, Saved, roots};
use glyphcraft_mcp::{Backend, Headless, Window};
use serde_json::Value;

use crate::user_settings::KeptSettings;

/// The app's program, which lies beside this one.
const APP_PROGRAM: &str = "glyphcraft";
/// Where the person lets agents in: with the suite's flag, one switch in the launcher serves every app.
fn the_switch() -> &'static str {
    if suite::mcp_flag() {
        "ArtCraft Launcher › Settings › AI agents › Let AI agents use Craft apps"
    } else {
        "GlyphCraft › Settings › AI Agents › Let AI agents use this window"
    }
}

/// What a call gets while the person lets no agents in.
fn not_let_in() -> String {
    format!("agents may not use GlyphCraft now: the person can turn on {}", the_switch())
}

/// The open window that takes agents, by the settings folder `dir`. It never opens the app.
pub fn open_window(dir: &Path) -> Result<Window, String> {
    // A window may take a moment to see that agents were turned off in another one.
    if !Saved::read(dir).allows() {
        return Err(not_let_in());
    }
    let found = suite::find_window(dir, APP_NAME)?
        .ok_or_else(|| format!("no GlyphCraft window takes agents: open GlyphCraft and turn on {}", the_switch()))?;
    Window::connect(found.port, &found.token)
}

/// Where calls go, and the folders a session in this process keeps to; the window keeps to its own by itself.
#[derive(Clone)]
struct Held {
    backend: Rc<RefCell<Box<dyn Backend>>>,
    roots: Option<Arc<AutomationRoots>>,
}

impl Held {
    fn new(backend: impl Backend + 'static, roots: Option<Arc<AutomationRoots>>) -> Held {
        Held { backend: Rc::new(RefCell::new(Box::new(backend))), roots }
    }

    fn run<T>(&self, f: impl FnOnce(&mut dyn Backend) -> T) -> T {
        file_access::confine(self.roots.as_ref(), || f(self.backend.borrow_mut().as_mut()))
    }
}

pub struct Live {
    routes: suite::Live<Held, Held>,
    /// The app's settings folder.
    dir: PathBuf,
    /// `--when-closed`, in place of what the person chose.
    when_closed: Option<WhenAppClosed>,
}

impl Live {
    pub fn new(dir: PathBuf, when_closed: Option<WhenAppClosed>) -> Live {
        let launch = std::env::current_exe().ok().and_then(|cli| suite::launcher(&cli, APP_PROGRAM));
        Self::with(dir, when_closed, launch, suite::default_folder(APP_NAME))
    }

    fn with(dir: PathBuf, when_closed: Option<WhenAppClosed>, launch: Option<LaunchFn>, default_folder: Option<PathBuf>) -> Live {
        let consent = |dir: &Path| {
            let saved = Saved::read(dir);
            Consent::new(saved.allows(), saved.settings)
        };
        let settings = dir.clone();
        let mut config = LiveConfig::new(
            APP_NAME,
            dir.clone(),
            consent,
            |window: &suite::Window| Window::connect(window.port, &window.token).map(|window| Held::new(window, None)),
            move |folders: &HeadlessFolders| without_window(folders, &settings),
        );
        config.when_closed = when_closed;
        config.launch = launch;
        config.default_folder = default_folder;
        Live { routes: suite::Live::new(config), dir, when_closed }
    }

    /// Where this call goes. It may open the app and wait for it.
    fn route(&self) -> Result<Held, String> {
        // Asked for also when nobody is let in: that ends what an agent had until now.
        let route = self.routes.resolve();
        if !Saved::read(&self.dir).allows() {
            return Err(not_let_in());
        }
        route.map(|route| match route {
            Route::Window(held) | Route::Headless(held) => held,
        })
    }

    /// Where calls go already: a window that is open still, or a session without one.
    fn settled(&self) -> Option<Held> {
        match self.routes.current()? {
            Route::Window(_) if !self.window_is_open() => None,
            Route::Window(held) | Route::Headless(held) => Some(held),
        }
    }

    fn window_is_open(&self) -> bool {
        suite::find_window(&self.dir, APP_NAME).is_ok_and(|found| found.is_some())
    }

    fn call<T>(&self, f: impl FnOnce(&mut dyn Backend) -> Result<T, String>) -> Result<T, String> {
        self.route()?.run(f)
    }
}

/// A session in this process, inside the `folders` agents have. Without one it opens and saves nothing.
fn without_window(folders: &HeadlessFolders, settings: &Path) -> Result<Held, String> {
    // The suite asks for a session also when nobody is let in. That one would have no folders to keep to.
    if !Saved::read(settings).allows() {
        return Err(not_let_in());
    }
    let mut own = AgentFolders::default();
    own.read = folders.read.first().cloned();
    own.write = folders.write.clone();
    let roots = roots(&own, Some(settings))?;
    let mut session = Headless::with_document();
    session.0.set_clock(Some(glyphcraft_engine::clock::system_clock()));
    Ok(Held::new(KeptSettings::new(session, settings.to_str(), false), Some(roots)))
}

impl Backend for Live {
    fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.call(|b| b.execute(command, params))
    }

    fn query(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.call(|b| b.query(command, params))
    }

    fn commands(&mut self, pattern: Option<&str>) -> Result<Value, String> {
        let held = self.route()?;
        let mut all = held.run(|b| b.commands(pattern))?;
        if held.roots.is_some()
            && let Some(list) = all.get_mut("commands").and_then(Value::as_array_mut)
        {
            list.retain(|c| !c.get("id").and_then(Value::as_str).is_some_and(always_refused));
        }
        Ok(all)
    }

    fn inspect(&mut self) -> Result<Value, String> {
        self.call(|b| b.inspect())
    }

    fn describe(&self) -> String {
        match self.settled() {
            Some(held) => held.run(|b| b.describe()),
            None => "the open GlyphCraft window; while the app is closed, what Settings › AI Agents says".into(),
        }
    }

    /// Before the first call it is what that call will find, which is not looked up by making it: that may open the app.
    fn has_app(&self) -> bool {
        match self.settled() {
            Some(held) => held.run(|b| b.has_app()),
            None => {
                let closed = self.when_closed.unwrap_or_else(|| Saved::read(&self.dir).settings.when_app_closed);
                closed != WhenAppClosed::Headless || self.window_is_open()
            }
        }
    }

    fn at_hand(&self) -> bool {
        self.settled().is_some()
    }

    fn control(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.call(|b| b.control(method, params))
    }

    fn events(&mut self, query: &ListQuery) -> Result<Value, String> {
        self.call(|b| b.events(query))
    }

    fn clear_events(&mut self) -> Result<Value, String> {
        self.call(|b| b.clear_events())
    }

    fn has_edit(&self) -> bool {
        !self.has_app()
    }

    fn edit(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.call(|b| b.edit(method, params))
    }

    /// Asked beside the calls too, whatever became of them ([`glyphcraft_mcp`] over HTTP): what runs already is looked at or
    /// ended, and the app is not opened for it.
    fn interaction(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        if !matches!(method, "interaction.state" | "interaction.cancel") {
            return self.call(|b| b.interaction(method, params));
        }
        if !Saved::read(&self.dir).allows() {
            return Err(not_let_in());
        }
        let held = match self.settled() {
            Some(held) => held,
            // Something an earlier session began may run there.
            None if self.window_is_open() => self.route()?,
            None => return Err("nothing runs: no window of GlyphCraft is open for agents".into()),
        };
        held.run(|b| b.interaction(method, params))
    }

    fn folders(&mut self) -> Result<Value, String> {
        self.call(|b| b.folders())
    }

    /// The window keeps its own log.
    fn record_error(&mut self, message: &str) {
        if let Some(Route::Headless(held)) = self.routes.current() {
            held.run(|b| b.record_error(message));
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use serde_json::json;

    /// A settings folder in which agents are let in, and a folder for them.
    struct Folder(PathBuf);

    impl Folder {
        fn new(tag: &str) -> Folder {
            let base = std::env::temp_dir().join(format!("glyphcraft-cli-agents-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let folder = Folder(base);
            folder.let_in(true);
            folder
        }

        fn at(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        fn let_in(&self, consent: bool) {
            Saved { consent, ..Saved::default() }.write(&self.at("settings")).unwrap();
        }

        fn live(&self, when_closed: WhenAppClosed, starts: &Arc<AtomicUsize>) -> Live {
            let starts = Arc::clone(starts);
            let launch: LaunchFn = Box::new(move || {
                starts.fetch_add(1, Ordering::Relaxed);
                Err("no display".into())
            });
            Live::with(self.at("settings"), Some(when_closed), Some(launch), Some(self.at("agents")))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_a_call_opens_the_app() {
        let folder = Folder::new("launch");
        let starts = Arc::default();
        let mut live = folder.live(WhenAppClosed::Launch, &starts);
        assert!(live.has_app() && !live.has_edit() && !live.at_hand());
        live.describe();
        live.record_error("refused");
        for method in ["interaction.state", "interaction.cancel"] {
            assert!(live.interaction(method, &Value::Null).is_err());
        }
        assert_eq!(starts.load(Ordering::Relaxed), 0, "asking what is there opens nothing");
        assert!(live.inspect().unwrap_err().contains("no display"));
        assert_eq!(starts.load(Ordering::Relaxed), 1);

        let mut live = folder.live(WhenAppClosed::Error, &starts);
        assert!(live.inspect().unwrap_err().contains("isn't running"));
        folder.let_in(false);
        let mut live = folder.live(WhenAppClosed::Launch, &starts);
        assert_eq!(live.inspect().unwrap_err(), not_let_in());
        assert_eq!(starts.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn without_a_window_agents_keep_to_their_folder_until_they_are_turned_off() {
        let folder = Folder::new("headless");
        let mut live = folder.live(WhenAppClosed::Headless, &Arc::default());
        assert!(!live.has_app() && live.has_edit());
        let folders = live.folders().unwrap();
        assert!(folders["write_folder"].as_str().unwrap().ends_with("agents") && folders.get("unrestricted").is_none(), "{folders}");
        assert!(live.at_hand());

        let save = |name: &str| json!({"path": folder.at(name)});
        live.execute("file.saveAs", &save("agents/a.glyphcraft")).unwrap();
        assert!(live.execute("file.saveAs", &save("a.glyphcraft")).unwrap_err().contains("outside the write root"));
        assert!(folder.at("agents/a.glyphcraft").exists() && !folder.at("a.glyphcraft").exists());
        let all = live.commands(None).unwrap();
        let ids: Vec<&str> = all["commands"].as_array().unwrap().iter().filter_map(|c| c["id"].as_str()).collect();
        assert!(ids.contains(&"file.saveAs") && !ids.iter().any(|id| always_refused(id)));

        folder.let_in(false);
        assert_eq!(live.execute("file.new", &json!({})).unwrap_err(), not_let_in(), "never a session without folders instead");
        assert!(!live.at_hand());
    }
}
