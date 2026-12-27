//! Auto-kerning, Kern to Distance, group building, pair rules and vertical kerning (M13.21):
//! exact gaps on simple shapes, the auto-kerning options, groups found from side profiles,
//! removal by rule, vertical pairs from horizontal ones; one undo step each, and refusals that
//! change nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::{EngineError, Session};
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

fn draw(s: &mut Session, glyph: &str, paths: &[Value], width: f64) {
    for nodes in paths {
        run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes}));
    }
    run(s, "spacing.setWidth", json!({"glyphs": [glyph], "value": width}));
}

/// The left-to-right pair stored in the first master under these spellings.
fn kern(s: &Session, left: &str, right: &str) -> Option<f64> {
    s.font().unwrap().kerning.ltr.get("m01", left, right)
}

/// A triangle standing on its tip: top corners at `x` and `x + 400` on height 500, the tip at
/// `x + 200` on the baseline. Its left side reaches `x` only at the top.
fn v_shape(x: f64) -> Value {
    json!([{"x": x, "y": 500}, {"x": x + 400.0, "y": 500}, {"x": x + 200.0, "y": 0}])
}

#[test]
fn kerning_kern_to_distance_gives_the_exact_gap() {
    let mut s = Session::with_document();
    draw(&mut s, "l", &[rect(50.0, 0.0, 150.0, 700.0)], 200.0);
    draw(&mut s, "i", &[rect(30.0, 0.0, 130.0, 500.0)], 160.0);
    draw(&mut s, "v", &[v_shape(10.0)], 420.0);
    let out = undo_restores(&mut s, "kerning.kernToDistance", json!({"pairs": [["l", "i"], ["l", "v"]], "distance": 20}));
    // l and i stand 50 + 30 = 80 apart at every height.
    assert_eq!(kern(&s, "l", "i"), Some(-60.0));
    // l and v come closest at v's top corner: 50 + 10 = 60, found between two sampled rows.
    assert_eq!(kern(&s, "l", "v"), Some(-40.0));
    let gap = out["pairs"][1]["gap"].as_f64().unwrap();
    assert!((gap - 60.0).abs() < 0.01, "{out}");
    assert_eq!(out["pairs"][0]["previous"], Value::Null);

    // Without pairs, every stored pair is set again; with apply false nothing is stored.
    let out = run(&mut s, "kerning.kernToDistance", json!({"distance": 0, "apply": false}));
    let values: Vec<f64> = out["pairs"].as_array().unwrap().iter().map(|p| p["value"].as_f64().unwrap()).collect();
    assert_eq!(values, [-80.0, -60.0], "{out}");
    assert_eq!(kern(&s, "l", "i"), Some(-60.0));

    assert!(refused(&mut s, "kerning.kernToDistance", json!({"pairs": [["l", "i"]]})).contains("distance"));
    refused(&mut s, "kerning.kernToDistance", json!({"pairs": [["l", "i"]], "distance": 10, "direction": "vertical"}));
    refused(&mut s, "kerning.kernToDistance", json!({"pairs": [["l"]], "distance": 10}));
    refused(&mut s, "kerning.kernToDistance", json!({"pairs": [["l", "nosuch"]], "distance": 10}));
    refused(&mut s, "kerning.kernToDistance", json!({"pairs": [], "distance": 10}));
}

/// A row of a reply, by the pair it stores.
fn row<'a>(out: &'a Value, left: &str, right: &str) -> &'a Value {
    let found = out["pairs"].as_array().unwrap().iter().find(|r| r["left"] == left && r["right"] == right);
    found.unwrap_or_else(|| panic!("{left} {right} in {out}"))
}

fn value(out: &Value, left: &str, right: &str) -> f64 {
    row(out, left, right)["value"].as_f64().unwrap()
}

