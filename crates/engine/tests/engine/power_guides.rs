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
