//! Guides, measurement and the Dimensions notepad (M3.9): the guide commands on local and global
//! guides, the ruler across contours and overlaps, point coordinates with italic deltas, the lines
//! Edit View draws from font info, and Dimensions values per master.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::model::plist::Value as PValue;
use glyphcraft_engine::model::{Guide, Shape, metric};
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_testkit::{rect, snapshot};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Runs a command that must fail, and checks that it changed nothing.
fn refused(s: &mut Session, id: &str, p: Value) -> EngineError {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} should fail"));
    assert_eq!(snapshot(s), before, "{id} failed but changed the session");
    e
}

fn close(a: &Value, b: f64) -> bool {
    a.as_f64().is_some_and(|a| (a - b).abs() < 1e-6)
}

fn guides(s: &mut Session, glyph: &str) -> Vec<Value> {
    run(s, "guide.list", json!({"glyph": glyph}))["guides"].as_array().unwrap().clone()
}

fn count(list: &[Value], scope: &str) -> usize {
    list.iter().filter(|g| g["scope"] == scope).count()
}

/// `A` holds the rectangle 0,0–100,100 (shape 0).
fn session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    s
}

#[test]
fn guides_are_added_changed_moved_and_removed() {
    let mut s = session();
    // Local: the position is rounded to the grid (spacing 1), the angle kept from 0 to 360.
    let out = run(&mut s, "guide.add", json!({"glyph": "A", "x": 10.4, "y": 500.6, "angle": -90}));
    assert_eq!(out["guide"], json!({"scope": "local", "index": 0}));
    assert_eq!(out["selection"]["guides"], json!([{"scope": "local", "index": 0}]));
    let g = guides(&mut s, "A")[0].clone();
    assert_eq!((g["x"].as_f64(), g["y"].as_f64(), g["angle"].as_f64()), (Some(10.0), Some(501.0), Some(270.0)));
    // Through two nodes: the diagonal of the rectangle.
    run(&mut s, "guide.add", json!({"glyph": "A", "throughPoints": [[0, 0], [0, 2]]}));
    let g = guides(&mut s, "A")[1].clone();
    assert!(close(&g["angle"], 45.0) && close(&g["x"], 0.0), "{g}");
    refused(&mut s, "guide.add", json!({"glyph": "A", "throughPoints": [[0, 0], [0, 0]]}));
    refused(&mut s, "guide.add", json!({"glyph": "A", "throughPoints": [[0, 0], [0, 2]], "y": 3}));
    refused(&mut s, "guide.add", json!({"glyph": "A", "throughPoints": [[0, 0], [5, 0]]}));

    // Global: on the master, seen from every glyph of it; undoable like any edit.
    let out = run(&mut s, "guide.addGlobal", json!({"y": 700}));
    assert_eq!((out["master"].as_str(), &out["guide"]), (Some("m01"), &json!({"scope": "global", "index": 0})));
    assert_eq!(count(&guides(&mut s, "B"), "global"), 1);
    let out = run(&mut s, "guide.addGlobal", json!({"glyph": "A", "x": 5}));
    assert_eq!(out["selection"]["guides"], json!([{"scope": "global", "index": 1}]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(count(&guides(&mut s, "A"), "global"), 1);

    // Local → global → local, keeping the properties.
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": {"scope": "local", "index": 0}, "name": "stem", "relativeTo": "both"}));
    let out = run(&mut s, "guide.makeGlobal", json!({"glyph": "A", "guides": [{"scope": "local", "index": 0}]}));
    assert_eq!(out["selection"]["guides"], json!([{"scope": "global", "index": 1}]));
    let list = guides(&mut s, "A");
    assert_eq!((count(&list, "local"), count(&list, "global")), (1, 2));
    let moved = list.iter().find(|g| g["scope"] == "global" && g["index"] == 1).unwrap();
    assert_eq!((moved["name"].as_str(), moved["relativeTo"].as_str()), (Some("stem"), Some("both")));
    assert_eq!(count(&guides(&mut s, "B"), "global"), 2, "a global guide shows in every glyph");
    refused(&mut s, "guide.makeGlobal", json!({"glyph": "A", "guides": [{"scope": "global", "index": 0}]}));
    let out = run(&mut s, "guide.makeLocal", json!({"glyph": "A", "guides": [{"scope": "global", "index": 1}]}));
    assert_eq!(out["selection"]["guides"], json!([{"scope": "local", "index": 1}]));

    // Properties: grid rounding, clearing with an empty string, a filter only on a global guide.
    let local0 = json!({"scope": "local", "index": 0});
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local0, "x": 33.3, "measurement": true, "color": "1,0,0,1"}));
    let g = guides(&mut s, "A")[0].clone();
    assert_eq!((g["x"].as_f64(), g["measurement"].as_bool(), g["color"].as_str()), (Some(33.0), Some(true), Some("1,0,0,1")));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": {"scope": "local", "index": 1}, "name": ""}));
    assert!(guides(&mut s, "A")[1].get("name").is_none());
    refused(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local0, "filter": "name == 'A'"}));
    refused(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local0, "color": "red"}));
    refused(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local0, "relativeTo": "middle"}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": {"scope": "global", "index": 0}, "filter": "case == upper"}));
    assert_eq!(guides(&mut s, "A").iter().find(|g| g["scope"] == "global").unwrap()["filter"], "case == upper");

    // The angle lock refuses a new angle unless the same call opens it.
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local0, "angleLocked": true}));
    refused(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local0, "angle": 10}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local0, "angle": 10, "angleLocked": false}));
    assert!(close(&guides(&mut s, "A")[0]["angle"], 10.0));

    // Measurement toggles without `on`.
    assert_eq!(run(&mut s, "guide.toggleMeasurement", json!({"glyph": "A", "guide": local0}))["measurement"], false);
    assert_eq!(run(&mut s, "guide.toggleMeasurement", json!({"glyph": "A", "guide": local0}))["measurement"], true);

    // A locked guide refuses changes until it is unlocked.
    let both = json!([{"scope": "local", "index": 0}, {"scope": "global", "index": 0}]);
    assert_eq!(run(&mut s, "guide.lock", json!({"glyph": "A", "guides": both}))["guides"], 2);
    assert!(guides(&mut s, "A").iter().all(|g| g["index"] != 0 || g["locked"] == true));
    refused(&mut s, "guide.remove", json!({"glyph": "A", "guides": both}));
    refused(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local0, "x": 1}));
    refused(&mut s, "guide.toggleMeasurement", json!({"glyph": "A", "guide": local0}));
    refused(&mut s, "guide.makeGlobal", json!({"glyph": "A", "guides": [local0]}));
    run(&mut s, "guide.unlock", json!({"glyph": "A", "guides": both}));

    // Remove local and global guides in one step.
    let before = guides(&mut s, "A").len();
    let out = run(&mut s, "guide.remove", json!({"glyph": "A", "guides": both}));
    assert_eq!(out["removed"], 2);
    assert_eq!(guides(&mut s, "A").len(), before - 2);
    refused(&mut s, "guide.remove", json!({"glyph": "A", "guides": [{"scope": "local", "index": 99}]}));
}

