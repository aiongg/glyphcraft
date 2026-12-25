//! `font.glyphArtwork`, the keys of `preview.line`, and colour, shaping and images in `file.exportWindowContents`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Layer, PaletteEntry};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value, mentions: &str) {
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert!(e.contains(mentions), "{id} {p}: `{e}` should mention `{mentions}`");
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!([{"x": x0, "y": y0}, {"x": x1, "y": y0}, {"x": x1, "y": y1}, {"x": x0, "y": y1}])
}

/// A box in `A`'s master layer and two palette layers above it: colour 0 (red) below colour 1 (blue).
fn session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 500.0, 700.0)}));
    for color in ["#FF0000", "#0000FF"] {
        run(&mut s, "colorPalette.addColor", json!({"color": color}));
    }
    s.edit("layers", |font| {
        let mut g = font.glyph_mut("A")?;
        for (id, index) in [("low", 0), ("high", 1)] {
            let mut l = Layer::new("m01", 600.0);
            l.id = id.into();
            l.info.attrs.color_palette = Some(PaletteEntry::Index(index));
            g.layers.push(l);
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.addPath", json!({"glyph": "A", "layer": "low", "nodes": rect(0.0, 0.0, 400.0, 400.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "layer": "high", "nodes": rect(100.0, 100.0, 450.0, 650.0)}));
    s
}

fn art(s: &mut Session, p: Value) -> Vec<Value> {
    run(s, "font.glyphArtwork", p)["glyphs"].as_array().unwrap().clone()
}

fn svg_of(entry: &Value) -> &str {
    entry["svg"].as_str().unwrap()
}

#[test]
fn a_two_layer_palette_glyph_gives_two_fills_bottom_first() {
    let mut s = session();
    let got = art(&mut s, json!({"glyphs": ["A", "B"]}));
    let a = &got[0];
    assert_eq!(a["kind"], "paint", "{a}");
    let svg = svg_of(a);
    assert_eq!(svg.matches("<path ").count(), 2, "{svg}");
    assert!(svg.find("#ff0000").unwrap() < svg.find("#0000ff").unwrap(), "{svg}");
    assert_eq!(a["box"], json!([0.0, 0.0, 450.0, 650.0]));
    assert_eq!((got[1]["kind"].clone(), got[1]["key"].clone(), got[1]["svg"].clone()), (json!("none"), Value::Null, json!("")));
    // The same drawing has the same key in another call.
    assert_eq!(art(&mut s, json!({"glyphs": ["A"]}))[0]["key"], a["key"]);

    // The tab of a shown palette layer draws in colour; of a plain master layer, not.
    let shown = art(&mut s, json!({"glyphs": ["A"], "layer": {"glyph": "A", "id": "high"}}));
    assert_eq!(shown[0]["kind"], "paint");
    let plain = art(&mut s, json!({"glyphs": ["A"], "layer": {"glyph": "A", "id": "m01"}}));
    assert_eq!(plain[0]["kind"], "none");

    refused(&mut s, "font.glyphArtwork", json!({"layer": {"glyph": "A", "id": "nope"}}), "nope");
    refused(&mut s, "font.glyphArtwork", json!({"layer": {"glyph": "A", "id": "high"}, "master": "m01"}), "layer");
    refused(&mut s, "font.glyphArtwork", json!({"palette": 7}), "palette 7");
    refused(&mut s, "font.glyphArtwork", json!({"master": "nope"}), "nope");
    refused(&mut s, "font.glyphArtwork", json!({"since": 999_999}), "since");
}

#[test]
fn dark_takes_master_color_dark_and_since_lists_unchanged_glyphs_by_name() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 500.0, 700.0)}));
    for (name, value) in [("Master Color", "0,128,0,255"), ("Master Color Dark", "128,0,0,255")] {
        run(&mut s, "font.customParameters.add", json!({"scope": "master", "targets": "m01", "name": name, "value": value}));
    }
    let light = art(&mut s, json!({"glyphs": ["A"]}));
    let dark = art(&mut s, json!({"glyphs": ["A"], "dark": true}));
    assert!(svg_of(&light[0]).contains("#008000"), "{}", light[0]);
    assert!(svg_of(&dark[0]).contains("#800000"), "{}", dark[0]);
    assert_ne!(light[0]["key"], dark[0]["key"]);

    let revision = run(&mut s, "font.glyphArtwork", json!({"glyphs": ["A"]}))["revision"].clone();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    let got = art(&mut s, json!({"glyphs": ["A", "B"], "since": revision}));
    assert_eq!(got[0], json!({"name": "A", "unchanged": true}));
    assert_eq!(got[1]["kind"], "paint", "{}", got[1]);

    // Paging.
    let page = run(&mut s, "font.glyphArtwork", json!({"glyphs": ["A", "B"], "count": 1}));
    assert_eq!((page["glyphs"].as_array().unwrap().len(), page["next"].clone()), (1, json!(1)));
}

