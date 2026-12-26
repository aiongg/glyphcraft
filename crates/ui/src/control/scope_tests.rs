//! No request reads or writes outside the automation roots, however it comes about, and the person is never confined: each
//! way to a file is gone twice, once by a request and once by the person.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::shell::app::ShellApp as _;
use craft::ui::shell::embed::CloseDecision;
use craft::ui::testing::input::key_press;
use craft_ext::ui::runtime::keys::gate;
use egui::PointerButton;
use glyphcraft_engine::file_access::{AutomationRoots, Scope};
use serde_json::{Value, json};

use super::SETTLES;
use crate::app::{APP, Msg};
use crate::places::testing::{drag, go, numbers, open_beside, sides_of, started};
use crate::testing::TestApp;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Who {
    Request,
    Person,
}

/// `outside` beside `root`, the folder of both automation roots.
pub(super) struct Folders(PathBuf);

impl Folders {
    pub(super) fn new(name: &str) -> Folders {
        let base = std::env::temp_dir().join(format!("glyphcraft-ui-scope-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for folder in ["root", "outside"] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        Folders(base)
    }

    pub(super) fn outside(&self, name: &str) -> PathBuf {
        self.0.join("outside").join(name)
    }

    pub(super) fn confine(&self, t: &mut TestApp) {
        let root = self.0.join("root");
        t.confine(AutomationRoots::new(Some(&root), Some(&root)).unwrap());
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn execute(t: &mut TestApp, command: &str, params: Value) -> Value {
    t.call("engine.execute", json!({"command": command, "params": params}))
}

/// The window with a changed font whose file lies outside the roots, which are set.
fn changed(folders: &Folders, file: &Path) -> TestApp {
    let mut t = started();
    t.app.run_now(Msg::run("file.saveAs", json!({"path": file})), false).unwrap();
    t.app.run_now(Msg::run("glyph.newGlyph", json!({"name": "changed"})), false).unwrap();
    folders.confine(&mut t);
    t
}

/// The middle of the button or box `name` of the window's question, and its element.
fn button(t: &mut TestApp, name: &str) -> (egui::Pos2, String) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let found = all["elements"].as_array().unwrap().iter().rfind(|e| (e["role"] == "button" || e["role"] == "checkBox") && e["label"] == name);
    let found = found.unwrap_or_else(|| panic!("no `{name}` in {all}"));
    let [x0, y0, x1, y1]: [f32; 4] = serde_json::from_value(found["rect"].clone()).unwrap();
    (egui::pos2((x0 + x1) / 2.0, (y0 + y1) / 2.0), found["id"].as_str().unwrap().to_string())
}

pub(super) fn press(t: &mut TestApp, who: Who, name: &str) {
    let (at, element) = button(t, name);
    match who {
        Who::Request => _ = t.ok("ui.click", json!({"element": element})),
        Who::Person => {
            t.frames(SETTLES as usize);
            drag(t, PointerButton::Primary, at, at);
        }
    }
    t.frames(12);
}

type Way = (&'static str, fn(&mut TestApp, Who, &Path));

/// The ways a font that lies outside the roots could be written. The questions are always opened by a request: who
/// answers counts.
const WRITES: &[Way] = &[
    ("the command", |t, who, _| match who {
        Who::Request => _ = execute(t, "file.save", json!({})),
        Who::Person => t.app.run_now(Msg::run("file.save", json!({})), false).map(drop).unwrap(),
    }),
    ("the menu, a frame later", |t, who, _| {
        match who {
            Who::Request => _ = t.call("ui.menu.invoke", json!({"command": "file.save"})),
            Who::Person => {
                t.by_person();
                t.app.sent.push(Msg::run("file.save", json!({})));
            }
        }
        t.frames(12);
    }),
    ("the question on closing", |t, who, _| {
        t.ok("ui.menu.invoke", json!({"command": "file.close"}));
        t.frames(4);
        press(t, who, "Save");
    }),
    ("the question on quitting", |t, who, _| {
        t.ok("engine.execute", json!({"command": "tool.select", "params": {"tool": "select"}}));
        assert_eq!(t.app.close_requested(), CloseDecision::Hold);
        t.frames(4);
        press(t, who, "Save");
    }),
    ("the question about a file changed on disk", |t, who, file| {
        let mut other = glyphcraft_engine::Session::with_document();
        other.execute("glyph.newGlyph", &json!({"name": "theirs"})).unwrap();
        std::fs::remove_file(file).unwrap();
        other.execute("file.saveAs", &json!({"path": file})).unwrap();
        // The command itself would be refused for its place.
        let roots = t.app.control.roots.take();
        t.call("ui.menu.invoke", json!({"command": "file.save"}));
        t.app.control.roots = roots;
        t.frames(4);
        press(t, who, "Replace");
    }),
];

#[test]
fn a_font_outside_the_roots_is_written_by_the_person_only() {
    for (way, go) in WRITES {
        for who in [Who::Request, Who::Person] {
            let folders = Folders::new("write");
            let file = folders.outside("Mine.glyphcraft");
            let mut t = changed(&folders, &file);
            go(&mut t, who, &file);
            assert_eq!(written(&file), who == Who::Person, "{way}, {who:?}: {}", t.app.status);
        }
    }
}

/// Whether the font at `file` holds the change of [`changed`].
fn written(file: &Path) -> bool {
    holds(file, "changed")
}

fn holds(file: &Path, glyph: &str) -> bool {
    let mut read = glyphcraft_engine::Session::default();
    read.execute("file.open", &json!({"path": file})).unwrap();
    read.font().unwrap().glyph(glyph).is_some()
}

/// "Apply to All" saves the fonts left for the one who ticked it, also when the person answered a file window in between.
#[test]
fn an_answer_for_every_font_stays_with_whoever_gave_it() {
    for who in [Who::Request, Who::Person] {
        let folders = Folders::new("all");
        let (first, second) = (folders.outside("First.glyphcraft"), folders.outside("Second.glyphcraft"));
        let mut t = started();
        let files = Arc::new(ScriptedFiles::held());
        t.app.host = Arc::new(Host::builder(APP).files(files.clone()).build());
        for (command, params) in [
            ("glyph.newGlyph", json!({"name": "changed"})),
            ("file.new", json!({})),
            ("file.saveAs", json!({"path": second})),
            ("glyph.newGlyph", json!({"name": "changed"})),
        ] {
            t.app.run_now(Msg::run(command, params), false).unwrap();
        }
        folders.confine(&mut t);
        t.ok("ui.menu.invoke", json!({"command": "app.quit"}));
        t.frames(4);
        press(&mut t, who, "Apply to All");
        press(&mut t, who, "Save");
        assert_eq!(files.open(), 1, "{who:?}: the first font has no file: {}", t.app.status);
        files.answer(Picked::Saved { path: first.clone(), file_type: None }).unwrap();
        t.frames(30);
        assert!(first.exists(), "{who:?}: the person chose its place: {}", t.app.status);
        assert_eq!(written(&second), who == Who::Person, "{who:?}: {}", t.app.status);
    }
}

/// Cmd+S of the person's writes their font, whatever a request does at the time.
#[test]
fn a_save_of_the_persons_is_theirs_beside_a_request() {
    let asks = json!({"command": "glyph.newGlyph", "params": {"name": "asked"}});
    let save = |t: &mut TestApp| {
        t.frames.hold(egui::Modifiers::COMMAND);
        t.frame_with(vec![key_press(egui::Key::S, egui::Modifiers::COMMAND)]);
        t.frames.hold(egui::Modifiers::NONE);
    };
    for way in ["just before a request", "just after a request", "during a drag of a request", "a key of a request"] {
        let folders = Folders::new("beside");
        let file = folders.outside("Mine.glyphcraft");
        let mut t = changed(&folders, &file);
        t.by_person();
        match way {
            "just before a request" => {
                t.app.sent.push(Msg::run("file.save", json!({})));
                t.ok("engine.execute", asks.clone());
            }
            "just after a request" => {
                t.ok("engine.execute", asks.clone());
                save(&mut t);
            }
            "during a drag of a request" => {
                let drag = json!({"method": "ui.drag", "params": {"x": 5, "y": 5, "toX": 60, "toY": 5}});
                assert_eq!(super::handle(&mut t.app, &drag)["ok"], true);
                t.frames(2);
                save(&mut t);
            }
            _ => _ = t.call("ui.key", json!({"key": "S", "cmd": true})),
        }
        t.frames(20);
        assert_eq!(written(&file), way != "a key of a request", "{way}: {}", t.app.status);
    }
}

/// A save the person asked for is theirs when a request that reads comes before it runs.
#[test]
fn a_save_of_the_persons_is_theirs_before_a_request_that_reads() {
    let folders = Folders::new("before");
    let file = folders.outside("Mine.glyphcraft");
    let mut t = changed(&folders, &file);
    t.by_person();
    for (at, method) in super::READS.iter().enumerate() {
        let glyph = format!("before{at}");
        t.app.run_now(Msg::run("glyph.newGlyph", json!({"name": glyph})), false).unwrap();
        t.app.sent.push(Msg::run("file.save", json!({})));
        super::handle(&mut t.app, &json!({"method": method, "params": {}}));
        t.frames(12);
        assert!(holds(&file, &glyph), "{method}: {}", t.app.status);
    }
    // The same over TCP: the request is there before the pass that would run the save.
    t.app.run_now(Msg::run("glyph.newGlyph", json!({"name": "listed"})), false).unwrap();
    let addr = listens(&mut t);
    let list = ask(addr, json!({"method": "ui.menu.list"}));
    std::thread::sleep(std::time::Duration::from_millis(300));
    t.app.sent.push(Msg::run("file.save", json!({})));
    for _ in 0..500 {
        t.frame();
        std::thread::sleep(std::time::Duration::from_millis(2));
        if list.is_finished() {
            break;
        }
    }
    assert_eq!(list.join().unwrap()["ok"], true);
    t.frames(12);
    assert!(holds(&file, "listed"), "{}", t.app.status);
}

/// What is pressed in Settings is the person's right after a request ran a command, and the request's while its clicks may be
/// at work.
#[test]
fn what_is_pressed_in_settings_is_the_persons_beside_a_busy_agent() {
    let folders = Folders::new("pressed");
    let mut t = started();
    folders.confine(&mut t);
    // Without an act of the person's, it is a text of the request's that a command entered.
    for (name, acts, clicks) in [("nobody", false, false), ("clicks", true, true), ("busy", true, false)] {
        let file = folders.outside(&format!("{name}.glyphcraft"));
        // A command that succeeds leaves the message of the one before.
        t.app.status.clear();
        t.frames(SETTLES as usize);
        assert_eq!(execute(&mut t, "glyph.newGlyph", json!({"name": name}))["ok"], true);
        if acts {
            gate::acted(&t.frames.ctx);
        }
        super::pressing(&mut t.app, clicks);
        super::post_pressed(&mut t.app, vec![Msg::run("file.saveAs", json!({"path": file}))]);
        t.frames(12);
        assert_eq!(file.exists(), acts && !clicks, "{name}: {}", t.app.status);
        assert_eq!(t.app.status.contains("make the change again"), acts && clicks, "{name}: {}", t.app.status);
    }
}

/// The address the app of `t` listens at.
fn listens(t: &mut TestApp) -> std::net::SocketAddr {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let ctx = t.frames.ctx.clone();
    t.app.control.listen(listener, &ctx).unwrap()
}

/// Sends `request` over a connection of its own; the thread ends with the reply.
fn ask(addr: std::net::SocketAddr, request: Value) -> std::thread::JoinHandle<Value> {
    use std::io::{BufRead as _, BufReader, Write as _};
    std::thread::spawn(move || {
        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        writeln!(stream, "{request}").unwrap();
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply).unwrap();
        serde_json::from_str::<Value>(&reply).unwrap()
    })
}

/// Passes of a hidden window, in each of which the person presses when `pressing`, until `done` or for some seconds.
fn undrawn_until(t: &mut TestApp, pressing: bool, done: impl Fn(&TestApp) -> bool) {
    for _ in 0..2_000 {
        if done(&*t) {
            break;
        }
        if pressing {
            gate::acted(&t.frames.ctx);
        }
        undrawn(t, 1);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// `passes` of a window that is hidden or minimized: `logic` runs, and nothing is drawn.
fn undrawn(t: &mut TestApp, passes: usize) {
    let ctx = t.frames.ctx.clone();
    for _ in 0..passes {
        t.app.logic(&ctx);
    }
}

/// A request that arrives after another font came to the front, before the window has drawn a pass, waits until the value
/// typed in the font of before is entered. In a hidden window, which draws none, it is answered all the same.
#[test]
fn a_request_waits_until_a_typed_value_is_entered() {
    for hidden in [false, true] {
        let mut t = started();
        open_beside(&mut t);
        go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "o"}));
        let field = numbers(&mut t, "Left sidebearing").remove(0);
        t.ok("ui.click", json!({"element": field}));
        t.frames(3);
        t.ok("ui.text", json!({"text": "70"}));
        t.frames(2);
        let addr = listens(&mut t);
        t.app.session.execute("document.activate", &json!({"index": 1})).unwrap();
        let request = json!({"id": 1, "method": "engine.execute", "params": {"command": "places.go", "params": {"place": "weights"}}});
        let reply = ask(addr, request);
        // It is there before the next pass.
        std::thread::sleep(std::time::Duration::from_millis(200));
        if hidden {
            undrawn_until(&mut t, false, |_| reply.is_finished());
        } else {
            for _ in 0..2_000 {
                if reply.is_finished() {
                    break;
                }
                t.frame();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert_eq!(sides_of(&t.app.session.documents()[0].font, "o", 0).0, 70.0, "{}", t.app.status);
        }
        assert_eq!(reply.join().unwrap()["ok"], true, "hidden: {hidden}");
    }
}

/// What the person or a request began settles in a hidden window too.
#[test]
fn a_hidden_window_settles() {
    let folders = Folders::new("hidden");
    let mut t = TestApp::new();
    t.by_person();
    assert!(super::may_answer(&mut t.app), "without roots nothing waits");
    folders.confine(&mut t);
    t.by_person();
    assert!(!super::may_answer(&mut t.app), "what the person did is on its way");
    std::thread::sleep(super::UNDRAWN);
    undrawn(&mut t, SETTLES as usize + 1);
    assert!(super::may_answer(&mut t.app));
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "asked"}}));
    assert!(confined(&mut t));
    std::thread::sleep(super::UNDRAWN);
    undrawn(&mut t, SETTLES as usize + 1);
    t.frame_with(vec![press_at(true)]);
    assert!(!confined(&mut t), "the request is long past");
}

