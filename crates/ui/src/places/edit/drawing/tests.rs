//! Draw, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::rc::Rc;

use craft::behavior::kurbo::Point;
use glyphcraft_model::Shape;
use serde_json::{Map, Value, json};

use crate::app::Msg;
use crate::canvas::camera::Camera;
use crate::places::shared::store::View;
use crate::places::testing::{chord, drag_with_space, element, enter, go, key, masters, pinch, said, sides, started, steps, swipe, wheel};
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

/// Clicks into the field `name` of the right pane: the list on the left has letters called X and Y.
fn click_in_pane(t: &mut TestApp, name: &str) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let left = |e: &Value| e["rect"][0].as_f64().unwrap_or(f64::MIN);
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name);
    let field = named.max_by(|a, b| left(a).total_cmp(&left(b))).unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
}

/// Types into the field `name` of the right pane and enters it.
fn enter_in_pane(t: &mut TestApp, name: &str, text: &str) {
    click_in_pane(t, name);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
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
    drag(&mut t, corner, corner - egui::vec2(30.0, 0.0));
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

/// A stem that comes from a part shows its thickness, but the letter has no points of its own to move there.
#[test]
fn a_thickness_is_offered_only_where_points_can_move() {
    let offered = |own: bool| {
        let mut t = started();
        for master in masters(&t.app.session) {
            t.ok("engine.execute", json!({"command": "edit.delete", "params": {"glyph": "n", "layer": master, "shapes": [0]}}));
            let mut stem = |glyph: &str, width: u32| {
                let params = json!({"glyph": glyph, "layer": master, "x": 60, "y": 0, "width": width, "height": 700});
                t.ok("engine.execute", json!({"command": "path.addRectangle", "params": params}));
            };
            // n gives the thickness of the small letters; i is a little thinner.
            stem("n", 90);
            stem(if own { "i" } else { "j" }, 86);
            if !own {
                let params = json!({"glyph": "i", "layer": master, "component": "j"});
                t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": params}));
            }
        }
        go(&mut t, json!({"place": "draw", "glyph": "i"}));
        t.frames(6);
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        all["elements"].as_array().unwrap().iter().any(|e| e["label"].as_str().is_some_and(|n| n.contains("make ")))
    };
    assert!(offered(true));
    assert!(!offered(false));
}

#[test]
fn a_version_is_kept_and_taken_back_in_every_weight() {
    let mut t = high("n");
    let drawn = points(&t, "n");
    press(&mut t, "Keep");
    let layers = |t: &TestApp| t.app.session.font().unwrap().glyph("n").unwrap().layers.len();
    assert_eq!(layers(&t), 4, "one more for each of the two weights");
    enter_in_pane(&mut t, "X", "90");
    assert_ne!(points(&t, "n"), drawn);
    press(&mut t, "Version 1");
    press(&mut t, "Use for the letter");
    assert_eq!(points(&t, "n"), drawn);
    assert_eq!(layers(&t), 4, "what it was is a version now");
}

#[test]
fn a_letter_is_mirrored_and_moved_as_a_whole() {
    let mut t = high("h");
    enter_in_pane(&mut t, "Y", "25");
    assert!(points(&t, "h").iter().all(|(_, y)| *y == 25.0 || *y == 525.0));
    let before = steps(&t);
    press(&mut t, "Mirror across");
    assert_eq!(steps(&t), before + 1);
}

#[test]
fn a_path_becomes_a_hole_and_a_line_in_every_weight() {
    let mut t = high("n");
    let corner = on_screen(&t, 50.0, 0.0);
    click(&mut t, corner);
    press(&mut t, "Cut out");
    press(&mut t, "Add thickness");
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
    enter_in_pane(&mut t, "X", "215");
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

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }
}

/// Presses at `from` and moves to `to` in small steps, the button still down.
fn pull(t: &mut TestApp, from: egui::Pos2, to: egui::Pos2) {
    t.frame_with(vec![egui::Event::PointerMoved(from)]);
    t.frame_with(vec![button(from, true)]);
    for part in 1..=20u8 {
        t.frame_with(vec![egui::Event::PointerMoved(from + (to - from) * (f32::from(part) / 20.0))]);
    }
}

