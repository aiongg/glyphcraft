//! Power guides and guide locking (H5.test.4): `guide.makePowerGuide`, `guide.addPowerGuides`,
//! `guide.movePowerGuide`, `guide.unlinkPowerGuides`, `guide.setThickness`, `guide.addMarkers`,
//! `guide.setAppearance`, `guide.lock` and `guide.unlock`: the result, one undo step each, global
//! against local guides, and a locked guide refusing every change.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::guide_data::{self, Link};
use glyphcraft_engine::model::{Guide, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// The document's font as JSON: what an undo must give back exactly.
fn font_json(s: &Session) -> Value {
    serde_json::to_value(s.doc().unwrap().font.as_ref()).unwrap()
}

/// Runs `id` and checks that one `edit.undo` restores the font exactly and one `edit.redo` repeats it.
fn one_step(s: &mut Session, id: &str, p: Value) -> Value {
    let before = font_json(s);
    let out = run(s, id, p);
    let after = font_json(s);
    assert_ne!(before, after, "{id} changed nothing");
    run(s, "edit.undo", json!({}));
    assert_eq!(font_json(s), before, "{id}: one undo restores the font");
    run(s, "edit.redo", json!({}));
    assert_eq!(font_json(s), after, "{id}: redo repeats it");
    out
}

/// Runs a command that must fail with `needle` in its message, and checks that nothing changed.
fn refused(s: &mut Session, id: &str, p: Value, needle: &str) {
    let before = font_json(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} should fail")).to_string();
    assert!(e.contains(needle), "{id}: expected {needle:?} in {e:?}");
    assert_eq!(font_json(s), before, "{id} failed but changed the font");
}

/// A bar from x 100 to 300 with nodes at x 100, 200 and 300.
const BAR: [(f64, f64); 6] = [(100.0, 0.0), (100.0, 100.0), (200.0, 100.0), (300.0, 100.0), (300.0, 0.0), (200.0, 0.0)];

fn add_path(s: &mut Session, glyph: &str, points: &[(f64, f64)]) {
    let nodes: Vec<Value> = points.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
    run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes, "closed": true}));
}

fn xs(s: &Session, glyph: &str) -> Vec<f64> {
    let font = s.font().unwrap();
    let id = font.default_master().unwrap().id.clone();
    match &font.glyph(glyph).unwrap().layer(&id).unwrap().shapes[0] {
        Shape::Path(p) => p.nodes.iter().map(|n| n.x).collect(),
        other => panic!("not a path: {other:?}"),
    }
}

fn bar_xs() -> Vec<f64> {
    BAR.iter().map(|p| p.0).collect()
}

fn local_guide(s: &Session, glyph: &str, index: usize) -> Guide {
    let font = s.font().unwrap();
    let id = font.default_master().unwrap().id.clone();
    font.glyph(glyph).unwrap().layer(&id).unwrap().info.guides[index].clone()
}

fn global_guide(s: &Session, index: usize) -> Guide {
    s.font().unwrap().default_master().unwrap().guides[index].clone()
}

fn vertical(s: &mut Session, glyph: &str, x: f64) -> Value {
    run(s, "guide.add", json!({"glyph": glyph, "x": x, "angle": 90}))["guide"].clone()
}

fn session_with_bar() -> Session {
    let mut s = Session::with_document();
    add_path(&mut s, "A", &BAR);
    s
}

#[test]
fn making_and_unlinking_power_guides_are_one_undo_step_each() {
    let mut s = session_with_bar();
    let left = vertical(&mut s, "A", 100.0);
    let right = vertical(&mut s, "A", 300.0);
    let out = one_step(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [left, right]}));
    assert_eq!(out["guides"][0]["links"], 2, "{out}");
    assert_eq!(out["guides"][1]["added"], 2, "{out}");
    assert_eq!(guide_data::links(&local_guide(&s, "A", 0)), vec![Link::local(0, 0), Link::local(0, 1)]);
    assert!(guide_data::is_power_guide(&local_guide(&s, "A", 1)));
    // Linking the same nodes again adds nothing.
    let out = run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [left]}));
    assert_eq!(out["guides"][0]["added"], 0, "{out}");
    // Explicit nodes link only those; one that does not resolve is refused.
    let mid = vertical(&mut s, "A", 200.0);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [mid], "nodes": [[0, 2]]}));
    assert_eq!(guide_data::links(&local_guide(&s, "A", 2)), vec![Link::local(0, 2)]);
    refused(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [mid], "nodes": [[0, 99]]}), "does not resolve");
    // A guide with no node on it cannot be a power guide.
    let empty = vertical(&mut s, "A", 250.0);
    refused(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [empty]}), "no node lies");

    let out = one_step(&mut s, "guide.unlinkPowerGuides", json!({"glyph": "A", "nodes": [[0, 0]]}));
    assert_eq!(out["unlinked"], 1, "{out}");
    let out = one_step(&mut s, "guide.unlinkPowerGuides", json!({"glyphs": ["A"]}));
    assert_eq!(out["unlinked"], 4, "{out}");
    // The outline never moved, and the guides stay as ordinary guides.
    assert_eq!(xs(&s, "A"), bar_xs());
    assert!(!guide_data::is_power_guide(&local_guide(&s, "A", 0)));
}

#[test]
fn add_power_guides_is_one_undo_step_and_skips_locked_glyphs() {
    let mut s = Session::with_document();
    for glyph in ["I", "l"] {
        add_path(&mut s, glyph, &[(100.0, 0.0), (100.0, 600.0), (180.0, 600.0), (180.0, 0.0)]);
    }
    run(&mut s, "glyph.toggleLocked", json!({"glyph": "l", "locked": true}));
    let out = one_step(&mut s, "guide.addPowerGuides", json!({"glyphs": ["I", "l"]}));
    assert_eq!(out["guides"], 2, "{out}");
    assert_eq!(out["links"], 4, "{out}");
    assert_eq!(out["skipped"][0]["glyph"], "l", "{out}");
    let font = s.font().unwrap();
    let id = font.default_master().unwrap().id.clone();
    assert!(font.glyph("l").unwrap().layer(&id).unwrap().info.guides.is_empty(), "the locked glyph got no guides");
    assert_eq!(font.glyph("I").unwrap().layer(&id).unwrap().info.guides.len(), 2);
    // Run again: the guides exist and hold their links, so nothing is added.
    let again = run(&mut s, "guide.addPowerGuides", json!({"glyph": "I"}));
    assert_eq!((again["guides"].as_u64(), again["links"].as_u64()), (Some(0), Some(0)), "{again}");
}

