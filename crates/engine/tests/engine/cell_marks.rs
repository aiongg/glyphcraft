//! `glyphs.cellMarks`: the marks of Font View cells and their incompatibility corners (H3.q.3).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Annotation, Axis, ColorLabel, Font, Glyph, GlyphTable, Instance, Layer, Master, Path, Shape};
use serde_json::{Value, json};

fn rect(x0: f64, w: f64) -> Shape {
    Shape::Path(Path::rect(x0, 0.0, x0 + w, 700.0))
}

fn glyph(name: &str, thin: Vec<Shape>, black: Vec<Shape>) -> Glyph {
    let mut g = Glyph::new(name);
    for (master, shapes) in [("thin", thin), ("black", black)] {
        let mut l = Layer::new(master, 500.0);
        l.shapes = shapes;
        g.layers.push(l);
    }
    g
}

fn font(glyphs: Vec<Glyph>) -> Font {
    let mut f = Font::new("Marks");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(
        [("thin", 100.0), ("black", 900.0)]
            .iter()
            .map(|(id, w)| Master { id: (*id).into(), name: (*id).into(), location: PerAxis::as_read(vec![*w]), ..Master::default() })
            .collect(),
    );
    f.instances = Arc::new(vec![Instance { name: "Regular".into(), location: PerAxis::as_read(vec![400.0]), ..Instance::default() }]);
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

fn session(f: Font) -> Session {
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn marks(s: &mut Session, params: Value) -> Value {
    s.execute("glyphs.cellMarks", &params).unwrap()
}

fn has(r: &Value, name: &str, badge: &str) -> bool {
    cell(r, name)["badges"].as_array().unwrap().contains(&json!(badge))
}

fn cell<'a>(r: &'a Value, name: &str) -> &'a Value {
    r["cells"].as_array().unwrap().iter().find(|c| c["glyph"] == name).unwrap()
}

#[test]
fn badges_colours_the_unicode_mark_and_the_note_of_each_cell() {
    let mut plain = glyph("a", vec![rect(0.0, 100.0)], vec![rect(0.0, 300.0)]);
    plain.unicodes = vec![0x61];
    let mut hidden = glyph("b", vec![rect(0.0, 100.0)], vec![rect(0.0, 300.0)]);
    hidden.export = false;
    hidden.info.color = Some(ColorLabel::Index(3));
    hidden.info.note = "  first note\nsecond line".into();
    let mut kanji = glyph("uni5B57", vec![rect(0.0, 100.0)], vec![rect(0.0, 300.0)]);
    kanji.unicodes = vec![0x5B57];
    let mut noted = glyph("c", vec![rect(40.0, 100.0)], vec![rect(40.0, 300.0)]);
    noted.layers[0].info.annotations = vec![Annotation {
        id: Default::default(),
        kind: "Text".into(),
        x: 0.0,
        y: 0.0,
        angle: 0.0,
        text: Some("x".into()),
        width: 0.0,
        extra: Default::default(),
    }];
    noted.layers[0].info.color = Some(ColorLabel::Rgba([1.0, 0.0, 0.5, 1.0]));
    let mut lonely = glyph("d", vec![rect(0.0, 100.0)], vec![rect(0.0, 300.0)]);
    lonely.layers.truncate(1);
    // `e` has one box on Thin and two on Black.
    let broken = glyph("e", vec![rect(0.0, 100.0)], vec![rect(0.0, 300.0), rect(400.0, 50.0)]);
    let mut s = session(font(vec![plain, hidden, kanji, noted, lonely, broken]));
    s.edit("setup", |f| {
        f.glyph_mut("a")?.info.metrics_keys.left = Some("=c".into());
        Ok(())
    })
    .unwrap();

    let r = marks(&mut s, json!({"work": 1_000_000}));
    assert_eq!((r["master"].as_str(), r["indicators"].as_bool(), r["total"].as_u64()), (Some("thin"), Some(true), Some(6)), "{r}");
    assert_eq!(r["pending"], json!([]));
    assert_eq!(cell(&r, "a")["unicode"], json!({"kind": "marker"}));
    assert!(has(&r, "a", "outOfSyncMetrics"));
    let b = cell(&r, "b");
    assert!(has(&r, "b", "notExported"));
    assert_eq!((&b["color"], &b["note"]), (&json!({"index": 3}), &json!("first note\nsecond line")));
    assert_eq!(cell(&r, "uni5B57")["unicode"], json!({"kind": "char", "text": "字"}));
    let c = cell(&r, "c");
    assert!(has(&r, "c", "annotation"));
    assert_eq!(&c["layerColor"], &json!({"rgba": [1.0, 0.0, 0.5, 1.0]}));
    assert!(!has(&r, "d", "missingInMaster"), "d has Thin's layer");
    let e = cell(&r, "e");
    assert_eq!((&e["compat"], e["badges"].as_array().unwrap().contains(&json!("incompatible"))), (&json!("differs"), true));
    assert!(e["reason"].as_str().is_some_and(|t| !t.is_empty()), "{e}");
    assert_eq!(cell(&r, "c")["compat"], json!("fine"));

    // The master picks the layer the annotation and the colour read.
    let r = marks(&mut s, json!({"glyphs": ["c", "d"], "master": "black"}));
    assert!(!has(&r, "c", "annotation"));
    assert_eq!(cell(&r, "c")["layerColor"], Value::Null);
    // d's only layer is Thin's.
    assert!(cell(&r, "d")["badges"].as_array().unwrap().contains(&json!("missingInMaster")));

    s.settings_mut().set("appearance.displayUnicodeValue", json!(true)).unwrap();
    let r = marks(&mut s, json!({"glyphs": ["a", "uni5B57", "b"]}));
    assert_eq!(cell(&r, "a")["unicode"], json!({"kind": "value", "text": "0061"}));
    assert_eq!(cell(&r, "uni5B57")["unicode"], json!({"kind": "value", "text": "5B57"}));
    assert_eq!(cell(&r, "b")["unicode"], json!({"kind": "none"}));
}

