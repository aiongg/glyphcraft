//! Metric and stem definitions (M7.6): the ten `font.metrics.*`, `font.stems.*` and
//! `font.master.setMetric` / `setStem` commands on a font with two masters, one undo step each,
//! refusals that change nothing, the italic angle feeding the sidebearings, a zone edit reaching
//! the alignment zones, and the default metrics of a new Arabic or Latin font.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::model::{AlignmentZone, Path, Shape, metric};
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_hinting::{Direction, HintSettings, NodeRef, StemRef, TtInstruction, TtKind, TtPoint, ZoneRef, set_tt_instructions, tt_instructions};
use glyphcraft_spacing::Field;
use glyphcraft_testkit::{rect, snapshot};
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

/// A new font with a second master, `m02` called Bold, a copy of the first.
fn two_masters() -> Session {
    let mut s = Session::with_document();
    s.edit("second master", |font| {
        let mut m = font.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        Arc::make_mut(&mut font.masters).push(m);
        Ok(())
    })
    .unwrap();
    s
}

/// `(position, zone)` of every metric of `master`, missing values read as zero.
fn values(s: &Session, master: &str) -> Vec<(f64, f64)> {
    let font = s.font().unwrap();
    let m = font.master(master).unwrap();
    (0..font.metrics.len()).map(|i| m.metric_values.at_place(&font.metrics, i)).map(|v| (v.pos, v.over)).collect()
}

fn stems(s: &Session, master: &str) -> Vec<f64> {
    let font = s.font().unwrap();
    let m = font.master(master).unwrap();
    (0..font.stems.len()).map(|i| m.stem_values.at_place(&font.stems, i)).collect()
}

