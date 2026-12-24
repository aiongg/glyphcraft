//! Draw, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::kurbo::Point;
use glyphcraft_model::Shape;
use serde_json::{Value, json};

use crate::canvas::camera::Camera;
use crate::places::testing::{element, enter, go, key, masters, sides, started, steps};
use crate::testing::TestApp;

/// The window in Draw at `glyph`, once the letter stands where it stays.
fn at(glyph: &str) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "draw", "glyph": glyph}));
    t.frames(6);
    t
}

/// The window in Draw at `glyph` inside `word`.
fn in_word(glyph: &str, word: &str) -> TestApp {
    let mut t = started();
    let mut window = t.ok("ui.inspect", json!({}))["places"]["window"].clone();
    window["first"]["states"]["draw"] = json!({"word": word});
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"window": window}}));
    go(&mut t, json!({"place": "draw", "glyph": glyph}));
    t.frames(6);
    t
}

/// The window in Draw at `glyph`, high enough for the whole right pane.
fn high(glyph: &str) -> TestApp {
    let mut t = at(glyph);
    t.frames.screen(egui::vec2(1440.0, 2400.0));
    t.frames(4);
    t
}

fn press(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

fn text(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["editText"].clone()
}

/// Where the point `(x, y)` of the edited letter is on screen.
fn on_screen(t: &TestApp, x: f64, y: f64) -> egui::Pos2 {
    let top = t.app.models.canvas.glyph.as_ref().unwrap().ascender;
    Camera::new(t.app.view.canvas, top).to_screen(Point::new(x, y))
}

fn click(t: &mut TestApp, at: egui::Pos2) {
    t.ok("ui.click", json!({"x": at.x, "y": at.y}));
    t.frames(4);
}

fn place(t: &TestApp) -> (&'static str, String) {
    let slot = &t.app.places.as_ref().unwrap().first;
    (slot.place, slot.focus.glyph.to_string())
}

/// The points of the first path of `glyph` at the first master.
fn points(t: &TestApp, glyph: &str) -> Vec<(f64, f64)> {
    let font = t.app.session.font().unwrap();
    let layer = font.glyph(glyph).unwrap().layer(&font.masters[0].id).unwrap().clone();
    let path = layer.shapes.iter().find_map(|s| if let Shape::Path(p) = s { Some(p.clone()) } else { None }).unwrap();
    path.nodes.iter().map(|n| (n.x, n.y)).collect()
}

#[test]
fn the_letter_stands_in_a_word_and_a_click_on_its_neighbour_edits_that_one() {
    let mut t = in_word("n", "ono");
    let now = text(&mut t);
    assert_eq!((&now["items"], &now["current"], &now["shown"]), (&json!(["o", "n", "o"]), &json!("n"), &json!(true)));
    let paper = t.app.view.canvas.rect;
    let middle = on_screen(&t, 240.0, 250.0);
    assert!((middle.x - paper.center().x).abs() < 2.0, "the letter is in the middle: {middle:?} of {paper:?}");
    let stays = on_screen(&t, 0.0, 0.0);
    let neighbour = on_screen(&t, -200.0, 250.0);
    click(&mut t, neighbour);
    assert_eq!(place(&t), ("draw", "o".to_string()));
    assert_eq!(text(&mut t)["items"], json!(["o", "n", "o"]), "the word stays");
    let o = t.app.models.canvas.glyph.as_ref().unwrap().width;
    assert!((on_screen(&t, o, 0.0) - stays).length() < 1.0, "nothing moves on screen");
}

#[test]
fn a_point_is_dragged_and_nudged_each_as_one_step() {
    let mut t = at("n");
    let before = steps(&t);
    let corner = on_screen(&t, 50.0, 500.0);
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    t.frame_with(vec![egui::Event::PointerMoved(corner)]);
    t.frame_with(vec![button(corner, true)]);
    for by in [10.0, 20.0, 30.0] {
        t.frame_with(vec![egui::Event::PointerMoved(corner - egui::vec2(by, 0.0))]);
    }
    t.frame_with(vec![button(corner - egui::vec2(30.0, 0.0), false)]);
    t.frames(3);
    let dragged = points(&t, "n");
    assert!(dragged.iter().any(|(x, y)| *x < 40.0 && *y == 500.0), "{dragged:?}");
    assert_eq!(steps(&t), before + 1);
    key(&mut t, "ArrowUp", json!({}));
    assert!(points(&t, "n").iter().any(|(x, y)| *x < 40.0 && *y == 501.0), "{:?}", points(&t, "n"));
    assert_eq!(steps(&t), before + 2);
}

#[test]
fn letters_choose_tools_and_escape_goes_back_step_by_step() {
    let mut t = at("n");
    for (letter, tool) in [("p", "draw"), ("n", "pencil"), ("o", "rectangle"), ("o", "ellipse"), ("r", "measurement"), ("h", "hand"), ("v", "select")]
    {
        key(&mut t, letter, json!({}));
        assert_eq!(t.app.view.tool, tool, "{letter}");
    }
    key(&mut t, "p", json!({}));
    key(&mut t, "Escape", json!({}));
    assert_eq!(t.app.view.tool, "select");
    let corner = on_screen(&t, 50.0, 0.0);
    click(&mut t, corner);
    assert!(!t.app.tools.selection.is_empty());
    key(&mut t, "Escape", json!({}));
    assert!(t.app.tools.selection.is_empty());
    assert_eq!(place(&t).0, "draw");
    key(&mut t, "Escape", json!({}));
    assert_eq!(place(&t).0, "glyphs");
}

#[test]
fn the_keys_of_the_other_places_go_there() {
    let mut t = at("o");
    key(&mut t, "s", json!({}));
    assert_eq!(place(&t), ("space", "o".to_string()));
}

#[test]
fn a_word_of_ones_own_takes_the_letter_one_goes_to() {
    let mut t = in_word("o", "hoh");
    for (glyph, word) in [("o", json!(["h", "o", "h"])), ("n", json!(["h", "n", "h"])), ("h", json!(["h", "n", "h"]))] {
        go(&mut t, json!({"place": "draw", "glyph": glyph}));
        t.frames(3);
        assert_eq!(text(&mut t)["items"], word, "{glyph}");
    }
}

#[test]
fn a_change_goes_to_every_weight_together() {
    let mut t = at("n");
    key(&mut t, "a", json!({}));
    assert_eq!((t.app.view.display.match_when_editing, t.app.view.tool), (true, "selectAllLayers"));
    key(&mut t, "a", json!({}));
    assert_eq!((t.app.view.display.match_when_editing, t.app.view.tool), (false, "select"));
}

#[test]
fn the_numbers_under_the_letter_set_its_sides_and_its_width() {
    let mut t = at("n");
    let (_, width) = sides(&t, "n", 0);
    let before = steps(&t);
    enter(&mut t, "Left side", "70");
    assert_eq!(sides(&t, "n", 0), (70.0, width + 20.0));
    assert_eq!(sides(&t, "h", 0).0, 70.0, "h follows n");
    enter(&mut t, "Width", "600");
    assert_eq!(sides(&t, "n", 0), (70.0, 600.0));
    assert_eq!(steps(&t), before + 2);
}

#[test]
fn a_stem_takes_the_thickness_one_types_at_it() {
    let mut t = started();
    // A letter of one stem, 90 wide.
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "l"}}));
    for master in masters(&t.app.session) {
        let stem = json!({"glyph": "l", "layer": master, "x": 60, "y": 0, "width": 90, "height": 700});
        t.ok("engine.execute", json!({"command": "path.addRectangle", "params": stem}));
    }
    go(&mut t, json!({"place": "draw", "glyph": "l"}));
    t.frames(6);
    enter(&mut t, "First stem", "110");
    let xs: Vec<f64> = points(&t, "l").iter().map(|(x, _)| *x).collect();
    let (low, high) = xs.iter().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
    assert_eq!(high - low, 110.0, "{xs:?}");
}