#[test]
fn a_locked_glyph_keeps_its_local_guides_but_not_the_masters() {
    let mut s = session();
    run(&mut s, "guide.add", json!({"glyph": "A", "y": 10}));
    s.edit("lock", |font| {
        font.glyph_mut("A")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    assert!(matches!(refused(&mut s, "guide.add", json!({"glyph": "A", "y": 20})), EngineError::Locked(_)));
    refused(&mut s, "guide.remove", json!({"glyph": "A", "guides": [{"scope": "local", "index": 0}]}));
    refused(&mut s, "guide.makeGlobal", json!({"glyph": "A", "guides": [{"scope": "local", "index": 0}]}));
    // Global guides belong to the master.
    run(&mut s, "guide.addGlobal", json!({"glyph": "A", "y": 300}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": {"scope": "global", "index": 0}, "y": 310}));
    refused(&mut s, "guide.makeLocal", json!({"glyph": "A", "guides": [{"scope": "global", "index": 0}]}));
}

#[test]
fn the_ruler_crosses_two_contours_and_merges_overlaps() {
    let mut s = Session::with_document();
    // `.notdef` is an outer rectangle 50,0–450,700 with a counter 100,50–400,650.
    let out = run(&mut s, "measure.ruler", json!({"glyph": ".notdef", "from": [0, 350], "to": [500, 350]}));
    let xs: Vec<f64> = out["crossings"].as_array().unwrap().iter().map(|c| c["x"].as_f64().unwrap()).collect();
    assert_eq!(xs.len(), 4, "{out}");
    for (x, want) in xs.iter().zip([50.0, 100.0, 400.0, 450.0]) {
        assert!((x - want).abs() < 1e-6, "{out}");
    }
    let gaps = out["gaps"].as_array().unwrap();
    let distances: Vec<f64> = gaps.iter().map(|g| g["distance"].as_f64().unwrap()).collect();
    assert!(distances.iter().zip([50.0, 300.0, 50.0]).all(|(d, w)| (d - w).abs() < 1e-6), "{out}");
    assert_eq!(gaps.iter().map(|g| g["inside"].as_bool().unwrap()).collect::<Vec<_>>(), [true, false, true]);
    assert!(close(&out["length"], 500.0) && close(&out["angle"], 270.0), "pointing right is 270: {out}");
    let up = run(&mut s, "measure.ruler", json!({"glyph": ".notdef", "from": [250, -100], "to": [250, 800]}));
    assert!(close(&up["angle"], 0.0) && up["crossings"].as_array().unwrap().len() == 4, "{up}");
    // A ruler that ends inside the outline sees only the crossings on it.
    let short = run(&mut s, "measure.ruler", json!({"glyph": ".notdef", "from": [75, 350], "to": [500, 350]}));
    assert_eq!(short["crossings"].as_array().unwrap().len(), 3, "{short}");

    // Two overlapping rectangles measure as one; a line through a corner only touches it.
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(50.0, 0.0, 150.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": [{"x": 300, "y": 0}, {"x": 400, "y": 0}, {"x": 350, "y": 50}]}));
    let out = run(&mut s, "measure.ruler", json!({"glyph": "B", "from": [-10, 50], "to": [500, 50]}));
    let xs: Vec<f64> = out["crossings"].as_array().unwrap().iter().map(|c| c["x"].as_f64().unwrap()).collect();
    assert!(xs.len() == 2 && (xs[0]).abs() < 1e-6 && (xs[1] - 150.0).abs() < 1e-6, "{out}");

    // A measurement guide measures along its whole line; components are measured like paths.
    run(&mut s, "path.addPath", json!({"glyph": "C", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    s.edit("component", |font| {
        let mut g = font.glyph_mut("D")?;
        // Alignment off keeps the component where it is drawn after the next command.
        let mut c = glyphcraft_engine::model::Component::new("C", 200.0, 0.0);
        c.info = glyphcraft_engine::model::ComponentInfoBox::new(glyphcraft_engine::model::ComponentInfo {
            alignment: glyphcraft_engine::model::Alignment::Disabled,
            ..Default::default()
        });
        g.layers[0].shapes.push(Shape::Component(c));
        Ok(())
    })
    .unwrap();
    run(&mut s, "guide.add", json!({"glyph": "D", "y": 50}));
    let out = run(&mut s, "measure.ruler", json!({"glyph": "D", "guide": {"scope": "local", "index": 0}}));
    let xs: Vec<f64> = out["crossings"].as_array().unwrap().iter().map(|c| c["x"].as_f64().unwrap()).collect();
    assert!(xs.len() == 2 && (xs[0] - 200.0).abs() < 1e-6 && (xs[1] - 300.0).abs() < 1e-6, "{out}");
    assert!(out.get("angle").is_none());
    refused(&mut s, "measure.ruler", json!({"glyph": "D", "from": [1, 1], "to": [1, 1]}));
    refused(&mut s, "measure.ruler", json!({"glyph": "D", "from": [1, 1]}));
}

#[test]
fn coordinates_give_deltas_relative_to_the_italic_angle() {
    let mut s = Session::with_document();
    s.edit("italic", |font| {
        let master = font.default_master()?.id.clone();
        font.set_metric_pos(&master, metric::ITALIC_ANGLE, 10.0)?;
        // No grid, so the slanted point keeps its exact position.
        Arc::make_mut(&mut font.info).settings.grid_length = Some(0.0);
        Ok(())
    })
    .unwrap();
    let lean = 100.0 * 10f64.to_radians().tan();
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": [{"x": 0, "y": 0}, {"x": lean, "y": 100}]}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(200.0, 0.0, 300.0, 100.0)}));
    let out = run(&mut s, "measure.coordinates", json!({"glyph": "A"}));
    assert_eq!(out["points"].as_array().unwrap().len(), 6);
    let deltas = out["deltas"].as_array().unwrap();
    assert_eq!(deltas.len(), 5, "one for the open path, four for the closed one: {out}");
    assert!(close(&deltas[0]["italicDx"], 0.0) && close(&deltas[0]["dx"], lean), "a step along the italic angle: {out}");
    assert_eq!((&deltas[4]["from"], &deltas[4]["to"]), (&json!(3), &json!(0)), "the closing step");
}

#[test]
fn display_lines_follow_font_info_and_parameters() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let info = Arc::make_mut(&mut font.info);
        info.settings.grid_length = Some(10.0);
        info.settings.grid_sub_division = Some(2.0);
        let m = Arc::make_mut(&mut font.masters).first_mut().unwrap();
        m.params.set("ascender", PValue::String("greek: 705".into()));
        m.params.set("CJK Grid", PValue::Number(glyphcraft_engine::model::plist::Number::int(4)));
        m.params.set("CJK Guide", PValue::String("han:10".into()));
        font.glyph_mut("A")?.info.script = Some("greek".into());
        font.glyph_mut("B")?.info.script = Some("han".into());
        Ok(())
    })
    .unwrap();
    let a = run(&mut s, "guide.displayLines", json!({"glyph": "A"}));
    assert_eq!(a["grid"]["step"], 5.0);
    let asc = a["metrics"].as_array().unwrap().iter().find(|m| m["kind"] == metric::ASCENDER).unwrap();
    assert_eq!((asc["y"].as_f64(), asc["source"].as_str()), (Some(705.0), Some("parameter")));
    let ascenders = a["metrics"].as_array().unwrap().iter().filter(|m| m["kind"] == metric::ASCENDER).count();
    assert_eq!(ascenders, 1, "the Greek ascender replaces the master's line: {a}");
    assert!(a.get("cjk").is_none(), "the plain CJK grid is for CJK glyphs only: {a}");
    let b = run(&mut s, "guide.displayLines", json!({"glyph": "B"}));
    assert_eq!((&b["cjk"]["rows"], &b["cjk"]["columns"]), (&json!(4.0), &json!(4.0)), "{b}");
    assert_eq!(b["cjk"]["guide"], json!([60.0, -100.0, 540.0, 700.0]));
    assert!(b["metrics"].as_array().unwrap().iter().all(|m| m["source"] == "master"));
    // The new guide snaps to the 5-unit grid.
    run(&mut s, "guide.add", json!({"glyph": "A", "x": 12, "y": 13}));
    let g = guides(&mut s, "A")[0].clone();
    assert_eq!((g["x"].as_f64(), g["y"].as_f64()), (Some(10.0), Some(15.0)));
}

/// CJK grid, CJK guide and design grid parameters without a script prefix apply to glyphs of a CJK script
/// (here by the glyph data: `uni4E00` is han), not to Latin ones; a prefixed one applies to its script.
#[test]
fn plain_cjk_grid_parameters_apply_to_cjk_glyphs_only() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "uni4E00"}));
    s.edit("setup", |font| {
        let m = Arc::make_mut(&mut font.masters).first_mut().unwrap();
        m.params.set("CJK Grid", PValue::Number(glyphcraft_engine::model::plist::Number::int(6)));
        m.params.set("CJK Guide", PValue::String("han:10".into()));
        m.params.set("Design Grid", PValue::String("50, 100".into()));
        Ok(())
    })
    .unwrap();
    let han = run(&mut s, "guide.displayLines", json!({"glyph": "uni4E00"}));
    assert_eq!((&han["cjk"]["rows"], &han["cjk"]["columns"]), (&json!(6.0), &json!(6.0)), "{han}");
    assert!(han["cjk"]["guide"].is_array(), "the han-prefixed CJK guide applies: {han}");
    assert_eq!(han["designGrid"], json!([50.0, 100.0]));
    let latin = run(&mut s, "guide.displayLines", json!({"glyph": "A"}));
    assert!(latin.get("cjk").is_none() && latin.get("designGrid").is_none(), "{latin}");
    let items = run(&mut s, "guide.displayItems", json!({"glyph": "A"}));
    assert!(items.get("cjk").is_none() && items.get("designGrid").is_none(), "{items}");
}

/// Local guides follow a width change by their sidebearing reference (`guides.sidebearingReference`), in the same
/// undo step as the change.
#[test]
fn guides_follow_the_width_by_their_sidebearing_reference() {
    let mut s = session();
    s.edit("version", |font| {
        font.source.glyphs_version = Some(2);
        Ok(())
    })
    .unwrap();
    for (x, to) in [(50.0, "left"), (550.0, "right"), (300.0, "both")] {
        let out = run(&mut s, "guide.add", json!({"glyph": "A", "x": x, "y": 0, "angle": 90}));
        run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": out["guide"], "relativeTo": to}));
    }
    let xs = |s: &mut Session| guides(s, "A").iter().filter(|g| g["scope"] == "local").map(|g| g["x"].as_f64().unwrap()).collect::<Vec<f64>>();
    assert_eq!(xs(&mut s), vec![50.0, 550.0, 300.0]);
    // The rectangle ends at 100 in a width of 600: a right sidebearing of 600 makes the width 700.
    run(&mut s, "spacing.setRightSidebearing", json!({"glyphs": ["A"], "value": 600}));
    assert_eq!(xs(&mut s), vec![50.0, 650.0, 350.0], "the right guide moves by the change, the both guide keeps its half");
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 900}));
    assert_eq!(xs(&mut s), vec![50.0, 850.0, 450.0]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(xs(&mut s), vec![50.0, 650.0, 350.0], "undo puts the guides back with the width");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(xs(&mut s), vec![50.0, 550.0, 300.0]);
    // A left sidebearing change moves every guide with the outline.
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 100}));
    assert_eq!(xs(&mut s), vec![150.0, 650.0, 400.0]);
    run(&mut s, "edit.undo", json!({}));

    // In a document of another version no spacing command writes the both guide's x.
    s.edit("version", |font| {
        font.source.glyphs_version = Some(3);
        Ok(())
    })
    .unwrap();
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 900}));
    assert_eq!(xs(&mut s), vec![50.0, 850.0, 300.0]);
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 100}));
    assert_eq!(xs(&mut s), vec![150.0, 950.0, 300.0]);
}

