//! Auto-spacing, Center in Width, Copy Metrics and the metrics beam of the sidebearing setters
//! (M13.20, M13.20b): `spacing.autoSpace` with each method and model, calibration and the options; centring with a
//! ratio; copying metrics onto several glyphs; one undo step each, and refusals that change
//! nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::model::{Alignment, Anchor, Component, Shape};
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_spacing::{Field, metric, sidebearings_at_height};
use glyphcraft_testkit::{oval, rect, snapshot};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Runs a command that must fail, and checks that the font is the very same one.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = snapshot(s);
    let font = s.doc().unwrap().font.clone();
    let e: EngineError = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} should fail"));
    assert!(Arc::ptr_eq(&font, &s.doc().unwrap().font), "{id} failed but replaced the font");
    assert_eq!(snapshot(s), before, "{id} failed but changed the session");
    e.to_string()
}

/// Runs a command, checks it is one undo step that gives back the font, and redoes it.
fn undo_restores(s: &mut Session, id: &str, p: Value) -> Value {
    let before = s.font().unwrap().clone();
    let steps = s.doc().unwrap().history.undo.len();
    let out = run(s, id, p);
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{id} is one undo step");
    run(s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap(), &before, "undo after {id} gives back the font");
    run(s, "edit.redo", json!({}));
    out
}

/// `(left, right, width)` of a glyph's first-master layer.
fn lrw(s: &Session, glyph: &str) -> (f64, f64, f64) {
    let f = s.font().unwrap();
    let l = &f.glyph(glyph).unwrap().layers[0];
    let m = |field| metric(f, l, field).unwrap().unwrap();
    (m(Field::Left), m(Field::Right), m(Field::Width))
}

fn draw(s: &mut Session, glyph: &str, nodes: Value, width: f64) {
    run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes}));
    run(s, "spacing.setWidth", json!({"glyphs": [glyph], "value": width}));
}

/// A V: corners at (0, 500), (400, 500) and (200, 0). At height 250 its sides are at 100 and 300.
fn triangle() -> Value {
    json!([{"x": 0, "y": 500}, {"x": 400, "y": 500}, {"x": 200, "y": 0}])
}

fn lock(s: &mut Session, glyph: &str) {
    s.edit("lock", |f| {
        f.glyph_mut(glyph).unwrap().info.locked = true;
        Ok(())
    })
    .unwrap();
}

/// The controls n, o and v, unequally spaced, and the x-height band from -16 to 516.
fn controls(s: &mut Session) {
    draw(s, "n", rect(60.0, 0.0, 440.0, 500.0), 500.0);
    draw(s, "o", oval(250.0, 250.0, 200.0, 266.0), 500.0);
    draw(s, "v", triangle(), 400.0);
}

