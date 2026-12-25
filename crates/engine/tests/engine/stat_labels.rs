//! Names for combinations of axis values (`STAT` format 4): read from a designspace's `<labels>`,
//! edited with `font.statLabels.set`, written back, compiled and read from the compiled font.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;

use glyphcraft_compile::Options;
use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_io_ufo::{Files, designspace};
use glyphcraft_model::{Font, LangName, LocationLabel};
use serde_json::{Value, json};

fn plist(body: &str) -> Vec<u8> {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n{body}\n</plist>\n").into_bytes()
}

fn ufo(style: &str, width: u32) -> Files {
    let fontinfo = format!(
        "<dict><key>familyName</key><string>Labels</string><key>styleName</key><string>{style}</string>\
<key>unitsPerEm</key><integer>1000</integer><key>ascender</key><integer>800</integer><key>descender</key><integer>-200</integer></dict>"
    );
    let glif = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"A\" format=\"2\">\n<advance width=\"{width}\"/><unicode hex=\"0041\"/>\n<outline><contour>\
<point x=\"50\" y=\"0\" type=\"line\"/><point x=\"300\" y=\"0\" type=\"line\"/><point x=\"300\" y=\"700\" type=\"line\"/>\
</contour></outline>\n</glyph>\n"
    );
    BTreeMap::from([
        ("metainfo.plist".to_string(), plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>")),
        ("fontinfo.plist".to_string(), plist(&fontinfo)),
        ("layercontents.plist".to_string(), plist("<array><array><string>public.default</string><string>glyphs</string></array></array>")),
        ("glyphs/contents.plist".to_string(), plist("<dict><key>A</key><string>A_.glif</string></dict>")),
        ("glyphs/A_.glif".to_string(), glif.into_bytes()),
    ])
}

fn ufos() -> BTreeMap<String, Files> {
    BTreeMap::from([("Light.ufo".to_string(), ufo("Light", 400)), ("Bold.ufo".to_string(), ufo("Bold", 600))])
}

/// Weight 300 to 700. `Poster` sits at 700 and an instance names it as its location.
fn document() -> String {
    let source = |name: &str, w: u32| {
        format!("<source filename=\"{name}.ufo\" name=\"{name}\"><location><dimension name=\"Weight\" xvalue=\"{w}\"/></location></source>\n")
    };
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">\n  <axes>\n    \
<axis tag=\"wght\" name=\"Weight\" minimum=\"300\" maximum=\"700\" default=\"300\"/>\n  </axes>\n  <labels>\n    \
<label name=\"Poster\" elidable=\"true\"><location><dimension name=\"Weight\" uservalue=\"700\"/></location>\
<labelname xml:lang=\"de\">Plakat</labelname></label>\n  </labels>\n  <sources>\n{}{}  </sources>\n  <instances>\n    \
<instance familyname=\"Labels\" stylename=\"Poster\" location=\"Poster\"/>\n  </instances>\n</designspace>\n",
        source("Light", 300),
        source("Bold", 700)
    )
}

fn poster() -> LocationLabel {
    LocationLabel {
        name: "Poster".into(),
        location: vec![("wght".into(), 700.0)],
        elidable: true,
        older_sibling: false,
        names: vec![LangName { language: "de".into(), name: "Plakat".into() }],
    }
}

fn read() -> Font {
    designspace::read(&document(), &ufos()).unwrap()
}

