//! Defaults the dialogs used to compute (H11.small.1): names, pole toggling, glyph search by prefix, overlay defaults.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Glyph;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn add_property_without_a_name_takes_the_first_free_one() {
    let mut s = Session::with_document();
    let r = run(&mut s, "smartGlyph.addProperty", json!({"glyph": "A"}));
    assert_eq!(r["property"]["name"], "Property");
    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "A"}));
    let r = run(&mut s, "smartGlyph.addProperty", json!({"glyph": "A"}));
    assert_eq!(r["property"]["name"], "Property 3");
}

#[test]
fn toggle_pole_sets_switches_and_clears() {
    let mut s = Session::with_document();
    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "A", "name": "W"}));
    let layer = |s: &mut Session| run(s, "smartGlyph.listProperties", json!({"glyph": "A"}))["layers"][0]["poles"].clone();
    let p = |top: bool| json!({"glyph": "A", "layer": "m01", "property": "W", "top": top});
    assert_eq!(run(&mut s, "smartGlyph.togglePole", p(true))["pole"], "max");
    assert_eq!(layer(&mut s), json!([{"property": "W", "pole": "max"}]));
    assert_eq!(run(&mut s, "smartGlyph.togglePole", p(false))["pole"], "min");
    assert_eq!(run(&mut s, "smartGlyph.togglePole", p(false))["pole"], "none");
    assert_eq!(layer(&mut s), json!([]));
}

#[test]
fn suggest_part_name_skips_taken_names() {
    let mut s = Session::with_document();
    assert_eq!(run(&mut s, "glyph.suggestPartName", json!({"glyph": "A"}))["name"], "_part.A");
    s.edit("setup", |font| {
        font.glyphs.push(Glyph::new("_part.A"));
        Ok(())
    })
    .unwrap();
    assert_eq!(run(&mut s, "glyph.suggestPartName", json!({"glyph": "A"}))["name"], "_part.A.001");
}

#[test]
fn glyph_search_prefix_and_starts_first() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        for n in ["_corner.serif", "_corner.", "_cap.round", "xserif"] {
            font.glyphs.push(Glyph::new(n));
        }
        Ok(())
    })
    .unwrap();
    let names = |r: &Value| r["results"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let r = run(&mut s, "glyph.search", json!({"query": "", "prefix": "_corner."}));
    assert_eq!(names(&r), Vec::<String>::new());
    let r = run(&mut s, "glyph.search", json!({"query": "serif", "prefix": "_corner."}));
    assert_eq!(names(&r), vec!["_corner.serif"]);
    let r = run(&mut s, "glyph.search", json!({"query": "serif", "startsFirst": true}));
    assert_eq!(names(&r), vec!["_corner.serif", "xserif"]);
    let r = run(&mut s, "glyph.search", json!({"query": "r", "startsFirst": true, "limit": 3}));
    assert!(r["count"].as_u64().unwrap() <= 3);
}

#[test]
fn add_class_without_a_name_numbers_it() {
    let mut s = Session::with_document();
    assert_eq!(run(&mut s, "font.features.addClass", json!({}))["name"], "NewClass");
    assert_eq!(run(&mut s, "font.features.addClass", json!({}))["name"], "NewClass1");
}

#[test]
fn overlay_defaults_list_one_source_per_document() {
    let mut s = Session::with_document();
    let r = run(&mut s, "font.overlayDefaults", json!({}));
    assert_eq!(r["layers"].as_array().unwrap().len(), 1);
    assert_eq!(r["layers"][0]["color"], "#000000FF");
    assert_eq!(r["output"], "colorLayers");
    assert_eq!(r["glyphs"].as_array().unwrap().len(), 3);
    assert_eq!(run(&mut s, "font.overlayDefaults", json!({"glyph": "B"}))["glyphs"], json!(["B"]));
}
