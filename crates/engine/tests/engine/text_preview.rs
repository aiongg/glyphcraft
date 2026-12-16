//! `textPreview.layout`: Text Preview's layout as a query: mixed directions ordered and broken as the window lays them
//! out, characters the font lacks marked as fallback, long texts answered in parts, and an instance shaped with its
//! own kerning.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Instance, Layer, Master, Path, Shape};
use serde_json::{Value, json};

const ALEF: char = '\u{0627}';
const BEH: char = '\u{0628}';

/// A box `w` wide, advance `w + 100`.
fn layer(master: &str, w: f64) -> Layer {
    let mut l = Layer::new(master, w + 100.0);
    l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, 700.0))];
    l
}

fn glyph(name: &str, unicode: u32, thin: f64, black: f64) -> Arc<Glyph> {
    let mut g = Glyph::new(name);
    g.unicodes = vec![unicode];
    g.layers = vec![layer("thin", thin), layer("black", black)];
    Arc::new(g)
}

/// Thin (100) and Black (900), the instance Regular (500); A is 200 to 400 wide, V 300 to 500; `A V` kerned −40 on
/// Thin and −80 on Black; two Arabic letters and a space.
fn session() -> Session {
    let mut f = Font::new("Preview");
    f.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }]);
    f.masters = Arc::new(
        [("thin", 100.0), ("black", 900.0)]
            .iter()
            .map(|(id, w)| Master { id: (*id).into(), name: (*id).into(), location: vec![*w], ..Master::default() })
            .collect(),
    );
    f.instances = Arc::new(vec![Instance { name: "Regular".into(), location: vec![500.0], ..Instance::default() }]);
    f.glyphs = GlyphTable::from_glyphs(vec![
        glyph("space", 0x20, 100.0, 100.0),
        glyph("A", 0x41, 100.0, 300.0),
        glyph("V", 0x56, 200.0, 400.0),
        glyph("alef-ar", u32::from(ALEF), 50.0, 50.0),
        glyph("beh-ar", u32::from(BEH), 400.0, 400.0),
    ]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    for (master, value) in [("thin", -40), ("black", -80)] {
        run(&mut s, "kerning.setPair", json!({"left": "A", "right": "V", "value": value, "master": master}));
    }
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn glyphs(line: &Value) -> Vec<(String, f64)> {
    line["glyphs"].as_array().unwrap().iter().map(|g| (g["name"].as_str().unwrap_or("").to_string(), g["x"].as_f64().unwrap())).collect()
}

fn x_of(line: &Value, name: &str) -> f64 {
    glyphs(line).into_iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no {name} in {line}")).1
}

/// Right-to-left text with a Latin word: the Arabic letters run leftwards, the Latin word keeps its order as its own
/// run, and a narrow line breaks after the space with the reason given; a hard line break ends a line too.
#[test]
fn a_mixed_arabic_and_latin_line_orders_and_breaks_as_the_window_does() {
    let mut s = session();
    let text = format!("{ALEF}{BEH} AV");
    let out = run(&mut s, "textPreview.layout", json!({"text": text, "lineLength": 5000}));
    assert_eq!(out["direction"], "rtl", "the first letter is Arabic");
    assert_eq!(out["shaped"], true, "{}", out["message"]);
    let line = &out["lines"][0];
    assert_eq!(line["shaped"], true);
    assert!(x_of(line, "alef-ar") > x_of(line, "beh-ar"), "Arabic runs right to left: {line}");
    assert!(x_of(line, "A") < x_of(line, "V"), "the Latin word reads left to right: {line}");
    assert!(x_of(line, "V") < x_of(line, "beh-ar"), "the Latin run stands left of the Arabic one: {line}");
    assert!(glyphs(line).iter().all(|(_, x)| *x <= 0.0), "a right-to-left line ends at x = 0: {line}");
    let runs = line["runs"].as_array().unwrap();
    assert!(runs.iter().any(|r| r["rtl"] == true && r["start"] == 0), "{runs:?}");
    assert!(runs.iter().any(|r| r["rtl"] == false && r["start"] == 3 && r["end"] == 5), "the Latin word is a run of its own: {runs:?}");

    let narrow = run(&mut s, "textPreview.layout", json!({"text": text, "lineLength": 700}));
    let lines = narrow["lines"].as_array().unwrap();
    assert_eq!(narrow["lineTotal"], 2, "{narrow}");
    assert_eq!(lines[0]["end"], "allowed", "the break after the space is a UAX #14 opportunity");
    assert_eq!(lines[0]["items"], json!([0, 3]));
    assert_eq!(lines[1]["end"], "end");
    assert!(x_of(&lines[1], "A") < x_of(&lines[1], "V"));

    let hard = run(&mut s, "textPreview.layout", json!({"text": "AV\nVA", "direction": "ltr"}));
    assert_eq!(hard["lines"][0]["end"], "mandatory");
    assert_eq!(hard["direction"], "ltr");
}

/// A character no glyph encodes is listed as drawn by the interface font, between its neighbours.
#[test]
fn a_character_the_font_lacks_is_marked_fallback() {
    let mut s = session();
    let out = run(&mut s, "textPreview.layout", json!({"text": "A\u{e9}V"}));
    let list = out["lines"][0]["glyphs"].as_array().unwrap().clone();
    assert_eq!(list.len(), 3, "{list:?}");
    assert_eq!(list[1]["source"], "fallback");
    assert_eq!(list[1]["char"], "\u{e9}");
    assert_eq!(list[1]["item"], 1);
    assert_eq!((list[0]["source"].as_str(), list[0]["name"].as_str()), (Some("font"), Some("A")));
    let centre = list[1]["centre"][0].as_f64().unwrap();
    assert!(list[0]["x"].as_f64().unwrap() < centre && centre < list[2]["x"].as_f64().unwrap(), "{list:?}");
}

/// A 10,000-character text answers with at most the listed limit, and `nextLine` picks up where it stopped.
#[test]
fn a_long_text_answers_under_the_element_limit_and_continues() {
    let mut s = session();
    let text: String = "AV ".repeat(3_334).chars().take(10_000).collect();
    let out = run(&mut s, "textPreview.layout", json!({"text": text}));
    let listed: usize = out["lines"].as_array().unwrap().iter().map(|l| l["glyphs"].as_array().unwrap().len()).sum();
    assert!(listed <= 5_000, "{listed} entries");
    assert!(listed > 0);
    let next = out["nextLine"].as_u64().expect("more lines to list");
    assert!(next < out["lineTotal"].as_u64().unwrap());
    let rest = run(&mut s, "textPreview.layout", json!({"text": text, "firstLine": next, "lineCount": 2}));
    assert_eq!(rest["firstLine"], next);
    assert_eq!(rest["lines"][0]["index"], next);
    assert_eq!(rest["lines"].as_array().unwrap().len(), 2);
}

/// A master shapes with its own kerning; the instance halfway shapes with the kerning and widths compiled at the
/// instance. A location is laid out by code point and says so.
#[test]
fn an_instance_line_uses_the_instance_kerning() {
    let mut s = session();
    let thin = run(&mut s, "textPreview.layout", json!({"text": "AV", "master": "thin"}));
    assert_eq!(thin["shaped"], true, "{}", thin["message"]);
    let line = &thin["lines"][0];
    assert!((x_of(line, "V") - x_of(line, "A") - (200.0 - 40.0)).abs() < 0.01, "{line}");

    let regular = run(&mut s, "textPreview.layout", json!({"text": "AV", "instance": "Regular"}));
    assert_eq!(regular["shaped"], true, "{}", regular["message"]);
    assert_eq!(regular["instance"], "Regular");
    let line = &regular["lines"][0];
    assert!((x_of(line, "V") - x_of(line, "A") - (300.0 - 60.0)).abs() < 0.01, "A is 300 wide and kerned −60 at the instance: {line}");

    let at = run(&mut s, "textPreview.layout", json!({"text": "AV", "location": {"wght": 500}}));
    assert_eq!(at["shaped"], false);
    assert!(at["message"].as_str().is_some_and(|m| m.contains("location")), "{at}");
    let line = &at["lines"][0];
    assert!((x_of(line, "V") - x_of(line, "A") - (300.0 - 60.0)).abs() < 0.01, "kerning interpolated at the location: {line}");
}

/// Bad parameters are refused with a message.
#[test]
fn text_preview_layout_refuses_bad_parameters() {
    let mut s = session();
    for p in [
        json!({"text": "AV", "direction": "up"}),
        json!({"text": "AV", "size": 2}),
        json!({"text": "AV", "lineLength": -1}),
        json!({"text": "AV", "runs": [{"start": 0, "end": 9, "direction": "rtl"}]}),
        json!({"text": "AV", "features": ["toolong"]}),
        json!({"text": "AV", "palette": 1}),
        json!({"text": "AV", "master": "thin", "instance": "Regular"}),
    ] {
        assert!(s.execute("textPreview.layout", &p).is_err(), "{p} was accepted");
    }
}
