//! Every Font View, glyph-management, spacing and kerning command that changes the font makes
//! exactly one undo step: one `edit.undo` gives back the very font object it started from. The
//! refusals and no-op runs of the spacing and kerning commands leave the very same font.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::font_changes::ChangeKind;
use glyphcraft_engine::model::plist::Value as PValue;
use glyphcraft_engine::model::{Alignment, Axis, Component, Font, Glyph, GlyphTable, Image, Instance, Layer, Master, Param, Path, PerAxis, Shape};
use glyphcraft_engine::undo_steps::StepChange;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A starting font with a drawn `A`, a tagged and annotated `b`, an overridden category on `c`, a
/// production-style name and a list filter that names a glyph the font lacks.
fn fixture() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Undo Sans"}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(50.0, 0.0, 300.0, 600.0)}));
    run(&mut s, "glyph.addTag", json!({"glyphs": ["b"], "tag": "round"}));
    run(&mut s, "glyph.setNote", json!({"glyphs": ["b"], "note": "check"}));
    run(&mut s, "glyph.setCategory", json!({"glyphs": ["c"], "category": "Symbol"}));
    run(&mut s, "fontView.addListFilter", json!({"name": "Undo extras", "glyphs": ["a", "zz"]}));
    s
}

#[test]
fn every_glyph_management_edit_is_one_undo_step() {
    let copied = {
        let mut s = fixture();
        let copy = run(&mut s, "edit.copy", json!({"glyphs": ["A"]}));
        copy["json"].as_str().unwrap_or_else(|| panic!("edit.copy gave no json: {copy}")).to_string()
    };
    let cases: Vec<(&str, Value)> = vec![
        ("glyph.addGlyphs", json!({"text": "a:c uni00E4 f_f_l"})),
        ("glyph.newGlyph", json!({"name": "A.alt"})),
        ("glyph.duplicateGlyph", json!({"glyphs": ["A", "b"]})),
        ("glyph.makeAlternate", json!({"glyphs": ["A", "b"]})),
        ("glyph.makeLigature", json!({"letters": ["A", "b"]})),
        // `A_b` is a ligature by its name alone, so it gets its rule where it is moved.
        ("glyph.setLigatureFeature", json!({"glyph": "A_b", "feature": "liga"})),
        ("glyph.removeGlyph", json!({"glyphs": ["b", "c"]})),
        ("glyph.updateGlyphInfo", json!({"glyphs": ["c"]})),
        ("glyphInfo.addToFont", json!({"names": ["adieresis", "eth"]})),
        ("fontView.generateMissingGlyphs", json!({"entry": "filters/Undo extras"})),
        ("edit.paste", json!({"json": copied})),
        ("edit.pasteSpecial", json!({"json": copied, "mode": "selected", "targets": ["B"]})),
        ("glyph.rename", json!({"glyph": "A", "newName": "A.ss01"})),
        ("edit.findAndReplace", json!({"glyphs": ["a", "b"], "find": "", "replace": ".sc"})),
        ("glyph.setUnicodes", json!({"glyphs": ["A"], "unicodes": ["0391"]})),
        ("glyph.swapUnicodes", json!({"glyph": "A", "unicodes": ["0042"]})),
        ("glyph.setProductionName", json!({"glyphs": ["A"], "productionName": "uni0041"})),
        ("glyph.setScript", json!({"glyphs": ["A", "B"], "script": "cyrillic"})),
        ("glyph.setCategory", json!({"glyphs": ["A", "B"], "category": "Symbol", "subCategory": "Other"})),
        ("glyph.setCase", json!({"glyphs": ["A", "B"], "case": "smallCaps"})),
        ("glyph.setDirection", json!({"glyphs": ["A", "B"], "direction": "RTL"})),
        ("glyph.setExport", json!({"glyphs": ["A", "B"], "export": false})),
        ("glyph.setColorLabel", json!({"glyphs": ["A", "B"], "color": "red"})),
        ("glyph.setLayerColorLabel", json!({"glyphs": ["A", "B"], "color": 3})),
        ("glyph.setTags", json!({"glyphs": ["A", "B"], "tags": ["x", "y"]})),
        ("glyph.addTag", json!({"glyphs": ["A", "B"], "tags": ["x", "y"]})),
        ("glyph.removeTag", json!({"glyphs": ["b"], "tag": "round"})),
        ("glyph.setSortName", json!({"glyphs": ["z"], "sortName": "0"})),
        ("glyph.reorder", json!({"glyphs": ["A", "b"], "after": "z"})),
        ("glyph.setNote", json!({"glyphs": ["A", "B"], "note": "two glyphs"})),
    ];
    for (id, params) in cases {
        let mut s = fixture();
        if id == "glyph.setLigatureFeature" {
            run(&mut s, "glyph.newGlyph", json!({"name": "A_b"}));
        }
        let before = s.doc().unwrap().font.clone();
        let steps = s.doc().unwrap().history.undo.len();
        run(&mut s, id, params.clone());
        assert!(!Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {params} changed nothing");
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{id} {params}");
        run(&mut s, "edit.undo", json!({}));
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {params}: one undo did not give back the font");
    }
}

/// Setup commands, then the command whose undo step is checked, with its parameters.
type Staged = (Vec<(&'static str, Value)>, &'static str, Value);

/// A font for the spacing and kerning commands: `T`, `Tcaron`, `o`, `oacute`, `n`, `A` and `V`
/// drawn on master `m01`, `oacute` keyed to `=o` and out of sync, groups `T` and `o` on both sides, the pairs
/// `@T @o -50` and `A V -30`, and a second master `m02` whose metrics follow the first.
fn spacing_fixture() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.addGlyphs", json!({"text": "Tcaron oacute"}));
    for (glyph, x) in [("T", 20.0), ("Tcaron", 20.0), ("o", 40.0), ("oacute", 40.0), ("n", 50.0), ("A", 10.0), ("V", 10.0)] {
        run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": rect(x, 0.0, 400.0, 500.0)}));
    }
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["T", "Tcaron", "o", "oacute", "n", "A", "V"], "value": 480}));
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["oacute"], "value": "=o"}));
    // `oacute` out of sync with its key.
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["o"], "value": 45}));
    for id in ["kerning.setLeftGroup", "kerning.setRightGroup"] {
        run(&mut s, id, json!({"glyphs": ["T", "Tcaron"], "group": "T"}));
        run(&mut s, id, json!({"glyphs": ["o", "oacute"], "group": "o"}));
    }
    run(&mut s, "kerning.setPair", json!({"left": "@T", "right": "@o", "value": -50}));
    run(&mut s, "kerning.setPair", json!({"left": "A", "right": "V", "value": -30}));
    s.edit("fixture", |f: &mut Font| {
        let mut m = f.masters[0].clone();
        m.id = "m02".into();
        m.name = "Linked".into();
        m.params.0.push(Param::new("Link Metrics With First Master", PValue::Bool(true)));
        Arc::make_mut(&mut f.masters).push(m);
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn every_spacing_and_kerning_edit_is_one_undo_step() {
    let imported = {
        let mut s = spacing_fixture();
        run(&mut s, "kerning.setPair", json!({"left": "A", "right": "V", "value": -80}));
        run(&mut s, "spacing.setWidth", json!({"glyphs": ["n"], "value": 520}));
        run(&mut s, "file.exportMetrics", json!({"format": "metrics"}))["text"].as_str().unwrap().to_string()
    };
    let g = |names: &[&str]| json!(names);
    let cases: Vec<(&str, Value)> = vec![
        ("spacing.setLeftSidebearing", json!({"glyphs": g(&["n"]), "value": 60})),
        ("spacing.setLeftSidebearing", json!({"glyphs": g(&["n"]), "value": "=o"})),
        ("spacing.setRightSidebearing", json!({"glyphs": g(&["n", "o"]), "value": 70})),
        ("spacing.setWidth", json!({"glyphs": g(&["A"]), "value": 600})),
        ("spacing.setTopSidebearing", json!({"glyphs": g(&["n"]), "value": 120})),
        ("spacing.setBottomSidebearing", json!({"glyphs": g(&["n"]), "value": 30})),
        ("spacing.increaseLeftSidebearing", json!({"glyphs": g(&["n"]), "amount": 5})),
        ("spacing.increaseLeftSidebearingBy10", json!({"glyphs": g(&["n"])})),
        ("spacing.decreaseLeftSidebearing", json!({"glyphs": g(&["n"])})),
        ("spacing.decreaseLeftSidebearingBy10", json!({"glyphs": g(&["n"])})),
        ("spacing.increaseRightSidebearing", json!({"glyphs": g(&["n"])})),
        ("spacing.increaseRightSidebearingBy10", json!({"glyphs": g(&["n"])})),
        ("spacing.decreaseRightSidebearing", json!({"glyphs": g(&["n"])})),
        ("spacing.decreaseRightSidebearingBy10", json!({"glyphs": g(&["n"])})),
        ("spacing.shiftOutlineLeft", json!({"glyphs": g(&["n"])})),
        ("spacing.shiftOutlineLeftBy10", json!({"glyphs": g(&["n"])})),
        ("spacing.shiftOutlineRight", json!({"glyphs": g(&["n"])})),
        ("spacing.shiftOutlineRightBy10", json!({"glyphs": g(&["n"])})),
        ("spacing.updateMetricsKey", json!({"glyph": "oacute", "field": "left"})),
        ("glyph.updateMetrics", json!({"glyphs": g(&["oacute"])})),
        ("glyph.updateMetricsForAllMasters", json!({"glyphs": g(&["oacute"])})),
        ("glyph.transformMetrics", json!({"glyph": "A", "width": 500})),
        ("kerning.setPair", json!({"left": "T", "right": "o", "value": -20})),
        ("kerning.removePair", json!({"left": "A", "right": "V"})),
        ("kerning.increaseLeft", json!({"left": "T", "right": "o"})),
        ("kerning.increaseLeftBy10", json!({"left": "T", "right": "o"})),
        ("kerning.decreaseLeft", json!({"left": "T", "right": "o"})),
        ("kerning.decreaseLeftBy10", json!({"left": "T", "right": "o"})),
        ("kerning.increaseRight", json!({"left": "T", "right": "o"})),
        ("kerning.increaseRightBy10", json!({"left": "T", "right": "o"})),
        ("kerning.decreaseRight", json!({"left": "T", "right": "o"})),
        ("kerning.decreaseRightBy10", json!({"left": "T", "right": "o"})),
        ("kerning.setLeftGroup", json!({"glyphs": g(&["n"]), "group": "n"})),
        ("kerning.setRightGroup", json!({"glyphs": g(&["n"]), "group": "n"})),
        ("kerning.setTopGroup", json!({"glyphs": g(&["n"]), "group": "top.n"})),
        ("kerning.setBottomGroup", json!({"glyphs": g(&["n"]), "group": "bottom.n"})),
        ("kerning.addException", json!({"left": "Tcaron", "right": "oacute", "side": "right"})),
        ("kerning.renameGroup", json!({"side": "left", "from": "T", "to": "Tee", "scope": "font"})),
        ("kerning.deleteGroup", json!({"side": "right", "group": "T"})),
        ("kerning.joinGroups", json!({"side": "right", "into": "T", "from": "o"})),
        ("kerning.newGroup", json!({"side": "right", "glyphs": g(&["Tcaron"])})),
        ("kerning.newGroups", json!({"side": "right", "sets": [{"glyphs": g(&["Tcaron"])}, {"glyphs": g(&["o"])}]})),
        ("kerning.pastePairs", json!({"pairs": [{"left": "n", "right": "o", "value": -12}]})),
        ("kerning.pastePairs", json!({"pairs": [{"left": "A", "right": "V", "value": -12}], "onConflict": "overwrite"})),
        ("kerning.deletePairs", json!({"pairs": [{"left": "A", "right": "V"}]})),
        ("file.importMetrics", json!({"text": imported, "importMetrics": true})),
    ];
    for (id, params) in cases {
        let mut s = spacing_fixture();
        let before = s.doc().unwrap().font.clone();
        let steps = s.doc().unwrap().history.undo.len();
        run(&mut s, id, params.clone());
        assert!(!Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {params} changed nothing");
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{id} {params}");
        run(&mut s, "edit.undo", json!({}));
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {params}: one undo did not give back the font");
    }

    // An exception, then its removal; a removed glyph's pairs, then Clean Up; an exception
    // that equals its group pair, then Compress.
    let staged: Vec<Staged> = vec![
        (
            vec![("kerning.addException", json!({"left": "Tcaron", "right": "oacute", "side": "right"}))],
            "kerning.removeException",
            json!({"left": "Tcaron", "right": "oacute", "side": "right"}),
        ),
        (vec![("glyph.removeGlyph", json!({"glyphs": ["V"]}))], "kerning.cleanUp", json!({})),
        (vec![("kerning.setPair", json!({"left": "Tcaron", "right": "@o", "value": -50}))], "kerning.compress", json!({})),
    ];
    for (setup, id, params) in staged {
        let mut s = spacing_fixture();
        for (setup_id, setup_params) in setup {
            run(&mut s, setup_id, setup_params);
        }
        let before = s.doc().unwrap().font.clone();
        let steps = s.doc().unwrap().history.undo.len();
        run(&mut s, id, params.clone());
        assert!(!Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {params} changed nothing");
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{id} {params}");
        run(&mut s, "edit.undo", json!({}));
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {params}: one undo did not give back the font");
    }

    // Refusals and runs with nothing to do leave the very same font and make no undo step.
    let unchanged: Vec<(&str, Value)> = vec![
        ("spacing.setLeftSidebearing", json!({"glyphs": g(&["n"]), "value": "=o+"})),
        ("spacing.setWidth", json!({"glyphs": g(&["n"]), "value": "=nope"})),
        ("spacing.setWidth", json!({"glyphs": g(&["n"]), "layer": "m02", "value": 10})),
        ("spacing.increaseLeftSidebearing", json!({"glyphs": g(&["n"]), "layer": "m02"})),
        ("kerning.setPair", json!({"left": "A", "right": "V", "value": -5, "master": "m02"})),
        ("kerning.setLeftGroup", json!({"glyphs": g(&["n"]), "group": "a b"})),
        ("kerning.renameGroup", json!({"side": "left", "from": "T", "to": "a b", "scope": "font"})),
        ("kerning.deleteGroup", json!({"side": "right", "group": "T", "apply": false})),
        ("kerning.joinGroups", json!({"side": "right", "into": "T", "from": "o", "apply": false})),
        ("kerning.newGroup", json!({"side": "right", "glyphs": g(&["Tcaron"]), "apply": false})),
        ("kerning.newGroups", json!({"side": "right", "sets": [{"glyphs": g(&["Tcaron"])}], "apply": false})),
        ("kerning.pastePairs", json!({"pairs": [{"left": "A", "right": "V", "value": -12}], "onConflict": "ask"})),
        ("kerning.compress", json!({})),
        ("kerning.cleanUp", json!({})),
        ("glyph.transformMetrics", json!({"glyph": "nope", "width": 500})),
    ];
    for (id, params) in unchanged {
        let mut s = spacing_fixture();
        let before = s.doc().unwrap().font.clone();
        let steps = s.doc().unwrap().history.undo.len();
        let _ = s.execute(id, &params);
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {params} changed the font");
        assert_eq!(s.doc().unwrap().history.undo.len(), steps, "{id} {params} made an undo step");
    }
}

/// A new font with three paths added to `A`, `B` and `C`: three undo steps labelled "Add Path".
fn three_paths() -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "History Sans"}));
    for g in ["A", "B", "C"] {
        run(&mut s, "path.addPath", json!({"glyph": g, "nodes": rect(50.0, 0.0, 300.0, 600.0)}));
    }
    s
}

