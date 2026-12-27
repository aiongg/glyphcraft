//! `contextMenu.items`: the canvas context menu as a query: the sections a click shows, the items in them, what hides,
//! greys out or checks an item, and the parameters an item runs with.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Font, Glyph, Image, Layer, LayerSide, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// Glyph `T`: path 0 a closed rectangle (nodes 0 to 3), path 1 an open line of three nodes.
fn session() -> Session {
    let mut font = Font::new("Menu");
    {
        let mut g = font.glyph_mut("T").unwrap();
        let l = g.layer_mut("m01").unwrap();
        l.shapes = vec![
            lines(true, &[(0.0, 0.0), (200.0, 0.0), (200.0, 700.0), (0.0, 700.0)]),
            lines(false, &[(300.0, 0.0), (300.0, 100.0), (400.0, 100.0)]),
        ];
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn menu(s: &mut Session, extra: Value) -> Value {
    let mut p = json!({"glyph": "T"});
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    s.query("contextMenu.items", &p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn sections(out: &Value) -> Vec<&str> {
    out["sections"].as_array().unwrap().iter().map(|s| s["context"].as_str().unwrap()).collect()
}

fn item<'a>(out: &'a Value, command: &str) -> Option<&'a Value> {
    out["sections"].as_array().unwrap().iter().flat_map(|s| s["items"].as_array().unwrap()).find(|i| i["command"] == command)
}

#[test]
fn open_corner_is_offered_for_a_handle_whose_segment_ends_at_a_corner() {
    let mut s = session();
    let arch = json!([
        {"x": 500, "y": 0},
        {"x": 500, "y": 80, "type": "offcurve"}, {"x": 600, "y": 80, "type": "offcurve"}, {"x": 600, "y": 0, "type": "curve"},
    ]);
    for closed in [true, false] {
        s.execute("path.addPath", &json!({"glyph": "T", "nodes": arch, "closed": closed})).unwrap();
    }
    let on_handle = |s: &mut Session, shape: usize| {
        menu(s, json!({"object": {"kind": "handle", "shape": shape, "node": 1}, "at": [500, 80], "selection": {"points": [[shape, 1]]}}))
    };
    let out = on_handle(&mut s, 2);
    let params = item(&out, "path.openCorner").unwrap_or_else(|| panic!("{out}"))["params"].clone();
    // Both corners of the open path are its ends.
    let open = on_handle(&mut s, 3);
    assert!(item(&open, "path.openCorner").is_none(), "{open}");
    s.execute("path.openCorner", &params).unwrap();
    let Shape::Path(p) = &s.font().unwrap().glyph("T").unwrap().layers[0].shapes[2] else { panic!("no path") };
    assert_eq!(p.nodes.len(), 6, "both ends of the handle's segment opened");
}

fn guide_item_names(out: &Value) -> Vec<String> {
    out["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["items"].as_array().unwrap())
        .map(|i| i["command"].as_str().unwrap().to_string())
        .collect()
}

fn tt_session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("I")?;
        g.layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0))];
        Ok(())
    })
    .unwrap();
    for (name, orientation) in [("bar", "y"), ("stem", "x")] {
        s.execute("hint.tt.addStemDefinition", &json!({"master": "m01", "name": name, "orientation": orientation, "size": 50})).unwrap();
    }
    s.execute("hint.tt.addStemHint", &json!({"glyph": "I", "nodes": [[0, 0], [0, 1]]})).unwrap();
    s
}

fn tt_menu(s: &mut Session, extra: Value) -> Value {
    let mut p = json!({"glyph": "I", "tool": "trueTypeInstructor", "instructor": {"selected": [0]}, "object": {"kind": "instruction", "index": 0}});
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    s.query("contextMenu.items", &p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

/// The ids the window's own canvas menu (`crates/ui/src/app/context_menu`) shows for a click on node 2 of the rectangle,
/// and in its glyph section: the query lists each of them.
const WINDOW_NODE_ITEMS: &[&str] = &[
    "path.toggleNodeType",
    "path.toggleNodeTypeInAllMasters",
    "path.openCorner",
    "path.openCornerInAllMasters",
    "path.makeNodeFirst",
    "path.makeNodeFirstInAllMasters",
    "path.lockPath",
    "guide.add",
];
const WINDOW_GLYPH_ITEMS: &[&str] = &["glyph.setExport", "glyph.toggleLocked", "contextMenu.showGlyphInFontView", "glyph.copyGlyphNames"];

/// The commands run on the text selection leave locked glyphs out, so one unlocked glyph keeps the items usable.
#[test]
fn items_on_several_glyphs_are_greyed_out_only_when_every_one_is_locked() {
    let mut s = session();
    s.execute("glyph.toggleLocked", &json!({"glyphs": ["A"], "locked": true})).unwrap();
    let text = json!({"textGlyphs": ["A", "T"]});
    let out = menu(&mut s, text.clone());
    let reverse = item(&out, "path.reverseContours").unwrap();
    assert_eq!(reverse["enabled"], true, "{reverse}");
    s.execute("path.reverseContours", &reverse["params"]).unwrap();
    s.execute("glyph.toggleLocked", &json!({"glyphs": ["T"], "locked": true})).unwrap();
    let out = menu(&mut s, text);
    let reverse = item(&out, "path.reverseContours").unwrap();
    assert_eq!(reverse["enabled"], false, "{reverse}");
    assert!(reverse["reason"].as_str().unwrap().contains("locked"), "{reverse}");
}
