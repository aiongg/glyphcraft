#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_model::{Axis, Font, Node, NodeKind, Path as Outline, PerAxis, Shape};
use serde_json::{Value, json};

use super::{loss, state};
use crate::app::{APP, GlyphCraftApp, Msg, close, open_report};
use crate::testing::TestApp;

fn temp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Outline::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// A session with a new document whose `I` has a corner component.
fn corner() -> Session {
    let mut font = Font::new("Losses");
    font.add_glyph("_corner.one", Vec::new(), 600.0).unwrap();
    font.glyph_mut("_corner.one").unwrap().layer_mut("m01").unwrap().shapes =
        vec![lines(false, &[(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)])];
    font.glyph_mut("I").unwrap().layer_mut("m01").unwrap().shapes = vec![lines(true, &[(100.0, 0.0), (400.0, 0.0), (400.0, 500.0), (100.0, 500.0)])];
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s.execute("cornerComponent.add", &json!({"glyph": "I", "points": [[0, 0]], "corner": "_corner.one"})).unwrap();
    s
}

/// The app with [`corner`].
fn with_corner(files: Vec<Picked>) -> GlyphCraftApp {
    let host = Host::builder(APP).files(Arc::new(ScriptedFiles::answering(files))).build();
    GlyphCraftApp::with_edit_tab(corner(), Arc::new(host))
}

fn post(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.sent.push(Msg::run(id, params));
    app.drain();
}

fn answer(app: &mut GlyphCraftApp, params: Value) -> Result<Value, String> {
    app.run_now(Msg::Shell(CommandRef::with_params("window.fileQuestion", params)), false)
}

