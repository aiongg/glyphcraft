//! Commands on a thread of their own while the window goes on.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::beside::About;
use glyphcraft_engine::save_beside::SaveRun;
use glyphcraft_engine::{EngineError, Session, work};
use serde_json::{Value, json};

const COMMAND: &str = "glyph.addGlyphs";

fn params() -> Value {
    json!({ "text": "a.one a.two", "keepNames": true })
}

fn with_glyph() -> Session {
    let mut s = Session::with_document();
    s.execute("glyph.newGlyph", &json!({ "name": "before" })).unwrap();
    s
}

/// A command that is stopped or fails leaves the very font there was, with its steps of Undo and of Redo, and the font can be
/// changed again.
#[test]
fn a_stopped_command_leaves_the_font_as_it_was() {
    let mut s = with_glyph();
    s.execute("glyph.newGlyph", &json!({ "name": "undone" })).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    let (font, steps, redo) = (Arc::clone(&s.active().unwrap().font), s.undo_len(), s.active().unwrap().history.redo.len());
    let fails = || Err(EngineError::Internal("halfway".into()));
    for stopped in [true, false] {
        let job = s.begin_beside(COMMAND).unwrap();
        let ended = std::thread::spawn(move || {
            let token = work::Token::new();
            work::with(Arc::clone(&token), None, || {
                job.run(true, |s| {
                    s.execute(COMMAND, &params())?;
                    if stopped { token.cancel().then_some(Value::Null).ok_or(EngineError::Cancelled) } else { fails() }
                })
            })
        });
        let done = s.end_beside(ended.join().unwrap());
        assert_eq!(matches!(done, Err(EngineError::Cancelled)), stopped, "{done:?}");
        let doc = s.active().unwrap();
        assert!(Arc::ptr_eq(&doc.font, &font));
        assert_eq!((s.undo_len(), doc.history.redo.len()), (steps, redo));
        assert!(!s.is_away(doc.id));
    }
    s.execute("edit.redo", &json!({})).unwrap();
    assert!(s.font().unwrap().glyph("undone").is_some());
}

