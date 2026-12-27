//! `font.features.languageForms`: which glyph a language writes a letter with, and how that glyph is drawn.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Component, Font, Path, Shape};
use serde_json::{Value, json};

#[test]
fn a_form_is_own_the_same_as_another_empty_or_missing() {
    let mut font = Font::new("Forms");
    font.glyphs.retain(|_| false);
    let drawn = |x: f64| vec![Shape::Path(Path::rect(x, 0.0, x + 100.0, 500.0))];
    let made_of = |glyph: &str| vec![Shape::Component(Component::new(glyph, 0.0, 0.0))];
    let glyphs = [
        ("i", drawn(10.0)),
        ("be-cy", drawn(20.0)),
        ("be-cy.loclSRB", drawn(30.0)),
        ("be-cy.loclMKD", made_of("be-cy.loclSRB")),
        ("be-cy.loclBGR", Vec::new()),
    ];
    for (name, shapes) in glyphs {
        font.add_glyph(name, Vec::new(), 500.0).unwrap();
        font.glyph_mut(name).unwrap().layers.iter_mut().for_each(|layer| layer.shapes = shapes.clone());
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let mut ask = |params: Value| -> Vec<(String, String, Value, Value)> {
        let answer = s.execute("font.features.languageForms", &params).unwrap();
        let rows = answer["letters"].as_array().unwrap().iter().flat_map(|letter| {
            let of = letter["letter"].as_str().unwrap().to_string();
            letter["forms"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |form| (of.clone(), form["glyph"].as_str().unwrap().to_string(), form["state"].clone(), form["sameAs"].clone()))
        });
        rows.collect()
    };
    let row = |letter: &str, glyph: &str, state: &str, same: Value| (letter.to_string(), glyph.to_string(), json!(state), same);
    let lacking = [row("be-cy", "be-cy.loclBGR", "empty", Value::Null), row("i", "idotaccent", "missing", Value::Null)];
    assert_eq!(ask(json!({"missing": true})), lacking);
    assert_eq!(ask(json!({"language": "TRK"})), lacking[1..]);
    assert_eq!(ask(json!({"language": "SRB"})), [row("be-cy", "be-cy.loclSRB", "own", Value::Null)]);
    assert_eq!(ask(json!({"language": "MKD"})), [row("be-cy", "be-cy.loclMKD", "same", json!("be-cy.loclSRB"))]);
}
