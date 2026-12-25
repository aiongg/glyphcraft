//! `hint.tt.setProgramText` and `hint.tt.getProgramText` (H.tt.2): a glyph's TrueType
//! instructions as a text program, read back as the same text, one undo step, and a refusal that
//! leaves the font pointer-equal.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Instance, Path, Shape};
use glyphcraft_hinting::{DeltaDir, Direction, Rounding, TtKind, tt_instructions};
use serde_json::{Value, json};

/// Glyph `I` with two rectangles on master `m01` and a copy of its layer on `m02`; an instance
/// `Bold` at weight 700.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut m = font.masters[0].clone();
        m.id = "m02".into();
        m.name = "Black".into();
        m.location = PerAxis::as_read(vec![900.0]);
        Arc::make_mut(&mut font.masters).push(m);
        Arc::make_mut(&mut font.instances).push(Instance { name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Instance::default() });
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)), Shape::Path(Path::rect(300.0, 0.0, 400.0, 700.0))];
        let mut other = layer.clone();
        other.id = "m02".into();
        other.master = "m02".into();
        g.layers.push(other);
        Ok(())
    })
    .unwrap();
    s
}

const PROGRAM: &str = "; the stem of the first bar\n\
    Snap 0.0 rounding up\n\
    Stem 0.0 0.1\n\
    Shift 0.1 0.2 rounding round\n\
    Interpolate 0.0 0.2 0.3\n\
    Delta 1.0 \"Bold\" 12-13 up 20 down\n\
    Snap 1.1 horizontal\n";

fn set(s: &mut Session, program: &str) -> Value {
    s.execute("hint.tt.setProgramText", &json!({"glyph": "I", "program": program})).unwrap()
}

fn refused(s: &mut Session, params: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let e = s.execute("hint.tt.setProgramText", &params).expect_err("refused").to_string();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "a refusal changed the font");
    e
}

#[test]
fn a_program_sets_the_instructions_and_reads_back_as_text() {
    let mut s = session();
    let before = s.doc().unwrap().font.clone();
    let out = set(&mut s, PROGRAM);
    assert_eq!((out["instructions"].as_u64(), out["changed"].as_bool()), (Some(6), Some(true)));

    let layer = s.font().unwrap().glyph("I").unwrap().layer("m01").unwrap().clone();
    let list: Vec<_> = tt_instructions(&layer).unwrap().into_iter().map(|(_, t)| t).collect();
    assert_eq!(list.len(), 6);
    assert_eq!(list[0].rounding, Rounding::Up);
    assert_eq!(list[2].rounding, Rounding::Round);
    assert_eq!(list[5].direction, Direction::Horizontal);
    let TtKind::Delta { cells } = &list[4].kind else { panic!("not a Delta") };
    let bold = &cells["{700, 0, 0, 0, 0, 0}"];
    assert_eq!(bold.iter().map(|(k, v)| (*k, *v)).collect::<Vec<_>>(), vec![(12, DeltaDir::Up), (13, DeltaDir::Up), (20, DeltaDir::Down)]);

    // The read form is a program that sets the same instructions: no change, no undo step.
    let got = s.query("hint.tt.getProgramText", &json!({"glyph": "I"})).unwrap();
    assert_eq!(got["instructions"], json!(6));
    let text = got["program"].as_str().unwrap().to_string();
    assert!(text.contains("Delta 1.0 {700, 0, 0, 0, 0, 0} 12-13 up 20 down"), "{text}");
    let font = s.doc().unwrap().font.clone();
    let again = set(&mut s, &text);
    assert_eq!(again["changed"], json!(false));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &font), "the same program changed the font");
    assert_eq!(again["program"], got["program"]);

    // One undo step.
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "undo does not give back the very font");
}

#[test]
fn a_program_without_instructions_removes_them() {
    let mut s = session();
    set(&mut s, PROGRAM);
    let out = set(&mut s, "; nothing left\n");
    assert_eq!((out["instructions"].as_u64(), out["changed"].as_bool()), (Some(0), Some(true)));
    let layer = s.font().unwrap().glyph("I").unwrap().layer("m01").unwrap().clone();
    assert!(tt_instructions(&layer).unwrap().is_empty());
}

#[test]
fn a_program_that_does_not_parse_changes_nothing() {
    let mut s = session();
    set(&mut s, "Snap 0.0\n");
    let p = |text: &str| json!({"glyph": "I", "program": text});
    // A syntax error on line 2, a point the glyph lacks, a Shift from an untouched point, an
    // unknown zone and an unknown column each name their line.
    let e = refused(&mut s, p("Snap 0.1\nFlip 0.2\n"));
    assert!(e.contains("line 2"), "{e}");
    assert!(refused(&mut s, p("Snap 5.5\n")).contains("line 1"));
    assert!(refused(&mut s, p("Snap 0.0\nShift 0.1 0.2\n")).contains("line 2"));
    assert!(refused(&mut s, p("Snap 0.0 zone \"nope\"\n")).contains("zone"));
    assert!(refused(&mut s, p("Delta 0.0 \"Nobody\" 12 up\n")).contains("Nobody"));
    assert!(refused(&mut s, p("Stem 0.0 0.1 triple\n")).contains("threes"));
}

#[test]
fn a_delta_belongs_to_the_main_master() {
    let mut s = session();
    let e = refused(&mut s, json!({"glyph": "I", "master": "m02", "program": "Delta 0.0 \"Bold\" 12 up\n"}));
    assert!(e.contains("main master"), "{e}");
    // Without a Delta the other master takes a program.
    s.execute("hint.tt.setProgramText", &json!({"glyph": "I", "master": "m02", "program": "Snap 0.0\n"})).unwrap();
    let got = s.execute("hint.tt.getProgramText", &json!({"glyph": "I", "master": "m02"})).unwrap();
    assert_eq!(got["program"], json!("Snap 0.0\n"));
}

#[test]
fn a_delta_is_taken_on_the_hint_master_of_a_discrete_axis_value() {
    let mut s = session();
    s.edit("italic", |font| {
        // The second master is the italic of the first.
        font.axes =
            vec![glyphcraft_engine::model::Axis { name: "Italic".into(), tag: "ital".into(), values: vec![0.0, 1.0], ..Default::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![0.0]);
        masters[1].location = PerAxis::as_read(vec![1.0]);
        Ok(())
    })
    .unwrap();
    let program = "Delta 0.0 \"Black\" 12 up\n";
    let r = s.execute("hint.tt.setProgramText", &json!({"glyph": "I", "master": "m02", "program": program})).unwrap();
    assert_eq!((&r["layer"], &r["instructions"]), (&json!("m02"), &json!(1)), "{r}");
}