#[test]
fn the_custom_info_badge_compares_the_glyph_with_the_glyph_database() {
    let mut plain = glyph("a", vec![rect(0.0, 100.0)], vec![rect(0.0, 300.0)]);
    plain.unicodes = vec![0x61];
    let mut symbol = glyph("c", vec![rect(0.0, 100.0)], vec![rect(0.0, 300.0)]);
    symbol.unicodes = vec![0x63];
    symbol.info.category = Some("Symbol".into());
    let mut s = session(font(vec![plain, symbol]));
    let r = marks(&mut s, json!({}));
    assert!(!has(&r, "a", "customInfo"), "{r}");
    assert!(has(&r, "c", "customInfo"), "{r}");

    s.edit("category", |f| {
        f.glyph_mut("a")?.info.category = Some("Number".into());
        Ok(())
    })
    .unwrap();
    assert!(has(&marks(&mut s, json!({"glyphs": ["a"]})), "a", "customInfo"));
}

#[test]
fn a_large_font_answers_with_pending_and_the_next_call_finishes_it() {
    let glyphs: Vec<Glyph> = (0..5_000).map(|i| glyph(&format!("g{i}"), vec![rect(0.0, 100.0)], vec![rect(0.0, 300.0)])).collect();
    let mut s = session(font(glyphs));
    let ask = json!({"range": [0, 1_000], "work": 60_000});
    let first = marks(&mut s, ask.clone());
    assert_eq!(first["cells"].as_array().unwrap().len(), 1_000);
    let waiting = first["pending"].as_array().unwrap().len();
    assert!(waiting > 0 && waiting < 1_000, "the budget checks some of the cells: {waiting} pending");
    assert!(cell(&first, "g0")["compat"] == "fine" && cell(&first, "g999")["compat"] == "pending");
    let second = marks(&mut s, ask.clone());
    assert!(second["pending"].as_array().unwrap().len() < waiting);
    let third = marks(&mut s, json!({"range": [0, 1_000], "work": 10_000_000}));
    assert_eq!(third["pending"], json!([]));
    assert_eq!(third["total"], json!(5_000));

    // With neither list nor range the answer stops at 4,096 cells.
    let all = marks(&mut s, json!({"work": 10_000_000}));
    assert_eq!((all["cells"].as_array().unwrap().len(), all["complete"].as_bool()), (4_096, Some(false)));
    assert_eq!(all["pending"], json!([]));

    // An edit to one glyph makes that glyph, and only it, pending again.
    s.execute("path.addRectangle", &json!({"glyph": "g7", "x": 0, "y": 0, "width": 50, "height": 50})).unwrap();
    let after = marks(&mut s, json!({"range": [0, 1_000], "work": 1}));
    assert_eq!(after["pending"], json!([]), "one glyph is checked even under the smallest budget");
    assert_eq!(cell(&after, "g7")["compat"], json!("differs"));
    assert_eq!(cell(&after, "g8")["compat"], json!("fine"));
}

#[test]
fn bad_params_are_refused() {
    let mut s = session(font(vec![glyph("a", vec![], vec![])]));
    for params in [
        json!({"glyphs": ["a"], "range": [0, 1]}),
        json!({"range": [0]}),
        json!({"range": [-1, 2]}),
        json!({"glyphs": ["nope"]}),
        json!({"master": "none"}),
    ] {
        assert!(s.execute("glyphs.cellMarks", &params).is_err(), "{params}");
    }
}