#[test]
fn moving_a_power_guide_is_one_undo_step_and_the_distance_is_reported() {
    let mut s = session_with_bar();
    let left = vertical(&mut s, "A", 100.0);
    let right = vertical(&mut s, "A", 300.0);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [left, right]}));
    let out = one_step(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": left, "x": 50}));
    assert_eq!(out["nodes"], 4, "two linked nodes and the middle two spaced: {out}");
    // The left nodes follow the guide; the middle nodes keep their place between the guides.
    assert_eq!(xs(&s, "A"), vec![50.0, 50.0, 175.0, 300.0, 300.0, 175.0]);
    assert_eq!(local_guide(&s, "A", 0).x, 50.0);
    // Nodes beyond the outermost guides stay where they are.
    let mut s = session_with_bar();
    let mid = vertical(&mut s, "A", 200.0);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [mid]}));
    one_step(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": mid, "x": 220}));
    assert_eq!(xs(&s, "A"), vec![100.0, 100.0, 220.0, 300.0, 300.0, 220.0]);
    refused(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": {"scope": "local", "index": 9}, "x": 1}), "does not resolve");
}

#[test]
fn nodes_moved_by_a_power_guide_are_rounded_to_the_grid() {
    let mut s = Session::with_document();
    add_path(&mut s, "A", &[(100.0, 0.0), (100.0, 100.0), (150.0, 100.0), (300.0, 100.0), (300.0, 0.0), (150.0, 0.0)]);
    let left = vertical(&mut s, "A", 100.0);
    let right = vertical(&mut s, "A", 300.0);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [left, right]}));
    // The nodes at 150 move by a quarter of 3 units, to 150.75.
    run(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": right, "x": 303}));
    assert_eq!(xs(&s, "A"), vec![100.0, 100.0, 151.0, 303.0, 303.0, 151.0]);
    assert_eq!(ys(&s, "A"), vec![0.0, 100.0, 100.0, 100.0, 0.0, 0.0], "an upright guide moves nothing up or down");
}

#[test]
fn unlinking_named_nodes_takes_one_layer_and_long_node_lists() {
    let mut s = session_with_bar();
    let left = vertical(&mut s, "A", 100.0);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [left]}));
    let master = s.font().unwrap().default_master().unwrap().id.clone();
    // Named guides and nodes are of one layer: a list of layers is not read as the first master's.
    refused(&mut s, "guide.unlinkPowerGuides", json!({"glyph": "A", "guides": [left], "layers": [master]}), "`layer`");
    let nodes: Vec<Value> = (0..100_000).map(|n| json!([0, n])).collect();
    let out = one_step(&mut s, "guide.unlinkPowerGuides", json!({"glyph": "A", "nodes": nodes}));
    assert_eq!(out["unlinked"], 2, "{out}");
}