/// Over TCP, while the person goes on pressing in a hidden window: a request that reads is answered at once, and one that
/// does more as soon as they stop.
#[test]
fn requests_that_read_do_not_wait_for_the_person() {
    let folders = Folders::new("reads");
    let mut t = TestApp::new();
    folders.confine(&mut t);
    let addr = listens(&mut t);
    let held = |t: &TestApp| t.app.control.server.as_ref().unwrap().held.len();
    let acts = ask(addr, json!({"method": "engine.execute", "params": {"command": "glyph.newGlyph", "params": {"name": "asked"}}}));
    undrawn_until(&mut t, true, |t| held(t) == 1);
    assert_eq!(held(&t), 1, "it arrived and waits");
    let reads = ask(addr, json!({"method": "app.state"}));
    undrawn_until(&mut t, true, |_| reads.is_finished());
    assert_eq!(reads.join().unwrap()["ok"], true);
    assert_eq!(held(&t), 1, "the person is still pressing");
    undrawn_until(&mut t, false, |_| acts.is_finished());
    assert_eq!(acts.join().unwrap()["ok"], true);
}

/// Over TCP: a drag that a hidden window cannot go on with is dropped when the person acts, so nothing waits for its end.
#[test]
fn a_hidden_window_drops_the_input_the_person_waits_for() {
    let folders = Folders::new("dropped");
    let mut t = TestApp::new();
    folders.confine(&mut t);
    let addr = listens(&mut t);
    let drag = ask(addr, json!({"method": "ui.drag", "params": {"x": 5, "y": 5, "toX": 60, "toY": 5, "steps": 50}}));
    for _ in 0..500 {
        t.frame();
        if t.app.control.input == super::Input::InFlight {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(t.app.control.input, super::Input::InFlight);
    gate::acted(&t.frames.ctx);
    undrawn_until(&mut t, false, |_| drag.is_finished());
    let reply = drag.join().unwrap();
    assert!(reply["error"].as_str().is_some_and(|error| error.contains("input cancelled")), "{reply}");
    undrawn_until(&mut t, false, |t| t.app.control.by == super::By::Person);
    assert!(!confined(&mut t), "the person acted last");
    let after = ask(addr, json!({"method": "engine.execute", "params": {"command": "glyph.newGlyph", "params": {"name": "asked"}}}));
    undrawn_until(&mut t, false, |_| after.is_finished());
    assert_eq!(after.join().unwrap()["ok"], true);
}

/// The person chooses the place in a file window, whoever opened it.
#[test]
fn the_answer_of_a_file_window_is_the_persons() {
    let folders = Folders::new("window");
    let mut t = started();
    let files = Arc::new(ScriptedFiles::held());
    t.app.host = Arc::new(Host::builder(APP).files(files.clone()).build());
    folders.confine(&mut t);
    t.ok("ui.menu.invoke", json!({"command": "file.saveAs"}));
    t.frames(2);
    assert_eq!(files.open(), 1, "{}", t.app.status);
    let file = folders.outside("Chosen.glyphcraft");
    files.answer(Picked::Saved { path: file.clone(), file_type: None }).unwrap();
    t.frames(12);
    assert!(file.exists(), "{}", t.app.status);
}

/// So is the answer for a folder field of a dialog, also when a request acted while the window of the system was open. What an
/// agent types does not reach the person's dialog.
#[test]
fn the_folder_chosen_for_the_persons_dialog_is_taken() {
    let folders = Folders::new("field");
    let mut t = started();
    let files = Arc::new(ScriptedFiles::held());
    t.app.host = Arc::new(Host::builder(APP).files(files.clone()).build());
    folders.confine(&mut t);
    t.by_person();
    crate::dialogs::form::open_command(&mut t.app, &json!({"dialog": "dialog.exportUfo"})).unwrap();
    crate::dialogs::form::choose(&mut t.app, "destination", false).unwrap();
    assert_eq!(files.open(), 1, "{}", t.app.status);
    t.frames(SETTLES as usize + 1);
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "meanwhile"}}));
    files.answer(Picked::Paths(vec![folders.outside("ufo")])).unwrap();
    t.frames(2);
    let chosen = |t: &TestApp| t.app.dialogs.open.as_ref().unwrap().params()["destination"].clone();
    assert_eq!(chosen(&t), json!(folders.outside("ufo")), "{}", t.app.status);

    for (method, params) in
        [("ui.text", json!({"text": "x"})), ("ui.key", json!({"key": "x"})), ("ui.set", json!({"element": "Export Folder", "value": "x"}))]
    {
        let why = t.error(method, params);
        assert!(why.contains("the person's"), "{method}: {why}");
    }
    assert_eq!(chosen(&t), json!(folders.outside("ufo")));
}

