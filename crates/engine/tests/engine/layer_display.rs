//! `layer.display` (H.comp.2, H11.disp.1): component states, placeholders, the expanded outline of a stroked path,
//! node marks and component fills; `anchor.markCloud`; the selection frame of `selection.describe`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::json;

/// With the font parameter `unfilledLoops`, Fill Preview leaves out a loop of any size.
#[test]
fn unfilled_loops_are_left_out_of_the_fill() {
    let mut s = Session::with_document();
    let nodes: Vec<_> = [(0, 0), (100, 0), (100, 250), (250, 100), (0, 100)].iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": nodes})).unwrap();
    let shown = |s: &mut Session| s.execute("layer.display", &json!({"glyph": "A"})).unwrap();
    assert!(shown(&mut s)["fill"].is_null(), "the loop is part of the shape");
    s.edit("setup", |font| {
        let param = glyphcraft_engine::model::Param::new("unfilledLoops", glyphcraft_engine::model::plist::Value::Bool(true));
        std::sync::Arc::make_mut(&mut font.info).params.0.push(param);
        Ok(())
    })
    .unwrap();
    let v = shown(&mut s);
    let fill = v["fill"].as_str().unwrap_or_else(|| panic!("{v}"));
    assert!(!fill.contains("250") && v["outline"].as_str().unwrap().contains("250"), "{v}");
}