/// A right-referenced guide stores its x from the width, so its place may lie beyond the coordinate range while the
/// stored x may not: a move that would have to cut the x short is refused.
#[test]
fn a_move_that_takes_a_guide_past_the_range_of_its_stored_x_is_refused() {
    let mut s = session();
    s.edit("guide", |font| {
        let mut g = font.glyph_mut("A").unwrap();
        let layer = g.layer_mut("m01").unwrap();
        layer.width = 600.0;
        layer.info.guides.push(Guide { x: 999_990.0, angle: 90.0, orientation: Some("right".into()), ..Guide::default() });
        Ok(())
    })
    .unwrap();
    let guide = json!({"scope": "local", "index": 0});
    for duplicate in [false, true] {
        refused(&mut s, "selection.move", json!({"glyph": "A", "guides": [guide], "dx": 50, "dy": 0, "duplicate": duplicate}));
    }
    // Up and down the x is as it was.
    run(&mut s, "selection.move", json!({"glyph": "A", "guides": [guide], "dx": 0, "dy": 5}));
    run(&mut s, "selection.move", json!({"glyph": "A", "guides": [guide], "dx": 10, "dy": 0}));
    assert_eq!(s.font().unwrap().glyph("A").unwrap().layer("m01").unwrap().info.guides[0].x, 1_000_000.0);
}