#[test]
fn preview_line_names_each_colour_drawing_by_the_artwork_key() {
    let mut s = session();
    let key = art(&mut s, json!({"glyphs": ["A"]}))[0]["key"].clone();
    let line = run(&mut s, "preview.line", json!({"glyphs": ["A", "B"], "color": true}));
    assert_eq!(line["items"][0]["key"], key, "{line}");
    assert_eq!(line["items"][1]["key"], Value::Null, "{line}");
    let plain = run(&mut s, "preview.line", json!({"glyphs": ["A"]}));
    assert!(plain["items"][0].get("key").is_none());
    refused(&mut s, "preview.line", json!({"glyphs": ["A"], "dark": true}), "dark");
}

fn export(s: &mut Session, p: Value) -> (String, Value) {
    let out = run(s, "file.exportWindowContents", p);
    let bytes = base64::engine::general_purpose::STANDARD.decode(out["dataBase64"].as_str().unwrap()).unwrap();
    (String::from_utf8_lossy(&bytes).into_owned(), out)
}

#[test]
fn the_tab_exports_in_colour_in_both_formats() {
    let mut s = session();
    let (plain, _) = export(&mut s, json!({"text": "/A/A", "format": "svg"}));
    let (off, _) = export(&mut s, json!({"text": "/A/A", "format": "svg", "color": false, "images": false, "features": []}));
    assert_eq!(plain, off, "parameters left off change no byte");
    assert!(!plain.contains("#ff0000"));

    let (svg, _) = export(&mut s, json!({"text": "/A/A/B", "format": "svg", "color": true}));
    assert!(svg.contains("#ff0000") && svg.contains("#0000ff"), "{svg}");
    // Defined once, placed twice.
    assert_eq!(svg.matches("<g id=\"a0\">").count(), 1, "{svg}");
    assert_eq!(svg.matches("href=\"#a0\"").count(), 4, "two uses, each with both href spellings: {svg}");
    assert_eq!(svg.matches("data-glyph=\"B\"").count(), 1, "{svg}");

    let (pdf, out) = export(&mut s, json!({"text": "/A/B", "format": "pdf", "color": true}));
    assert!(pdf.starts_with("%PDF-"), "{out}");
    let (black, _) = export(&mut s, json!({"text": "/A/B", "format": "pdf"}));
    assert_ne!(pdf, black);
    refused(&mut s, "file.exportWindowContents", json!({"text": "/A", "format": "svg", "palette": 0}), "color");
}

#[test]
fn a_colour_image_placed_often_is_in_the_pdf_once() {
    let dir = glyphcraft_testkit::temp_dir("artwork-pdf-images");
    let file = dir.join("A 64.png");
    let pixels = glyphcraft_engine::imagery::Rgba8 { width: 4, height: 4, pixels: [255, 0, 0, 255].repeat(16) };
    std::fs::write(&file, glyphcraft_engine::imagery::to_png(&pixels).unwrap()).unwrap();
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 500.0, 700.0)}));
    s.edit("layer", |font| {
        let mut l = Layer::new("m01", 600.0);
        l.id = "x1".into();
        font.glyph_mut("A")?.layers.push(l);
        Ok(())
    })
    .unwrap();
    run(&mut s, "layer.convertToIColor", json!({"glyph": "A", "layer": "x1", "size": 64}));
    run(&mut s, "layer.setIColorImage", json!({"glyph": "A", "layer": "x1", "path": file}));
    let (pdf, out) = export(&mut s, json!({"text": "/A/A/A", "format": "pdf", "color": true}));
    assert_eq!(out["warnings"], json!([]), "{out}");
    assert_eq!(pdf.matches("/ColorSpace /DeviceRGB").count(), 1, "one image and its mask for three glyphs");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What a line or page keeps of decoded images is limited, and an image used twice counts once.