#[test]
fn a_global_power_guide_reshapes_all_linked_glyphs_in_one_undo_step() {
    let mut s = Session::with_document();
    for glyph in ["A", "B"] {
        add_path(&mut s, glyph, &BAR);
    }
    let g = run(&mut s, "guide.addGlobal", json!({"x": 300, "angle": 90}))["guide"].clone();
    // Global links name their glyph; local ones do not.
    for glyph in ["A", "B"] {
        run(&mut s, "guide.makePowerGuide", json!({"glyph": glyph, "guides": [g]}));
    }
    let links = guide_data::links(&global_guide(&s, 0));
    assert_eq!(links.len(), 4);
    assert!(links.iter().all(|l| l.glyph.is_some()), "{links:?}");
    let out = one_step(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": g, "x": 340}));
    assert_eq!(out["glyphs"], json!(["A", "B"]), "{out}");
    for glyph in ["A", "B"] {
        assert_eq!(xs(&s, glyph), vec![100.0, 100.0, 200.0, 340.0, 340.0, 200.0], "{glyph}");
    }
    assert_eq!(global_guide(&s, 0).x, 340.0);
    // Unlinking one glyph keeps the other glyph's links.
    run(&mut s, "guide.unlinkPowerGuides", json!({"glyph": "B"}));
    let left: Vec<Link> = guide_data::links(&global_guide(&s, 0));
    assert!(left.iter().all(|l| l.glyph.as_deref() == Some("A")), "{left:?}");
    assert_eq!(left.len(), 2);
}

#[test]
fn thickness_markers_and_appearance_are_one_undo_step_each() {
    let mut s = session_with_bar();
    let g = vertical(&mut s, "A", 150.0);
    let out = one_step(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": g, "thickness": -20}));
    assert_eq!(out["thickness"], -20.0, "{out}");
    assert_eq!(guide_data::thickness(&local_guide(&s, "A", 0)), Some(-20.0));
    // 0 removes the band.
    run(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": g, "thickness": 0}));
    assert_eq!(guide_data::thickness(&local_guide(&s, "A", 0)), None);
    refused(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": g, "thickness": 10001}), "thickness");

    let out = one_step(&mut s, "guide.addMarkers", json!({"glyph": "A", "guide": g, "positions": [40, 40.0], "auto": true}));
    assert_eq!(out["markers"], json!([0.0, 40.0, 100.0]), "equal positions are one marker: {out}");
    one_step(&mut s, "guide.addMarkers", json!({"glyph": "A", "guide": g, "clear": true}));
    assert!(guide_data::markers(&local_guide(&s, "A", 0)).is_empty());
    let many: Vec<f64> = (0..300).map(f64::from).collect();
    refused(&mut s, "guide.addMarkers", json!({"glyph": "A", "guide": g, "positions": many}), "256");

    let out = one_step(
        &mut s,
        "guide.setAppearance",
        json!({"glyph": "A", "guide": g, "color": [0, 0.5, 1, 1], "magnetism": 12, "showMeasurements": true}),
    );
    assert_eq!(out["magnetism"], 12.0, "{out}");
    assert_eq!(out["showMeasurements"], true);
    let color = out["color"].as_str().unwrap().to_owned();
    assert!(color.starts_with("0,0.5,1"), "{color}");
    // An empty colour clears it; magnetism 0 turns it off.
    let out = run(&mut s, "guide.setAppearance", json!({"glyph": "A", "guide": g, "color": "", "magnetism": 0}));
    assert!(out["color"].is_null(), "{out}");
    refused(&mut s, "guide.setAppearance", json!({"glyph": "A", "guide": g}), "give `color`");
    refused(&mut s, "guide.setAppearance", json!({"glyph": "A", "guide": g, "magnetism": 101}), "magnetism");
}

/// `toHint`: the hint covers the band, whichever way the guide points, and its size is negative.
#[test]
fn a_negative_thickness_becomes_a_hint_of_negative_direction() {
    let mut s = session_with_bar();
    let add =
        |s: &mut Session, x: f64, y: f64, angle: f64| run(s, "guide.add", json!({"glyph": "A", "x": x, "y": y, "angle": angle}))["guide"].clone();
    let hints = |s: &mut Session| {
        let out = s.query("hint.ps.listHints", &json!({"glyph": "A"})).unwrap();
        let list = out["hints"].as_array().unwrap().clone();
        list.iter()
            .map(|h| (h["direction"].as_str().unwrap().to_owned(), h["origin"].as_f64().unwrap(), h["size"].as_f64().unwrap()))
            .collect::<Vec<_>>()
    };
    run(&mut s, "hint.ps.addVerticalHint", json!({"glyph": "A", "origin": 5, "size": 7}));

    // The guide has the band already.
    let level = add(&mut s, 0.0, 100.0, 0.0);
    run(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": level, "thickness": -30}));
    let out = one_step(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": level, "toHint": true}));
    assert_eq!((&out["hint"], &out["thickness"]), (&json!(1), &json!(0.0)), "{out}");
    assert_eq!(out["warnings"].as_array().unwrap().len(), 1, "a node lies at y 100, none at y 70: {out}");
    assert_eq!(guide_data::thickness(&local_guide(&s, "A", 0)), None);
    // The right of a guide that points left is above it, of one that points up to its right.
    let left = add(&mut s, 0.0, 40.0, 180.0);
    one_step(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": left, "thickness": -20, "toHint": true}));
    let up = add(&mut s, 250.0, 0.0, 90.0);
    one_step(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": up, "thickness": -50, "toHint": true}));
    let expected = [("vertical", 5.0, 7.0), ("horizontal", 100.0, -30.0), ("horizontal", 60.0, -20.0), ("vertical", 300.0, -50.0)];
    assert_eq!(hints(&mut s), expected.map(|(d, o, z)| (d.to_owned(), o, z)));

    // The place counts, not the stored x.
    let width = s.font().unwrap().glyph("A").unwrap().layers[0].width;
    run(&mut s, "guide.setProperties", json!({"glyph": "A", "guide": up, "relativeTo": "right"}));
    assert_eq!(local_guide(&s, "A", 2).x, 250.0 - width);
    run(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": up, "thickness": -10, "toHint": true}));
    assert_eq!(hints(&mut s).last().unwrap(), &("vertical".to_owned(), 260.0, -10.0));

    let slanted = add(&mut s, 0.0, 0.0, 45.0);
    let global = run(&mut s, "guide.addGlobal", json!({"y": 200}))["guide"].clone();
    for (guide, thickness, needle) in [
        (&slanted, json!(-20), "45 degrees"),
        (&global, json!(-20), "local guide"),
        (&level, json!(20), "negative"),
        (&level, json!(0), "negative"),
        (&level, json!(-10001), "negative"),
        (&level, Value::Null, "no thickness"),
    ] {
        refused(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": guide, "thickness": thickness, "toHint": true}), needle);
    }
    run(&mut s, "guide.lock", json!({"glyph": "A", "guides": [level]}));
    refused(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": level, "thickness": -20, "toHint": true}), "locked");
}

#[test]
fn locking_is_one_undo_step_and_scoped_to_the_named_guides() {
    let mut s = session_with_bar();
    let local = vertical(&mut s, "A", 100.0);
    vertical(&mut s, "A", 300.0);
    let global = run(&mut s, "guide.addGlobal", json!({"x": 200, "angle": 90}))["guide"].clone();
    let out = one_step(&mut s, "guide.lock", json!({"glyph": "A", "guides": [local, global]}));
    assert_eq!(out["guides"], 2);
    assert!(local_guide(&s, "A", 0).locked && global_guide(&s, 0).locked);
    assert!(!local_guide(&s, "A", 1).locked, "an unnamed guide stays unlocked");
    // A global and a local guide with the same index are different guides.
    run(&mut s, "guide.unlock", json!({"glyph": "A", "guides": [global]}));
    assert!(local_guide(&s, "A", 0).locked && !global_guide(&s, 0).locked);
    one_step(&mut s, "guide.unlock", json!({"glyph": "A", "guides": [local]}));
    assert!(!local_guide(&s, "A", 0).locked);
    // Locking an unresolved guide is refused.
    refused(&mut s, "guide.lock", json!({"glyph": "A", "guides": [{"scope": "local", "index": 9}]}), "does not resolve");
}

#[test]
fn a_locked_guide_refuses_a_move_until_it_is_unlocked() {
    let mut s = session_with_bar();
    let left = vertical(&mut s, "A", 100.0);
    let global = run(&mut s, "guide.addGlobal", json!({"x": 300, "angle": 90}))["guide"].clone();
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [left, global]}));
    run(&mut s, "guide.lock", json!({"glyph": "A", "guides": [left, global]}));
    for (guide, x) in [(left.clone(), 90), (global.clone(), 320)] {
        refused(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": guide, "x": x}), "locked");
        refused(&mut s, "guide.setThickness", json!({"glyph": "A", "guide": guide, "thickness": 3}), "locked");
        refused(&mut s, "guide.addMarkers", json!({"glyph": "A", "guide": guide, "positions": [5]}), "locked");
        refused(&mut s, "guide.setAppearance", json!({"glyph": "A", "guide": guide, "magnetism": 3}), "locked");
        refused(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [guide]}), "locked");
        // Naming a locked guide in unlinkPowerGuides refuses; nothing named skips it.
        refused(&mut s, "guide.unlinkPowerGuides", json!({"glyph": "A", "guides": [guide]}), "locked");
    }
    assert_eq!(xs(&s, "A"), bar_xs());
    run(&mut s, "guide.unlock", json!({"glyph": "A", "guides": [left, global]}));
    run(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": left, "x": 90}));
    run(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": global, "x": 320}));
    assert_eq!(xs(&s, "A"), vec![90.0, 90.0, 205.0, 320.0, 320.0, 205.0]);
}

/// The places of the foreground nodes that `guide` links in `glyph`: its local links, or for a
/// global guide those naming the glyph. A link that resolves to no node fails the test.
fn linked(s: &Session, glyph: &str, guide: &Guide) -> Vec<(f64, f64)> {
    let font = s.font().unwrap();
    let id = font.default_master().unwrap().id.clone();
    let shapes = &font.glyph(glyph).unwrap().layer(&id).unwrap().shapes;
    let mut out: Vec<(f64, f64)> = guide_data::links(guide)
        .iter()
        .filter(|l| l.glyph.as_deref().is_none_or(|g| g == glyph))
        .map(|l| match &shapes[l.shape] {
            Shape::Path(p) => (p.nodes[l.node].x, p.nodes[l.node].y),
            other => panic!("not a path: {other:?}"),
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    out
}

/// A square away from [`BAR`], and one that overlaps its right half.
const APART: [(f64, f64); 4] = [(500.0, 0.0), (500.0, 100.0), (600.0, 100.0), (600.0, 0.0)];
const OVERLAPPING: [(f64, f64); 4] = [(250.0, 50.0), (250.0, 200.0), (400.0, 200.0), (400.0, 50.0)];

/// `A` with `other` as shape 0 and [`BAR`] as shape 1, and a local guide linking three bar nodes.
fn session_with_links(other: &[(f64, f64)]) -> Session {
    let mut s = Session::with_document();
    add_path(&mut s, "A", other);
    add_path(&mut s, "A", &BAR);
    let g = vertical(&mut s, "A", 100.0);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g], "nodes": [[1, 1], [1, 3], [1, 4]]}));
    s
}

const LINKED: [(f64, f64); 3] = [(100.0, 100.0), (300.0, 0.0), (300.0, 100.0)];

#[test]
fn local_links_stay_on_their_nodes_through_every_node_changing_command() {
    let cases = [
        ("path.insertNode", json!({"glyph": "A", "segment": [1, 1]})),
        ("path.makeNodeFirst", json!({"glyph": "A", "point": [1, 3]})),
        ("path.reverseContours", json!({"glyph": "A", "shapes": [1]})),
        ("glyph.setShapeOrder", json!({"glyph": "A", "order": [1, 0]})),
        ("edit.delete", json!({"glyph": "A", "shapes": [0]})),
    ];
    for (id, p) in cases {
        let mut s = session_with_links(&APART);
        assert_eq!(linked(&s, "A", &local_guide(&s, "A", 0)), LINKED, "before {id}");
        one_step(&mut s, id, p);
        assert_eq!(linked(&s, "A", &local_guide(&s, "A", 0)), LINKED, "{id}");
    }
    // Remove Overlap joins the bar with the square over its right half; the linked corners are
    // outside the square but for (300, 100), which it covers.
    let mut s = session_with_links(&OVERLAPPING);
    let out = one_step(&mut s, "path.removeOverlap", json!({"glyph": "A"}));
    assert_eq!(linked(&s, "A", &local_guide(&s, "A", 0)), LINKED[..2], "{out}");
    assert!(out["hintUpkeep"]["removed"][0].as_str().unwrap().contains("1 link of power guide 0"), "{out}");
    // Pasting outlines adds a path and leaves the links where they are.
    let mut s = session_with_links(&APART);
    let copied = run(&mut s, "edit.copy", json!({"glyph": "A", "shapes": [0]}))["json"].clone();
    one_step(&mut s, "edit.paste", json!({"glyph": "A", "json": copied}));
    assert_eq!(linked(&s, "A", &local_guide(&s, "A", 0)), LINKED);
}

#[test]
fn a_link_whose_node_is_deleted_is_dropped_and_counted() {
    let mut s = session_with_links(&APART);
    let out = one_step(&mut s, "edit.delete", json!({"glyph": "A", "points": [[1, 1]]}));
    assert_eq!(linked(&s, "A", &local_guide(&s, "A", 0)), LINKED[1..], "{out}");
    let message = out["hintUpkeep"]["removed"][0].as_str().unwrap();
    assert!(message.contains("glyph `A`") && message.contains("1 link of power guide 0"), "{message}");
}

#[test]
fn links_travel_with_their_guides_to_the_background() {
    let mut s = session_with_bar();
    let g = vertical(&mut s, "A", 100.0);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g], "nodes": [[0, 1]]}));
    run(&mut s, "path.swapWithBackground", json!({"glyph": "A"}));
    // Other outlines and another guide with the same link indices.
    add_path(&mut s, "A", &APART);
    let g = vertical(&mut s, "A", 500.0);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g], "nodes": [[0, 1]]}));
    one_step(&mut s, "path.swapWithBackground", json!({"glyph": "A"}));
    assert_eq!(guide_data::links(&local_guide(&s, "A", 0)), vec![Link::local(0, 1)]);
    assert_eq!(linked(&s, "A", &local_guide(&s, "A", 0)), [(100.0, 100.0)]);
}