#[test]
fn the_history_lists_steps_newest_first_and_undo_takes_several() {
    let mut s = three_paths();
    let h = run(&mut s, "edit.history", json!({}));
    assert_eq!(h["document"], json!(s.doc().unwrap().id));
    let steps = h["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 3);
    assert!(steps.iter().all(|st| st["label"] == "Add Path"), "{h}");
    let saved: Vec<bool> = steps.iter().map(|st| st["saved"].as_bool().unwrap()).collect();
    assert_eq!(saved, [false, false, true], "the oldest step holds the font as the document was created");
    let revisions: Vec<u64> = steps.iter().map(|st| st["revision"].as_u64().unwrap()).collect();
    assert!(revisions.windows(2).all(|w| w[0] > w[1]), "newest first: {revisions:?}");
    assert_eq!((h["undoCount"].as_u64(), h["redoCount"].as_u64(), h["redo"].as_array().map(Vec::len)), (Some(3), Some(0), Some(0)));
    assert_eq!(run(&mut s, "edit.history", json!({"limit": 2}))["steps"].as_array().map(Vec::len), Some(2));

    let r = run(&mut s, "edit.undo", json!({"steps": 2}));
    assert_eq!(r["undone"], json!(["Add Path", "Add Path"]));
    let h = run(&mut s, "edit.history", json!({}));
    assert_eq!((h["undoCount"].as_u64(), h["redoCount"].as_u64()), (Some(1), Some(2)));
    assert_eq!(h["steps"][0]["revision"].as_u64(), Some(revisions[2]), "the oldest step stays");
    assert!(s.font().unwrap().glyph("B").unwrap().layers[0].shapes.is_empty(), "B's path is undone");
    assert_eq!(r["revision"].as_u64(), Some(s.doc().unwrap().revision));

    // One step keeps the string form; a redo by steps puts both back.
    assert_eq!(run(&mut s, "edit.redo", json!({"steps": 2}))["redone"], json!(["Add Path", "Add Path"]));
    assert_eq!(run(&mut s, "edit.undo", json!({}))["undone"], json!("Add Path"));

    // More steps than kept: refused, nothing changes.
    let before = s.doc().unwrap().font.clone();
    let revision = s.doc().unwrap().revision;
    let err = s.execute("edit.undo", &json!({"steps": 5})).unwrap_err();
    assert!(err.to_string().contains("not 5"), "{err}");
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font));
    assert_eq!(s.doc().unwrap().revision, revision);
    assert!(s.execute("edit.undo", &json!({"steps": 0})).is_err(), "steps starts at 1");
}

