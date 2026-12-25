//! Text tabs, sample strings, display strings and the glyphs they show: `editView.setSampleText`,
//! `editView.stepSampleText`, `editView.openDisplayStrings`, `editView.storeDisplayStrings`, and sessions that follow
//! renamed and removed glyphs through batches, previews, undo and Revert to Saved.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn text(s: &mut Session, tab: &str) -> Value {
    run(s, "editView.getText", json!({"tab": tab}))
}

fn items(s: &mut Session, tab: &str) -> Value {
    text(s, tab)["items"].clone()
}

/// Leaves only the group One (`n/Placeholder n`, `HO\nHO`) and the group Two (`AV`) in the settings.
fn two_groups(s: &mut Session) {
    let groups = s.query("settings.listSampleStrings", &json!({})).unwrap()["groups"].as_array().unwrap().len();
    for _ in 0..groups {
        run(s, "settings.removeSampleStringGroup", json!({"group": 0}));
    }
    run(s, "settings.addSampleStringGroup", json!({"name": "One", "strings": ["n/Placeholder n", "HO\\nHO"]}));
    run(s, "settings.addSampleStringGroup", json!({"name": "Two", "strings": ["AV"]}));
}

#[test]
fn sample_strings_step_through_all_groups_and_wrap() {
    let mut s = Session::with_document();
    two_groups(&mut s);
    run(&mut s, "editView.setText", json!({"text": "XYZ"}));

    let t = run(&mut s, "editView.stepSampleText", json!({}));
    assert_eq!(t["items"], json!(["n", {"placeholder": true}, "n"]), "the first string, in place of the whole text");
    assert_eq!(t["sample"], json!({"index": 0, "group": "One", "string": "n/Placeholder n"}));
    let t = run(&mut s, "editView.stepSampleText", json!({}));
    assert_eq!(t["items"], json!(["H", "O", {"lineBreak": true}, "H", "O"]), "\\n is a line break");
    assert_eq!(run(&mut s, "editView.stepSampleText", json!({}))["sample"], json!({"index": 2, "group": "Two", "string": "AV"}));
    assert_eq!(run(&mut s, "editView.stepSampleText", json!({}))["sample"]["index"], 0, "past the end comes the first");
    assert_eq!(run(&mut s, "editView.stepSampleText", json!({"forward": false}))["sample"]["index"], 2, "before the first comes the last");

    // Each tab goes on from its own string, and one with none yet starts at the end it steps from.
    assert_eq!(run(&mut s, "editView.stepSampleText", json!({"tab": "b", "forward": false}))["sample"]["index"], 2);
    assert_eq!(run(&mut s, "editView.setSampleText", json!({"tab": "b", "index": 1}))["items"].as_array().unwrap().len(), 5);
    assert_eq!(run(&mut s, "editView.stepSampleText", json!({"tab": "b", "forward": false}))["sample"]["index"], 0);
    assert_eq!(items(&mut s, "1"), json!(["A", "V"]));

    // A string of the settings given as text counts as that string; another one is shown but has no place.
    assert_eq!(run(&mut s, "editView.setSampleText", json!({"text": "HO\\nHO"}))["sample"]["index"], 1);
    let t = run(&mut s, "editView.setSampleText", json!({"text": "Q\\nQ"}));
    assert_eq!((t["items"].clone(), t["sample"].clone()), (json!(["Q", {"lineBreak": true}, "Q"]), Value::Null));
    assert_eq!(run(&mut s, "editView.stepSampleText", json!({}))["sample"]["index"], 0);
}

#[test]
fn stepping_goes_on_from_the_same_string_after_the_settings_changed() {
    let mut s = Session::with_document();
    two_groups(&mut s);
    run(&mut s, "editView.setSampleText", json!({"index": 1}));
    run(&mut s, "settings.setSampleStrings", json!({"group": "One", "strings": ["B", "n/Placeholder n", "HO\\nHO"]}));
    assert_eq!(run(&mut s, "editView.stepSampleText", json!({}))["sample"], json!({"index": 3, "group": "Two", "string": "AV"}));

    // The string is gone: forward takes the first, backward the last.
    run(&mut s, "settings.removeSampleStringGroup", json!({"group": "Two"}));
    assert_eq!(run(&mut s, "editView.stepSampleText", json!({}))["sample"]["string"], "B");
    run(&mut s, "editView.setSampleText", json!({"index": 0}));
    run(&mut s, "settings.setSampleStrings", json!({"group": "One", "strings": ["C", "D"]}));
    assert_eq!(run(&mut s, "editView.stepSampleText", json!({"forward": false}))["sample"]["string"], "D");
}