/// The window's own commands that read a file at once.
#[test]
fn a_request_reads_no_file_outside_through_the_windows_commands() {
    let folders = Folders::new("read");
    let file = |name: &str, text: &str| {
        std::fs::write(folders.outside(name), text).unwrap();
        folders.outside(name)
    };
    let (pairs, encoding) = (file("pairs.txt", "n o\n"), file("set.enc", "n 0\n"));
    let program = file("macro.fcmacro", "{}");
    let reads = [
        ("kerning.loadPairList", json!({"path": pairs})),
        ("view.filterByEncodingFile", json!({"path": encoding})),
        ("macroPanel.open", json!({"path": program})),
        ("file.showInFinder", json!({"path": pairs})),
        ("dialog.actions", json!({"openSet": program})),
    ];
    let mut t = TestApp::new();
    folders.confine(&mut t);
    for (command, params) in reads {
        let reply = execute(&mut t, command, params);
        let said = format!("{reply} {}", t.app.status);
        assert!(said.contains("outside the read root"), "{command}: {said}");
    }
    // What the same commands do for the person: the two that need nothing else.
    for (command, path) in [("kerning.loadPairList", &pairs), ("view.filterByEncodingFile", &encoding)] {
        t.by_person();
        t.app.sent.push(Msg::Shell(craft::ui::runtime::commands::CommandRef::with_params(command, json!({"path": path}))));
        t.app.status.clear();
        t.frames(3);
        assert!(!t.app.status.contains("root"), "{command}: {}", t.app.status);
    }
}