#[test]
fn clearing_the_history_keeps_the_font_and_drops_what_can_be_undone_and_redone() {
    let mut s = three_paths();
    run(&mut s, "edit.undo", json!({}));
    let (font, revision) = (Arc::clone(&s.doc().unwrap().font), s.doc().unwrap().revision);
    let refused = s.execute("command.batch", &json!({"steps": [{"command": "edit.clearHistory"}]})).unwrap_err();
    assert!(refused.to_string().contains("part of a batch"), "{refused}");
    assert_eq!(run(&mut s, "edit.clearHistory", json!({}))["cleared"], 3);
    let doc = s.doc().unwrap();
    assert!(Arc::ptr_eq(&doc.font, &font) && doc.revision == revision && doc.modified());
    assert!(doc.history.undo.is_empty() && doc.history.redo.is_empty());
    assert!(s.execute("edit.undo", &json!({})).is_err() && s.execute("edit.clearHistory", &json!({})).is_err());
}

#[test]
fn the_history_says_which_step_holds_the_saved_font() {
    let mut s = three_paths();
    assert_eq!(run(&mut s, "edit.history", json!({}))["savedAt"], "undo:2", "a new document counts as saved as it was created");
    let dir = std::env::temp_dir().join(format!("glyphcraft-history-saved-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("History.glyphcraft")}));
    assert_eq!(run(&mut s, "edit.history", json!({}))["savedAt"], "current");

    run(&mut s, "path.addPath", json!({"glyph": "D", "nodes": rect(50.0, 0.0, 300.0, 600.0)}));
    let h = run(&mut s, "edit.history", json!({}));
    assert_eq!(h["savedAt"], "undo:0");
    assert_eq!((h["steps"][0]["saved"].as_bool(), h["steps"][1]["saved"].as_bool()), (Some(true), Some(false)));

    run(&mut s, "edit.undo", json!({"steps": 2}));
    let h = run(&mut s, "edit.history", json!({}));
    assert_eq!(h["savedAt"], "redo:0", "the saved font is the next redo step");
    assert_eq!(h["redo"][0]["saved"].as_bool(), Some(true));

    // A new edit drops the redo steps, and with them the saved font.
    run(&mut s, "path.addPath", json!({"glyph": "E", "nodes": rect(50.0, 0.0, 300.0, 600.0)}));
    assert_eq!(run(&mut s, "edit.history", json!({}))["savedAt"], Value::Null, "no kept step holds the saved font");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn undo_by_document_id_leaves_the_active_document_alone() {
    let mut s = three_paths();
    let first = s.doc().unwrap().id;
    run(&mut s, "file.new", json!({"familyName": "Other Sans"}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(50.0, 0.0, 300.0, 600.0)}));
    let active = s.doc().unwrap().clone();
    assert_ne!(active.id, first);

    run(&mut s, "edit.undo", json!({"document": first}));
    assert!(Arc::ptr_eq(&active.font, &s.doc().unwrap().font), "the active document is untouched");
    assert_eq!(s.doc().unwrap().history.undo.len(), 1);
    let h = run(&mut s, "edit.history", json!({"document": first}));
    assert_eq!((h["document"].as_u64(), h["undoCount"].as_u64(), h["redoCount"].as_u64()), (Some(first), Some(2), Some(1)));

    // The steps of the named document count, not those of the active one, which has none to redo.
    run(&mut s, "edit.redo", json!({"document": first}));
    assert!(s.execute("edit.redo", &json!({})).is_err());
    run(&mut s, "edit.undo", json!({}));
    assert!(s.execute("edit.undo", &json!({})).is_err());
    run(&mut s, "edit.undo", json!({"document": first}));
    for id in ["edit.undo", "edit.redo", "edit.history"] {
        let err = s.execute(id, &json!({"document": 999_999})).unwrap_err();
        assert!(err.to_string().contains("999999"), "{id}: {err}");
    }
}

#[test]
fn inspect_lists_the_newest_hundred_history_labels() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Long History"}));
    for i in 0..150 {
        run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 500 + i}));
    }
    let inspect = s.inspect();
    let doc = &inspect["documents"][0];
    assert_eq!((doc["undo"].as_array().map(Vec::len), doc["undoCount"].as_u64(), doc["redoCount"].as_u64()), (Some(100), Some(150), Some(0)));
    let h = run(&mut s, "edit.history", json!({"limit": 5000}));
    assert_eq!(h["steps"].as_array().map(Vec::len), Some(150), "a limit over the cap is cut to 1,000");
}

