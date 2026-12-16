//! Recovered documents (`file.openRecovered`, `project.openRecovered`), `file.listVersions` and
//! `file.revertToSaved`, cycling the active document, and stepping the current glyph in Edit View
//! text (H6.test.6).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::recovery;
use glyphcraft_model::Font;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-recovery-navigation-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn has_glyph(s: &Session, name: &str) -> bool {
    s.font().unwrap().glyph(name).is_some()
}

/// A font with one glyph added to the starting font, written as a recovery copy.
fn write_copy(dir: &Path, name: &str, glyph: &str) -> (PathBuf, Font) {
    let mut work = Session::with_document();
    run(&mut work, "glyph.newGlyph", json!({"name": glyph}));
    let font = work.font().unwrap().clone();
    let path = dir.join(name);
    std::fs::write(&path, recovery::encode(&font).unwrap()).unwrap();
    (path, font)
}

#[test]
fn a_recovered_copy_opens_with_its_edits_unsaved_and_without_a_file() {
    let dir = folder("open");
    let (copy, font) = write_copy(&dir, "copy.glyphcraft", "recoveredGlyph");
    let mut s = Session::with_document();
    let r = run(&mut s, "file.openRecovered", json!({"path": copy, "title": "Work\u{7}\u{0}ing"}));
    assert_eq!(r["title"], "Working", "control characters are dropped from the title");
    assert_eq!(r["glyphs"].as_u64(), Some(font.glyphs.len() as u64));
    assert_eq!(r["path"], Value::Null);
    assert_eq!(s.documents().len(), 2);
    assert_eq!(r["document"].as_u64(), Some(s.doc().unwrap().id), "the recovered document is the active one");
    assert!(has_glyph(&s, "recoveredGlyph"));
    assert!(s.doc().unwrap().modified(), "recovered work counts as unsaved");
    assert!(s.doc().unwrap().path.is_none());
    assert!(copy.exists(), "the copy itself stays until the app removes it");
    // A blank title leaves the default.
    let r = run(&mut s, "file.openRecovered", json!({"path": copy, "title": "   "}));
    assert!(!r["title"].as_str().unwrap().trim().is_empty());
}

#[test]
fn a_recovered_copy_with_an_original_saves_there_and_revert_drops_its_edits() {
    let dir = folder("original");
    let original = dir.join("Original.glyphcraft");
    let plain = Session::with_document().font().unwrap().clone();
    std::fs::write(&original, recovery::encode(&plain).unwrap()).unwrap();
    let before = std::fs::read(&original).unwrap();
    let (copy, _) = write_copy(&dir, "copy.glyphcraft", "recoveredGlyph");

    let mut s = Session::new();
    let r = run(&mut s, "file.openRecovered", json!({"path": copy, "original": original}));
    assert_eq!(Path::new(r["path"].as_str().unwrap()), original);
    assert!(s.doc().unwrap().modified() && has_glyph(&s, "recoveredGlyph"));
    // Save is refused until forced, and the file stays as it was.
    assert!(s.execute("file.save", &json!({})).is_err());
    assert_eq!(std::fs::read(&original).unwrap(), before);

    // Revert puts the original's font back: the edits go, the flag clears, and one undo brings them back.
    let r = run(&mut s, "file.revertToSaved", json!({}));
    assert_eq!(r["glyphs"].as_u64(), Some(plain.glyphs.len() as u64));
    assert!(!has_glyph(&s, "recoveredGlyph") && !s.doc().unwrap().modified());
    run(&mut s, "edit.undo", json!({}));
    assert!(has_glyph(&s, "recoveredGlyph") && s.doc().unwrap().modified());
    assert!(s.execute("file.revertToSaved", &json!({})).is_ok());
    assert!(s.execute("file.revertToSaved", &json!({})).is_err(), "nothing is left to revert");

    // The original is open now, so a copy of the same file opens without it.
    let mut t = Session::new();
    run(&mut t, "file.open", json!({"path": original}));
    let r = run(&mut t, "file.openRecovered", json!({"path": copy, "original": original}));
    assert_eq!(r["path"], Value::Null);
    assert_eq!(t.documents().len(), 2);
}