#[test]
fn sample_strings_without_stored_ones_and_refused_requests() {
    let mut s = Session::with_document();
    // Nothing stored: the built-in strings.
    let built_in = s.query("settings.listSampleStrings", &json!({})).unwrap()["groups"][0]["strings"][0].clone();
    assert_eq!(run(&mut s, "editView.stepSampleText", json!({}))["sample"]["string"], built_in);

    two_groups(&mut s);
    run(&mut s, "editView.setSampleText", json!({"index": 2}));
    let before = text(&mut s, "1");
    for p in [json!({}), json!({"index": 3}), json!({"index": -1}), json!({"index": 0, "text": "A"}), json!({"text": "a".repeat(4097)})] {
        assert!(s.execute("editView.setSampleText", &p).is_err(), "{p}");
    }
    for _ in 0..2 {
        run(&mut s, "settings.removeSampleStringGroup", json!({"group": 0}));
    }
    assert!(s.execute("editView.stepSampleText", &json!({})).is_err(), "no strings at all");
    assert_eq!(text(&mut s, "1"), before);
}

#[test]
fn display_strings_open_as_tabs_and_are_stored_back() {
    let mut s = Session::with_document();
    let unreadable = format!("/{}", "x".repeat(256));
    run(&mut s, "document.setDisplayStrings", json!({"strings": ["A/B.alt C", unreadable, "A".repeat(10_001)]}));
    run(&mut s, "editView.setText", json!({"tab": "9", "text": "Z"}));
    run(&mut s, "editView.setText", json!({"tab": "side", "text": "Y"}));

    let r = run(&mut s, "editView.openDisplayStrings", json!({}));
    assert_eq!(r["tabs"], json!([{"tab": "10", "string": 0}, {"tab": "11", "string": 2}]));
    let warnings: Vec<&str> = r["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap()).collect();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings[0].contains("string 2 cannot be read") && warnings[1].contains("string 3 holds more than 10000"), "{warnings:?}");
    let t = text(&mut s, "10");
    assert_eq!((t["items"].clone(), t["cursor"].clone()), (json!(["A", "B.alt", "C"]), json!(0)));
    assert_eq!(items(&mut s, "11").as_array().unwrap().len(), 10_000);
    assert_eq!(items(&mut s, "9"), json!(["Z"]), "tabs that exist stay");

    // Refused requests store nothing.
    for tabs in [json!(["10", "none"]), json!(["10", 10]), json!([true])] {
        assert!(s.execute("editView.storeDisplayStrings", &json!({"tabs": tabs})).is_err(), "{tabs}");
    }
    assert_eq!(run(&mut s, "document.displayStrings", json!({}))["strings"].as_array().unwrap().len(), 3);

    let r = run(&mut s, "editView.storeDisplayStrings", json!({}));
    assert_eq!(r["strings"], json!(["Z", "A/B.alt C", "A".repeat(10_000), "Y"]), "numbers by value, then names");
    assert_eq!((r["changed"].clone(), r["written"].clone()), (json!(true), json!(true)));
    let r = run(&mut s, "editView.storeDisplayStrings", json!({"tabs": ["side", 10]}));
    assert_eq!(r["strings"], json!(["Y", "A/B.alt C"]), "the order given");
    assert_eq!(run(&mut s, "document.displayStrings", json!({}))["strings"], r["strings"]);
    assert_eq!(run(&mut s, "editView.storeDisplayStrings", json!({"tabs": ["side", 10]}))["changed"], false);
    let doc = s.doc().unwrap();
    assert!(doc.history.undo.is_empty() && !doc.modified(), "no undo step, no unsaved change");

    run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Write DisplayStrings", "value": false}));
    let r = run(&mut s, "editView.storeDisplayStrings", json!({}));
    assert_eq!((r["strings"].clone(), r["written"].clone()), (json!([]), json!(false)));
    assert_eq!(run(&mut s, "document.displayStrings", json!({}))["strings"], json!([]));
}

#[test]
fn display_strings_past_the_tab_limit_open_no_tab() {
    let mut s = Session::with_document();
    run(&mut s, "document.setDisplayStrings", json!({"strings": vec!["A"; 256]}));
    run(&mut s, "editView.setText", json!({"tab": "x", "text": "B"}));
    let r = run(&mut s, "editView.openDisplayStrings", json!({}));
    assert_eq!(r["tabs"].as_array().unwrap().len(), 255);
    assert!(r["warnings"][0].as_str().unwrap().contains("only the first 255"), "{}", r["warnings"]);
}

/// A new font with `x.aa.bb` and `x.bb.aa`, and tab 1 showing `A x.aa.bb ▯ x.bb.aa B` with the second and third item
/// selected.
fn swappable() -> Session {
    let mut s = Session::with_document();
    for name in ["x.aa.bb", "x.bb.aa"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": []}));
    }
    // Swapping the names of two equal glyphs would leave the font as it was.
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["x.bb.aa"], "value": 345}));
    run(&mut s, "editView.setText", json!({"text": "A/x.aa.bb/Placeholder/x.bb.aa B"}));
    run(&mut s, "editView.setCursor", json!({"index": 1, "selectionLength": 2, "glyph": "x.aa.bb"}));
    s
}

