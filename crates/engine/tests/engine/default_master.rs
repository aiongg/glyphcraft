//! Every part of the program takes the same master as the default one.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::var::names::variable_names;
use glyphcraft_engine::Session;
use glyphcraft_interp::Designspace;
use glyphcraft_model::plist::{Str, Value};
use glyphcraft_model::{Axis, Font, Glyph, GlyphTable, Layer, Master, Path, PerAxis, Shape, axes, sources};
use serde_json::json;

/// Light, Regular and Bold at 300, 400 and 700, which are the user values too.
fn weights() -> Font {
    let mut font = Font::new("Weights");
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master =
        |(name, at): (&str, f64)| Master { id: name.to_lowercase(), name: name.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    font.masters = Arc::new([("Light", 300.0), ("Regular", 400.0), ("Bold", 700.0)].map(master).to_vec());
    let mut glyph = Glyph::new("n");
    for (id, right) in [("light", 100.0), ("regular", 150.0), ("bold", 250.0)] {
        let mut layer = Layer::new(id, 500.0);
        layer.shapes = vec![Shape::Path(Path::rect(50.0, 0.0, right, 500.0))];
        glyph.layers.push(layer);
    }
    font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph)]);
    font
}

/// The first master, though another is called Regular, unless the font names one.
#[test]
fn all_parts_agree_on_the_default_master() {
    for (named, id, name, at) in
        [(None, "light", "Light", 300.0), (Some("regular"), "regular", "Regular", 400.0), (Some("bold"), "bold", "Bold", 700.0)]
    {
        let mut font = weights();
        if let Some(named) = named {
            Arc::make_mut(&mut font.info).params.set(axes::ORIGIN, Value::String(Str::new(named)));
        }
        // What an export builds from, and the names it writes.
        assert_eq!(Designspace::new(&font).unwrap().origin().unwrap().id, id, "export, {named:?}");
        assert_eq!(variable_names(&font, None).unwrap().style, name, "names, {named:?}");
        // The places of Proof, the comparison of masters, and the calculation between them.
        assert_eq!(axes::origin(&font).unwrap().id, id, "{named:?}");
        assert_eq!(axes::range(&font, 0).default, at, "axis, {named:?}");
        assert_eq!(glyphcraft_audit::structural_report(&font).default_master, id, "comparison, {named:?}");
        assert!(sources::is_start(&font, id), "calculation, {named:?}");
        // A designspace that is saved.
        let saved = glyphcraft_io_ufo::designspace::write(&font).unwrap().document;
        assert!(saved.contains(&format!("default=\"{at}\"")), "designspace, {named:?}: {saved}");
        let mut session = Session::new();
        session.add_document(font, None).unwrap();
        let draft = session.execute("font.crossAxisMappings.draft", &json!({})).unwrap();
        assert_eq!(draft["axes"][0]["default"], json!(at), "mappings, {named:?}");
    }
}