/// A guide a version 3 file references to the right counts from the right sidebearing: it is listed, measured and moved
/// at the width plus its stored x, in every glyph for a global one, and a width change leaves the stored x alone.
#[test]
fn a_right_referenced_guide_counts_from_the_right_sidebearing() {
    let mut s = session();
    let right = |x: f64| Guide { x, y: 271.0, angle: 90.0, orientation: Some("right".into()), ..Guide::default() };
    s.edit("guides", |font| {
        let mut g = font.glyph_mut("A").unwrap();
        let layer = g.layer_mut("m01").unwrap();
        layer.width = 459.0;
        layer.info.guides.push(right(-74.0));
        drop(g);
        Arc::make_mut(&mut font.masters)[0].guides.push(right(-34.0));
        Ok(())
    })
    .unwrap();
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["B"], "value": 300}));
    let xs = |s: &mut Session, glyph: &str| guides(s, glyph).iter().map(|g| g["x"].as_f64().unwrap()).collect::<Vec<f64>>();
    let stored = |s: &Session| {
        let font = s.font().unwrap();
        (font.glyph("A").unwrap().layer("m01").unwrap().info.guides[0].x, font.masters[0].guides[0].x)
    };
    assert_eq!((xs(&mut s, "A"), xs(&mut s, "B")), (vec![385.0, 425.0], vec![266.0]));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 500}));
    assert_eq!((xs(&mut s, "A"), stored(&s)), (vec![426.0, 466.0], (-74.0, -34.0)), "both follow the width");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((xs(&mut s, "A"), stored(&s)), (vec![385.0, 425.0], (-74.0, -34.0)));
    // The right edge moves with the outline, and with it the guide.
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 10}));
    assert_eq!((xs(&mut s, "A"), stored(&s)), (vec![395.0, 435.0], (-74.0, -34.0)));
    run(&mut s, "edit.undo", json!({}));

    // Commands take places and store offsets.
    let (local, global) = (json!({"scope": "local", "index": 0}), json!({"scope": "global", "index": 0}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local, "x": 400}));
    run(&mut s, "selection.move", json!({"glyph": "A", "guides": [global], "dx": 5, "dy": 0}));
    assert_eq!((xs(&mut s, "A"), stored(&s)), (vec![400.0, 430.0], (-59.0, -29.0)));
    // In reach as a place, beyond the limit as an offset.
    refused(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local, "x": -999_900}));
    run(&mut s, "transform.alignLeft", json!({"glyph": "A", "guides": [local, global]}));
    assert_eq!((xs(&mut s, "A"), xs(&mut s, "B")), (vec![400.0, 400.0], vec![241.0]), "lined up in A, 59 from the edge in B");
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local, "relativeTo": "left"}));
    assert_eq!((xs(&mut s, "A"), stored(&s).0), (vec![400.0, 400.0], 400.0), "a new reference leaves the guide where it is");
    run(&mut s, "guide.makeLocal", json!({"glyph": "B", "guides": [global]}));
    assert_eq!((xs(&mut s, "A"), xs(&mut s, "B")), (vec![400.0], vec![241.0]));
}