#[test]
fn a_version_is_kept_and_taken_back_in_every_weight() {
    let mut t = high("n");
    let drawn = points(&t, "n");
    press(&mut t, "Keep");
    let layers = |t: &TestApp| t.app.session.font().unwrap().glyph("n").unwrap().layers.len();
    assert_eq!(layers(&t), 4, "one more for each of the two weights");
    enter(&mut t, "X", "90");
    assert_ne!(points(&t, "n"), drawn);
    press(&mut t, "Version 1");
    press(&mut t, "Go back to it");
    assert_eq!(points(&t, "n"), drawn);
    assert_eq!(layers(&t), 4, "what it was is a version now");
}

#[test]
fn a_letter_is_mirrored_and_moved_as_a_whole() {
    let mut t = high("h");
    enter(&mut t, "Y", "25");
    assert!(points(&t, "h").iter().all(|(_, y)| *y == 25.0 || *y == 525.0));
    let before = steps(&t);
    press(&mut t, "Mirror left to right");
    assert_eq!(steps(&t), before + 1);
}

#[test]
fn a_path_becomes_a_hole_and_a_line_in_every_weight() {
    let mut t = high("n");
    let corner = on_screen(&t, 50.0, 0.0);
    click(&mut t, corner);
    press(&mut t, "Cut out of the letter");
    press(&mut t, "Give it a thickness");
    let font = t.app.session.font().unwrap();
    for layer in &font.glyph("n").unwrap().layers {
        let Some(Shape::Path(path)) = layer.shapes.first() else { panic!("no path at {}", layer.id) };
        assert!(path.info.attrs.mask.is_some() && path.info.attrs.stroke_width.is_some(), "{}", layer.id);
    }
}