#[test]
fn global_links_follow_the_edited_glyph_a_rename_and_a_removal() {
    let mut s = Session::with_document();
    for glyph in ["A", "B"] {
        add_path(&mut s, glyph, &BAR);
    }
    let g = run(&mut s, "guide.addGlobal", json!({"x": 300, "angle": 90}))["guide"].clone();
    for glyph in ["A", "B"] {
        run(&mut s, "guide.makePowerGuide", json!({"glyph": glyph, "guides": [g]}));
    }
    let places = [(300.0, 0.0), (300.0, 100.0)];
    // Only B is edited: its links move with its nodes, A's stay.
    one_step(&mut s, "path.makeNodeFirst", json!({"glyph": "B", "point": [0, 3]}));
    for glyph in ["A", "B"] {
        assert_eq!(linked(&s, glyph, &global_guide(&s, 0)), places, "{glyph}");
    }
    run(&mut s, "glyph.rename", json!({"glyph": "B", "newName": "B.alt"}));
    assert_eq!(linked(&s, "B.alt", &global_guide(&s, 0)), places);
    let out = one_step(&mut s, "glyph.removeGlyph", json!({"glyphs": ["B.alt"]}));
    let links = guide_data::links(&global_guide(&s, 0));
    assert_eq!(links.len(), 2, "{links:?}");
    assert!(links.iter().all(|l| l.glyph.as_deref() == Some("A")), "{links:?}");
    let message = out["hintUpkeep"]["removed"][0].as_str().unwrap();
    assert!(message.contains("`B.alt`") && message.contains("2 links"), "{message}");
}