#[test]
fn kerning_auto_kern_goes_toward_the_reference_gap_with_its_options() {
    // n has 60 units each side, i has 20; v and w reach 120 and 30 from theirs at the top corners alone.
    let mut s = Session::with_document();
    draw(&mut s, "n", &[rect(60.0, 0.0, 440.0, 500.0)], 500.0);
    draw(&mut s, "i", &[rect(20.0, 0.0, 80.0, 500.0)], 100.0);
    draw(&mut s, "v", &[v_shape(120.0)], 550.0);
    draw(&mut s, "w", &[v_shape(30.0)], 460.0);
    let pairs = json!([["n", "i"], ["n", "v"], ["n", "n"]]);
    let out = undo_restores(&mut s, "kerning.autoKern", json!({"pairs": pairs, "round": 1}));
    let targets = &out["targets"]["m01"];
    assert_eq!(targets["lowercase"], targets["capitals"], "without H, capitals take the lowercase target");
    // Tighter than n n, but without touching: left alone. More open than n n, so closer, about half of the way.
    let off = |r: &Value| r["target"].as_f64().unwrap() - r["gap"].as_f64().unwrap();
    let (tight, open) = (row(&out, "n", "i"), row(&out, "n", "v"));
    assert!(off(tight) > 20.0 && off(open) < -20.0, "{out}");
    assert_eq!((&tight["value"], &tight["result"]), (&json!(0.0), &json!("dropped")));
    assert_eq!(open["value"], json!((off(open) * 0.45 + 0.5).floor()));
    assert_eq!((kern(&s, "n", "i"), kern(&s, "n", "v")), (None, open["value"].as_f64()), "stored as listed");
    assert_eq!((row(&out, "n", "n")["result"].as_str(), kern(&s, "n", "n")), (Some("dropped"), None));

    // With a target of its own a call loosens it, a quarter of the way.
    let out = run(&mut s, "kerning.autoKern", json!({"pairs": [["n", "i"]], "round": 1, "separation": 200}));
    let tight = row(&out, "n", "i");
    assert_eq!(tight["value"], json!((off(tight) * 0.225 + 0.5).floor()));
    assert_eq!(kern(&s, "n", "i"), tight["value"].as_f64());

    // Stored pairs are kept by default.
    let stored = kern(&s, "n", "i");
    let out = run(&mut s, "kerning.autoKern", json!({"pairs": [["n", "i"]], "separation": 500}));
    assert_eq!((&out["pairs"][0]["result"], &out["pairs"][0]["previous"]), (&json!("kept"), &json!(stored)));
    assert_eq!(kern(&s, "n", "i"), stored);
    // A target gap takes the place of the reference; rounding takes multiples.
    let wide = run(&mut s, "kerning.autoKern", json!({"pairs": [["n", "i"]], "separation": 500, "keepExisting": false, "apply": false, "round": 10}));
    assert_eq!(wide["pairs"][0]["target"], json!(500.0));
    assert!(value(&wide, "n", "i") > stored.unwrap() && value(&wide, "n", "i") % 10.0 == 0.0, "{wide}");
    // Only closer: the loosening pair is dropped, and its stored pair removed.
    let out = run(&mut s, "kerning.autoKern", json!({"pairs": pairs, "onlyCloser": true, "keepExisting": false}));
    assert_eq!((&row(&out, "n", "i")["result"], &row(&out, "n", "v")["result"]), (&json!("removed"), &json!("set")));
    assert_eq!(kern(&s, "n", "i"), None);
    // Smaller than the least value: dropped.
    let out = run(&mut s, "kerning.autoKern", json!({"pairs": pairs, "minKern": 400, "keepExisting": false}));
    assert_eq!((&row(&out, "n", "v")["result"], kern(&s, "n", "v")), (&json!("removed"), None));
    // n w is open as well, but its corners already stand 90 apart: it stops near 70% of the 120 of n n.
    let near = value(&run(&mut s, "kerning.autoKern", json!({"pairs": [["n", "w"]], "round": 1, "apply": false})), "n", "w");
    assert!((-8.0..=-5.0).contains(&near), "{near}");
    // Touching measures the closest approach under a slope: n w stand 90 apart, n n 120.
    let out = run(&mut s, "kerning.autoKern", json!({"pairs": [["n", "w"]], "touching": true, "apply": false}));
    assert!((out["pairs"][0]["gap"].as_f64().unwrap() - 90.0).abs() < 5.0 && value(&out, "n", "w") > 0.0, "{out}");
    assert_eq!(kern(&s, "n", "v"), None, "a preview stores nothing");
    // Glyph lists make every pair of the two; the most one height counts, in units or x-heights.
    let lists = |more: Value| {
        let mut p = json!({"glyphsLeft": ["n"], "glyphsRight": ["i", "v"], "apply": false});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let gap = |out: &Value| row(out, "n", "v")["gap"].as_f64().unwrap();
    let open = run(&mut s, "kerning.autoKern", lists(json!({})));
    assert_eq!(open["pairs"].as_array().unwrap().len(), 2);
    let (units, share) =
        (run(&mut s, "kerning.autoKern", lists(json!({"depth": 150}))), run(&mut s, "kerning.autoKern", lists(json!({"depthShare": 0.3}))));
    assert_eq!(gap(&units), gap(&share));
    assert!(gap(&units) < gap(&open));

    refused(&mut s, "kerning.autoKern", json!({"pairs": pairs, "depth": 100, "depthShare": 0.2}));
    refused(&mut s, "kerning.autoKern", json!({"pairs": pairs, "depthShare": 1e9}));
    refused(&mut s, "kerning.autoKern", json!({}));
    refused(&mut s, "kerning.autoKern", json!({"glyphsLeft": ["n"]}));
    refused(&mut s, "kerning.autoKern", json!({"pairs": pairs, "direction": "vertical"}));
    refused(&mut s, "kerning.autoKern", json!({"pairs": pairs, "masters": ["nosuch"]}));
    refused(&mut s, "kerning.autoKern", json!({"pairs": pairs, "step": 0.1}));
    refused(&mut s, "kerning.autoKern", json!({"pairs": [["n", "@nosuch"]]}));
}

/// The arm of f runs into l, so the two are moved apart. The i passes under the arm and is not.
#[test]
fn auto_kern_moves_glyphs_apart_only_where_they_touch() {
    let mut s = Session::with_document();
    draw(&mut s, "n", &[rect(60.0, 0.0, 440.0, 500.0)], 500.0);
    draw(&mut s, "f", &[rect(60.0, 0.0, 140.0, 700.0), rect(60.0, 660.0, 400.0, 700.0)], 200.0);
    draw(&mut s, "l", &[rect(60.0, 0.0, 140.0, 700.0)], 200.0);
    draw(&mut s, "i", &[rect(60.0, 0.0, 140.0, 440.0)], 200.0);
    let out = run(&mut s, "kerning.autoKern", json!({"pairs": [["f", "l"], ["f", "i"]], "round": 1}));
    assert!((10.0..=140.0).contains(&value(&out, "f", "l")), "{out}");
    assert!(value(&out, "f", "i") <= 0.0, "{out}");
}

/// Capitals with serifs 700 high, drawn as polygons: H, and A and V whose serifs stand on their feet and arms. Serifs make
/// H H open in the middle, which is what hid the hole of A V.
fn serif_capitals(s: &mut Session) {
    let stem = |x: f64| {
        json!([{"x": x, "y": 0}, {"x": x + 240.0, "y": 0}, {"x": x + 240.0, "y": 30}, {"x": x + 160.0, "y": 40}, {"x": x + 160.0, "y": 660},
            {"x": x + 240.0, "y": 670}, {"x": x + 240.0, "y": 700}, {"x": x, "y": 700}, {"x": x, "y": 670}, {"x": x + 80.0, "y": 660},
            {"x": x + 80.0, "y": 40}, {"x": x, "y": 30}])
    };
    draw(s, "H", &[stem(35.0), stem(425.0), rect(150.0, 330.0, 550.0, 370.0)], 700.0);
    // A triangle with a foot at each corner; V is the same turned over.
    let a = [(5.0, 0.0), (205.0, 0.0), (205.0, 30.0), (140.0, 40.0), (330.0, 560.0), (520.0, 40.0), (455.0, 30.0), (455.0, 0.0), (695.0, 0.0)];
    let a = [&a[..], &[(695.0, 30.0), (625.0, 40.0), (380.0, 700.0), (320.0, 700.0), (75.0, 40.0), (5.0, 30.0)]].concat();
    let nodes = |points: Vec<(f64, f64)>| Value::Array(points.into_iter().map(|(x, y)| json!({"x": x, "y": y})).collect());
    draw(s, "V", &[nodes(a.iter().map(|(x, y)| (*x, 700.0 - y)).collect())], 700.0);
    draw(s, "A", &[nodes(a)], 700.0);
}

#[test]
fn kerning_auto_kern_brings_diagonals_with_serifs_closer_at_any_units_per_em() {
    let mut s = Session::with_document();
    serif_capitals(&mut s);
    let pairs = json!([["A", "V"], ["V", "A"], ["H", "H"]]);
    let at_1000 = run(&mut s, "kerning.autoKern", json!({"pairs": pairs, "apply": false}));
    assert!((-200.0..=-40.0).contains(&value(&at_1000, "A", "V")), "{at_1000}");
    assert_eq!((value(&at_1000, "V", "A"), value(&at_1000, "H", "H")), (value(&at_1000, "A", "V"), 0.0));
    // The same drawing in other units gives the same kerning.
    run(&mut s, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 2000}));
    let at_2000 = run(&mut s, "kerning.autoKern", json!({"pairs": pairs, "apply": false}));
    assert!((value(&at_2000, "A", "V") / 2.0 - value(&at_1000, "A", "V")).abs() <= 5.0, "{at_2000}");
    run(&mut s, "font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 100}));
    let at_100 = run(&mut s, "kerning.autoKern", json!({"pairs": pairs, "apply": false}));
    assert!((value(&at_100, "A", "V") * 10.0 - value(&at_1000, "A", "V")).abs() <= 10.0, "rounded to units there: {at_100}");
}