fn drag(t: &mut TestApp, from: egui::Pos2, to: egui::Pos2) {
    pull(t, from, to);
    t.frame_with(vec![button(to, false)]);
    t.frames(3);
}

/// The place and the angle of each guide of n at the first weight.
fn guides(t: &TestApp) -> Vec<(f64, f64, f64)> {
    let font = t.app.session.font().unwrap();
    let guides = &font.glyph("n").unwrap().layer(&font.masters[0].id).unwrap().info.guides;
    guides.iter().map(|g| (g.x, g.y, g.angle)).collect()
}

/// A place on the ruler at the top and on the one at the left.
fn rulers(t: &TestApp) -> [egui::Pos2; 2] {
    let paper = t.app.view.canvas.rect;
    let middle = crate::places::shared::rulers::band() / 2.0;
    [egui::pos2(paper.center().x, paper.top() + middle), egui::pos2(paper.left() + middle, paper.center().y)]
}

/// The words painted in one frame: the text, where it stands, what it is clipped to.
fn words(t: &mut TestApp) -> Vec<(String, egui::Pos2, egui::Rect)> {
    t.frames.record_paint();
    t.frame();
    let mut paint = t.frames.take_paint().unwrap();
    // Nobody draws these frames; egui wants to be told that their textures are not needed.
    paint.textures_delta.clear();
    let word = |s: &egui::epaint::ClippedShape| match &s.shape {
        egui::Shape::Text(text) => Some((text.galley.job.text.clone(), text.pos, s.clip_rect)),
        _ => None,
    };
    paint.shapes.iter().filter_map(word).collect()
}

#[test]
fn the_rulers_count_from_the_baseline_up_with_every_tool() {
    let mut t = at("n");
    let paper = t.app.view.canvas.rect;
    let band = crate::places::shared::rulers::band();
    let inner = paper.min + egui::vec2(band, band);
    for tool in ["v", "p", "t"] {
        key(&mut t, tool, json!({}));
        t.frames(2);
        let zero = on_screen(&t, 0.0, 0.0);
        let words = words(&mut t);
        let top = |w: &&(String, egui::Pos2, egui::Rect)| w.2.bottom() <= inner.y + 0.5 && w.2.top() >= paper.top() - 0.5;
        assert!(words.iter().filter(top).any(|w| w.0 == "0" && (w.1.x - zero.x).abs() < 4.0), "{tool}: zero is at the letter's origin");
        let left: Vec<_> = words.iter().filter(|w| w.2.right() <= inner.x + 0.5 && w.2.left() >= paper.left() - 0.5).collect();
        assert!(left.iter().any(|w| w.0 == "0" && (w.1.y - zero.y).abs() < 4.0), "{tool}: zero is at the baseline");
        let minus: Vec<f32> = left.iter().filter(|w| w.0 == "\u{2212}").map(|w| w.1.y).collect();
        assert!(!minus.is_empty() && minus.iter().all(|y| *y > zero.y), "{tool}: only what is under the baseline is negative");
    }
    // The Text tool types: a drag from a ruler makes no guide.
    let ([top, _], to) = (rulers(&t), on_screen(&t, 240.0, 333.0));
    drag(&mut t, top, to);
    assert!(guides(&t).is_empty());
}

#[test]
fn the_names_of_the_heights_stand_clear_of_the_rulers() {
    let mut t = at("n");
    let paper = t.app.view.canvas.rect;
    let band = crate::places::shared::rulers::band();
    // The baseline moves up until it is under the ruler at the top.
    for from_top in [paper.height() / 2.0, band + 6.0, band / 2.0] {
        let up = on_screen(&t, 0.0, 0.0).y - paper.top() - from_top;
        t.app.view.canvas.center.y += f64::from(up) / t.app.view.canvas.zoom;
        t.frames(2);
        let words = words(&mut t);
        let name = words.iter().find(|w| w.0.eq_ignore_ascii_case("baseline"));
        assert_eq!(name.is_some(), from_top > band, "{from_top}: {words:?}");
        if let Some((_, at, _)) = name {
            assert!(at.x >= paper.left() + band && at.y >= paper.top() + band, "{from_top}: {at:?}");
        }
    }
}

