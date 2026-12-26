//! The answer of a file window belongs to the font or project it was opened for, whatever happened meanwhile.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::AutomationRoots;
use glyphcraft_engine::plugins::fixtures;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::{ANYWHERE, PICKED};
use crate::app::about::About;
use crate::app::{APP, GlyphCraftApp, Msg};
use crate::places::testing::started;

/// The app over the fonts Other and Asked, Asked in front, with their ids in that order. File windows stay open until
/// they are answered.
fn two() -> (GlyphCraftApp, Arc<ScriptedFiles>, [u64; 2]) {
    let mut session = Session::new();
    for family in ["Other", "Asked"] {
        session.add_document(Font::new(family), None).unwrap();
    }
    let ids = [0, 1].map(|i| session.documents()[i].id);
    assert_eq!(session.active().unwrap().id, ids[1]);
    let files = Arc::new(ScriptedFiles::held());
    let host = Host::builder(APP).files(files.clone()).build();
    (GlyphCraftApp::with_edit_tab(session, Arc::new(host)), files, ids)
}

fn run(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.run_now(Msg::run(id, params), false).unwrap_or_else(|e| panic!("{id}: {e}"));
}

/// Fires a command as a menu row does; one without its path opens the file window.
fn fire(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.sent.push(GlyphCraftApp::route(CommandRef::with_params(id, params)));
    app.drain();
}

/// Brings the font at `index` to the front.
fn front(app: &mut GlyphCraftApp, index: usize) {
    run(app, "document.activate", json!({ "index": index }));
}

fn active(app: &GlyphCraftApp) -> u64 {
    app.session.active().unwrap().id
}