#[test]
fn history_steps_and_changes_since_say_what_changed() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Changes Sans"}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(50.0, 0.0, 300.0, 600.0)}));
    let start = s.doc().unwrap().revision;
    run(&mut s, "font.info.set", json!({"values": {"designers": "Ana"}}));
    let after_info = s.doc().unwrap().revision;
    run(&mut s, "selection.move", json!({"glyph": "A", "points": [[0, 0]], "dx": 10, "dy": 0}));

    let h = run(&mut s, "edit.history", json!({}));
    let (newer, older) = (&h["steps"][0]["changes"], &h["steps"][1]["changes"]);
    assert_eq!((&newer["areas"], &newer["glyphs"]), (&json!(["glyphs"]), &json!(["A"])), "{h}");
    assert!(older["areas"].as_array().unwrap().contains(&json!("info")), "{h}");
    assert_eq!(older["glyphs"], json!([]));

    let c = run(&mut s, "document.changesSince", json!({"revision": start}));
    assert_eq!((c["from"].as_u64(), c["to"].as_u64()), (Some(start), Some(s.doc().unwrap().revision)));
    let areas = c["changes"]["areas"].as_array().unwrap();
    assert!(areas.contains(&json!("info")) && areas.contains(&json!("glyphs")), "{c}");
    assert_eq!(c["changes"]["glyphs"], json!(["A"]));

    let now = s.doc().unwrap().revision;
    let c = run(&mut s, "document.changesSince", json!({"revision": now}));
    assert_eq!(c["changes"]["areas"], json!([]));

    let c = run(&mut s, "document.changesSince", json!({"revision": 999_999_999u64}));
    assert_eq!(c["changes"], Value::Null);
    assert!(c["reason"].as_str().unwrap().contains("999999999"), "{c}");

    // A redo step's font is found too, and its step says what redoing it changes.
    run(&mut s, "edit.undo", json!({"steps": 2}));
    let c = run(&mut s, "document.changesSince", json!({"revision": after_info}));
    assert!(c["changes"]["areas"].as_array().unwrap().contains(&json!("info")), "{c}");
    let h = run(&mut s, "edit.history", json!({}));
    assert!(h["redo"][0]["changes"]["areas"].as_array().unwrap().contains(&json!("info")), "{h}");
    assert_eq!(h["redo"][1]["changes"]["glyphs"], json!(["A"]), "{h}");
}