#[test]
fn metric_definitions_and_values_on_two_masters() {
    let mut s = two_masters();
    let listed = run(&mut s, "font.metrics.list", json!({}));
    let categories: Vec<&str> = listed["metrics"].as_array().unwrap().iter().map(|m| m["category"].as_str().unwrap()).collect();
    assert_eq!(categories, [metric::ASCENDER, metric::CAP_HEIGHT, metric::X_HEIGHT, metric::BASELINE, metric::DESCENDER]);
    assert!(listed.get("master").is_none() && listed["metrics"][0].get("position").is_none(), "no master, no values: {listed}");

    // Adding gives every master a zero value; the readable label names the category.
    let out = run(&mut s, "font.metrics.add", json!({"category": "Cap Height", "name": "Small Cap"}));
    assert_eq!(out["index"], 5);
    assert_eq!((out["metric"]["category"].as_str(), out["metric"]["name"].as_str()), (Some(metric::CAP_HEIGHT), Some("Small Cap")));
    assert_eq!(values(&s, "m01").len(), 6);
    assert_eq!((values(&s, "m01")[5], values(&s, "m02")[5]), ((0.0, 0.0), (0.0, 0.0)));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().metrics.len(), 5, "adding a metric is one undo step");
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(s.font().unwrap().metrics.len(), 6);

    // Both masters in one step, then one of them; a negative zone is a zone below the line.
    run(&mut s, "font.master.setMetric", json!({"masters": ["m01", "Bold"], "metric": "Small Cap", "position": 520, "zone": 12}));
    assert_eq!((values(&s, "m01")[5], values(&s, "m02")[5]), ((520.0, 12.0), (520.0, 12.0)));
    run(&mut s, "font.master.setMetric", json!({"masters": ["m02"], "metric": 5, "position": 540}));
    run(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": "baseline", "zone": -20}));
    assert_eq!((values(&s, "m01")[5], values(&s, "m02")[5], values(&s, "m01")[3]), ((520.0, 12.0), (540.0, 12.0), (0.0, -20.0)));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(values(&s, "m01")[3], (0.0, -16.0), "setting a value is one undo step");
    let bold = run(&mut s, "font.metrics.list", json!({"master": "m02"}));
    assert_eq!(
        (bold["master"].as_str(), bold["metrics"][5]["position"].as_f64(), bold["metrics"][5]["zone"].as_f64()),
        (Some("m02"), Some(540.0), Some(12.0))
    );

    // A new zone reaches the alignment zones the hinting and Edit View read.
    let zones = {
        let font = s.font().unwrap();
        font.alignment_zones(font.master("m01").unwrap())
    };
    assert!(zones.contains(&AlignmentZone { pos: 520.0, size: 12.0 }), "{zones:?}");

    // Editing the definition keeps the values.
    run(&mut s, "font.metrics.set", json!({"metric": "Small Cap", "category": "x-height", "scope": "name == 'a'"}));
    let def = s.font().unwrap().metrics[5].clone();
    assert_eq!((def.kind.as_str(), def.name.as_deref(), def.filter.as_deref()), (metric::X_HEIGHT, Some("Small Cap"), Some("name == 'a'")));
    assert_eq!(values(&s, "m02")[5], (540.0, 12.0));
    run(&mut s, "font.metrics.set", json!({"metric": "Small Cap", "scope": ""}));
    assert_eq!(s.font().unwrap().metrics[5].filter, None, "an empty scope removes it");
    // A category picks the plain metric over the named one of the same category.
    run(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": "x-Height", "zone": 14}));
    assert_eq!((values(&s, "m01")[2], values(&s, "m01")[5]), ((500.0, 14.0), (520.0, 12.0)));
    run(&mut s, "edit.undo", json!({}));

    let e = refused(&mut s, "font.metrics.set", json!({"metric": "Small Cap", "name": ""}));
    assert!(e.contains("already"), "a second plain x-height: {e}");
    let e = refused(&mut s, "font.metrics.add", json!({"category": "x-height"}));
    assert!(e.contains("already"), "{e}");
    let e = refused(&mut s, "font.metrics.add", json!({"category": "shoulder"}));
    assert!(e.contains("categories are"), "{e}");
    refused(&mut s, "font.metrics.add", json!({"category": ""}));
    let e = refused(&mut s, "font.metrics.add", json!({"category": "ascender", "name": "Tall", "scope": "name == 'a"}));
    assert!(e.contains("scope"), "{e}");
    let e = refused(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": "baseline", "position": 5}));
    assert!(e.contains("always at 0"), "{e}");
    refused(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": "ascender"}));
    refused(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": "ascender", "position": f64::MAX}));
    refused(&mut s, "font.master.setMetric", json!({"masters": ["m09"], "metric": "ascender", "position": 700}));
    refused(&mut s, "font.master.setMetric", json!({"masters": ["m01", "m09"], "metric": "ascender", "position": 700}));
    refused(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": "Nothing", "position": 700}));
    refused(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": 99, "position": 700}));
    let e = refused(&mut s, "font.metrics.set", json!({"metric": "ascender", "category": "baseline", "name": "Low"}));
    assert!(e.contains("always at 0"), "the ascender's values do not fit a baseline: {e}");

    // Removing takes the values from every master.
    let out = run(&mut s, "font.metrics.remove", json!({"metric": "Small Cap"}));
    assert_eq!((out["removed"]["index"].as_u64(), out["metrics"].as_u64()), (Some(5), Some(5)));
    assert_eq!((values(&s, "m01").len(), s.font().unwrap().masters[1].metric_values.len()), (5, 5));
    run(&mut s, "font.metrics.remove", json!({"metric": "cap height"}));
    let categories: Vec<String> = s.font().unwrap().metrics.iter().map(|d| d.kind.clone()).collect();
    assert_eq!(categories, [metric::ASCENDER, metric::X_HEIGHT, metric::BASELINE, metric::DESCENDER]);
    assert_eq!(values(&s, "m02")[1], (500.0, 16.0), "the x-height's value moves up with it");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(values(&s, "m02")[1], (700.0, 16.0), "removing is one undo step");
}

#[test]
fn the_italic_angle_feeds_the_sidebearings() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 200.0, 700.0)}));
    let lsb = |s: &Session| {
        let font = s.font().unwrap();
        let layer = &font.glyph("A").unwrap().layers[0];
        glyphcraft_spacing::metric(font, layer, Field::Left).unwrap().unwrap()
    };
    assert!((lsb(&s) - 100.0).abs() < 1e-6);
    run(&mut s, "font.metrics.add", json!({"category": "italic angle"}));
    run(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": "Italic Angle", "position": 10}));
    assert!((lsb(&s) - 100.0).abs() > 10.0, "the left sidebearing is measured along the slant: {}", lsb(&s));
    let listed = run(&mut s, "font.metrics.list", json!({"master": "m01"}));
    assert!(listed["metrics"][5].get("zone").is_none(), "the italic angle has one field: {listed}");
    refused(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": "italic angle", "position": 90}));
    refused(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": "italic angle", "zone": 4}));
    run(&mut s, "font.master.setMetric", json!({"masters": ["m01"], "metric": "italic angle", "position": 0}));
    assert!((lsb(&s) - 100.0).abs() < 1e-6, "upright again");
}

/// The slope of the text cursor in the exported font: one that states the old angle follows the new one, any other stays.
#[test]
fn a_caret_slope_follows_the_italic_angle_it_states() {
    const RISE: &str = "openTypeHheaCaretSlopeRise";
    const RUN: &str = "openTypeHheaCaretSlopeRun";
    let slope = |own: Option<(i64, i64)>, shared: Option<(i64, i64)>, angle: f64| {
        let mut s = two_masters();
        run(&mut s, "font.metrics.add", json!({"category": "italic angle"}));
        s.edit("slopes", |font| {
            let number = |value: i64| glyphcraft_engine::model::plist::Value::Number(glyphcraft_engine::model::plist::Number::int(value));
            let put = |params: &mut glyphcraft_engine::model::Params, slope: Option<(i64, i64)>| {
                for (rise, run) in slope {
                    params.set(RISE, number(rise));
                    params.set(RUN, number(run));
                }
            };
            put(&mut Arc::make_mut(&mut font.info).params, shared);
            put(&mut Arc::make_mut(&mut font.masters)[1].params, own);
            Ok(())
        })
        .unwrap();
        let before = s.font().unwrap().clone();
        run(&mut s, "font.master.setMetric", json!({"masters": ["m02"], "metric": "Italic Angle", "position": angle}));
        let font = s.font().unwrap();
        let read = |name: &str| font.masters[1].params.get(name).and_then(glyphcraft_fontinfo::value::number);
        assert!(font.masters[0].params.get(RISE).is_none(), "the other master stays");
        let stated = read(RISE).zip(read(RUN));
        run(&mut s, "edit.undo", json!({}));
        assert!(*s.font().unwrap() == before);
        stated
    };
    assert_eq!(slope(None, None, 10.0), None, "the export makes it from the angle");
    assert_eq!(slope(Some((1, 0)), None, 10.0), None, "upright was the old angle");
    assert_eq!(slope(Some((1000, 300)), None, 10.0), Some((1000.0, 300.0)), "a slope of its own");
    assert_eq!(slope(None, Some((1, 0)), 10.0), Some((1000.0, 176.0)), "the font's stays for the other masters");
}

#[test]
fn stem_definitions_and_values_on_two_masters() {
    let mut s = two_masters();
    let out = run(&mut s, "font.stems.add", json!({"orientation": "vertical", "values": {"m01": 80, "Bold": 140}}));
    assert_eq!((out["index"].as_u64(), out["stem"]["name"].as_str(), out["stem"]["orientation"].as_str()), (Some(0), Some("Stem"), Some("vertical")));
    let out = run(&mut s, "font.stems.add", json!({"orientation": "horizontal", "scope": "name == 'H'"}));
    assert_eq!((out["stem"]["name"].as_str(), out["stem"]["scope"].as_str()), (Some("Stem.1"), Some("name == 'H'")));
    assert_eq!((stems(&s, "m01"), stems(&s, "m02")), (vec![80.0, 0.0], vec![140.0, 0.0]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().stems.len(), 1, "adding a stem is one undo step");
    run(&mut s, "edit.redo", json!({}));

    let e = refused(&mut s, "font.stems.set", json!({"stem": 1, "name": "Stem"}));
    assert!(e.contains("already"), "{e}");
    refused(&mut s, "font.stems.set", json!({"stem": 1, "name": ""}));
    refused(&mut s, "font.stems.add", json!({"name": "Stem", "orientation": "vertical"}));
    refused(&mut s, "font.stems.add", json!({}));
    refused(&mut s, "font.stems.add", json!({"orientation": "diagonal"}));
    refused(&mut s, "font.stems.add", json!({"orientation": "vertical", "values": {"m09": 50}}));
    refused(&mut s, "font.stems.add", json!({"orientation": "vertical", "values": {"m01": -1}}));
    refused(&mut s, "font.master.setStem", json!({"masters": ["m01"], "stem": "Stem", "value": 20000}));
    refused(&mut s, "font.master.setStem", json!({"masters": ["m01"], "stem": "Nothing", "value": 20}));

    run(&mut s, "font.stems.set", json!({"stem": "Stem.1", "name": "Bar", "orientation": "vertical", "scope": ""}));
    let bar = s.font().unwrap().stems[1].clone();
    assert_eq!((bar.name.as_str(), bar.horizontal, bar.filter), ("Bar", false, None));
    run(&mut s, "font.master.setStem", json!({"masters": ["m01", "m02"], "stem": "Bar", "value": 60}));
    run(&mut s, "font.master.setStem", json!({"masters": ["m02"], "stem": "Bar", "value": 66.5}));
    let listed = run(&mut s, "font.stems.list", json!({"master": "Bold"}));
    let widths: Vec<f64> = listed["stems"].as_array().unwrap().iter().map(|st| st["value"].as_f64().unwrap()).collect();
    assert_eq!((listed["master"].as_str(), widths), (Some("m02"), vec![140.0, 66.5]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(stems(&s, "m02"), [140.0, 60.0], "setting a width is one undo step");

    let out = run(&mut s, "font.stems.remove", json!({"stem": "Stem"}));
    assert_eq!((out["removed"]["name"].as_str(), out["stems"].as_u64()), (Some("Stem"), Some(1)));
    assert_eq!((stems(&s, "m01"), stems(&s, "m02")), (vec![60.0], vec![60.0]));
    assert_eq!(s.font().unwrap().masters[0].stem_values.len(), 1, "the width left the master");
    run(&mut s, "font.stems.add", json!({"orientation": "horizontal"}));
    assert_eq!(s.font().unwrap().stems[1].name, "Stem", "the default name is free again");
}

#[test]
fn new_fonts_take_the_default_metrics_of_their_scripts() {
    let mut s = Session::new();
    run(&mut s, "file.newFromGlyphSets", json!({"scripts": [{"script": "arabic"}]}));
    let listed = run(&mut s, "font.metrics.list", json!({"master": "m01"}));
    let got: Vec<(String, f64)> = listed["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["name"].as_str().or(m["label"].as_str()).unwrap().to_string(), m["position"].as_f64().unwrap()))
        .collect();
    let want =
        [("Ascender", 800.0), ("Alef Height", 700.0), ("Joining Line", 150.0), ("Baseline", 0.0), ("Descender", -200.0), ("Meem Depth", -250.0)];
    assert_eq!(got, want.map(|(n, v)| (n.to_string(), v)));

    run(&mut s, "file.newFromGlyphSets", json!({"scripts": [{"script": "latin"}, {"script": "arabic"}]}));
    let kinds: Vec<String> = s.font().unwrap().metrics.iter().map(|d| d.kind.clone()).collect();
    assert_eq!(kinds, [metric::ASCENDER, metric::CAP_HEIGHT, metric::X_HEIGHT, metric::BASELINE, metric::DESCENDER, metric::ITALIC_ANGLE]);
    let font = s.font().unwrap();
    assert_eq!(font.metric_pos(font.default_master().unwrap(), metric::ITALIC_ANGLE, 99.0), 0.0);
}

/// TrueType instructions name zones and stems by their place in lists made from the metrics and stems: they stay on
/// theirs when another definition goes, and turn to Auto when their own does.
#[test]
fn truetype_instructions_follow_the_definitions_they_name() {
    let mut s = Session::with_document();
    for name in ["one", "two", "three"] {
        run(&mut s, "font.stems.add", json!({"name": name, "orientation": "vertical", "values": {"m01": 80}}));
    }
    let zones = |s: &Session| -> Vec<String> {
        HintSettings::for_master(s.font().unwrap(), "m01").unwrap().tt_zones.iter().map(|z| z.name.clone()).collect()
    };
    let at = |s: &Session, name: &str| zones(s).iter().position(|z| z == name).unwrap();
    let (cap, x) = (at(&s, "capHeight"), at(&s, "xHeight"));
    assert!(cap < x);
    s.edit("instructions", |font| {
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0))];
        let node = |n: usize| TtPoint::Node(NodeRef::new(0, n));
        let snap = |zone: usize, n: usize| TtInstruction::new(TtKind::Snap { zone: ZoneRef::Index(zone) }, Direction::Vertical, node(n));
        let stem = |k: usize| {
            let mut t = TtInstruction::new(TtKind::Stem { stem: StemRef::Index(k), triple: None }, Direction::Horizontal, node(1));
            t.origin = Some(node(0));
            t
        };
        set_tt_instructions(layer, &[snap(cap, 2), snap(x, 3), stem(0), stem(2)]).unwrap();
        Ok(())
    })
    .unwrap();
    let kinds = |s: &Session| -> Vec<TtKind> {
        let layer = s.font().unwrap().glyph("I").unwrap().layer("m01").unwrap().clone();
        tt_instructions(&layer).unwrap().into_iter().map(|(_, t)| t.kind).collect()
    };
    let zone = |z: ZoneRef| TtKind::Snap { zone: z };
    let stem = |r: StemRef| TtKind::Stem { stem: r, triple: None };
    let start = kinds(&s);

    run(&mut s, "font.stems.remove", json!({"stem": "one"}));
    assert_eq!(kinds(&s)[2..], [stem(StemRef::Auto), stem(StemRef::Index(1))]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(kinds(&s), start, "one undo step brings back the stem and the instructions");

    run(&mut s, "font.metrics.remove", json!({"metric": "ascender"}));
    assert_eq!(kinds(&s)[..2], [zone(ZoneRef::Index(at(&s, "capHeight"))), zone(ZoneRef::Index(at(&s, "xHeight")))]);
    run(&mut s, "edit.undo", json!({}));

    // A metric without a zone is not in the list.
    for (id, p) in [
        ("font.master.setMetric", json!({"masters": ["m01"], "metric": "Cap Height", "zone": 0})),
        ("font.master.set", json!({"masters": ["m01"], "metrics": {"cap height": {"zone": 0}}})),
    ] {
        run(&mut s, id, p);
        assert_eq!(kinds(&s)[..2], [zone(ZoneRef::Auto), zone(ZoneRef::Index(at(&s, "xHeight")))], "{id}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(kinds(&s), start, "{id}");
    }

    s.edit("second master", |font| {
        let mut m = font.default_master()?.clone();
        (m.id, m.name) = ("m02".into(), "Bold".into());
        Arc::make_mut(&mut font.masters).push(m);
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.master.setMetric", json!({"masters": ["m02"], "metric": "Cap Height", "zone": 0}));
    assert_eq!(kinds(&s), start);
    run(&mut s, "font.master.copyValues", json!({"from": "m02", "masters": ["m01"]}));
    assert_eq!(kinds(&s)[..2], [zone(ZoneRef::Auto), zone(ZoneRef::Index(at(&s, "xHeight")))]);
}

/// The instructions name the main master's zones and stems, so they stay on theirs when another master becomes the main one.
#[test]
fn truetype_instructions_follow_a_change_of_the_main_master() {
    let mut s = Session::with_document();
    let copy = run(&mut s, "font.master.duplicate", json!({"masters": ["m01"]}))["masters"][0]["id"].as_str().unwrap().to_string();
    // The second master has no ascender zone; its list is one shorter.
    run(&mut s, "font.master.setMetric", json!({"masters": [copy], "metric": "ascender", "zone": 0}));
    let at = |s: &Session, master: &str, name: &str| {
        let zones = HintSettings::for_master(s.font().unwrap(), master).unwrap().tt_zones;
        zones.iter().position(|z| z.name == name)
    };
    let (ascender, x) = (at(&s, "m01", "ascender").unwrap(), at(&s, "m01", "xHeight").unwrap());
    s.edit("instructions", |font| {
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut(&copy).unwrap();
        layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0))];
        let snap = |zone: usize, n: usize| {
            TtInstruction::new(TtKind::Snap { zone: ZoneRef::Index(zone) }, Direction::Vertical, TtPoint::Node(NodeRef::new(0, n)))
        };
        set_tt_instructions(layer, &[snap(ascender, 2), snap(x, 3)]).unwrap();
        Ok(())
    })
    .unwrap();
    let zones = |s: &Session| -> Vec<TtKind> {
        let layer = s.font().unwrap().glyph("I").unwrap().layer(&copy).unwrap().clone();
        tt_instructions(&layer).unwrap().into_iter().map(|(_, t)| t.kind).collect()
    };
    let snap = |zone: ZoneRef| TtKind::Snap { zone };
    let start = zones(&s);
    let edits = [
        ("font.master.remove", json!({"masters": ["m01"]})),
        ("font.master.reorder", json!({"master": copy, "toIndex": 0})),
        ("font.customParameters.add", json!({"scope": "font", "name": "Get Hints From Master", "value": copy})),
    ];
    for (id, p) in &edits {
        run(&mut s, id, p.clone());
        let now = at(&s, &copy, "xHeight").unwrap();
        assert_ne!(now, x, "{id}: the fixture's lists differ");
        assert_eq!(zones(&s), [snap(ZoneRef::Auto), snap(ZoneRef::Index(now))], "{id}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(zones(&s), start, "{id}");
    }

    // A master that lists its own zones: matched by name.
    s.edit("zones", |font| {
        let list = glyphcraft_engine::model::plist::openstep::parse_value(
            "({name = xHeight; position = 510; size = 12;}, {name = other; position = 0; size = -10;})",
        );
        let master = Arc::make_mut(&mut font.masters).iter_mut().find(|m| m.id == copy).unwrap();
        master.params.set("TTFZones", list.unwrap());
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.master.remove", json!({"masters": ["m01"]}));
    assert_eq!(zones(&s), [snap(ZoneRef::Auto), snap(ZoneRef::Index(0))]);
    run(&mut s, "edit.undo", json!({}));

    // And back, where the master that lists its own goes.
    run(&mut s, "font.master.reorder", json!({"master": copy, "toIndex": 0}));
    let kept = "m01";
    s.edit("instructions", |font| {
        let mut g = font.glyph_mut("I")?;
        let from = g.layer(&copy).unwrap().clone();
        let layer = g.layer_mut(kept).unwrap();
        layer.shapes = from.shapes;
        layer.info.hints = from.info.hints.clone();
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.master.remove", json!({"masters": [copy]}));
    let layer = s.font().unwrap().glyph("I").unwrap().layer(kept).unwrap().clone();
    let now: Vec<TtKind> = tt_instructions(&layer).unwrap().into_iter().map(|(_, t)| t.kind).collect();
    assert_eq!(now, [snap(ZoneRef::Auto), snap(ZoneRef::Index(x))]);
}