#[test]
fn kerning_auto_kern_counts_and_stores_values_through_groups() {
    let mut s = Session::with_document();
    serif_capitals(&mut s);
    for (new, from) in [("Aacute", "A"), ("W", "V")] {
        if new == "Aacute" {
            run(&mut s, "glyph.newGlyph", json!({"name": new}));
        }
        run(&mut s, "path.addPath", json!({"glyph": new, "nodes": [{"x": 5, "y": 0}, {"x": 695, "y": 0}, {"x": 350, "y": 700}]}));
        run(&mut s, "spacing.setWidth", json!({"glyphs": [new], "value": 700}));
        let command = if from == "A" { "kerning.setRightGroup" } else { "kerning.setLeftGroup" };
        run(&mut s, command, json!({"glyphs": [from, new], "group": from}));
    }
    let ask = |more: Value| {
        let mut p = json!({"pairs": [["A", "V"], ["Aacute", "V"], ["Aacute", "W"]]});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    // Three pairs, one stored pair: for the groups, as the preview says, and no exceptions beside it.
    let preview = run(&mut s, "kerning.autoKern", ask(json!({"apply": false})));
    assert_eq!(preview["pairs"].as_array().unwrap().len(), 1, "{preview}");
    assert_eq!(preview["pairs"][0]["for"].as_array().unwrap().len(), 3);
    let shown = value(&preview, "@A", "@V");
    assert_eq!((&preview["rows"][0]["left"], &preview["rows"][0]["now"], &preview["rows"][0]["new"]), (&json!("@A"), &Value::Null, &json!(shown)));
    run(&mut s, "kerning.autoKern", ask(json!({})));
    let applied = |s: &mut Session, l: &str, r: &str| s.query("kerning.getPair", &json!({"left": l, "right": r})).unwrap()["value"].as_f64();
    for (l, r) in [("A", "V"), ("Aacute", "V"), ("Aacute", "W")] {
        assert_eq!((kern(&s, l, r), applied(&mut s, l, r)), (None, Some(shown)), "{l} {r}");
    }

    // The value the groups give counts as stored, and is what Now shows.
    run(&mut s, "kerning.setPair", json!({"left": "@A", "right": "@V", "value": -176}));
    let kept = run(&mut s, "kerning.autoKern", ask(json!({})));
    assert_eq!((&kept["pairs"][0]["result"], &kept["pairs"][0]["previous"]), (&json!("kept"), &json!(-176.0)));
    assert_eq!(applied(&mut s, "A", "V"), Some(-176.0));
    let new = run(&mut s, "kerning.autoKern", ask(json!({"keepExisting": false, "apply": false})));
    assert_eq!((&new["rows"][0]["now"], &new["rows"][0]["new"]), (&json!(-176.0), &json!(shown)));

    // An exception is a stored value of its own: a new value goes there, the groups keep theirs.
    run(&mut s, "kerning.setPair", json!({"left": "Aacute", "right": "W", "value": -10}));
    let out = run(&mut s, "kerning.autoKern", json!({"pairs": [["Aacute", "W"]], "keepExisting": false}));
    assert_eq!((&out["pairs"][0]["left"], &out["pairs"][0]["previous"]), (&json!("Aacute"), &json!(-10.0)));
    assert_eq!((applied(&mut s, "Aacute", "W"), applied(&mut s, "A", "V")), (out["pairs"][0]["value"].as_f64(), Some(-176.0)));
    // Dropped, it stays as a 0: gone, it would give the pair the -176 of its groups.
    run(&mut s, "kerning.autoKern", json!({"pairs": [["Aacute", "W"]], "keepExisting": false, "minKern": 1000}));
    assert_eq!(applied(&mut s, "Aacute", "W"), Some(0.0));

    // kerning.reviewRows reads the same values.
    let rows = s.query("kerning.reviewRows", &json!({"text": "A V\nAacute W\n", "propose": {"keepExisting": false}})).unwrap();
    assert_eq!((&rows["rows"][0]["value"], &rows["rows"][1]["value"]), (&json!(-176.0), &json!(0.0)));
    assert_eq!(rows["rows"][0]["proposed"]["value"], json!(shown));
}

/// A pair without a value to give ends at 0 on the canvas whatever else is stored, before the call or by it.
#[test]
fn kerning_auto_kern_dropped_pairs_let_no_other_value_through() {
    for stored in [
        json!([["A", "@V", -10], ["@A", "V", -50]]),
        json!([["A", "V", -10], ["@A", "@V", -50]]),
        json!([["A", "V", -10]]),
        json!([["@A", "@V", -50]]),
        json!([["@A", "V", -50], ["@A", "@V", -30]]),
    ] {
        let mut s = Session::with_document();
        serif_capitals(&mut s);
        run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["A", "H"], "group": "A"}));
        run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["V"], "group": "V"}));
        for pair in stored.as_array().unwrap() {
            run(&mut s, "kerning.setPair", json!({"left": pair[0], "right": pair[1], "value": pair[2]}));
        }
        let p = json!({"pairs": [["A", "V"]], "keepExisting": false, "minKern": 1000});
        let out = run(&mut s, "kerning.autoKern", p);
        let now = s.query("kerning.getPair", &json!({"left": "A", "right": "V"})).unwrap()["value"].as_f64().unwrap_or(0.0);
        assert_eq!(now, 0.0, "{stored}: {out}");
    }
    // A pair stored under two spellings is gone under both.
    let mut s = Session::with_document();
    serif_capitals(&mut s);
    run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["A"], "group": "A"}));
    s.edit("Two spellings", |f| {
        let ltr = &mut Arc::make_mut(&mut f.kerning).ltr;
        ltr.set("m01", "@MMK_L_A", "V", -50.0);
        ltr.set("m01", "public.kern1.A", "V", -30.0);
        Ok(())
    })
    .unwrap();
    assert_eq!((kern(&s, "@MMK_L_A", "V"), kern(&s, "public.kern1.A", "V")), (Some(-50.0), Some(-30.0)));
    run(&mut s, "kerning.autoKern", json!({"pairs": [["A", "V"]], "keepExisting": false, "minKern": 1000}));
    assert_eq!((kern(&s, "@MMK_L_A", "V"), kern(&s, "public.kern1.A", "V")), (None, None));
    // The exception is dropped (it would loosen) in the call that gives its groups a value.
    let mut s = Session::with_document();
    serif_capitals(&mut s);
    run(&mut s, "glyph.newGlyph", json!({"name": "Aacute"}));
    draw(&mut s, "Aacute", &[rect(0.0, 0.0, 700.0, 700.0)], 700.0);
    run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["A", "Aacute"], "group": "A"}));
    run(&mut s, "kerning.setPair", json!({"left": "Aacute", "right": "V", "value": -10}));
    let p = json!({"pairs": [["A", "V"], ["Aacute", "V"]], "keepExisting": false, "onlyCloser": true});
    let out = run(&mut s, "kerning.autoKern", p.clone());
    assert!(value(&out, "@A", "V") < 0.0 && kern(&s, "Aacute", "V") == Some(0.0), "{out}");
    // One of the pairs asked for skipped: the stored pair it comes to stays.
    let mut p = p;
    p["skip"] = json!([{"left": "A", "right": "V", "master": "m01"}]);
    assert_eq!(row(&run(&mut s, "kerning.autoKern", p), "@A", "V")["result"], "skipped");
    // So it does when only another pair that comes to it is asked for.
    let mut s = Session::with_document();
    serif_capitals(&mut s);
    run(&mut s, "glyph.newGlyph", json!({"name": "Aacute"}));
    draw(&mut s, "Aacute", &[rect(0.0, 0.0, 700.0, 700.0)], 700.0);
    run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["A", "Aacute"], "group": "A"}));
    run(&mut s, "kerning.setPair", json!({"left": "@A", "right": "V", "value": -50}));
    let p = json!({"pairs": [["Aacute", "V"]], "keepExisting": false, "skip": [{"left": "A", "right": "V", "master": "m01"}]});
    assert_eq!((row(&run(&mut s, "kerning.autoKern", p), "@A", "V")["result"].as_str(), kern(&s, "@MMK_L_A", "V")), (Some("skipped"), Some(-50.0)));
}

#[test]
fn kerning_auto_kern_skips_marks_and_joined_letters_and_measures_heights_the_font_leaves_out() {
    let mut s = Session::with_document();
    serif_capitals(&mut s);
    let ask = json!({"pairs": [["A", "V"]], "apply": false});
    let usual = run(&mut s, "kerning.autoKern", ask.clone());
    for metric in ["x-Height", "Cap Height"] {
        run(&mut s, "font.master.setMetric", json!({"masters": [0], "metric": metric, "position": 0}));
    }
    let unset = run(&mut s, "kerning.autoKern", ask);
    assert_eq!(value(&unset, "A", "V"), value(&usual, "A", "V"));

    for name in ["acutecomb", "beh-ar.init", "reh-ar.fina", "reh-ar"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
        draw(&mut s, name, &[rect(20.0, 0.0, 180.0, 300.0)], 200.0);
    }
    let p = json!({"pairs": [["A", "acutecomb"], ["A", "space"]], "apply": false});
    let out = run(&mut s, "kerning.autoKern", p);
    assert_eq!((out["pairs"].as_array().unwrap().len(), out["skipped"].as_array().unwrap().len()), (0, 2), "{out}");
    // In one group with an accent of its own: the mark stays out, and the accent is kerned.
    run(&mut s, "glyph.newGlyph", json!({"name": "acute"}));
    draw(&mut s, "acute", &[rect(20.0, 500.0, 180.0, 700.0)], 200.0);
    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["acutecomb", "acute"], "group": "top"}));
    let p = json!({"pairs": [["A", "acutecomb"], ["A", "acute"]], "apply": false});
    let out = run(&mut s, "kerning.autoKern", p);
    assert_eq!(out["pairs"][0]["for"], json!([["A", "acute"]]), "{out}");
    assert_eq!((out["pairs"].as_array().unwrap().len(), &out["skipped"][0]["right"]), (1, &json!("acutecomb")), "{out}");
    let p = json!({"pairs": [["beh-ar.init", "reh-ar.fina"], ["reh-ar", "beh-ar.init"]], "direction": "rtl", "apply": false});
    let out = run(&mut s, "kerning.autoKern", p);
    assert_eq!(out["skipped"][0]["reason"], "the two letters join");
    assert_eq!((&out["pairs"][0]["left"], out["skipped"].as_array().unwrap().len()), (&json!("reh-ar"), 1), "{out}");
}