#[test]
fn the_undo_memory_budget_drops_the_oldest_steps_and_says_so() {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"familyName": "Budget Sans"}));
    s.set_undo_budget_for_tests(50_000);
    let names: Vec<String> = s.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect();
    assert_eq!(names.len(), 54);
    for i in 0..40 {
        run(&mut s, "spacing.setWidth", json!({"glyphs": names, "value": 500 + i}));
    }
    let kept = s.doc().unwrap().history.undo.len();
    assert!((1..40).contains(&kept), "kept {kept} steps");
    assert!(s.doc().unwrap().history.approx_bytes() <= 50_000 || kept == 1);

    run(&mut s, "edit.undo", json!({}));
    let width = s.font().unwrap().glyph("A").unwrap().layers[0].width;
    assert!((width - 538.0).abs() < 1e-9, "the newest step undoes to the width before the last change: {width}");

    let dropped: usize = s
        .events(0)
        .events
        .iter()
        .filter(|e| e["kind"] == "error")
        .filter_map(|e| {
            let m = e["message"].as_str()?;
            let rest = m.split("the oldest ").nth(1)?;
            assert!(m.contains("undo memory budget"), "{m}");
            rest.split(' ').next()?.parse::<usize>().ok()
        })
        .sum();
    assert_eq!(dropped + kept, 40, "the error events name every dropped step");
}

#[test]
fn a_command_that_is_rolled_back_reports_no_dropped_steps() {
    let mut s = Session::with_document();
    let names: Vec<String> = s.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect();
    for i in 0..5 {
        run(&mut s, "spacing.setWidth", json!({"glyphs": names, "value": 500 + i}));
    }
    s.set_undo_budget_for_tests(1);
    let errors = |s: &mut Session| s.events(0).events.iter().filter(|e| e["kind"] == "error").count();
    // The cancel arrives at the edit, and undoes the command once it has run.
    let token = glyphcraft_engine::work::Token::new();
    let stop = std::sync::Arc::clone(&token);
    s.set_clock(Some(std::sync::Arc::new(move || {
        stop.cancel();
        Some(0)
    })));
    let result = glyphcraft_engine::work::with(token, None, || s.execute("spacing.setWidth", &json!({"glyphs": names, "value": 700})));
    s.set_clock(None);
    assert!(matches!(result, Err(glyphcraft_engine::EngineError::Cancelled)), "{result:?}");
    assert_eq!(s.doc().unwrap().history.undo.len(), 5, "the dropped steps are back");
    assert_eq!(errors(&mut s), 0, "and nothing says they were dropped");
    run(&mut s, "spacing.setWidth", json!({"glyphs": names, "value": 700}));
    assert_eq!((s.doc().unwrap().history.undo.len(), errors(&mut s)), (1, 1), "a command that is kept says so");
}