#[test]
fn spacing_auto_space_classes_take_the_spacing_of_the_similar_control_side() {
    let mut s = Session::with_document();
    controls(&mut s);
    // b: a straight left and a round right; d mirrors it; c is a narrower o.
    run(&mut s, "path.addPath", json!({"glyph": "b", "nodes": rect(100.0, 0.0, 180.0, 500.0)}));
    draw(&mut s, "b", oval(250.0, 250.0, 150.0, 266.0), 700.0);
    run(&mut s, "path.addPath", json!({"glyph": "d", "nodes": rect(320.0, 0.0, 400.0, 500.0)}));
    draw(&mut s, "d", oval(250.0, 250.0, 150.0, 266.0), 700.0);
    draw(&mut s, "c", oval(250.0, 250.0, 180.0, 266.0), 700.0);
    draw(&mut s, "I", rect(0.0, 0.0, 100.0, 700.0), 100.0);
    let all = json!({"glyphs": ["n", "o", "v", "b", "c", "d", "I"]});
    let out = undo_restores(&mut s, "spacing.autoSpace", all.clone());
    assert_eq!(out["models"], json!({"m01": "classes"}));
    assert_eq!(out["areas"]["m01"], json!({"lowercase": 60.0, "capitals": 60.0}), "the n's white; without H, O and V capitals take it");
    assert_eq!(out["weights"], json!({}));
    let class = |glyph: &str, side: &str| out["classes"][glyph]["m01"][side].as_str().unwrap().to_string();
    assert_eq!((class("b", "left"), class("b", "right")), ("n left".into(), "o right".into()));
    assert_eq!((class("d", "left"), class("d", "right")), ("o left".into(), "n right".into()));
    assert_eq!(class("c", "left"), "o left");
    assert_eq!(class("I", "right"), "n right");
    // The controls keep their spacing; the v stays where its tips meet the edges.
    assert_eq!(lrw(&s, "n"), (60.0, 60.0, 500.0));
    assert_eq!(lrw(&s, "o"), (50.0, 50.0, 500.0));
    assert_eq!(lrw(&s, "v"), (0.0, 0.0, 400.0));
    // Straight sides get the n's, round ones the o's, a little more or less as they curve.
    assert_eq!(lrw(&s, "b").0, 60.0);
    assert_eq!(lrw(&s, "d").1, 60.0);
    assert_eq!(lrw(&s, "I"), (60.0, 60.0, 220.0));
    for v in [lrw(&s, "b").1, lrw(&s, "d").0, lrw(&s, "c").0, lrw(&s, "c").1] {
        assert!((46.0..=56.0).contains(&v), "{v}");
    }

    // `area` moves the whole group; an explicit separation is twice the area per side.
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["n", "b"], "separation": 100}));
    assert_eq!(lrw(&s, "n"), (50.0, 50.0, 480.0));
    assert_eq!(lrw(&s, "b").0, 50.0);
    run(&mut s, "edit.undo", json!({}));
    // Without glyphs: every exported letter and figure; the empty ones are skipped.
    let out = run(&mut s, "spacing.autoSpace", json!({"area": 40}));
    assert_eq!(lrw(&s, "n"), (40.0, 40.0, 460.0));
    assert!(out["skipped"].as_array().unwrap().iter().any(|v| v["glyph"] == "x" && v["reason"] == "the layer is empty"), "{out}");
}

#[test]
fn spacing_auto_space_references_change_the_match() {
    let mut s = Session::with_document();
    controls(&mut s);
    draw(&mut s, "c", oval(250.0, 250.0, 180.0, 266.0), 700.0);
    draw(&mut s, "e", oval(250.0, 250.0, 180.0, 266.0), 500.0);
    // The same shape as c, with 90 units on the left.
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["e"], "value": 90}));
    let out = run(&mut s, "spacing.autoSpace", json!({"glyphs": ["c", "e"], "references": ["e", "n"]}));
    assert_eq!(out["classes"]["c"]["m01"]["left"], "e left", "{out}");
    for (glyph, why) in [("c", "the same shape as the reference"), ("e", "a reference keeps its spacing")] {
        assert!((lrw(&s, glyph).0 - 90.0).abs() < 1e-9, "{why}: {}", lrw(&s, glyph).0);
    }
    // A reference without ink is reported; a master without n, o and v can space by references.
    let out = run(&mut s, "spacing.autoSpace", json!({"glyphs": ["c"], "references": ["x"]}));
    assert!(out["skipped"].as_array().unwrap().iter().any(|v| v["glyph"] == "x" && v["reason"].as_str().unwrap().contains("reference")), "{out}");
    assert_ne!(out["classes"]["c"]["m01"]["left"], "e left");
    let mut s = Session::with_document();
    draw(&mut s, "e", rect(30.0, 0.0, 130.0, 500.0), 160.0);
    draw(&mut s, "z", rect(0.0, 0.0, 130.0, 500.0), 160.0);
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["z"], "references": ["e"]}));
    assert_eq!(lrw(&s, "z"), (30.0, 30.0, 190.0));
}