/// A group is measured on a form that joins only where nothing else was asked for: the value of two letters that stand
/// apart is theirs, whatever else is in their groups.
#[test]
fn kerning_auto_kern_measures_letters_that_stand_apart_and_not_the_joined_form_of_their_group() {
    let mut s = Session::with_document();
    serif_capitals(&mut s);
    for (name, left) in [("beh-ar.init", 20.0), ("alef-ar", 150.0), ("alef-ar.fina", 0.0)] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
        draw(&mut s, name, &[rect(left, 0.0, 180.0, 600.0)], 200.0 + left);
    }
    let ask = |second: &str| json!({"pairs": [["beh-ar.init", second]], "direction": "rtl", "round": 1, "separation": 400, "apply": false});
    let alone = run(&mut s, "kerning.autoKern", ask("alef-ar"))["pairs"][0]["value"].clone();
    assert!(alone.as_f64().is_some_and(|v| v != 0.0), "{alone}");
    // The member named like the group is the one it is measured on.
    run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["alef-ar", "alef-ar.fina"], "group": "alef-ar.fina"}));
    let grouped = run(&mut s, "kerning.autoKern", ask("alef-ar"));
    assert_eq!((&grouped["pairs"][0]["right"], &grouped["pairs"][0]["value"]), (&json!("@alef-ar.fina"), &alone), "{grouped}");
    let groups = run(&mut s, "kerning.autoKern", ask("@alef-ar.fina"));
    assert_eq!((&groups["skipped"][0]["reason"], groups["pairs"].as_array().map(Vec::len)), (&json!("the two letters join"), Some(0)), "{groups}");
}

/// The left half of `oval(250, 250, 200, 250)`, closed by a vertical line at x 250.
fn left_bowl() -> Value {
    let k = 0.5523;
    let on = |x: f64, y: f64| json!({"x": x, "y": y, "type": "curve", "smooth": true});
    let off = |x: f64, y: f64| json!({"x": x, "y": y, "type": "offcurve"});
    json!([
        {"x": 250, "y": 500},
        off(250.0 - 200.0 * k, 500.0),
        off(50.0, 250.0 + 250.0 * k),
        on(50.0, 250.0),
        off(50.0, 250.0 - 250.0 * k),
        off(250.0 - 200.0 * k, 0.0),
        on(250.0, 0.0),
    ])
}

#[test]
fn kerning_build_groups_finds_round_and_straight_sides() {
    let mut s = Session::with_document();
    let o = oval(250.0, 250.0, 200.0, 250.0);
    draw(&mut s, "o", std::slice::from_ref(&o), 500.0);
    // e: the o with a bar inside, which no profile sees.
    draw(&mut s, "e", &[o, rect(60.0, 240.0, 440.0, 260.0)], 500.0);
    // c: the o's left half with two terminals on the right.
    draw(&mut s, "c", &[left_bowl(), rect(250.0, 400.0, 420.0, 480.0), rect(250.0, 20.0, 420.0, 100.0)], 470.0);
    // d and q: the same bowl with a stem on the right, rising above the x-height or falling
    // below the baseline; the parts in the overshoot zones are not compared.
    draw(&mut s, "d", &[left_bowl(), rect(250.0, 0.0, 390.0, 500.0), rect(390.0, 0.0, 450.0, 700.0)], 500.0);
    draw(&mut s, "q", &[left_bowl(), rect(250.0, 0.0, 390.0, 500.0), rect(390.0, -200.0, 450.0, 500.0)], 500.0);
    let p = json!({"glyphs": ["o", "e", "c", "d", "q"], "maxDifference": 10});
    let before = s.font().unwrap().clone();
    let out = run(&mut s, "kerning.buildGroups", p.clone());
    assert_eq!(s.font().unwrap(), &before, "without apply, only a proposal");
    // Glyph order: c, d, e, o, q. Every left side is the same bowl.
    assert_eq!(out["groups"]["left"], json!([{"name": "c", "glyphs": ["c", "d", "e", "o", "q"]}]), "{out}");
    // Right sides: stems with stems, rounds with rounds; c stays alone.
    assert_eq!(out["groups"]["right"], json!([{"name": "d", "glyphs": ["d", "q"]}, {"name": "e", "glyphs": ["e", "o"]}]), "{out}");

    let mut apply = p.clone();
    apply["apply"] = json!(true);
    let out = undo_restores(&mut s, "kerning.buildGroups", apply.clone());
    assert_eq!(out["glyphs"], json!(["c", "d", "e", "o", "q"]));
    let groups = |name: &str| {
        let g = &s.font().unwrap().glyph(name).unwrap().kern_groups;
        (g.left.clone(), g.right.clone())
    };
    assert_eq!(groups("c"), (Some("c".into()), None));
    assert_eq!(groups("q"), (Some("c".into()), Some("d".into())));
    assert_eq!(groups("o"), (Some("c".into()), Some("e".into())));
    // Again: every glyph keeps its groups, and c alone on the right gets none.
    let out = run(&mut s, "kerning.buildGroups", apply);
    assert_eq!(out["glyphs"], json!([]));
    assert_eq!(out["groups"], json!({"left": [], "right": []}));

    refused(&mut s, "kerning.buildGroups", json!({"glyphs": ["o"], "maxDifference": 10, "depthShare": -1}));
    refused(&mut s, "kerning.buildGroups", json!({"glyphs": ["o"], "maxDifference": 10, "side": "top"}));
    refused(&mut s, "kerning.buildGroups", json!({"glyphs": [], "maxDifference": 10}));
}

#[test]
fn similar_sides_come_nearest_first_with_their_groups() {
    let mut s = Session::with_document();
    let o = oval(250.0, 250.0, 200.0, 250.0);
    draw(&mut s, "o", std::slice::from_ref(&o), 500.0);
    draw(&mut s, "e", &[o, rect(60.0, 240.0, 440.0, 260.0)], 500.0);
    // A bowl that is a little flatter, a stem, and a capital with the bowl of the o.
    draw(&mut s, "c", &[oval(260.0, 250.0, 190.0, 250.0)], 500.0);
    draw(&mut s, "n", &[rect(60.0, 0.0, 140.0, 500.0)], 500.0);
    draw(&mut s, "O", &[oval(250.0, 250.0, 200.0, 250.0)], 500.0);
    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["e"], "group": "round"}));
    let names = json!(["n", "c", "e", "O", "o"]);
    let out = run(&mut s, "kerning.similarGlyphs", json!({"glyph": "o", "side": "left", "maxDifference": 15, "glyphs": names}));
    let rows: Vec<(&str, &Value)> = out["glyphs"].as_array().unwrap().iter().map(|r| (r["glyph"].as_str().unwrap(), &r["group"])).collect();
    assert_eq!(rows, [("e", &json!("round")), ("c", &Value::Null)], "{out}");
    refused(&mut s, "kerning.similarGlyphs", json!({"glyph": "nothing", "side": "left", "maxDifference": 15}));
    refused(&mut s, "kerning.similarGlyphs", json!({"glyph": "o", "side": "top", "maxDifference": 15}));
    // The flatter bowl is within 1.5% of the em too, a stem is not.
    let usual = run(&mut s, "kerning.similarGlyphs", json!({"glyph": "o", "side": "left", "glyphs": names}));
    assert_eq!(usual["glyphs"], out["glyphs"]);
}