/// An export of a request stays inside the destination, whatever the app allows the person.
#[test]
fn a_request_exports_inside_the_destination() {
    let t = TestApp::new();
    assert!(Scope::PERSON.run(|| t.app.session.export_outside()));
    assert!(!Scope::request(None).run(|| t.app.session.export_outside()));
}

/// Without roots a request leaves the person's exports as they are, also right after it.
#[test]
fn without_roots_a_request_changes_nothing_for_the_person() {
    let mut t = TestApp::new();
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "asked"}}));
    assert!(super::act(&mut t.app, |app| app.session.export_outside()));
}

/// What a request held down in a window that closed is never let go there. The request settles all the same, and what the
/// person does is theirs.
#[test]
fn a_release_for_a_closed_window_is_given_up() {
    let folders = Folders::new("closed");
    let mut t = started();
    folders.confine(&mut t);
    let open = json!({"id": 1, "method": "engine.execute", "params": {"command": "app.settings", "params": {}}});
    assert_eq!(super::handle(&mut t.app, &open)["ok"], true);
    let host = t.app.control.window.clone().unwrap();
    host.inject_text(egui::ViewportId::from_hash_of("closed"), "a");
    t.frames(SETTLES as usize);
    assert!(!host.injected_idle(), "no pass takes it");
    t.frames(super::LETS_GO as usize + SETTLES as usize);
    assert!(host.injected_idle());
    t.by_person();
    t.frames(SETTLES as usize);
    assert!(!confined(&mut t) && super::may_answer(&mut t.app));
}