/// A finished command gives the font it gives in place, as one step of Undo, and the change is unsaved.
#[test]
fn a_finished_command_is_one_step_of_undo() {
    let (mut s, mut place) = (with_glyph(), with_glyph());
    let (font, steps) = (Arc::clone(&s.active().unwrap().font), s.undo_len());
    let job = s.begin_beside(COMMAND).unwrap();
    let ended = std::thread::spawn(move || job.run(false, |s| s.execute(COMMAND, &params()))).join().unwrap();
    let reply = s.end_beside(ended).unwrap();
    assert_eq!(reply, place.execute(COMMAND, &params()).unwrap());
    assert_eq!(*s.font().unwrap(), *place.font().unwrap());
    assert!(s.active().unwrap().modified());
    assert_eq!(s.undo_len(), steps + 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(*s.font().unwrap(), *font);
}

/// Meanwhile whatever would change, save or close the font is refused whole, a step of a batch too, and another font is free.
#[test]
fn a_font_a_command_works_on_takes_no_change() {
    let mut s = with_glyph();
    s.execute("file.new", &json!({})).unwrap();
    s.execute("document.activate", &json!({ "index": 0 })).unwrap();
    let (font, steps, refused) = (Arc::clone(&s.active().unwrap().font), s.undo_len(), s.refused_away());
    let job = s.begin_beside(COMMAND).unwrap();
    let path = std::env::temp_dir().join(format!("glyphcraft-beside-{}.glyphcraft", std::process::id()));
    let add = json!({ "name": "meanwhile" });
    for (command, params) in [
        ("glyph.newGlyph", add.clone()),
        ("command.batch", json!({ "steps": [{ "command": "glyph.newGlyph", "params": add }] })),
        ("edit.undo", json!({})),
        ("file.close", json!({})),
        ("file.saveAs", json!({ "path": path })),
    ] {
        assert!(s.execute(command, &params).is_err(), "{command}");
        assert!(Arc::ptr_eq(&s.active().unwrap().font, &font), "{command}");
        assert_eq!(s.undo_len(), steps, "{command}");
    }
    assert!(!path.exists());
    assert!(s.begin("Drag").is_err() && s.begin_beside(COMMAND).is_err());
    assert!(s.refused_away() > refused);
    s.take_refused_about();
    let about = json!({ "steps": [{ "command": "glyph.setNote", "params": { "glyphs": ["before"], "note": "typed" } }] });
    assert!(s.execute("command.batch", &about).is_err());
    assert_eq!(s.take_refused_about(), About::glyphs(["before"]), "what the refused change was about");
    s.execute("document.activate", &json!({ "index": 1 })).unwrap();
    s.execute("glyph.newGlyph", &json!({ "name": "other" })).unwrap();

    s.end_beside(job.run(false, |s| s.execute(COMMAND, &params()))).unwrap();
    s.execute("document.activate", &json!({ "index": 0 })).unwrap();
    let has = |s: &Session, name: &str| s.font().unwrap().glyph(name).is_some();
    assert!(has(&s, "a.one") && !has(&s, "meanwhile") && !has(&s, "other"));
    s.execute("glyph.newGlyph", &json!({ "name": "meanwhile" })).unwrap();
}

/// A save that began before the command and ends after it: the file has the font as the save began, the command's change is
/// unsaved, and the next save finds its own file.
#[test]
fn a_save_that_ends_after_a_command_keeps_both() {
    let path = std::env::temp_dir().join(format!("glyphcraft-beside-save-{}.glyphcraft", std::process::id()));
    let mut s = with_glyph();
    s.execute("file.saveAs", &json!({ "path": path })).unwrap();
    s.execute("glyph.newGlyph", &json!({ "name": "saved" })).unwrap();
    let save = s.begin_save("file.save", &json!({})).unwrap();
    let job = s.begin_beside(COMMAND).unwrap();
    let SaveRun::Ended(saved) = save.run() else { panic!("nothing is asked") };
    s.end_beside(job.run(false, |s| s.execute(COMMAND, &params()))).unwrap();
    s.end_save(*saved).unwrap();
    assert!(s.active().unwrap().modified() && s.font().unwrap().glyph("a.one").is_some());
    let mut again = Session::new();
    again.execute("file.open", &json!({ "path": path })).unwrap();
    assert!(again.font().unwrap().glyph("saved").is_some() && again.font().unwrap().glyph("a.one").is_none());
    s.execute("file.save", &json!({})).unwrap();
    assert!(!s.active().unwrap().modified());
    std::fs::remove_file(&path).unwrap();
}

/// What was typed is left out when the glyph or the pair it was for was changed meanwhile, and only then: a feature, a layer or an
/// anchor can have the name of a glyph.
#[test]
fn what_was_typed_is_about_its_glyphs_and_pairs() {
    let mut s = with_glyph();
    s.execute("glyph.newGlyph", &json!({ "name": "zero" })).unwrap();
    let master = s.font().unwrap().masters[0].id.clone();
    let before = Arc::clone(&s.active().unwrap().font);
    s.execute("glyph.setNote", &json!({ "glyphs": ["zero"], "note": "made" })).unwrap();
    s.execute("kerning.setPair", &json!({ "left": "before", "right": "zero", "value": -20, "master": master })).unwrap();
    let after = Arc::clone(&s.active().unwrap().font);
    for (params, changed) in [
        (json!({ "kind": "feature", "index": 0, "name": "zero", "code": "sub a by b;" }), None),
        (json!({ "glyph": "before", "layer": master, "name": "zero" }), None),
        (json!({ "glyph": "zero", "value": 1 }), Some("zero")),
        (json!({ "glyphs": ["before", "zero"], "value": 1 }), Some("zero")),
        (json!({ "steps": [{ "command": "glyph.setNote", "params": { "glyph": "zero" } }] }), Some("zero")),
        (json!({ "left": "before", "right": "zero", "master": master, "value": 1 }), Some("before zero")),
        (json!({ "pairs": [{ "left": "before", "right": "zero" }], "master": master, "value": 1 }), Some("before zero")),
        (json!({ "left": "@before", "right": "zero", "master": master, "value": 1 }), None),
        (json!({ "left": "before", "right": "before", "master": master, "value": 1 }), None),
        (json!({ "left": true, "right": true }), None),
    ] {
        assert_eq!(About::of("glyph.setNote", &params).changed(&before, &after).as_deref(), changed, "{params}");
    }
    let rename = json!({ "steps": [{ "command": "glyph.setNote", "params": {} }, { "command": "glyph.rename", "params": {} }] });
    for (command, params, last) in [
        ("glyph.rename", json!({}), true),
        ("font.features.rename", json!({}), true),
        ("font.features.addFeature", json!({}), true),
        ("font.axes.reorder", json!({}), true),
        ("command.batch", rename, true),
        ("font.features.setCode", json!({}), false),
        ("glyph.setNote", json!({}), false),
        ("anchor.add", json!({}), false),
    ] {
        assert_eq!(About::of(command, &params).comes_last(), last, "{command}");
    }
}

/// A macro that is being recorded gets what ran on a copy for an export, at the place where the export was asked for, and nothing of
/// one that was stopped.
#[test]
fn a_recorded_macro_has_the_exports_where_they_were_asked_for() {
    for done in [true, false] {
        let mut s = with_glyph();
        s.execute("script.recordMacro", &json!({ "action": "start" })).unwrap();
        s.execute("glyph.newGlyph", &json!({ "name": "first" })).unwrap();
        let mut copy = s.for_export().unwrap();
        copy.execute(COMMAND, &params()).unwrap();
        s.execute("glyph.newGlyph", &json!({ "name": "meanwhile" })).unwrap();
        s.end_export(copy, done);
        let recorded = s.extensions().recording.clone().unwrap().finish("m");
        let steps: Vec<(&str, &Value)> = recorded.steps.iter().map(|step| (step.command.as_str(), &step.params)).collect();
        let (first, last) = (json!({ "name": "first" }), json!({ "name": "meanwhile" }));
        let export = params();
        let mut expected = vec![("glyph.newGlyph", &first), (COMMAND, &export), ("glyph.newGlyph", &last)];
        if !done {
            expected.remove(1);
        }
        assert_eq!(steps, expected);
    }
}

/// A font that was opened in a copy comes into the session as if it was opened there: a number of its own, unchanged, in front, and
/// one of the recent ones. The font that was there keeps what was done to it meanwhile.
#[test]
fn a_font_opened_in_a_copy_comes_in_whole() {
    let folder = std::env::temp_dir().join(format!("glyphcraft-end-opening-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Other.glyphcraft");
    with_glyph().execute("file.saveAs", &json!({ "path": path })).unwrap();
    let mut s = with_glyph();
    let here = s.active().unwrap().id;
    s.execute("script.recordMacro", &json!({ "action": "start" })).unwrap();
    let mut copy = s.for_opening();
    let open = json!({ "path": path });
    assert!(s.reads_a_font(&open));
    copy.execute("file.open", &open).unwrap();
    s.execute("glyph.newGlyph", &json!({ "name": "meanwhile" })).unwrap();
    let new = s.end_opening(copy).unwrap();
    assert_ne!(new, here);
    let doc = s.active().unwrap();
    assert_eq!((doc.id, doc.title.as_str(), doc.modified()), (new, "Other", false));
    assert!(doc.font.glyph("before").is_some());
    assert!(s.documents().iter().find(|doc| doc.id == here).unwrap().font.glyph("meanwhile").is_some());
    assert!(!s.reads_a_font(&open), "it is open");
    let recorded = s.extensions().recording.clone().unwrap().finish("m");
    let steps: Vec<&str> = recorded.steps.iter().map(|step| step.command.as_str()).collect();
    assert_eq!(steps, ["glyph.newGlyph", "file.open"], "the glyph is for the font that was there");
    let failed = s.for_opening();
    assert!(s.end_opening(failed).is_none());
    assert_eq!(s.documents().len(), 2);
    let _ = std::fs::remove_dir_all(&folder);
}
