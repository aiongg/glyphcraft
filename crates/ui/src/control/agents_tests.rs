//! An agent in the open window, over the suite's server as `glyphcraft-cli` reaches it.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use craft::automation::client::ControlClient;
use glyphcraft_engine::file_access::Scope;
use glyphcraft_host::agents::suite::{CONNECTION_FILE, find_window};
use glyphcraft_host::agents::{APP_NAME, Saved};
use serde_json::{Value, json};

use super::agents::{Agents, Change, change};
use crate::app::Msg;
use crate::testing::TestApp;

pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new(name: &str) -> Folder {
        let base = std::env::temp_dir().join(format!("glyphcraft-ui-agents-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for folder in ["settings", "outside"] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        Folder(base)
    }

    pub(crate) fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A window whose settings folder and default agent folder lie in `folder`.
pub(crate) fn window(folder: &Folder, control_port: Option<u16>) -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    let agents = Agents::new(Some(folder.at("settings")), control_port, &t.frames.ctx).with_default_folder(folder.at("agents"));
    t.app.control.agents = Some(agents);
    t
}

pub(crate) fn until(t: &mut TestApp, what: &str, done: impl Fn(&mut TestApp) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done(t) {
        assert!(Instant::now() < end, "{what}");
        t.frame();
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(crate) fn port(t: &TestApp) -> Option<u16> {
    t.app.control.agents.as_ref().and_then(|agents| agents.status().port)
}

fn let_in(t: &mut TestApp, dir: &Path) -> ControlClient {
    change(&mut t.app, Change::Allow(true)).unwrap();
    until(t, "the server starts", |t| port(t).is_some());
    until(t, "the window can be found", |_| find_window(dir, APP_NAME).is_ok_and(|found| found.is_some()));
    let found = find_window(dir, APP_NAME).unwrap().unwrap();
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, found.port));
    assert!(ControlClient::connect_challenged(addr, &"0".repeat(found.token.len())).is_err(), "a wrong token");
    ControlClient::connect_challenged(addr, &found.token).unwrap()
}

/// What `client` gets for `method`, while the window goes on.
fn call(t: &mut TestApp, client: &mut ControlClient, method: &str, params: Value) -> Result<Value, String> {
    std::thread::scope(|scope| {
        let asked = scope.spawn(|| client.call(method, params));
        until(t, method, |_| asked.is_finished());
        asked.join().unwrap()
    })
}

#[test]
fn an_agent_is_let_in_by_the_person_and_kept_to_its_folders() {
    let folder = Folder::new("folders");
    let mut t = window(&folder, None);
    let settings = folder.at("settings");
    t.frames(3);
    assert!(port(&t).is_none() && !settings.join(CONNECTION_FILE).exists(), "off until the person turns it on");
    let mut client = let_in(&mut t, &settings);
    assert!(Saved::read(&settings).consent);

    let folders = call(&mut t, &mut client, "agent.folders", json!({})).unwrap();
    assert!(folders["read_folder"].as_str().unwrap().ends_with("agents") && folders["read_folder"] == folders["write_folder"], "{folders}");
    let save = |path: PathBuf| json!({"command": "file.saveAs", "params": {"path": path}});
    let (inside, outside) = (folder.at("agents").join("a.glyphcraft"), folder.at("outside").join("a.glyphcraft"));
    call(&mut t, &mut client, "engine.execute", json!({"command": "file.new"})).unwrap();
    assert!(call(&mut t, &mut client, "engine.execute", save(outside.clone())).unwrap_err().contains("outside the write root"));
    call(&mut t, &mut client, "engine.execute", save(inside.clone())).unwrap();
    assert!(inside.exists() && !outside.exists());

    // A long call: its number, then its reply.
    let start = json!({"method": "engine.execute", "params": {"command": "glyph.newGlyph", "params": {"name": "agent"}}});
    let number = call(&mut t, &mut client, "call.start", start).unwrap()["call"].clone();
    let end = Instant::now() + Duration::from_secs(20);
    let reply = loop {
        let wait = call(&mut t, &mut client, "call.wait", json!({"call": number})).unwrap();
        if wait["done"] == true {
            break wait["reply"].clone();
        }
        assert!(Instant::now() < end);
    };
    assert_eq!((&reply["ok"], &reply["result"]["name"]), (&json!(true), &json!("agent")), "{reply}");

    // The person saves where they like.
    t.by_person();
    t.app.run_now(Msg::run("file.saveAs", json!({"path": outside})), false).unwrap();
    assert!(outside.exists());

    // The same folders stay the same roots; another port is no other folder.
    let before = t.app.control.roots.clone().unwrap();
    change(&mut t.app, Change::Closed(craft::automation::agents::WhenAppClosed::Headless)).unwrap();
    t.frames(3);
    assert!(std::sync::Arc::ptr_eq(&before, t.app.control.roots.as_ref().unwrap()));
}

/// The command line tool's own client, whose calls are `call.start` and `call.wait`.
#[test]
fn the_command_line_tool_works_in_the_window() {
    use glyphcraft_mcp::{Backend, Window};
    let folder = Folder::new("tool");
    let mut t = window(&folder, None);
    let _client = let_in(&mut t, &folder.at("settings"));
    let found = find_window(&folder.at("settings"), APP_NAME).unwrap().unwrap();
    let mut tool = Window::connect(found.port, &found.token).unwrap();
    let mut ask = |t: &mut TestApp, command: &str, params: Value| {
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| tool.execute(command, &params));
            until(t, command, |_| asked.is_finished());
            asked.join().unwrap()
        })
    };
    ask(&mut t, "file.new", json!({})).unwrap();
    assert_eq!(ask(&mut t, "glyph.newGlyph", json!({"name": "tool"})).unwrap()["name"], "tool");
    assert!(ask(&mut t, "glyph.newGlyph", json!({"name": "tool"})).is_err(), "it is there now");
    let outside = folder.at("outside").join("a.glyphcraft");
    assert!(ask(&mut t, "file.saveAs", json!({"path": outside})).unwrap_err().contains("outside the write root"));

    change(&mut t.app, Change::Allow(false)).unwrap();
    t.frames(2);
    assert!(ask(&mut t, "file.new", json!({})).is_err(), "nobody is let in");
}

