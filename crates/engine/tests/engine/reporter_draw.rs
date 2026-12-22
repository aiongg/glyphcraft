//! Reporter drawings without a window: `plugin.reporterDrawing` and `preview.render`'s `reporters`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_plugins::{fixtures, wat};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

const ID: &str = "org.test.dots";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn err(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Ok(v) => panic!("{id} should fail, gave {v}"),
        Err(e) => e.to_string(),
    }
}

/// A session with glyph `A` (a 100 × 100 square) and a reporter module that always returns `output`.
fn with_reporter(output: &str) -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    let module = fixtures::returning(&wat::manifest(ID, "reporter", "{}"), output);
    run(&mut s, "plugin.installFromFile", json!({"dataBase64": base64::engine::general_purpose::STANDARD.encode(module), "name": "dots.wasm"}));
    s
}

const DRAWING: &str = r#"{"background": [{"type": "line", "from": [0, 50], "to": [100, 50], "stroke": {"color": [0, 128, 0, 255], "width": 2}}],
  "foreground": [{"type": "circle", "center": [50, 50], "radius": 20, "fill": [220, 40, 40, 255]},
                 {"type": "text", "at": [0, -20], "text": "A", "color": [0, 0, 0, 255], "size": 12}]}"#;

#[test]
fn plugin_reporter_drawing_answers_the_primitives_and_reruns_only_after_an_edit() {
    let mut s = with_reporter(DRAWING);
    let out = run(&mut s, "plugin.reporterDrawing", json!({"id": ID, "glyph": "A"}));
    assert_eq!((out["count"].as_u64(), out["cached"].as_bool()), (Some(3), Some(false)));
    assert_eq!(out["foreground"][0]["type"], "circle");
    assert_eq!(out["background"][0]["stroke"]["width"], 2.0);
    let again = run(&mut s, "plugin.reporterDrawing", json!({"id": ID, "glyph": "A"}));
    assert_eq!(again["cached"], true);
    // Another scale bucket and an edited layer each run the module again.
    let zoomed = run(&mut s, "plugin.reporterDrawing", json!({"id": ID, "glyph": "A", "scale": 4}));
    assert_eq!(zoomed["cached"], false);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(200.0, 0.0, 300.0, 100.0)}));
    let edited = run(&mut s, "plugin.reporterDrawing", json!({"id": ID, "glyph": "A"}));
    assert_eq!(edited["cached"], false);
}

