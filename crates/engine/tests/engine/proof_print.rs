//! The print preset of `font.proof` and `font.proofStyles`, on the document a session holds.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_model::{Instance, Layer};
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

/// The page of `text` that the print preset makes, as pixels: how many are about `[r, g, b]`, and how many are painted.
fn painted(s: &mut Session, text: &str, extra: Value, color: [u8; 3]) -> (usize, usize) {
    let mut p = json!({"preset": "print", "layout": "sampleText", "text": text, "pointSize": 300, "header": false});
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let r = run(s, "font.proof", p);
    let pdf = base64::engine::general_purpose::STANDARD.decode(r["proofs"][0]["dataBase64"].as_str().unwrap()).unwrap();
    let page = glyphcraft_io_pdf::render_pdf_page(&pdf, 0, 0.5, 1 << 22).unwrap().image;
    let solid: Vec<&[u8; 4]> = page.pixels.as_chunks::<4>().0.iter().filter(|p| p[3] > 250).collect();
    let near = |p: &&&[u8; 4]| color.iter().zip(p.iter()).all(|(want, got)| want.abs_diff(*got) < 4);
    (solid.iter().filter(near).count(), solid.len())
}

#[test]
fn a_print_in_color_shows_plain_colors_and_gradients_and_a_black_one_neither() {
    const GREEN: [u8; 3] = [0x00, 0xAA, 0x55];
    const BLACK: [u8; 3] = [0; 3];
    let mut s = Session::with_document();
    let square = json!([{"x": 0, "y": 0}, {"x": 500, "y": 0}, {"x": 500, "y": 700}, {"x": 0, "y": 700}]);
    s.edit("setup", |font| {
        for glyph in ["A", "B"] {
            let mut layer = Layer::new("m01", 600.0);
            layer.id = "color".into();
            layer.info.attrs.full_color = true;
            font.glyph_mut(glyph)?.layers.push(layer);
        }
        Arc::make_mut(&mut font.instances).push(Instance { name: "Regular".into(), ..Instance::default() });
        Ok(())
    })
    .unwrap();
    // A has no black drawing, so its colors alone must put it on the page.
    for (glyph, layer) in [("A", "color"), ("B", "m01"), ("B", "color")] {
        run(&mut s, "path.addPath", json!({"glyph": glyph, "layer": layer, "nodes": square}));
    }
    run(&mut s, "attributes.setFillColor", json!({"glyph": "A", "layer": "color", "shapes": [0], "color": "#00AA55"}));
    let stops = json!([{"offset": 0, "color": "#FF0000"}, {"offset": 1, "color": "#0000FF"}]);
    run(&mut s, "attributes.addGradient", json!({"glyph": "B", "layer": "color", "shapes": [0], "stops": stops}));

    for style in [json!({"color": true}), json!({"color": true, "instance": "Regular"})] {
        let (green, all) = painted(&mut s, "A", style.clone(), GREEN);
        assert!(all > 1000 && green * 10 > all * 9, "{style}: {green} of {all}");
        let (black, all) = painted(&mut s, "B", style.clone(), BLACK);
        assert!(all > 1000 && black == 0, "{style}: {black} of {all}");
    }
    let (black, all) = painted(&mut s, "B", json!({}), BLACK);
    assert!(all > 1000 && black == all, "{black} of {all}");
    assert_eq!(painted(&mut s, "A", json!({"color": false}), GREEN), (0, 0));

    for bad in [
        json!({"document": true, "layout": "palette", "color": true, "black": true}),
        json!({"document": true, "layout": "palette", "format": "html", "color": true}),
        json!({"fonts": ["a.ttf"], "layout": "palette", "color": true}),
    ] {
        assert!(s.execute("font.proof", &bad).unwrap_err().to_string().contains("color"), "{bad}");
    }
}
