//! Smart handles in the headless Select tool (`smart.handlesFromPropertyAnchors`).

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Glyph, Layer, Path, Shape};
use serde_json::{Value, json};

use crate::driver::ToolSession;

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn call(tools: &mut ToolSession, s: &mut Session, method: &str, params: Value) -> Value {
    tools.call(s, method, &params).unwrap_or_else(|| panic!("{method} is not an edit method")).unwrap_or_else(|e| panic!("{method}: {e}"))
}

/// `_part.bar`, a smart glyph with a Width property from 200 to 600 and a handle anchor `Width` (at x = width, y = 50),
/// and `A` holding a component of it at (10, 0) as shape 0, so the handle moves along y = 50 as the width goes from 200 to 600.
fn session() -> (Session, ToolSession) {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut part = Glyph::new("_part.bar");
        for (id, name, width) in [("m01", None, 200.0), ("wide", Some("Wide"), 600.0)] {
            let mut l = Layer::new("m01", 600.0);
            l.id = id.into();
            l.info.name = name.map(str::to_string);
            l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, width, 100.0)));
            l.anchors.push(Anchor::new("Width", width, 50.0));
            part.layers.push(l);
        }
        font.glyphs.push(part);
        font.glyph_mut("A")?.layer_mut("m01").unwrap().shapes.push(Shape::Component(Component::new("_part.bar", 10.0, 0.0)));
        Ok(())
    })
    .unwrap();
    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Width", "min": 200, "max": 600}));
    run(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "m01", "property": "Width", "pole": "min"}));
    run(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "Wide", "property": "Width", "pole": "max"}));
    let mut tools = ToolSession::new();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "A", "selection": {"shapes": [0]}}));
    (s, tools)
}

fn width_value(s: &mut Session) -> Option<f64> {
    run(s, "smart.describe", json!({"glyph": "A", "shapes": [0]}))["rows"][0]["value"].as_f64()
}

/// Where `smart.describe` puts the handle of shape 0.
fn handle_at(s: &mut Session) -> (f64, f64) {
    let at = run(s, "smart.describe", json!({"glyph": "A", "shapes": [0]}))["handles"][0]["at"].clone();
    (at["x"].as_f64().unwrap(), at["y"].as_f64().unwrap())
}

/// Drags from `(x, y)` to `by` font units further along x.
fn drag_from(tools: &mut ToolSession, s: &mut Session, (x, y): (f64, f64), by: f64) -> Value {
    let events = [("down", x), ("drag", x + by / 2.0), ("drag", x + by), ("up", x + by)];
    let events: Vec<Value> = events.iter().map(|(kind, x)| json!({"kind": kind, "x": x, "y": y})).collect();
    call(tools, s, "edit.pointer", json!({"events": events}))
}

#[test]
fn dragging_a_smart_handle_sets_the_property_in_one_undo_step() {
    let (mut s, mut tools) = session();
    let before = width_value(&mut s);
    let at = handle_at(&mut s);
    let reply = drag_from(&mut tools, &mut s, at, 200.0);
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert_eq!(width_value(&mut s), Some(400.0));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(width_value(&mut s), before, "one undo takes the whole drag back");
}

#[test]
fn a_locked_component_offers_no_handle() {
    let (mut s, mut tools) = session();
    let at = handle_at(&mut s);
    s.edit("lock", |font| {
        if let Some(Shape::Component(c)) = font.glyph_mut("A")?.layer_mut("m01").unwrap().shapes.get_mut(0) {
            c.info.locked = true;
        }
        Ok(())
    })
    .unwrap();
    call(&mut tools, &mut s, "edit.selection", json!({"selection": {"shapes": [0]}}));
    let before = width_value(&mut s);
    drag_from(&mut tools, &mut s, at, 200.0);
    assert_eq!(width_value(&mut s), before);
}

#[test]
fn a_click_near_a_smart_handle_changes_nothing() {
    let (mut s, mut tools) = session();
    let before = width_value(&mut s);
    let (x, y) = handle_at(&mut s);
    let events: Vec<Value> =
        [("down", x + 4.0), ("drag", x + 5.0), ("up", x + 5.0)].iter().map(|(k, x)| json!({"kind": k, "x": x, "y": y})).collect();
    let reply = call(&mut tools, &mut s, "edit.pointer", json!({"events": events}));
    assert_eq!(reply["interaction"], Value::Null);
    assert_eq!(width_value(&mut s), before, "the pointer did not move past the drag threshold");
}
