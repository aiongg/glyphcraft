//! A source of a designspace whose UFO has no style name gives a master without a name. What the app says of such a
//! master calls it by its id (`Font::master_label`), never by nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::Value as Plist;
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

/// Writes a designspace of two sources, `source.thin` and `source.bold`, whose UFOs state no style name.
fn designspace() -> PathBuf {
    let dir = temp_dir("unnamed-masters");
    let plist = |body: &str| format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n{body}\n</plist>\n");
    let glif = |name: &str| {
        let points: String = [(50, 0), (450, 0), (450, 700), (50, 700)].map(|(x, y)| format!("<point x=\"{x}\" y=\"{y}\" type=\"line\"/>")).concat();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"{name}\" format=\"2\"><advance width=\"500\"/>\
<outline><contour>{points}</contour></outline></glyph>\n"
        )
    };
    let mut sources = String::new();
    for (name, at) in [("thin", 300), ("bold", 700)] {
        let ufo = dir.join(format!("{name}.ufo"));
        std::fs::create_dir_all(ufo.join("glyphs")).unwrap();
        for (file, text) in [
            ("metainfo.plist", plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>")),
            ("fontinfo.plist", plist("<dict><key>familyName</key><string>Unnamed</string><key>unitsPerEm</key><integer>1000</integer></dict>")),
            ("layercontents.plist", plist("<array><array><string>public.default</string><string>glyphs</string></array></array>")),
            ("glyphs/contents.plist", plist("<dict><key>A</key><string>A_.glif</string><key>B</key><string>B_.glif</string></dict>")),
            ("glyphs/A_.glif", glif("A")),
            ("glyphs/B_.glif", glif("B")),
        ] {
            std::fs::write(ufo.join(file), text).unwrap();
        }
        sources.push_str(&format!(
            "<source filename=\"{name}.ufo\" name=\"source.{name}\"><location><dimension name=\"Weight\" xvalue=\"{at}\"/></location></source>"
        ));
    }
    let path = dir.join("Unnamed.designspace");
    let axes = "<axes><axis tag=\"wght\" name=\"Weight\" minimum=\"300\" maximum=\"700\" default=\"300\"/></axes>";
    let text = format!("<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">{axes}<sources>{sources}</sources></designspace>\n");
    std::fs::write(&path, text).unwrap();
    path
}

/// That `message` calls the master `id` and leaves no gap where a name belongs.
fn names(message: &str, id: &str) {
    assert!(message.contains(id), "{message}");
    for gap in ["``", "()", "aster  ", "asters  "] {
        assert!(!message.contains(gap), "`{gap}` in: {message}");
    }
}

#[test]
fn no_message_leaves_out_what_a_master_without_a_name_is_called() {
    let mut s = Session::new();
    s.execute("file.open", &json!({ "path": designspace() })).unwrap();
    let masters: Vec<(&str, &str)> = s.font().unwrap().masters.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect();
    assert_eq!(masters, [("source.thin", ""), ("source.bold", "")]);
    s.edit("The second follows the first", |font| {
        Arc::make_mut(&mut font.masters)[1].params.set("Link Metrics With First Master", Plist::Bool(true));
        Ok(())
    })
    .unwrap();
    for (id, params, called) in [
        ("kerning.setPair", json!({"left": "A", "right": "B", "value": -5, "master": "source.bold"}), "(source.thin)"),
        ("spacing.setWidth", json!({"glyphs": ["A"], "layer": "source.bold", "value": 600}), "from master `source.thin`"),
        ("spacing.setWidth", json!({"glyphs": ["A"], "layer": "source.bold", "value": 600}), "master `source.bold` takes"),
        ("font.addVariation", json!({"axis": "wght", "location": 300}), "`source.thin`"),
    ] {
        let message = s.execute(id, &params).unwrap_err().to_string();
        names(&message, called);
    }
    for check in ["check.sources.requiredInfoFields", "check.sources.recommendedInfoFields", "check.hinting.stemsUndefined"] {
        let found = s.execute("audit.run", &json!({"profile": "strict", "checks": [check]})).unwrap();
        let messages: Vec<&str> = found["results"].as_array().unwrap().iter().filter_map(|r: &Value| r["message"].as_str()).collect();
        for id in ["source.thin", "source.bold"] {
            let message = messages.iter().find(|m| m.contains(id)).unwrap_or_else(|| panic!("{check} says nothing of {id}: {messages:?}"));
            names(message, id);
        }
    }
}