#[test]
fn a_copy_that_is_not_a_font_is_refused_and_opens_nothing() {
    let dir = folder("hostile");
    let mut s = Session::with_document();
    let write = |name: &str, bytes: &[u8]| {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    };
    let bad = [
        write("garbage.glyphcraft", b"\x1f\x8bnot a font"),
        write("other.glyphcraft", b"{\"format\": \"nothing of ours\"}"),
        write("empty.glyphcraft", b""),
        dir.join("missing.glyphcraft"),
    ];
    for path in &bad {
        assert!(s.execute("file.openRecovered", &json!({"path": path})).is_err(), "{}", path.display());
        assert!(s.execute("project.openRecovered", &json!({"path": path})).is_err(), "{}", path.display());
    }
    assert!(s.execute("file.openRecovered", &json!({})).is_err());
    assert!(s.execute("project.openRecovered", &json!({})).is_err());
    assert_eq!(s.documents().len(), 1, "no document was opened");
    assert!(s.projects().is_empty(), "no project was opened");
}

#[test]
fn recover_documents_answers_for_the_one_asked_about() {
    let dir = folder("answers");
    let mut s = Session::new();
    // A session with no folder of copies has none.
    assert_eq!(run(&mut s, "app.recoverDocuments", json!({}))["pending"], json!([]));
    s.recovery_start(Some(Box::new(recovery::Copies::at(&dir).unwrap())));
    assert_eq!(run(&mut s, "app.recoverDocuments", json!({}))["pending"], json!([]));
    for bad in [json!({"answer": "maybe"}), json!({"answer": 3})] {
        assert!(s.execute("app.recoverDocuments", &bad).is_err(), "{bad}");
    }
    assert!(s.execute("app.recoverDocuments", &json!({"answer": "recover", "key": "nothing-here"})).is_err());
    assert_eq!(s.documents().len(), 0);
}

#[test]
fn revert_to_saved_is_refused_without_unsaved_changes_and_is_one_undo_step() {
    let dir = folder("revert");
    let mut s = Session::with_document();
    assert!(s.execute("file.revertToSaved", &json!({})).is_err(), "a fresh document has no unsaved changes");
    run(&mut s, "glyph.newGlyph", json!({"name": "extra"}));
    let r = run(&mut s, "file.revertToSaved", json!({}));
    assert!(r["glyphs"].as_u64().is_some());
    assert!(!has_glyph(&s, "extra") && !s.doc().unwrap().modified());
    run(&mut s, "edit.undo", json!({}));
    assert!(has_glyph(&s, "extra"), "reverting is one undo step");

    // A saved document returns to its last saved state, whatever came after.
    let file = dir.join("font.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": file}));
    run(&mut s, "glyph.newGlyph", json!({"name": "later"}));
    run(&mut s, "glyph.newGlyph", json!({"name": "later2"}));
    assert!(s.doc().unwrap().modified());
    run(&mut s, "file.revertToSaved", json!({}));
    assert!(has_glyph(&s, "extra") && !has_glyph(&s, "later") && !s.doc().unwrap().modified());
    assert!(Session::new().execute("file.revertToSaved", &json!({})).is_err(), "no document, nothing to revert");
}