/// The x of a global guide referenced to both sidebearings counts from the middle of each glyph's width; the x of a
/// local one is its place.
#[test]
fn a_global_guide_referenced_to_both_counts_from_the_middle_of_the_width() {
    let mut s = session();
    // The local guide keeps its fraction of the width: C has its width before the guide is put in.
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["C"], "value": 500}));
    s.edit("guide", |font| {
        let both = |x: f64| Guide { x, angle: 90.0, orientation: Some("center".into()), ..Guide::default() };
        Arc::make_mut(&mut font.masters)[0].guides.push(both(-30.0));
        font.glyph_mut("C")?.layer_mut("m01").unwrap().info.guides.push(both(40.0));
        Ok(())
    })
    .unwrap();
    for (glyph, width) in [("A", 400), ("B", 600), ("C", 500)] {
        run(&mut s, "spacing.setWidth", json!({"glyphs": [glyph], "value": width}));
    }
    let xs = |s: &mut Session, glyph: &str| guides(s, glyph).iter().map(|g| g["x"].as_f64().unwrap()).collect::<Vec<f64>>();
    let stored = |s: &Session| s.font().unwrap().masters[0].guides.iter().map(|g| g.x).collect::<Vec<f64>>();
    assert_eq!((xs(&mut s, "A"), xs(&mut s, "B"), xs(&mut s, "C")), (vec![170.0], vec![270.0], vec![40.0, 220.0]));
    assert_eq!(stored(&s), vec![-30.0], "a width change leaves the stored number");

    // Commands take the place in the glyph they name.
    let global = json!({"scope": "global", "index": 0});
    run(&mut s, "guide.setProperties", json!({"glyph": "B", "guide": global, "x": 310}));
    run(&mut s, "selection.move", json!({"glyph": "A", "guides": [global], "dx": 5, "dy": 0}));
    assert_eq!((stored(&s), xs(&mut s, "A"), xs(&mut s, "B")), (vec![15.0], vec![215.0], vec![315.0]));
    let ruler = run(&mut s, "measure.ruler", json!({"glyph": "A", "guide": global}));
    assert_eq!(ruler["crossings"], json!([]), "{ruler}: x 215 is right of the rectangle");
    refused(&mut s, "guide.setProperties", json!({"glyph": "B", "guide": global, "x": -999_900}));

    // Between the scopes it stays where the glyph shows it.
    run(&mut s, "guide.makeLocal", json!({"glyph": "A", "guides": [global]}));
    assert_eq!((xs(&mut s, "A"), xs(&mut s, "B")), (vec![215.0], vec![]));
    run(&mut s, "guide.makeGlobal", json!({"glyph": "A", "guides": [{"scope": "local", "index": 0}]}));
    assert_eq!((stored(&s), xs(&mut s, "B")), (vec![15.0], vec![315.0]));
    run(&mut s, "guide.setProperties", json!({"glyph": "B", "guide": global, "relativeTo": "right"}));
    assert_eq!((stored(&s), xs(&mut s, "B")), (vec![-285.0], vec![315.0]));
}

/// `dimensions.fieldsFollowScript`: a glyph that stores no script gets the fields of the script the glyph data gives.
#[test]
fn dimension_fields_follow_the_glyph_datas_script() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "beh-ar"}));
    run(&mut s, "glyph.newGlyph", json!({"name": "alpha"}));
    run(&mut s, "dimensions.setValue", json!({"key": "nV", "value": 90}));
    run(&mut s, "dimensions.setValue", json!({"key": "arBar", "value": 50}));
    s.edit("no stored script", |font| {
        for name in ["A", "B", "beh-ar", "alpha"] {
            font.glyph_mut(name)?.info.script = None;
        }
        font.glyph_mut("B")?.info.script = Some("arabic".into());
        Ok(())
    })
    .unwrap();
    for (glyph, script, field, values) in [
        ("A", "latin", Some("nV"), json!({"nV": 90.0})),
        ("beh-ar", "arabic", Some("arBar"), json!({"arBar": 50.0})),
        // The stored script wins over the glyph data's.
        ("B", "arabic", Some("arBar"), json!({"arBar": 50.0})),
        // A script without known fields gets every value.
        ("alpha", "greek", None, json!({"nV": 90.0, "arBar": 50.0})),
    ] {
        let r = run(&mut s, "dimensions.getValues", json!({"glyph": glyph}));
        assert_eq!((&r["script"], &r["values"]), (&json!(script), &values), "{glyph}");
        assert_eq!(r["fields"].as_array().is_some_and(|f| f.iter().any(|k| k.as_str() == field)), field.is_some(), "{glyph}: {r}");
    }
}

