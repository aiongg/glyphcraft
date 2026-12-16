//! `font.instance.preview` (H4.q.7): the Exports tab's preview of a static instance, as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Two masters on a weight axis (100 and 300) with glyphs `A` (advances 100 and 300) and `B` (200 and 400),
/// and an instance `Mid` at weight 200.
fn session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght"}));
    run(&mut s, "font.master.add", json!({}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": [100]}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": [300]}));
    run(&mut s, "font.instance.add", json!({"styleName": "Mid", "axes": {"wght": 200}}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (id, (a, b)) in ids.iter().zip([(100, 200), (300, 400)]) {
        for (glyph, width) in [("A", a), ("B", b)] {
            run(&mut s, "path.addRectangle", json!({"glyph": glyph, "layer": id, "x": 0, "y": 0, "width": width, "height": 500}));
            s.edit("advance", |font| {
                font.glyph_mut(glyph)?.layer_mut(id).unwrap().width = f64::from(width);
                Ok(())
            })
            .unwrap();
        }
    }
    s
}

fn mid(s: &Session) -> usize {
    s.font().unwrap().instances.iter().position(|i| i.name == "Mid").unwrap()
}

fn set_preview(s: &mut Session, value: Value) {
    let at = mid(s);
    run(s, "font.customParameters.add", json!({"scope": "instance", "targets": [at], "name": "Instance Preview", "value": value}));
}

fn widths(r: &Value) -> Vec<(String, f64, f64)> {
    r["glyphs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| (g["name"].as_str().unwrap().into(), g["x"].as_f64().unwrap(), g["advance"].as_f64().unwrap()))
        .collect()
}

#[test]
fn an_instance_preview_parameter_gives_its_glyphs_at_interpolated_widths() {
    let mut s = session();
    set_preview(&mut s, json!("A B"));
    let before = s.doc().unwrap().font.clone();
    let r = run(&mut s, "font.instance.preview", json!({"instance": "Mid"}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "a query changes nothing");
    assert_eq!((&r["source"], &r["name"], &r["problems"]), (&json!("parameter"), &json!("Mid"), &json!([])));
    assert_eq!(widths(&r), [("A".to_string(), 0.0, 200.0), ("B".to_string(), 200.0, 300.0)], "side by side, no kerning");
    assert_eq!(r["width"], json!(500.0));
    assert!(r["glyphs"][0]["outline"].as_str().unwrap().starts_with('M'));
    assert!(r["top"].as_f64().unwrap() > r["bottom"].as_f64().unwrap());
}

#[test]
fn a_missing_glyph_is_listed_in_problems_and_the_rest_still_show() {
    let mut s = session();
    set_preview(&mut s, json!(["A", "nowhere"]));
    let at = mid(&s);
    let r = run(&mut s, "font.instance.preview", json!({"instance": at}));
    assert_eq!(widths(&r), [("A".to_string(), 0.0, 200.0)]);
    assert_eq!(r["problems"], json!(["the font has no glyph `nowhere`"]));
}

#[test]
fn without_a_parameter_the_default_characters_show_and_a_request_overrides_it() {
    let mut s = session();
    let r = run(&mut s, "font.instance.preview", json!({"instance": "Mid"}));
    assert_eq!(r["source"], json!("default"));
    assert!(!r["glyphs"].as_array().unwrap().is_empty(), "the starting font has glyphs for `Aang126`'s letters");
    let asked = run(&mut s, "font.instance.preview", json!({"instance": "Mid", "glyphs": ["B", "A", "gone"]}));
    assert_eq!(asked["source"], json!("request"));
    assert_eq!(widths(&asked), [("B".to_string(), 0.0, 300.0), ("A".to_string(), 300.0, 200.0)]);
    assert_eq!(asked["problems"].as_array().unwrap().len(), 1);
}

#[test]
fn an_unknown_instance_and_a_missing_one_are_refused() {
    let mut s = session();
    assert!(s.execute("font.instance.preview", &json!({"instance": "Nothing"})).is_err());
    assert!(s.execute("font.instance.preview", &json!({})).is_err());
}