#[test]
fn spacing_auto_space_area_model_calibrates_on_n_and_o() {
    // x-height 500 and baseline 0, both with 16 units of overshoot: the lowercase band runs from
    // -16 to 516. n has 60 units each side; o is round, 50 units at its extremes.
    let mut s = Session::with_document();
    draw(&mut s, "n", rect(60.0, 0.0, 440.0, 500.0), 500.0);
    draw(&mut s, "o", oval(250.0, 250.0, 200.0, 266.0), 500.0);
    draw(&mut s, "l", rect(0.0, 0.0, 80.0, 700.0), 80.0);
    draw(&mut s, "I", rect(0.0, 0.0, 100.0, 700.0), 100.0);
    let out = undo_restores(&mut s, "spacing.autoSpace", json!({"glyphs": ["n", "o", "l", "I"], "model": "area"}));
    let area = out["areas"]["m01"]["lowercase"].as_f64().unwrap();
    let weight = out["weights"]["m01"]["lowercase"].as_f64().unwrap();
    // A straight and a round control: the fitted line runs through both, so the area is the
    // n's 60 units and the weight what makes the o's clipped depth (50 units deep) give its 50.
    assert!((area - 60.0).abs() < 1e-9, "{out}");
    assert!(weight > 0.2 && weight < 1.0, "{out}");
    assert_eq!((&out["models"], &out["classes"]), (&json!({"m01": "area"}), &json!({})));
    // Without H, O and V, capitals take the lowercase calibration.
    assert_eq!(out["areas"]["m01"]["capitals"].as_f64(), Some(area), "{out}");
    assert_eq!(out["weights"]["m01"]["capitals"].as_f64(), Some(weight), "{out}");
    // The controls keep their spacing (the o moves by a fraction to land on whole units); other
    // straight sides get the area.
    assert_eq!(lrw(&s, "n"), (60.0, 60.0, 500.0));
    assert_eq!(lrw(&s, "o"), (50.0, 50.0, 500.0));
    assert_eq!(lrw(&s, "l"), (60.0, 60.0, 200.0));
    assert_eq!(lrw(&s, "I"), (60.0, 60.0, 220.0));
    assert_eq!(out["values"]["n"]["m01"], json!({"left": 60.0, "right": 60.0}));
    let changed: Vec<&str> = out["glyphs"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(changed, ["o", "l", "I"]);
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["n"], "model": "area", "separation": 100}));
    assert_eq!(lrw(&s, "n"), (50.0, 50.0, 480.0));
}

#[test]
fn spacing_auto_space_tight_custom_beam_keys_and_limits() {
    let mut s = Session::with_document();
    draw(&mut s, "v", triangle(), 600.0);
    draw(&mut s, "x", rect(20.0, 0.0, 320.0, 500.0), 600.0);
    draw(&mut s, "z", rect(10.0, 0.0, 310.0, 500.0), 600.0);
    draw(&mut s, "k", rect(10.0, 0.0, 310.0, 500.0), 600.0);
    draw(&mut s, "w", rect(10.0, 0.0, 310.0, 500.0), 600.0);
    undo_restores(&mut s, "spacing.autoSpace", json!({"glyphs": ["v", "x"], "method": "tight"}));
    assert_eq!(lrw(&s, "v"), (0.0, 0.0, 400.0));
    assert_eq!(lrw(&s, "x"), (0.0, 0.0, 300.0));
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["x"], "method": "custom", "percentOfUpm": 10}));
    assert_eq!(lrw(&s, "x"), (100.0, 100.0, 500.0));
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["x"], "method": "custom", "percentOfUpm": 10, "max": 80}));
    assert_eq!(lrw(&s, "x"), (80.0, 80.0, 460.0));
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["x"], "method": "tight", "min": 15}));
    assert_eq!(lrw(&s, "x"), (15.0, 15.0, 330.0));

    // At the beam, the V's sides are 200 units apart: tight leaves 200 units of width.
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["v"], "method": "tight", "beam": 250}));
    let f = s.font().unwrap();
    let l = &f.glyph("v").unwrap().layers[0];
    assert_eq!(sidebearings_at_height(f, l, 250.0).unwrap(), Some((0.0, 0.0)));
    assert_eq!(l.width, 200.0);
    let out = run(&mut s, "spacing.autoSpace", json!({"glyphs": ["v"], "method": "tight", "beam": 900}));
    assert_eq!(out["skipped"][0]["reason"], "the outline does not reach the beam", "{out}");

    // A side with a key keeps its value; a width key, a lock skip the layer.
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["z"], "value": "=x"}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["w"], "value": "=x"}));
    lock(&mut s, "k");
    let before_w = lrw(&s, "w");
    let before_k = lrw(&s, "k");
    let out = run(&mut s, "spacing.autoSpace", json!({"glyphs": ["z", "w", "k"], "method": "tight"}));
    assert_eq!(lrw(&s, "z"), (15.0, 0.0, 315.0), "the left key keeps 15 from x");
    assert_eq!(lrw(&s, "w"), before_w);
    assert_eq!(lrw(&s, "k"), before_k);
    let reasons: Vec<(&str, &str)> =
        out["skipped"].as_array().unwrap().iter().map(|v| (v["glyph"].as_str().unwrap(), v["reason"].as_str().unwrap())).collect();
    assert_eq!(reasons, [("w", "its width has a metrics key"), ("k", "the glyph is locked")]);
}

