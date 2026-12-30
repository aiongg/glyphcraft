use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Node, NodeKind, Path, Shape};
use serde_json::{Value, json};
use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::Glyph as GlyfGlyph;

use crate::driver::ToolSession;
use crate::marks::ImageSizes;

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
fn a_contour_left_open_is_added_to_the_glyph_it_was_drawn_in() {
    for tool in ["rapid", "spiro"] {
        let (mut s, mut tools) = session();
        call(&mut tools, &mut s, "edit.tool.select", json!({"tool": tool}));
        call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
        for (x, y) in [(80.0, 0.0), (300.0, 500.0), (500.0, 100.0)] {
            call(&mut tools, &mut s, "edit.pointer", events(&[("down", x, y), ("up", x, y)]));
        }
        assert_eq!(shapes(&s, "H"), 0, "{tool}");
        call(&mut tools, &mut s, "edit.selection", json!({"glyph": "O"}));
        assert_eq!((shapes(&s, "H"), shapes(&s, "O")), (1, 0), "{tool}");
    }
}

#[test]
fn a_contour_left_open_is_not_added_to_another_font() {
    let (mut s, mut tools) = session();
    run(&mut s, "file.new", json!({}));
    run(&mut s, "glyph.addGlyphs", json!({"text": "H O n"}));
    run(&mut s, "document.activate", json!({"index": 0}));
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "rapid"}));
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    for (x, y) in [(80.0, 0.0), (300.0, 500.0), (500.0, 100.0)] {
        call(&mut tools, &mut s, "edit.pointer", events(&[("down", x, y), ("up", x, y)]));
    }
    // The other font shows the same glyph and layer, so only the document tells the two apart.
    run(&mut s, "document.activate", json!({"index": 1}));
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "O"}));
    assert_eq!((shapes(&s, "H"), shapes(&s, "O")), (0, 0));
    run(&mut s, "document.activate", json!({"index": 0}));
    assert_eq!(shapes(&s, "H"), 0);
}

#[test]
fn the_selection_is_emptied_when_another_font_shows() {
    let (mut s, mut tools) = session();
    run(&mut s, "file.new", json!({}));
    run(&mut s, "glyph.addGlyphs", json!({"text": "H O n"}));
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "rectangle"}));
    let layer = |s: &Session| s.font().unwrap().glyph("H").unwrap().layers[0].id.clone();
    // Both fonts get a path in H, so that the numbers of a node in one name a node in the other too.
    let mut layers = Vec::new();
    for index in [1, 0] {
        run(&mut s, "document.activate", json!({"index": index}));
        call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
        drag(&mut tools, &mut s, (80.0, 0.0), (180.0, 700.0));
        assert_eq!(shapes(&s, "H"), 1);
        layers.push(layer(&s));
    }
    assert_eq!(layers[0], layers[1], "only the document tells the two apart");
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"selection": {"points": [[0, 0]]}}));
    assert_eq!(reply["selection"]["points"].as_array().map(Vec::len), Some(1), "{reply}");
    run(&mut s, "document.activate", json!({"index": 1}));
    let reply = call(&mut tools, &mut s, "edit.selection", json!({}));
    assert_eq!(reply["selection"], json!({}), "{reply}");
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
fn a_double_click_on_a_guide_selects_it_and_leaves_nothing_open() {
    let (mut s, mut tools) = session();
    run(&mut s, "guide.add", json!({"glyph": "H", "x": 50, "y": 0, "angle": 90}));
    let master = s.font().unwrap().masters[0].id.clone();
    run(&mut s, "guide.addGlobal", json!({"master": master, "x": 0, "y": 433, "angle": 0}));
    let before = Arc::clone(&s.active().unwrap().font);
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    for (scope, x, y) in [("local", 50.0, 400.0), ("global", 300.0, 433.0)] {
        let twice = [("down", x, y), ("up", x, y), ("down", x, y), ("up", x, y), ("doubleclick", x, y)];
        let reply = call(&mut tools, &mut s, "edit.pointer", events(&twice));
        assert_eq!((&reply["errors"], &reply["dialog"]), (&json!([]), &Value::Null), "{reply}");
        assert_eq!(reply["selection"], json!({"guides": [{"scope": scope, "index": 0}]}), "{reply}");
        assert!(s.dialog_state().is_none() && s.interaction().is_none(), "{scope}: something is left open");
        assert!(Arc::ptr_eq(&before, &s.active().unwrap().font), "{scope}: the font changed");
    }
}

/// The first path of H: whether it is closed, and its nodes' places.
fn first_path(s: &Session) -> (bool, Vec<(f64, f64)>) {
    let font = s.font().unwrap();
    let Shape::Path(p) = &font.glyph("H").unwrap().layers[0].shapes[0] else { panic!("no path") };
    (p.closed, p.nodes.iter().map(|n| (n.x, n.y)).collect())
}

#[test]
fn the_erase_tool_takes_away_what_it_covers() {
    let (mut s, mut tools) = session();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    run(&mut s, "path.addRectangle", json!({"glyph": "H", "x": 100, "y": 0, "width": 200, "height": 300}));
    let square = first_path(&s);
    assert_eq!(call(&mut tools, &mut s, "edit.key", json!({"key": "e"}))["tool"], "erase");
    assert_eq!(call(&mut tools, &mut s, "edit.key", json!({"key": "e", "mods": ["shift"]}))["tool"], "knife");
    assert_eq!(call(&mut tools, &mut s, "edit.key", json!({"key": "e", "mods": ["shift"]}))["tool"], "erase");
    let drag = |tools: &mut ToolSession, s: &mut Session, from: (f64, f64), to: (f64, f64)| {
        let events = [("down", from), ("drag", to), ("up", to)].map(|(kind, (x, y))| json!({"kind": kind, "x": x, "y": y}));
        let reply = call(tools, s, "edit.pointer", json!({"events": events}));
        assert_eq!((&reply["errors"], &reply["selection"], &reply["busy"]), (&json!([]), &json!({}), &json!(false)), "{reply}");
    };
    let count = |s: &Session| s.font().unwrap().glyph("H").unwrap().layers[0].shapes.len();
    let alone = count(&s);

    // Across the middle: a part below and one above, and one undo brings the square back.
    drag(&mut tools, &mut s, (50.0, 150.0), (350.0, 150.0));
    assert_eq!(count(&s), alone + 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((count(&s), first_path(&s)), (alone, square.clone()));

    // A locked path stays as it is.
    run(&mut s, "path.lockPath", json!({"glyph": "H", "shapes": [0]}));
    drag(&mut tools, &mut s, (50.0, 150.0), (350.0, 150.0));
    assert_eq!(first_path(&s), square);
}

#[test]
fn lock_outline_refuses_the_erase_tool() {
    let (mut s, mut tools) = lock_session();
    let (before, at) = (first_path(&s), first_node(&s));
    call(&mut tools, &mut s, "edit.selection", json!({"options": {"lockOutline": true}}));
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "erase"}));
    let reply = call(&mut tools, &mut s, "edit.pointer", events(&[("down", at.0, at.1), ("up", at.0, at.1)]));
    assert!(reply["errors"].to_string().contains("Lock Outline"), "{reply}");
    assert_eq!(first_path(&s), before);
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

