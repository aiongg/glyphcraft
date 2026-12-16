use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Shape;
use serde_json::{Value, json};
use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::Glyph as GlyfGlyph;

use crate::driver::ToolSession;

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn call(tools: &mut ToolSession, s: &mut Session, method: &str, params: Value) -> Value {
    tools.call(s, method, &params).unwrap_or_else(|| panic!("{method} is not an edit method")).unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn events(list: &[(&str, f64, f64)]) -> Value {
    json!({"events": list.iter().map(|(kind, x, y)| json!({"kind": kind, "x": x, "y": y})).collect::<Vec<_>>()})
}

/// A drag with the active tool from `a` to `b`.
fn drag(tools: &mut ToolSession, s: &mut Session, a: (f64, f64), b: (f64, f64)) -> Value {
    let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    call(tools, s, "edit.pointer", events(&[("down", a.0, a.1), ("drag", mid.0, mid.1), ("drag", b.0, b.1), ("up", b.0, b.1)]))
}

fn shapes(s: &Session, glyph: &str) -> usize {
    let font = s.font().unwrap();
    font.glyph(glyph).unwrap().layers[0].shapes.len()
}

fn session() -> (Session, ToolSession) {
    let mut s = Session::with_document();
    run(&mut s, "glyph.addGlyphs", json!({"text": "H O n"}));
    (s, ToolSession::new())
}

#[test]
fn an_agent_draws_h_o_n_with_the_tools_and_exports_them() {
    let (mut s, mut tools) = session();
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "rectangle"}));

    // H: two stems and a bar, merged by Remove Overlap.
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    drag(&mut tools, &mut s, (80.0, 0.0), (180.0, 700.0));
    drag(&mut tools, &mut s, (420.0, 0.0), (520.0, 700.0));
    drag(&mut tools, &mut s, (150.0, 320.0), (450.0, 400.0));
    assert_eq!(shapes(&s, "H"), 3);
    run(&mut s, "path.removeOverlap", json!({"glyph": "H"}));
    assert_eq!(shapes(&s, "H"), 1);

    // O: an outer and an inner rectangle, the inner one reversed by Correct Path Direction.
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "O"}));
    drag(&mut tools, &mut s, (60.0, 0.0), (540.0, 700.0));
    drag(&mut tools, &mut s, (160.0, 100.0), (440.0, 600.0));
    run(&mut s, "path.correctPathDirection", json!({"glyph": "O"}));

    // n: stem, arch top and right stem.
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "n"}));
    drag(&mut tools, &mut s, (80.0, 0.0), (180.0, 500.0));
    drag(&mut tools, &mut s, (80.0, 400.0), (420.0, 500.0));
    drag(&mut tools, &mut s, (340.0, 0.0), (440.0, 500.0));
    run(&mut s, "path.removeOverlap", json!({"glyph": "n"}));

    let dir = std::env::temp_dir().join(format!("glyphcraft-draw-driver-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ttf = dir.join("out.ttf");
    run(&mut s, "font.compile", json!({"destination": ttf, "timestamp": 0}));
    let bytes = std::fs::read(&ttf).unwrap();
    let font = skrifa::FontRef::new(&bytes).unwrap();
    let (loca, glyf) = (font.loca(None).unwrap(), font.glyf().unwrap());
    let contours = |name: &str| {
        let gid = font.glyph_names().iter().find(|(_, n)| n.as_str() == name).map(|(g, _)| g).unwrap_or_else(|| panic!("{name} is exported"));
        match loca.get_glyf(gid, &glyf).unwrap() {
            Some(GlyfGlyph::Simple(g)) => g.end_pts_of_contours().len(),
            other => panic!("{name}: {}", other.is_some()),
        }
    };
    assert_eq!(contours("H"), 1, "the H is one outline");
    assert_eq!(contours("O"), 2, "the O has a counter");
    assert_eq!(contours("n"), 1, "the n is one outline");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cancelled_drag_leaves_the_font_pointer_equal() {
    let (mut s, mut tools) = session();
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "rectangle"}));
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    let before = Arc::clone(&s.active().unwrap().font);
    let reply = call(&mut tools, &mut s, "edit.pointer", events(&[("down", 80.0, 0.0), ("drag", 200.0, 300.0), ("drag", 300.0, 600.0)]));
    assert_eq!(reply["busy"], true);
    assert!(reply["interaction"].is_string(), "the drag holds an interaction: {reply}");
    let reply = call(&mut tools, &mut s, "edit.key", json!({"key": "Escape"}));
    assert_eq!(reply["busy"], false);
    assert_eq!(reply["interaction"], Value::Null);
    assert!(Arc::ptr_eq(&before, &s.active().unwrap().font), "the font is the one the drag began on");
}

#[test]
fn a_drag_is_one_undo_step() {
    let (mut s, mut tools) = session();
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "rectangle"}));
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    let reply = drag(&mut tools, &mut s, (80.0, 0.0), (300.0, 600.0));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert_eq!(shapes(&s, "H"), 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(shapes(&s, "H"), 0, "one undo takes the whole drag back");
}

#[test]
fn the_select_tool_selects_and_a_key_acts_on_the_selection() {
    let (mut s, mut tools) = session();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    run(&mut s, "path.addRectangle", json!({"glyph": "H", "x": 100, "y": 0, "width": 200, "height": 200}));
    // A click on the outline selects the node; Delete removes the selected points through the command's own targets.
    let reply = call(&mut tools, &mut s, "edit.pointer", events(&[("down", 100.0, 0.0), ("up", 100.0, 0.0)]));
    assert_eq!(reply["tool"], "select");
    assert_eq!(reply["selection"]["points"].as_array().map(Vec::len), Some(1), "{reply}");
    let reply = call(&mut tools, &mut s, "edit.key", json!({"key": "Delete"}));
    assert_eq!(reply["handled"], true, "{reply}");
    assert_eq!(reply["errors"], json!([]), "{reply}");
    let nodes = |s: &Session| match s.font().unwrap().glyph("H").unwrap().layers[0].shapes.first() {
        Some(Shape::Path(p)) => p.nodes.len(),
        _ => 0,
    };
    assert_eq!(nodes(&s), 3, "the selected corner is gone");
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"clear": true}));
    assert_eq!(reply["selection"], json!({}));
}

#[test]
fn unknown_tools_and_methods_are_refused() {
    let (mut s, mut tools) = session();
    let err = tools.call(&mut s, "edit.tool.select", &json!({"tool": "nope"})).unwrap().unwrap_err();
    assert!(err.contains("unknown tool"), "{err}");
    assert!(tools.call(&mut s, "edit.other", &json!({})).is_none());
    let err = tools.call(&mut s, "edit.pointer", &json!({"events": [{"kind": "tap", "x": 1, "y": 2}]})).unwrap().unwrap_err();
    assert!(err.contains("kind"), "{err}");
    let listed = tools.call(&mut s, "edit.tool.list", &json!({})).unwrap().unwrap();
    assert_eq!(listed["active"], "select");
}
