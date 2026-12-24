//! Weights, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use serde_json::json;

use crate::places::testing::{element, enter, go, key, masters, sides, started, steps};
use crate::testing::TestApp;

/// The window in Weights at n, in a weight of the row: 0 is Light, 1 Medium (calculated), 2 Bold.
fn weights(weight: usize) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "weights", "glyph": "n", "weight": weight}));
    t
}

fn click(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

fn shows(t: &mut TestApp, name: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["label"].as_str().is_some_and(|n| n.starts_with(name)))
}

fn layers(t: &TestApp, glyph: &str) -> usize {
    t.app.session.font().unwrap().glyph(glyph).unwrap().layers.len()
}

#[test]
fn a_number_under_a_drawing_changes_that_drawing_alone() {
    let mut t = weights(0);
    let (light, bold) = (sides(&t, "n", 0), sides(&t, "n", 1));
    enter(&mut t, "Width Bold", "600");
    assert_eq!((sides(&t, "n", 0), sides(&t, "n", 1)), (light, (bold.0, 600.0)));
    enter(&mut t, "Left Light", "70");
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "n", 1).0), (70.0, bold.0));
    assert_eq!(sides(&t, "h", 0).0, 70.0, "h follows n");
    assert_eq!(steps(&t), 2);
}

#[test]
fn a_change_can_go_to_every_drawing() {
    let mut t = weights(0);
    let (light, bold) = (sides(&t, "n", 0), sides(&t, "n", 1));
    key(&mut t, "A", json!({}));
    enter(&mut t, "Left Light", &format!("{}", light.0 + 12.0));
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "n", 1).0), (light.0 + 12.0, bold.0 + 12.0));
    assert_eq!(steps(&t), 1);
}

#[test]
fn one_letter_gets_a_drawing_between_the_weights_and_loses_it_again() {
    let mut t = weights(1);
    let before = layers(&t, "n");
    click(&mut t, "Draw it here");
    assert_eq!((layers(&t, "n"), layers(&t, "o")), (before + 1, before));
    // Its numbers can be changed now.
    enter(&mut t, "Width Medium", "555");
    let font = t.app.session.font().unwrap();
    let widths: Vec<f64> = font.glyph("n").unwrap().layers.iter().map(|l| l.width).collect();
    assert!(widths.contains(&555.0), "{widths:?}");
    click(&mut t, "Calculate it again in Medium");
    assert_eq!(layers(&t, "n"), before);
}

#[test]
fn a_path_that_begins_elsewhere_is_found_and_repaired() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    let good = t.app.session.font().unwrap().glyph("o").unwrap().clone();
    t.app.session.execute("path.makeNodeFirst", &json!({"glyph": "o", "layer": bold, "point": [0, 2]})).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "n"}));
    click(&mut t, "1 letter to repair");
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["glyph"], json!("o"));
    click(&mut t, "Begin at the same point");
    assert_eq!(t.app.session.font().unwrap().glyph("o").unwrap().layers, good.layers);
    assert!(!shows(&mut t, "1 letter to repair"));
}

#[test]
fn a_drawing_with_other_points_begins_again_from_the_others() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    t.app.session.execute("path.addRectangle", &json!({"glyph": "o", "layer": bold, "x": 0, "y": 0, "width": 20, "height": 20})).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "o"}));
    click(&mut t, "Begin again from the other weights");
    let font = t.app.session.font().unwrap();
    assert!(font.glyph("o").unwrap().layers.iter().all(|l| l.shapes.len() == 1));
}

#[test]
fn a_word_stands_in_every_weight_and_the_arrows_go_through_it() {
    let mut t = weights(0);
    click(&mut t, "A word");
    // Of the word the font has h, o and n.
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    let first = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
    assert_eq!((&first["glyph"], &first["weight"]), (&json!("o"), &json!(1)));
}