fn node_count(s: &Session, glyph: &str) -> usize {
    let font = s.font().unwrap();
    font.glyph(glyph).unwrap().layers[0].shapes.iter().map(|sh| if let Shape::Path(p) = sh { p.nodes.len() } else { 0 }).sum()
}

/// Draws a rectangle on H and returns its first corner as `(x, y)`.
fn lock_session() -> (Session, ToolSession) {
    let (mut s, mut tools) = session();
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "rectangle"}));
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    drag(&mut tools, &mut s, (100.0, 0.0), (300.0, 600.0));
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "select"}));
    (s, tools)
}

fn first_node(s: &Session) -> (f64, f64) {
    let font = s.font().unwrap();
    let Shape::Path(p) = &font.glyph("H").unwrap().layers[0].shapes[0] else { panic!("no path") };
    (p.nodes[0].x, p.nodes[0].y)
}

#[test]
fn lock_outline_drops_a_node_drag_and_says_why_but_commands_still_edit() {
    let (mut s, mut tools) = lock_session();
    let at = first_node(&s);
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"options": {"lockOutline": true}}));
    assert_eq!(reply["options"]["lockOutline"], true, "{reply}");
    let reply = drag(&mut tools, &mut s, at, (at.0 - 50.0, at.1 - 50.0));
    assert_eq!(first_node(&s), at, "the node stays");
    let errors = reply["errors"].to_string();
    assert!(errors.contains("Lock Outline"), "{errors}");

    run(&mut s, "path.reverseContours", json!({"glyph": "H"}));
    assert_eq!(node_count(&s, "H"), 4);
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"options": {"lockOutline": false}}));
    assert_eq!(reply["options"]["lockOutline"], false);
    let at = first_node(&s);
    drag(&mut tools, &mut s, at, (at.0 - 50.0, at.1 - 50.0));
    assert_ne!(first_node(&s), at, "unlocked, the drag moves the node");
}

#[test]
fn the_instructors_direction_is_the_sessions_until_given_here() {
    let (mut s, mut tools) = session();
    run(&mut s, "hint.tt.toggleDirection", json!({}));
    let read = |tools: &mut ToolSession, s: &mut Session, params: Value| call(tools, s, "edit.selection", params)["options"]["ttDirection"].clone();
    assert_eq!(read(&mut tools, &mut s, json!({})), "horizontal");
    assert_eq!(read(&mut tools, &mut s, json!({"options": {"ttDirection": "vertical"}})), "vertical");
    assert_eq!(read(&mut tools, &mut s, json!({})), "vertical", "its own, not the session's");
    assert_eq!(read(&mut tools, &mut s, json!({"options": {"ttDirection": null}})), "horizontal");
}

#[test]
fn the_reference_point_is_one_value_with_the_sessions() {
    let (mut s, mut tools) = session();
    let read = |tools: &mut ToolSession, s: &mut Session, params: Value| call(tools, s, "edit.selection", params)["options"]["reference"].clone();
    run(&mut s, "transform.setOrigin", json!({"point": [5, 6]}));
    assert_eq!(read(&mut tools, &mut s, json!({})), json!([5.0, 6.0]));
    assert_eq!(read(&mut tools, &mut s, json!({"options": {"reference": [10, 20]}})), json!([10.0, 20.0]));
    let settings = |s: &mut Session| s.query("transform.getSettings", &json!({})).unwrap()["origin"]["point"].clone();
    assert_eq!(settings(&mut s), json!([10.0, 20.0]));
    assert_eq!(read(&mut tools, &mut s, json!({"options": {"reference": null}})), Value::Null);
    assert_eq!(settings(&mut s), Value::Null);
}

#[test]
fn options_are_checked_whole_and_read_back() {
    let (mut s, mut tools) = session();
    let reply =
        call(&mut tools, &mut s, "edit.selection", json!({"options": {"tunniLines": true, "reference": [10, 20], "ttDirection": "horizontal"}}));
    assert_eq!(
        reply["options"],
        json!({"lockOutline": false, "tunniLines": true, "boundingBox": false, "reference": [10.0, 20.0], "ttDirection": "horizontal", "showHints": false, "hoiAxis": null,
            "suggest": {"handles": false, "lines": false, "distance": false, "stems": false}, "showImage": true, "masterCompatibility": false, "slide": false})
    );
    for bad in [json!({"tunniLines": 1}), json!({"reference": [1]}), json!({"ttDirection": "diagonal"}), json!({"lockOutline": true, "nope": 1})] {
        let err = tools.call(&mut s, "edit.selection", &json!({"options": bad})).unwrap().unwrap_err();
        assert!(err.contains("options"), "{err}");
    }
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"options": {"reference": null}}));
    assert_eq!(reply["options"]["reference"], Value::Null);
    assert_eq!(reply["options"]["tunniLines"], true, "a refused request changed nothing");
    assert_eq!(reply["options"]["lockOutline"], false);
}