#[test]
fn a_letter_at_the_edge_covers_no_name_of_a_height() {
    let mut t = in_word("n", "hhhnhhh");
    let inside = t.app.view.canvas.rect.left() + crate::places::shared::rulers::band();
    // A stem of an h, wherever it stands, passes under the names at one of these places.
    let mut covered = 0;
    for _ in 0..12 {
        t.app.view.canvas.center.x += 12.0 / t.app.view.canvas.zoom;
        t.frames(2);
        t.frames.record_paint();
        t.frame();
        let mut paint = t.frames.take_paint().unwrap();
        paint.textures_delta.clear();
        let shapes: Vec<_> = paint.shapes.iter().map(|s| &s.shape).collect();
        let name = shapes.iter().position(|s| matches!(s, egui::Shape::Text(w) if w.galley.job.text.eq_ignore_ascii_case("baseline")));
        let name = name.unwrap();
        let place = shapes[name].visual_bounding_rect();
        assert!(place.left() >= inside);
        assert!(matches!(shapes[name - 1], egui::Shape::Rect(ground) if ground.rect.contains_rect(place.shrink(1.0))), "it has a ground");
        let letter = |s: &&&egui::Shape| matches!(s, egui::Shape::Mesh(_) | egui::Shape::Path(_)) && s.visual_bounding_rect().intersects(place);
        covered += shapes[..name].iter().filter(letter).count();
        assert_eq!(shapes[name..].iter().filter(letter).count(), 0, "no letter is painted over it");
    }
    assert!(covered > 0, "a letter was behind the name");
}

#[test]
fn a_change_shows_between_the_drawings_without_laying_out_the_window_twice() {
    let mut t = at("n");
    let passes = |t: &TestApp| {
        let mut state = Map::new();
        crate::places::frame::inspect(&t.app, &mut state);
        state["places"]["passes"]["count"].as_u64().unwrap()
    };
    let medium = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        let weight = places.doc.as_ref().unwrap().weights.iter().find(|w| w.drawn.is_none()).unwrap().clone();
        let view = View { doc: Rc::clone(places.doc.as_ref().unwrap()), weight: 0, store: Rc::clone(&places.store) };
        view.letter_at(&weight, "n").width
    };
    let (before, was) = (medium(&t), passes(&t));
    let layers = masters(&t.app.session);
    for (i, layer) in layers.iter().enumerate() {
        let width = t.app.session.font().unwrap().glyph("n").unwrap().layer(layer).unwrap().width;
        t.app.sent.push(Msg::run("spacing.setWidth", json!({"glyphs": ["n"], "layer": layer, "value": width + 40.0})));
        t.frame();
        let shown = medium(&t);
        assert!((shown - before - 20.0 * (i + 1) as f64).abs() < 1.0, "{layer}: {before} became {shown}");
    }
    assert_eq!(passes(&t) - was, layers.len() as u64, "one pass for each frame");
}

#[test]
fn a_guide_follows_the_pointer_out_of_each_ruler_whatever_tool_is_on() {
    for tool in ["v", "p", "h"] {
        let mut t = at("n");
        key(&mut t, tool, json!({}));
        let on = t.app.view.tool;
        // Also at another size and after the paper was moved.
        t.app.view.canvas.zoom *= 0.7;
        t.app.view.canvas.center.x += 60.0;
        t.frames(2);
        let before = steps(&t);
        let ([top, left], to) = (rulers(&t), on_screen(&t, 640.0, 333.0));
        pull(&mut t, top, to);
        t.frame();
        let shown = guides(&t);
        assert_eq!((shown.len(), shown[0].1, shown[0].2), (1, 333.0, 0.0), "{tool}: it is there while the button is down");
        t.frame_with(vec![button(to, false)]);
        t.frames(3);
        assert_eq!((guides(&t), steps(&t)), (shown, before + 1), "{tool}");
        let to = on_screen(&t, 111.0, 250.0);
        drag(&mut t, left, to);
        let now = guides(&t);
        assert_eq!((now.len(), now[1].0, now[1].2), (2, 111.0, 90.0), "{tool}");
        assert_eq!((steps(&t), t.app.view.tool), (before + 2, on), "{tool}");
        t.ok("engine.execute", json!({"command": "edit.undo"}));
        assert_eq!(guides(&t).len(), 1, "{tool}");
    }
}

