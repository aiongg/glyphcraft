//! `editView.getText` with `shaped`: the text laid out as Edit View draws it, substituted through the preview font with
//! the features asked for.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A new font (it has a-z at 600) with a ligature `f_i` of 700 and the features `liga` (f i → f_i) and `ccmp`
/// (x → y z).
fn font() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "f_i", "unicodes": [], "width": 700}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by f_i;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "ccmp", "code": "sub x by y z;"}));
    s
}

fn laid(s: &mut Session, params: Value) -> Value {
    let mut p = json!({"layout": true, "shaped": true});
    p.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
    run(s, "editView.getText", p)["layout"].clone()
}

#[test]
fn a_ligature_replaces_its_items_and_a_decomposition_places_every_output() {
    let mut s = font();
    run(&mut s, "editView.setText", json!({"chars": "fixa"}));

    // Without `shaped` the layout is the one by character, and carries no shaping.
    let plain = run(&mut s, "editView.getText", json!({"layout": true}));
    assert!(plain["layout"].get("shaped").is_none());
    let names: Vec<_> = plain["layout"]["placed"].as_array().unwrap().iter().map(|g| g["glyph"].clone()).collect();
    assert_eq!(names, [json!("f"), json!("i"), json!("x"), json!("a")]);

    // `shaped` with no feature on changes nothing but the report.
    let off = laid(&mut s, json!({}));
    assert_eq!(off["placed"], plain["layout"]["placed"]);
    assert_eq!(off["shaped"]["glyphs"].as_array().unwrap().len(), 4);

    // `liga` merges f and i into f_i; the second item has no glyph and no advance.
    let liga = laid(&mut s, json!({"features": ["liga"]}));
    let placed = liga["placed"].as_array().unwrap();
    assert_eq!((placed[0]["glyph"].clone(), placed[0]["advance"].clone()), (json!("f_i"), json!(700.0)));
    assert_eq!((placed[1]["glyph"].clone(), placed[1]["advance"].clone()), (Value::Null, json!(0.0)));
    assert_eq!(placed[2]["glyph"], "x", "ccmp is off");
    assert_eq!(liga["shaped"]["features"], json!(["liga"]));
    assert_eq!(liga["shaped"]["error"], Value::Null);
    let drawn: Vec<_> = liga["shaped"]["glyphs"].as_array().unwrap().iter().map(|g| (g["item"].clone(), g["glyph"].clone())).collect();
    assert_eq!(drawn, [(json!(0), json!("f_i")), (json!(2), json!("x")), (json!(3), json!("a"))]);

    // `ccmp` makes x two glyphs: both are drawn, the second after the first's advance, and both point at item 2.
    let ccmp = laid(&mut s, json!({"features": ["ccmp", "liga"]}));
    let placed = ccmp["placed"].as_array().unwrap();
    assert_eq!((placed[2]["glyph"].clone(), placed[2]["advance"].clone()), (json!("y"), json!(1200.0)));
    let glyphs = ccmp["shaped"]["glyphs"].as_array().unwrap();
    let at_two: Vec<&Value> = glyphs.iter().filter(|g| g["item"] == 2).collect();
    assert_eq!(at_two.len(), 2);
    assert_eq!((at_two[0]["glyph"].clone(), at_two[1]["glyph"].clone()), (json!("y"), json!("z")));
    let (first, second) = (at_two[0]["x"].as_f64().unwrap(), at_two[1]["x"].as_f64().unwrap());
    assert!((second - first - 600.0).abs() < 1e-6, "{first} {second}");
    // The glyph after the decomposition starts after both of its glyphs.
    let after = placed[3]["x"].as_f64().unwrap();
    assert!((after - placed[2]["x"].as_f64().unwrap() - 1200.0).abs() < 1e-6);
}

#[test]
fn shaped_needs_layout_and_features_need_shaped() {
    let mut s = font();
    run(&mut s, "editView.setText", json!({"chars": "fi"}));
    for p in [
        json!({"shaped": true}),
        json!({"layout": true, "features": ["liga"]}),
        json!({"layout": true, "shaped": true, "features": ["toolong"]}),
        json!({"layout": true, "shaped": true, "localized": {"script": 5}}),
    ] {
        assert!(s.execute("editView.getText", &p).is_err(), "{p}");
    }
}

#[test]
fn a_decomposition_in_vertical_text_centres_each_glyph_in_the_column() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "wide", "unicodes": [], "width": 900}));
    run(&mut s, "font.features.addFeature", json!({"tag": "ccmp", "code": "sub x by y wide;"}));
    run(&mut s, "editView.setText", json!({"chars": "x"}));
    run(&mut s, "editView.setWritingDirection", json!({"direction": "ttb"}));
    let laid = laid(&mut s, json!({"features": ["ccmp"]}));
    let glyphs = laid["shaped"]["glyphs"].as_array().unwrap();
    let at = |i: usize, key: &str| glyphs[i][key].as_f64().unwrap();
    assert_eq!((glyphs[0]["glyph"].clone(), glyphs[1]["glyph"].clone()), (json!("y"), json!("wide")));
    // Both without a vertical width: 1000 each, hanging from the ascender; the widths are 600 and 900.
    assert!((at(0, "x") - at(1, "x") - 150.0).abs() < 1e-6, "{glyphs:?}");
    assert!((at(0, "y") - at(1, "y") - 1000.0).abs() < 1e-6, "{glyphs:?}");
}