#[test]
fn list_versions_is_empty_without_a_file_or_a_folder_and_names_documents_by_id() {
    let dir = folder("versions");
    let mut s = Session::with_document();
    assert_eq!(run(&mut s, "file.listVersions", json!({}))["versions"], json!([]), "a session without a versions folder");
    s.set_versions_dir(Some(dir.join("Versions")));
    assert_eq!(run(&mut s, "file.listVersions", json!({}))["versions"], json!([]), "a document that was never saved");
    run(&mut s, "settings.set", json!({"id": "user.useVersions", "value": true}));
    run(&mut s, "file.saveAs", json!({"path": dir.join("font.glyphcraft")}));
    for glyph in ["one", "two"] {
        run(&mut s, "glyph.newGlyph", json!({"name": glyph}));
        run(&mut s, "file.save", json!({}));
    }
    let first = s.doc().unwrap().id;
    let list = run(&mut s, "file.listVersions", json!({}))["versions"].as_array().unwrap().clone();
    assert_eq!(list.len(), 2);
    assert!(list[0]["savedAt"].as_u64() >= list[1]["savedAt"].as_u64(), "newest first");
    assert!(list.iter().all(|v| v["bytes"].as_u64().unwrap() > 0));
    // A second, unsaved document has none of its own; the first is reached by its id.
    run(&mut s, "file.new", json!({}));
    assert_eq!(run(&mut s, "file.listVersions", json!({}))["versions"], json!([]));
    assert_eq!(run(&mut s, "file.listVersions", json!({"document": first}))["versions"].as_array().unwrap().len(), 2);
    assert!(s.execute("file.listVersions", &json!({"document": 9999})).is_err());
    assert!(s.execute("file.listVersions", &json!({"document": -1})).is_err());
    // The listing changes nothing in either document.
    assert!(!s.doc().unwrap().modified());
}

fn three_documents() -> Session {
    let mut s = Session::new();
    for name in ["First", "Second", "Third"] {
        s.add_document(Font::new(name), None).unwrap();
    }
    s
}

#[test]
fn show_next_and_previous_cycle_the_active_document_in_open_order() {
    let mut s = three_documents();
    run(&mut s, "document.activate", json!({"index": 0}));
    let mut seen = Vec::new();
    for _ in 0..4 {
        let r = run(&mut s, "document.showNext", json!({}));
        seen.push((r["index"].as_u64().unwrap(), r["title"].as_str().unwrap().to_string()));
    }
    let indices: Vec<u64> = seen.iter().map(|(i, _)| *i).collect();
    assert_eq!(indices, [1, 2, 0, 1], "after the last comes the first");
    assert_eq!(seen[0].1, s.documents()[1].title);
    assert_eq!(s.doc().unwrap().id, s.documents()[1].id);

    run(&mut s, "document.activate", json!({"index": 0}));
    let indices: Vec<u64> = (0..4).map(|_| run(&mut s, "document.showPrevious", json!({}))["index"].as_u64().unwrap()).collect();
    assert_eq!(indices, [2, 1, 0, 2], "before the first comes the last");

    // Next then previous returns to where it started, and neither touches the documents.
    run(&mut s, "document.activate", json!({"index": 1}));
    run(&mut s, "document.showNext", json!({}));
    assert_eq!(run(&mut s, "document.showPrevious", json!({}))["index"], 1);
    assert!(s.documents().iter().all(|d| !d.modified()));
    assert_eq!(s.documents().len(), 3);
}

#[test]
fn show_next_with_one_document_stays_and_with_none_is_refused() {
    let mut s = Session::with_document();
    assert_eq!(run(&mut s, "document.showNext", json!({}))["index"], 0);
    assert_eq!(run(&mut s, "document.showPrevious", json!({}))["index"], 0);
    assert!(Session::new().execute("document.showNext", &json!({})).is_err());
    assert!(Session::new().execute("document.showPrevious", &json!({})).is_err());
    // Closing the active document leaves the cycle over the rest.
    let mut s = three_documents();
    run(&mut s, "document.activate", json!({"index": 1}));
    run(&mut s, "file.close", json!({"discard": true}));
    assert_eq!(s.documents().len(), 2);
    let a = run(&mut s, "document.showNext", json!({}))["index"].as_u64().unwrap();
    let b = run(&mut s, "document.showNext", json!({}))["index"].as_u64().unwrap();
    assert_eq!(a + b, 1, "the two remaining documents alternate");
}

/// The glyph order of a new font: `.notdef`, `space`, A-Z, a-z.
fn glyph_text(s: &mut Session, glyphs: &[&str], cursor: usize) -> Value {
    run(s, "editView.setText", json!({"glyphs": glyphs}));
    run(s, "editView.setCursor", json!({"index": cursor}))
}

