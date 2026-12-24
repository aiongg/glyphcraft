//! Taking a version back, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::Shape;
use glyphcraft_tools::{Item, Selection};
use serde_json::json;

use crate::places::testing::{found, go, press, rect, started, steps};
use crate::shell::masters::shown_layer;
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

/// The id of the drawing of n on the canvas.
fn on_canvas(t: &TestApp) -> String {
    let font = t.app.session.font().unwrap();
    shown_layer(font, &t.app.view.layers, font.glyph("n").unwrap()).unwrap().id.clone()
}

/// A press on a version only shows it behind the drawing. Opening it and going back are said by a button, and neither
/// moves the list under the pointer.
#[test]
fn a_press_shows_a_version_behind_and_a_button_opens_it() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    press(&mut t, "Keep version");
    let master = on_canvas(&t);
    assert!(found(&mut t, "Open version").is_none(), "no version is chosen");
    press(&mut t, "Version 1");
    assert_eq!(on_canvas(&t), master);
    let row = rect(&mut t, "Version 1");
    press(&mut t, "Open version");
    assert_ne!(on_canvas(&t), master);
    assert_eq!(rect(&mut t, "Version 1"), row);
    assert!(found(&mut t, "Delete version").is_none(), "it is in the menu of the row");
    press(&mut t, "Back to drawing");
    assert_eq!((on_canvas(&t), rect(&mut t, "Version 1")), (master, row));
}

#[test]
fn chosen_points_or_the_whole_letter_come_back_from_a_version() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    press(&mut t, "Keep version");
    takes_back(&mut t, "Visibility Version 1");
}

/// The letter as it was last saved is offered only once a file has it, and while it differs from that.
#[test]
fn last_saved_stands_only_in_a_font_that_was_saved() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-last-saved-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    // (saved before, changed after that, offered)
    for (saves, changes, offered) in [(false, false, false), (false, true, false), (true, false, false), (false, true, true)] {
        if saves {
            t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Mine.glyphcraft")}}));
            t.frames(3);
        }
        if changes {
            change(&mut t);
        }
        let shown = ["Visibility Last saved", "Last saved"].map(|name| found(&mut t, name).is_some());
        assert_eq!(shown, [offered; 2], "saved {saves}, changed {changes}");
    }
    // A compiled font has the state it was opened in, until it is saved as a file of its own.
    let compiled = dir.join("Mine.ttf");
    t.app.session.execute("file.exportStatic", &json!({"destination": compiled})).unwrap();
    t.ok("engine.execute", json!({"command": "file.open", "params": {"path": compiled}}));
    t.frames(6);
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    for (saves, name, other) in [(false, "As opened", "Last saved"), (true, "Last saved", "As opened")] {
        if saves {
            t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Opened.glyphcraft")}}));
        }
        change(&mut t);
        let shown = [name, other].map(|name| [format!("Visibility {name}"), name.to_string()].map(|label| found(&mut t, &label).is_some()));
        assert_eq!(shown, [[true; 2], [false; 2]], "saved {saves}");
    }
    let _ = std::fs::remove_dir_all(&dir);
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
