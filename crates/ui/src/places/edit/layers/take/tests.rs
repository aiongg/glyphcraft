//! Taking a version back, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::Shape;
use glyphcraft_tools::{Item, Selection};
use serde_json::json;

use crate::places::testing::{found, go, press, started, steps};
use crate::testing::TestApp;

/// The points of n at a weight.
fn drawn(t: &TestApp, weight: usize) -> Vec<(f64, f64)> {
    let font = t.app.session.font().unwrap();
    let layer = font.glyph("n").unwrap().layer(&font.masters[weight].id).unwrap();
    let Shape::Path(path) = &layer.shapes[0] else { panic!("no path") };
    path.nodes.iter().map(|n| (n.x, n.y)).collect()
}

fn hold(t: &mut TestApp, points: &[usize]) {
    t.app.tools.selection = Selection::from_items(points.iter().map(|node| Item::Point(0, *node)));
    t.frames(4);
}

/// Moves the first two points of n at the first weight.
fn change(t: &mut TestApp) {
    let master = t.app.session.font().unwrap().masters[0].id.clone();
    let params = json!({"glyph": "n", "layer": master, "points": [[0, 0], [0, 1]], "dx": 0, "dy": 30});
    t.ok("engine.execute", json!({"command": "selection.move", "params": params}));
    t.frames(3);
}

/// `was` with the points `back` as they were and the others as `now` has them.
fn mixed(now: &[(f64, f64)], was: &[(f64, f64)], back: &[usize]) -> Vec<(f64, f64)> {
    now.iter().enumerate().map(|(i, p)| if back.contains(&i) { was[i] } else { *p }).collect()
}

fn takes_back(t: &mut TestApp, version: &str) {
    let (was, bold) = (drawn(t, 0), drawn(t, 1));
    change(t);
    let now = drawn(t, 0);
    assert_ne!(now, was);
    let before = steps(t);
    press(t, version);
    assert!(found(t, "Use for 1 point").is_none(), "no point is chosen");
    hold(t, &[0]);
    press(t, "Use for 1 point");
    assert_eq!((drawn(t, 0), steps(t)), (mixed(&now, &was, &[0]), before + 1));
    hold(t, &[0, 1]);
    assert!(found(t, "Use for 2 points").is_some());
    press(t, "Use for the letter");
    assert_eq!((drawn(t, 0), drawn(t, 1), steps(t)), (was, bold, before + 2));
}

#[test]
fn chosen_points_or_the_whole_letter_come_back_from_a_version() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    press(&mut t, "Keep version");
    takes_back(&mut t, "Visibility Version 1");
}

#[test]
fn chosen_points_or_the_whole_letter_come_back_from_the_file() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-take-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = started();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Mine.glyphcraft")}}));
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    takes_back(&mut t, "Visibility Last saved");
    assert!(found(&mut t, "Visibility Last saved").is_none(), "the letter is as in the file");
    let _ = std::fs::remove_dir_all(&dir);
}
