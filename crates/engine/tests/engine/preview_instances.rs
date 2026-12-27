//! The engine half of the preview of instances: the instance views the preview draws
//! (`SessionInterpExt::instance_view`, `instance_layer`), `preview.render` and
//! `preview.toggleInstanceVisibility`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::interp_cache::view_master_id;
use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Instance, Layer, Master, Path, Shape};
use glyphcraft_engine::prelude::*;
use serde_json::{Value, json};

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

/// Thin (100) and Black (900); instances Light (300), Regular (500) and a variable font
/// setting; `a` is 100 to 300 wide, `b` 200 to 600; `a b` kerned −40 on Thin and −80 on Black.
fn session() -> Session {
    let mut f = Font::new("Preview");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(
        [("thin", 100.0), ("black", 900.0)]
            .iter()
            .map(|(id, w)| Master { id: (*id).into(), name: (*id).into(), location: PerAxis::as_read(vec![*w]), ..Master::default() })
            .collect(),
    );
    f.instances = Arc::new(vec![
        Instance { name: "Light".into(), location: PerAxis::as_read(vec![300.0]), ..Instance::default() },
        Instance { name: "Regular".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() },
        Instance { name: "Variable".into(), kind: Some("variable".into()), ..Instance::default() },
    ]);
    f.glyphs = GlyphTable::from_glyphs(vec![glyph("a", 0x61, 100.0, 300.0), glyph("b", 0x62, 200.0, 600.0)]);
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    for (master, value) in [("thin", -40), ("black", -80)] {
        run(&mut s, "kerning.setPair", json!({"left": "a", "right": "b", "value": value, "master": master}));
    }
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{id} {p} failed but changed the font");
    e
}

#[test]
fn an_instance_view_has_the_instance_widths_and_kerning_and_an_edit_redoes_only_its_glyph() {
    let mut s = session();
    let names = ["a".to_string(), "b".to_string()];
    let view = s.instance_view(1, &names).unwrap();
    let id = view_master_id(1);
    assert_eq!(view.glyph("a").unwrap().layer(&id).unwrap().width, 300.0);
    assert_eq!(view.glyph("b").unwrap().layer(&id).unwrap().width, 500.0);
    let pairs = &view.kerning.ltr.0;
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].master, id, "the kerning is the view master's");

    let b = s.instance_layer("b", 1).unwrap();
    s.edit("widen a", |font| {
        font.glyph_mut("a")?.layers[1].width = 600.0;
        Ok(())
    })
    .unwrap();
    assert_eq!(s.instance_layer("a", 1).unwrap().width, 400.0, "the edited glyph follows the edit");
    assert!(Arc::ptr_eq(&s.instance_layer("b", 1).unwrap(), &b), "the other glyph is not interpolated again");
    assert!(s.instance_layer("a", 9).is_err());
    assert!(s.instance_layer("missing", 1).is_err());
}