/// A foot at the bottom of a stem differs only there, whatever the rest of the glyph is.
#[test]
fn similar_sides_tell_where_they_differ() {
    let mut s = Session::with_document();
    draw(&mut s, "n", &[rect(60.0, 0.0, 140.0, 500.0)], 500.0);
    draw(&mut s, "u", &[rect(30.0, 0.0, 140.0, 100.0), rect(90.0, 0.0, 400.0, 500.0)], 500.0);
    draw(&mut s, "r", &[rect(100.0, 0.0, 300.0, 500.0)], 400.0);
    let params = json!({"glyph": "n", "side": "left", "maxDifference": 1000, "glyphs": ["u", "r"], "limit": 10});
    let out = run(&mut s, "kerning.similarGlyphs", params);
    assert_eq!(out["masters"][0]["edge"], 60.0, "{out}");
    let of = |name: &str| out["glyphs"].as_array().unwrap().iter().find(|row| row["glyph"] == name).unwrap()["masters"][0].clone();
    let foot = of("u");
    assert_eq!(foot["edge"], 30.0);
    let heights = foot["beyond"].as_array().unwrap();
    // Over the foot the stem lies 60 units further in.
    assert_eq!(heights.len(), 1, "{foot}");
    assert!((heights[0][0].as_f64().unwrap() - 100.0).abs() <= 5.0 && heights[0][1].as_f64().unwrap() >= 495.0, "{foot}");
    assert_eq!((&of("r")["edge"], &of("r")["beyond"]), (&json!(100.0), &json!([])));
}

/// A serif reaches the extreme of a stem and of a diagonal alike. The depth has to go beyond the
/// serif for the two to be told apart, as it does by default: 0.4 of the x-height, with at most
/// 1.5% of the em between two glyphs of a group.
#[test]
fn build_groups_looks_past_the_serifs() {
    let mut s = Session::with_document();
    let serifs = [rect(50.0, 0.0, 450.0, 40.0), rect(50.0, 660.0, 450.0, 700.0)];
    for (glyph, x) in [("H", 150.0), ("K", 150.0), ("X", 250.0)] {
        draw(&mut s, glyph, &[serifs[0].clone(), serifs[1].clone(), rect(x, 40.0, x + 50.0, 660.0)], 500.0);
    }
    for (depth, together) in [(0.2, json!(["H", "K", "X"])), (0.4, json!(["H", "K"]))] {
        let p = json!({"glyphs": ["H", "K", "X"], "side": "left", "maxDifference": 15, "depthShare": depth});
        let out = run(&mut s, "kerning.buildGroups", p);
        assert_eq!(out["groups"]["left"], json!([{"name": "H", "glyphs": together}]), "depth {depth}");
    }
    let out = run(&mut s, "kerning.buildGroups", json!({"glyphs": ["H", "K", "X"], "side": "left"}));
    assert_eq!(out["groups"]["left"], json!([{"name": "H", "glyphs": ["H", "K"]}]));
}

/// The same with the letters of a serif and a sans, on both sides: H and I have the same stems, U and V, or H and X, only
/// the same serifs. The fonts are AFDKO's test data in `corpus/` (or `GLYPHCRAFT_CORPUS`).
#[test]
fn build_groups_tells_letters_apart_in_real_fonts() {
    let root = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let tests = root.join("afdko/tests");
    if !tests.is_dir() {
        eprintln!("corpus/afdko absent: skipped (cargo xtask corpus --fetch)");
        return;
    }
    let groups = |s: &mut Session, more: Value| -> [Vec<Value>; 2] {
        let mut p = json!({"glyphs": ["H", "I", "U", "V", "X"], "replaceExisting": true});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let out = run(s, "kerning.buildGroups", p);
        assert_eq!(out["skipped"], json!([]));
        ["left", "right"].map(|side| out["groups"][side].as_array().unwrap().iter().map(|group| group["glyphs"].clone()).collect())
    };
    for font in ["otf2ttf_data/input/serif.otf", "otfautohint_data/input/dummy/decimals.otf"] {
        let mut s = Session::new();
        run(&mut s, "file.open", json!({"path": tests.join(font)}));
        let stems = vec![json!(["H", "I"])];
        assert_eq!(groups(&mut s, json!({})), [stems.clone(), stems], "{font}");
        if font.ends_with("serif.otf") {
            let alike = vec![json!(["H", "I", "X"]), json!(["U", "V"])];
            assert_eq!(groups(&mut s, json!({"depthShare": 0.2})), [alike.clone(), alike], "a shallow depth sees the serifs alone");
        }
    }
}

/// The groups `kerning.buildGroups` proposes on the left with `p` besides, each sorted, and the whole reply.
fn left_groups(s: &mut Session, glyphs: &[&str], p: Value) -> (Vec<Vec<String>>, Value) {
    let mut params = json!({"glyphs": glyphs, "side": "left"});
    params.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
    let out = run(s, "kerning.buildGroups", params);
    let names = |group: &Value| {
        let mut names: Vec<String> = group["glyphs"].as_array().unwrap().iter().map(|name| name.as_str().unwrap().to_string()).collect();
        names.sort();
        names
    };
    let mut groups: Vec<Vec<String>> = out["groups"]["left"].as_array().unwrap().iter().map(names).collect();
    groups.sort();
    (groups, out)
}

/// The glyphs whose left side is like that of `glyph`, sorted.
fn like(s: &mut Session, glyph: &str, glyphs: &[&str], p: Value) -> Vec<String> {
    let mut params = json!({"glyph": glyph, "side": "left", "glyphs": glyphs});
    params.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
    let out = run(s, "kerning.similarGlyphs", params);
    let mut names: Vec<String> = out["glyphs"].as_array().unwrap().iter().map(|row| row["glyph"].as_str().unwrap().to_string()).collect();
    names.sort();
    names
}

fn draw_letters(s: &mut Session) {
    let o = oval(250.0, 350.0, 200.0, 350.0);
    draw(s, "H", &[rect(50.0, 0.0, 130.0, 700.0), rect(130.0, 320.0, 450.0, 380.0)], 500.0);
    draw(s, "I", &[rect(60.0, 0.0, 140.0, 700.0)], 200.0);
    draw(s, "O", std::slice::from_ref(&o), 500.0);
    draw(s, "T", &[rect(20.0, 620.0, 480.0, 700.0), rect(210.0, 0.0, 290.0, 620.0)], 500.0);
    draw(s, "n", &[rect(50.0, 0.0, 130.0, 500.0), rect(130.0, 420.0, 400.0, 500.0)], 450.0);
    draw(s, "r", &[rect(60.0, 0.0, 140.0, 500.0)], 300.0);
    draw(s, "o", &[oval(250.0, 250.0, 200.0, 250.0)], 500.0);
}

const LETTERS: [&str; 7] = ["H", "I", "O", "T", "n", "r", "o"];

