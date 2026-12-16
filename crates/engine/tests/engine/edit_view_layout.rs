//! `editView.layout` and `editView.hit`: the Edit View text laid out as the window draws it (kerned gaps, cursor,
//! right-to-left order, metrics labels, wrapping) and where a click lands.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!([{"x": x0, "y": y0}, {"x": x1, "y": y0}, {"x": x1, "y": y1}, {"x": x0, "y": y1}])
}

/// A new font whose `A` and `V` have outlines, kerned -50 as a pair, and a tab holding "AV" with the cursor between.
fn av() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(50.0, 0.0, 450.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "V", "nodes": rect(30.0, 0.0, 400.0, 700.0)}));
    run(&mut s, "kerning.setPair", json!({"left": "A", "right": "V", "value": -50}));
    run(&mut s, "editView.setText", json!({"chars": "AV"}));
    run(&mut s, "editView.setCursor", json!({"index": 1}));
    s
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

#[test]
fn a_negative_pair_gives_one_kerned_box_and_the_cursor_stands_between() {
    let mut s = av();
    let l = run(&mut s, "editView.layout", json!({}));
    let items = l["items"].as_array().unwrap();
    assert_eq!((items[0]["glyph"].clone(), items[1]["glyph"].clone()), (json!("A"), json!("V")));
    let width_a = s.font().unwrap().glyph("A").unwrap().layers[0].width;
    // V starts where A's advance ends, less the kerning.
    assert_eq!(f(&items[1]["x"]), f(&items[0]["x"]) + width_a - 50.0);

    let kerned = l["kerned"].as_array().unwrap();
    assert_eq!(kerned.len(), 1, "{kerned:?}");
    assert_eq!(kerned[0]["negative"], true);
    let b = kerned[0]["box"].as_array().unwrap();
    assert_eq!((f(&b[0]), f(&b[2])), (width_a - 50.0, width_a));

    // The cursor before item 1 is an upright line at V's origin; nothing is selected.
    let caret = l["caret"].as_array().unwrap();
    assert_eq!(f(&caret[0][0]), f(&items[1]["x"]));
    assert_eq!(f(&caret[0][0]), f(&caret[1][0]));
    assert!(f(&caret[1][1]) > f(&caret[0][1]));
    assert_eq!(l["selection"], json!([]));

    // With kerning off there is no kerned box and V follows A's full advance.
    run(&mut s, "kerning.setMode", json!({"mode": "none"}));
    let l = run(&mut s, "editView.layout", json!({}));
    assert_eq!(l["kerned"], json!([]));
    assert_eq!(f(&l["items"][1]["x"]), width_a);

    // A selection gives a box per item and no cursor.
    let l = run(&mut s, "editView.layout", json!({"selection": {"start": 0, "end": 2}}));
    assert_eq!(l["selection"].as_array().unwrap().len(), 2);
    assert_eq!(l["caret"], Value::Null);
}

#[test]
fn right_to_left_text_puts_the_first_item_on_the_right() {
    let mut s = av();
    run(&mut s, "editView.setWritingDirection", json!({"direction": "rtl"}));
    let l = run(&mut s, "editView.layout", json!({}));
    let items = l["items"].as_array().unwrap();
    assert!(f(&items[0]["x"]) > f(&items[1]["x"]), "{items:?}");
    assert_eq!(l["direction"], "rtl");
}

#[test]
fn a_click_lands_on_the_item_under_it() {
    let mut s = av();
    let l = run(&mut s, "editView.layout", json!({}));
    let v = &l["items"][1];
    let (x, advance) = (f(&v["x"]), f(&v["advance"]));
    let hit = run(&mut s, "editView.hit", json!({"x": x + advance * 0.25, "y": 300}));
    assert_eq!(hit, json!({"index": 1, "item": 1, "side": "left"}));
    let hit = run(&mut s, "editView.hit", json!({"x": x + advance * 0.75, "y": 300}));
    assert_eq!(hit, json!({"index": 2, "item": 1, "side": "right"}));
    // Past the end of the line: the cursor goes to the end, no item is under the point.
    let hit = run(&mut s, "editView.hit", json!({"x": x + advance * 3.0, "y": 300}));
    assert_eq!((hit["index"].clone(), hit["item"].clone()), (json!(2), Value::Null));

    // Measured from the edited item (V, after the cursor), the same click lands on the same place.
    let hit = run(&mut s, "editView.hit", json!({"x": advance * 0.25, "y": 300, "origin": "edited"}));
    assert_eq!(hit["item"], 1);
    let l = run(&mut s, "editView.layout", json!({"origin": "edited"}));
    assert_eq!(f(&l["items"][1]["x"]), 0.0);
    assert_eq!(l["edited"]["index"], 1);
}

#[test]
fn metrics_labels_give_each_glyph_its_sidebearings() {
    let mut s = av();
    let l = run(&mut s, "editView.layout", json!({"metrics": true}));
    let labels = l["labels"].as_array().unwrap();
    assert_eq!(labels.len(), 2);
    let width_a = s.font().unwrap().glyph("A").unwrap().layers[0].width;
    assert_eq!(labels[0]["sides"], json!([50.0, width_a - 450.0]));
    // The pair's negative kerning reaches 50 units into A's box at its right.
    assert_eq!(labels[0]["overlap"], json!([0.0, 50.0]));
    // Without `metrics` there are none.
    assert_eq!(run(&mut s, "editView.layout", json!({}))["labels"], json!([]));

    // The measurement line at 100 measures both glyphs there.
    let m = run(&mut s, "editView.layout", json!({"measurement": {"height": 100}}))["measurement"].clone();
    assert_eq!(m["height"], 100.0);
    assert_eq!(m["glyphs"][0]["sides"], json!([50.0, width_a - 450.0]));
}

#[test]
fn a_narrow_width_breaks_a_long_line() {
    let mut s = av();
    run(&mut s, "editView.setText", json!({"chars": "AAAAAAAA"}));
    let wide = run(&mut s, "editView.layout", json!({}));
    assert!(wide["items"].as_array().unwrap().iter().all(|i| i["line"] == 0));
    let narrow = run(&mut s, "editView.layout", json!({"width": 1000}));
    assert!(narrow["items"].as_array().unwrap().iter().any(|i| f(&i["line"]) > 0.0));
    // editView.getText lays out at the same width.
    let t = run(&mut s, "editView.getText", json!({"layout": true, "width": 1000}));
    assert!(t["layout"]["lines"].as_array().unwrap().len() > 1);
    // A width outside the layout's range is refused.
    assert!(s.execute("editView.layout", &json!({"width": 0})).is_err());
    assert!(s.execute("editView.layout", &json!({"origin": "page"})).is_err());
    assert!(s.execute("editView.layout", &json!({"layers": [{"item": 0, "layer": "nope"}]})).is_err());
}