fn swap() -> Value {
    json!({"glyphs": ["x.aa.bb", "x.bb.aa"], "find": "^x\\.(..)\\.(..)$", "replace": "x.\\2.\\1", "regex": true})
}

#[test]
fn a_swap_of_two_names_is_followed_and_undone() {
    let mut s = swappable();
    let before = text(&mut s, "1");
    let r = run(&mut s, "edit.findAndReplace", swap());
    assert_eq!(r["renamed"].as_array().unwrap().len(), 2, "{r}");
    let t = text(&mut s, "1");
    assert_eq!(t["items"], json!(["A", "x.bb.aa", {"placeholder": true}, "x.aa.bb", "B"]));
    assert_eq!((t["current"].clone(), t["selection"].clone(), t["cursor"].clone()), (json!("x.bb.aa"), json!([1, 3]), before["cursor"].clone()));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(text(&mut s, "1"), before);
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(text(&mut s, "1"), t);
}

#[test]
fn a_batch_sees_new_names_at_once_and_a_failing_one_changes_no_text() {
    let mut s = swappable();
    let before = text(&mut s, "1");
    let steps = json!([
        {"command": "edit.findAndReplace", "params": swap()},
        {"command": "editView.setText", "params": {"tab": "new", "glyphs": ["x.aa.bb"]}},
        {"command": "glyph.rename", "params": {"glyph": "x.aa.bb", "newName": "x.cc"}},
    ]);
    run(&mut s, "command.batch", json!({"steps": steps}));
    assert_eq!(items(&mut s, "new"), json!(["x.cc"]), "the text was set after the swap");
    assert_eq!(items(&mut s, "1"), json!(["A", "x.bb.aa", {"placeholder": true}, "x.cc", "B"]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(items(&mut s, "1"), before["items"], "one undo takes both renames back");
    assert_eq!(items(&mut s, "new"), json!(["x.bb.aa"]), "the same glyph under its first name");

    let failing = json!([
        {"command": "edit.findAndReplace", "params": swap()},
        {"command": "glyph.rename", "params": {"glyph": "none", "newName": "B.alt"}},
    ]);
    assert!(s.execute("command.batch", &json!({"steps": failing})).is_err());
    assert_eq!(text(&mut s, "1"), before);
}

#[test]
fn items_of_removed_glyphs_go_and_undo_does_not_bring_them_back() {
    let mut s = swappable();
    // `none` is no glyph of the font, so its removal is not this command's doing.
    run(&mut s, "editView.insertText", json!({"glyphs": ["B"], "at": 0}));
    run(&mut s, "editView.insertText", json!({"text": "/none", "at": 0}));
    run(&mut s, "editView.setCursor", json!({"index": 3, "selectionLength": 2}));
    run(&mut s, "editView.setText", json!({"tab": "b", "text": "BB"}));
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["B", "x.aa.bb"]}));
    let t = text(&mut s, "1");
    assert_eq!(t["items"], json!(["none", "A", {"placeholder": true}, "x.bb.aa"]));
    // The selection was `x.aa.bb` and the placeholder.
    assert_eq!(t["selection"], json!([2, 3]), "{t}");
    assert_ne!(t["current"], "x.aa.bb");
    assert_eq!(text(&mut s, "b")["items"], json!([]), "an emptied tab stays");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(items(&mut s, "1"), t["items"]);
    assert!(s.font().unwrap().glyph("B").is_some());

    // Undoing the step that made a glyph removes it from the texts.
    run(&mut s, "glyph.newGlyph", json!({"name": "late"}));
    run(&mut s, "editView.setText", json!({"tab": "b", "glyphs": ["A", "late"]}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(items(&mut s, "b"), json!(["A"]));
}

#[test]
fn previews_leave_the_texts_alone_until_the_commit() {
    let mut s = Session::with_document();
    run(&mut s, "editView.setText", json!({"text": "ABA"}));
    s.begin("Rename").unwrap();
    s.preview("glyph.rename", &json!({"glyph": "A", "newName": "A.one"})).unwrap();
    s.cancel().unwrap();
    assert_eq!(items(&mut s, "1"), json!(["A", "B", "A"]));

    s.begin("Rename").unwrap();
    s.preview("glyph.rename", &json!({"glyph": "A", "newName": "A.one"})).unwrap();
    s.preview("glyph.rename", &json!({"glyph": "A", "newName": "A.two"})).unwrap();
    assert!(s.commit().unwrap());
    assert_eq!(items(&mut s, "1"), json!(["A.two", "B", "A.two"]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(items(&mut s, "1"), json!(["A", "B", "A"]));
}

#[test]
fn revert_to_saved_gives_renamed_glyphs_their_saved_names() {
    let mut s = Session::with_document();
    run(&mut s, "editView.setText", json!({"text": "AB"}));
    run(&mut s, "glyph.rename", json!({"glyph": "A", "newName": "A.one"}));
    run(&mut s, "glyph.rename", json!({"glyph": "A.one", "newName": "A.two"}));
    run(&mut s, "glyph.rename", json!({"glyph": "B", "newName": "B.one"}));
    assert_eq!(items(&mut s, "1"), json!(["A.two", "B.one"]));
    run(&mut s, "file.revertToSaved", json!({}));
    assert_eq!(items(&mut s, "1"), json!(["A", "B"]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(items(&mut s, "1"), json!(["A.two", "B.one"]));
}

/// The memory budget drops the undo steps that go back to the saved font, one of them a rename.
#[test]
fn revert_to_saved_gives_the_saved_names_after_the_saved_step_was_dropped() {
    let mut s = Session::with_document();
    s.set_undo_budget_for_tests(1);
    run(&mut s, "glyph.rename", json!({"glyph": "A", "newName": "A.one"}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["C"], "value": 512}));
    assert_eq!(s.doc().unwrap().history.undo.len(), 1, "the step back to the saved font is gone");
    run(&mut s, "editView.setText", json!({"glyphs": ["A.one", "B", "C"]}));
    run(&mut s, "glyph.rename", json!({"glyph": "A.one", "newName": "A.two"}));
    run(&mut s, "glyph.rename", json!({"glyph": "B", "newName": "B.one"}));
    assert_eq!(items(&mut s, "1"), json!(["A.two", "B.one", "C"]));
    run(&mut s, "file.revertToSaved", json!({}));
    assert_eq!(items(&mut s, "1"), json!(["A", "B", "C"]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(items(&mut s, "1"), json!(["A.two", "B.one", "C"]));
    // Undone and changed again, the renames of before still count.
    run(&mut s, "glyph.rename", json!({"glyph": "C", "newName": "C.one"}));
    run(&mut s, "file.revertToSaved", json!({}));
    assert_eq!(items(&mut s, "1"), json!(["A", "B", "C"]));
}