/// The list of the context menu opens one when it is given a place.
#[test]
fn no_menu_opens_while_settings_are_open() {
    let folders = Folders::new("menu");
    let mut t = started();
    folders.confine(&mut t);
    t.ok("engine.execute", json!({"command": "app.settings", "params": {}}));
    t.ok("ui.contextMenu.list", json!({}));
    assert!(t.error("ui.contextMenu.list", json!({"x": 10, "y": 10})).contains("only the person"));
    assert!(t.app.context_menus.canvas.is_none());
}

pub(super) fn press_at(pressed: bool) -> egui::Event {
    egui::Event::PointerButton { pos: egui::pos2(5.0, 5.0), button: PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }
}

/// Whether what the window does now stays inside the roots.
fn confined(t: &mut TestApp) -> bool {
    super::act(&mut t.app, |_| glyphcraft_engine::file_access::current().is_some())
}

/// What `ui.inspect` says in the status line and in the message of the window, and the failures in `events.list`.
fn told(t: &mut TestApp) -> Vec<String> {
    let inspected = t.ok("ui.inspect", json!({}));
    let events = t.ok("events.list", json!({}));
    let failures = events["events"].as_array().unwrap().iter().filter_map(|e| e["error"].as_str().or(e["message"].as_str()));
    let words = [&inspected["status"], &inspected["places"]["said"]].into_iter().filter_map(Value::as_str);
    words.chain(failures).map(str::to_string).collect()
}

