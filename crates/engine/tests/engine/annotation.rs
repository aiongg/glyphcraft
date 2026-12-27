//! Annotations (M3.16): `annotation.add`, `update`, `move`, `delete` and `list`, their refusals,
//! a drag as one undo step, and annotations surviving a save in both `.glyphs` versions.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_testkit::snapshot;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(snapshot(s), before, "{id} {p} failed but changed the session");
    e
}

fn notes(s: &mut Session) -> Vec<Value> {
    run(s, "annotation.list", json!({"glyph": "A"}))["annotations"].as_array().unwrap().clone()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// `A` with one annotation of each type, added with the defaults.
fn session() -> Session {
    let mut s = Session::with_document();
    for (i, kind) in ["text", "arrow", "circle", "plus", "minus"].into_iter().enumerate() {
        let r = run(&mut s, "annotation.add", json!({"glyph": "A", "type": kind, "position": [10.0 * i as f64, 20.5]}));
        assert_eq!(r["annotation"], i);
        assert_eq!(r["selection"], json!({"glyph": "A", "layer": "m01", "annotations": [i]}));
    }
    s
}

#[test]
fn update_move_and_delete_change_what_they_name() {
    let mut s = session();
    let r =
        run(&mut s, "annotation.update", json!({"glyph": "A", "annotation": 0, "text": "a note\non two lines", "width": 300, "position": [5, 6]}));
    assert_eq!(r["selection"], json!({"glyph": "A", "layer": "m01", "annotations": [0]}));
    run(&mut s, "annotation.update", json!({"glyph": "A", "annotation": 1, "angle": 400}));
    run(&mut s, "annotation.update", json!({"glyph": "A", "annotation": 2, "diameter": 250}));
    let n = notes(&mut s);
    assert_eq!(n[0], json!({"index": 0, "type": "text", "x": 5.0, "y": 6.0, "text": "a note\non two lines", "width": 300.0}));
    assert_eq!((n[1]["angle"].as_f64(), n[2]["diameter"].as_f64()), (Some(40.0), Some(250.0)));
    // An empty text clears it.
    run(&mut s, "annotation.update", json!({"glyph": "A", "annotation": 0, "text": ""}));
    assert!(notes(&mut s)[0].get("text").is_none());

    let r = run(&mut s, "annotation.move", json!({"glyph": "A", "annotations": [1, 3, 1], "dx": 10, "dy": -100}));
    assert_eq!((r["moved"].as_u64(), &r["selection"]["annotations"]), (Some(2), &json!([1, 3])));
    let n = notes(&mut s);
    assert_eq!((n[1]["x"].as_f64(), n[1]["y"].as_f64()), (Some(20.0), Some(-79.5)));
    assert_eq!((n[3]["x"].as_f64(), n[3]["y"].as_f64()), (Some(40.0), Some(-79.5)));
    assert_eq!(n[2]["x"], 20.0, "the others stay");

    let steps = undo_steps(&s);
    let r = run(&mut s, "annotation.delete", json!({"glyph": "A", "annotations": [3, 0, 4]}));
    assert_eq!((r["removed"].as_u64(), &r["selection"]), (Some(3), &json!({"glyph": "A", "layer": "m01"})));
    assert_eq!(notes(&mut s).iter().map(|n| n["type"].as_str().unwrap()).collect::<Vec<_>>(), ["arrow", "circle"]);
    assert_eq!(undo_steps(&s), steps + 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(notes(&mut s).len(), 5);
}

#[test]
fn bad_values_wrong_types_and_bad_addresses_change_nothing() {
    let mut s = session();
    let cases = [
        ("annotation.add", json!({"glyph": "A", "type": "star", "position": [0, 0]}), "`type` must be"),
        ("annotation.add", json!({"glyph": "A", "type": "text"}), "`position` is required"),
        ("annotation.add", json!({"glyph": "A", "type": "text", "position": [0]}), "`position` must be"),
        ("annotation.add", json!({"glyph": "A", "type": "text", "position": [1e7, 0]}), "`position` must be"),
        ("annotation.add", json!({"glyph": "A", "type": "text", "position": ["a", 0]}), "`position` must be"),
        ("annotation.add", json!({"glyph": "A", "type": "arrow", "position": [0, 0], "width": 10}), "`width` applies to text"),
        ("annotation.add", json!({"glyph": "A", "type": "text", "position": [0, 0], "angle": 10}), "`angle` applies to arrow"),
        ("annotation.add", json!({"glyph": "A", "type": "plus", "position": [0, 0], "text": "x"}), "`text` applies to text"),
        ("annotation.add", json!({"glyph": "A", "type": "text", "position": [0, 0], "diameter": 10}), "`diameter` applies to circle"),
        ("annotation.add", json!({"glyph": "A", "type": "circle", "position": [0, 0], "diameter": 0}), "more than 0"),
        ("annotation.add", json!({"glyph": "A", "type": "text", "position": [0, 0], "width": -5}), "more than 0"),
        ("annotation.add", json!({"glyph": "A", "type": "text", "position": [0, 0], "text": "x".repeat(70_000)}), "bytes"),
        ("annotation.add", json!({"glyph": "A", "type": "text", "position": [0, 0], "shapes": [0]}), "takes no target lists"),
        ("annotation.add", json!({"glyph": "nope", "type": "text", "position": [0, 0]}), "no glyph `nope`"),
        ("annotation.add", json!({"glyph": "A", "layer": "nope", "type": "text", "position": [0, 0]}), "no layer `nope`"),
        ("annotation.update", json!({"glyph": "A", "annotation": 0}), "at least one"),
        ("annotation.update", json!({"glyph": "A", "annotation": 5, "position": [0, 0]}), "5 does not resolve"),
        ("annotation.update", json!({"glyph": "A", "annotation": -1, "position": [0, 0]}), "`annotation` must be"),
        ("annotation.update", json!({"glyph": "A", "annotation": 1, "text": "x"}), "`text` applies to text"),
        ("annotation.update", json!({"glyph": "A", "annotation": 0, "angle": 5}), "`angle` applies to arrow"),
        ("annotation.update", json!({"glyph": "A", "annotations": [0], "position": [0, 0]}), "`annotation` is required"),
        ("annotation.move", json!({"glyph": "A", "annotations": [], "dx": 1, "dy": 0}), "must not be empty"),
        ("annotation.move", json!({"glyph": "A", "annotations": [0, 9], "dx": 1, "dy": 0}), "9 does not resolve"),
        ("annotation.move", json!({"glyph": "A", "annotations": [0], "dx": 2e6, "dy": 0}), "beyond"),
        ("annotation.move", json!({"glyph": "A", "annotations": [0], "dx": 1}), "`dy` is required"),
        ("annotation.move", json!({"glyph": "A", "annotations": [0], "points": [[0, 0]], "dx": 1, "dy": 1}), "annotations only"),
        ("annotation.delete", json!({"glyph": "A"}), "must not be empty"),
        ("annotation.delete", json!({"glyph": "A", "annotations": [0, 5]}), "5 does not resolve"),
        ("annotation.list", json!({"glyph": "A", "annotations": [0]}), "takes no target lists"),
    ];
    for (id, params, message) in cases {
        let e = run_err(&mut s, id, params.clone());
        assert!(e.contains(message), "{id} {params}: {e}");
    }
}

#[test]
fn a_locked_glyph_refuses_annotation_edits() {
    let mut s = session();
    s.edit("Lock", |font| {
        font.glyph_mut("A")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    for (id, params) in [
        ("annotation.add", json!({"glyph": "A", "type": "plus", "position": [0, 0]})),
        ("annotation.update", json!({"glyph": "A", "annotation": 0, "position": [0, 0]})),
        ("annotation.move", json!({"glyph": "A", "annotations": [0], "dx": 1, "dy": 1})),
        ("annotation.delete", json!({"glyph": "A", "annotations": [0]})),
    ] {
        let e = run_err(&mut s, id, params);
        assert!(e.contains("glyph `A` is locked"), "{id}: {e}");
    }
    assert_eq!(notes(&mut s).len(), 5, "listing still works");
}

#[test]
fn rotating_an_arrow_by_drag_is_one_undo_step() {
    let mut s = session();
    let steps = undo_steps(&s);
    s.begin("Rotate Annotation").unwrap();
    for angle in 0..90 {
        s.preview("annotation.update", &json!({"glyph": "A", "annotation": 1, "angle": angle})).unwrap();
    }
    assert!(s.commit().unwrap());
    assert_eq!(undo_steps(&s), steps + 1);
    assert_eq!(notes(&mut s)[1]["angle"], 89.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(notes(&mut s)[1]["angle"], 45.0);
}

#[test]
fn annotations_survive_saving_in_both_glyphs_versions() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-annotations-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let list = |s: &mut Session, side: &str| run(s, "annotation.list", json!({"glyph": "A", "side": side}))["annotations"].clone();
    // A new session per version: a document saved in one version is not converted to the other.
    for version in [2, 3] {
        let mut s = session();
        run(&mut s, "annotation.update", json!({"glyph": "A", "annotation": 0, "text": "the bar \"is\" short", "width": 150.25}));
        run(&mut s, "annotation.update", json!({"glyph": "A", "annotation": 1, "angle": 312.5}));
        run(&mut s, "annotation.add", json!({"glyph": "A", "side": "background", "type": "circle", "position": [-3.5, 700]}));
        let (fg, bg) = (list(&mut s, "foreground"), list(&mut s, "background"));
        let path = dir.join(format!("Notes{version}.glyphs"));
        run(&mut s, "file.saveAs", json!({"path": path, "version": version}));
        let mut back = Session::new();
        run(&mut back, "file.open", json!({"path": path}));
        assert_eq!(list(&mut back, "foreground"), fg, "version {version}");
        assert_eq!(list(&mut back, "background"), bg, "version {version}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