/// An open curve on H from (0, 0) to (400, 0) whose handles (100, 200) and (300, 200) meet at the Tunni point (200, 400).
fn curve_session() -> (Session, ToolSession) {
    let (mut s, tools) = session();
    s.edit("curve", |font| {
        let nodes =
            [(0.0, 0.0, NodeKind::Line), (100.0, 200.0, NodeKind::OffCurve), (300.0, 200.0, NodeKind::OffCurve), (400.0, 0.0, NodeKind::Curve)];
        let path = Path::new(false, nodes.iter().map(|&(x, y, kind)| Node::new(x, y, kind)).collect());
        font.glyph_mut("H")?.layer_mut("m01").unwrap().shapes.push(Shape::Path(path));
        Ok(())
    })
    .unwrap();
    (s, tools)
}

fn handle_heights(s: &Session) -> (f64, f64) {
    let font = s.font().unwrap();
    let Shape::Path(p) = &font.glyph("H").unwrap().layers[0].shapes[0] else { panic!("no path") };
    (p.nodes[1].y, p.nodes[2].y)
}

#[test]
fn a_tunni_line_drag_acts_only_with_tunni_lines_on() {
    let (mut s, mut tools) = curve_session();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    assert_eq!(handle_heights(&s), (200.0, 200.0));
    drag(&mut tools, &mut s, (200.0, 200.0), (200.0, 260.0));
    assert_eq!(handle_heights(&s), (200.0, 200.0), "Tunni lines are off: the press hits nothing");
    call(&mut tools, &mut s, "edit.selection", json!({"options": {"tunniLines": true}}));
    let reply = drag(&mut tools, &mut s, (200.0, 200.0), (200.0, 260.0));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert_ne!(handle_heights(&s), (200.0, 200.0), "the Tunni line drag moved the handles");
}

fn first_hint_origin(s: &mut Session) -> f64 {
    run(s, "hint.ps.listHints", json!({"glyph": "H"}))["hints"][0]["origin"].as_f64().unwrap()
}

/// With `showHints`, a drag from a hint's marker (18 points left of the glyph's origin) moves the hint in one undo step;
/// without it the press hits nothing.
#[test]
fn a_ps_hint_mark_drags_only_with_show_hints_on() {
    let (mut s, mut tools) = session();
    run(&mut s, "hint.ps.addHorizontalHint", json!({"glyph": "H", "origin": 100, "size": 50}));
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    drag(&mut tools, &mut s, (-18.0, 100.0), (-18.0, 130.0));
    assert_eq!(first_hint_origin(&mut s), 100.0, "Show Hints is off");
    call(&mut tools, &mut s, "edit.selection", json!({"options": {"showHints": true}}));
    let reply = drag(&mut tools, &mut s, (-18.0, 100.0), (-18.0, 130.0));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert_eq!(first_hint_origin(&mut s), 130.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(first_hint_origin(&mut s), 100.0, "one undo takes the whole drag back");
}

/// Masters at weight 400 and 700; glyph `A` a rectangle that moves and widens from the first to the second.
fn two_masters() -> (Session, ToolSession) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght", "value": 0}));
    run(&mut s, "font.master.add", json!({}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": {"wght": 400}}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": {"wght": 700}}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (layer, x, width) in [(&ids[0], 0, 100), (&ids[1], 40, 300)] {
        run(&mut s, "path.addRectangle", json!({"glyph": "A", "layer": layer, "x": x, "y": 0, "width": width, "height": 500}));
    }
    (s, ToolSession::new())
}

/// A click on the knob in the middle of a linear node's path picks it, as the window's right click does; a click
/// elsewhere leaves the picks empty.
#[test]
fn the_interpolation_tool_picks_a_knob() {
    let (mut s, mut tools) = two_masters();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "A"}));
    let reply = call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "higherOrderInterpolation"}));
    assert_eq!(reply["hoiPicks"], json!([]));
    let (lower, upper) = {
        let font = s.font().unwrap();
        let node = |m: usize| {
            let Shape::Path(p) = &font.glyph("A").unwrap().layer(&font.masters[m].id).unwrap().shapes[0] else { panic!("no path") };
            (p.nodes[1].x, p.nodes[1].y)
        };
        (node(0), node(1))
    };
    let mid = ((lower.0 + upper.0) / 2.0, (lower.1 + upper.1) / 2.0);
    let click =
        |tools: &mut ToolSession, s: &mut Session, (x, y): (f64, f64)| call(tools, s, "edit.pointer", events(&[("down", x, y), ("up", x, y)]));
    let reply = click(&mut tools, &mut s, (mid.0 + 300.0, mid.1 + 300.0));
    assert_eq!(reply["hoiPicks"], json!([]), "{reply}");
    let reply = click(&mut tools, &mut s, mid);
    let picks = reply["hoiPicks"].as_array().unwrap();
    assert_eq!(picks.len(), 1, "{reply}");
    assert_eq!((picks[0]["shape"].clone(), picks[0]["node"].clone()), (json!(0), json!(1)));
}

/// Glyph A, a 100-unit square, in a font whose master declares a vertical stem of 80.
fn stem_session() -> (Session, ToolSession) {
    use glyphcraft_engine::model::StemDef;
    let mut s = Session::with_document();
    run(&mut s, "glyph.addGlyphs", json!({"text": "A"}));
    s.edit("stem", |font| {
        font.stems.edit().push(StemDef { name: "lc".into(), ..Default::default() });
        let id = font.stems.last().unwrap().id;
        let master = std::sync::Arc::make_mut(&mut font.masters).first_mut().unwrap();
        master.stem_values.set(id, 80.0);
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 0, "y": 0, "width": 100, "height": 100}));
    let mut tools = ToolSession::new();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "A"}));
    (s, tools)
}

fn right_edge(s: &Session) -> f64 {
    let font = s.font().unwrap();
    let Shape::Path(p) = &font.glyph("A").unwrap().layers[0].shapes[0] else { panic!("no path") };
    p.nodes.iter().map(|n| n.x).fold(f64::MIN, f64::max)
}