/// Many font files hold 0 for the x-height and the cap height. The letters are then compared over their own height, and not
/// at the baseline alone, where all are alike.
#[test]
fn groups_from_shapes_do_without_the_heights_of_the_font() {
    let mut s = Session::with_document();
    draw_letters(&mut s);
    let expected = [["H", "I"], ["n", "r"]];
    assert_eq!(left_groups(&mut s, &LETTERS, json!({})).0, expected, "with the heights");
    for metric in ["x-Height", "Cap Height", "baseline"] {
        let mut p = json!({"masters": ["m01"], "metric": metric, "zone": 0});
        if metric != "baseline" {
            p["position"] = json!(0);
        }
        run(&mut s, "font.master.setMetric", p);
    }
    let (groups, out) = left_groups(&mut s, &LETTERS, json!({}));
    assert_eq!(groups, expected, "{out}");
    assert_eq!(out["skipped"], json!([]));
    assert_eq!(like(&mut s, "H", &LETTERS, json!({})), ["I"]);
}

/// The x-height says nothing of a script without one: letters that agree below it and differ elsewhere are not alike. A
/// letter that reaches a little further than another one, as a round does, is.
#[test]
fn groups_from_shapes_measure_other_scripts_over_their_own_height() {
    let mut s = Session::with_document();
    let scripts = [["alef-ar", "lam-ar", "reh-ar"], ["alef-hb", "bet-hb", "gimel-hb"], ["ka-deva", "kha-deva", "ga-deva"]];
    for [first, alike, other] in scripts {
        for name in [first, alike, other] {
            run(&mut s, "glyph.newGlyph", json!({"name": name}));
        }
        draw(&mut s, first, &[rect(50.0, 0.0, 150.0, 700.0)], 200.0);
        draw(&mut s, alike, &[rect(80.0, 0.0, 300.0, 710.0)], 350.0);
        // The same stem to the x-height, on a bowl below the baseline.
        draw(&mut s, other, &[rect(50.0, 0.0, 150.0, 700.0), rect(50.0, -250.0, 400.0, 0.0)], 450.0);
    }
    let all = scripts.concat();
    let (groups, out) = left_groups(&mut s, &all, json!({}));
    assert_eq!(groups, [["alef-ar", "lam-ar"], ["alef-hb", "bet-hb"], ["ka-deva", "kha-deva"]], "{out}");
    for [first, alike, _] in scripts {
        assert_eq!(like(&mut s, first, &all, json!({})), [alike]);
    }
}

/// All glyphs are the same box. In a line read from right to left an initial form joins the next letter on its left, a final
/// one the letter before it on its right, and a medial one both. A form is known by its name, or by its code. In Latin the
/// same suffixes join nothing.
#[test]
fn a_side_that_joins_the_next_letter_is_alike_only_with_those_that_join_there() {
    let mut s = Session::with_document();
    let named = ["beh-ar", "beh-ar.init", "beh-ar.medi", "beh-ar.fina"];
    let coded = ["boxisol", "boxinit", "boxmedi", "boxfina"];
    for name in named.iter().chain(&coded).chain(&["n.fina"]) {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    for (name, code) in coded.iter().zip(["FE8F", "FE91", "FE92", "FE90"]) {
        run(&mut s, "glyph.setUnicodes", json!({"glyphs": [name], "unicodes": [code]}));
    }
    for name in named.iter().chain(&coded).chain(&["n", "n.fina"]) {
        draw(&mut s, name, &[rect(50.0, 0.0, 350.0, 500.0)], 400.0);
    }
    for [alone, init, medi, fina] in [named, coded] {
        for (side, joined, free) in [("left", [init, medi], [alone, fina]), ("right", [medi, fina], [alone, init])] {
            let glyphs = [alone, init, medi, fina];
            let out = run(&mut s, "kerning.buildGroups", json!({"glyphs": glyphs, "side": side}));
            let groups = out["groups"][side].as_array().unwrap();
            let has = |group: &Value, name: &str| group["glyphs"].as_array().unwrap().contains(&json!(name));
            // A side that joins the next letter needs no kerning, and so no group.
            assert!(groups.len() == 1 && free.iter().all(|name| has(&groups[0], name)), "{side}: {out}");
            assert_eq!(out["skipped"].as_array().unwrap().len(), 2, "{side}: {out}");
            let out = run(&mut s, "kerning.similarGlyphs", json!({"glyph": medi, "side": side, "glyphs": glyphs}));
            let [a, b] = joined;
            let other = if a == medi { b } else { a };
            let found: Vec<&str> = out["glyphs"].as_array().unwrap().iter().map(|row| row["glyph"].as_str().unwrap()).collect();
            assert_eq!(found, [other], "{side}: {out}");
        }
    }
    let out = run(&mut s, "kerning.buildGroups", json!({"glyphs": ["n", "n.fina"]}));
    assert_eq!((out["groups"]["left"].as_array().unwrap().len(), out["groups"]["right"].as_array().unwrap().len()), (1, 1), "{out}");
}

/// A letter built from another one with marks goes with that one where no mark reaches out, however different the dots make
/// it, and two of them go together when the letter itself is not among them. Neither a copy nor the same shape brings
/// letters of two scripts together. A letter whose letter has a group joins that.
#[test]
fn letters_built_from_one_letter_share_a_group_and_scripts_do_not_mix() {
    use glyphcraft_model::{Component, Shape};
    let mut s = Session::with_document();
    let names = ["behDotless-ar", "beh-ar", "teh-ar", "dotbelow-ar", "twodotshorizontalabove-ar", "Ie-cy", "Palochka-cy", "Lcaron", "caroncomb.alt"];
    for name in names {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    let stem = || rect(50.0, 0.0, 150.0, 700.0);
    draw(&mut s, "H", &[stem(), rect(150.0, 300.0, 400.0, 400.0), rect(400.0, 0.0, 500.0, 700.0)], 550.0);
    draw(&mut s, "I", &[stem()], 200.0);
    draw(&mut s, "Ie-cy", &[stem()], 200.0);
    draw(&mut s, "L", &[stem(), rect(150.0, 0.0, 400.0, 100.0)], 430.0);
    draw(&mut s, "behDotless-ar", &[rect(50.0, 0.0, 700.0, 80.0)], 750.0);
    // The dots stand inside, near both ends.
    draw(&mut s, "dotbelow-ar", &[rect(0.0, -250.0, 600.0, -100.0)], 600.0);
    draw(&mut s, "twodotshorizontalabove-ar", &[rect(0.0, 200.0, 600.0, 350.0)], 600.0);
    draw(&mut s, "caroncomb.alt", &[rect(0.0, 500.0, 80.0, 700.0)], 80.0);
    s.edit("parts", |font| {
        let parts: [(&str, &[(&str, f64)]); 4] = [
            ("beh-ar", &[("behDotless-ar", 0.0), ("dotbelow-ar", 75.0)]),
            ("teh-ar", &[("behDotless-ar", 0.0), ("twodotshorizontalabove-ar", 75.0)]),
            ("Palochka-cy", &[("I", 10.0)]),
            ("Lcaron", &[("L", 0.0), ("caroncomb.alt", 450.0)]),
        ];
        for (name, parts) in parts {
            for layer in &mut font.glyph_mut(name)?.layers {
                layer.shapes = parts.iter().map(|(part, x)| Shape::Component(Component::new(*part, *x, 0.0))).collect();
                layer.width = 750.0;
            }
        }
        Ok(())
    })
    .unwrap();
    let groups =
        |s: &mut Session, glyphs: Value, side: &str| run(s, "kerning.buildGroups", json!({"glyphs": glyphs, "side": side}))["groups"][side].clone();
    let found = groups(&mut s, json!(["H", "I", "Ie-cy", "Palochka-cy"]), "left");
    let cyrillic = |group: &Value| group["glyphs"].as_array().unwrap().iter().filter(|g| g.as_str().unwrap().ends_with("-cy")).count();
    let mut counts: Vec<usize> = found.as_array().unwrap().iter().map(cyrillic).collect();
    counts.sort_unstable();
    assert_eq!(counts, [0, 2], "{found}");
    for side in ["left", "right"] {
        assert_eq!(groups(&mut s, json!(["beh-ar", "teh-ar"]), side)[0]["glyphs"], json!(["beh-ar", "teh-ar"]), "{side}");
        assert_eq!(groups(&mut s, json!(["behDotless-ar", "beh-ar", "teh-ar"]), side)[0]["glyphs"].as_array().unwrap().len(), 3, "{side}");
    }
    assert_eq!(groups(&mut s, json!(["L", "Lcaron"]), "left")[0]["glyphs"], json!(["L", "Lcaron"]));
    assert_eq!(groups(&mut s, json!(["L", "Lcaron"]), "right"), json!([]), "the caron reaches out");

    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["L"], "group": "stem"}));
    let out = run(&mut s, "kerning.buildGroups", json!({"glyphs": ["L", "Lcaron"], "side": "left", "apply": true}));
    assert_eq!(out["groups"]["left"], json!([{"name": "stem", "glyphs": ["Lcaron"], "exists": true}]), "{out}");
    assert_eq!(s.font().unwrap().glyph("Lcaron").unwrap().kern_groups.left.as_deref(), Some("stem"));
}