#[test]
fn a_guide_goes_back_with_escape_and_onto_its_ruler() {
    let mut t = at("n");
    let before = steps(&t);
    let ([top, _], to) = (rulers(&t), on_screen(&t, 240.0, 333.0));
    pull(&mut t, top, to);
    t.frame_with(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    t.frame_with(vec![egui::Event::PointerMoved(to + egui::vec2(0.0, 30.0))]);
    t.frame_with(vec![button(to + egui::vec2(0.0, 30.0), false)]);
    t.frames(3);
    assert_eq!((guides(&t).len(), steps(&t), place(&t).0), (0, before, "draw"));

    pull(&mut t, top, to);
    t.frame_with(vec![egui::Event::PointerMoved(top)]);
    t.frame();
    assert!(guides(&t).is_empty(), "gone while the pointer is on the ruler");
    t.frame_with(vec![button(top, false)]);
    t.frames(3);
    assert_eq!((guides(&t).len(), steps(&t)), (0, before));
}

#[test]
fn a_guide_is_moved_by_its_line_and_taken_out() {
    let mut t = at("n");
    let ([top, _], first) = (rulers(&t), on_screen(&t, 240.0, 333.0));
    drag(&mut t, top, first);
    let before = steps(&t);
    // Beside its knob, over the letter.
    let (from, to) = (on_screen(&t, 340.0, 333.0), on_screen(&t, 360.0, 420.0));
    drag(&mut t, from, to);
    assert_eq!((guides(&t), steps(&t)), (vec![(240.0, 420.0, 0.0)], before + 1), "it moves across itself and does not turn");
    let from = on_screen(&t, 340.0, 420.0);
    let away = on_screen(&t, 340.0, 200.0);
    pull(&mut t, from, away);
    key(&mut t, "Escape", json!({}));
    t.frame_with(vec![button(from, false)]);
    t.frames(3);
    assert_eq!((guides(&t), steps(&t)), (vec![(240.0, 420.0, 0.0)], before + 1), "Escape puts it back");
    drag(&mut t, from, top);
    assert_eq!((guides(&t).len(), steps(&t)), (0, before + 2), "let go on the ruler it is gone");
    t.ok("engine.execute", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(guides(&t), [(240.0, 420.0, 0.0)]);
    click(&mut t, from);
    key(&mut t, "Delete", json!({}));
    assert!(guides(&t).is_empty());
}

#[test]
fn a_pulled_guide_is_selected_and_can_be_given_to_every_letter() {
    let mut t = high("n");
    let ([top, _], to) = (rulers(&t), on_screen(&t, 240.0, 333.0));
    drag(&mut t, top, to);
    press(&mut t, "Every letter");
    let shared = t.app.session.font().unwrap().masters[0].guides.len();
    assert_eq!((guides(&t).len(), shared), (0, 1));
    press(&mut t, "This letter");
    key(&mut t, "Delete", json!({}));
    assert_eq!((guides(&t).len(), t.app.session.font().unwrap().masters[0].guides.len()), (0, 0));
}

#[test]
fn a_chosen_guide_has_fields_of_its_own() {
    let mut t = high("n");
    let ([top, _], to) = (rulers(&t), on_screen(&t, 240.0, 333.0));
    drag(&mut t, top, to);
    let edge = f64::from(t.app.view.canvas.rect.right());
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let in_pane = |name: &str| {
        all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name && e["rect"][0].as_f64().is_some_and(|x| x >= edge)).count()
    };
    // The old inspector's fields are not there, and a guide that lies has no X.
    assert_eq!((in_pane("Guide Y"), in_pane("X"), in_pane("Y")), (0, 0, 1));
    let before = steps(&t);
    enter_in_pane(&mut t, "Y", "250");
    enter_in_pane(&mut t, "Angle", "90");
    assert_eq!((guides(&t), steps(&t)), (vec![(240.0, 250.0, 90.0)], before + 2));
    enter_in_pane(&mut t, "X", "300");
    enter_in_pane(&mut t, "Name", "stem");
    press(&mut t, "Measure along it");
    let font = t.app.session.font().unwrap();
    let guide = &font.glyph("n").unwrap().layer(&font.masters[0].id).unwrap().info.guides[0];
    assert_eq!((guide.x, guide.name.as_deref(), guide.show_measurement), (300.0, Some("stem"), true));
}

#[test]
fn a_locked_guide_stays_and_says_so() {
    let mut t = at("n");
    let ([top, _], to) = (rulers(&t), on_screen(&t, 240.0, 333.0));
    drag(&mut t, top, to);
    let layer = masters(&t.app.session)[0].clone();
    let lock = json!({"glyph": "n", "layer": layer, "guides": [{"scope": "local", "index": 0}]});
    t.ok("engine.execute", json!({"command": "guide.lock", "params": lock}));
    t.frames(3);
    let before = steps(&t);
    let (from, to) = (on_screen(&t, 340.0, 333.0), on_screen(&t, 340.0, 420.0));
    drag(&mut t, from, to);
    assert_eq!((guides(&t), steps(&t)), (vec![(240.0, 333.0, 0.0)], before));
    assert!(said(&mut t).to_string().contains("locked"));
}

#[test]
fn an_anchor_a_box_and_a_shape_are_dragged_on_the_paper() {
    let mut t = started();
    let layer = masters(&t.app.session)[0].clone();
    let anchor = json!({"glyph": "n", "layer": layer, "name": "top", "x": 200, "y": 600});
    t.ok("engine.execute", json!({"command": "anchor.add", "params": anchor}));
    go(&mut t, json!({"place": "draw", "glyph": "n"}));
    t.frames(6);
    let before = steps(&t);
    let (from, to) = (on_screen(&t, 200.0, 600.0), on_screen(&t, 260.0, 640.0));
    drag(&mut t, from, to);
    let moved = {
        let font = t.app.session.font().unwrap();
        let a = &font.glyph("n").unwrap().layer(&layer).unwrap().anchors[0];
        (a.x, a.y)
    };
    assert_ne!(moved, (200.0, 600.0));
    assert_eq!(steps(&t), before + 1, "an anchor");
    let (from, to) = (on_screen(&t, -20.0, -40.0), on_screen(&t, 480.0, 540.0));
    drag(&mut t, from, to);
    assert_eq!((t.app.tools.selection.points.len(), steps(&t)), (4, before + 1), "a box around the points");
    key(&mut t, "o", json!({}));
    let (from, to) = (on_screen(&t, 100.0, 100.0), on_screen(&t, 300.0, 300.0));
    drag(&mut t, from, to);
    let shapes = t.app.session.font().unwrap().glyph("n").unwrap().layer(&layer).unwrap().shapes.len();
    assert_eq!((shapes, steps(&t)), (2, before + 2), "a rectangle");
}

#[test]
fn the_pointer_tells_what_the_tool_does() {
    use craft::behavior::CursorIcon;
    let mut t = at("n");
    let hover = |t: &mut TestApp, x: f64, y: f64| {
        let at = on_screen(t, x, y);
        t.frame_with(vec![egui::Event::PointerMoved(at)]);
        t.frames(2);
        t.app.tools.view.cursor
    };
    let ([top, _], to) = (rulers(&t), on_screen(&t, 240.0, 333.0));
    drag(&mut t, top, to);
    assert_eq!(hover(&mut t, 340.0, 333.0), CursorIcon::ResizeVertical, "a guide");
    assert_eq!(hover(&mut t, 50.0, 500.0), CursorIcon::Move, "a point");
    assert_eq!(hover(&mut t, 340.0, 200.0), CursorIcon::Default);
    for (letter, cursor) in [("p", CursorIcon::Crosshair), ("o", CursorIcon::Crosshair), ("h", CursorIcon::Grab), ("t", CursorIcon::Text)] {
        key(&mut t, letter, json!({}));
        assert_eq!(hover(&mut t, 340.0, 200.0), cursor, "{letter}");
    }
}

#[test]
fn letters_type_as_soon_as_the_text_tool_is_chosen() {
    let mut t = in_word("n", "ono");
    press(&mut t, "Type text");
    key(&mut t, "h", json!({}));
    let items = text(&mut t)["items"].clone();
    assert_eq!(items.as_array().unwrap().len(), 4, "{items}");
    assert!(items.as_array().unwrap().contains(&json!("h")), "{items}");
}

#[test]
fn the_paper_moves_and_zooms_by_hand_and_comes_back() {
    let mut t = at("n");
    let before = steps(&t);
    let corner = on_screen(&t, 50.0, 500.0);
    let near = |a: egui::Pos2, b: egui::Pos2| (a - b).length() < 1.0;

    // Space works before any click on the paper, and a drag from a point moves no point.
    drag_with_space(&mut t, corner, corner + egui::vec2(40.0, 30.0));
    let now = on_screen(&t, 50.0, 500.0);
    assert!(near(now, corner + egui::vec2(40.0, 30.0)), "{corner:?} {now:?}");
    swipe(&mut t, corner, egui::vec2(20.0, -30.0));
    let now = on_screen(&t, 50.0, 500.0);
    assert!(near(now, corner + egui::vec2(60.0, 0.0)), "{corner:?} {now:?}");
    click(&mut t, now);
    assert_eq!(t.app.tools.selection.points.len(), 1, "a click takes the point where it is now");
    let zoom = t.app.view.canvas.zoom;
    pinch(&mut t, now, 1.5);
    assert!(near(on_screen(&t, 50.0, 500.0), now), "the point under the pointer stays");
    assert!((t.app.view.canvas.zoom / zoom - 1.5).abs() < 0.01);
    wheel(&mut t, now, 1.0, egui::Modifiers::SHIFT);
    let aside = on_screen(&t, 50.0, 500.0);
    assert!(aside.x > now.x + 5.0 && (aside.y - now.y).abs() < 1.0, "Shift with the wheel goes sideways: {now:?} {aside:?}");

    // The keys of the View menu, which the canvas of the family has commands of its own for.
    let zoom = t.app.view.canvas.zoom;
    chord(&mut t, "=");
    assert!((t.app.view.canvas.zoom / zoom - crate::shell::view::ZOOM_STEP).abs() < 0.01);
    chord(&mut t, "-");
    assert!((t.app.view.canvas.zoom / zoom - 1.0).abs() < 0.01);
    chord(&mut t, "0");
    t.frames(4);
    let back = on_screen(&t, 50.0, 500.0);
    assert!(near(back, corner), "{corner:?} {back:?}");
    assert_eq!(steps(&t), before);
}

/// A number that has the keyboard leaves the wheel over the paper to the paper.
#[test]
fn the_paper_moves_while_a_number_is_typed() {
    let mut t = high("n");
    click_in_pane(&mut t, "X");
    let corner = on_screen(&t, 50.0, 500.0);
    swipe(&mut t, corner, egui::vec2(20.0, -30.0));
    let now = on_screen(&t, 50.0, 500.0);
    assert!((now - corner - egui::vec2(20.0, -30.0)).length() < 1.0, "{corner:?} {now:?}");
}

#[test]
fn enter_in_a_number_gives_the_keyboard_to_the_paper_and_tab_to_the_next_number() {
    let mut t = high("n");
    click_in_pane(&mut t, "X");
    t.ok("ui.text", json!({"text": "90"}));
    key(&mut t, "Tab", json!({}));
    t.ok("ui.text", json!({"text": "25"}));
    key(&mut t, "Return", json!({}));
    t.frames(2);
    let low = |points: Vec<(f64, f64)>| points.iter().fold((f64::MAX, f64::MAX), |a, p| (a.0.min(p.0), a.1.min(p.1)));
    assert_eq!(low(points(&t, "n")), (90.0, 25.0));
    let before = steps(&t);
    let corner = on_screen(&t, 90.0, 525.0);
    drag_with_space(&mut t, corner, corner + egui::vec2(40.0, 30.0));
    let now = on_screen(&t, 90.0, 525.0);
    assert!((now - corner - egui::vec2(40.0, 30.0)).length() < 1.0, "{corner:?} {now:?}");
    assert_eq!(steps(&t), before);
}