#[test]
fn suggest_stems_snaps_a_dragged_edge_to_a_declared_stem_only_when_on() {
    let (mut s, mut tools) = stem_session();
    // A straight line is clicked before it moves: a drag on an unselected one draws a frame.
    call(&mut tools, &mut s, "edit.pointer", events(&[("down", 100.0, 50.0), ("up", 100.0, 50.0)]));
    drag(&mut tools, &mut s, (100.0, 50.0), (82.0, 50.0));
    assert_eq!(right_edge(&s), 82.0, "suggestions start off");
    drag(&mut tools, &mut s, (82.0, 50.0), (100.0, 50.0));
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"options": {"suggest": {"stems": true}}}));
    assert_eq!(reply["options"]["suggest"], json!({"handles": false, "lines": false, "distance": false, "stems": true}));
    drag(&mut tools, &mut s, (100.0, 50.0), (82.0, 50.0));
    assert_eq!(right_edge(&s), 80.0, "snapped to the stem width from the left edge");
    call(&mut tools, &mut s, "edit.selection", json!({"options": {"suggest": {"stems": false}}}));
    drag(&mut tools, &mut s, (80.0, 50.0), (62.0, 50.0));
    assert_eq!(right_edge(&s), 62.0);
    for bad in [json!({"suggest": {"nope": true}}), json!({"suggest": {"stems": 1}}), json!({"suggest": true})] {
        let err = tools.call(&mut s, "edit.selection", &json!({"options": bad})).unwrap().unwrap_err();
        assert!(err.contains("options.suggest"), "{err}");
    }
}

/// The entries of `kind` the session's event log recorded after sequence number `since`.
fn host_events(s: &mut Session, since: u64, kind: &str) -> Vec<Value> {
    s.events(since).events.into_iter().filter(|e| e["kind"] == kind).collect()
}

#[test]
fn a_marquee_over_two_nodes_records_one_selection_event() {
    let (mut s, mut tools) = session();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    run(&mut s, "path.addRectangle", json!({"glyph": "H", "x": 100, "y": 0, "width": 200, "height": 200}));
    let since = s.events(0).last;
    // From empty space below the outline over the two bottom corners.
    drag(&mut tools, &mut s, (50.0, -50.0), (350.0, 100.0));
    let found = host_events(&mut s, since, "selection");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["nodes"], 2, "{found:?}");
    assert_eq!(found[0]["glyph"], "H");
    assert_eq!(found[0]["total"], 2);
    // The same selection again changes nothing.
    let since = s.events(0).last;
    let selection = tools.selection().clone();
    tools.set_selection(&mut s, selection);
    assert!(host_events(&mut s, since, "selection").is_empty());
    // Another glyph and its selection in one request: one event, with the selection at the end of it.
    run(&mut s, "path.addRectangle", json!({"glyph": "I", "x": 0, "y": 0, "width": 100, "height": 100}));
    let since = s.events(0).last;
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "I", "selection": {"points": [[0, 0]]}}));
    let found = host_events(&mut s, since, "selection");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((&found[0]["glyph"], &found[0]["nodes"]), (&json!("I"), &json!(1)), "{found:?}");
}

#[test]
fn selecting_the_same_tool_twice_records_one_tool_event() {
    let (mut s, mut tools) = session();
    let since = s.events(0).last;
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "rectangle"}));
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "rectangle"}));
    let found = host_events(&mut s, since, "tool");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["tool"], "rectangle");
    assert_eq!(found[0]["previous"], "select");
}

#[test]
fn edit_key_runs_a_menu_shortcut_on_the_edited_glyph_only_when_asked() {
    let (mut s, mut tools) = session();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "O"}));
    run(&mut s, "path.addRectangle", json!({"glyph": "O", "x": 60, "y": 0, "width": 480, "height": 700}));
    run(&mut s, "path.addRectangle", json!({"glyph": "O", "x": 160, "y": 100, "width": 280, "height": 500}));
    let outline = |s: &Session| s.font().unwrap().glyph("O").unwrap().layers[0].shapes.clone();
    let before = outline(&s);
    // Correct Path Direction's built-in shortcut.
    let chord = json!({"key": "r", "cmd": true, "shift": true});
    let reply = call(&mut tools, &mut s, "edit.key", chord.clone());
    assert_eq!(reply["command"], Value::Null, "{reply}");
    assert_eq!(outline(&s), before, "without menuShortcuts nothing runs");
    let mut asked = chord;
    asked["menuShortcuts"] = json!(true);
    let reply = call(&mut tools, &mut s, "edit.key", asked);
    assert_eq!(reply["command"], "path.correctPathDirection", "{reply}");
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert_ne!(outline(&s), before, "the counter turns");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(outline(&s), before, "one undo takes it back");
}

/// A click with the Select tool at `at`, with the canvas at `scale` screen points per font unit.
fn click_at_scale(tools: &mut ToolSession, s: &mut Session, at: (f64, f64), scale: f64) -> Value {
    let mut params = events(&[("down", at.0, at.1), ("up", at.0, at.1)]);
    params["view"] = json!({"scale": scale});
    call(tools, s, "edit.pointer", params)
}

#[test]
fn the_hit_tolerance_is_six_screen_points_at_the_views_scale() {
    let (mut s, mut tools) = lock_session();
    let (x, y) = first_node(&s);
    // About 10 font units from the corner, outside the rectangle: 40 points zoomed in, 2.5 zoomed out.
    let near = (x - 7.0, y - 7.0);
    let reply = click_at_scale(&mut tools, &mut s, near, 4.0);
    assert_eq!(reply["view"]["scale"], 4.0, "{reply}");
    assert_eq!(reply["selection"]["points"].as_array().map(Vec::len).unwrap_or(0), 0, "zoomed in, the click misses: {reply}");
    let reply = click_at_scale(&mut tools, &mut s, near, 0.25);
    assert_eq!(reply["selection"]["points"].as_array().map(Vec::len), Some(1), "zoomed out, the click takes the corner: {reply}");
    // The view stays for the next request.
    let reply = call(&mut tools, &mut s, "edit.selection", json!({}));
    assert_eq!(reply["view"]["scale"], 0.25);
    for bad in [json!({"scale": 0}), json!({"scale": "big"}), json!({"origin": [1]}), json!({"size": [0, 10]}), json!({"zoom": 2})] {
        let err = tools.call(&mut s, "edit.selection", &json!({"view": bad})).unwrap().unwrap_err();
        assert!(err.contains("view"), "{err}");
    }
    assert_eq!(tools.view().scale, 0.25, "a bad view changes nothing");
}

