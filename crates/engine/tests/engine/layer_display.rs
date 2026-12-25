//! `layer.display` (H.comp.2, H11.disp.1): component states, placeholders, the expanded outline of a stroked path,
//! node marks and component fills; `anchor.markCloud`; the selection frame of `selection.describe`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Glyph, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

fn display(s: &mut Session, glyph: &str) -> Value {
    s.execute("layer.display", &json!({"glyph": glyph})).unwrap_or_else(|e| panic!("layer.display {glyph}: {e}"))
}

fn state_of(r: &Value, shape: usize) -> (Value, Value) {
    let c = r["components"].as_array().unwrap().iter().find(|c| c["shape"] == shape).unwrap();
    (c["state"].clone(), c["placeholder"].clone())
}

fn rect_glyph(name: &str, w: f64) -> Glyph {
    let mut g = Glyph::new(name);
    let mut l = Layer::new("m01", 600.0);
    l.id = "m01".into();
    l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, w, 100.0)));
    g.layers.push(l);
    g
}

#[test]
fn layer_display_reports_component_states_and_placeholders() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyphs.push(rect_glyph("base", 200.0));
        let mut blank = Glyph::new("blank");
        let mut l = Layer::new("m01", 300.0);
        l.id = "m01".into();
        blank.layers.push(l);
        font.glyphs.push(blank);
        let mut loopy = Glyph::new("loopy");
        let mut l = Layer::new("m01", 300.0);
        l.id = "m01".into();
        l.shapes.push(Shape::Component(Component::new("loopy", 0.0, 0.0)));
        loopy.layers.push(l);
        font.glyphs.push(loopy);
        let mut host = Glyph::new("host");
        let mut l = Layer::new("m01", 600.0);
        l.id = "m01".into();
        for (name, x, y, alignment) in [
            ("base", 0.0, 0.0, Alignment::Forced),
            ("base", 600.0, 40.0, Alignment::Horizontal),
            ("nowhere", 0.0, 0.0, Alignment::Default),
            ("blank", 0.0, 0.0, Alignment::Default),
            ("loopy", 0.0, 0.0, Alignment::Default),
            ("base", 50.0, 20.0, Alignment::Disabled),
        ] {
            let mut c = Component::new(name, x, y);
            c.info.alignment = alignment;
            l.shapes.push(Shape::Component(c));
        }
        host.layers.push(l);
        font.glyphs.push(host);
        Ok(())
    })
    .unwrap();
    let r = display(&mut s, "host");
    assert_eq!(state_of(&r, 0).0, json!("aligned"));
    assert_eq!(state_of(&r, 1).0, json!("horizontal"));
    assert_eq!(state_of(&r, 2), (json!("placeholder"), json!("missing")));
    assert_eq!(state_of(&r, 3), (json!("placeholder"), json!("empty")));
    assert_eq!(state_of(&r, 4), (json!("placeholder"), json!("circular")));
    assert_eq!(state_of(&r, 5).0, json!("manual"));
    let missing = r["components"].as_array().unwrap().iter().find(|c| c["shape"] == 2).unwrap();
    assert_eq!(missing["box"].as_array().unwrap().len(), 4);
    assert_eq!(missing["outline"], json!(""));
}

#[test]
fn layer_display_expands_a_stroked_open_path() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyphs.push(rect_glyph("stroked", 200.0));
        Ok(())
    })
    .unwrap();
    let plain = display(&mut s, "stroked");
    assert_eq!(plain["source"], Value::Null);
    s.execute("path.setStroke", &json!({"glyph": "stroked", "shapes": [0], "width": 40})).unwrap();
    let r = display(&mut s, "stroked");
    assert!(r["source"].is_string(), "the paths as drawn stay available");
    assert_ne!(r["outline"], r["source"]);
    assert_ne!(r["outline"], plain["outline"]);
    assert!(r["lines"].as_array().is_some_and(|l| !l.is_empty()));
}

fn line(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::Line)
}

