//! The range a designspace states for an axis takes in what an edit puts outside it: in the document,
//! in its saved form and in the exported variable font.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;

use glyphcraft_compile::Options;
use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_engine::Session;
use glyphcraft_io_ufo::{Files, designspace};
use glyphcraft_model::AxisRange;
use serde_json::{Value, json};
use skrifa::FontRef;
use skrifa::raw::TableProvider;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn plist(body: &str) -> Vec<u8> {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n{body}\n</plist>\n").into_bytes()
}

/// A UFO with one glyph `A`, a box `width` wide.
fn ufo(style: &str, width: usize) -> Files {
    let fontinfo = format!(
        "<dict><key>familyName</key><string>Reach</string><key>styleName</key><string>{style}</string>\
<key>unitsPerEm</key><integer>1000</integer><key>ascender</key><integer>800</integer><key>descender</key><integer>-200</integer></dict>"
    );
    let glif = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"A\" format=\"2\">\n<advance width=\"{}\"/><unicode hex=\"0041\"/>\n<outline><contour>\
<point x=\"0\" y=\"0\" type=\"line\"/><point x=\"{width}\" y=\"0\" type=\"line\"/><point x=\"{width}\" y=\"700\" type=\"line\"/>\
<point x=\"0\" y=\"700\" type=\"line\"/></contour></outline>\n</glyph>\n",
        width + 100
    );
    BTreeMap::from([
        ("metainfo.plist".to_string(), plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>")),
        ("fontinfo.plist".to_string(), plist(&fontinfo)),
        ("layercontents.plist".to_string(), plist("<array><array><string>public.default</string><string>glyphs</string></array></array>")),
        ("glyphs/contents.plist".to_string(), plist("<dict><key>A</key><string>A_.glif</string></dict>")),
        ("glyphs/A_.glif".to_string(), glif.into_bytes()),
    ])
}

/// A document with one axis, written as `axis`, and a source at each of `places`.
fn document(axis: &str, places: &[i32]) -> String {
    let sources: String = places
        .iter()
        .enumerate()
        .map(|(k, at)| {
            format!("<source filename=\"S{k}.ufo\" name=\"S{k}\"><location><dimension name=\"Axis\" xvalue=\"{at}\"/></location></source>\n")
        })
        .collect();
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">\n<axes>\n{axis}\n</axes>\n<sources>\n{sources}</sources>\n</designspace>\n"
    )
}

fn open(document: &str, sources: usize) -> Session {
    let ufos: BTreeMap<String, Files> = (0..sources).map(|k| (format!("S{k}.ufo"), ufo(&format!("Style {k}"), 200 + 100 * k))).collect();
    let mut s = Session::new();
    s.add_document(designspace::read(document, &ufos).unwrap(), None).unwrap();
    s
}

const WEIGHT: &str = "<axis tag=\"wght\" name=\"Axis\" minimum=\"400\" maximum=\"800\" default=\"400\"/>";

fn stated(s: &Session) -> Option<(f64, f64, f64)> {
    s.font().unwrap().axes[0].range.map(|AxisRange { minimum, default, maximum }| (minimum, default, maximum))
}

fn saved(s: &Session) -> String {
    designspace::write(s.font().unwrap()).unwrap().document
}

/// The axis of the variable font: its minimum, default and maximum.
fn exported(s: &Session) -> (f64, f64, f64) {
    let var = compile_variable(s.font().unwrap(), None, &Options::default(), &VariableOptions::default()).unwrap();
    let parsed = FontRef::new(&var.compiled.bytes).unwrap();
    let fvar = parsed.fvar().unwrap();
    let axes = fvar.axes().unwrap();
    let axis = axes.first().unwrap();
    (axis.min_value().to_f64(), axis.default_value().to_f64(), axis.max_value().to_f64())
}