/// A global guide at x 300 linked to [`BAR`] in `A` and `B`, then `steps` in one batch.
fn global_after_batch(steps: Value) -> (Session, Value) {
    let mut s = Session::with_document();
    for glyph in ["A", "B"] {
        add_path(&mut s, glyph, &BAR);
    }
    let g = run(&mut s, "guide.addGlobal", json!({"x": 300, "angle": 90}))["guide"].clone();
    for glyph in ["A", "B"] {
        run(&mut s, "guide.makePowerGuide", json!({"glyph": glyph, "guides": [g]}));
    }
    let out = one_step(&mut s, "command.batch", json!({"steps": steps}));
    (s, out)
}

#[test]
fn a_global_link_follows_its_glyph_when_one_step_renames_and_edits_or_removes_it() {
    let rename = json!({"command": "glyph.rename", "params": {"glyph": "B", "newName": "B.alt"}});
    let (s, out) = global_after_batch(json!([rename, {"command": "edit.delete", "params": {"glyph": "B.alt", "points": [[0, 1]]}}]));
    for glyph in ["A", "B.alt"] {
        assert_eq!(linked(&s, glyph, &global_guide(&s, 0)), [(300.0, 0.0), (300.0, 100.0)], "{glyph}: {out}");
    }
    let (s, out) = global_after_batch(json!([rename, {"command": "glyph.removeGlyph", "params": {"glyphs": ["B.alt"]}}]));
    let links = guide_data::links(&global_guide(&s, 0));
    assert!(links.len() == 2 && links.iter().all(|l| l.glyph.as_deref() == Some("A")), "{links:?} {out}");
}

// ── metric lines and alignment zones ────────────────────────────────────────────────────────────
// A new font's metrics: 0 ascender, 1 cap height, 2 x-height (500, zone 16), 3 baseline (0,
// zone -16), 4 descender.

const X_HEIGHT: usize = 2;
const BASELINE: usize = 3;

/// A stem with nodes up its left side, from the baseline to the x-height.
const STEM: [(f64, f64); 7] = [(100.0, 0.0), (100.0, 125.0), (100.0, 250.0), (100.0, 375.0), (100.0, 500.0), (300.0, 500.0), (300.0, 0.0)];
/// A round top: node 1 overshoots to the zone's far edge, node 2 lies on the x-height.
const ROUND: [(f64, f64); 4] = [(100.0, 0.0), (200.0, 516.0), (300.0, 500.0), (300.0, 0.0)];

fn line(scope: &str, index: usize) -> Value {
    json!({"scope": scope, "index": index})
}

fn ys(s: &Session, glyph: &str) -> Vec<f64> {
    let font = s.font().unwrap();
    let id = font.default_master().unwrap().id.clone();
    match &font.glyph(glyph).unwrap().layer(&id).unwrap().shapes[0] {
        Shape::Path(p) => p.nodes.iter().map(|n| n.y).collect(),
        other => panic!("not a path: {other:?}"),
    }
}

fn x_height(s: &Session) -> (f64, f64) {
    let font = s.font().unwrap();
    let v = font.default_master().unwrap().metric_values.on(font.metrics[X_HEIGHT].id).unwrap();
    (v.pos, v.over)
}

/// The master's links as (metric, zone, glyph, node).
fn line_links(s: &Session) -> Vec<(usize, bool, String, usize)> {
    let mut out: Vec<_> = guide_data::line_links(s.font().unwrap().default_master().unwrap())
        .into_iter()
        .map(|(l, link)| (l.metric, l.zone, link.glyph.unwrap(), link.node))
        .collect();
    out.sort();
    out
}

fn link(metric: usize, zone: bool, glyph: &str, node: usize) -> (usize, bool, String, usize) {
    (metric, zone, glyph.to_string(), node)
}

/// The stem in `A` linked to the baseline and x-height, the round top in `B` to the x-height and
/// its zone.
fn session_with_line_links() -> Session {
    let mut s = Session::with_document();
    add_path(&mut s, "A", &STEM);
    add_path(&mut s, "B", &ROUND);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [line("metric", BASELINE), line("metric", X_HEIGHT)]}));
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "B", "guides": [line("metric", X_HEIGHT), line("zone", X_HEIGHT)]}));
    s
}