/// `shoulderHeight` and `smallCapHeight` take the x-height's place, overshoot included, in the glyphs they are for.
#[test]
fn shoulder_and_small_cap_heights_replace_the_x_height() {
    let mut s = Session::with_document();
    for name in ["beh-ar", "a.sc"] {
        run(&mut s, "glyph.newGlyph", json!({"name": name}));
    }
    s.edit("setup", |font| {
        let m = Arc::make_mut(&mut font.masters).first_mut().unwrap();
        m.params.set("shoulderHeight", PValue::String("620".into()));
        m.params.set("smallCapHeight", PValue::String("540".into()));
        Ok(())
    })
    .unwrap();
    for (glyph, kind, y, source) in
        [("beh-ar", "shoulder height", 620.0, "parameter"), ("a.sc", metric::X_HEIGHT, 540.0, "parameter"), ("a", metric::X_HEIGHT, 500.0, "master")]
    {
        let r = run(&mut s, "guide.displayLines", json!({"glyph": glyph}));
        let lines: Vec<&Value> =
            r["metrics"].as_array().unwrap().iter().filter(|m| m["kind"] == metric::X_HEIGHT || m["kind"] == "shoulder height").collect();
        assert_eq!(lines, [&json!({"kind": kind, "y": y, "overshoot": 16.0, "source": source})], "{glyph}");
    }
}

#[test]
fn dimensions_are_noted_per_master() {
    let mut s = Session::with_document();
    run(&mut s, "dimensions.setValue", json!({"key": "nV", "value": 90}));
    run(&mut s, "dimensions.setValue", json!({"key": "arBar", "value": 50.5}));
    let all = run(&mut s, "dimensions.getValues", json!({}));
    assert_eq!(all["values"], json!({"nV": 90.0, "arBar": 50.5}));
    let latin = run(&mut s, "dimensions.getValues", json!({"script": "latin"}));
    assert_eq!(latin["values"], json!({"nV": 90.0}));
    assert!(latin["fields"].as_array().unwrap().contains(&json!("HH")));
    refused(&mut s, "dimensions.getValues", json!({"script": "nowhere"}));
    refused(&mut s, "dimensions.setValue", json!({"master": "nope", "key": "nV", "value": 1}));
    refused(&mut s, "dimensions.setValue", json!({"key": "", "value": 1}));

    // A field kept as text stays text; clearing every field removes the user-data key.
    s.edit("text", |font| {
        let mut d = glyphcraft_engine::model::plist::Dict::new();
        let mut m = glyphcraft_engine::model::plist::Dict::new();
        m.insert("HH", PValue::String("80".into()));
        d.insert("m01", PValue::Dict(m));
        Arc::make_mut(&mut font.info).user_data.0.insert("GSDimensionPlugin.Dimensions", PValue::Dict(d));
        Ok(())
    })
    .unwrap();
    run(&mut s, "dimensions.setValue", json!({"key": "HH", "value": 85}));
    let stored = |s: &Session| s.font().unwrap().info.user_data.get("GSDimensionPlugin.Dimensions").cloned();
    let Some(PValue::Dict(d)) = stored(&s) else { panic!("no dimensions") };
    assert!(matches!(d.get("m01").and_then(|m| m.as_dict()).and_then(|m| m.get("HH")), Some(PValue::String(t)) if t.as_str() == "85"));
    run(&mut s, "dimensions.setValue", json!({"key": "HH"}));
    assert!(stored(&s).is_none());
    run(&mut s, "edit.undo", json!({}));
    assert!(stored(&s).is_some(), "undo brings the value back");
}

#[test]
fn background_guides_are_their_own() {
    let mut s = session();
    run(&mut s, "path.addPath", json!({"glyph": "A", "side": "background", "nodes": rect(0.0, 0.0, 10.0, 10.0)}));
    run(&mut s, "guide.add", json!({"glyph": "A", "side": "background", "y": 5}));
    assert_eq!(count(&guides(&mut s, "A"), "local"), 0);
    let bg = run(&mut s, "guide.list", json!({"glyph": "A", "side": "background"}));
    assert_eq!(bg["guides"].as_array().unwrap().len(), 1);
}

#[test]
fn the_ruler_and_the_coordinates_cover_every_placed_glyph() {
    let mut s = Session::with_document();
    // `A` is a square 0,0–100,100 and `B` two squares that overlap in 250,0–300,100; in the line
    // `A B` the second glyph sits 200 units to the right.
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(50.0, 0.0, 150.0, 100.0)}));
    let placements = json!([{"glyph": "A", "x": 0, "y": 0}, {"glyph": "B", "x": 200, "y": 0}]);
    let out = run(&mut s, "measure.ruler", json!({"glyph": "A", "from": [-10, 50], "to": [400, 50], "placements": placements}));
    let crossings = out["crossings"].as_array().unwrap();
    let xs: Vec<f64> = crossings.iter().map(|c| c["x"].as_f64().unwrap()).collect();
    let owners: Vec<u64> = crossings.iter().map(|c| c["placement"].as_u64().unwrap()).collect();
    assert_eq!(xs.len(), 4, "A's two sides and the merged outline of B: {out}");
    assert!(xs.iter().zip([0.0, 100.0, 200.0, 350.0]).all(|(x, w)| (x - w).abs() < 1e-6), "{out}");
    assert_eq!(owners, [0, 0, 1, 1]);
    let gaps = out["gaps"].as_array().unwrap();
    assert!(close(&gaps[1]["distance"], 100.0) && gaps[1]["inside"] == false, "the space between the glyphs: {out}");
    // Without placements only the target glyph is measured.
    let alone = run(&mut s, "measure.ruler", json!({"glyph": "A", "from": [-10, 50], "to": [400, 50]}));
    assert_eq!(alone["crossings"].as_array().unwrap().len(), 2, "{alone}");

    let out = run(&mut s, "measure.coordinates", json!({"glyph": "A", "placements": placements}));
    let each = out["placements"].as_array().unwrap();
    assert_eq!(each.len(), 2);
    assert_eq!((&each[1]["glyph"], &each[1]["x"]), (&json!("B"), &json!(200.0)));
    assert_eq!(each[1]["points"].as_array().unwrap().len(), 8, "B's own coordinates: {out}");
    assert!(each[0]["overlaps"].as_array().unwrap().is_empty());
    assert_eq!(each[1]["overlaps"].as_array().unwrap().len(), 2, "the two edges inside the overlap: {out}");

    refused(&mut s, "measure.ruler", json!({"glyph": "A", "from": [0, 0], "to": [1, 1], "placements": [{"glyph": "nope"}]}));
    let many: Vec<Value> = (0..201).map(|_| json!({"glyph": "A"})).collect();
    refused(&mut s, "measure.coordinates", json!({"glyph": "A", "placements": many}));
}