#[test]
fn spacing_auto_space_refusals_change_nothing() {
    let mut s = Session::with_document();
    draw(&mut s, "x", rect(20.0, 0.0, 320.0, 500.0), 600.0);
    for (p, says) in [
        (json!({"glyphs": ["x"], "beam": 250}), "beam"),
        (json!({"glyphs": ["x"], "area": 50, "separation": 100}), "not both"),
        (json!({"glyphs": ["x"], "method": "loose"}), "method"),
        (json!({"glyphs": ["x"], "masters": ["nope"]}), "nope"),
        (json!({"glyphs": ["x"], "masters": []}), "empty"),
        (json!({"glyphs": []}), "empty"),
        (json!({"glyphs": ["x"], "step": 0.5}), "step"),
        (json!({"glyphs": ["x"], "min": 50, "max": 10}), "min"),
        (json!({"glyphs": ["x"], "percentOfUpm": 1e9, "method": "custom"}), "percentOfUpm"),
        // No n, o, H or O has ink to calibrate on.
        (json!({"glyphs": ["x"]}), "calibrate"),
        (json!({"glyphs": ["x"], "model": "area"}), "calibrate"),
        // Nor has a reference that is empty on every side.
        (json!({"glyphs": ["x"], "references": ["n"]}), "calibrate"),
        (json!({"glyphs": ["x"], "references": vec!["x"; 10_000]}), "at most"),
        (json!({"glyphs": ["x"], "references": ["nope"]}), "nope"),
        (json!({"glyphs": ["x"], "references": ["x"], "model": "area"}), "references"),
        (json!({"glyphs": ["x"], "references": ["x"], "method": "tight"}), "references"),
        (json!({"glyphs": ["x"], "model": "classes", "method": "tight"}), "model"),
        (json!({"glyphs": ["x"], "model": "rounder"}), "model"),
    ] {
        let e = refused(&mut s, "spacing.autoSpace", p.clone());
        assert!(e.contains(says), "{p}: {e}");
    }
    // Without a control the area model takes over, and the result says so.
    let out = run(&mut s, "spacing.autoSpace", json!({"glyphs": ["x"], "area": 30}));
    assert_eq!(out["models"], json!({"m01": "area"}));
    assert_eq!(lrw(&s, "x"), (30.0, 30.0, 360.0));
}

#[test]
fn spacing_center_in_width_centres_and_takes_a_ratio() {
    let mut s = Session::with_document();
    draw(&mut s, "c", rect(100.0, 0.0, 400.0, 500.0), 600.0);
    s.edit("anchor", |f| {
        f.glyph_mut("c").unwrap().layers[0].anchors.push(Anchor::new("top", 250.0, 500.0));
        Ok(())
    })
    .unwrap();
    let out = undo_restores(&mut s, "spacing.centerInWidth", json!({"glyphs": ["c"]}));
    assert_eq!(lrw(&s, "c"), (150.0, 150.0, 600.0));
    assert_eq!(out["values"]["c"]["m01"], json!({"left": 150.0, "right": 150.0}));
    assert_eq!(s.font().unwrap().glyph("c").unwrap().layers[0].anchors[0].x, 300.0, "the anchor moves along");
    // 1:2 puts a third of the 300 units left; a number is left ÷ right.
    run(&mut s, "spacing.centerInWidth", json!({"glyphs": ["c"], "ratio": "1:2"}));
    assert_eq!(lrw(&s, "c"), (100.0, 200.0, 600.0));
    run(&mut s, "spacing.centerInWidth", json!({"glyph": "c", "ratio": 2}));
    assert_eq!(lrw(&s, "c"), (200.0, 100.0, 600.0));
    run(&mut s, "spacing.centerInWidth", json!({"glyphs": ["c"], "ratio": 0.5}));
    assert_eq!(lrw(&s, "c"), (100.0, 200.0, 600.0));
    // Empty glyphs are skipped.
    let out = run(&mut s, "spacing.centerInWidth", json!({"glyphs": ["c", "d"]}));
    assert_eq!(out["skipped"][0]["glyph"], "d", "{out}");
    for ratio in [json!("1:x"), json!("0:0"), json!(-1), json!("2"), json!(f64::MAX)] {
        refused(&mut s, "spacing.centerInWidth", json!({"glyphs": ["c"], "ratio": ratio}));
    }
    lock(&mut s, "c");
    let e = refused(&mut s, "spacing.centerInWidth", json!({"glyph": "c"}));
    assert!(e.contains("locked"), "{e}");
}

