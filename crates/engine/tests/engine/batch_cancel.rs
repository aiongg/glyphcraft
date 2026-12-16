//! A batch that is cancelled or fails leaves nothing: not a change of a module step, not a file a step wrote.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::rc::Rc;

use base64::Engine as _;
use glyphcraft_engine::{Result, Session, work};
use glyphcraft_plugins::fixtures;
use glyphcraft_testkit::{rect, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Runs the batch and cancels it when step `n` (counting from 1) has reported its progress.
fn cancelled_after_step(s: &mut Session, steps: Value, n: usize) -> Result<Value> {
    let token = work::Token::new();
    let stop = token.clone();
    let seen = std::cell::Cell::new(0usize);
    let report: work::Report = Rc::new(move |_, _, _: &str| {
        seen.set(seen.get() + 1);
        if seen.get() == n {
            stop.cancel();
        }
    });
    work::with(token, Some(report), || s.execute("command.batch", &json!({"steps": steps})))
}

#[test]
fn a_module_filter_in_a_cancelled_batch_changes_nothing() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 300.0, 50.0), "closed": true}));
    let square = {
        let mut other = Session::with_document();
        run(&mut other, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0), "closed": true}));
        serde_json::to_value(&other.font().unwrap().glyph("A").unwrap().layers[0].shapes).unwrap()
    };
    let manifest = r#"{"id":"org.test.square","name":"Square","version":"1","kind":"filter"}"#;
    let module = fixtures::returning(manifest, &json!({"shapes": square, "log": ["squared"]}).to_string());
    run(&mut s, "plugin.installFromFile", json!({"dataBase64": base64::engine::general_purpose::STANDARD.encode(module), "name": "square.wasm"}));
    let before = s.inspect();
    let undo_before = s.doc().unwrap().history.undo.len();

    let steps = json!([
        {"command": "plugin.runFilter", "params": {"id": "org.test.square", "glyphs": ["A"]}},
        {"command": "glyph.newGlyph", "params": {"name": "two.test"}},
    ]);
    let result = cancelled_after_step(&mut s, steps.clone(), 1);
    assert!(result.as_ref().is_err_and(|e| e.to_string().contains("cancelled")), "{result:?}");
    assert_eq!(s.inspect(), before);
    assert_eq!(s.doc().unwrap().history.undo.len(), undo_before);
    assert!(s.font().unwrap().glyph("two.test").is_none());
    assert!(s.batch_is_idle());

    // Uncancelled, the same batch changes the glyph in one undo step.
    run(&mut s, "command.batch", json!({"steps": steps}));
    assert_eq!(s.doc().unwrap().history.undo.len(), undo_before + 1);
    assert_ne!(s.inspect(), before);
}

#[test]
fn a_batch_cancelled_or_failed_after_an_export_leaves_no_file_and_restores_a_replaced_one() {
    let dir = temp_dir("batch-cancel-files");
    let mut s = Session::with_document();
    let new_file = dir.join("new.glyphcraft");
    let folder = dir.join("made.ufo");
    let old_file = dir.join("old.glyphcraft");
    std::fs::write(&old_file, b"the file as it was").unwrap();

    let steps = json!([
        {"command": "file.saveAs", "params": {"path": new_file}},
        {"command": "file.saveAs", "params": {"path": folder}},
        {"command": "file.saveAs", "params": {"path": old_file}},
        {"command": "glyph.newGlyph", "params": {"name": "two.test"}},
    ]);
    let before = s.inspect();
    let result = cancelled_after_step(&mut s, steps.clone(), 3);
    assert!(result.as_ref().is_err_and(|e| e.to_string().contains("cancelled")), "{result:?}");
    assert_eq!(s.inspect(), before);
    assert!(!new_file.exists() && !folder.exists(), "the files and the folder the steps made are gone");
    assert_eq!(std::fs::read(&old_file).unwrap(), b"the file as it was");

    // A failing last step takes the earlier files back as well.
    let mut failing = steps.as_array().unwrap().clone();
    failing.pop();
    failing.push(json!({"command": "glyph.newGlyph", "params": {"name": 7}}));
    let e = s.execute("command.batch", &json!({"steps": failing})).unwrap_err().to_string();
    assert!(e.contains("step 3"), "{e}");
    assert!(!new_file.exists() && !folder.exists());
    assert_eq!(std::fs::read(&old_file).unwrap(), b"the file as it was");

    // A batch that finishes keeps its files.
    let mut fine = steps.as_array().unwrap().clone();
    fine.pop();
    run(&mut s, "command.batch", json!({"steps": fine}));
    assert!(new_file.exists() && folder.exists());
    assert_ne!(std::fs::read(&old_file).unwrap(), b"the file as it was");
    std::fs::remove_dir_all(&dir).unwrap();
}