#[test]
fn a_locked_outline_drag_gives_the_status_message() {
    let (mut s, mut tools) = lock_session();
    let at = first_node(&s);
    let mut params = events(&[("down", at.0, at.1), ("drag", at.0 - 20.0, at.1), ("drag", at.0 - 50.0, at.1), ("up", at.0 - 50.0, at.1)]);
    params["view"] = json!({"display": {"lockOutline": true}});
    let reply = call(&mut tools, &mut s, "edit.pointer", params);
    assert_eq!(reply["options"]["lockOutline"], true, "display switches pass through the view: {reply}");
    assert!(reply["status"].as_str().is_some_and(|m| m.contains("Lock Outline")), "{reply}");
    assert_eq!(first_node(&s), at);
    // The message belongs to that request only.
    let reply = call(&mut tools, &mut s, "edit.selection", json!({}));
    assert_eq!(reply["status"], Value::Null, "{reply}");
}

#[test]
fn a_scale_tool_click_places_the_reference_point_the_drag_scales_about() {
    let (mut s, mut tools) = lock_session();
    let min_x = |s: &Session| match s.font().unwrap().glyph("H").unwrap().layers[0].shapes.first() {
        Some(Shape::Path(p)) => p.nodes.iter().map(|n| n.x).fold(f64::INFINITY, f64::min),
        _ => f64::NAN,
    };
    assert_eq!(min_x(&s), 100.0);
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "scale"}));
    let reply = call(&mut tools, &mut s, "edit.pointer", events(&[("down", 0.0, 0.0), ("up", 0.0, 0.0)]));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert_eq!(reply["options"]["reference"], json!([0.0, 0.0]), "{reply}");
    let origin = s.query("transform.getSettings", &json!({})).unwrap()["origin"].clone();
    assert_eq!((&origin["mode"], &origin["point"]), (&json!("reference"), &json!([0.0, 0.0])));
    // Twice as wide about x = 0: the left edge moves from 100 to 200 (about the box's centre it would go to -200).
    let reply = drag(&mut tools, &mut s, (300.0, 300.0), (600.0, 300.0));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert!((min_x(&s) - 200.0).abs() < 1e-6, "{}", min_x(&s));

    // A point of the box puts the placed one aside; the same point given to the tools again is the origin once more.
    run(&mut s, "transform.setOrigin", json!({"mode": "box", "boxPoint": "left"}));
    let reply = drag(&mut tools, &mut s, (300.0, 300.0), (400.0, 300.0));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert!((min_x(&s) - 200.0).abs() < 1e-6, "the left side stays: {}", min_x(&s));
    call(&mut tools, &mut s, "edit.selection", json!({"options": {"reference": [0, 0]}}));
    let reply = drag(&mut tools, &mut s, (300.0, 300.0), (600.0, 300.0));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert!((min_x(&s) - 400.0).abs() < 1e-6, "{}", min_x(&s));
}

#[test]
fn a_primitives_click_asks_for_the_size_instead_of_failing() {
    let (mut s, mut tools) = session();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "rectangle"}));
    let reply = call(&mut tools, &mut s, "edit.pointer", events(&[("down", 50.0, 60.0), ("up", 50.0, 60.0)]));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    let dialog = &reply["dialog"];
    assert_eq!(dialog["id"], "dialog.primitiveMeasurements", "{reply}");
    assert_eq!(dialog["command"], "path.addRectangle");
    assert_eq!(dialog["params"]["x"], 50.0);
    assert_eq!(dialog["params"]["y"], 60.0);
    assert!(dialog["params"].get("shape").is_none(), "{dialog}");
    let mut params = dialog["params"].clone();
    params["width"] = dialog["defaults"]["width"].clone();
    params["height"] = dialog["defaults"]["height"].clone();
    run(&mut s, "path.addRectangle", params);
    assert_eq!(shapes(&s, "H"), 1);
}

#[test]
fn zoom_to_a_rectangle_fits_it_to_the_canvas_size() {
    let mut tools = ToolSession::new();
    let mut s = Session::with_document();
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"view": {"size": [800, 600], "origin": [0, 0]}}));
    assert_eq!(reply["view"]["size"], json!([800.0, 600.0]), "{reply}");
    tools.change_view(glyphcraft_tools::ViewChange::ZoomToRect { x: 0.0, y: 0.0, width: 400.0, height: 100.0 });
    let view = tools.view();
    assert_eq!(view.scale, 2.0, "the width fits");
    // The rectangle's centre (200, 50) is the canvas's centre (400, 300).
    let centre = view.to_screen(glyphcraft_geom::Point::new(200.0, 50.0));
    assert!((centre.x - 400.0).abs() < 1e-9 && (centre.y - 300.0).abs() < 1e-9, "{centre:?}");
}

/// The header of a `width × height` PNG: all that placing an image reads.
fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        b.extend((data.len() as u32).to_be_bytes());
        b.extend(kind);
        b.extend(data);
        b.extend([0; 4]);
    };
    let mut ihdr = width.to_be_bytes().to_vec();
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IEND", &[]);
    b
}