#[test]
fn metric_lines_and_zones_take_the_nodes_on_them() {
    let s = session_with_line_links();
    assert_eq!(
        line_links(&s),
        vec![
            link(X_HEIGHT, false, "A", 4),
            link(X_HEIGHT, false, "A", 5),
            link(X_HEIGHT, false, "B", 2),
            link(X_HEIGHT, true, "B", 1),
            link(BASELINE, false, "A", 0),
            link(BASELINE, false, "A", 6),
        ]
    );
}

#[test]
fn raising_the_x_height_moves_linked_tops_and_scales_what_lies_between_in_one_step() {
    let mut s = session_with_line_links();
    let out = one_step(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": line("metric", X_HEIGHT), "y": 520}));
    assert_eq!(out["distance"], 20.0, "{out}");
    assert_eq!(out["glyphs"], json!(["A", "B"]), "{out}");
    assert_eq!(ys(&s, "A"), vec![0.0, 130.0, 260.0, 390.0, 520.0, 520.0, 0.0]);
    // The zone travels with its line, and so does the node on its far edge.
    assert_eq!(x_height(&s), (520.0, 16.0));
    assert_eq!(ys(&s, "B"), vec![0.0, 536.0, 520.0, 0.0]);
    assert_eq!(line_links(&s).len(), 6, "the links stay");
}

#[test]
fn moving_a_zone_edge_sets_the_zone_and_moves_its_nodes_only() {
    let mut s = session_with_line_links();
    one_step(&mut s, "guide.movePowerGuide", json!({"glyph": "B", "guide": line("zone", X_HEIGHT), "y": 530}));
    assert_eq!(x_height(&s), (500.0, 30.0));
    assert_eq!(ys(&s, "B"), vec![0.0, 530.0, 500.0, 0.0]);
    assert_eq!(ys(&s, "A"), STEM.iter().map(|p| p.1).collect::<Vec<_>>());
}

#[test]
fn a_locked_glyph_keeps_its_outline_when_a_metric_line_moves() {
    let mut s = session_with_line_links();
    run(&mut s, "glyph.toggleLocked", json!({"glyph": "B", "locked": true}));
    let out = one_step(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": line("metric", X_HEIGHT), "y": 520}));
    assert_eq!(out["glyphs"], json!(["A"]), "{out}");
    assert_eq!(out["skipped"][0]["glyph"], "B", "{out}");
    assert_eq!(ys(&s, "B"), ROUND.iter().map(|p| p.1).collect::<Vec<_>>());
}

#[test]
fn a_linked_metric_line_holds_its_nodes_when_a_guide_moves() {
    let mut s = session_with_line_links();
    let g = run(&mut s, "guide.add", json!({"glyph": "A", "y": 250, "angle": 0}))["guide"].clone();
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g]}));
    run(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": g, "y": 300}));
    assert_eq!(ys(&s, "A"), vec![0.0, 150.0, 300.0, 400.0, 500.0, 500.0, 0.0]);
}

#[test]
fn a_metric_line_move_beyond_the_coordinate_limit_is_refused() {
    let mut s = session_with_line_links();
    let move_to = |guide: Value, y: f64| json!({"glyph": "A", "guide": guide, "y": y});
    refused(&mut s, "guide.movePowerGuide", move_to(line("metric", X_HEIGHT), 1e12), "coordinate limit");
}

#[test]
fn the_setting_limits_which_kinds_take_links() {
    let mut s = session_with_bar();
    let g = vertical(&mut s, "A", 100.0);
    run(&mut s, "settings.set", json!({"id": "guides.powerGuideKinds", "value": "local, global"}));
    refused(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [line("metric", BASELINE)]}), "metric lines take no");
    refused(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g, line("zone", X_HEIGHT)]}), "zone lines take no");
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g]}));
    run(&mut s, "settings.set", json!({"id": "guides.powerGuideKinds", "value": "metric"}));
    refused(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g]}), "local lines take no");
    refused(&mut s, "guide.addPowerGuides", json!({"glyph": "A"}), "local lines take no");
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [line("metric", BASELINE)]}));
}

#[test]
fn line_links_are_unlinked_by_node_by_line_and_by_glyph() {
    let mut s = session_with_line_links();
    one_step(&mut s, "guide.unlinkPowerGuides", json!({"glyph": "A", "nodes": [[0, 4]]}));
    assert!(!line_links(&s).contains(&link(X_HEIGHT, false, "A", 4)));
    assert_eq!(line_links(&s).len(), 5);
    // Naming a line removes every glyph's links to it.
    let out = one_step(&mut s, "guide.unlinkPowerGuides", json!({"glyph": "A", "guides": [line("metric", X_HEIGHT)]}));
    assert_eq!(out["unlinked"], 2, "{out}");
    assert_eq!(line_links(&s).len(), 3);
    one_step(&mut s, "guide.unlinkPowerGuides", json!({"glyphs": ["B"]}));
    assert_eq!(line_links(&s), vec![link(BASELINE, false, "A", 0), link(BASELINE, false, "A", 6)]);
}

