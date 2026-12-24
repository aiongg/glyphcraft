//! No request reads or writes outside the automation roots, however it comes about, and the person is never confined: each
//! way to a file is gone twice, once by a request and once by the person.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::shell::app::ShellApp as _;
use craft::ui::shell::embed::CloseDecision;
use egui::PointerButton;
use glyphcraft_engine::file_access::{AutomationRoots, Scope};
use serde_json::{Value, json};

use super::SETTLES;
use crate::app::{APP, Msg};
use crate::places::testing::{drag, started};
use crate::testing::TestApp;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Who {
    Request,
    Person,
}

/// `outside` beside `root`, the folder of both automation roots.
struct Folders(PathBuf);

impl Folders {
    fn new(name: &str) -> Folders {
        let base = std::env::temp_dir().join(format!("glyphcraft-ui-scope-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for folder in ["root", "outside"] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        Folders(base)
    }

    fn outside(&self, name: &str) -> PathBuf {
        self.0.join("outside").join(name)
    }

    fn confine(&self, t: &mut TestApp) {
        let root = self.0.join("root");
        t.app.control.roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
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

/// The middle of the button `name` of the window's question, and its element.
fn button(t: &mut TestApp, name: &str) -> (egui::Pos2, String) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let found = all["elements"].as_array().unwrap().iter().rfind(|e| e["role"] == "button" && e["label"] == name);
    let found = found.unwrap_or_else(|| panic!("no `{name}` in {all}"));
    let [x0, y0, x1, y1]: [f32; 4] = serde_json::from_value(found["rect"].clone()).unwrap();
    (egui::pos2((x0 + x1) / 2.0, (y0 + y1) / 2.0), found["id"].as_str().unwrap().to_string())
}

fn press(t: &mut TestApp, who: Who, name: &str) {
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
            let mut read = glyphcraft_engine::Session::default();
            read.execute("file.open", &json!({"path": file})).unwrap();
            let written = read.font().unwrap().glyph("changed").is_some();
            assert_eq!(written, who == Who::Person, "{way}, {who:?}: {}", t.app.status);
        }
    }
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

/// What the window does by itself is for whoever acted last. A press of the person's counts once what a request began
/// has settled, and a request that only reads changes nothing.
#[test]
fn what_follows_belongs_to_whoever_acted_last() {
    let folders = Folders::new("last");
    let mut t = TestApp::new();
    folders.confine(&mut t);
    let confined = |t: &mut TestApp| super::act(&mut t.app, |_| glyphcraft_engine::file_access::current().is_some());
    assert!(!confined(&mut t));
    t.ok("app.state", json!({}));
    t.ok("ui.inspect", json!({}));
    assert!(!confined(&mut t), "reading");
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "asked"}}));
    t.frames(20);
    assert!(confined(&mut t), "nobody acted since");
    t.ok("ui.move", json!({"x": 5, "y": 5}));
    let at = egui::pos2(5.0, 5.0);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    t.frame_with(vec![press(true)]);
    assert!(confined(&mut t), "the request's move has not settled");
    t.frame_with(vec![press(false)]);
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