/// A size read for the tools is asked again once the session has looked and found the file changed.
#[test]
fn a_placed_images_pixel_size_follows_its_file() {
    let s = Session::with_document();
    let dir = std::env::temp_dir().join(format!("glyphcraft-editing-size-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("scan.png");
    let path = file.to_string_lossy().into_owned();
    let mut sizes = ImageSizes::default();
    std::fs::write(&file, png_header(200, 100)).unwrap();
    assert_eq!(sizes.get(&s, "m01", Some(&path)), Some((200.0, 100.0)));
    // Another length too: a time stamp alone may not tell two writes apart.
    std::fs::write(&file, [png_header(300, 100), vec![0]].concat()).unwrap();
    s.look_again();
    assert_eq!(sizes.get(&s, "m01", Some(&path)), Some((300.0, 100.0)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_select_tool_drags_nudges_and_deletes_a_placed_image() {
    let (mut s, mut tools) = session();
    let dir = std::env::temp_dir().join(format!("glyphcraft-editing-image-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("scan.png");
    std::fs::write(&file, png_header(200, 100)).unwrap();
    run(&mut s, "glyph.addImage", json!({"files": [file.to_string_lossy()], "glyphs": ["H"]}));
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    let image = |s: &mut Session| s.execute("image.getInfo", &json!({"glyph": "H"})).unwrap()["image"].clone();

    let reply = drag(&mut tools, &mut s, (150.0, 50.0), (170.0, 50.0));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert_eq!(reply["imageSelected"], true, "{reply}");
    assert_eq!(image(&mut s)["x"], 20.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(image(&mut s)["x"], 0.0, "the drag is one undo step");
    run(&mut s, "edit.redo", json!({}));

    // Between the press and the release the gesture is unfinished.
    let reply = call(&mut tools, &mut s, "edit.pointer", events(&[("down", 170.0, 50.0)]));
    assert_eq!(reply["busy"], true, "{reply}");
    let reply = call(&mut tools, &mut s, "edit.pointer", events(&[("up", 170.0, 50.0)]));
    assert_eq!(reply["busy"], false, "{reply}");

    let reply = call(&mut tools, &mut s, "edit.key", json!({"key": "ArrowUp"}));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert_eq!(image(&mut s)["y"], 1.0);
    let reply = call(&mut tools, &mut s, "edit.key", json!({"key": "Delete"}));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert_eq!(image(&mut s), Value::Null, "Delete removes the selected image");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_gradient_knob_drag_runs_set_gradient_position_through_the_driver() {
    let mut s = Session::with_document();
    let mut tools = ToolSession::new();
    s.edit("Add Color Layer", |font| {
        let mut g = font.glyph_mut("A")?;
        let mut l = glyphcraft_engine::model::Layer::new("m01", 600.0);
        l.id = "color".into();
        l.info.attrs.full_color = true;
        g.layers.push(l);
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "layer": "color", "x": 0, "y": 0, "width": 100, "height": 200}));
    let on = json!({"glyph": "A", "layer": "color", "shapes": [0]});
    run(&mut s, "attributes.addGradient", on);
    // The default linear gradient runs across the middle: knobs at (0, 100) and (100, 100).
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "A", "layer": "color", "selection": {"points": [[0, 0]]}}));
    let reply = drag(&mut tools, &mut s, (100.0, 100.0), (100.0, 150.0));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    let font = s.font().unwrap();
    let layer = font.glyph("A").unwrap().layers.iter().find(|l| l.id == "color").unwrap();
    let Shape::Path(p) = &layer.shapes[0] else { panic!("no path") };
    let kind = &p.info.attrs.gradient.as_ref().unwrap().kind;
    assert_eq!(
        kind,
        &glyphcraft_engine::model::GradientKind::Linear { start: glyphcraft_geom::Point::new(0.0, 0.5), end: glyphcraft_geom::Point::new(1.0, 0.75) }
    );
}

#[test]
fn event_times_hold_suggestions_back_until_the_delay_has_passed() {
    // The first handle of an arch, dragged near the parallel to its other handle.
    let landed = |last: f64| {
        let (mut s, mut tools) = session();
        run(&mut s, "settings.set", json!({"id": "snapping.suggestActivation", "value": "afterDelay"}));
        let nodes = json!([{"x": 0, "y": 0}, {"x": 100, "y": 50, "type": "offcurve"}, {"x": 300, "y": 200, "type": "offcurve"}, {"x": 400, "y": 0, "type": "curve"}]);
        run(&mut s, "path.addPath", json!({"glyph": "H", "closed": false, "nodes": nodes}));
        call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H", "options": {"suggest": {"handles": true}}}));
        let events = json!([
            {"kind": "down", "x": 100, "y": 50, "time": 0},
            {"kind": "drag", "x": -52, "y": 101, "time": 100},
            {"kind": "drag", "x": -52, "y": 101, "time": last},
            {"kind": "up", "x": -52, "y": 101, "time": last},
        ]);
        call(&mut tools, &mut s, "edit.pointer", json!({"events": events, "view": {"scale": 1}}));
        let font = s.font().unwrap();
        let Shape::Path(path) = &font.glyph("H").unwrap().layers[0].shapes[0] else { panic!("a path") };
        (path.nodes[1].x, path.nodes[1].y)
    };
    assert_eq!(landed(400.0), (-52.0, 101.0));
    assert_ne!(landed(600.0), (-52.0, 101.0));

    let (mut s, mut tools) = session();
    let bad = json!({"events": [{"kind": "down", "x": 0, "y": 0, "time": "now"}]});
    let err = tools.call(&mut s, "edit.pointer", &bad).unwrap().unwrap_err();
    assert!(err.contains("time"), "{err}");
}

#[test]
fn of_the_drags_in_one_request_a_pixel_stroke_previews_the_last() {
    let (mut s, mut tools) = session();
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "pixel"}));
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "H"}));
    let stroke = [("down", 10.0, 10.0), ("drag", 60.0, 10.0), ("drag", 110.0, 10.0), ("drag", 160.0, 10.0), ("drag", 160.0, 10.0)];

    // A grid spacing of 1 refuses every preview, so the errors count them: the press, the last drag; then the release.
    let reply = call(&mut tools, &mut s, "edit.pointer", events(&stroke));
    assert_eq!(reply["errors"].as_array().map(Vec::len), Some(2), "{reply}");
    let reply = call(&mut tools, &mut s, "edit.pointer", events(&[("up", 160.0, 10.0)]));
    assert_eq!(reply["errors"].as_array().map(Vec::len), Some(1), "{reply}");

    // The one preview shows the whole stroke, and the release keeps it.
    run(&mut s, "font.settings.set", json!({"gridSpacing": 50}));
    run(&mut s, "pixel.addPixelGlyph", json!({}));
    call(&mut tools, &mut s, "edit.pointer", events(&stroke));
    assert_eq!(shapes(&s, "H"), 4);
    call(&mut tools, &mut s, "edit.pointer", events(&[("up", 160.0, 10.0)]));
    assert_eq!(shapes(&s, "H"), 4);
}