/// Copies the second master and puts the copy at `at`.
fn add_drawing(s: &mut Session, tag: &str, at: i32) {
    let copy = run(s, "font.master.duplicate", json!({"masters": [1]}));
    let id = copy["masters"][0]["id"].clone();
    run(s, "font.master.setAxisLocation", json!({"masters": [{"id": id}], "location": {tag: at}}));
}

#[test]
fn a_heavier_drawing_widens_the_range_in_the_document_the_file_and_the_font() {
    let mut s = open(&document(WEIGHT, &[400, 800]), 2);
    add_drawing(&mut s, "wght", 900);
    assert_eq!(stated(&s), Some((400.0, 400.0, 900.0)));
    let text = saved(&s);
    assert!(text.contains("minimum=\"400\" maximum=\"900\" default=\"400\""), "{text}");
    assert_eq!(exported(&s), (400.0, 400.0, 900.0));

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(stated(&s), Some((400.0, 400.0, 800.0)), "one step with the move");
    run(&mut s, "edit.redo", json!({}));
    // Back inside, the range stays as wide as it is.
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [2], "location": {"wght": 700}}));
    assert_eq!(stated(&s), Some((400.0, 400.0, 900.0)));
}

#[test]
fn a_style_beyond_the_drawings_widens_the_range_once_it_is_drawn() {
    let mut s = open(&document(WEIGHT, &[400, 800]), 2);
    run(&mut s, "font.instance.add", json!({"styleName": "Black", "axes": {"wght": 900}}));
    assert_eq!(stated(&s), Some((400.0, 400.0, 800.0)), "a variable font has nothing to show there");
    run(&mut s, "font.instance.toMaster", json!({"instance": {"index": 0}}));
    assert_eq!(stated(&s), Some((400.0, 400.0, 900.0)));
}

#[test]
fn an_axis_whose_design_values_fall_is_widened_on_its_own_side() {
    let axis = "<axis tag=\"slnt\" name=\"Axis\" minimum=\"-12\" maximum=\"0\" default=\"0\"><map input=\"-12\" output=\"12\"/><map input=\"0\" output=\"0\"/></axis>";
    let mut s = open(&document(axis, &[0, 12]), 2);
    add_drawing(&mut s, "slnt", 15);
    assert_eq!(stated(&s), Some((-15.0, 0.0, 0.0)));
    let text = saved(&s);
    assert!(text.contains("minimum=\"-15\" maximum=\"0\" default=\"0\""), "{text}");
    assert!(text.contains("<map input=\"-15\" output=\"15\"/>"), "the new end leads to the new drawing: {text}");
    assert_eq!(exported(&s), (-15.0, 0.0, 0.0));
}

#[test]
fn a_font_that_states_no_range_gets_none() {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold", "axes": {"wght": 100}}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": {"wght": 300}}));
    assert_eq!(stated(&s), None);
}

#[test]
fn a_document_with_a_source_outside_its_range_keeps_it_until_that_source_moves() {
    let mut s = open(&document(WEIGHT, &[400, 700, 900]), 3);
    assert_eq!(stated(&s), Some((400.0, 400.0, 800.0)));
    assert!(saved(&s).contains("minimum=\"400\" maximum=\"800\" default=\"400\""));
    // Edits elsewhere leave it.
    run(&mut s, "font.master.set", json!({"masters": [2], "name": "Heavy"}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": {"wght": 600}}));
    assert_eq!(stated(&s), Some((400.0, 400.0, 800.0)));
    assert!(saved(&s).contains("maximum=\"800\""));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [2], "location": {"wght": 950}}));
    assert_eq!(stated(&s), Some((400.0, 400.0, 950.0)));
}

#[test]
fn the_variable_font_does_not_go_on_beyond_its_default_where_no_master_stands() {
    let axis = "<axis tag=\"wght\" name=\"Axis\" minimum=\"200\" maximum=\"700\" default=\"400\"/>";
    let s = open(&document(axis, &[400, 700]), 2);
    assert_eq!(exported(&s), (400.0, 400.0, 700.0));
}