#[test]
fn layer_display_marks_duplicate_nodes_metric_nodes_and_path_ends() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyphs.push(rect_glyph("probe", 100.0));
        Ok(())
    })
    .unwrap();
    // A line the glyph shows above the baseline, to put a node on.
    let plain = display(&mut s, "probe");
    let y = plain["lines"].as_array().unwrap().iter().filter_map(|l| l["y"].as_f64()).find(|y| *y > 0.0).unwrap();
    s.edit("paths", |font| {
        let mut g = font.glyph_mut("probe").unwrap();
        let l = &mut g.layers[0];
        l.shapes.clear();
        l.shapes.push(Shape::Path(Path::new(true, vec![line(0.0, 0.0), line(0.0, 0.0), line(100.0, 0.0), line(100.0, y)])));
        l.shapes.push(Shape::Path(Path::new(false, vec![line(200.0, 10.0), line(300.0, 10.0)])));
        Ok(())
    })
    .unwrap();
    let r = s.execute("layer.display", &json!({"glyph": "probe", "nodeMarks": true})).unwrap();
    let m = &r["nodeMarks"];
    assert_eq!(m["duplicates"], json!([[0, 0]]));
    let on = m["onMetric"].as_array().unwrap();
    assert!(on.contains(&json!({"node": [0, 3], "kind": "line"})), "{on:?}");
    assert_eq!(m["startNodes"][0]["node"], json!([0, 0]));
    assert_eq!(m["startNodes"][0]["dir"], json!([1.0, 0.0]), "the start skips the duplicate node to find a direction");
    let ends = m["openEnds"].as_array().unwrap();
    assert_eq!(ends.len(), 2);
    assert_eq!(ends[0], json!({"node": [1, 0], "dir": [1.0, 0.0], "start": true}));
    assert_eq!(ends[1], json!({"node": [1, 1], "dir": [1.0, 0.0], "start": false}));
    s.execute("view.showNodes", &json!({"on": false})).unwrap();
    assert_eq!(display(&mut s, "probe")["nodeMarks"], Value::Null, "no node marks while Show Nodes is off");
}

#[test]
fn layer_display_fills_components_unless_text_mode_or_background() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyphs.push(rect_glyph("base", 200.0));
        let mut host = Glyph::new("host");
        let mut l = Layer::new("m01", 600.0);
        l.id = "m01".into();
        l.shapes.push(Shape::Component(Component::new("base", 0.0, 0.0)));
        host.layers.push(l);
        font.glyphs.push(host);
        Ok(())
    })
    .unwrap();
    let r = display(&mut s, "host");
    assert_eq!(r["fillComponents"], json!(true));
    assert_eq!(r["components"][0]["filled"], json!(true));
    let r = s.execute("layer.display", &json!({"glyph": "host", "textMode": true})).unwrap();
    assert_eq!(r["fillComponents"], json!(false));
    assert_eq!(r["components"][0]["filled"], json!(false));
}

#[test]
fn mark_cloud_lists_the_marks_that_attach_at_top() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut mark = Glyph::new("acutecomb");
        let mut l = Layer::new("m01", 0.0);
        l.id = "m01".into();
        l.shapes.push(Shape::Path(Path::rect(50.0, 500.0, 150.0, 600.0)));
        l.anchors.push(Anchor::new("_top", 100.0, 500.0));
        mark.layers.push(l);
        font.glyphs.push(mark);
        let mut a = font.glyph_mut("a").unwrap();
        a.layers[0].anchors.push(Anchor::new("top", 250.0, 700.0));
        Ok(())
    })
    .unwrap();
    let r = s.execute("anchor.markCloud", &json!({"glyph": "a", "anchors": ["top"], "text": [{"glyph": "a"}, {"glyph": "b"}]})).unwrap();
    let parts = r["parts"].as_array().unwrap();
    let edited = parts.iter().find(|p| p["item"].is_null()).unwrap();
    assert_eq!(edited["anchor"], json!("top"));
    assert_eq!(edited["at"], json!([250.0, 700.0]));
    assert!(edited["marks"].as_array().unwrap().contains(&json!({"glyph": "acutecomb", "dx": -100.0, "dy": -500.0})), "{edited}");
    assert!(parts.iter().any(|p| p["item"] == json!(0)), "the other `a` of the text shows the cloud too");
    assert!(!parts.iter().any(|p| p["item"] == json!(1)), "`b` has no `top` anchor");
}