#[test]
fn edit_copy_metrics_onto_three_glyphs() {
    let mut s = Session::with_document();
    draw(&mut s, "n", rect(50.0, 0.0, 430.0, 500.0), 500.0);
    draw(&mut s, "a", rect(0.0, 0.0, 200.0, 500.0), 300.0);
    draw(&mut s, "b", rect(100.0, 0.0, 150.0, 300.0), 300.0);
    draw(&mut s, "c", rect(-20.0, 0.0, 600.0, 500.0), 700.0);
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["c"], "value": "=a"}));
    assert!(s.font().unwrap().glyph("c").unwrap().info.metrics_keys.left.is_some());

    // Without `to`, only the values.
    let font = s.doc().unwrap().font.clone();
    let out = run(&mut s, "edit.copyMetrics", json!({"from": "n", "what": ["rsb", "lsb", "lsb"]}));
    assert_eq!(out["values"], json!({"m01": {"lsb": 50.0, "rsb": 70.0}}));
    assert!(Arc::ptr_eq(&font, &s.doc().unwrap().font));

    let out = undo_restores(&mut s, "edit.copyMetrics", json!({"from": "n", "what": ["lsb", "rsb"], "to": ["a", "b", "c"]}));
    assert_eq!(out["glyphs"], json!(["a", "b", "c"]));
    assert_eq!(lrw(&s, "a"), (50.0, 70.0, 320.0));
    assert_eq!(lrw(&s, "b"), (50.0, 70.0, 170.0));
    assert_eq!(lrw(&s, "c"), (50.0, 70.0, 740.0));
    assert_eq!(s.font().unwrap().glyph("c").unwrap().info.metrics_keys.left, None, "a copied value replaces the key");

    run(&mut s, "edit.copyMetrics", json!({"from": "n", "what": ["width", "verticalAdvance"], "to": ["a"]}));
    assert_eq!(lrw(&s, "a"), (50.0, 250.0, 500.0));
    // The font's ascender 800 to descender -200.
    assert_eq!(s.font().unwrap().glyph("a").unwrap().layers[0].info.vert_width, Some(1000.0));

    for p in [
        json!({"from": "n", "what": ["height"], "to": ["a"]}),
        json!({"from": "n", "what": [], "to": ["a"]}),
        json!({"from": "nope", "what": ["width"], "to": ["a"]}),
        json!({"from": "n", "what": ["width"], "to": ["nope"]}),
        json!({"from": "d", "what": ["lsb"], "to": ["a"]}),
        json!({"from": "n", "what": ["width"], "to": ["a"], "layers": ["nope"]}),
    ] {
        refused(&mut s, "edit.copyMetrics", p);
    }
}

#[test]
fn spacing_set_sidebearings_measure_at_the_beam() {
    let mut s = Session::with_document();
    draw(&mut s, "v", triangle(), 600.0);
    let out = run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["v"], "value": 30, "beam": 250}));
    assert_eq!(out["values"]["v"], 30.0);
    run(&mut s, "spacing.setRightSidebearing", json!({"glyphs": ["v"], "value": 40, "beam": 250}));
    let f = s.font().unwrap();
    let l = &f.glyph("v").unwrap().layers[0];
    assert_eq!(sidebearings_at_height(f, l, 250.0).unwrap(), Some((30.0, 40.0)));
    assert_eq!(lrw(&s, "v"), (-70.0, -60.0, 270.0), "the bounds stick out past the beam's values");
    let out = run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["v"], "value": 30, "beam": 600}));
    assert_eq!(out["skipped"], json!(["v"]));
    for (id, p) in [
        ("spacing.setLeftSidebearing", json!({"glyphs": ["v"], "value": "=n", "beam": 250})),
        ("spacing.setWidth", json!({"glyphs": ["v"], "value": 500, "beam": 250})),
        ("spacing.setRightSidebearing", json!({"glyphs": ["v"], "value": 10, "beam": 1e300})),
    ] {
        refused(&mut s, id, p);
    }
}