#[test]
fn a_failure_of_the_persons_is_not_told_to_a_request() {
    let folders = Folders::new("said");
    let file = folders.outside("private");
    std::fs::write(&file, "").unwrap();
    let mut t = started();
    t.ok("events.clear", json!({}));
    t.by_person();
    t.app.sent.push(Msg::run("file.saveAs", json!({"path": file.join("Font.glyphcraft")})));
    t.frames(12);
    let whole = told(&mut t);
    assert!(whole.len() >= 3 && whole.iter().all(|text| text.contains("private")), "without roots: {whole:?}");
    // A command of theirs that succeeds, and a failure that is no command's.
    t.app.sent.push(Msg::run("glyph.newGlyph", json!({"name": "theirs"})));
    t.frames(3);
    t.app.control.events.error("/private/x.fea is locked");
    folders.confine(&mut t);
    let confined = told(&mut t);
    assert!(!confined.is_empty() && confined.iter().all(|text| text.is_empty() || text == super::TO_THE_PERSON), "{confined:?}");
    let events = t.ok("events.list", json!({}))["events"].clone();
    let commands: Vec<&Value> = events.as_array().unwrap().iter().filter(|e| e["kind"] == "command").collect();
    let ran = |id: &str| commands.iter().any(|e| e["command"] == id);
    assert!(ran("file.saveAs") && ran("glyph.newGlyph"), "{events}");
    assert!(commands.iter().all(|e| e.get("ok").is_none() && e.get("error").is_none()), "nor which of the two failed: {events}");
}

