//! The selection and path focus commands of a headless session.

use glyphcraft_engine::Session;
use serde_json::{Value, json};

use crate::driver::ToolSession;

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn call(tools: &mut ToolSession, s: &mut Session, method: &str, params: Value) -> Value {
    tools.call(s, method, &params).unwrap_or_else(|| panic!("{method} is not an edit method")).unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn command(tools: &mut ToolSession, s: &mut Session, id: &str, params: Value) -> Value {
    call(tools, s, "edit.command", json!({"id": id, "params": params}))
}

fn refused(tools: &mut ToolSession, s: &mut Session, id: &str, params: Value) -> String {
    let reply = tools.call(s, "edit.command", &json!({"id": id, "params": params})).unwrap();
    reply.expect_err(id)
}

fn key(tools: &mut ToolSession, s: &mut Session, params: Value) -> Value {
    let reply = call(tools, s, "edit.key", params);
    assert_eq!(reply["errors"], json!([]), "{reply}");
    reply
}

fn click(tools: &mut ToolSession, s: &mut Session, (x, y): (f64, f64)) -> Value {
    call(tools, s, "edit.pointer", json!({"events": [{"kind": "down", "x": x, "y": y}, {"kind": "up", "x": x, "y": y}]}))
}

fn points(reply: &Value) -> Value {
    reply["selection"]["points"].clone()
}

fn count(reply: &Value, key: &str) -> usize {
    reply["selection"][key].as_array().map_or(0, Vec::len)
}

fn selection_events(s: &mut Session, since: u64) -> usize {
    s.events(since).events.into_iter().filter(|e| e["kind"] == "selection").count()
}

/// `H` with a rectangle (shape 0), a component (shape 1) and one anchor, edited.
fn session() -> (Session, ToolSession) {
    let mut s = Session::with_document();
    run(&mut s, "path.addRectangle", json!({"glyph": "H", "x": 100, "y": 0, "width": 200, "height": 200}));
    run(&mut s, "glyph.addComponent", json!({"glyph": "H", "component": "O"}));
    run(&mut s, "anchor.add", json!({"glyph": "H", "name": "top", "x": 200, "y": 700}));
    let mut tools = ToolSession::new();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    (s, tools)
}

#[test]
fn tab_walks_the_nodes_then_the_component_and_the_anchor_and_wraps() {
    let (mut s, mut tools) = session();
    command(&mut tools, &mut s, "selection.set", json!({"points": [[0, 0]]}));
    let tab = json!({"key": "Tab"});
    for node in 1..4 {
        assert_eq!(points(&key(&mut tools, &mut s, tab.clone())), json!([[0, node]]));
    }
    assert_eq!(key(&mut tools, &mut s, tab.clone())["selection"]["shapes"], json!([1]));
    assert_eq!(key(&mut tools, &mut s, tab.clone())["selection"]["anchors"], json!(["top"]));
    assert_eq!(points(&key(&mut tools, &mut s, tab.clone())), json!([[0, 0]]), "wraps");
    let back = key(&mut tools, &mut s, json!({"key": "Tab", "shift": true}));
    assert_eq!(back["selection"]["anchors"], json!(["top"]), "{back}");

    command(&mut tools, &mut s, "selection.set", json!({"points": [[0, 0], [0, 1]]}));
    let reply = call(&mut tools, &mut s, "edit.key", tab);
    assert!(reply["errors"][0].as_str().unwrap().contains("exactly one"), "{reply}");
    assert_eq!(points(&reply), json!([[0, 0], [0, 1]]), "nothing changes");
}

#[test]
#[ignore = "round 3 brings the shortcuts it asks for (e373787)"]
fn the_menu_shortcuts_select_all_in_two_stages_invert_and_deselect() {
    let (mut s, mut tools) = session();
    let all = json!({"key": "a", "cmd": true, "menuShortcuts": true});
    let since = s.events(0).last;
    let reply = key(&mut tools, &mut s, all.clone());
    assert_eq!(reply["command"], "edit.selectAll", "{reply}");
    assert_eq!((count(&reply, "points"), count(&reply, "shapes"), count(&reply, "anchors")), (4, 0, 0), "{reply}");
    assert_eq!(selection_events(&mut s, since), 1);
    let reply = key(&mut tools, &mut s, all);
    assert_eq!((count(&reply, "points"), count(&reply, "shapes"), count(&reply, "anchors")), (4, 1, 1), "{reply}");

    command(&mut tools, &mut s, "selection.set", json!({"points": [[0, 1]]}));
    let reply = key(&mut tools, &mut s, json!({"key": "i", "cmd": true, "alt": true, "shift": true, "menuShortcuts": true}));
    assert_eq!(reply["command"], "edit.invertSelection", "{reply}");
    assert_eq!(points(&reply), json!([[0, 0], [0, 2], [0, 3]]));
    assert_eq!(reply["selection"]["anchors"], json!(["top"]));

    let reply = key(&mut tools, &mut s, json!({"key": "a", "cmd": true, "alt": true, "menuShortcuts": true}));
    assert_eq!(reply["command"], "edit.deselectAll", "{reply}");
    assert!(tools.selection().is_empty());
    let since = s.events(0).last;
    command(&mut tools, &mut s, "edit.deselectAll", json!({}));
    assert_eq!(selection_events(&mut s, since), 0, "nothing changed");
}

#[test]
fn set_adds_removes_and_toggles_and_refuses_what_is_not_there() {
    let (mut s, mut tools) = session();
    let set = "selection.set";
    command(&mut tools, &mut s, set, json!({"points": [[0, 0], [0, 1]]}));
    let reply = command(&mut tools, &mut s, set, json!({"points": [[0, 1], [0, 2]], "mode": "toggle"}));
    assert_eq!(points(&reply), json!([[0, 0], [0, 2]]));
    let reply = command(&mut tools, &mut s, set, json!({"points": [[0, 3]], "mode": "add"}));
    assert_eq!(points(&reply), json!([[0, 0], [0, 2], [0, 3]]));
    let reply = command(&mut tools, &mut s, set, json!({"points": [[0, 0]], "mode": "remove"}));
    assert_eq!(points(&reply), json!([[0, 2], [0, 3]]));

    let before = tools.selection().clone();
    for (params, says) in [
        (json!({"points": [[0, 9]]}), "not in the edited layer"),
        (json!({"anchors": ["bottom"]}), "not in the edited layer"),
        (json!({"points": [[0, 0]], "mode": "xor"}), "`mode`"),
        (json!({"points": [[0, 0]], "glyph": "O"}), "not the glyph being edited"),
        (json!({"points": [[0, 0]], "layer": "nope"}), "not the layer being edited"),
    ] {
        let error = refused(&mut tools, &mut s, set, params);
        assert!(error.contains(says), "{error}");
    }
    assert_eq!(*tools.selection(), before);
    let error = refused(&mut tools, &mut s, "edit.copy", json!({}));
    assert!(error.contains("selection.set"), "lists the commands: {error}");
    let bad = tools.call(&mut s, "edit.command", &json!({"id": set, "params": [1]})).unwrap();
    assert!(bad.expect_err("params").contains("object"));
}

#[test]
fn a_region_selects_what_is_inside_turned_and_nodes_only() {
    let (mut s, mut tools) = session();
    let region = "selection.selectInRegion";
    let rect = json!([350, -50, 300, 100]);
    let reply = command(&mut tools, &mut s, region, json!({"rect": rect}));
    assert_eq!(count(&reply, "points"), 0, "{reply}");
    // Turned a quarter about (350, -50), it covers x 250..350, y -50..250.
    let reply = command(&mut tools, &mut s, region, json!({"rect": rect, "angle": 90}));
    assert_eq!(count(&reply, "points"), 2, "{reply}");

    run(&mut s, "path.addEllipse", json!({"glyph": "H", "x": 500, "y": 0, "width": 100, "height": 100}));
    let around = json!([[450, -50], [650, -50], [650, 150], [450, 150]]);
    let all = command(&mut tools, &mut s, region, json!({"polygon": around}));
    let nodes = command(&mut tools, &mut s, region, json!({"polygon": around, "nodesOnly": true}));
    assert_eq!((count(&all, "points"), count(&nodes, "points")), (12, 4));

    for params in [json!({}), json!({"rect": [0, 0, 1]}), json!({"polygon": [[0, 0], [1, 1]]}), json!({"rect": rect, "polygon": around})] {
        refused(&mut tools, &mut s, region, params);
    }
}

#[test]
fn focus_hides_the_other_path_until_the_glyph_changes() {
    let (mut s, mut tools) = session();
    run(&mut s, "path.addRectangle", json!({"glyph": "H", "x": 500, "y": 0, "width": 100, "height": 100}));
    let error = refused(&mut tools, &mut s, "path.focusOnSelectedPath", json!({}));
    assert!(error.contains("select a point"), "{error}");
    let error = refused(&mut tools, &mut s, "path.focusOnSelectedPath", json!({"shapes": [1]}));
    assert!(error.contains("not a path"), "{error}");

    command(&mut tools, &mut s, "selection.set", json!({"points": [[0, 0]]}));
    let reply = command(&mut tools, &mut s, "path.focusOnSelectedPath", json!({}));
    assert_eq!(reply["focus"], json!([0]), "{reply}");
    command(&mut tools, &mut s, "edit.deselectAll", json!({}));
    let reply = click(&mut tools, &mut s, (500.0, 0.0));
    assert_eq!(count(&reply, "points"), 0, "the other path is not hit: {reply}");
    let reply = command(&mut tools, &mut s, "edit.selectAll", json!({}));
    assert_eq!(count(&reply, "points"), 4, "{reply}");

    let reply = command(&mut tools, &mut s, "path.clearFocusOnPaths", json!({}));
    assert_eq!(reply["focus"], Value::Null);
    command(&mut tools, &mut s, "edit.deselectAll", json!({}));
    assert_eq!(count(&click(&mut tools, &mut s, (500.0, 0.0)), "points"), 1);

    command(&mut tools, &mut s, "path.focusOnSelectedPath", json!({}));
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"glyph": "O"}));
    assert_eq!(reply["focus"], Value::Null, "{reply}");
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    assert_eq!(reply["focus"], Value::Null, "{reply}");
}