/// A step keeps its number through undo and redo, and a document tells what happened to its steps in order. A command that
/// fails and a preview tell nothing.
#[test]
fn a_document_tells_what_happened_to_its_steps() {
    let mut s = Session::with_document();
    let mut place = 0;
    let mut told = |s: &Session| {
        let changes = s.active().unwrap().step_changes(place).to_vec();
        place = changes.last().map_or(place, |(at, _)| *at);
        changes.into_iter().map(|(_, change)| change).collect::<Vec<_>>()
    };
    let newest = |s: &Session| s.active().unwrap().history.undo.last().unwrap().step;

    run(&mut s, "anchor.add", json!({"glyph": "a", "x": 100, "y": 500}));
    let first = newest(&s);
    assert_eq!(told(&s), [StepChange::Made(first)]);
    run(&mut s, "anchor.rename", json!({"glyph": "a", "anchor": "new anchor", "name": "top", "amend": true}));
    let changes = told(&s);
    assert!(matches!(changes[..], [StepChange::Made(name), StepChange::FoldedInto(into)] if into == first && name > first), "{changes:?}");

    run(&mut s, "annotation.add", json!({"glyph": "a", "type": "text", "position": [10, 20]}));
    let note = newest(&s);
    assert_eq!(told(&s), [StepChange::Made(note)]);
    run(&mut s, "annotation.update", json!({"glyph": "a", "annotation": 0, "text": "", "amend": true}));
    let changes = told(&s);
    assert!(matches!(changes[..], [StepChange::Made(a), StepChange::Withdrawn(b), StepChange::Withdrawn(c)] if a == b && c == note), "{changes:?}");
    assert!(!s.active().unwrap().history.has_step(note));

    run(&mut s, "anchor.add", json!({"glyph": "b", "x": 0, "y": 0}));
    let second = newest(&s);
    run(&mut s, "edit.undo", json!({"steps": 2}));
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(told(&s), [StepChange::Made(second), StepChange::Undone(second), StepChange::Undone(first), StepChange::Redone(first)]);
    assert_eq!(newest(&s), first);
    let history = &s.active().unwrap().history;
    assert_eq!([first, second, note].map(|step| history.has_step(step)), [true, true, false]);

    let added = json!({"command": "anchor.add", "params": {"glyph": "c", "x": 0, "y": 0}});
    s.execute("command.batch", &json!({"label": "fails", "steps": [added, {"command": "anchor.add", "params": {"glyph": "no such glyph"}}]}))
        .unwrap_err();
    s.begin("drag").unwrap();
    s.preview("anchor.add", &json!({"glyph": "c", "x": 0, "y": 0})).unwrap();
    s.cancel().unwrap();
    assert_eq!(told(&s), []);
}

/// A host that asked is told of every change of a font once, whichever way it came: by a command with all its steps, by an edit
/// of its own, by undo over several steps, and of an interaction each preview from its beginning, then how it ended. The
/// fonts of the changes follow on each other, and the renames lead from the first to the second.
#[test]
fn a_host_is_told_of_every_change_of_a_font_once() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "before"}));
    assert!(s.take_font_changes().is_empty(), "nobody asked");
    s.report_font_changes();
    let doc = s.doc().unwrap().id;
    let start = Arc::clone(&s.doc().unwrap().font);
    let mut shown = Arc::clone(&start);
    let mut told = |s: &mut Session| {
        let changes = s.take_font_changes();
        for change in &changes {
            assert_eq!(change.document, doc);
            if !matches!(change.kind, ChangeKind::Preview | ChangeKind::Commit | ChangeKind::Cancel) {
                assert!(Arc::ptr_eq(&change.before, &shown), "{:?}", change.kind);
            }
            shown = Arc::clone(&change.after);
        }
        assert!(Arc::ptr_eq(&shown, &s.doc().unwrap().font));
        let names = |c: &glyphcraft_engine::font_changes::FontChange| c.renames.iter().map(|r| format!("{} {}", r.from, r.to)).collect::<Vec<_>>();
        changes.iter().map(|c| (c.kind, names(c), c.steps.len())).collect::<Vec<_>>()
    };
    let none = Vec::<String>::new;
    let one = |from: &str, to: &str| vec![format!("{from} {to}")];

    run(&mut s, "glyph.rename", json!({"glyph": "a", "newName": "a.x", "updateInfo": false}));
    run(&mut s, "glyph.rename", json!({"glyph": "a.x", "newName": "a.y", "updateInfo": false}));
    assert_eq!(told(&mut s), [(ChangeKind::Edit, one("a", "a.x"), 1), (ChangeKind::Edit, one("a.x", "a.y"), 1)]);
    run(&mut s, "edit.undo", json!({"steps": 2}));
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(told(&mut s), [(ChangeKind::Undo, one("a.y", "a"), 2), (ChangeKind::Redo, one("a", "a.x"), 1)]);

    let add = |glyph: &str| json!({"command": "anchor.add", "params": {"glyph": glyph, "x": 0, "y": 0}});
    let rename = json!({"command": "glyph.rename", "params": {"glyph": "f", "newName": "f.x", "updateInfo": false}});
    run(&mut s, "command.batch", json!({"label": "renames first", "steps": [rename, add("b"), add("c")]}));
    assert_eq!(told(&mut s), [(ChangeKind::Edit, one("f", "f.x"), 1)]);
    run(&mut s, "command.batch", json!({"label": "two", "steps": [add("b"), add("c")]}));
    s.execute("command.batch", &json!({"label": "fails", "steps": [add("d"), add("no such glyph")]})).unwrap_err();
    run(&mut s, "edit.history", json!({}));
    s.edit("by the host", |font| {
        font.family_name = "Another".into();
        Ok(())
    })
    .unwrap();
    assert_eq!(told(&mut s), [(ChangeKind::Edit, none(), 1), (ChangeKind::Edit, none(), 1)]);

    for (glyph, keeps) in [("d", true), ("e", false)] {
        let began = Arc::clone(&s.doc().unwrap().font);
        s.begin("drag").unwrap();
        for x in [1, 2] {
            s.preview("anchor.add", &json!({"glyph": glyph, "x": x, "y": 0})).unwrap();
        }
        if keeps {
            s.commit().map(drop).unwrap()
        } else {
            s.cancel().unwrap()
        }
        let changes = s.take_font_changes();
        let kinds: Vec<_> = changes.iter().map(|c| (c.kind, c.steps.len(), Arc::ptr_eq(&c.before, &began))).collect();
        let end = if keeps { (ChangeKind::Commit, 1, true) } else { (ChangeKind::Cancel, 0, true) };
        assert_eq!(kinds, [(ChangeKind::Preview, 0, true), end], "the last preview says it all");
        assert!(changes.last().is_some_and(|c| Arc::ptr_eq(&c.after, &s.doc().unwrap().font)));
    }
}

