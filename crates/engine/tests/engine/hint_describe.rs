//! `hint.describeSelection` (H4.q.5): the Info box values of selected hints and instructions, as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Instance, Path, Shape, StemDef};
use glyphcraft_hinting::{Direction, NodeRef, StemRef, TtInstruction, TtKind, TtPoint, ZoneRef, set_tt_instructions};
use serde_json::{Value, json};

fn pt(path: usize, node: usize) -> TtPoint {
    TtPoint::Node(NodeRef::new(path, node))
}

fn stem(reference: StemRef, direction: Direction) -> TtInstruction {
    let mut t = TtInstruction::new(TtKind::Stem { stem: reference, triple: None }, direction, pt(1, 1));
    t.origin = Some(pt(1, 0));
    t
}

/// Glyph `I` with two bars, four TT stems (two horizontal, two vertical), an instance `Bold`, and the
/// instructions `tt` on `m01`.
fn session(tt: &[TtInstruction]) -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let def = |name: &str, horizontal: bool| StemDef { name: name.into(), horizontal, ..StemDef::default() };
        font.stems = vec![def("lc bar", true), def("uc bar", true), def("lc stem", false), def("uc stem", false)].into();
        for m in Arc::make_mut(&mut font.masters).iter_mut() {
            m.stem_values = glyphcraft_model::Keyed::as_read(vec![60.0, 70.0, 80.0, 90.0]);
        }
        Arc::make_mut(&mut font.instances).push(Instance { name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Instance::default() });
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)), Shape::Path(Path::rect(300.0, 0.0, 400.0, 700.0))];
        set_tt_instructions(layer, tt).unwrap();
        Ok(())
    })
    .unwrap();
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn describe(s: &mut Session, p: Value) -> Value {
    let before = s.doc().unwrap().font.clone();
    let r = run(s, "hint.describeSelection", p);
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "a query changes nothing");
    r
}

#[test]
fn two_stem_instructions_with_different_stems_share_none() {
    let mut s = session(&[stem(StemRef::Index(0), Direction::Vertical), stem(StemRef::Index(1), Direction::Vertical)]);
    let one = describe(&mut s, json!({"glyph": "I", "kind": "tt", "indices": [0]}));
    assert_eq!(one["stem"], json!({"kind": "named", "name": "lc bar"}));
    assert_eq!(one["stems"], json!([0]));
    assert_eq!(one["vertical"], json!(true));
    let both = describe(&mut s, json!({"glyph": "I", "kind": "tt", "indices": [0, 1], "ppem": 24, "intent": "cleartype"}));
    assert_eq!(both["stem"], Value::Null);
    assert_eq!((&both["stems"], &both["rounded"]), (&json!([0, 1]), &json!([0, 1])));
    assert_eq!((&both["ppem"], &both["intent"]), (&json!(24), &json!("cleartype")));
    assert_eq!(both["rounding"], json!("none"), "a Stem instruction rounds by none unless set");
    assert_eq!(both["zone"], Value::Null);
    assert!(both.get("deltaTable").is_none());
}

#[test]
fn a_vertical_stem_offers_the_horizontal_tt_stems_with_the_current_one_checked() {
    let mut s = session(&[stem(StemRef::Index(1), Direction::Vertical), stem(StemRef::Index(2), Direction::Horizontal)]);
    let r = describe(&mut s, json!({"glyph": "I", "kind": "tt", "indices": [0]}));
    assert_eq!(r["stemNames"], json!(["lc bar", "uc bar"]));
    assert_eq!(
        r["stemChoices"],
        json!([
            {"kind": "auto", "param": "auto", "checked": false},
            {"kind": "none", "param": "none", "checked": false},
            {"kind": "named", "name": "lc bar", "param": "lc bar", "checked": false},
            {"kind": "named", "name": "uc bar", "param": "uc bar", "checked": true},
        ])
    );
    let h = describe(&mut s, json!({"glyph": "I", "kind": "tt", "indices": [1]}));
    assert_eq!(h["stemNames"], json!(["lc stem", "uc stem"]));
    // Stems of different directions share no stem list; a non-Stem selection gives no choices.
    let mixed = describe(&mut s, json!({"glyph": "I", "kind": "tt", "indices": [0, 1]}));
    assert_eq!(mixed["stemNames"], json!([]));
    assert_eq!(mixed["stemChoices"].as_array().unwrap().len(), 2);
    run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, 0]]}));
    let with_snap = describe(&mut s, json!({"glyph": "I", "kind": "tt", "indices": [0, 2]}));
    assert_eq!(with_snap["stemChoices"], json!([]));
    assert_eq!(with_snap["snaps"], json!([2]));
}