#[test]
fn spacing_auto_space_takes_the_method_and_percentage_of_the_settings() {
    let mut s = Session::with_document();
    draw(&mut s, "I", rect(20.0, 0.0, 120.0, 700.0), 300.0);
    let upm = f64::from(s.font().unwrap().units_per_em);
    let call = json!({"glyphs": ["I"]});

    let out = run(&mut s, "spacing.autoSpace", json!({"glyphs": ["I"], "method": "custom", "percentOfUpm": 1}));
    assert_eq!(out["method"], "custom");

    run(&mut s, "settings.set", json!({"id": "spacing.autoSpaceMethod", "value": "tight"}));
    assert_eq!(run(&mut s, "spacing.autoSpace", call.clone())["method"], "tight");
    assert_eq!(lrw(&s, "I"), (0.0, 0.0, 100.0));
    // Optical-only parameters are judged against the stored method, and the message says where it is from.
    let e = refused(&mut s, "spacing.autoSpace", json!({"glyphs": ["I"], "model": "area"}));
    assert!(e.contains("spacing.autoSpaceMethod"), "{e}");

    run(&mut s, "settings.set", json!({"id": "spacing.autoSpaceMethod", "value": "custom"}));
    run(&mut s, "settings.set", json!({"id": "spacing.autoSpacePercent", "value": 3}));
    let share = (upm * 0.03).round();
    assert_eq!(run(&mut s, "spacing.autoSpace", call.clone())["method"], "custom");
    assert_eq!(lrw(&s, "I"), (share, share, 100.0 + 2.0 * share));

    // The call wins over the setting; an explicit custom without a percentage uses the stored one.
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["I"], "percentOfUpm": 1}));
    let one = (upm * 0.01).round();
    assert_eq!(lrw(&s, "I"), (one, one, 100.0 + 2.0 * one));
    run(&mut s, "settings.set", json!({"id": "spacing.autoSpaceMethod", "value": "tight"}));
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["I"], "method": "custom"}));
    assert_eq!(lrw(&s, "I"), (share, share, 100.0 + 2.0 * share));

    // A value that is not a method, or a percentage out of range, is refused and the stored one stays.
    refused(&mut s, "settings.set", json!({"id": "spacing.autoSpaceMethod", "value": "loose"}));
    refused(&mut s, "settings.set", json!({"id": "spacing.autoSpacePercent", "value": 101}));
    assert_eq!(run(&mut s, "spacing.autoSpace", call)["method"], "tight");
}

/// `composite` holds one component of `base`, placed by hand at x = `dx`.
fn compose(s: &mut Session, composite: &str, base: &str, dx: f64, width: f64) {
    s.edit("compose", |f| {
        let mut c = Component::new(base, dx, 0.0);
        c.info.alignment = Alignment::Disabled;
        let mut g = f.glyph_mut(composite)?;
        g.layers[0].shapes = vec![Shape::Component(c)];
        g.layers[0].width = width;
        Ok(())
    })
    .unwrap();
}

/// The arch of `h` is `n`, placed by hand beside a stem of its own. When `n` gets other sides, `keepComposites` leaves the
/// drawing of `h` as it was.
#[test]
fn a_letter_with_a_part_placed_by_hand_keeps_its_drawing() {
    for (keep, right) in [(true, 120.0), (false, 170.0)] {
        let mut s = Session::with_document();
        draw(&mut s, "n", rect(50.0, 0.0, 450.0, 500.0), 480.0);
        compose(&mut s, "h", "n", 130.0, 700.0);
        run(&mut s, "path.addPath", json!({"glyph": "h", "nodes": rect(50.0, 0.0, 130.0, 700.0)}));
        assert_eq!(lrw(&s, "h"), (50.0, 120.0, 700.0));
        undo_restores(&mut s, "spacing.autoSpace", json!({"glyphs": ["n"], "method": "tight", "keepComposites": keep}));
        assert_eq!((lrw(&s, "n"), lrw(&s, "h")), ((0.0, 0.0, 400.0), (50.0, right, 700.0)));
    }
}