#[test]
fn an_anchor_and_a_part_are_chosen_in_the_pane() {
    let mut t = started();
    let layer = masters(&t.app.session)[0].clone();
    let anchor = json!({"glyph": "o", "layer": layer, "name": "top", "x": 200, "y": 500});
    t.ok("engine.execute", json!({"command": "anchor.add", "params": anchor}));
    go(&mut t, json!({"place": "draw", "glyph": "o"}));
    t.frames.screen(egui::vec2(1440.0, 2400.0));
    t.frames(6);
    press(&mut t, "top");
    assert!(t.app.tools.selection.anchors.contains("top"));
    enter(&mut t, "X", "215");
    let font = t.app.session.font().unwrap();
    assert_eq!(font.glyph("o").unwrap().layer(&layer).unwrap().anchors[0].x, 215.0);
}

#[test]
fn weights_opens_a_drawing_that_stands_beside_the_row() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    go(&mut t, json!({"place": "draw", "glyph": "n", "layer": bold}));
    assert_eq!(t.app.models.canvas.glyph.as_ref().unwrap().layer.id, bold);
    let add = json!({"glyphs": ["n"], "master": bold, "name": "try"});
    t.ok("engine.execute", json!({"command": "layers.addBackupLayer", "params": add}));
    let id = t.app.session.font().unwrap().glyph("n").unwrap().layers.iter().find(|l| l.info.name.as_deref() == Some("try")).unwrap().id.clone();
    go(&mut t, json!({"place": "draw", "glyph": "n", "layer": id}));
    t.frames(3);
    assert_eq!(t.app.models.canvas.glyph.as_ref().unwrap().layer.id, id);
}

#[test]
fn a_guide_is_pulled_out_of_a_ruler() {
    let mut t = at("n");
    let paper = t.app.view.canvas.rect;
    let (from, to) = (egui::pos2(paper.center().x, paper.top() + 5.0), on_screen(&t, 240.0, 300.0));
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    t.frame_with(vec![egui::Event::PointerMoved(from)]);
    t.frame_with(vec![button(from, true)]);
    for part in [0.3, 0.6, 1.0] {
        t.frame_with(vec![egui::Event::PointerMoved(from + (to - from) * part)]);
    }
    t.frame_with(vec![button(to, false)]);
    t.frames(3);
    let font = t.app.session.font().unwrap();
    let guides = &font.glyph("n").unwrap().layer(&font.masters[0].id).unwrap().info.guides;
    assert_eq!(guides.len(), 1);
}