fn session() -> Session {
    let mut s = Session::with_document();
    s.add_document(read(), None).unwrap();
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The font written as a designspace and read again, and the document written.
fn rewritten(font: &Font) -> (Font, String) {
    let written = designspace::write(font).unwrap();
    (designspace::read(&written.document, &written.ufos).unwrap(), written.document)
}

#[test]
fn location_labels_compile_to_format_4_and_open_from_the_font() {
    let font = read();
    assert_eq!(font.info.location_labels, [poster()]);
    let built = compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap();
    let opened = glyphcraft_decompile::decompile(&built.compiled.bytes, None).unwrap().font;
    assert_eq!(opened.info.location_labels, [poster()]);
}

#[test]
fn set_adds_changes_and_removes_labels() {
    let mut s = session();
    let out = run(&mut s, "font.statLabels.set", json!({"name": "Text", "location": {"wght": 400}, "olderSibling": true}));
    assert_eq!(out["labels"][1], json!({"name": "Text", "location": {"wght": 400.0}, "elidable": false, "olderSibling": true, "names": {}}));
    run(&mut s, "font.statLabels.set", json!({"name": "Poster", "newName": "Display", "elidable": false}));
    let labels = run(&mut s, "font.statLabels.list", json!({}))["labels"].clone();
    assert_eq!(labels[0]["name"], json!("Display"));
    assert_eq!(labels[0]["location"], json!({"wght": 700.0}), "what is not given stays");
    assert_eq!(labels[0]["names"], json!({"de": "Plakat"}));
    let out = run(&mut s, "font.statLabels.set", json!({"name": "Display", "remove": true}));
    assert_eq!(out["labels"].as_array().unwrap().len(), 1);
}

#[test]
fn set_refuses_what_the_font_cannot_hold() {
    let mut s = session();
    let before = s.font().unwrap().info.location_labels.clone();
    for (params, needle) in [
        (json!({"name": " "}), "empty"),
        (json!({"name": "X", "location": {"wdth": 100}}), "no axis `wdth`"),
        (json!({"name": "X", "location": {"wght": 900}}), "outside `wght`"),
        (json!({"name": "X", "location": {"wght": "bold"}}), "must be a number"),
        (json!({"name": "X", "remove": true}), "no label `X`"),
        (json!({"name": "X", "elidable": 1}), "true or false"),
    ] {
        match s.execute("font.statLabels.set", &params) {
            Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{params}: {message}"),
            other => panic!("{params}: expected a refusal, got {other:?}"),
        }
    }
    assert_eq!(s.font().unwrap().info.location_labels, before);
}

#[test]
fn a_designspace_keeps_the_labels_and_the_instance_that_names_one() {
    let font = read();
    let (again, text) = rewritten(&font);
    assert!(text.contains("location=\"Poster\""), "an unchanged label stays named: {text}");
    assert_eq!(again.info.location_labels, font.info.location_labels);

    // Moving the label leaves the instance where it was, with its location written out.
    let mut s = session();
    run(&mut s, "font.statLabels.set", json!({"name": "Poster", "location": {"wght": 500}}));
    let (again, text) = rewritten(s.font().unwrap());
    assert!(!text.contains("location=\"Poster\""), "{text}");
    assert_eq!(again.info.location_labels[0].location, [("wght".to_string(), 500.0)]);
    assert_eq!(*again.instances[0].location.in_order(&again.axes), [700.0]);

    run(&mut s, "font.statLabels.set", json!({"name": "Poster", "remove": true}));
    let (again, text) = rewritten(s.font().unwrap());
    assert!(!text.contains("<labels>"), "{text}");
    assert!(again.info.location_labels.is_empty());
    assert_eq!(*again.instances[0].location.in_order(&again.axes), [700.0]);
}

#[test]
fn a_glyphs_file_keeps_the_labels_in_its_user_data() {
    let font = read();
    let text = glyphcraft_io_glyphs::write(&font).unwrap();
    assert!(text.contains("org.glyphcraft.locationLabels"), "{text}");
    let back = glyphcraft_io_glyphs::read(&text).unwrap();
    assert_eq!(back.info.location_labels, font.info.location_labels);
    assert!(back.info.user_data.get("org.glyphcraft.locationLabels").is_none());
}

#[test]
fn axis_edits_bring_the_labels_along() {
    let mut s = session();
    run(&mut s, "font.statLabels.set", json!({"name": "Base", "location": {"wght": 300}}));
    run(&mut s, "font.axes.set", json!({"axis": "wght", "tag": "WGHX"}));
    assert_eq!(s.font().unwrap().info.location_labels[0].location, [("WGHX".to_string(), 700.0)]);
    // `Poster` sits away from the default and goes with its axis; `Base` sits at it and stays.
    run(&mut s, "font.axes.remove", json!({"axis": "WGHX"}));
    let labels = &s.font().unwrap().info.location_labels;
    assert_eq!(labels.iter().map(|l| (l.name.as_str(), l.location.len())).collect::<Vec<_>>(), [("Base", 0)]);
}