/// An entry of a list with another value is the same entry only after one edit, also when that is undone and redone.
#[test]
fn a_change_says_whether_one_edit_made_it() {
    let add = |glyph: &str| json!({"command": "anchor.add", "params": {"glyph": glyph, "x": 0, "y": 0}});
    for (command, params, one_edit) in [
        ("anchor.add", json!({"glyph": "a", "x": 0, "y": 0}), true),
        ("command.batch", json!({"label": "one", "steps": [add("a")]}), true),
        ("command.batch", json!({"label": "two", "steps": [add("a"), add("b")]}), false),
        ("file.revertToSaved", json!({}), false),
    ] {
        let mut s = Session::with_document();
        // Two steps, so that the last undo does not end at the saved font: after Revert to Saved that would be no change.
        run(&mut s, "anchor.add", json!({"glyph": "d", "x": 0, "y": 0}));
        run(&mut s, "anchor.add", json!({"glyph": "c", "x": 0, "y": 0}));
        s.report_font_changes();
        run(&mut s, command, params);
        run(&mut s, "edit.undo", json!({}));
        run(&mut s, "edit.redo", json!({}));
        run(&mut s, "edit.undo", json!({"steps": 2}));
        let told: Vec<bool> = s.take_font_changes().iter().map(|change| change.one_edit).collect();
        assert_eq!(told, [one_edit, one_edit, one_edit, false], "{command}");
    }
}

/// A font with something for every switch: `e` in two masters with an intermediate and a backup layer, a path, an image and
/// a guide, `part` with a component placed by hand, an instance and a feature.
fn switches() -> Session {
    let layer = |master: &str, id: &str, shape: Shape| {
        let mut l = Layer::new(master, 600.0);
        l.id = id.into();
        l.shapes = vec![shape];
        l
    };
    let path = |width: f64| Shape::Path(Path::rect(0.0, 0.0, width, 700.0));
    let by_hand = || {
        let mut c = Component::new("e", 10.0, 0.0);
        c.info.alignment = Alignment::Disabled;
        Shape::Component(c)
    };
    let master = |id: &str, at: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    let mut f = Font::new("Switches");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![master("thin", 100.0), master("black", 900.0)]);
    f.instances = Arc::new(vec![Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() }]);
    let mut brace = layer("thin", "brace", path(280.0));
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    let mut thin = layer("thin", "thin", path(100.0));
    thin.info.image = Some(Image { path: Some("e.png".into()), ..Image::default() });
    let mut e = Glyph::new("e");
    e.layers = vec![thin, layer("black", "black", path(300.0)), brace, layer("thin", "backup", path(90.0))];
    let mut part = Glyph::new("part");
    part.layers = vec![layer("thin", "thin", by_hand()), layer("black", "black", by_hand())];
    let mut bar = Glyph::new("_part.bar");
    bar.layers = vec![layer("thin", "thin", path(200.0)), layer("black", "black", path(300.0))];
    let mut pen = Glyph::new("pen");
    pen.layers = vec![layer("thin", "thin", path(100.0)), layer("black", "black", path(300.0))];
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(e), Arc::new(part), Arc::new(bar), Arc::new(pen)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    run(&mut s, "path.setStroke", json!({"glyph": "pen", "shapes": [0], "width": 20}));
    run(&mut s, "guide.add", json!({"glyph": "e", "x": 0, "y": 500}));
    run(&mut s, "font.features.addFeature", json!({"tag": "aalt", "code": "# by hand"}));
    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Width", "min": 200, "max": 600}));
    s
}

