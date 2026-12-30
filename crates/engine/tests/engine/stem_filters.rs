//! The stem filters (M13.24): `filter.adjustStems`, `filter.changeWeight`,
//! `filter.condenseExtend` and `filter.changeXHeight`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Font, Shape};
use glyphcraft_testkit::oval;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn layer(s: &mut Session, glyph: &str) -> Value {
    run(s, "layer.inspect", json!({"glyph": glyph}))
}

/// Every node of the glyph's paths as (x, y).
fn points(s: &mut Session, glyph: &str) -> Vec<(f64, f64)> {
    layer(s, glyph)["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|shape| shape["nodes"].as_array().cloned().unwrap_or_default())
        .map(|n| (n["x"].as_f64().unwrap(), n["y"].as_f64().unwrap()))
        .collect()
}

fn bounds(s: &mut Session, glyph: &str) -> (f64, f64, f64, f64) {
    let p = points(s, glyph);
    let f = |pick: fn(&(f64, f64)) -> f64, min: bool| {
        p.iter().map(pick).fold(if min { f64::INFINITY } else { f64::NEG_INFINITY }, if min { f64::min } else { f64::max })
    };
    (f(|p| p.0, true), f(|p| p.1, true), f(|p| p.0, false), f(|p| p.1, false))
}

fn width(s: &mut Session, glyph: &str) -> f64 {
    layer(s, glyph)["width"].as_f64().unwrap()
}

fn font(s: &Session) -> Value {
    serde_json::to_value(s.font().unwrap()).unwrap()
}

/// `H`: 80-unit stems at 0 and 520, a 60-unit crossbar from 300 to 360, cap height 700. `o`: a
/// bowl 80 units thick at the sides and 70 at the top and bottom. `x`: a bar from the baseline to
/// the x-height with a 15-unit serif step.
fn fixture() -> Session {
    let mut s = Session::with_document();
    let h = [(0, 0), (80, 0), (80, 300), (520, 300), (520, 0), (600, 0), (600, 700), (520, 700), (520, 360), (80, 360), (80, 700), (0, 700)];
    let nodes: Vec<Value> = h.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
    run(&mut s, "path.addPath", json!({"glyph": "H", "nodes": nodes}));
    run(&mut s, "path.addPath", json!({"glyph": "o", "nodes": oval(250.0, 260.0, 250.0, 260.0)}));
    // A negative radius mirrors the oval, so the counter runs clockwise.
    run(&mut s, "path.addPath", json!({"glyph": "o", "nodes": oval(250.0, 260.0, 170.0, -190.0)}));
    let x = [(0, 0), (200, 0), (200, 15), (140, 15), (140, 250), (140, 500), (60, 500), (60, 250), (60, 15), (0, 15)];
    let nodes: Vec<Value> = x.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
    run(&mut s, "path.addPath", json!({"glyph": "x", "nodes": nodes}));
    s
}

#[test]
fn adjust_stems_changes_the_stems_whose_width_a_rule_holds() {
    let mut s = fixture();
    let out = run(
        &mut s,
        "filter.adjustStems",
        json!({"glyphs": ["H", "o"], "vertical": [{"from": 70, "to": 90, "offset": 20}], "horizontal": [{"from": 50, "to": 65, "set": 40}]}),
    );
    assert_eq!(out["glyphs"], json!(["H", "o"]));
    // H: two vertical stems and the crossbar; o: its two sides (its 70-unit top and bottom are
    // outside the horizontal rule's range).
    assert_eq!(out["stems"], 5);
    let h = points(&mut s, "H");
    for x in [-10.0, 90.0, 510.0, 610.0] {
        assert!(h.iter().any(|p| p.0 == x), "H has no node at x = {x}: {h:?}");
    }
    assert!(h.contains(&(90.0, 310.0)) && h.contains(&(90.0, 350.0)), "the crossbar is 40 units: {h:?}");
    let o = points(&mut s, "o");
    for p in [(-10.0, 260.0), (90.0, 260.0), (410.0, 260.0), (510.0, 260.0), (250.0, 520.0), (250.0, 450.0)] {
        assert!(o.contains(&p), "o has no node at {p:?}: {o:?}");
    }

    // A stem out of every range, and a rule that would make a stem narrower than a unit.
    let mut s = fixture();
    let before = font(&s);
    let none = run(&mut s, "filter.adjustStems", json!({"glyph": "H", "vertical": [{"from": 100, "to": 200, "set": 50}]}));
    assert_eq!(none["glyphs"], json!([]));
    assert_eq!(none["skipped"][0]["reason"], "no stem matched");
    assert!(s.execute("filter.adjustStems", &json!({"glyph": "H", "vertical": [{"from": 70, "to": 90, "offset": -85}]})).is_err());
    for bad in [
        json!({"glyph": "H"}),
        json!({"glyph": "H", "vertical": [{"from": 70, "to": 90}]}),
        json!({"glyph": "H", "vertical": [{"from": 70, "to": 90, "set": 60, "offset": 1}]}),
        json!({"glyph": "H", "vertical": [{"from": 90, "to": 70, "set": 60}]}),
        json!({"glyph": "H", "vertical": [{"from": 70, "to": 90, "set": 60, "scale": 2}]}),
        json!({"glyph": "H", "vertical": "wide"}),
    ] {
        assert!(s.execute("filter.adjustStems", &bad).is_err(), "{bad}");
    }
    assert_eq!(font(&s), before, "a refused run changes nothing");
}

#[test]
fn change_weight_keeps_heights_with_method_lcg() {
    let mut s = fixture();
    let w = width(&mut s, "H");
    run(&mut s, "filter.changeWeight", json!({"glyph": "H", "amount": 20, "method": "lcg", "keep": "width"}));
    assert_eq!(bounds(&mut s, "H"), (-10.0, 0.0, 610.0, 700.0), "the cap height and baseline stay");
    assert_eq!(width(&mut s, "H"), w, "the width was to be kept");

    // By default the sidebearings stay: H still begins at 0 and the width grows with the stems.
    let mut s = fixture();
    run(&mut s, "filter.changeWeight", json!({"glyph": "H", "amount": 20}));
    assert_eq!(bounds(&mut s, "H"), (0.0, 0.0, 620.0, 700.0));
    assert_eq!(width(&mut s, "H"), w + 20.0);

    // Kept counters: the right stem moves over by the amount, and the width grows by that too.
    let mut s = fixture();
    run(&mut s, "filter.changeWeight", json!({"glyph": "H", "amount": 20, "keep": "counters"}));
    assert_eq!(bounds(&mut s, "H"), (0.0, 0.0, 640.0, 700.0));
    let h = points(&mut s, "H");
    assert!(h.iter().any(|p| p.0 == 100.0) && h.iter().any(|p| p.0 == 540.0), "the counter stays 440 wide: {h:?}");
    assert_eq!(width(&mut s, "H"), w + 40.0);

    // cjk only expands.
    let mut s = fixture();
    run(&mut s, "filter.changeWeight", json!({"glyph": "H", "amount": 20, "method": "cjk"}));
    assert_eq!(bounds(&mut s, "H"), (-10.0, -10.0, 610.0, 710.0));

    // A lowercase glyph keeps the x-height.
    let mut s = fixture();
    run(&mut s, "filter.changeWeight", json!({"glyph": "x", "amount": 10, "method": "lcg"}));
    let (_, y0, _, y1) = bounds(&mut s, "x");
    assert_eq!((y0, y1), (0.0, 500.0));

    let mut s = fixture();
    for bad in [
        json!({"glyph": "H"}),
        json!({"glyph": "H", "amount": 20, "method": "custom"}),
        json!({"glyph": "H", "amount": 20, "method": "heavy"}),
        json!({"glyph": "H", "amount": 20, "zones": {"bottom": 700, "top": 0}}),
        json!({"glyph": "H", "amount": 5000}),
        json!({"glyph": "H", "amount": 20, "keep": "nothing"}),
    ] {
        assert!(s.execute("filter.changeWeight", &bad).is_err(), "{bad}");
    }
}

#[test]
fn condense_keeps_stem_widths_within_one_unit() {
    let mut s = fixture();
    let w = width(&mut s, "H");
    run(&mut s, "filter.condenseExtend", json!({"glyph": "H", "counters": {"scale": 80}}));
    let h = points(&mut s, "H");
    let mut xs: Vec<f64> = h.iter().map(|p| p.0).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    assert_eq!(xs, vec![0.0, 80.0, 432.0, 512.0], "the stems stay 80 wide and the counter is 80% of 440");
    assert_eq!(width(&mut s, "H"), w - 88.0);

    // Round stems keep their widths too.
    let mut s = fixture();
    run(&mut s, "filter.condenseExtend", json!({"glyph": "o", "counters": {"scale": 50}, "sidebearings": {"add": 10}}));
    let o = points(&mut s, "o");
    assert!(o.contains(&(10.0, 260.0)) && o.contains(&(90.0, 260.0)), "{o:?}");
    assert!(o.contains(&(260.0, 260.0)) && o.contains(&(340.0, 260.0)), "the 340-unit counter halves: {o:?}");

    for bad in [json!({"glyph": "H"}), json!({"glyph": "H", "counters": {"scale": 0}}), json!({"glyph": "H", "counters": {"size": 3}})] {
        assert!(s.execute("filter.condenseExtend", &bad).is_err(), "{bad}");
    }
}

/// The stems of a letter made of overlapping shapes, or of shapes and parts, stay as thick as those of one in one piece.
#[test]
fn condense_keeps_the_stems_of_overlapping_shapes_and_parts() {
    let mut s = fixture();
    let rect = |s: &mut Session, glyph: &str, x: i32, y: i32, w: i32, h: i32| {
        run(s, "path.addRectangle", json!({"glyph": glyph, "x": x, "y": y, "width": w, "height": h}));
    };
    for name in ["three", "bar", "mixed"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    rect(&mut s, "bar", 0, 0, 80, 700);
    for (x, y, w, h) in [(0, 0, 80, 700), (520, 0, 80, 700), (60, 300, 480, 60)] {
        rect(&mut s, "three", x, y, w, h);
    }
    rect(&mut s, "mixed", 0, 0, 80, 700);
    rect(&mut s, "mixed", 60, 300, 480, 60);
    let w = width(&mut s, "H");
    for name in ["three", "mixed"] {
        edit_layer(&mut s, name, |l| {
            l.width = w;
            if name == "mixed" {
                let mut stem = Component::new("bar", 520.0, 0.0);
                stem.info.alignment = Alignment::Disabled;
                l.shapes.push(Shape::Component(stem));
            }
        });
    }
    run(&mut s, "filter.condenseExtend", json!({"glyphs": ["H", "three", "mixed"], "counters": {"scale": 65}, "sidebearings": {"scale": 85}}));
    let mut xs = |name: &str| {
        let mut xs: Vec<f64> = points(&mut s, name).iter().map(|p| p.0).collect();
        xs.sort_by(f64::total_cmp);
        xs.dedup();
        (xs, width(&mut s, name))
    };
    assert_eq!(xs("H").0, vec![0.0, 80.0, 366.0, 446.0]);
    assert_eq!(xs("three"), (vec![0.0, 60.0, 80.0, 366.0, 386.0, 446.0], xs("H").1));
    assert_eq!(xs("mixed"), (vec![0.0, 60.0, 80.0, 386.0], xs("H").1));
    assert_eq!(offsets(&s, "mixed"), vec![(366.0, 0.0)]);
}

#[test]
fn change_x_height_keeps_serifs_below_the_serif_height() {
    let mut s = fixture();
    run(&mut s, "filter.changeXHeight", json!({"glyph": "x", "to": 540, "serifHeight": 20}));
    let x = points(&mut s, "x");
    assert!(x.contains(&(0.0, 0.0)) && x.contains(&(0.0, 15.0)) && x.contains(&(140.0, 15.0)), "the serif stays: {x:?}");
    assert!(x.contains(&(140.0, 540.0)) && x.contains(&(60.0, 540.0)), "the x-height moves: {x:?}");
    // 250 sits in the stretched band: 20 + 230 × 500 / 460.
    assert!(x.contains(&(140.0, 270.0)), "{x:?}");

    // Locked glyphs are skipped in a list and refused alone.
    run(&mut s, "glyph.toggleLocked", json!({"glyph": "H", "locked": true}));
    let out = run(&mut s, "filter.changeXHeight", json!({"glyphs": ["H", "x"], "to": 500}));
    assert_eq!(out["skipped"][0]["glyph"], "H");
    assert!(s.execute("filter.changeXHeight", &json!({"glyph": "H", "to": 500})).is_err());
    assert!(s.execute("filter.changeXHeight", &json!({"glyph": "x", "to": 30, "serifHeight": 20})).is_err());
}

#[test]
#[ignore = "long: runs with the full command sweep (docs/testing.md)"]
fn a_stem_filter_over_many_heavy_glyphs_stops_at_one_budget_and_changes_nothing_long() {
    use glyphcraft_engine::model::{Glyph, Layer, Path, Shape};
    // Each glyph: a 20 × 20 grid of small squares, so every layer pairs thousands of edges and
    // tests the ink of the whole grid each time.
    let mut s = Session::with_document();
    let names: Vec<String> = (0..200).map(|i| format!("grid{i}")).collect();
    s.edit("fixture", |f| {
        for name in &names {
            let mut l = Layer::new("m01", 600.0);
            for row in 0..20u32 {
                for col in 0..20u32 {
                    l.shapes.push(Shape::Path(Path::rect(f64::from(col) * 20.0, f64::from(row) * 20.0, 10.0, 10.0)));
                }
            }
            let mut g = Glyph::new(name);
            g.layers.push(l);
            f.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    let before = font(&s);
    let start = std::time::Instant::now();
    let err = s
        .execute(
            "filter.adjustStems",
            &json!({"glyphs": names, "vertical": [{"from": 1, "to": 2000, "offset": 1}], "horizontal": [{"from": 1, "to": 2000, "offset": 1}]}),
        )
        .unwrap_err()
        .to_string();
    assert!(start.elapsed() < std::time::Duration::from_secs(120), "{:?}", start.elapsed());
    assert!(err.contains("work limit"), "{err}");
    assert_eq!(font(&s), before);
}

/// The master layer of `glyph`, edited.
fn edit_layer(s: &mut Session, glyph: &str, f: impl FnOnce(&mut glyphcraft_engine::model::Layer)) {
    s.edit("setup", |font: &mut Font| {
        f(font.glyph_mut(glyph)?.layer_mut("m01").unwrap());
        Ok(())
    })
    .unwrap();
}

fn anchors(s: &Session, glyph: &str) -> Vec<(String, f64, f64)> {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap();
    layer.anchors.iter().map(|a| (a.name.clone(), a.x, a.y)).collect()
}

fn offsets(s: &Session, glyph: &str) -> Vec<(f64, f64)> {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap();
    layer
        .shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Component(c) => Some(c.affine().translation()).map(|t| (t.x, t.y)),
            _ => None,
        })
        .collect()
}

/// `n`: 80-unit stems at 50 and 470, sidebearings 50, width 600, x-height 500, with `top` at its middle, a locked
/// anchor, and a `dot` component that alignment leaves alone.
fn anchored() -> Session {
    let mut s = Session::with_document();
    let n = [(50, 0), (130, 0), (130, 430), (470, 430), (470, 0), (550, 0), (550, 500), (50, 500)];
    let nodes: Vec<Value> = n.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
    run(&mut s, "path.addPath", json!({"glyph": "n", "nodes": nodes}));
    run(&mut s, "path.addPath", json!({"glyph": "o", "nodes": oval(0.0, 0.0, 40.0, 40.0)}));
    edit_layer(&mut s, "n", |l| {
        l.width = 600.0;
        let mut held = Anchor::new("held", 300.0, 500.0);
        held.info.locked = true;
        l.anchors = vec![Anchor::new("top", 300.0, 500.0), held];
        let mut dot = Component::new("o", 300.0, 600.0);
        dot.info.alignment = Alignment::Disabled;
        l.shapes.push(Shape::Component(dot));
    });
    s
}

#[test]
fn condense_carries_unlocked_anchors_and_unaligned_components_across() {
    let mut s = anchored();
    run(&mut s, "filter.condenseExtend", json!({"glyph": "n", "counters": {"scale": 50}}));
    // The counter 340 becomes 170, so the glyph is 430 wide and its middle 215.
    assert_eq!(width(&mut s, "n"), 430.0);
    assert_eq!(anchors(&s, "n"), vec![("top".into(), 215.0, 500.0), ("held".into(), 300.0, 500.0)]);
    // The offset moves by what the map does to it relative to the origin: 215 - 25, the origin going to 25.
    assert_eq!(offsets(&s, "n"), vec![(190.0, 600.0)]);
}

#[test]
fn change_x_height_lifts_anchors_and_component_offsets() {
    let mut s = anchored();
    run(&mut s, "filter.changeXHeight", json!({"glyph": "n", "from": 500, "to": 550}));
    assert_eq!(anchors(&s, "n"), vec![("top".into(), 300.0, 550.0), ("held".into(), 300.0, 500.0)]);
    // 600 lies between the x-height and the ascender, which stays.
    let y = offsets(&s, "n")[0].1;
    assert!(y > 600.0 && y < 650.0, "{y}");
}

#[test]
fn change_weight_moves_anchors_with_the_stems_only_when_counters_are_kept() {
    let mut s = anchored();
    run(&mut s, "filter.changeWeight", json!({"glyph": "n", "amount": 40, "keep": "width"}));
    assert_eq!(anchors(&s, "n")[0], ("top".into(), 300.0, 500.0));
    let mut s = anchored();
    run(&mut s, "filter.changeWeight", json!({"glyph": "n", "amount": 40, "keep": "counters"}));
    // The first stem moves right by 20 and the second by 60, the middle of the counter by 40; heights stay.
    assert_eq!(anchors(&s, "n"), vec![("top".into(), 340.0, 500.0), ("held".into(), 300.0, 500.0)]);
}

/// Shapes that would cross themselves with the whole change: a part of it, or none, and the reply names them.
#[test]
fn a_drawing_without_room_for_a_change_of_weight_gets_less_and_is_named() {
    let part = [(470, 550), (40, 160), (500, 100), (460, 130), (450, 130)];
    let none = [(140, 640), (300, 230), (440, 190), (150, 160), (600, 370), (520, 370)];
    let mut s = fixture();
    for (glyph, shape) in [("part", &part[..]), ("none", &none[..])] {
        run(&mut s, "glyph.newGlyph", json!({"name": glyph}));
        let nodes: Vec<Value> = shape.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
        run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": nodes}));
    }
    let before = (points(&mut s, "part"), points(&mut s, "none"));
    let out = run(&mut s, "filter.changeWeight", json!({"glyphs": ["H", "part", "none"], "amount": 40, "method": "cjk"}));
    assert_eq!(out["glyphs"], json!(["H", "part"]));
    let limited: Vec<(&str, bool, bool)> = out["limited"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["glyph"].as_str().unwrap(), v["share"].as_f64().unwrap() > 0.0, v["share"].as_f64().unwrap() < 1.0))
        .collect();
    assert_eq!(limited, [("part", true, true), ("none", false, true)], "{out}");
    assert_eq!(out["skipped"][0]["glyph"], "none");
    assert_ne!(points(&mut s, "part"), before.0);
    assert_eq!(points(&mut s, "none"), before.1);
}

#[test]
fn a_level_stroke_can_get_less_than_an_upright_one() {
    let mut s = fixture();
    run(&mut s, "filter.changeWeight", json!({"glyph": "H", "amount": 30, "horizontal": 10, "keep": "width"}));
    let h = points(&mut s, "H");
    assert_eq!(bounds(&mut s, "H"), (-15.0, 0.0, 615.0, 700.0));
    let bar: Vec<f64> = h.iter().filter(|p| p.0 == 95.0 && p.1 > 100.0 && p.1 < 600.0).map(|p| p.1).collect();
    assert!(((bar[0] - bar[1]).abs() - 70.0).abs() <= 1.0, "60 and 10, on whole units: {h:?}");
}

/// `U`: a left leg of 160 units, a right one of 90 and a bar of 60 between them, cap height 700. `H`: two stems of 160.
fn thick_and_thin() -> Session {
    let mut s = Session::with_document();
    let u = [(0, 0), (590, 0), (590, 700), (500, 700), (500, 60), (160, 60), (160, 700), (0, 700)];
    let h = [(0, 0), (160, 0), (160, 300), (500, 300), (500, 0), (660, 0), (660, 700), (500, 700), (500, 360), (160, 360), (160, 700), (0, 700)];
    for (glyph, shape) in [("U", &u[..]), ("H", &h[..])] {
        let nodes: Vec<Value> = shape.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
        run(&mut s, "path.addPath", json!({"glyph": glyph, "nodes": nodes}));
    }
    s
}

/// The widths of the two legs, and the height of the bar between them.
fn legs(s: &mut Session) -> [f64; 3] {
    let p = points(s, "U");
    [p[6].0 - p[7].0, p[2].0 - p[3].0, p[4].1 - p[1].1]
}

#[test]
fn a_thin_leg_stays_thin_when_thick_and_thin_strokes_have_a_thickness_of_their_own() {
    let near = |got: [f64; 3], wanted: [f64; 3]| assert!(got.iter().zip(wanted).all(|(a, b)| (a - b).abs() <= 1.0), "{got:?}, not {wanted:?}");
    let mut s = thick_and_thin();
    run(&mut s, "filter.changeWeight", json!({"glyph": "U", "thickNow": 160, "thinNow": 90, "thick": 280, "thin": 110}));
    // The bar gets 73.3 units. The heights are then set back to 0 and 700, by less the further from them, which takes back
    // 1.3 at the top of the bar.
    near(legs(&mut s), [280.0, 110.0, 72.0]);
    let (_, y0, _, y1) = bounds(&mut s, "U");
    assert_eq!((y0, y1), (0.0, 700.0));

    // The master's own numbers, and units added to them.
    let mut s = thick_and_thin();
    let told = s.query("filter.strokeThickness", &json!({"thick": 257.6})).unwrap()["masters"][0].clone();
    assert_eq!((&told["thick"], &told["thin"], &told["contrast"]), (&json!(160.0), &json!(90.0), &json!(true)), "{told}");
    assert_eq!(told["thinFor"], json!(120.0), "a third more, as in the Bold: {told}");
    run(&mut s, "filter.changeWeight", json!({"glyph": "U", "addThick": -40, "addThin": -9}));
    near(legs(&mut s), [120.0, 81.0, 54.0]);

    let mut s = thick_and_thin();
    let before = font(&s);
    for bad in [json!({"thick": 280, "amount": 20}), json!({"addThick": -300}), json!({"thickNow": 160}), json!({"thick": 0})] {
        let mut call = bad.clone();
        call["glyph"] = json!("U");
        assert!(s.execute("filter.changeWeight", &call).is_err(), "{bad}");
    }
    assert_eq!(font(&s), before, "a refused call changes nothing");
}

#[test]
fn a_layer_of_components_alone_is_handled_and_an_aligned_composite_still_fits() {
    let mut s = anchored();
    edit_layer(&mut s, "n", |l| {
        l.shapes.retain(|shape| matches!(shape, Shape::Path(_)));
        l.anchors.truncate(1);
    });
    run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb"}));
    run(&mut s, "path.addPath", json!({"glyph": "acutecomb", "nodes": [{"x": -40, "y": 550}, {"x": 40, "y": 550}, {"x": 40, "y": 650}]}));
    edit_layer(&mut s, "acutecomb", |l| l.anchors = vec![Anchor::new("_top", 0.0, 500.0)]);
    run(&mut s, "glyph.newGlyph", json!({"name": "nacute"}));
    edit_layer(&mut s, "nacute", |l| {
        l.shapes = vec![Shape::Component(Component::new("n", 0.0, 0.0)), Shape::Component(Component::new("acutecomb", 300.0, 0.0))];
    });
    // A composite whose components are placed by hand.
    run(&mut s, "glyph.newGlyph", json!({"name": "loose"}));
    edit_layer(&mut s, "loose", |l| {
        l.width = 600.0;
        let mut c = Component::new("n", 0.0, 0.0);
        c.info.alignment = Alignment::Disabled;
        l.shapes = vec![Shape::Component(c)];
    });

    let out = run(&mut s, "filter.condenseExtend", json!({"glyphs": ["n", "nacute", "loose"], "counters": {"scale": 50}}));
    assert_eq!(anchors(&s, "n")[0].1, 215.0);
    // The mark's `_top` (at its origin) sits on the condensed `top`.
    assert_eq!(offsets(&s, "nacute"), vec![(0.0, 0.0), (215.0, 0.0)]);
    assert_eq!(width(&mut s, "nacute"), 430.0);
    // The hand-placed composite gets its own width from what it draws; its component stays at the origin.
    assert_eq!(width(&mut s, "loose"), 430.0, "{out}");
    assert_eq!(offsets(&s, "loose"), vec![(0.0, 0.0)]);
}

#[test]
fn a_drawing_without_an_advance_is_not_narrowed_and_gets_no_width_from_a_change_of_weight() {
    let mut s = fixture();
    edit_layer(&mut s, "o", |layer| layer.width = 0.0);
    let before = points(&mut s, "o");
    let out = run(&mut s, "filter.condenseExtend", json!({"glyphs": ["H", "o"], "counters": {"scale": 70}, "sidebearings": {"scale": 80}}));
    assert_eq!((&out["glyphs"], &out["skipped"][0]["glyph"]), (&json!(["H"]), &json!("o")), "{out}");
    assert_eq!((width(&mut s, "o"), points(&mut s, "o")), (0.0, before.clone()));
    run(&mut s, "filter.changeWeight", json!({"glyph": "o", "amount": -10, "counters": "retain"}));
    assert_eq!(width(&mut s, "o"), 0.0);
    assert_ne!(points(&mut s, "o"), before, "its strokes still get thinner");
}

#[test]
fn change_x_height_moves_the_line_only_with_every_small_letter() {
    let mut s = fixture();
    let line = |s: &Session| {
        let font = s.font().unwrap();
        font.metric_pos(&font.masters[0], glyphcraft_engine::model::metric::X_HEIGHT, 0.0)
    };
    let before = line(&s);
    run(&mut s, "filter.changeXHeight", json!({"glyph": "x", "to": 540}));
    assert_eq!(line(&s), before, "o is a small letter too");
    run(&mut s, "filter.changeXHeight", json!({"glyphs": ["o", "x"], "to": 560}));
    assert_eq!(line(&s), 560.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(line(&s), before, "one step for the outlines and the line");
}

#[test]
fn accented_letters_condensed_together_change_their_letter_once_and_keep_the_accents() {
    let mut s = anchored();
    for (mark, nodes) in [("acutecomb", [(-40, 550), (40, 550), (40, 650)]), ("circumflexcomb", [(-60, 550), (60, 550), (0, 640)])] {
        run(&mut s, "glyph.newGlyph", json!({"name": mark}));
        let nodes: Vec<Value> = nodes.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
        run(&mut s, "path.addPath", json!({"glyph": mark, "nodes": nodes}));
        edit_layer(&mut s, mark, |l| l.anchors = vec![Anchor::new("_top", 0.0, 500.0)]);
    }
    for (letter, mark) in [("nacute", "acutecomb"), ("ncircumflex", "circumflexcomb")] {
        run(&mut s, "glyph.newGlyph", json!({"name": letter}));
        edit_layer(&mut s, letter, |l| {
            l.shapes = vec![Shape::Component(Component::new("n", 0.0, 0.0)), Shape::Component(Component::new(mark, 300.0, 0.0))];
        });
    }
    let narrow = |s: &mut Session, glyphs: Value| {
        run(s, "filter.condenseExtend", json!({"glyphs": glyphs, "counters": {"scale": 50}}));
    };
    let before = (points(&mut s, "n"), points(&mut s, "acutecomb"), points(&mut s, "circumflexcomb"));
    narrow(&mut s, json!(["n"]));
    let once = points(&mut s, "n");
    assert_ne!(once, before.0);
    run(&mut s, "edit.undo", json!({}));

    narrow(&mut s, json!(["nacute", "ncircumflex"]));
    assert_eq!(points(&mut s, "n"), once);
    assert_eq!((points(&mut s, "acutecomb"), points(&mut s, "circumflexcomb")), (before.1, before.2));
    assert_eq!((width(&mut s, "nacute"), width(&mut s, "ncircumflex")), (width(&mut s, "n"), width(&mut s, "n")));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(points(&mut s, "n"), before.0);
}