#[test]
fn line_links_follow_node_edits_renames_removals_and_the_metric_list() {
    let mut s = session_with_line_links();
    one_step(&mut s, "edit.delete", json!({"glyph": "A", "points": [[0, 1]]}));
    assert!(line_links(&s).contains(&link(X_HEIGHT, false, "A", 3)), "{:?}", line_links(&s));
    run(&mut s, "glyph.rename", json!({"glyph": "B", "newName": "B.alt"}));
    assert!(line_links(&s).contains(&link(X_HEIGHT, true, "B.alt", 1)));
    // Removing the ascender moves the later metrics up one place.
    one_step(&mut s, "font.metrics.remove", json!({"metric": 0}));
    assert!(line_links(&s).contains(&link(X_HEIGHT - 1, false, "A", 3)), "{:?}", line_links(&s));
    one_step(&mut s, "font.metrics.remove", json!({"metric": X_HEIGHT - 1}));
    assert!(line_links(&s).iter().all(|l| l.0 == BASELINE - 2), "{:?}", line_links(&s));
    let out = one_step(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A"]}));
    assert!(line_links(&s).is_empty(), "{out}");
    assert!(out["hintUpkeep"]["removed"][0].as_str().unwrap().contains("baseline line"), "{out}");
}

#[test]
fn line_links_follow_a_rename_a_node_edit_and_the_metric_list_in_one_step() {
    let mut s = session_with_line_links();
    let steps = json!([
        {"command": "glyph.rename", "params": {"glyph": "B", "newName": "B.alt"}},
        {"command": "edit.delete", "params": {"glyph": "B.alt", "points": [[0, 0]]}},
        {"command": "font.metrics.remove", "params": {"metric": 0}},
    ]);
    let out = one_step(&mut s, "command.batch", json!({"steps": steps}));
    let want = vec![
        link(X_HEIGHT - 1, false, "A", 4),
        link(X_HEIGHT - 1, false, "A", 5),
        link(X_HEIGHT - 1, false, "B.alt", 1),
        link(X_HEIGHT - 1, true, "B.alt", 0),
        link(BASELINE - 1, false, "A", 0),
        link(BASELINE - 1, false, "A", 6),
    ];
    assert_eq!(line_links(&s), want, "{out}");

    // A metric that gets another name while one before it goes.
    let mut s = session_with_line_links();
    let steps = json!([
        {"command": "font.metrics.set", "params": {"metric": X_HEIGHT, "name": "Low"}},
        {"command": "font.metrics.remove", "params": {"metric": 0}},
    ]);
    let before = line_links(&s);
    let out = one_step(&mut s, "command.batch", json!({"steps": steps}));
    let want: Vec<_> = before.into_iter().map(|(metric, zone, glyph, node)| (metric - 1, zone, glyph, node)).collect();
    assert_eq!(line_links(&s), want, "{out}");
}

#[test]
fn line_links_round_trip_through_glyphs_and_native_files() {
    let mut s = session_with_line_links();
    let want = guide_data::line_links(s.font().unwrap().default_master().unwrap());
    let text = glyphcraft_io_glyphs::write(s.font().unwrap()).unwrap();
    assert!(text.contains("com.glyphcraft.powerLineLinks"), "{text}");
    let back = glyphcraft_io_glyphs::read(&text).unwrap();
    assert_eq!(guide_data::line_links(back.default_master().unwrap()), want);
    let dir = glyphcraft_testkit::temp_dir("power-line-links");
    let path = dir.join("links.glyphcraft").to_string_lossy().into_owned();
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let mut opened = Session::new();
    run(&mut opened, "file.open", json!({ "path": path }));
    assert_eq!(guide_data::line_links(opened.font().unwrap().default_master().unwrap()), want);
}

#[test]
fn local_links_stay_on_their_nodes_when_glyphs_are_renamed_in_a_chain() {
    let mut s = session_with_bar();
    run(&mut s, "glyph.newGlyph", json!({"name": "A.alt"}));
    add_path(&mut s, "A.alt", &APART);
    for (glyph, x) in [("A", 100.0), ("A.alt", 500.0)] {
        let g = vertical(&mut s, glyph, x);
        run(&mut s, "guide.makePowerGuide", json!({"glyph": glyph, "guides": [g], "nodes": [[0, 1]]}));
    }
    // `A` takes the name that `A.alt`, with other paths and an equal link, gives up.
    let out = one_step(&mut s, "edit.findAndReplace", json!({"glyphs": ["A", "A.alt"], "find": "", "replace": ".alt"}));
    assert_eq!(linked(&s, "A.alt", &local_guide(&s, "A.alt", 0)), [(100.0, 100.0)], "{out}");
    assert_eq!(linked(&s, "A.alt.alt", &local_guide(&s, "A.alt.alt", 0)), [(500.0, 100.0)], "{out}");
}

#[test]
fn a_local_link_follows_its_node_when_one_step_renames_the_glyph_and_deletes_a_node() {
    let mut s = session_with_bar();
    let g = vertical(&mut s, "A", 300.0);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g], "nodes": [[0, 3]]}));
    let steps = json!([
        {"command": "glyph.rename", "params": {"glyph": "A", "newName": "A.alt"}},
        {"command": "edit.delete", "params": {"glyph": "A.alt", "points": [[0, 1]]}},
    ]);
    let out = one_step(&mut s, "command.batch", json!({"steps": steps}));
    assert_eq!(linked(&s, "A.alt", &local_guide(&s, "A.alt", 0)), [(300.0, 100.0)], "{out}");
}

#[test]
fn a_power_guide_keeps_its_nodes_when_it_is_made_global_and_local_again() {
    let mut s = session_with_bar();
    add_path(&mut s, "B", &BAR);
    let g = vertical(&mut s, "A", 100.0);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "A", "guides": [g], "nodes": [[0, 0], [0, 1]]}));
    let out = one_step(&mut s, "guide.makeGlobal", json!({"glyph": "A", "guides": [g]}));
    let g = out["selection"]["guides"][0].clone();
    assert_eq!(guide_data::links(&global_guide(&s, 0)), [Link::global("A", 0, 0), Link::global("A", 0, 1)]);
    // It moves its nodes still, and takes another glyph's.
    run(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "guide": g, "x": 80}));
    assert_eq!(xs(&s, "A")[..2], [80.0, 80.0]);
    run(&mut s, "guide.makePowerGuide", json!({"glyph": "B", "guides": [g], "nodes": [[0, 0]]}));
    one_step(&mut s, "guide.makeLocal", json!({"glyph": "A", "guides": [g]}));
    assert_eq!(guide_data::links(&local_guide(&s, "A", 0)), [Link::local(0, 0), Link::local(0, 1)], "B's node is not the layer's");
}