/// The history says which way a thing was turned: each command here turns it over and back, given the way or left to find it.
#[test]
fn a_switch_names_its_step_by_the_way_it_went() {
    let (eye, pole) = ("preview.toggleInstanceVisibility", "smartGlyph.setLayerPole");
    let (shown, measured) = ("layers.toggleVisibility", "guide.toggleMeasurement");
    let (source, automatic) = ("glyph.setSourceActive", "font.features.setAutomatic");
    let guide = json!({"scope": "local", "index": 0});
    let aalt = json!([{"kind": "feature", "name": "aalt"}]);
    let three = json!([[0, 0], [0, 1], [0, 2]]);
    let cases: Vec<[(&str, Value, &str); 2]> = vec![
        [
            (eye, json!({"instance": 0, "on": false}), "Hide Instance in Preview"),
            (eye, json!({"instance": 0, "on": true}), "Show Instance in Preview"),
        ],
        [(eye, json!({"instance": 0}), "Hide Instance in Preview"), (eye, json!({"instance": 0}), "Show Instance in Preview")],
        [
            (shown, json!({"glyphs": ["e"], "layer": "backup", "visible": true}), "Show Layer"),
            (shown, json!({"glyphs": ["e"], "layer": "backup", "visible": false}), "Hide Layer"),
        ],
        [(shown, json!({"glyphs": ["e"], "layer": "backup"}), "Show Layer"), (shown, json!({"glyphs": ["e"], "layer": "backup"}), "Hide Layer")],
        [
            (measured, json!({"glyph": "e", "guide": guide, "on": true}), "Show Guide Measurements"),
            (measured, json!({"glyph": "e", "guide": guide, "on": false}), "Hide Guide Measurements"),
        ],
        [
            (measured, json!({"glyph": "e", "guide": guide}), "Show Guide Measurements"),
            (measured, json!({"glyph": "e", "guide": guide}), "Hide Guide Measurements"),
        ],
        [
            (source, json!({"glyph": "e", "source": "brace", "active": false}), "Leave Source Out of Interpolation"),
            (source, json!({"glyph": "e", "source": "brace", "active": true}), "Use Source in Interpolation"),
        ],
        [
            (automatic, json!({"kind": "feature", "name": "aalt", "automatic": true}), "Turn On Automatic Update"),
            (automatic, json!({"kind": "feature", "name": "aalt", "automatic": false}), "Turn Off Automatic Update"),
        ],
        [
            ("font.features.setDisabled", json!({"entries": aalt, "disabled": true}), "Disable Feature Entries"),
            ("font.features.setDisabled", json!({"entries": aalt, "disabled": false}), "Enable Feature Entries"),
        ],
        [
            ("glyph.setExport", json!({"glyphs": ["e", "part"], "export": false}), "Leave Glyph Out of Export"),
            ("glyph.setExport", json!({"glyphs": ["e", "part"], "export": true}), "Include Glyph in Export"),
        ],
        [
            ("font.instance.setActive", json!({"instances": [0], "active": false}), "Leave Instance Out of Export"),
            ("font.instance.setActive", json!({"instances": [0], "active": true}), "Include Instance in Export"),
        ],
        [("glyph.toggleLocked", json!({"glyph": "e"}), "Lock Glyph"), ("glyph.toggleLocked", json!({"glyph": "e"}), "Unlock Glyph")],
        [
            ("path.lockPath", json!({"glyph": "e", "shapes": [0]}), "Lock Path"),
            ("path.unlockPath", json!({"glyph": "e", "shapes": [0]}), "Unlock Path"),
        ],
        [("image.lock", json!({"glyph": "e"}), "Lock Image"), ("image.unlock", json!({"glyph": "e"}), "Unlock Image")],
        [
            ("guide.lock", json!({"glyph": "e", "guides": [guide]}), "Lock Guide"),
            ("guide.unlock", json!({"glyph": "e", "guides": [guide]}), "Unlock Guide"),
        ],
        [("component.lock", json!({"glyph": "part"}), "Lock Component"), ("component.unlock", json!({"glyph": "part"}), "Unlock Component")],
        [
            ("component.enableAutomaticAlignment", json!({"glyph": "part"}), "Enable Automatic Alignment"),
            ("component.disableAutomaticAlignment", json!({"glyph": "part"}), "Disable Automatic Alignment"),
        ],
        [
            ("path.setMask", json!({"glyph": "e", "shapes": [0], "mask": true}), "Mask"),
            ("path.setMask", json!({"glyph": "e", "shapes": [0], "mask": false}), "Unmask"),
        ],
        [
            ("path.setReversePaths", json!({"glyph": "e", "shapes": [0], "reverse": true}), "Reverse Paths"),
            ("path.setReversePaths", json!({"glyph": "e", "shapes": [0], "reverse": false}), "Stop Reversing Paths"),
        ],
        [
            ("path.setMask", json!({"glyph": "e", "shapes": [0], "mode": "intersect"}), "Intersecting Mask"),
            ("path.setMask", json!({"glyph": "e", "shapes": [0], "mask": false}), "Unmask"),
        ],
        [
            (pole, json!({"glyph": "_part.bar", "layer": "thin", "property": "Width", "pole": "max"}), "Assign Layer to Property Value"),
            (pole, json!({"glyph": "_part.bar", "layer": "thin", "property": "Width", "pole": "none"}), "Remove Layer from Property Value"),
        ],
        [
            ("path.convertNodes", json!({"glyph": "e", "points": [[0, 0]], "to": "smooth"}), "Convert to Smooth"),
            ("path.convertNodes", json!({"glyph": "e", "points": [[0, 0]], "to": "corner"}), "Convert to Corner"),
        ],
        [
            ("transform.distribute", json!({"glyph": "e", "points": three, "axis": "horizontal"}), "Distribute Horizontally"),
            ("transform.distribute", json!({"glyph": "e", "points": three, "axis": "vertical"}), "Distribute Vertically"),
        ],
        [
            ("path.setNodeWidths", json!({"glyph": "pen", "points": [[0, 0]], "left": 30}), "Set Node Widths"),
            ("path.setNodeWidths", json!({"glyph": "pen", "points": [[0, 0]], "clear": true}), "Clear Node Widths"),
        ],
        [
            ("guide.addMarkers", json!({"glyph": "e", "guide": guide, "positions": [40]}), "Add Guide Markers"),
            ("guide.addMarkers", json!({"glyph": "e", "guide": guide, "clear": true}), "Clear Guide Markers"),
        ],
        [
            ("glyph.setAutoLayerRecipe", json!({"glyph": "part", "recipe": "e"}), "Set Auto Layer Recipe"),
            ("glyph.setAutoLayerRecipe", json!({"glyph": "part", "auto": false}), "Remove Auto Layer Recipe"),
        ],
    ];
    let mut s = switches();
    let mut wrong = Vec::new();
    for (id, params, name) in cases.into_iter().flatten() {
        let before = s.doc().unwrap().history.undo.len();
        run(&mut s, id, params.clone());
        let undo = &s.doc().unwrap().history.undo;
        let recorded = undo.last().map(|step| step.label.to_string()).unwrap_or_default();
        if undo.len() != before + 1 || recorded != name {
            wrong.push(format!("{id} {params}: {} steps, \"{recorded}\" and not \"{name}\"", undo.len() - before));
        }
        // A batch that repeats the command takes its name from here; only a toggle that is not told the way has none.
        let told = !id.contains(".toggle") || ["on", "visible", "locked"].iter().any(|key| params.get(key).is_some());
        let batch = glyphcraft_engine::step_names::label(id, &params);
        if told && batch != Some(name) {
            wrong.push(format!("{id} {params}: a batch of it is {batch:?} and not \"{name}\""));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
