//! The print preset of `font.proof` and `font.proofStyles`, on the document a session holds.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::Instance;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn styles_list_the_masters_and_static_instances_with_hash_labels_for_unnamed_ones() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let list = Arc::make_mut(&mut font.instances);
        list.push(Instance { name: "Regular".into(), ..Instance::default() });
        list.push(Instance::default());
        Ok(())
    })
    .unwrap();
    let styles = run(&mut s, "font.proofStyles", json!({}))["styles"].as_array().unwrap().clone();
    let masters = styles.iter().filter(|v| v["kind"] == "master").count();
    assert!(masters >= 1);
    assert_eq!(styles.iter().filter(|v| v["default"] == true).count(), 1, "one default style");
    let labels: Vec<&str> = styles.iter().filter(|v| v["kind"] == "instance").map(|v| v["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["Regular", "#1"]);
}

#[test]
fn the_print_preset_makes_pdf_pages_and_refuses_what_the_dialog_refuses() {
    let mut s = Session::with_document();
    let r = run(&mut s, "font.proof", json!({"preset": "print", "paper": "a4", "landscape": true, "layout": "glyphWaterfall", "selected": ["A"]}));
    assert_eq!(r["proofs"][0]["format"], "pdf");
    assert!(r["proofs"][0]["pages"].as_u64().unwrap() >= 1);
    for bad in [
        json!({"preset": "print", "pointSize": 2}),
        json!({"preset": "print", "master": "m01", "instance": "Regular"}),
        json!({"preset": "print", "glyphs": "selected"}),
    ] {
        assert!(s.execute("font.proof", &bad).is_err(), "{bad}");
    }
}

#[test]
fn a_waterfall_of_glyphs_without_characters_is_refused_rather_than_showing_the_whole_font() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "A.alt"}));
    let e = s.execute("font.proof", &json!({"preset": "print", "layout": "glyphWaterfall", "glyphs": ["A.alt"]})).unwrap_err().to_string();
    assert!(e.contains("give `text`"), "{e}");
    let r = run(&mut s, "font.proof", json!({"preset": "print", "layout": "glyphWaterfall", "glyphs": ["A.alt"], "text": "A"}));
    assert!(r.get("warnings").is_none(), "{r}");
    // Beside a glyph that has a character, the reply names the one left out.
    let r = run(&mut s, "font.proof", json!({"preset": "print", "layout": "glyphWaterfall", "glyphs": ["A", "A.alt"]}));
    assert!(r["warnings"][0].as_str().unwrap().contains("A.alt"), "{r}");
}