#[test]
fn what_a_request_began_stays_in_the_folders_when_agents_are_turned_off() {
    let folder = Folder::new("off");
    let mut t = window(&folder, None);
    let mut client = let_in(&mut t, &folder.at("settings"));
    call(&mut t, &mut client, "engine.execute", json!({"command": "file.new"})).unwrap();
    change(&mut t.app, Change::Allow(false)).unwrap();
    t.frame();
    assert!(port(&t).is_none() && client.call("agent.folders", json!({})).is_err(), "nothing is answered any more");
    assert!(t.app.control.roots.is_some() && t.app.control.scope().is_request(), "until the person acts");
    t.by_person();
    t.frames(2);
    assert!(t.app.control.roots.is_none() && t.app.control.scope() == Scope::PERSON);
}

#[test]
fn only_the_person_changes_what_agents_may_do_and_cancel_takes_it_back() {
    let folder = Folder::new("person");
    let settings = folder.at("settings");
    let mut t = window(&folder, None);
    let request = Scope::request(None);
    for change_to in [Change::Allow(true), Change::Port(7990), Change::Read("/".into()), Change::Write("/".into())] {
        assert!(request.run(|| change(&mut t.app, change_to)).unwrap_err().contains("only the person"));
    }
    assert_eq!(Saved::read(&settings), Saved::default());

    let open = |t: &mut TestApp, params: Value| {
        t.app.sent.push(Msg::Shell(craft::ui::runtime::commands::CommandRef::with_params("app.settings", params)));
        t.frames(2);
    };
    open(&mut t, json!({}));
    let _client = let_in(&mut t, &settings);
    open(&mut t, json!({"cancel": true}));
    assert!(!Saved::read(&settings).consent && port(&t).is_none(), "Cancel ends what was allowed since Settings opened");

    // A request may turn agents off, and its Cancel doesn't let them in again.
    change(&mut t.app, Change::Allow(true)).unwrap();
    super::agents::opened(&mut t.app);
    request.run(|| change(&mut t.app, Change::Allow(false))).unwrap();
    assert!(request.run(|| super::agents::closed(&mut t.app, true)).is_err());
    assert!(!Saved::read(&settings).consent);
}

/// Another window with the same settings folder writes the same file.
#[test]
fn agents_turned_off_in_another_window_are_off_here() {
    let folder = Folder::new("two");
    let settings = folder.at("settings");
    let mut t = window(&folder, None);
    let mut client = let_in(&mut t, &settings);
    super::agents::opened(&mut t.app);
    Saved { consent: false, ..Saved::read(&settings) }.write(&settings).unwrap();
    change(&mut t.app, Change::Port(7990)).unwrap();
    assert_eq!((Saved::read(&settings).consent, Saved::read(&settings).settings.control_port), (false, 7990), "a row changes nothing else");
    super::agents::closed(&mut t.app, true).unwrap();
    assert_eq!(Saved::read(&settings), Saved::default(), "Cancel takes back the port alone");

    change(&mut t.app, Change::Allow(true)).unwrap();
    until(&mut t, "the server starts again", |t| port(t).is_some());
    Saved::default().write(&settings).unwrap();
    until(&mut t, "the window sees the file", |t| port(t).is_none());
    assert!(client.call("agent.folders", json!({})).is_err());

    // The window with panels has no switch for them.
    change(&mut t.app, Change::Allow(true)).unwrap();
    until(&mut t, "the server starts again", |t| port(t).is_some());
    crate::places::commands::switch(&mut t.app, false);
    t.frame();
    assert!(port(&t).is_none());
}

#[test]
fn with_the_launch_option_the_settings_let_nobody_in() {
    let folder = Folder::new("launched");
    let mut t = window(&folder, Some(7985));
    change(&mut t.app, Change::Allow(true)).unwrap();
    t.frames(5);
    assert!(t.app.control.agents.as_ref().unwrap().status().launch_flags);
    assert!(t.app.control.server.is_none() && t.app.control.roots.is_none() && !folder.at("settings").join(CONNECTION_FILE).exists());
}