#[test]
fn colour_drawings_are_held_up_to_a_limit() {
    use glyphcraft_engine::color_drawing::{Bitmap, Content, Held};
    let image = |side: u32| {
        let pixels = glyphcraft_engine::imagery::Rgba8 { width: side, height: side, pixels: vec![255; (side * side * 4) as usize] };
        Content::Bitmap { bitmap: Bitmap { image: std::sync::Arc::new(pixels), step: (1.0, 1.0), serial: 0 }, place: Default::default() }
    };
    let (one, two, small) = (image(10), image(10), image(2));
    let mut held = Held::up_to(500);
    assert!(held.take(&one) && held.take(&one) && held.take(&Content::Items(Vec::new())));
    assert!(!held.take(&two), "400 of 500 bytes are taken");
    assert!(held.take(&small), "a refused drawing takes nothing");
}

#[test]
fn the_tab_exports_as_shaped_and_at_a_static_instance() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "f_i", "unicodes": [], "width": 700}));
    run(&mut s, "path.addPath", json!({"glyph": "f_i", "nodes": rect(0.0, 0.0, 500.0, 700.0)}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by f_i;"}));
    let (_, plain) = export(&mut s, json!({"text": "fi", "format": "svg"}));
    assert_eq!(plain["glyphs"], json!(["f", "i"]));
    let (_, liga) = export(&mut s, json!({"text": "fi", "format": "svg", "features": ["liga"]}));
    assert_eq!(liga["glyphs"], json!(["f_i"]), "{liga}");
    let (_, missing) = export(&mut s, json!({"text": "fi", "format": "svg", "features": ["smcp"]}));
    assert!(missing["warnings"].to_string().contains("smcp"), "{missing}");
    refused(&mut s, "file.exportWindowContents", json!({"text": "fi", "format": "svg", "features": ["toolong"]}), "features");
    refused(&mut s, "file.exportWindowContents", json!({"text": "fi", "format": "svg", "instance": 9}), "instance");
}

#[test]
fn placed_images_go_into_the_svg_with_their_opacity() {
    let mut s = session();
    let file = std::env::temp_dir().join(format!("glyphcraft-artwork-image-{}.png", std::process::id()));
    let pixels = glyphcraft_engine::imagery::Rgba8 { width: 2, height: 2, pixels: vec![255; 16] };
    std::fs::write(&file, glyphcraft_engine::imagery::to_png(&pixels).unwrap()).unwrap();
    let path = file.to_string_lossy().into_owned();
    s.edit("image", |font| {
        let mut g = font.glyph_mut("A")?;
        let image = glyphcraft_engine::model::Image { path: Some(path.clone()), alpha: Some(25.0), ..Default::default() };
        g.layer_mut("m01").unwrap().info.image = Some(image);
        Ok(())
    })
    .unwrap();
    let (without, _) = export(&mut s, json!({"text": "/A", "format": "svg"}));
    assert!(!without.contains("<image"));
    let (svg, out) = export(&mut s, json!({"text": "/A", "format": "svg", "images": true}));
    assert!(svg.contains("<image") && svg.contains("opacity=\"0.25\""), "{out}");
    let (_, pdf) = export(&mut s, json!({"text": "/A", "format": "pdf", "images": true}));
    assert!(pdf["warnings"].to_string().contains("SVG only"), "{pdf}");
    std::fs::remove_file(&file).unwrap();
    // A file that is gone is a warning, not a failure.
    let (svg, out) = export(&mut s, json!({"text": "/A", "format": "svg", "images": true}));
    assert!(!svg.contains("<image"));
    assert!(out["warnings"].to_string().contains("not drawn"), "{out}");
}