/// Glyph A: one open path of two curves joined at a smooth node (3), which is selected.
fn slide_session() -> (Session, ToolSession) {
    let mut s = Session::with_document();
    let nodes = json!([
        {"x": 0, "y": 0},
        {"x": 0, "y": 100, "type": "offcurve"}, {"x": 50, "y": 200, "type": "offcurve"}, {"x": 100, "y": 200, "type": "curve", "smooth": true},
        {"x": 150, "y": 200, "type": "offcurve"}, {"x": 200, "y": 250, "type": "offcurve"}, {"x": 200, "y": 300, "type": "curve"},
    ]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": nodes}));
    let mut tools = ToolSession::new();
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "A", "selection": {"points": [[0, 3]]}}));
    (s, tools)
}

fn path_points(s: &Session) -> Vec<(f64, f64)> {
    let font = s.font().unwrap();
    let Shape::Path(p) = &font.glyph("A").unwrap().layers[0].shapes[0] else { panic!("no path") };
    p.nodes.iter().map(|n| (n.x, n.y)).collect()
}

#[test]
fn with_slide_on_an_arrow_slides_the_selected_node_along_its_curve() {
    let (mut s, mut tools) = slide_session();
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"options": {"slide": true}}));
    assert_eq!(reply["options"]["slide"], json!(true));
    let from = path_points(&s)[3];

    let reply = call(&mut tools, &mut s, "edit.key", json!({"key": "ArrowRight"}));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    let p = path_points(&s);
    let to = p[3];
    let step = ((to.0 - from.0).powi(2) + (to.1 - from.1).powi(2)).sqrt();
    assert!(to.0 > from.0 && (step - 1.0).abs() < 0.01, "slid one unit forward, along the curve: {from:?} to {to:?}");
    // The join stays smooth: both handles and the node are on one line, the handles on either side.
    let (a, b) = ((p[2].0 - to.0, p[2].1 - to.1), (p[4].0 - to.0, p[4].1 - to.1));
    let cross = a.0 * b.1 - a.1 * b.0;
    assert!(cross.abs() < 1e-6 && a.0 * b.0 + a.1 * b.1 < 0.0, "{p:?}");
    assert_eq!((p[0], p[6]), ((0.0, 0.0), (200.0, 300.0)));

    // The node stays selected, so the next arrow slides it again: Shift takes the big increment back.
    let reply = call(&mut tools, &mut s, "edit.key", json!({"key": "ArrowLeft", "shift": true}));
    assert_eq!(reply["errors"], json!([]), "{reply}");
    assert!(path_points(&s)[3].0 < from.0, "{:?}", path_points(&s)[3]);
}

#[test]
fn without_slide_an_arrow_moves_and_lock_outline_stops_a_slide() {
    let (mut s, mut tools) = slide_session();
    call(&mut tools, &mut s, "edit.key", json!({"key": "ArrowRight"}));
    assert_eq!(path_points(&s)[3], (101.0, 200.0), "sliding starts off");

    let before = path_points(&s);
    call(&mut tools, &mut s, "edit.selection", json!({"options": {"slide": true, "lockOutline": true}}));
    let reply = call(&mut tools, &mut s, "edit.key", json!({"key": "ArrowRight"}));
    assert_ne!(reply["errors"], json!([]), "{reply}");
    assert_eq!(path_points(&s), before);
}

/// The place of the corner of layer `layer` of `A` that is `index` in the first path.
fn corner(s: &Session, layer: &str, index: usize) -> (f64, f64) {
    let g = s.font().unwrap().glyph("A").unwrap();
    let Shape::Path(p) = &g.layers.iter().find(|l| l.id == layer).unwrap().shapes[0] else { panic!("no path") };
    (p.nodes[index].x, p.nodes[index].y)
}