/// A letter that is another one with a stroke through it goes with that one on each side where the stroke reaches out by at
/// most the allowed difference, drawn or made of parts, though its side differs by more. A stem beside the o makes no such
/// letter, nor does a foot or a leg that begins at a stem.
#[test]
fn a_letter_with_a_stroke_joins_the_group_of_the_letter_without_it() {
    let mut s = Session::with_document();
    for name in ["oslash", "oslash.parts", "oslash.long", "Lslash"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    let polygon = |points: [[f64; 2]; 4]| Value::from_iter(points.map(|[x, y]| json!({"x": x, "y": y})));
    // The last two points of the slash say how far it reaches to the right.
    let slash = |x: f64, right: f64| polygon([[x + 40.0, -20.0], [x + 95.0, -20.0], [right, 520.0], [right - 55.0, 520.0]]);
    let bowl = [oval(250.0, 250.0, 200.0, 250.0), oval(250.0, 250.0, 130.0, -180.0)];
    let with_bowl = |more: Value| [&bowl[..], &[more]].concat();
    let stem = rect(60.0, 0.0, 140.0, 700.0);
    let foot = rect(140.0, 0.0, 400.0, 80.0);
    let arms = [rect(140.0, 620.0, 420.0, 700.0), rect(140.0, 320.0, 380.0, 400.0)];
    let head = [rect(140.0, 350.0, 400.0, 700.0), polygon([[140.0, 430.0], [140.0, 620.0], [320.0, 620.0], [320.0, 430.0]])];
    let leg = polygon([[180.0, 350.0], [330.0, 0.0], [410.0, 0.0], [260.0, 350.0]]);
    let letters: [(&str, Vec<Value>); 13] = [
        ("o", bowl.to_vec()),
        // Its bowl stands elsewhere, and is a little wider.
        ("oslash", vec![oval(270.0, 250.0, 203.0, 250.0), oval(270.0, 250.0, 130.0, -180.0), slash(20.0, 480.0)]),
        ("oslash.parts", vec![slash(0.0, 460.0)]),
        ("oslash.long", with_bowl(slash(0.0, 520.0))),
        ("d", with_bowl(rect(380.0, 0.0, 460.0, 700.0))),
        ("q", with_bowl(rect(380.0, -200.0, 460.0, 500.0))),
        ("b", with_bowl(rect(40.0, 0.0, 120.0, 700.0))),
        ("L", vec![stem.clone(), foot.clone()]),
        ("Lslash", vec![stem.clone(), foot, polygon([[0.0, 240.0], [340.0, 440.0], [340.0, 510.0], [0.0, 310.0]])]),
        ("F", [&arms[..], std::slice::from_ref(&stem)].concat()),
        ("E", [&arms[..], &[stem.clone(), rect(140.0, 0.0, 425.0, 80.0)]].concat()),
        ("P", [&head[..], std::slice::from_ref(&stem)].concat()),
        ("R", [&head[..], &[stem, leg]].concat()),
    ];
    for (name, paths) in &letters {
        draw(&mut s, name, paths, 540.0);
    }
    s.edit("the o of a letter made of parts", |font| {
        for layer in &mut font.glyph_mut("oslash.parts")?.layers {
            layer.shapes.insert(0, glyphcraft_model::Shape::Component(glyphcraft_model::Component::new("o", 0.0, 0.0)));
        }
        Ok(())
    })
    .unwrap();
    // Those in the group of a glyph on a side, in the order of the alphabet.
    let names = letters.each_ref().map(|(name, _)| *name);
    let with = |out: &Value, side: &str, name: &str| -> Vec<String> {
        let groups = out["groups"][side].as_array().unwrap();
        let of = |group: &Value| group["glyphs"].as_array().unwrap().iter().map(|one| one.as_str().unwrap().to_string()).collect::<Vec<_>>();
        let mut found = groups.iter().map(of).find(|group| group.iter().any(|one| one == name)).unwrap_or_default();
        found.sort();
        found
    };
    let out = run(&mut s, "kerning.buildGroups", json!({"glyphs": names}));
    assert_eq!(with(&out, "left", "o"), ["d", "o", "oslash", "oslash.long", "oslash.parts", "q"], "{out}");
    assert_eq!(with(&out, "right", "o"), ["b", "o", "oslash", "oslash.parts"], "{out}");
    assert_eq!(with(&out, "left", "L"), ["E", "F", "L", "P", "R"], "the stroke of the Ł reaches far out: {out}");
    assert_eq!(with(&out, "right", "L"), ["L", "Lslash"], "{out}");
    for name in ["E", "F", "P", "R", "oslash.long"] {
        assert!(with(&out, "right", name).is_empty(), "{name}: {out}");
    }
    let out = run(&mut s, "kerning.buildGroups", json!({"glyphs": ["o", "oslash.parts"], "maxDifference": 5}));
    assert_eq!(out["groups"], json!({"left": [], "right": []}), "the stroke reaches out by 8");
}

/// Clipped to a small depth, all sides are alike. That tells nothing, so no group is made of them.
#[test]
fn groups_from_shapes_need_a_depth_that_tells_sides_apart() {
    let mut s = Session::with_document();
    draw_letters(&mut s);
    for depth in [0, 10, 20] {
        let (groups, out) = left_groups(&mut s, &LETTERS, json!({"depth": depth}));
        assert!(groups.is_empty(), "depth {depth}: {out}");
        assert_eq!(out["skipped"].as_array().unwrap().len(), LETTERS.len(), "{out}");
        assert!(like(&mut s, "H", &LETTERS, json!({"depth": depth})).is_empty(), "depth {depth}");
    }
}

/// T's right group `T`, o and e's left group `o`; a group pair, two exceptions, a small pair.
fn rule_font() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["T"], "group": "T"}));
    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["o", "e"], "group": "o"}));
    for (left, right, value) in [("@T", "@o", -80), ("T", "e", -78), ("T", "o", -50), ("A", "V", -5), ("A", "W", 30)] {
        run(&mut s, "kerning.setPair", json!({"left": left, "right": right, "value": value}));
    }
    s
}