/// A locked letter lets `n` change, by whichever command: the shape of `n` in it is moved back, and nothing else is.
#[test]
fn a_locked_letter_looks_the_same_after_its_part_got_other_sides() {
    let mut s = Session::with_document();
    draw(&mut s, "n", rect(50.0, 0.0, 450.0, 500.0), 480.0);
    compose(&mut s, "h", "n", 130.0, 700.0);
    run(&mut s, "path.addPath", json!({"glyph": "h", "nodes": rect(50.0, 0.0, 130.0, 700.0)}));
    // Alignment leaves a locked letter alone, so this one doesn't follow `n` either.
    compose(&mut s, "a", "n", 0.0, 480.0);
    s.edit("align", |f| {
        let mut g = f.glyph_mut("a")?;
        let Shape::Component(c) = &mut g.layers[0].shapes[0] else { panic!("a component") };
        c.info.alignment = Alignment::Default;
        Ok(())
    })
    .unwrap();
    lock(&mut s, "h");
    lock(&mut s, "a");
    let drawn = |s: &Session| ["h", "a"].map(|name| (s.font().unwrap().outline(name, "m01").unwrap(), lrw(s, name)));
    let before = drawn(&s);
    for (id, params) in [
        ("spacing.autoSpace", json!({"glyphs": ["n"], "method": "tight", "keepComposites": true})),
        ("glyph.transformMetrics", json!({"glyphs": ["n"], "width": 600, "difference": "left", "keepComposites": true})),
        ("spacing.setLeftSidebearing", json!({"glyphs": ["n"], "value": 70, "keepComposites": true})),
    ] {
        let n = lrw(&s, "n");
        undo_restores(&mut s, id, params);
        assert_ne!(lrw(&s, "n"), n, "{id}");
        assert_eq!(drawn(&s), before, "{id}");
    }
}

/// Moving `n` moves it in `a` and `b` too, whichever order the call names them in.
#[test]
fn composites_placed_by_hand_end_up_with_the_values_reported() {
    let fixture = || {
        let mut s = Session::with_document();
        draw(&mut s, "n", rect(50.0, 0.0, 450.0, 500.0), 480.0);
        compose(&mut s, "a", "n", 20.0, 700.0);
        compose(&mut s, "b", "a", -10.0, 640.0);
        s
    };
    let mut s = fixture();
    let out = undo_restores(&mut s, "spacing.autoSpace", json!({"glyphs": ["b", "a", "n"], "method": "custom", "percentOfUpm": 4}));
    for name in ["n", "a", "b"] {
        assert_eq!(lrw(&s, name), (40.0, 40.0, 480.0), "{name}: {out}");
        assert_eq!(out["values"][name]["m01"], json!({"left": 40.0, "right": 40.0}));
    }
    let mut s = fixture();
    let out = undo_restores(&mut s, "spacing.centerInWidth", json!({"glyphs": ["b", "a", "n"]}));
    for (name, side, width) in [("n", 40.0, 480.0), ("a", 150.0, 700.0), ("b", 120.0, 640.0)] {
        assert_eq!(lrw(&s, name), (side, side, width), "{name}: {out}");
        assert_eq!(out["values"][name]["m01"], json!({"left": side, "right": side}));
    }
    let mut s = fixture();
    draw(&mut s, "x", rect(30.0, 0.0, 130.0, 500.0), 190.0);
    run(&mut s, "edit.copyMetrics", json!({"from": "x", "what": ["lsb", "rsb"], "to": ["b", "a", "n"]}));
    for name in ["n", "a", "b"] {
        assert_eq!(lrw(&s, name), (30.0, 60.0, 490.0), "{name}");
    }
}

#[test]
fn a_copied_vertical_advance_replaces_the_key_of_its_field() {
    let mut s = Session::with_document();
    run(&mut s, "spacing.setVerticalWidth", json!({"glyphs": ["o"], "value": 1100}));
    run(&mut s, "spacing.setVerticalWidth", json!({"glyphs": ["n"], "value": "=o-100"}));
    run(&mut s, "spacing.setVerticalWidth", json!({"glyphs": ["a"], "value": 700}));
    run(&mut s, "edit.copyMetrics", json!({"from": "a", "what": ["verticalAdvance"], "to": ["n"]}));
    let g = s.font().unwrap().glyph("n").unwrap();
    assert_eq!(g.layers[0].info.vert_width, Some(700.0));
    assert_eq!((&g.info.metrics_keys.vert_width, &g.layers[0].info.metrics_keys.vert_width), (&None, &None), "an old key would undo the copy");
}

/// Two masters with n and H spaced differently in each, b and E to be spaced after them.
fn two_masters() -> (Session, [String; 2]) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (id, stem) in ids.iter().zip([(60.0, 440.0), (80.0, 480.0)]) {
        for (glyph, top, side) in [("n", 500.0, stem.0), ("H", 700.0, stem.0 + 10.0), ("b", 500.0, 100.0), ("E", 700.0, 100.0)] {
            let nodes = rect(side, 0.0, if side == 100.0 { 300.0 } else { stem.1 }, top);
            run(&mut s, "path.addPath", json!({"glyph": glyph, "layer": id, "nodes": nodes}));
            run(&mut s, "spacing.setWidth", json!({"glyphs": [glyph], "layer": id, "value": 500}));
        }
    }
    (s, [ids[0].clone(), ids[1].clone()])
}