#[test]
fn a_long_line_of_large_glyphs_is_measured_up_to_the_element_limit() {
    use glyphcraft_engine::model::Path;
    let mut s = Session::with_document();
    // `A`: 700 squares apart, about 3,500 outline elements, so 200 of them pass the 500,000
    // element limit of one measurement.
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 10.0, 10.0)}));
    s.edit("squares", |font| {
        let mut g = font.glyph_mut("A")?;
        for i in 1..700 {
            let (x, y) = (f64::from(i % 30) * 20.0, f64::from(i / 30) * 20.0);
            g.layers[0].shapes.push(Shape::Path(Path::rect(x, y, x + 10.0, y + 10.0)));
        }
        Ok(())
    })
    .unwrap();
    let placements: Vec<Value> = (0..200).map(|i| json!({"glyph": "A", "x": 700 * i, "y": 0})).collect();
    let out = run(&mut s, "measure.coordinates", json!({"glyph": "A", "placements": placements}));
    assert_eq!(out["truncated"], true);
    let each = out["placements"].as_array().unwrap();
    assert!(!each.is_empty() && each.len() < 200, "the first glyphs: {}", each.len());
    assert_eq!(each[0]["points"].as_array().unwrap().len(), 2800);
    assert!(out.get("points").is_none(), "the target is measured once, as a placement");
    assert_eq!(each[0]["overlapsTruncated"], true, "the squares spend the overlap test's work limit");

    let ruler = run(&mut s, "measure.ruler", json!({"glyph": "A", "from": [-10, 5], "to": [140_000, 5], "placements": placements}));
    assert_eq!(ruler["truncated"], true);
    let last = ruler["crossings"].as_array().unwrap().last().map(|c| c["placement"].as_u64().unwrap());
    assert_eq!(last, Some(each.len() as u64 - 1), "the ruler crosses the same glyphs");
}

