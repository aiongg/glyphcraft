//! The interpolation curve of a node as a query: hoi.describe.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::{EngineError, Session};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Masters at weight 400 and 700; glyph `A` a rectangle that moves and widens from the first to the second.
/// Returns the session and the two layer ids.
fn two_masters() -> (Session, String, String) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght"}));
    run(&mut s, "font.master.add", json!({}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": {"wght": 400}}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": {"wght": 700}}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (layer, x, width) in [(&ids[0], 0, 100), (&ids[1], 40, 300)] {
        run(&mut s, "path.addRectangle", json!({"glyph": "A", "layer": layer, "x": x, "y": 0, "width": width, "height": 500}));
    }
    (s, ids[0].clone(), ids[1].clone())
}

fn graph(r: &Value) -> Vec<(f64, f64)> {
    r["graph"]["points"].as_array().unwrap().iter().map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap())).collect()
}