/// A person's Save As to a UFO that cannot hold corner components asks first; Cancel leaves the disk untouched, Save
/// Anyway writes, the next Save asks nothing, and a request that names the command never asks.
#[test]
fn a_lossy_save_asks_before_it_writes() {
    let dir = temp("loss-question");
    let mut app = with_corner(Vec::new());
    let ufo = dir.join("Font.ufo");
    post(&mut app, "file.saveAs", json!({"path": ufo}));
    let asked = state(&app);
    assert_eq!((&asked["kind"], &asked["format"]), (&json!("losses"), &json!("ufo")), "{asked}");
    let corner = asked["losses"].as_array().unwrap().iter().find(|l| l["what"].as_str().unwrap().starts_with("corner components")).unwrap().clone();
    assert_eq!(corner["details"], "I", "{asked}");
    assert!(!ufo.exists(), "nothing is written before the answer");
    answer(&mut app, json!({"answer": "cancel"})).unwrap();
    assert!(!ufo.exists() && app.session.active().unwrap().path.is_none());
    assert!(answer(&mut app, json!({"answer": "proceed"})).is_err(), "the question is gone");

    post(&mut app, "file.saveAs", json!({"path": ufo}));
    answer(&mut app, json!({"answer": "proceed"})).unwrap();
    assert!(ufo.join("metainfo.plist").is_file(), "{}", app.status);
    post(&mut app, "spacing.setWidth", json!({"glyphs": ["I"], "value": 610}));
    post(&mut app, "file.save", json!({}));
    assert_eq!(state(&app)["open"], false, "the UFO already left it out");
    assert!(!app.session.active().unwrap().modified(), "{}", app.status);

    let mut app = with_corner(Vec::new());
    let other = dir.join("Other.ufo");
    let reply = app.run_request(Msg::run("file.saveAs", json!({"path": other}))).unwrap();
    assert!(reply.get("losses").is_some() && other.exists(), "a request runs as given: {reply}");
    assert_eq!(state(&app)["open"], false);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file that a request names in a menu command is checked before the window asks, and the person's Save Anyway writes with
/// the rights of the request: not outside its folders when the folder leads there by then.
#[cfg(unix)]
#[test]
fn a_save_an_agent_named_is_answered_with_its_rights() {
    let dir = temp("lent-question");
    let (sub, outside) = (dir.join("root/sub"), dir.join("outside"));
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let mut t = TestApp::with(corner());
    let root = dir.join("root");
    t.app.control.roots = glyphcraft_engine::file_access::AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    let why = t.error("ui.menu.invoke", json!({"command": "file.saveAs", "params": {"path": outside.join("Font.ufo")}}));
    assert!(why.contains("outside the write root"), "{why}");
    assert_eq!(state(&t.app)["open"], false);

    let proceed = |t: &mut TestApp| {
        let command = CommandRef::with_params("window.fileQuestion", json!({"answer": "proceed"}));
        crate::control::persons(&mut t.app, |app| crate::shell::commands::run(app, &command))
    };
    let ask = |t: &mut TestApp| {
        t.ok("ui.menu.invoke", json!({"command": "file.saveAs", "params": {"path": sub.join("Font.ufo")}}));
        assert_eq!(state(&t.app)["kind"], "losses", "{}", t.app.status);
        t.by_person();
    };
    ask(&mut t);
    std::fs::remove_dir(&sub).unwrap();
    std::os::unix::fs::symlink(&outside, &sub).unwrap();
    let why = proceed(&mut t).unwrap_err();
    assert!(why.contains("An agent gave the file"), "{why}");
    assert!(!outside.join("Font.ufo").exists());

    std::fs::remove_file(&sub).unwrap();
    std::fs::create_dir(&sub).unwrap();
    ask(&mut t);
    proceed(&mut t).unwrap();
    assert!(sub.join("Font.ufo/metainfo.plist").is_file(), "{}", t.app.status);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A family can't go into one UFO: that is said at once, with what to do instead, and not after a question about what
/// would be left out. A designspace of the same font asks that question.
#[test]
fn a_family_is_refused_as_one_ufo_before_anything_is_asked() {
    let dir = temp("loss-family");
    let mut app = with_corner(Vec::new());
    app.session
        .edit("a second weight", |font| {
            font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
            let mut bold = font.default_master()?.clone();
            bold.id = "m02".into();
            bold.name = "Bold".into();
            bold.location = PerAxis::as_read(vec![900.0]);
            let masters = Arc::make_mut(&mut font.masters);
            masters[0].location = PerAxis::as_read(vec![100.0]);
            masters.push(bold);
            Ok(())
        })
        .unwrap();
    for name in ["Family.ufo", "Family.ufoz"] {
        let path = dir.join(name);
        post(&mut app, "file.saveAs", json!({"path": path}));
        assert_eq!(state(&app)["open"], false, "{name}: {}", app.status);
        assert!(app.status.contains("designspace") && !app.status.contains("not supported"), "{name}: {}", app.status);
        assert!(!path.exists());
    }
    post(&mut app, "file.saveAs", json!({"path": dir.join("Family.designspace")}));
    assert_eq!(state(&app)["kind"], "losses", "{}", app.status);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An answer allows what the question listed, and nothing a script added to the document since.
#[test]
fn a_change_behind_the_question_asks_again() {
    let dir = temp("loss-changed");
    let mut app = with_corner(Vec::new());
    let ufo = dir.join("Font.ufo");
    post(&mut app, "file.saveAs", json!({"path": ufo}));
    post(&mut app, "glyph.newGlyph", json!({"name": "L"}));
    post(&mut app, "path.addRectangle", json!({"glyph": "L", "x": 0, "y": 0, "width": 300, "height": 500}));
    post(&mut app, "cornerComponent.add", json!({"glyph": "L", "points": [[0, 0]], "corner": "_corner.one"}));
    assert!(answer(&mut app, json!({"answer": "proceed"})).is_err());
    assert!(!ufo.exists());
    assert_eq!(state(&app)["kind"], "losses", "{}", app.status);
    answer(&mut app, json!({"answer": "proceed"})).unwrap();
    assert!(ufo.join("metainfo.plist").is_file(), "{}", app.status);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The answer about what a save leaves out goes to the font it was asked about, also from behind another one. Once that
/// font was closed, nothing is written and that is said.
#[test]
fn the_answer_goes_to_the_font_that_was_saved() {
    let dir = temp("loss-font");
    for closed in [false, true] {
        let mut app = with_corner(Vec::new());
        let asked = app.session.active().unwrap().id;
        let ufo = dir.join(format!("Font-{closed}.ufo"));
        post(&mut app, "file.saveAs", json!({"path": ufo}));
        assert_eq!(state(&app)["kind"], "losses", "{}", app.status);
        post(&mut app, "file.new", json!({}));
        assert_ne!(app.session.active().unwrap().id, asked);
        if closed {
            post(&mut app, "document.activate", json!({"index": 0}));
            post(&mut app, "file.close", json!({"discard": true}));
            let error = answer(&mut app, json!({"answer": "proceed"})).unwrap_err();
            assert!(error.contains("was closed meanwhile"), "{error}");
        } else {
            answer(&mut app, json!({"answer": "proceed"})).unwrap();
            assert_eq!(app.session.active().unwrap().id, asked);
        }
        assert_eq!(ufo.exists(), !closed, "{}", app.status);
        assert!(app.session.documents().iter().all(|d| d.id == asked || d.path.is_none()), "the other font is not written");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Save in the close question asks too: Cancel keeps the document open and unsaved, Save Anyway saves and closes it.
#[test]
fn saving_from_the_close_question_asks_too() {
    let dir = temp("loss-close");
    let ufo = dir.join("Font.ufo");
    let picked = || Picked::Saved { path: ufo.clone(), file_type: None };
    let mut app = with_corner(vec![picked(), picked()]);
    for proceed in [false, true] {
        assert!(close::fired(&mut app, &CommandRef::with_params("file.close", json!({}))));
        app.closing.from_window = Some(glyphcraft_engine::file_access::Scope::PERSON);
        app.sent.push(Msg::Shell(CommandRef::with_params("window.closePrompt", json!({"answer": "save"}))));
        // The first pass asks the save picker; the next runs the save with its answer.
        app.drain();
        app.drain();
        assert_eq!(state(&app)["kind"], "losses", "{}", app.status);
        assert!(app.closing.is_open() && app.closing.saving() && !ufo.exists());
        answer(&mut app, json!({"answer": if proceed { "proceed" } else { "cancel" }})).unwrap();
        assert!(!app.closing.is_open(), "{}", app.status);
        assert_eq!(app.session.documents().len(), usize::from(!proceed), "{}", app.status);
        assert_eq!(ufo.exists(), proceed);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The question a person's Save opened has the path of a changed file the code stopped including. A request confined to
/// the font's folder does not get it from `ui.inspect`, nor from what is said when the person's Write fails.
#[test]
fn a_request_is_told_of_included_files_only_what_it_may_know() {
    use glyphcraft_engine::file_access::{AutomationRoots, confine};
    let base = temp("includes-asked");
    let (inside, private) = (base.join("font"), base.join("private"));
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(private.join("x.fea"), "# old\n").unwrap();
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    let run = |app: &mut GlyphCraftApp, id: &str, params: Value| app.run_request(Msg::run(id, params)).unwrap();
    let entry = |code: &str| json!({"kind": "feature", "name": "liga", "code": code});
    run(&mut app, "font.features.addFeature", json!({"tag": "liga", "code": "include(../private/x.fea);"}));
    run(&mut app, "file.saveAs", json!({"path": inside.join("Font.glyphcraft")}));
    run(&mut app, "font.features.setIncluded", json!({"include": "../private/x.fea", "code": "# new\n"}));
    run(&mut app, "font.features.setCode", entry("# none"));
    post(&mut app, "file.save", json!({}));
    let person = state(&app);
    assert_eq!(person["kind"], "includes", "{person}");
    assert!(person["includes"][0]["include"].as_str().unwrap().contains("x.fea"), "{person}");
    let roots = AutomationRoots::new(Some(&inside), Some(&inside)).unwrap().unwrap();
    let told = confine(Some(&roots), || state(&app));
    assert_eq!(told["includes"].as_array().map(Vec::len), Some(1), "{told}");
    assert!(!told.to_string().contains("private") && !told.to_string().contains("x.fea"), "{told}");

    let mut locked = std::fs::metadata(private.join("x.fea")).unwrap().permissions();
    locked.set_readonly(true);
    std::fs::set_permissions(private.join("x.fea"), locked).unwrap();
    let failed = answer(&mut app, json!({"answer": "proceed"})).unwrap_err();
    assert!(failed.contains("private") && app.status.contains("private"), "{failed}");
    let ask = |app: &mut GlyphCraftApp, method: &str, params: Value| crate::control::handle(app, &json!({"method": method, "params": params}));
    let read = |app: &mut GlyphCraftApp| ["ui.inspect", "app.state", "events.list"].map(|method| ask(app, method, json!({}))["result"].clone());
    assert!(read(&mut app).iter().all(|told| told.to_string().contains("private")), "without roots a request is told");
    app.control.roots = Some(roots);
    let told = read(&mut app).map(|told| told.to_string());
    for told in &told {
        assert!(!told.contains("private/x.fea"), "{told}");
    }
    let [inspected, stated, _] = &told;
    assert!([inspected, stated].iter().all(|told| told.contains("a message for the person")), "{told:?}");
    // The answer that failed is a command that ran, and no more.
    let events = read(&mut app)[2]["events"].clone();
    let answered = events.as_array().unwrap().iter().find(|e| e["command"] == "window.fileQuestion").unwrap();
    assert!(answered.get("ok").is_none() && answered.get("error").is_none(), "{answered}");
    // Its own failure it gets, and the person's stays the person's.
    let own = ask(&mut app, "engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "A"}}));
    let own = own["error"].as_str().unwrap();
    let [inspected, _, events] = read(&mut app);
    assert!(inspected["status"].as_str().unwrap().contains(own), "{inspected}");
    let list = events["events"].as_array().unwrap();
    assert!(list.iter().any(|e| e["error"] == own) && !events.to_string().contains("private/x.fea"), "{events}");
    let _ = std::fs::remove_dir_all(&base);
}

/// A collection of two fonts in `dir`.
fn collection(dir: &Path) -> PathBuf {
    let mut s = Session::with_document();
    let (ttf, ttc) = (dir.join("One.ttf"), dir.join("Two.ttc"));
    s.execute("file.exportStatic", &json!({"destination": ttf, "timestamp": 0})).unwrap();
    s.execute("collection.pack", &json!({"fonts": [ttf, ttf], "output": ttc})).unwrap();
    ttc
}

/// File › Open… of a collection lists its fonts and opens the chosen ones, each view-only until Save As.
#[test]
fn a_collection_lists_its_fonts_and_opens_the_chosen_one() {
    let dir = temp("collection");
    let ttc = collection(&dir);
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    assert!(app.run_request(Msg::run("file.open", json!({"path": ttc}))).is_err(), "a request without face is refused");
    assert_eq!(state(&app)["open"], false);

    post(&mut app, "file.open", json!({"path": ttc}));
    let asked = state(&app);
    assert_eq!((&asked["kind"], asked["members"].as_array().map(Vec::len)), (&json!("collection"), Some(2)), "{asked}");
    assert!(answer(&mut app, json!({"answer": "proceed", "faces": [7]})).is_err());
    assert_eq!(app.session.documents().len(), 1);
    answer(&mut app, json!({"answer": "proceed", "faces": [1]})).unwrap();
    assert_eq!(app.session.documents().len(), 2, "{}", app.status);
    let doc = app.session.active().unwrap();
    assert_eq!((doc.collection_face(), doc.view_only()), (Some(1), true));
    assert!(open_report::notice(&app).is_some_and(|n| n.view_only));

    let native = dir.join("Second.glyphcraft");
    app.run_request(Msg::run("file.saveAs", json!({"path": native}))).unwrap();
    assert!(!app.session.active().unwrap().view_only());
    assert_eq!(open_report::notice(&app), None, "the mark goes after Save As");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The questions and the open warnings' bar and list show in the window; whatever warnings an open gives are listed.
#[test]
fn the_dialogs_and_the_notice_show() {
    let dir = temp("file-dialogs");
    let ttc = collection(&dir);
    let mut t = TestApp::new();
    t.app.sent.push(Msg::run("file.open", json!({"path": ttc})));
    t.frames(3);
    assert_eq!(t.ok("ui.inspect", json!({}))["fileQuestion"]["kind"], "collection");
    answer(&mut t.app, json!({"answer": "proceed", "faces": [0, 1]})).unwrap();
    open_report::after_run(&mut t.app, "file.open", &json!({"viewOnly": true, "warnings": ["first thing", "second thing"]}));
    t.frames(3);
    let report = t.ok("ui.inspect", json!({}))["openReport"].clone();
    assert_eq!((&report["warnings"], &report["notice"]), (&json!(["first thing", "second thing"]), &json!(true)), "{report}");
    t.app.sent.push(Msg::Shell(CommandRef::with_params("file.openReport", json!({}))));
    t.frames(3);
    assert_eq!(t.ok("ui.inspect", json!({}))["openReport"]["open"], true);
    t.app.sent.push(Msg::Shell(CommandRef::with_params("file.openReport", json!({"dismiss": true}))));
    t.frames(3);
    let report = t.ok("ui.inspect", json!({}))["openReport"].clone();
    assert_eq!((&report["open"], &report["notice"]), (&json!(false), &json!(false)), "{report}");
    assert_eq!(t.app.view.file_questions.first(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A list much longer than the window scrolls to its last row, and only the list scrolls: the sentence above it stays.
#[test]
fn a_long_list_of_warnings_scrolls_under_its_sentence() {
    let mut t = TestApp::new();
    let long = "with many words ".repeat(25);
    let mut warnings: Vec<String> = (0..300).map(|n| format!("thing {n} {long}")).collect();
    warnings.push("the very last one".into());
    open_report::after_run(&mut t.app, "file.open", &json!({"viewOnly": false, "warnings": warnings}));
    t.app.sent.push(Msg::Shell(CommandRef::with_params("file.openReport", json!({}))));
    t.frames(5);
    let shows = |t: &TestApp, words: &str| {
        t.frames.texts().iter().find(|run| run.text.contains(words) && run.clip.intersects(run.rect)).map(|run| run.rect.intersect(run.clip).center())
    };
    let first = shows(&t, "hing 0 with").expect("the first row shows");
    assert!(shows(&t, "gave these warnings").is_some());
    assert!(shows(&t, "very last one").is_none());
    for _ in 0..40 {
        t.ok("ui.wheel", json!({"x": first.x, "y": first.y, "dy": -100}));
        t.frames(3);
    }
    assert!(shows(&t, "very last one").is_some(), "the list ends with its last row");
    assert!(shows(&t, "gave these warnings").is_some(), "the sentence stays");
}

/// The report names at most 256 glyphs and counts the rest; the window names fewer still. The items after the hundredth
/// are shown: one of them can say how many values the report does not name.
#[test]
fn a_loss_says_how_many_glyphs_it_does_not_name() {
    let names = |n: usize| (0..n).map(|i| format!("g{i}")).collect::<Vec<_>>();
    let more = |entry: Value| {
        let loss = loss(&entry);
        (loss.named.len(), loss.more)
    };
    assert_eq!(more(json!({"what": "keys", "entries": 3000, "glyphs": names(256), "glyphCount": 3000})), (100, 2900));
    assert_eq!(more(json!({"what": "keys", "entries": 101, "glyphs": names(101)})), (100, 1));
    assert_eq!(more(json!({"what": "keys", "entries": 2, "glyphs": names(2)})), (2, 0));
    assert_eq!(more(json!({"what": "keys", "entries": 1})), (0, 0));
    assert_eq!(more(json!({"what": "values", "entries": 102, "items": names(102)})), (102, 0));
    assert_eq!(more(json!({"what": "values", "entries": 600, "items": names(600)})), (500, 100));
}