/// `guide.displayItems`: a global guide filtered to Latin is absent from a Greek glyph, a right-referenced guide
/// follows the width, a measurement guide across a rectangle reports its two crossings, and the grid lines are
/// listed over the box.
#[test]
fn display_items_list_the_guides_in_scope_with_their_lines() {
    let mut s = session();
    run(&mut s, "glyph.newGlyph", json!({"name": "alpha"}));
    run(&mut s, "path.addPath", json!({"glyph": "alpha", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    let g = run(&mut s, "guide.addGlobal", json!({"glyph": "A", "x": 40, "y": 50}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": g["guide"], "filter": "script == \"latin\""}));
    let bad = run(&mut s, "guide.addGlobal", json!({"glyph": "A", "x": 10, "y": 20}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": bad["guide"], "filter": "((("}));
    let items = |s: &mut Session, glyph: &str| run(s, "guide.displayItems", json!({"glyph": glyph, "box": [0, 0, 20, 10]}));
    let a = items(&mut s, "A");
    assert_eq!(a["guides"].as_array().unwrap().len(), 2, "{a}");
    let alpha = items(&mut s, "alpha");
    assert_eq!(alpha["outOfScope"], json!([0]), "{alpha}");
    assert_eq!(alpha["guides"].as_array().unwrap().len(), 1, "a filter that does not parse leaves the guide: {alpha}");
    // Placed x follows the width for a right-referenced local guide.
    let l = run(&mut s, "guide.add", json!({"glyph": "A", "x": 550, "y": 50, "angle": 90}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": l["guide"], "relativeTo": "right", "measurement": true}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 700}));
    let a = items(&mut s, "A");
    let local = a["guides"].as_array().unwrap().iter().find(|g| g["scope"] == "local").unwrap().clone();
    assert!(close(&local["x"], 650.0), "{local}");
    assert_eq!(local["editable"], true);
    // A measurement guide along y = 50 crosses the rectangle's two sides.
    let m = run(&mut s, "guide.add", json!({"glyph": "A", "x": 0, "y": 50}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": m["guide"], "measurement": true}));
    let a = items(&mut s, "A");
    let measured = a["guides"].as_array().unwrap().iter().find(|g| g["index"] == m["guide"]["index"] && g["scope"] == "local").unwrap().clone();
    assert_eq!(measured["crossings"].as_array().unwrap().len(), 2, "{measured}");
    assert!(close(&measured["gaps"][0]["distance"], 100.0));
    assert_eq!(a["grid"]["x"].as_array().unwrap().len(), 21);
    assert_eq!(a["grid"]["y"].as_array().unwrap().len(), 11);
}

/// `guide.displayItems` says which guides may change: a locked guide may not, and on a locked glyph only the master's
/// guides may; the background lists its own guides with the master's; the grid is listed only over a box; target
/// lists and a bad box are refused.
#[test]
fn display_items_say_what_may_change_on_each_side() {
    let mut s = session();
    run(&mut s, "guide.add", json!({"glyph": "A", "y": 10}));
    let held = run(&mut s, "guide.add", json!({"glyph": "A", "y": 20}));
    run(&mut s, "guide.lock", json!({"glyph": "A", "guides": [held["guide"]]}));
    run(&mut s, "guide.addGlobal", json!({"glyph": "A", "y": 300}));
    let editable = |v: &Value| -> Vec<(String, bool)> {
        v["guides"].as_array().unwrap().iter().map(|g| (g["scope"].as_str().unwrap().to_string(), g["editable"].as_bool().unwrap())).collect()
    };
    let pairs = |list: &[(&str, bool)]| -> Vec<(String, bool)> { list.iter().map(|(s, b)| (s.to_string(), *b)).collect() };

    let a = run(&mut s, "guide.displayItems", json!({"glyph": "A"}));
    assert_eq!(a["locked"], false);
    assert_eq!(editable(&a), pairs(&[("local", true), ("local", false), ("global", true)]), "local guides first: {a}");
    assert!(a.get("grid").is_none(), "no box, no grid lines: {a}");

    run(&mut s, "path.addPath", json!({"glyph": "A", "side": "background", "nodes": rect(0.0, 0.0, 10.0, 10.0)}));
    run(&mut s, "guide.add", json!({"glyph": "A", "side": "background", "y": 5}));
    let bg = run(&mut s, "guide.displayItems", json!({"glyph": "A", "side": "background"}));
    assert_eq!(editable(&bg), pairs(&[("local", true), ("global", true)]), "{bg}");
    assert!(close(&bg["guides"][0]["y"], 5.0), "{bg}");

    s.edit("lock", |font| {
        font.glyph_mut("A")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    let a = run(&mut s, "guide.displayItems", json!({"glyph": "A"}));
    assert_eq!(a["locked"], true);
    assert_eq!(editable(&a), pairs(&[("local", false), ("local", false), ("global", true)]), "{a}");

    refused(&mut s, "guide.displayItems", json!({"glyph": "A", "shapes": [0]}));
    refused(&mut s, "guide.displayItems", json!({"glyph": "A", "box": [0, 0, 10]}));
    refused(&mut s, "guide.displayItems", json!({"glyph": "A", "box": [0, 0, 1e300, 10]}));
    refused(&mut s, "guide.displayItems", json!({"glyph": "nosuchglyph"}));
}

/// `selection.move` with `duplicate` leaves the guides named where they are and moves a copy of each, with its
/// properties, in the scope it is in.
#[test]
fn moving_a_duplicate_copies_a_local_and_a_global_guide() {
    let mut s = session();
    run(&mut s, "guide.add", json!({"glyph": "A", "x": 10, "y": 20, "angle": 90}));
    run(&mut s, "guide.addGlobal", json!({"x": 300, "y": 400}));
    let (local, global) = (json!({"scope": "local", "index": 0}), json!({"scope": "global", "index": 0}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": local, "name": "stem"}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": global, "name": "bar"}));
    let places = |s: &mut Session, glyph: &str| -> Vec<(String, String, f64, f64)> {
        let text = |g: &Value, key: &str| g[key].as_str().unwrap_or_default().to_string();
        guides(s, glyph).iter().map(|g| (text(g, "scope"), text(g, "name"), g["x"].as_f64().unwrap(), g["y"].as_f64().unwrap())).collect()
    };
    let row = |scope: &str, name: &str, x: f64, y: f64| (scope.to_string(), name.to_string(), x, y);

    let before = places(&mut s, "A");
    let out = run(&mut s, "selection.move", json!({"glyph": "A", "guides": [local, global], "dx": 7, "dy": -3, "duplicate": true}));
    assert_eq!(out["selection"]["guides"], json!([{"scope": "local", "index": 1}, {"scope": "global", "index": 1}]), "the copies");
    let mut found = places(&mut s, "A");
    found.sort_by(|a, b| (&a.0, a.2).partial_cmp(&(&b.0, b.2)).unwrap());
    let globals = [row("global", "bar", 300.0, 400.0), row("global", "bar", 307.0, 397.0)];
    let want = [globals[0].clone(), globals[1].clone(), row("local", "stem", 10.0, 20.0), row("local", "stem", 17.0, 17.0)];
    assert_eq!(found, want);
    assert_eq!(places(&mut s, "B"), globals, "the global copy shows in every glyph, the local one does not");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(places(&mut s, "A"), before, "one undo step");
}

#[test]
fn a_letters_own_guide_set_to_the_middle_stays_there_when_the_width_changes() {
    let mut s = session();
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 400}));
    run(&mut s, "guide.add", json!({"glyph": "A", "x": 200, "angle": 90}));
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": {"scope": "local", "index": 0}, "relativeTo": "both"}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 800}));
    assert_eq!(guides(&mut s, "A")[0]["x"].as_f64(), Some(400.0));
}

/// Fill Dimensions reads the thickness of the first stroke a line meets: across the left stem of H, up its crossbar.
#[test]
fn dimensions_are_filled_from_the_drawings() {
    let mut s = Session::with_document();
    for nodes in [rect(50.0, 0.0, 140.0, 700.0), rect(460.0, 0.0, 550.0, 700.0), rect(140.0, 320.0, 460.0, 390.0)] {
        run(&mut s, "path.addPath", json!({"glyph": "H", "nodes": nodes}));
    }
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["H"], "value": 600}));
    let out = run(&mut s, "dimensions.fillFromDrawings", json!({}));
    assert_eq!(out["values"], json!({"HV": 90.0, "HH": 70.0}));
    assert_eq!(out["missing"], json!(["OV", "OH", "nV", "oV", "oH"]));
    assert_eq!(run(&mut s, "dimensions.getValues", json!({}))["values"]["HV"], 90.0);
}