#[test]
fn selection_describe_frame_shows_the_box_for_two_items_with_the_select_tool() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.glyphs.push(rect_glyph("probe", 100.0));
        Ok(())
    })
    .unwrap();
    let r = s.execute("selection.describe", &json!({"glyph": "probe", "points": [[0, 0], [0, 2]]})).unwrap();
    assert_eq!(r["frame"]["show"], json!(true));
    assert_eq!(r["frame"]["knobs"], json!(true));
    assert_eq!(r["frame"]["box"], json!([0.0, 0.0, 100.0, 100.0]));
    let one = s.execute("selection.describe", &json!({"glyph": "probe", "points": [[0, 0]]})).unwrap();
    assert_eq!(one["frame"]["show"], json!(false), "one node shows no box");
    let rotate = s.execute("selection.describe", &json!({"glyph": "probe", "points": [[0, 0], [0, 2]], "frame": {"tool": "rotate"}})).unwrap();
    assert_eq!(rotate["frame"]["show"], json!(false));
    assert_eq!(rotate["frame"]["origin"], json!({"at": [50.0, 50.0], "active": true}));
    let mut origin = |tool: &str, origin: Value| {
        let params = json!({"glyph": "probe", "points": [[0, 0], [0, 2]], "frame": {"tool": tool, "origin": origin}});
        s.execute("selection.describe", &params).map(|r| r["frame"]["origin"].clone())
    };
    let corner = json!({"mode": "box", "boxPoint": "bottomLeft"});
    assert_eq!(origin("scale", corner.clone()).unwrap(), json!({"at": [0.0, 0.0], "active": true}));
    assert_eq!(origin("select", corner).unwrap(), Value::Null);
    let placed = json!({"mode": "reference", "point": [7, 9]});
    assert_eq!(origin("scale", placed.clone()).unwrap(), json!({"at": [7.0, 9.0], "active": true}));
    assert_eq!(origin("select", placed).unwrap(), json!({"at": [7.0, 9.0], "active": false}));
    assert!(origin("scale", json!({"mode": "box", "boxPoint": "middle"})).is_err());
}

/// The ring stands where the command turns, also with what the two could measure in different ways: a locked component, a path of one
/// node, and a component whose turned curves reach less far than their handles.
#[test]
fn the_origin_of_the_frame_is_the_point_the_command_goes_about() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut probe = rect_glyph("probe", 100.0);
        let shapes = &mut probe.layers[0].shapes;
        let mut stray = Path::rect(20.0, 20.0, 30.0, 30.0);
        stray.nodes.truncate(1);
        stray.closed = false;
        *shapes = vec![Shape::Path(Path::rect(100.0, 100.0, 300.0, 300.0)), Shape::Path(stray)];
        let mut locked = Component::new("part", 900.0, 0.0);
        locked.info.locked = true;
        shapes.push(Shape::Component(locked));
        font.glyphs.push(probe);
        font.glyphs.push(rect_glyph("part", 100.0));
        font.glyphs.push(rect_glyph("round", 100.0));
        let mut host = rect_glyph("host", 100.0);
        let mut round = Component::new("round", 0.0, 0.0);
        round.info.alignment = Alignment::Disabled;
        host.layers[0].shapes = vec![Shape::Component(round)];
        font.glyphs.push(host);
        Ok(())
    })
    .unwrap();
    s.execute("path.addEllipse", &json!({"glyph": "round", "layer": "m01", "x": 200, "y": 0, "width": 200, "height": 200})).unwrap();
    s.execute("edit.delete", &json!({"glyph": "round", "layer": "m01", "shapes": [0]})).unwrap();
    s.execute("transform.rotateCounterclockwise", &json!({"glyph": "host", "layer": "m01", "angle": 45})).unwrap();
    let corner = json!({"mode": "box", "boxPoint": "bottomLeft"});
    let ring = |s: &mut Session, glyph: &str| {
        let params = json!({"glyph": glyph, "layer": "m01", "frame": {"tool": "rotate", "origin": corner}});
        let at = s.execute("selection.describe", &params).unwrap()["frame"]["origin"]["at"].clone();
        (at[0].as_f64().unwrap(), at[1].as_f64().unwrap())
    };
    let probe = ring(&mut s, "probe");
    assert_eq!(probe, (20.0, 20.0));
    // A component keeps fractions: half as large about its corner, the corner stays.
    let before = ring(&mut s, "host");
    s.execute("transform.scale", &json!({"glyph": "host", "layer": "m01", "x": 50, "y": 50, "origin": corner})).unwrap();
    let after = ring(&mut s, "host");
    assert!((before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3, "{before:?} {after:?}");
}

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
