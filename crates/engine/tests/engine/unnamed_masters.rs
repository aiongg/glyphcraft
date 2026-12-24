//! A source of a designspace whose UFO has no style name gives a master without a name. What the app says of such a
//! master calls it by its id ([`Font::master_label`]), never by nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::Value as Plist;
use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Layer, Master, Path, Shape, SourceFormat};
use serde_json::{Value, json};

/// Two masters, one with an empty name and one with a blank one; the second takes its metrics from the first.
fn font() -> Font {
    let mut f = Font::new("Unnamed");
    f.source.format = SourceFormat::Designspace;
    f.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }]);
    let master = |id: &str, name: &str, at: f64| Master { id: id.into(), name: name.into(), location: vec![at], ..Master::default() };
    let mut bold = master("source.bold", " ", 700.0);
    bold.params.set("Link Metrics With First Master", Plist::Bool(true));
    f.masters = Arc::new(vec![master("source.thin", "", 300.0), bold]);
    let glyph = |name: &str| {
        let mut glyph = Glyph::new(name);
        let drawn = |id: &str| Layer { shapes: vec![Shape::Path(Path::rect(50.0, 0.0, 450.0, 700.0))], ..Layer::new(id, 500.0) };
        glyph.layers = vec![drawn("source.thin"), drawn("source.bold")];
        Arc::new(glyph)
    };
    f.glyphs = GlyphTable::from_glyphs(vec![glyph("A"), glyph("B")]);
    f
}

/// That `message` calls the master `id` and leaves no gap where a name belongs.
fn names(message: &str, id: &str) {
    assert!(message.contains(id), "{message}");
    for gap in ["``", "` `", "()", "( )", "aster  ", "asters  "] {
        assert!(!message.contains(gap), "`{gap}` in: {message}");
    }
}

#[test]
fn no_message_leaves_out_what_a_master_without_a_name_is_called() {
    let mut s = Session::new();
    s.add_document(font(), None).unwrap();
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
