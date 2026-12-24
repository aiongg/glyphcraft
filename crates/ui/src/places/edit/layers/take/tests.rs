//! Taking a version back, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::Shape;
use serde_json::json;

use crate::places::edit::layers::{is_version, name_of};
use crate::places::testing::{element, go, press, started, steps};
use crate::testing::TestApp;

/// The points of n at a master.
fn drawn(t: &TestApp, master: usize) -> Vec<(f64, f64)> {
    let font = t.app.session.font().unwrap();
    let layer = font.glyph("n").unwrap().layer(&font.masters[master].id).unwrap();
    let Shape::Path(path) = &layer.shapes[0] else { panic!("no path") };
    path.nodes.iter().map(|n| (n.x, n.y)).collect()
}

#[test]
fn a_version_moved_to_the_top_is_the_drawing_and_the_drawing_is_kept() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    press(&mut t, "New Version");
    let was = drawn(&t, 0);
    let master = t.app.session.font().unwrap().masters[0].id.clone();
    let params = json!({"glyph": "n", "layer": master, "points": [[0, 0], [0, 1]], "dx": 0, "dy": 30});
    t.ok("engine.execute", json!({"command": "selection.move", "params": params}));
    t.frames(3);
    assert_ne!(drawn(&t, 0), was);
    let (layers, done) = (t.app.session.font().unwrap().glyph("n").unwrap().layers.len(), steps(&t));
    let kept = t.app.session.font().unwrap().glyph("n").unwrap().layers.iter().rfind(|l| is_version(l)).map(|l| name_of(l).to_string()).unwrap();
    let row = element(&mut t, &kept);
    t.ok("ui.click", json!({"element": row, "button": "right"}));
    t.frames(4);
    press(&mut t, "Move to Top");
    let now = t.app.session.font().unwrap().glyph("n").unwrap().layers.len();
    assert_eq!((drawn(&t, 0), now, steps(&t)), (was, layers, done + 1));
}