#[test]
fn a_stored_selection_is_recalled_on_the_second_master() {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght"}));
    run(&mut s, "font.master.add", json!({}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (layer, x) in [(&ids[0], 0), (&ids[1], 40)] {
        run(&mut s, "path.addRectangle", json!({"glyph": "A", "layer": layer, "x": x, "y": 0, "width": 100, "height": 500}));
    }
    run(&mut s, "edit.storeSelection", json!({"glyph": "A", "name": "side", "points": [[0, 1], [0, 2]]}));
    let mut tools = ToolSession::new();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "A", "master": ids[1]}));
    let reply = command(&mut tools, &mut s, "edit.recallSelection", json!({"name": "side"}));
    assert_eq!(reply["target"]["layer"], json!(ids[1]), "{reply}");
    assert_eq!(points(&reply), json!([[0, 1], [0, 2]]));
    let error = refused(&mut tools, &mut s, "edit.recallSelection", json!({"name": "other"}));
    assert!(error.contains("other"), "{error}");
    refused(&mut tools, &mut s, "edit.recallSelection", json!({}));
    assert_eq!(tools.selection().points.len(), 2, "a refusal keeps the selection");
}

#[test]
fn the_annotation_tools_cmd_a_selects_the_annotations_alone() {
    let (mut s, mut tools) = session();
    for x in [100, 300] {
        run(&mut s, "annotation.add", json!({"glyph": "H", "type": "plus", "position": [x, 400]}));
    }
    command(&mut tools, &mut s, "selection.set", json!({"points": [[0, 0]]}));
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "annotationSelect"}));
    let reply = key(&mut tools, &mut s, json!({"key": "a", "cmd": true}));
    assert_eq!(reply["selection"]["annotations"], json!([0, 1]), "{reply}");
    assert_eq!(count(&reply, "points"), 0, "{reply}");
}