/// `(left, right)` of a glyph's layer.
fn sides(s: &Session, glyph: &str, master: &str) -> (f64, f64) {
    let f = s.font().unwrap();
    let l = f.glyph(glyph).unwrap().layers.iter().find(|l| l.id == master).unwrap();
    let m = |field| metric(f, l, field).unwrap().unwrap();
    (m(Field::Left), m(Field::Right))
}

#[test]
fn a_distance_is_added_to_what_the_controls_have_in_each_master() {
    for model in ["classes", "area"] {
        let (mut s, ids) = two_masters();
        let call = json!({"glyphs": ["n", "H", "b", "E"], "model": model});
        run(&mut s, "spacing.autoSpace", call.clone());
        let plain: Vec<_> = ids.iter().flat_map(|id| ["n", "H", "b", "E"].map(|g| sides(&s, g, id))).collect();
        run(&mut s, "edit.undo", json!({}));
        let mut with = call.clone();
        with["distance"] = json!(12);
        undo_restores(&mut s, "spacing.autoSpace", with);
        let moved: Vec<_> = ids.iter().flat_map(|id| ["n", "H", "b", "E"].map(|g| sides(&s, g, id))).collect();
        // Rounding to whole units may take one off.
        for (was, now) in plain.iter().zip(&moved) {
            assert!((now.0 - was.0 - 12.0).abs() <= 1.0 && (now.1 - was.1 - 12.0).abs() <= 1.0, "{model}: {was:?} {now:?}");
        }
        assert_ne!(plain.first(), plain.get(4), "{model}: each master from its own n");
    }
}

#[test]
fn a_distance_moves_the_reference_glyphs_from_where_they_are() {
    let (mut s, ids) = two_masters();
    let was: Vec<_> = ids.iter().flat_map(|id| ["n", "H"].map(|g| sides(&s, g, id))).collect();
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["n", "H"], "distance": -7}));
    let now: Vec<_> = ids.iter().flat_map(|id| ["n", "H"].map(|g| sides(&s, g, id))).collect();
    assert_eq!(now, was.iter().map(|(l, r)| (l - 7.0, r - 7.0)).collect::<Vec<_>>());
}

#[test]
fn a_master_without_controls_is_left_out_of_a_distance_and_named() {
    let (mut s, ids) = two_masters();
    for glyph in ["n", "H"] {
        s.edit("undraw", |f| {
            f.glyph_mut(glyph)?.layer_mut(&ids[1]).unwrap().shapes.clear();
            Ok(())
        })
        .unwrap();
    }
    let before = sides(&s, "b", &ids[1]);
    let out = run(&mut s, "spacing.autoSpace", json!({"glyphs": ["b"], "distance": 10}));
    assert_eq!(out["glyphs"], json!(["b"]));
    assert_eq!(sides(&s, "b", &ids[1]), before);
    let left_out = out["skipped"].as_array().unwrap().iter().find(|e| e["layer"] == json!(ids[1])).unwrap();
    assert!(left_out["reason"].as_str().unwrap().contains("Bold"), "{out}");
}

#[test]
fn a_distance_is_refused_where_it_has_nothing_to_differ_from() {
    let (mut s, _) = two_masters();
    for extra in
        [json!({"area": 40}), json!({"separation": 80}), json!({"method": "tight"}), json!({"method": "custom"}), json!({"distance": 100_000})]
    {
        let mut call = json!({"glyphs": ["b"], "distance": 10});
        call.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        refused(&mut s, "spacing.autoSpace", call);
    }
    // Zero is as if it were not given.
    run(&mut s, "spacing.autoSpace", json!({"glyphs": ["b"], "distance": 0, "method": "tight"}));
    run(&mut s, "settings.set", json!({"id": "spacing.autoSpaceMethod", "value": "tight"}));
    let e = refused(&mut s, "spacing.autoSpace", json!({"glyphs": ["b"], "distance": 10}));
    assert!(e.contains("spacing.autoSpaceMethod"), "{e}");
}
