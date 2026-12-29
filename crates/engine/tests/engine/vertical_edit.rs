//! What the edit view does to a column (11.8): kerning keys change the vertical kerning, and the top and bottom
//! sidebearings change the vertical origin and width.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn a_kerning_key_in_a_column_changes_the_vertical_kerning_alone() {
    let mut s = Session::with_document();
    for (name, code) in [("uni6C38", "6C38"), ("uni6625", "6625")] {
        run(&mut s, "glyph.newGlyph", json!({"name": name, "unicodes": [code], "width": 1000}));
    }
    run(&mut s, "editView.setText", json!({"chars": "\u{6c38}\u{6625}"}));
    run(&mut s, "editView.setWritingDirection", json!({"direction": "ttb"}));
    run(&mut s, "editView.setCursor", json!({"index": 1}));
    let line = s.doc().unwrap().font.kerning.clone();
    let r = run(&mut s, "editView.key", json!({"key": "Up", "mods": ["ctrl", "alt", "shift"]}));
    assert_eq!(r["command"]["params"]["direction"], "vertical", "{r}");
    let after = &s.doc().unwrap().font.kerning;
    assert_eq!(after.ltr, line.ltr);
    assert_ne!(after.vertical, line.vertical);
}

#[test]
fn top_and_bottom_move_the_origin_and_the_height_and_undo_brings_them_back() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "box", "width": 600}));
    let corners = [(50.0, 0.0), (550.0, 0.0), (550.0, 700.0), (50.0, 700.0)];
    let nodes: Vec<Value> = corners.iter().map(|(x, y)| json!({"x": x, "y": y, "type": "line"})).collect();
    run(&mut s, "path.addPath", json!({"glyph": "box", "nodes": nodes}));
    let vertical = |s: &Session| {
        let info = &s.doc().unwrap().font.glyph("box").unwrap().layers[0].info;
        (info.vert_origin, info.vert_width)
    };
    let shown =
        |s: &mut Session, field: &str| run(s, "selection.describe", json!({"glyph": "box"}))["glyphBox"]["fields"][field]["value"].as_f64().unwrap();
    let start = vertical(&s);
    for (id, field) in [("spacing.setTopSidebearing", "top"), ("spacing.setBottomSidebearing", "bottom")] {
        run(&mut s, id, json!({"glyphs": ["box"], "value": 35}));
        assert_eq!(shown(&mut s, field), 35.0, "{id}");
        assert_ne!(vertical(&s), start, "{id}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(vertical(&s), start, "{id}");
    }
}