#[test]
fn kerning_remove_pairs_by_rule_by_size_and_class_value() {
    let mut s = rule_font();
    let out = undo_restores(&mut s, "kerning.removePairsByRule", json!({"smallerThan": 10, "exceptionsWithin": 5}));
    assert_eq!(
        out["removed"],
        json!([
            {"master": "m01", "left": "T", "right": "e", "value": -78.0, "rule": "exceptionsWithin", "classValue": -80.0},
            {"master": "m01", "left": "A", "right": "V", "value": -5.0, "rule": "smallerThan"},
        ]),
        "{out}"
    );
    assert_eq!(kern(&s, "T", "e"), None);
    assert_eq!(kern(&s, "T", "o"), Some(-50.0), "30 units from its class value");
    assert_eq!(kern(&s, "@MMK_L_T", "@MMK_R_o"), Some(-80.0), "a group pair is not an exception");
    let applied = run(&mut s, "kerning.getPair", json!({"left": "T", "right": "e"}));
    assert_eq!(applied["value"], json!(-80.0));

    // Limited to pairs naming e or its group: T o stays although it is within 50.
    let mut s = rule_font();
    let out = run(&mut s, "kerning.removePairsByRule", json!({"exceptionsWithin": 50, "glyphs": ["e"]}));
    let removed: Vec<(&str, &str)> =
        out["removed"].as_array().unwrap().iter().map(|r| (r["left"].as_str().unwrap(), r["right"].as_str().unwrap())).collect();
    assert_eq!(removed, [("T", "e")]);
    assert_eq!(kern(&s, "T", "o"), Some(-50.0));

    // Limited to pairs as they are stored: A V stays although it is small too.
    let mut s = rule_font();
    let out = run(&mut s, "kerning.removePairsByRule", json!({"smallerThan": 100, "pairs": [["@T", "@o"], ["A", "W"]]}));
    assert_eq!(out["removed"].as_array().map(Vec::len), Some(2), "{out}");
    assert_eq!((kern(&s, "A", "W"), kern(&s, "A", "V"), kern(&s, "T", "o")), (None, Some(-5.0), Some(-50.0)));
    refused(&mut s, "kerning.removePairsByRule", json!({"smallerThan": 5, "pairs": []}));

    refused(&mut s, "kerning.removePairsByRule", json!({}));
    refused(&mut s, "kerning.removePairsByRule", json!({"smallerThan": -1}));
    refused(&mut s, "kerning.removePairsByRule", json!({"smallerThan": 5, "glyphs": []}));
}

#[test]
fn kerning_vertical_from_horizontal_pairs_the_alternates() {
    let mut s = Session::with_document();
    for name in ["A.vert", "V.vert", "W.vert"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["V", "W"], "group": "V"}));
    for (left, right, value) in [("A", "V", -60), ("A", "@V", -30), ("A", "T", -40)] {
        run(&mut s, "kerning.setPair", json!({"left": left, "right": right, "value": value}));
    }
    run(&mut s, "kerning.setPair", json!({"left": "X", "right": "Y", "value": 10, "direction": "vertical"}));
    let out = undo_restores(&mut s, "kerning.verticalFromHorizontal", json!({}));
    assert_eq!(out["masters"]["m01"], json!({"cleared": 1, "created": 2}), "{out}");
    let vertical = &s.font().unwrap().kerning.vertical;
    // A V keeps its exception; W takes the group value; T has no alternate; X Y is cleared.
    assert_eq!(vertical.get("m01", "A.vert", "V.vert"), Some(-60.0));
    assert_eq!(vertical.get("m01", "A.vert", "W.vert"), Some(-30.0));
    assert_eq!(vertical.get("m01", "X", "Y"), None);
    assert_eq!(vertical.pair_count(), 2);
    refused(&mut s, "kerning.verticalFromHorizontal", json!({"masters": ["nosuch"]}));
}

/// Runs a command with progress reporting, cancelling at the `stop_at`th report (never when 0).
/// Returns the result and the reports as (done, total).
fn run_with_progress(s: &mut Session, id: &str, p: &Value, stop_at: usize) -> (Result<Value, EngineError>, Vec<(u64, u64)>) {
    use glyphcraft_engine::work;
    use std::cell::RefCell;
    use std::rc::Rc;

    let token = work::Token::new();
    let seen: Rc<RefCell<Vec<(u64, u64)>>> = Rc::default();
    let (log, stop) = (Rc::clone(&seen), token.clone());
    let report: work::Report = Rc::new(move |done, total, _: &str| {
        log.borrow_mut().push((done, total));
        if log.borrow().len() == stop_at {
            stop.cancel();
        }
    });
    let result = work::with(token, Some(report), || s.execute(id, p));
    let seen = seen.borrow().clone();
    (result, seen)
}

#[test]
fn kern_to_distance_reports_each_pair_and_a_cancel_changes_nothing() {
    let mut s = Session::with_document();
    draw(&mut s, "l", &[rect(50.0, 0.0, 150.0, 700.0)], 200.0);
    draw(&mut s, "i", &[rect(30.0, 0.0, 130.0, 500.0)], 160.0);
    draw(&mut s, "v", &[v_shape(10.0)], 420.0);
    let p = json!({"pairs": [["l", "i"], ["l", "v"]], "distance": 20});
    let before = snapshot(&s);
    let (result, seen) = run_with_progress(&mut s, "kerning.kernToDistance", &p, 1);
    assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");
    assert_eq!(seen, [(1, 2)]);
    assert_eq!(snapshot(&s), before);
    assert_eq!(kern(&s, "l", "i"), None);

    let (result, seen) = run_with_progress(&mut s, "kerning.kernToDistance", &p, 0);
    result.unwrap();
    assert_eq!(seen, [(1, 2), (2, 2)]);
    assert_eq!(kern(&s, "l", "i"), Some(-60.0));
}

#[test]
fn build_groups_reports_progress_and_a_cancel_changes_nothing() {
    let mut s = Session::with_document();
    let o = oval(250.0, 250.0, 200.0, 250.0);
    draw(&mut s, "o", std::slice::from_ref(&o), 500.0);
    draw(&mut s, "e", &[o, rect(60.0, 240.0, 440.0, 260.0)], 500.0);
    let p = json!({"glyphs": ["o", "e"], "maxDifference": 10, "apply": true});
    let before = snapshot(&s);
    // The first report comes while the left side's profiles are read; the cancel stops the run there.
    let (result, seen) = run_with_progress(&mut s, "kerning.buildGroups", &p, 1);
    assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");
    assert_eq!(seen.len(), 1);
    assert_eq!(snapshot(&s), before);

    let (result, seen) = run_with_progress(&mut s, "kerning.buildGroups", &p, 0);
    result.unwrap();
    // Per side: each glyph's profile, then each glyph grouped; both sides.
    assert_eq!(seen.last(), Some(&(8, 8)), "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0].0 < w[1].0));
}

/// A distance equal to the gap needs no kerning: the stored pair goes, unless a group pair would then apply.
#[test]
fn kern_to_distance_removes_a_pair_that_becomes_needless() {
    let mut s = Session::with_document();
    draw(&mut s, "l", &[rect(50.0, 0.0, 150.0, 700.0)], 200.0);
    draw(&mut s, "i", &[rect(30.0, 0.0, 130.0, 500.0)], 160.0);
    let to = |distance: i32, apply: bool| json!({"pairs": [["l", "i"]], "distance": distance, "apply": apply});
    run(&mut s, "kerning.kernToDistance", to(20, true));
    assert_eq!(kern(&s, "l", "i"), Some(-60.0));
    let out = run(&mut s, "kerning.kernToDistance", to(80, false));
    assert_eq!((&out["pairs"][0]["removed"], &out["rows"][0]["new"]), (&json!(true), &Value::Null), "{out}");
    undo_restores(&mut s, "kerning.kernToDistance", to(80, true));
    assert_eq!(kern(&s, "l", "i"), None);

    // With a group pair on the same two glyphs, the 0 is an exception and stays.
    run(&mut s, "kerning.kernToDistance", to(20, true));
    s.edit("groups", |f| {
        f.glyph_mut("l")?.kern_groups.right = Some("l".into());
        f.glyph_mut("i")?.kern_groups.left = Some("i".into());
        Ok(())
    })
    .unwrap();
    run(&mut s, "kerning.kernToDistance", json!({"pairs": [["@l", "@i"]], "distance": 50}));
    let out = run(&mut s, "kerning.kernToDistance", to(80, true));
    assert_eq!(out["pairs"][0].get("removed"), None, "{out}");
    assert_eq!(kern(&s, "l", "i"), Some(0.0));
}