#[test]
fn a_pasted_power_guide_links_the_pasted_path() {
    // The guide links the bar, shape 1 of `A`; `B` has a path of its own.
    let mut s = session_with_links(&APART);
    add_path(&mut s, "B", &OVERLAPPING);
    let guide = json!({"scope": "local", "index": 0});
    let copied = run(&mut s, "edit.copy", json!({"glyph": "A", "shapes": [1], "guides": [guide]}))["json"].clone();
    one_step(&mut s, "edit.paste", json!({"glyph": "B", "json": copied}));
    assert_eq!(linked(&s, "B", &local_guide(&s, "B", 0)), LINKED);
    // Without the path, the guide is an ordinary one.
    let copied = run(&mut s, "edit.copy", json!({"glyph": "A", "guides": [guide]}))["json"].clone();
    run(&mut s, "edit.paste", json!({"glyph": "B", "json": copied}));
    assert!(!guide_data::is_power_guide(&local_guide(&s, "B", 1)));
}

/// Version 2 of the format has a metric list of its own, and so has a font merged from several: the links follow their
/// metrics there.
#[test]
fn line_links_follow_their_metrics_into_another_metric_list() {
    use glyphcraft_engine::model::MetricDef;
    use glyphcraft_engine::model::plist::{Number, Value as Plist};
    let mut font = session_with_line_links().font().unwrap().clone();
    let mut light = font.clone();
    std::sync::Arc::make_mut(&mut light.info).params.set("weightClass", Plist::Number(Number::int(300)));
    let of_kind = |font: &glyphcraft_engine::model::Font, master: usize| {
        let mut out: Vec<(String, bool, usize)> = guide_data::line_links(&font.masters[master])
            .into_iter()
            .map(|(l, link)| (font.metrics[l.metric].kind.clone(), l.zone, link.node))
            .collect();
        out.sort();
        out
    };
    let want = of_kind(&font, 0);
    // The same metrics, with one that version 2 cannot hold before them.
    font.metrics.edit().insert(0, MetricDef { name: Some("small".into()), ..MetricDef::new("x-height") });
    let master = &mut std::sync::Arc::make_mut(&mut font.masters)[0];
    master.metric_values.set(font.metrics[0].id, Default::default());
    guide_data::renumber_lines(master, |i| Some(i + 1));
    assert_eq!(of_kind(&font, 0), want);

    let mut v2 = font.clone();
    v2.source.glyphs_version = Some(2);
    let back = glyphcraft_io_glyphs::read(&glyphcraft_io_glyphs::write(&v2).unwrap()).unwrap();
    assert!(back.metrics.iter().all(|d| d.name.is_none()), "{:?}", back.metrics);
    assert_eq!(of_kind(&back, 0), want);

    let mut s = Session::new();
    s.add_document(light, None).unwrap();
    s.add_document(font, None).unwrap();
    run(&mut s, "font.mergeFontsToMasters", json!({"fonts": ["Untitled", "Untitled 2"]}));
    assert_eq!(of_kind(s.font().unwrap(), 1), want);
}

fn ys_of(s: &Session, glyph: &str, master: &str) -> Vec<f64> {
    match &s.font().unwrap().glyph(glyph).unwrap().layer(master).unwrap().shapes[0] {
        Shape::Path(p) => p.nodes.iter().map(|n| n.y).collect(),
        other => panic!("not a path: {other:?}"),
    }
}

#[test]
fn nodes_linked_to_global_guides_follow_them_in_every_glyph_of_their_master_also_after_saving() {
    let mut s = Session::with_document();
    let light = s.font().unwrap().default_master().unwrap().id.clone();
    for glyph in ["A", "B", "C"] {
        add_path(&mut s, glyph, &STEM);
    }
    let bold = run(&mut s, "font.master.duplicate", json!({"masters": [light]}))["masters"][0]["id"].as_str().unwrap().to_owned();
    for master in [&light, &bold] {
        let g = run(&mut s, "guide.addGlobal", json!({"glyph": "A", "layer": master, "y": 500}))["guide"].clone();
        for glyph in ["A", "B"] {
            run(&mut s, "guide.makePowerGuide", json!({"glyph": glyph, "layer": master, "guides": [g]}));
        }
    }
    let dir = glyphcraft_testkit::temp_dir("global-power-guides");
    let path = dir.join("guides.glyphcraft").to_string_lossy().into_owned();
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));

    let before: Vec<f64> = STEM.iter().map(|p| p.1).collect();
    let guide = json!({"scope": "global", "index": 0});
    let tops = |s: &Session, glyph: &str, master: &str| ys_of(s, glyph, master).into_iter().fold(0.0, f64::max);
    one_step(&mut s, "guide.movePowerGuide", json!({"glyph": "A", "layer": light, "guide": guide, "y": 520}));
    for glyph in ["A", "B"] {
        assert_eq!(tops(&s, glyph, &light), 520.0, "{glyph}");
        assert_eq!(ys_of(&s, glyph, &bold), before, "{glyph}: the other master has a guide of its own");
    }
    assert_eq!(ys_of(&s, "C", &light), before, "nothing is linked there");
    one_step(&mut s, "guide.movePowerGuide", json!({"glyph": "B", "layer": bold, "guide": guide, "y": 480}));
    for glyph in ["A", "B"] {
        assert_eq!((tops(&s, glyph, &light), tops(&s, glyph, &bold)), (520.0, 480.0), "{glyph}");
    }
}

#[test]
fn a_height_set_in_font_info_takes_the_nodes_linked_to_it_and_to_its_zone_along() {
    let mut s = session_with_line_links();
    one_step(&mut s, "font.master.setMetric", json!({"masters": [0], "metric": X_HEIGHT, "position": 520}));
    assert_eq!(ys(&s, "A"), vec![0.0, 130.0, 260.0, 390.0, 520.0, 520.0, 0.0]);
    assert_eq!(ys(&s, "B"), vec![0.0, 536.0, 520.0, 0.0]);
    one_step(&mut s, "font.master.setMetric", json!({"masters": [0], "metric": X_HEIGHT, "zone": 30}));
    assert_eq!((x_height(&s), ys(&s, "B")), ((520.0, 30.0), vec![0.0, 550.0, 520.0, 0.0]));
    one_step(&mut s, "font.master.setMetric", json!({"masters": [0], "metric": X_HEIGHT, "zone": 0}));
    assert_eq!(ys(&s, "B"), vec![0.0, 550.0, 520.0, 0.0], "a zone of nothing leaves its nodes");
}