#[test]
fn glyph_steps_follow_the_glyph_order_and_stop_at_the_ends() {
    let mut s = Session::with_document();
    let order: Vec<String> = s.font().unwrap().glyphs.iter().map(|g| g.name.to_string()).collect();
    let (first, last) = (order.first().unwrap().clone(), order.last().unwrap().clone());
    let revision = s.doc().unwrap().revision;

    glyph_text(&mut s, &["A", "B"], 0);
    let at = order.iter().position(|n| n == "A").unwrap();
    let t = run(&mut s, "editView.nextGlyph", json!({}));
    assert_eq!((t["items"].clone(), t["current"].clone()), (json!([order[at + 1], "B"]), json!(order[at + 1])));
    let t = run(&mut s, "editView.previousGlyph", json!({}));
    assert_eq!(t["items"], json!(["A", "B"]));
    let t = run(&mut s, "editView.previousGlyph", json!({}));
    assert_eq!(t["current"], json!(order[at - 1]), "only the current glyph changes");
    assert_eq!(t["items"][1], "B");

    // No wrap at either end.
    glyph_text(&mut s, &[first.as_str()], 0);
    assert_eq!(run(&mut s, "editView.previousGlyph", json!({}))["items"], json!([first]));
    glyph_text(&mut s, &[last.as_str()], 0);
    assert_eq!(run(&mut s, "editView.nextGlyph", json!({}))["items"], json!([last]));

    // Stepping is a text edit, not a font edit.
    assert_eq!(s.doc().unwrap().revision, revision);
    assert!(!s.doc().unwrap().modified());
}

#[test]
fn visible_glyph_steps_follow_the_listed_glyphs_and_a_placeholder_is_inserted_at_a_place() {
    let mut s = Session::with_document();
    glyph_text(&mut s, &["B"], 0);
    let listed = json!(["A", "B", "C"]);
    let t = run(&mut s, "editView.previousVisibleGlyph", json!({"listed": listed}));
    assert_eq!(t["current"], "A");
    // At the first listed glyph nothing changes.
    let t = run(&mut s, "editView.previousVisibleGlyph", json!({"listed": listed}));
    assert_eq!(t["current"], "A");
    run(&mut s, "editView.nextVisibleGlyph", json!({"listed": listed}));
    let t = run(&mut s, "editView.nextVisibleGlyph", json!({"listed": listed}));
    assert_eq!(t["current"], "C");
    let t = run(&mut s, "editView.nextVisibleGlyph", json!({"listed": listed}));
    assert_eq!(t["current"], "C", "at the last listed glyph nothing changes");
    // A glyph that is not listed steps to the last (previous) or the first (next) listed.
    glyph_text(&mut s, &["Z"], 0);
    assert_eq!(run(&mut s, "editView.previousVisibleGlyph", json!({"listed": listed}))["current"], "C");
    glyph_text(&mut s, &["Z"], 0);
    assert_eq!(run(&mut s, "editView.nextVisibleGlyph", json!({"listed": listed}))["current"], "A");
    // An unknown glyph in the list is refused and the text stays.
    glyph_text(&mut s, &["Z"], 0);
    assert!(s.execute("editView.nextVisibleGlyph", &json!({"listed": ["nosuch"]})).is_err());
    assert_eq!(run(&mut s, "editView.getText", json!({}))["items"], json!(["Z"]));
    // Without `listed` it walks the glyph order.
    let t = run(&mut s, "editView.nextVisibleGlyph", json!({}));
    assert_ne!(t["current"], "Z");

    // A placeholder is inserted where `at` says and keeps the text's other items.
    glyph_text(&mut s, &["A", "B"], 0);
    let t = run(&mut s, "edit.addPlaceholder", json!({"at": 1}));
    assert_eq!(t["items"], json!(["A", {"placeholder": true}, "B"]));
    assert!(Session::new().execute("editView.nextGlyph", &json!({})).is_err());
}