#[test]
fn plugin_reporter_drawing_refuses_a_failing_module_a_filter_and_a_missing_glyph() {
    let mut s = with_reporter(r#"{"error": "boom"}"#);
    assert!(err(&mut s, "plugin.reporterDrawing", json!({"id": ID, "glyph": "A"})).contains("boom"));
    assert!(err(&mut s, "plugin.reporterDrawing", json!({"id": ID, "glyph": "nope"})).contains("no glyph"));
    assert!(err(&mut s, "plugin.reporterDrawing", json!({"id": "org.unknown", "glyph": "A"})).contains("org.unknown"));
    assert!(err(&mut s, "plugin.reporterDrawing", json!({"id": ID, "glyph": "A", "scale": 0})).contains("scale"));
}

#[test]
fn preview_render_reporters_draws_the_drawing_into_the_picture() {
    let mut s = with_reporter(DRAWING);
    let plain = run(&mut s, "preview.render", json!({"glyphs": ["A"], "format": "svg"}));
    let with = run(&mut s, "preview.render", json!({"glyphs": ["A"], "format": "svg", "reporters": [ID]}));
    let (plain_svg, svg) = (plain["svg"].as_str().unwrap(), with["svg"].as_str().unwrap());
    assert!(!plain_svg.contains("#dc2828"));
    assert!(svg.contains("fill=\"#dc2828\""), "the circle's fill: {svg}");
    assert!(svg.contains("stroke=\"#008000\" stroke-width=\"2\""), "the background line");
    let ink = svg.find("fill=\"#000000\"/>").unwrap();
    assert!(svg.find("#008000").unwrap() < ink, "the background goes behind the outline");
    assert!(svg.rfind("#dc2828").unwrap() > ink, "the foreground goes in front");
    assert_eq!((plain["width"].clone(), plain["height"].clone()), (with["width"].clone(), with["height"].clone()));

    // PNG: the picture differs, and a reporter draws nothing unless it is asked for.
    let a = run(&mut s, "preview.render", json!({"glyphs": ["A"]}));
    let b = run(&mut s, "preview.render", json!({"glyphs": ["A"], "reporters": [ID]}));
    assert_ne!(a["png"], b["png"]);
    assert_eq!(run(&mut s, "preview.render", json!({"glyphs": ["A"], "reporters": []}))["png"], a["png"]);
    assert!(err(&mut s, "preview.render", json!({"glyphs": ["A"], "reporters": ["org.unknown"]})).contains("org.unknown"));
}

#[test]
fn preview_render_reporters_a_failing_module_is_left_out_with_a_warning() {
    let mut s = with_reporter(r#"{"error": "boom"}"#);
    let plain = run(&mut s, "preview.render", json!({"glyphs": ["A"]}));
    let out = run(&mut s, "preview.render", json!({"glyphs": ["A"], "reporters": [ID]}));
    assert_eq!(out["png"], plain["png"]);
    assert!(out["warnings"][0].as_str().unwrap().contains("boom"), "{}", out["warnings"]);
}

/// A module that fails on the second glyph of a line is left out whole: the first glyph has none of its marks either.
#[test]
fn preview_render_reporters_a_module_failing_on_a_later_glyph_leaves_no_marks() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    let zigzag: Vec<Value> = (0..400).map(|i| json!({"x": i, "y": if i % 2 == 0 { 0 } else { 500 }})).collect();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": zigzag}));
    // Traps on a layer of more than 6,000 bytes, as `B` is.
    let body = format!(
        "(if (i32.gt_u (local.get $il) (i32.const 6000)) (then unreachable)) (i64.or (i64.shl (i64.const {}) (i64.const 32)) (i64.const 65536))",
        DRAWING.len()
    );
    let data = format!("(data (i32.const 65536) \"{}\")", wat::string(DRAWING));
    let text = wat::module(&wat::manifest(ID, "reporter", "{}"), &body, &data, 2);
    s.extensions_mut().registry.install_bytes(&::wat::parse_str(text).unwrap(), None).unwrap();

    let alone = run(&mut s, "preview.render", json!({"glyphs": ["A"], "format": "svg", "reporters": [ID]}));
    assert!(alone["svg"].as_str().unwrap().contains("#dc2828"), "{}", alone["warnings"]);
    let both = run(&mut s, "preview.render", json!({"glyphs": ["A", "B"], "format": "svg", "reporters": [ID]}));
    assert!(both["warnings"].to_string().contains("left out of the picture"), "{}", both["warnings"]);
    assert!(!both["svg"].as_str().unwrap().contains("#dc2828"), "the marks on A go with the module");
}

/// A module's text repeats a glyph as often as it likes, so the text of a picture stops at a number of path elements.
#[test]
fn preview_render_reporters_text_of_a_heavy_glyph_is_drawn_in_part() {
    let drawing = json!({"foreground": [{"type": "text", "at": [0, 0], "text": "A".repeat(1000), "color": [0, 0, 0, 255], "size": 12}]});
    let mut s = with_reporter(&drawing.to_string());
    let zigzag: Vec<Value> = (0..2000).map(|i| json!({"x": i, "y": if i % 2 == 0 { 0 } else { 500 }})).collect();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": zigzag}));
    let out = run(&mut s, "preview.render", json!({"glyphs": ["A"], "format": "svg", "reporters": [ID]}));
    assert!(out["warnings"].to_string().contains("drawn in part"), "{}", out["warnings"]);
}