/// Every method, asked after the person used files outside, in the engine and in the windows, some without success: no
/// answer holds the name of their folder, or of a glyph only a file there names. What is drawn is left out: a request
/// gets the elements and the picture of the window as the person sees them, but for the paths.
#[cfg(unix)]
#[test]
fn no_method_names_a_file_outside_to_a_request() {
    const MARK: &str = "zzsecret";
    const DRAWN: &[&str] = &["ui.elements", "ui.screenshot"];
    let folders = Folders::new("walk");
    let private = folders.outside("zzsecret-folder");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(private.join("rules.fea"), "sub n by zzsecretglyph;\n").unwrap();
    std::os::unix::fs::symlink(&private, folders.0.join("root/link")).unwrap();
    let mut t = started();
    t.app.host = Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::held())).build());
    let built = private.join("Out.ttf");
    for (command, params) in [
        ("file.exportStatic", json!({"destination": built, "timestamp": 0})),
        ("file.saveAs", json!({"path": private.join("Other.glyphcraft")})),
        ("file.saveAs", json!({"path": folders.0.join("root/Mine.glyphcraft")})),
        ("font.features.addFeature", json!({"tag": "liga", "code": "include(link/rules.fea);"})),
        ("file.open", json!({"path": private.join("Other.glyphcraft")})),
        ("document.activate", json!({"index": 0})),
        ("font.features.compile", json!({})),
        ("tableViewer.show", json!({"font": built})),
        ("textPreview.showExportedFonts", json!({"source": "folder", "folder": private})),
        ("audit.panel.run", json!({"profile": "outlines"})),
        ("places.go", json!({"place": "release", "page": "files", "folder": private})),
    ] {
        t.ok("engine.execute", json!({"command": command, "params": params}));
        t.frames(3);
    }
    t.by_person();
    t.app.sent.push(Msg::run("file.saveAs", json!({"path": built.join("Font.glyphcraft")})));
    t.frames(12);
    for method in ["ui.inspect", "events.list", "document.inspect"] {
        assert!(t.ok(method, json!({})).to_string().contains(MARK), "{method} tells the person");
    }

    folders.confine(&mut t);
    let getters = crate::shell::commands::MODULES.iter().flat_map(|module| module.commands).map(|command| command.id);
    let getters: Vec<&str> = getters.filter(|id| crate::shell::getters::find(id).is_some()).collect();
    let mut found = Vec::new();
    for place in [None, Some("features")] {
        if let Some(place) = place {
            go(&mut t, json!({ "place": place }));
            t.frames(12);
        }
        let methods = super::method_names().into_iter().filter(|method| !DRAWN.contains(method)).map(|method| (method, json!({})));
        let commands = getters.iter().map(|id| ("engine.execute", json!({"command": id, "params": {}})));
        for (method, params) in methods.chain(commands).collect::<Vec<_>>() {
            let reply = t.call(method, params.clone()).to_string();
            if let Some(at) = reply.find(MARK) {
                let before = reply.get(..at).unwrap_or_default().chars().count().saturating_sub(120);
                found.push(format!("{method} {params}: …{}…", reply.chars().skip(before).take(240).collect::<String>()));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// The answer the person ticked for all documents fails in a drain that is a request's.
#[test]
fn a_failure_of_an_answer_is_for_whom_pressed_its_button() {
    let folders = Folders::new("said-to-all");
    let file = folders.outside("Font.glyphcraft");
    let mut t = changed(&folders, &file);
    let mut locked = std::fs::metadata(&file).unwrap().permissions();
    locked.set_readonly(true);
    std::fs::set_permissions(&file, locked).unwrap();
    let request = Scope::request(t.app.control.roots.clone());
    for (whose, hidden) in [(Scope::PERSON, true), (request.clone(), false)] {
        assert_eq!(t.app.close_requested(), CloseDecision::Hold);
        t.ok("events.clear", json!({}));
        t.app.closing.pressed_for = t.app.closing.asked();
        t.app.closing.from_window = Some(whose);
        t.app.sent.push(Msg::Shell(CommandRef::with_params("window.closePrompt", json!({"answer": "save"}))));
        Scope::request(t.app.control.roots.clone()).run(|| t.app.drain());
        let said = t.app.status.clone();
        assert!(said.contains("was not saved"), "{said}");
        assert!(!t.app.closing.is_open());
        let events = t.ok("events.list", json!({}))["events"].clone();
        let failed = events.as_array().unwrap().iter().filter(|e| e["error"].is_string() || e["ok"] == false).count();
        assert!(if hidden { failed == 0 } else { failed >= 2 }, "{events}");
        let status = t.ok("ui.inspect", json!({}))["status"].clone();
        let own = request.run(|| glyphcraft_engine::file_access::told_error(said));
        assert_eq!(status, if hidden { json!(super::TO_THE_PERSON) } else { json!(own) });
    }
}

/// What the window does by itself is for whoever acted last. A press of the person's counts once what a request began
/// has settled, and a request that only reads changes nothing.
#[test]
fn what_follows_belongs_to_whoever_acted_last() {
    let folders = Folders::new("last");
    let mut t = TestApp::new();
    folders.confine(&mut t);
    assert!(!confined(&mut t));
    t.ok("app.state", json!({}));
    t.ok("ui.inspect", json!({}));
    t.call("engine.execute", json!({"command": "glyph.properties", "params": {}}));
    assert!(!confined(&mut t), "reading");
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "asked"}}));
    t.frames(20);
    assert!(confined(&mut t), "nobody acted since");
    t.ok("ui.move", json!({"x": 5, "y": 5}));
    t.frame_with(vec![press_at(true)]);
    assert!(confined(&mut t), "the request's move has not settled");
    t.frame_with(vec![press_at(false)]);
    t.frames(SETTLES as usize);
    assert!(!confined(&mut t), "the person's press");
}

/// Every method that only reads exists, and the methods that press or run something are not among them.
#[test]
fn the_methods_that_only_read_are_known() {
    let known = super::method_names();
    for method in super::READS {
        assert!(known.contains(method), "{method}");
    }
    for method in ["engine.execute", "ui.click", "ui.key", "ui.text", "ui.set", "ui.menu.invoke", "ui.dialog.confirm", "ui.dialog.click"] {
        assert!(known.contains(&method) && !super::READS.contains(&method), "{method}");
    }
}