/// The Select All Layers tool on a glyph with two alike masters (rectangles 100 and 300 wide) and a third drawn
/// differently.
#[test]
fn select_all_layers_moves_a_point_on_the_masters_that_match_and_names_the_one_left_alone() {
    let (mut s, mut tools) = two_masters();
    run(&mut s, "font.master.add", json!({"name": "Black"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    let triangle = json!([{"x": 0, "y": 0}, {"x": 200, "y": 0}, {"x": 100, "y": 400}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "layer": ids[2], "closed": true, "nodes": triangle}));
    call(&mut tools, &mut s, "edit.selection", json!({"glyph": "A"}));
    assert_eq!(call(&mut tools, &mut s, "edit.selection", json!({}))["layers"], Value::Null, "only this tool reports layers");
    call(&mut tools, &mut s, "edit.key", json!({"key": "v", "shift": true}));
    let state = call(&mut tools, &mut s, "edit.key", json!({"key": "v", "shift": true}));
    assert_eq!((&state["tool"], &state["layers"]["matched"]), (&json!("selectAllLayers"), &json!([ids[1]])), "{state}");
    assert_eq!((state["layers"]["skipped"].as_array().map(Vec::len), &state["layers"]["skipped"][0]["layer"]), (Some(1), &json!(ids[2])), "{state}");

    let places = |s: &Session| -> Vec<(f64, f64)> { ids.iter().map(|id| corner(s, id, 2)).collect() };
    assert_eq!(places(&s), [(100.0, 500.0), (340.0, 500.0), (100.0, 400.0)]);
    // Ctrl suspends snapping.
    let pointer = |list: &[(&str, f64, f64)]| json!({"events": list.iter().map(|(kind, x, y)| json!({"kind": kind, "x": x, "y": y, "mods": ["ctrl"]})).collect::<Vec<_>>()});
    let start = Arc::clone(&s.active().unwrap().font);
    let state = call(&mut tools, &mut s, "edit.pointer", pointer(&[("down", 100.0, 500.0), ("drag", 160.0, 470.0)]));
    assert_eq!((&state["busy"], places(&s)), (&json!(true), vec![(160.0, 470.0), (400.0, 470.0), (100.0, 400.0)]), "{state}");
    call(&mut tools, &mut s, "edit.key", json!({"key": "Escape"}));
    assert!(Arc::ptr_eq(&start, &s.active().unwrap().font), "Escape puts every layer back");

    let state = call(&mut tools, &mut s, "edit.pointer", pointer(&[("down", 100.0, 500.0), ("drag", 130.0, 480.0), ("up", 130.0, 480.0)]));
    assert_eq!((&state["errors"], &state["selection"]), (&json!([]), &json!({"points": [[0, 2]]})), "{state}");
    assert_eq!(places(&s), [(130.0, 480.0), (370.0, 480.0), (100.0, 400.0)]);
    let status = state["status"].as_str().unwrap_or_default();
    assert!(status.starts_with("Layers left alone: Black: "), "{state}");
    let state = call(&mut tools, &mut s, "edit.key", json!({"key": "ArrowRight"}));
    assert!(state["status"].is_string(), "a key names it too: {state}");
    assert_eq!(places(&s), [(131.0, 480.0), (371.0, 480.0), (100.0, 400.0)]);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(places(&s), [(100.0, 500.0), (340.0, 500.0), (100.0, 400.0)], "one undo step for the drag, one for the key");

    // The Select tool, on the same press, moves the edited layer alone.
    call(&mut tools, &mut s, "edit.tool.select", json!({"tool": "select"}));
    let state = call(&mut tools, &mut s, "edit.pointer", pointer(&[("down", 100.0, 500.0), ("drag", 130.0, 480.0), ("up", 130.0, 480.0)]));
    assert_eq!((places(&s), &state["status"]), (vec![(130.0, 480.0), (340.0, 500.0), (100.0, 400.0)], &Value::Null), "{state}");
}

/// Alt+drag from a corner pulls a handle out of it. The other master gets the same nodes on its own straight line, and one Undo
/// takes everything back.
#[test]
fn a_handle_pulled_out_of_a_corner_keeps_the_masters_alike() {
    for tool in ["select", "draw"] {
        let (mut s, mut tools) = two_masters();
        let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
        call(&mut tools, &mut s, "edit.selection", json!({"glyph": "A"}));
        call(&mut tools, &mut s, "edit.tool.select", json!({"tool": tool}));
        let nodes = |s: &Session, layer: &str| {
            let g = s.font().unwrap().glyph("A").unwrap();
            let Shape::Path(p) = &g.layers.iter().find(|l| l.id == layer).unwrap().shapes[0] else { panic!("no path") };
            p.nodes.iter().map(|n| n.kind).collect::<Vec<_>>()
        };
        let before = Arc::clone(&s.active().unwrap().font);
        let list = [("down", 100.0, 500.0), ("drag", 60.0, 540.0), ("drag", 40.0, 560.0), ("up", 40.0, 560.0)];
        let list: Vec<Value> = list.iter().map(|(kind, x, y)| json!({"kind": kind, "x": x, "y": y, "mods": ["alt"]})).collect();
        let state = call(&mut tools, &mut s, "edit.pointer", json!({"events": list}));
        assert_eq!((&state["errors"], &state["selection"]), (&json!([]), &json!({"points": [[0, 3]]})), "{tool}: {state}");
        assert_eq!((corner(&s, &ids[0], 2), corner(&s, &ids[0], 3)), ((100.0, 500.0), (40.0, 560.0)), "{tool}");
        assert_eq!((nodes(&s, &ids[0]).len(), nodes(&s, &ids[0])), (6, nodes(&s, &ids[1])), "{tool}");
        let (_, y) = corner(&s, &ids[1], 3);
        assert_eq!(y, 500.0, "{tool}: the other master keeps its shape");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(nodes(&s, &ids[0]).len(), 4, "{tool}");
        assert!(before.glyph("A") == s.font().unwrap().glyph("A"), "{tool}: one step of Undo");
    }
}

/// The tools follow the session's switches; one given in `options` is the tools' own until it is given as null.
#[test]
fn the_tools_follow_the_sessions_switches() {
    let (mut s, mut tools) = lock_session();
    let at = first_node(&s);
    run(&mut s, "view.lockOutline", json!({"on": true}));
    run(&mut s, "view.suggestStems", json!({"on": true}));
    run(&mut s, "view.showImage", json!({"on": false}));
    let reply = drag(&mut tools, &mut s, at, (at.0 - 50.0, at.1 - 50.0));
    assert_eq!(first_node(&s), at, "Lock Outline holds the node");
    assert_eq!((&reply["options"]["lockOutline"], &reply["options"]["showImage"]), (&json!(true), &json!(false)));
    assert_eq!(reply["options"]["suggest"], json!({"handles": false, "lines": false, "distance": false, "stems": true}));

    let reply = call(&mut tools, &mut s, "edit.selection", json!({"options": {"lockOutline": false, "suggest": {"stems": null}}}));
    assert_eq!((&reply["options"]["lockOutline"], &reply["options"]["suggest"]["stems"]), (&json!(false), &json!(true)));
    run(&mut s, "view.lockOutline", json!({"on": true}));
    assert_eq!(call(&mut tools, &mut s, "edit.selection", json!({}))["options"]["lockOutline"], false, "the tools' own");
    let reply = call(&mut tools, &mut s, "edit.selection", json!({"options": {"lockOutline": null}}));
    assert_eq!(reply["options"]["lockOutline"], true, "the session's again");
}

/// With no target of their own the tools edit what the showing tab edits; one named in `edit.selection` holds until
/// `glyph` is given as null.
#[test]
fn the_tools_edit_what_the_showing_tab_edits() {
    let (mut s, mut tools) = session();
    run(&mut s, "view.newTab", json!({"glyphs": ["O", "N"]}));
    let target = |tools: &mut ToolSession, s: &mut Session, params: Value| call(tools, s, "edit.selection", params)["target"].clone();
    assert_eq!(target(&mut tools, &mut s, json!({}))["glyph"], "O");
    run(&mut s, "path.editBackground", json!({}));
    assert_eq!(target(&mut tools, &mut s, json!({}))["side"], "background");
    run(&mut s, "path.editBackground", json!({}));
    run(&mut s, "editView.setCursor", json!({"index": 1}));
    assert_eq!(target(&mut tools, &mut s, json!({}))["glyph"], "N");

    assert_eq!(target(&mut tools, &mut s, json!({"glyph": "H"}))["glyph"], "H");
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    assert_eq!(target(&mut tools, &mut s, json!({}))["glyph"], "H", "the tools' own target");
    assert_eq!(target(&mut tools, &mut s, json!({"glyph": null}))["glyph"], "A");
}