#[test]
fn a_snap_names_its_zone_and_the_vertical_zones_on_offer() {
    let mut s = session(&[TtInstruction::new(TtKind::Snap { zone: ZoneRef::NoZone }, Direction::Vertical, pt(0, 0))]);
    let r = describe(&mut s, json!({"glyph": "I", "kind": "tt", "indices": [0], "direction": "horizontal"}));
    assert_eq!((&r["zone"], &r["vertical"]), (&json!({"kind": "none"}), &json!(false)));
    assert_eq!(r["rounding"], json!("round"));
    assert!(!r["zones"].as_array().unwrap().is_empty(), "the starting font's TT zones apply to the glyph");
}

#[test]
fn a_delta_cell_set_by_set_deltas_reads_back_as_up() {
    let mut s = session(&[]);
    run(&mut s, "hint.tt.addDelta", json!({"glyph": "I", "nodes": [[0, 0]], "cells": {"Bold": {"14": "down"}}}));
    run(&mut s, "hint.tt.addDelta", json!({"glyph": "I", "nodes": [[0, 1]]}));
    let both = describe(&mut s, json!({"glyph": "I", "kind": "tt", "indices": [0, 1]}));
    assert_eq!(both["deltas"], json!([0, 1]));
    assert_eq!(both["rounding"], Value::Null, "Delta instructions have no rounding");
    let t = &both["deltaTable"];
    assert_eq!(t["columns"], json!([{"key": "{700, 0, 0, 0, 0, 0}", "label": "Bold", "source": "instance"}]));
    assert_eq!((&t["rows"][0], t["rows"].as_array().unwrap().len()), (&json!(8), 73));
    assert_eq!(t["cells"], json!([{"column": 0, "ppem": 14, "value": "mixed"}]), "the two Deltas differ at 14");
    run(&mut s, "hint.tt.setDeltas", json!({"glyph": "I", "instructions": [0, 1], "cells": {"Bold": {"14": "up", "20": "up"}}}));
    let after = describe(&mut s, json!({"glyph": "I", "kind": "tt", "indices": [0, 1]}));
    assert_eq!(after["deltaTable"]["cells"], json!([{"column": 0, "ppem": 14, "value": "up"}, {"column": 0, "ppem": 20, "value": "up"}]));
}

#[test]
fn a_ps_hint_reports_its_values_and_the_count_of_the_selection() {
    let mut s = session(&[]);
    s.edit("bars", |font| {
        font.glyph_mut("I")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 180.0, 700.0))];
        Ok(())
    })
    .unwrap();
    run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "I", "nodes": [[0, 0], [0, 3]]}));
    run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "I", "nodes": [[0, 3]]}));
    let r = describe(&mut s, json!({"glyph": "I", "kind": "ps", "indices": [1, 0]}));
    assert_eq!((&r["index"], &r["hintKind"], &r["count"]), (&json!(0), &json!("horizontal"), &json!(2)));
    assert_eq!((&r["origin"], &r["size"]), (&json!(0.0), &json!(700.0)));
    let g = describe(&mut s, json!({"glyph": "I", "kind": "ps", "indices": [1]}));
    assert_eq!((&g["hintKind"], &g["size"], &g["count"]), (&json!("ghostTop"), &Value::Null, &json!(1)));
    assert!(g["warnings"].is_array());
}

#[test]
fn a_selection_that_does_not_resolve_is_refused() {
    let mut s = session(&[stem(StemRef::Auto, Direction::Vertical)]);
    for p in [
        json!({"glyph": "I", "kind": "tt", "indices": [1]}),
        json!({"glyph": "I", "kind": "tt", "indices": ["a"]}),
        json!({"glyph": "I", "kind": "ps", "indices": []}),
        json!({"glyph": "I", "kind": "ps", "indices": [0]}),
        json!({"glyph": "I", "kind": "ps", "indices": [0], "ppem": 12}),
        json!({"glyph": "I", "kind": "tt", "ppem": 2}),
        json!({"glyph": "I", "kind": "tt", "intent": "x"}),
        json!({"glyph": "I", "kind": "x"}),
    ] {
        assert!(s.execute("hint.describeSelection", &p).is_err(), "{p}");
    }
}