/// The path and the revision of each open font.
fn stand(app: &GlyphCraftApp) -> Vec<(u64, Option<PathBuf>, u64)> {
    app.session.documents().iter().map(|d| (d.id, d.path.clone(), d.revision)).collect()
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Each command that asks for a file: its answer names the font or the project that was in front when it asked, though
/// another font is by then, and waits while a drag runs. Those that are about no font go on without one.
#[test]
fn every_answer_names_what_it_was_asked_about() {
    for (id, param) in PICKED {
        let (mut app, files, [_, asked]) = two();
        let manifest = r#"{"id":"org.test.toy","name":"Toy Format","version":"1","kind":"format","extensions":["toy"]}"#;
        app.session.extensions_mut().registry.install_bytes(&fixtures::returning_abi(2, manifest, "{}"), None).unwrap();
        run(&mut app, "file.newProject", json!({}));
        let project = app.session.projects().last().unwrap().id;
        front(&mut app, 1);
        let params = match *id {
            "file.exportWithModule" => json!({ "module": "org.test.toy" }),
            "file.print" => json!({ "saveAs": true }),
            "attributes.addAttribute" => json!({ "attribute": "patternImage" }),
            _ => json!({}),
        };
        assert!(app.picks.ask(&app.host, &app.session, &CommandRef::with_params(*id, params)), "{id} asks for a file");
        front(&mut app, 0);
        files.answer(Picked::Paths(vec!["/glyphcraft-test/answer".into()])).unwrap();
        let mut failed = Vec::new();
        let early = app.picks.poll(&app.host, false, &mut failed);
        assert_eq!(early.is_empty(), !ANYWHERE.contains(id), "{id}: {early:?}");
        let mut came = app.picks.poll(&app.host, true, &mut failed);
        came.extend(early);
        assert!(failed.is_empty() && !app.picks.waiting(), "{id}: {failed:?}");
        let [msg] = came.as_slice() else { panic!("{id}: {came:?}") };
        let (about, inner) = match msg {
            Msg::For(about, inner) => (Some(about), &**inner),
            msg => (None, msg),
        };
        let (Msg::Run(command) | Msg::Shell(command)) = inner else { panic!("{id}: {inner:?}") };
        assert_eq!(command.id, *id);
        assert!(!command.params[*param].is_null(), "{id}: {command:?}");
        match about {
            None => assert!(ANYWHERE.contains(id), "{id} goes to whichever font is in front"),
            Some(About::Font { id: font, .. }) => assert_eq!(*font, asked, "{id}"),
            Some(About::Project { id: of, .. }) => {
                assert!(id.starts_with("project."), "{id}");
                assert_eq!((*of, &command.params["project"]), (project, &json!(project)), "{id}");
            }
        }
    }
}

/// A file window that could not be shown is told in words, without the cause as the code writes it.
#[test]
fn a_file_window_that_does_not_open_is_told_in_words() {
    for id in ["file.saveAs", "file.save", "file.open"] {
        let (mut app, files, _) = two();
        fire(&mut app, id, json!({}));
        files.answer(Picked::Unavailable("no window to show the dialog on".into())).unwrap();
        app.drain();
        assert!(!app.picks.waiting(), "{id}");
        assert!(app.status.contains("file window could not be opened"), "{id}: {}", app.status);
        assert!(!app.status.contains("Unavailable") && !app.status.contains("no window to show"), "{id}: {}", app.status);
    }
}

/// What a file is chosen for is done to the font that asked, or shown for it: with nothing in between, with another font in
/// front, and not at all once that font was closed. No other font changes.
#[test]
fn the_font_that_asked_gets_the_answer() {
    let dir = temp("times");
    let art = dir.join("A.svg");
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 500 700"><rect x="0" y="0" width="90" height="700"/></svg>"#;
    std::fs::write(&art, svg).unwrap();
    for (id, saves) in [("file.saveAs", true), ("file.save", true), ("file.importOutlines", false)] {
        for meanwhile in ["nothing", "another font", "closed"] {
            let told = format!("{id}, {meanwhile}");
            let (mut app, files, [_, asked]) = two();
            fire(&mut app, id, json!({}));
            assert_eq!(files.open(), 1, "{told}: {}", app.status);
            match meanwhile {
                "another font" => front(&mut app, 0),
                "closed" => run(&mut app, "file.close", json!({ "discard": true })),
                _ => {}
            }
            let before = stand(&app);
            let to = dir.join(format!("{id}-{}.glyphcraft", meanwhile.len()));
            files.answer(if saves { Picked::Saved { path: to.clone(), file_type: None } } else { Picked::Paths(vec![art.clone()]) }).unwrap();
            app.drain();
            let changed: Vec<u64> = stand(&app).into_iter().filter(|now| !before.contains(now)).map(|(id, ..)| id).collect();
            if meanwhile == "closed" {
                assert_eq!(changed, [0; 0], "{told}: {}", app.status);
                assert!(!to.exists(), "{told}");
                assert!(app.status.contains("was closed meanwhile"), "{told}: {}", app.status);
                assert!(app.importing.is_none(), "{told}");
            } else if saves {
                assert_eq!((changed.as_slice(), active(&app)), ([asked].as_slice(), asked), "{told}: {}", app.status);
                assert!(to.exists(), "{told}: {}", app.status);
            } else {
                // The window shows the file before that font changes.
                let window = app.importing.as_ref().map(|importing| importing.doc);
                assert_eq!((changed.as_slice(), active(&app), window), ([0; 0].as_slice(), asked, Some(asked)), "{told}: {}", app.status);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two fonts wait for a name at once: each is written to its own file, whichever answer comes first.
#[test]
fn two_open_windows_each_keep_their_font() {
    let dir = temp("two");
    let saved = |path: &Path| Picked::Saved { path: path.to_path_buf(), file_type: None };
    let family = |path: &Path| {
        let mut s = Session::new();
        s.execute("file.open", &json!({ "path": path })).unwrap();
        s.font().unwrap().family_name.clone()
    };
    for together in [false, true] {
        let (mut app, files, _) = two();
        let [asked, other] = ["Asked", "Other"].map(|name| dir.join(format!("{name}-{together}.glyphcraft")));
        fire(&mut app, "file.saveAs", json!({}));
        front(&mut app, 0);
        fire(&mut app, "file.saveAs", json!({}));
        assert_eq!(files.open(), 2);
        // The newest window is answered first.
        files.answer(saved(&other)).unwrap();
        if !together {
            app.drain();
        }
        files.answer(saved(&asked)).unwrap();
        app.drain();
        if together {
            assert!(app.picks.waiting(), "one answer at a time");
            app.drain();
        }
        assert_eq!([family(&asked), family(&other)], ["Asked", "Other"], "{}", app.status);
        let paths: Vec<_> = app.session.documents().iter().map(|d| d.path.clone().unwrap()).collect();
        assert_eq!(paths, [other, asked]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A save waits for the window to say so. Its font shows from then on, so what is pressed meanwhile is for the font one
/// sees.
#[test]
fn the_font_of_a_save_that_waits_is_in_front() {
    let dir = temp("waits");
    let to = dir.join("Asked.glyphcraft");
    let mut t = started();
    let files = Arc::new(ScriptedFiles::held());
    t.app.host = Arc::new(Host::builder(APP).files(files.clone()).build());
    let asked = active(&t.app);
    t.app.sent.push(Msg::run("file.saveAs", json!({})));
    t.frames(2);
    assert_eq!(files.open(), 1, "{}", t.app.status);
    run(&mut t.app, "file.new", json!({}));
    t.frames(3);
    assert_ne!(active(&t.app), asked);
    files.answer(Picked::Saved { path: to.clone(), file_type: None }).unwrap();
    t.frame();
    assert!(t.app.held.waits() && !to.exists(), "the save waits: {}", t.app.status);
    assert_eq!(active(&t.app), asked);
    t.frames(10);
    assert!(!t.app.held.waits() && to.exists(), "{}", t.app.status);
    assert_eq!(active(&t.app), asked);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two answers are there at once. What is pressed while the save of the first font waits is for that font, which shows.
#[test]
fn what_is_pressed_while_one_of_two_saves_waits_is_for_its_font() {
    let dir = temp("both");
    let mut t = started();
    let files = Arc::new(ScriptedFiles::held());
    t.app.host = Arc::new(Host::builder(APP).files(files.clone()).build());
    let first = active(&t.app);
    t.app.sent.push(Msg::run("file.saveAs", json!({})));
    t.frames(2);
    run(&mut t.app, "file.new", json!({}));
    let second = active(&t.app);
    t.app.sent.push(Msg::run("file.saveAs", json!({})));
    t.frames(2);
    assert_eq!(files.open(), 2, "{}", t.app.status);
    // The newest window is answered first.
    for name in ["Second", "First"] {
        files.answer(Picked::Saved { path: dir.join(format!("{name}.glyphcraft")), file_type: None }).unwrap();
    }
    t.frame();
    assert!(t.app.held.waits(), "{}", t.app.status);
    assert_eq!(active(&t.app), first);
    t.app.sent.push(Msg::run("glyph.newGlyph", json!({"name": "pressed"})));
    t.frames(20);
    let has = |id: u64| t.app.session.documents().iter().find(|d| d.id == id).unwrap().font.glyph("pressed").is_some();
    assert_eq!([has(first), has(second)], [true, false], "{}", t.app.status);
    assert!(["First", "Second"].iter().all(|name| dir.join(format!("{name}.glyphcraft")).exists()), "{}", t.app.status);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A save of the person's goes where the person said, also when a request arrives while it waits, or before the window
/// took the answer of the file window.
#[test]
fn a_request_does_not_confine_a_save_of_the_person() {
    let dir = temp("person");
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    for answered in [false, true] {
        let to = dir.join(format!("{answered}.glyphcraft"));
        let mut t = started();
        let files = Arc::new(ScriptedFiles::held());
        t.app.host = Arc::new(Host::builder(APP).files(files.clone()).build());
        t.by_person();
        if answered {
            t.app.sent.push(Msg::run("file.saveAs", json!({})));
            t.frames(2);
            files.answer(Picked::Saved { path: to.clone(), file_type: None }).unwrap();
        } else {
            t.app.sent.push(Msg::run("file.saveAs", json!({ "path": to })));
            t.frame();
            assert!(t.app.held.waits() && !to.exists(), "{}", t.app.status);
        }
        t.confine(AutomationRoots::new(Some(&root), Some(&root)).unwrap());
        t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "asked"}}));
        t.ok("ui.move", json!({"x": 5, "y": 5}));
        t.frames(12);
        assert!(to.exists(), "answered: {answered}: {}", t.app.status);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A format typed into the Save As window of a UFO decides, though the window leaves the ending of its file type behind it.
/// A file of that name is asked about by the window, opened again with the name; cancelled there, nothing is written. A file
/// that has both endings and was chosen in the window is the one that is written.
#[test]
fn a_typed_ending_decides_what_save_as_writes() {
    let dir = temp("typed");
    let (typed, meant) = (dir.join("Copy.glyphcraft.ufo"), dir.join("Copy.glyphcraft"));
    let saved = |path: &Path| Picked::Saved { path: path.to_path_buf(), file_type: None };
    let (mut app, files, _) = two();
    run(&mut app, "file.saveAs", json!({ "path": dir.join("Asked.ufo") }));

    fire(&mut app, "file.saveAs", json!({}));
    files.answer(saved(&typed)).unwrap();
    app.drain();
    assert_eq!(app.session.active().unwrap().path.as_deref(), Some(meant.as_path()), "{}", app.status);
    assert!(meant.is_file() && !typed.exists());

    run(&mut app, "file.saveAs", json!({ "path": dir.join("Asked.ufo"), "force": "path" }));
    std::fs::write(&meant, "of somebody else").unwrap();
    for replaces in [false, true] {
        fire(&mut app, "file.saveAs", json!({}));
        files.answer(saved(&typed)).unwrap();
        app.drain();
        assert_eq!((files.open(), std::fs::read(&meant).unwrap().as_slice()), (1, b"of somebody else".as_slice()), "{}", app.status);
        let again = files.requests().pop().unwrap();
        assert_eq!((again.file_name.as_deref(), again.directory.as_deref()), (Some("Copy.glyphcraft"), Some(dir.as_path())));
        assert_eq!((again.suggested_extension.as_deref(), again.filters[0].extensions[0].as_str()), (Some("glyphcraft"), "glyphcraft"));
        files.answer(if replaces { saved(&meant) } else { Picked::Cancelled }).unwrap();
        app.drain();
        assert!(!app.picks.waiting() && !typed.exists());
        assert_eq!(std::fs::read(&meant).unwrap() != b"of somebody else", replaces, "{}", app.status);
    }

    run(&mut app, "file.saveAs", json!({ "path": typed }));
    run(&mut app, "file.saveAs", json!({ "path": dir.join("Asked.ufo"), "force": "path" }));
    fire(&mut app, "file.saveAs", json!({}));
    files.answer(saved(&typed)).unwrap();
    app.drain();
    assert_eq!(app.session.active().unwrap().path.as_deref(), Some(typed.as_path()), "{}", app.status);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The bar and the questions call a document by its whole file name when the title alone names a file of another format.
#[test]
fn the_shown_name_tells_the_format_of_a_name_with_two_endings() {
    let dir = temp("shown");
    let (mut app, ..) = two();
    for (file, shown) in [("Copy.ufo", "Copy"), ("Copy.glyphcraft.ufo", "Copy.glyphcraft.ufo"), ("Copy 1.2.ufo", "Copy 1.2")] {
        run(&mut app, "file.saveAs", json!({ "path": dir.join(file) }));
        assert_eq!(app.session.active().unwrap().shown_name(), shown);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project that was closed gets nothing either.
#[test]
fn a_closed_project_is_named() {
    let (mut app, ..) = two();
    let about = About::Project { id: u64::MAX, title: "Family".into() };
    let error =
        app.apply_msg(Msg::For(about, Box::new(Msg::run("project.save", json!({ "path": "/glyphcraft-test/a.glyphcraftproject" }))))).unwrap_err();
    assert!(error.contains("“Family” was closed meanwhile"), "{error}");
}
