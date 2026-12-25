//! The drawing tools, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::rc::Rc;

use craft::behavior::kurbo::Point;
use glyphcraft_engine::Session;
use glyphcraft_model::{Alignment, Layer, Shape};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Map, Value, json};

use crate::app::Msg;
use crate::canvas::camera::Camera;
use crate::places::edit::texts::RECORD;
use crate::places::shared::store::View;
use crate::places::testing::{chord, drag_with_space, element, enter, font, found, go, key, masters, pinch, reveal, said, show, sides, steps, swipe};
use crate::testing::TestApp;

/// The window over `session` in Edit, with the letter `glyph` alone on the paper, open for drawing.
fn open(session: Session, glyph: &str) -> TestApp {
    sized(session, glyph, 500.0)
}

/// The same, the em `size` points high.
fn sized(session: Session, glyph: &str, size: f64) -> TestApp {
    shown(session, glyph, size, true)
}

/// [`sized`]; without `fit` the letter keeps its size on the paper.
fn shown(mut session: Session, glyph: &str, size: f64, fit: bool) -> TestApp {
    let texts = json!({"texts": [{"text": glyph, "size": size}]});
    session.execute("font.record.note", &json!({"name": RECORD, "value": texts})).unwrap();
    let mut t = TestApp::with(session);
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": glyph, "fit": fit}));
    t.frames(6);
    t
}

fn at(glyph: &str) -> TestApp {
    open(font(), glyph)
}

/// The same in a window high enough for the whole of Properties.
fn high(glyph: &str) -> TestApp {
    let mut t = at(glyph);
    t.frames.screen(egui::vec2(1440.0, 2400.0));
    t.frames(6);
    t
}

fn press(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Clicks into the highest number `name` of the pane at the right.
fn click_in_pane(t: &mut TestApp, name: &str) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let at = |e: &Value, side: usize| e["rect"][side].as_f64().unwrap_or(f64::MIN);
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name && e["role"] == "spinButton" && at(e, 0) > 1100.0);
    let field = named.min_by(|a, b| at(a, 1).total_cmp(&at(b, 1))).unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone();
    reveal(t, &field);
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
    let places = t.app.places.as_ref().unwrap();
    (places.first.place, places.glyph_of(&t.app.view.state, false).to_string())
}

/// The points of the first path of `glyph` at the first master.
fn points(t: &TestApp, glyph: &str) -> Vec<(f64, f64)> {
    let font = t.app.session.font().unwrap();
    let layer = font.glyph(glyph).unwrap().layer(&font.masters[0].id).unwrap().clone();
    let path = layer.shapes.iter().find_map(|s| if let Shape::Path(p) = s { Some(p.clone()) } else { None }).unwrap();
    path.nodes.iter().map(|n| (n.x, n.y)).collect()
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
fn a_change_goes_to_every_weight_together() {
    let mut t = at("n");
    key(&mut t, "E", json!({"cmd": true, "shift": true}));
    assert_eq!((t.app.view.display.match_when_editing, t.app.view.tool), (true, "selectAllLayers"));
    key(&mut t, "E", json!({"cmd": true, "shift": true}));
    assert_eq!((t.app.view.display.match_when_editing, t.app.view.tool), (false, "select"));
}

#[test]
fn the_numbers_under_the_letter_set_its_sides_and_its_width() {
    let mut t = at("n");
    show(&mut t, "view.showInfo");
    let (_, width) = sides(&t, "n", 0);
    let before = steps(&t);
    enter(&mut t, "Left side", "70");
    assert_eq!(sides(&t, "n", 0), (70.0, width + 20.0));
    assert_eq!(sides(&t, "h", 0).0, 70.0, "h follows n");
    enter(&mut t, "Width", "600");
    assert_eq!(sides(&t, "n", 0), (70.0, 600.0));
    assert_eq!(steps(&t), before + 2);
    enter(&mut t, "Width", "=o");
    assert_eq!([0, 1].map(|master| sides(&t, "n", master).1), [0, 1].map(|master| sides(&t, "o", master).1), "in every master");
    enter(&mut t, "Width", "=(n + H) / 2");
    assert_eq!(said(&mut t), "Not linked, set to 550");
    assert_eq!(sides(&t, "n", 0).1, 550.0);
}

#[test]
fn a_stem_takes_the_thickness_one_types_at_it() {
    let mut s = font();
    // A letter of one stem, 90 wide.
    for master in masters(&s) {
        let stem = json!({"glyph": "l", "layer": master, "x": 60, "y": 0, "width": 90, "height": 700});
        s.execute("path.addRectangle", &stem).unwrap();
    }
    let mut t = open(s, "l");
    assert_eq!(found(&mut t, "First stem"), None, "off at the start");
    press(&mut t, "Show Stems");
    enter(&mut t, "First stem", "110");
    let xs: Vec<f64> = points(&t, "l").iter().map(|(x, _)| *x).collect();
    let (low, high) = xs.iter().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
    assert_eq!(high - low, 110.0, "{xs:?}");
}

/// A stem that comes from a part shows its thickness, but the letter has no points of its own to move there.
#[test]
fn a_thickness_is_offered_only_where_points_can_move() {
    let offered = |own: bool| {
        let mut s = font();
        for master in masters(&s) {
            s.execute("edit.delete", &json!({"glyph": "n", "layer": master, "shapes": [0]})).unwrap();
            let mut stem = |glyph: &str, width: u32| {
                let params = json!({"glyph": glyph, "layer": master, "x": 60, "y": 0, "width": width, "height": 700});
                s.execute("path.addRectangle", &params).unwrap();
            };
            // n gives the thickness of the small letters; i is a little thinner.
            stem("n", 90);
            stem(if own { "i" } else { "j" }, 86);
            if !own {
                let params = json!({"glyph": "i", "layer": master, "component": "j"});
                s.execute("glyph.addComponent", &params).unwrap();
            }
        }
        let mut t = open(s, "i");
        press(&mut t, "Show Stems");
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        all["elements"].as_array().unwrap().iter().any(|e| e["label"].as_str().is_some_and(|n| n.contains("make ")))
    };
    assert!(offered(true));
    assert!(!offered(false));
}

#[test]
fn an_anchor_is_chosen_in_the_pane() {
    let mut t = high("o");
    let layer = masters(&t.app.session)[0].clone();
    let anchor = json!({"glyph": "o", "layer": layer, "name": "top", "x": 200, "y": 500});
    t.ok("engine.execute", json!({"command": "anchor.add", "params": anchor}));
    t.frames(4);
    // The new one is selected, and its form shows.
    assert!(t.app.view.selected().selection.anchors.contains("top"));
    enter_in_pane(&mut t, "Horizontal position", "215");
    let font = t.app.session.font().unwrap();
    assert_eq!(font.glyph("o").unwrap().layer(&layer).unwrap().anchors[0].x, 215.0);
}

#[test]
fn weights_opens_a_drawing_that_stands_beside_the_row() {
    let mut t = at("n");
    let bold = masters(&t.app.session)[1].clone();
    go(&mut t, json!({"place": "edit", "glyph": "n", "layer": bold}));
    t.frames(4);
    assert_eq!(t.app.models.canvas.glyph.as_ref().unwrap().layer.id, bold);
    let add = json!({"glyphs": ["n"], "master": bold, "name": "try"});
    t.ok("engine.execute", json!({"command": "layers.addBackupLayer", "params": add}));
    let id = t.app.session.font().unwrap().glyph("n").unwrap().layers.iter().find(|l| l.info.name.as_deref() == Some("try")).unwrap().id.clone();
    go(&mut t, json!({"place": "edit", "glyph": "n", "layer": id}));
    t.frames(4);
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

/// A place on the ruler at the top and on the one at the left, which show from then on.
fn rulers(t: &mut TestApp) -> [egui::Pos2; 2] {
    show(t, "view.showRulers");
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
    assert!(!t.app.view.display.rulers, "off until one asks for them");
    show(&mut t, "view.showRulers");
    let paper = t.app.view.canvas.rect;
    let band = crate::places::shared::rulers::band();
    let inner = paper.min + egui::vec2(band, band);
    for tool in ["v", "p", "o"] {
        key(&mut t, tool, json!({}));
        t.frames(2);
        let zero = on_screen(&t, 0.0, 0.0);
        let words = words(&mut t);
        let top = |w: &&(String, egui::Pos2, egui::Rect)| w.2.bottom() <= inner.y + 0.5 && w.2.top() >= paper.top() - 0.5;
        assert!(words.iter().filter(top).any(|w| w.0 == "0" && (w.1.x - zero.x).abs() < 4.0), "{tool}: zero is at the letter's origin");
        let left: Vec<_> = words.iter().filter(|w| w.2.right() <= inner.x + 0.5 && w.2.left() >= paper.left() - 0.5).collect();
        assert!(left.iter().any(|w| w.0 == "0" && (w.1.y - zero.y).abs() < 4.0), "{tool}: zero is at the baseline");
        let minus: Vec<f32> = left.iter().filter(|w| w.0.starts_with('\u{2212}')).map(|w| w.1.y).collect();
        assert!(!minus.is_empty() && minus.iter().all(|y| *y > zero.y), "{tool}: only what is under the baseline is negative");
    }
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
    for tool in ["v", "p"] {
        let mut t = at("n");
        key(&mut t, tool, json!({}));
        let on = t.app.view.tool;
        // Also at another size and after the paper was moved.
        let corner = on_screen(&t, 50.0, 500.0);
        pinch(&mut t, corner, 0.7);
        swipe(&mut t, corner, egui::vec2(20.0, -30.0));
        assert!((on_screen(&t, 50.0, 500.0) - corner - egui::vec2(20.0, -30.0)).length() < 1.0, "{tool}: the paper went along");
        let before = steps(&t);
        let ([top, left], to) = (rulers(&mut t), on_screen(&t, 640.0, 333.0));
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
    let ([top, _], to) = (rulers(&mut t), on_screen(&t, 240.0, 333.0));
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
    assert_eq!((guides(&t).len(), steps(&t), place(&t).0), (0, before, "edit"));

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
    let ([top, _], first) = (rulers(&mut t), on_screen(&t, 240.0, 333.0));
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
    let ([top, _], to) = (rulers(&mut t), on_screen(&t, 240.0, 333.0));
    drag(&mut t, top, to);
    press(&mut t, "All glyphs");
    let shared = t.app.session.font().unwrap().masters[0].guides.len();
    assert_eq!((guides(&t).len(), shared), (0, 1));
    press(&mut t, "This glyph");
    key(&mut t, "Delete", json!({}));
    assert_eq!(guides(&t).len(), 1, "after a press in Properties the key is not for the canvas");
    click(&mut t, to);
    key(&mut t, "Delete", json!({}));
    assert_eq!((guides(&t).len(), t.app.session.font().unwrap().masters[0].guides.len()), (0, 0));
}

#[test]
fn a_locked_guide_stays_and_says_so() {
    let mut t = at("n");
    let ([top, _], to) = (rulers(&mut t), on_screen(&t, 240.0, 333.0));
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

/// Select All, an arrow and Delete leave a locked path alone, also when it was selected before it was locked.
#[test]
fn no_key_reaches_a_locked_path() {
    let mut t = at("n");
    let layer = masters(&t.app.session)[0].clone();
    let other = json!({"glyph": "n", "layer": layer, "x": 100, "y": 600, "width": 100, "height": 100});
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": other}));
    t.frames(4);
    let left = |t: &TestApp| -> Vec<f64> {
        let font = t.app.session.font().unwrap();
        let shapes = &font.glyph("n").unwrap().layer(&masters(&t.app.session)[0]).unwrap().shapes;
        shapes.iter().filter_map(|s| if let Shape::Path(p) = s { p.nodes.iter().map(|n| n.x).reduce(f64::min) } else { None }).collect()
    };
    let before = left(&t);
    hold(&mut t, (0..2).flat_map(|shape| (0..4).map(move |node| Item::Point(shape, node))));
    let lock = t.app.session.edit("lock", |font| {
        if let Some(Shape::Path(p)) = font.glyph_mut("n")?.layer_mut(&layer).and_then(|l| l.shapes.get_mut(1)) {
            p.info.locked = true;
        }
        Ok(())
    });
    lock.unwrap();
    t.frames(4);
    key(&mut t, "ArrowRight", json!({}));
    assert_eq!(left(&t), [before[0] + 1.0, before[1]], "selected before it was locked");
    chord(&mut t, "a");
    key(&mut t, "ArrowRight", json!({}));
    assert_eq!(left(&t), [before[0] + 2.0, before[1]], "after Select All");
    hold(&mut t, [Item::Point(1, 0)]);
    assert!(t.app.view.selected().selection.is_empty(), "whoever selects it");
    chord(&mut t, "a");
    key(&mut t, "Delete", json!({}));
    assert_eq!(left(&t), [before[1]]);
}

#[test]
fn an_anchor_a_box_and_a_shape_are_dragged_on_the_paper() {
    let mut t = at("n");
    let layer = masters(&t.app.session)[0].clone();
    let anchor = json!({"glyph": "n", "layer": layer, "name": "top", "x": 200, "y": 600});
    t.ok("engine.execute", json!({"command": "anchor.add", "params": anchor}));
    t.frames(4);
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
    assert_eq!((t.app.view.selected().selection.points.len(), steps(&t)), (4, before + 1), "a box around the points");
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
    let ([top, _], to) = (rulers(&mut t), on_screen(&t, 240.0, 333.0));
    drag(&mut t, top, to);
    assert_eq!(hover(&mut t, 340.0, 333.0), CursorIcon::ResizeVertical, "a guide");
    assert_eq!(hover(&mut t, 50.0, 500.0), CursorIcon::Move, "a point");
    assert_eq!(hover(&mut t, 340.0, 200.0), CursorIcon::Default);
    for (letter, cursor) in [("p", CursorIcon::Crosshair), ("o", CursorIcon::Crosshair), ("e", CursorIcon::Crosshair)] {
        key(&mut t, letter, json!({}));
        assert_eq!(hover(&mut t, 340.0, 200.0), cursor, "{letter}");
    }
}

/// A number that has the keyboard leaves the wheel over the paper to the paper.
#[test]
fn the_paper_moves_while_a_number_is_typed() {
    let mut t = high("n");
    chord(&mut t, "a");
    click_in_pane(&mut t, "Horizontal position");
    let corner = on_screen(&t, 50.0, 500.0);
    // Down: a line smaller than half the paper stops at its upper edge.
    swipe(&mut t, corner, egui::vec2(20.0, 30.0));
    let now = on_screen(&t, 50.0, 500.0);
    assert!((now - corner - egui::vec2(20.0, 30.0)).length() < 1.0, "{corner:?} {now:?}");
}

#[test]
fn enter_in_a_number_gives_the_keyboard_to_the_paper_and_tab_to_the_next_number() {
    let mut t = high("n");
    t.ok("engine.execute", json!({"command": "infoBox.setReferencePoint", "params": {"point": "bottomLeft"}}));
    chord(&mut t, "a");
    click_in_pane(&mut t, "Horizontal position");
    t.ok("ui.text", json!({"text": "90"}));
    key(&mut t, "Tab", json!({}));
    t.frames(4);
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

/// n at a master.
/// With little room only the handles of a selected node are there to be taken; with more all of them.
#[test]
fn a_small_letter_has_only_the_handles_of_its_selected_node() {
    for (size, all) in [(180.0, false), (500.0, true)] {
        let mut s = font();
        for master in masters(&s) {
            let ring = json!({"glyph": "l", "layer": master, "x": 100, "y": 0, "width": 300, "height": 500});
            s.execute("path.addEllipse", &ring).unwrap();
        }
        let mut t = shown(s, "l", size, false);
        let left_out = |t: &TestApp| crate::app::context_menu::scene_of(&t.app).unwrap().0.hidden_handles.len();
        hold(&mut t, []);
        assert_eq!(left_out(&t), if all { 0 } else { 8 }, "{size}: nothing selected");
        let glyph = &t.app.models.canvas.glyph.as_ref().unwrap().layer;
        let Shape::Path(ring) = &glyph.shapes[0] else { panic!("a path") };
        let node = ring.nodes.iter().position(|n| n.on_curve()).unwrap();
        hold(&mut t, [Item::Point(0, node)]);
        assert_eq!(left_out(&t), if all { 0 } else { 6 }, "{size}: one node selected");
    }
}

fn layer(t: &TestApp, master: usize) -> &Layer {
    let font = t.app.session.font().unwrap();
    font.glyph("n").unwrap().layer(&font.masters[master].id).unwrap()
}

fn hold(t: &mut TestApp, items: impl IntoIterator<Item = Item>) {
    t.app.select(Selection::from_items(items));
    t.frames(4);
}

/// Runs a command on n in both masters.
fn both(t: &mut TestApp, id: &str, params: Value) {
    for master in masters(&t.app.session) {
        let mut params = params.clone();
        params["glyph"] = json!("n");
        params["layer"] = json!(master);
        t.ok("engine.execute", json!({"command": id, "params": params}));
    }
    t.frames(4);
}

/// Presses the button `name` in the pane at the right.
fn tap(t: &mut TestApp, name: &str) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let fits = |e: &&Value| e["label"] == name && e["rect"][0].as_f64().is_some_and(|x| x > 1100.0);
    let id = all["elements"].as_array().unwrap().iter().find(fits).unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone();
    reveal(t, &id);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// A letter `name` built of `parts` in both weights, open in Edit.
fn built(t: &mut TestApp, name: &str, parts: &[&str]) {
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": name}}));
    for part in parts {
        t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": name, "component": part, "allMasters": true}}));
    }
    go(t, json!({"place": "edit", "glyph": name}));
    t.frames(6);
}

/// Where a part of a letter stands at each weight, and whether it is placed by hand.
fn placed(t: &TestApp, glyph: &str, part: usize) -> [((f64, f64), bool); 2] {
    let font = t.app.session.font().unwrap();
    [0, 1].map(|w| {
        let Shape::Component(c) = &font.glyph(glyph).unwrap().layer(&font.masters[w].id).unwrap().shapes[part] else { panic!("no part") };
        let k = c.affine().as_coeffs();
        ((k[4], k[5]), c.info.alignment == Alignment::Disabled)
    })
}

/// Drags what stands at (x, y) of the open letter to the right and up.
fn drag_from(t: &mut TestApp, x: f64, y: f64) {
    let top = t.app.models.canvas.glyph.as_ref().unwrap().ascender;
    let from = Camera::new(t.app.view.canvas, top).to_screen(Point::new(x, y));
    drag(t, from, from + egui::vec2(40.0, -30.0));
}

/// The part that is dragged moves in its weight, as one step.
#[test]
fn a_part_beside_another_is_freed_by_a_drag() {
    let mut t = high("n");
    built(&mut t, "pair", &["n", "o"]);
    let (before, was) = (steps(&t), placed(&t, "pair", 1));
    drag_from(&mut t, 700.0, 400.0);
    let now = placed(&t, "pair", 1);
    assert!(now[0].1 && now[0].0.0 > was[0].0.0 && now[0].0.1 > was[0].0.1, "{was:?} {now:?}");
    assert_eq!((now[1], steps(&t)), (was[1], before + 1));
}

/// An arrow does what a drag does: it moves a part beside others in its weight, and says why a held one stays. One that is alone in
/// its letter goes up and down by itself, and along the line once it is let go of.
#[test]
fn a_part_follows_the_arrows_as_it_follows_a_drag() {
    let mut t = high("n");
    built(&mut t, "pair", &["n", "o"]);
    let (before, was) = (steps(&t), placed(&t, "pair", 1));
    hold(&mut t, [Item::Shape(1)]);
    key(&mut t, "ArrowRight", json!({}));
    let now = placed(&t, "pair", 1);
    assert_eq!((now[0], now[1], steps(&t)), (((was[0].0.0 + 1.0, was[0].0.1), true), was[1], before + 1));

    built(&mut t, "alone", &["n"]);
    let (before, was) = (steps(&t), placed(&t, "alone", 0));
    hold(&mut t, [Item::Shape(0)]);
    key(&mut t, "ArrowUp", json!({}));
    let up = (was[0].0.0, was[0].0.1 + 1.0);
    assert_eq!((placed(&t, "alone", 0), steps(&t)), ([(up, false), was[1]], before + 1));
    key(&mut t, "ArrowRight", json!({}));
    assert_eq!((placed(&t, "alone", 0), steps(&t)), ([(up, false), was[1]], before + 1));
    assert!(found(&mut t, "Placed automatically").is_some());
    press(&mut t, "Disable Automatic Alignment");
    key(&mut t, "ArrowRight", json!({}));
    let now = placed(&t, "alone", 0);
    assert_eq!((now[0].0, now[1].0), ((up.0 + 1.0, up.1), was[1].0));
}

/// Edit All Masters, on or off, by its shortcut: with it the Select All Layers tool is in use.
fn edit_all_masters(t: &mut TestApp, on: bool) {
    if on {
        key(t, "E", json!({"cmd": true, "shift": true}));
    }
    assert_eq!(t.app.view.display.match_when_editing, on);
}

/// A mark stays where its anchor holds it, and the pointer says so, with a way out: in the weight in use, and with Edit All
/// Masters in the weights built as it is.
#[test]
fn a_part_held_by_a_mark_place_says_so_when_it_is_dragged() {
    for (every, matches) in [(false, true), (true, true), (false, false), (true, false)] {
        let case = format!("every {every}, matches {matches}");
        let mut t = high("n");
        both(&mut t, "anchor.add", json!({"name": "top", "x": 200, "y": 500}));
        t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "sign"}}));
        for master in masters(&t.app.session) {
            let rect = json!({"glyph": "sign", "layer": master, "x": 150, "y": 520, "width": 100, "height": 80});
            t.ok("engine.execute", json!({"command": "path.addRectangle", "params": rect}));
            let anchor = json!({"glyph": "sign", "layer": master, "name": "_top", "x": 200, "y": 520});
            t.ok("engine.execute", json!({"command": "anchor.add", "params": anchor}));
        }
        built(&mut t, "signed", &["n", "sign"]);
        if !matches {
            let bold = masters(&t.app.session)[1].clone();
            t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "signed", "component": "o", "layer": bold}}));
            t.frames(4);
        }
        edit_all_masters(&mut t, every);
        let (before, was) = (steps(&t), placed(&t, "signed", 1));
        assert_eq!(was.map(|p| p.0), [(0.0, -20.0); 2], "{case}");
        drag_from(&mut t, 175.0, 560.0);
        assert_eq!((placed(&t, "signed", 1), steps(&t)), (was, before), "{case}");
        assert!(found(&mut t, "Placed by anchor top").is_some(), "{case}");
        press(&mut t, "Disable Automatic Alignment");
        let reaches = every && matches;
        assert_eq!((placed(&t, "signed", 1).map(|p| p.1), steps(&t)), ([true, reaches], before + 1), "{case}");
        assert!(found(&mut t, "Placed by anchor top").is_none(), "{case}");
        drag_from(&mut t, 175.0, 560.0);
        let now = placed(&t, "signed", 1);
        assert_ne!(now[0].0, was[0].0, "{case}");
        // The other weight moves by the same distance, or not at all.
        let moved = |w: usize| (now[w].0.0 - was[w].0.0, now[w].0.1 - was[w].0.1);
        assert_eq!(moved(1), if reaches { moved(0) } else { (0.0, 0.0) }, "{case}");
    }
}

/// With Edit All Masters a drag or an arrow frees a part beside another only in the weights in which it moves it.
#[test]
fn a_part_beside_another_is_freed_only_where_it_is_moved() {
    for matches in [true, false] {
        for by_arrow in [false, true] {
            let case = format!("matches {matches}, by arrow {by_arrow}");
            let mut t = high("n");
            built(&mut t, "pair", &["n", "o"]);
            // A drawing besides the parts, of the same shape in both weights or not; the parts are aligned all the same.
            for (weight, master) in masters(&t.app.session).into_iter().enumerate() {
                let draw = if weight == 1 && !matches { "path.addEllipse" } else { "path.addRectangle" };
                let at = json!({"glyph": "pair", "layer": master, "x": 1100, "y": 600, "width": 40, "height": 40});
                t.ok("engine.execute", json!({"command": draw, "params": at}));
                let parts = json!({"glyph": "pair", "layer": master, "components": [0, 1]});
                t.ok("engine.execute", json!({"command": "component.enableAutomaticAlignment", "params": parts}));
            }
            t.frames(4);
            edit_all_masters(&mut t, true);
            let was = placed(&t, "pair", 1);
            if by_arrow {
                t.app.select(Selection::from_items([Item::Shape(1)]));
                t.frames(2);
                key(&mut t, "ArrowUp", json!({}));
            } else {
                drag_from(&mut t, 700.0, 400.0);
            }
            let now = placed(&t, "pair", 1);
            assert!(now[0].1 && now[0].0 != was[0].0, "{case}: {was:?} {now:?}");
            assert_eq!((now[1].1, now[1].0 != was[1].0), (matches, matches), "{case}: {was:?} {now:?}");
        }
    }
}

/// Another part in its place, and none, in both weights, as a new part comes into both.
#[test]
fn a_part_is_changed_and_deleted_in_both_weights() {
    let mut t = high("n");
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "component": "o", "allMasters": true}}));
    t.frames(4);
    let parts = |t: &TestApp| {
        let base = |s: &Shape| if let Shape::Component(c) = s { Some(c.glyph.clone()) } else { None };
        [0, 1].map(|w| layer(t, w).shapes.iter().filter_map(base).collect::<Vec<_>>())
    };
    let before = steps(&t);
    let params = json!({"purpose": "baseGlyph", "glyph": "n", "layer": masters(&t.app.session)[0], "components": [1], "query": "h", "select": "h", "pick": true});
    t.ok("engine.execute", json!({"command": "editView.chooseGlyph", "params": params}));
    t.frames(4);
    assert_eq!((parts(&t), steps(&t)), ([vec!["h".to_string()], vec!["h".to_string()]], before + 1));
    hold(&mut t, [Item::Shape(1)]);
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert_eq!((parts(&t), steps(&t)), ([vec![], vec![]], before + 2));
    assert!([0, 1].iter().all(|w| layer(&t, *w).shapes.len() == 1) && t.app.view.selected().selection.is_empty());
}

/// The words, the lists and the pictures of other weights draw a letter from one store.
#[test]
fn what_is_cut_out_is_a_hole_wherever_the_letter_shows() {
    use craft::behavior::kurbo::Shape as _;

    let mut t = high("n");
    both(&mut t, "path.addRectangle", json!({"x": 150, "y": 100, "width": 200, "height": 300}));
    both(&mut t, "path.setMask", json!({"shapes": [1], "mask": true}));
    let places = t.app.places.as_ref().unwrap();
    let view = View { doc: Rc::clone(places.doc.as_ref().unwrap()), weight: 0, store: Rc::clone(&places.store) };
    for weight in 0..view.doc.weights.len() {
        view.at(weight).get("n");
    }
    view.store.fulfil(&mut t.app.session);
    for weight in 0..view.doc.weights.len() {
        let drawn = view.at(weight).get("n");
        let black = |x: f64| drawn.outline.winding(Point::new(x, 250.0)) != 0;
        assert_eq!((black(100.0), black(250.0), black(400.0)), (true, false, true), "weight {weight}");
    }
}

/// A letter with another form from 600 on shows it in Bold too, where a master lies, in the letter itself and as a part, and
/// its numbers stay those of the master.
#[test]
fn a_form_for_a_range_of_weights_shows_at_the_master_in_it() {
    let mut t = high("n");
    let made = t.app.session.execute("layers.setAlternate", &json!({"glyph": "n", "allMasters": true, "ranges": {"wght": {"min": 600}}}));
    made.unwrap();
    t.app
        .session
        .edit("another form", |font| {
            for layer in font.glyph_mut("n")?.layers.iter_mut().filter(|l| !l.info.attrs.axis_rules.is_empty()) {
                layer.shapes = vec![Shape::Path(glyphcraft_model::Path::rect(1000.0, 0.0, 1050.0, 100.0))];
                layer.width = 1234.0;
            }
            let around = Shape::Component(glyphcraft_model::Component::new("n", 0.0, 0.0));
            for layer in &mut font.glyph_mut("h")?.layers {
                layer.shapes = vec![around.clone()];
            }
            Ok(())
        })
        .unwrap();
    t.frames(4);
    let places = t.app.places.as_ref().unwrap();
    let view = View { doc: Rc::clone(places.doc.as_ref().unwrap()), weight: 0, store: Rc::clone(&places.store) };
    let drawn = |name: &str| view.doc.weights.iter().position(|w| w.drawn.as_deref() == Some(name)).unwrap();
    let ids = masters(&t.app.session);
    let (light, bold) = (view.at(drawn(&ids[0])), view.at(drawn(&ids[1])));
    let own = |view: &View, master: &str| {
        let font = &view.doc.font;
        crate::places::shared::store::Drawn::of(font, font.glyph("n").unwrap(), master)
    };
    for view in [&light, &bold] {
        for name in ["n", "h"] {
            view.get(name);
        }
    }
    view.store.fulfil(&mut t.app.session);
    for name in ["n", "h"] {
        assert_eq!(bold.get(name).bounds.map(|b| (b.x0, b.x1)), Some((1000.0, 1050.0)), "{name} in Bold");
        assert!(bold.switches(name) && bold.ready(name));
        assert_eq!(light.get(name).bounds, own(&light, &ids[0]).bounds, "{name} in Light");
        assert!(!light.switches(name));
    }
    assert_eq!(bold.get("n").width, 1234.0);
    let master = own(&bold, &ids[1]);
    assert_eq!((bold.own("n").width, bold.own("n").bounds), (master.width, master.bounds), "what a typed number changes");
    // The numbers of the master say so where the form that shows has others.
    let words = crate::places::glyphs::GlyphsWords::default();
    let note = |view: &View, name: &str| crate::places::glyphs::fields::notes_of(&[name.into()], view, &words);
    let [left, width, _] = note(&bold, "n");
    assert!(left.contains("1000") && width.contains("1234"), "{left}; {width}");
    assert_eq!(note(&light, "n"), <[String; 3]>::default());
    assert_eq!(note(&bold, "o"), <[String; 3]>::default());
}

/// A letter that is one open line has its thickness in words, lists and Checks, which draw from one store, and in the small
/// pictures of Layers.
#[test]
fn a_letter_of_one_line_shows_its_thickness_wherever_it_stands() {
    use craft::behavior::kurbo::Shape as _;

    use crate::places::edit::layers::behind::Behind;
    use crate::places::shared::store::Drawn;

    let mut t = high("n");
    t.app
        .session
        .edit("one line", |font| {
            for layer in &mut font.glyph_mut("n")?.layers {
                if let Some(Shape::Path(path)) = layer.shapes.first_mut() {
                    path.closed = false;
                    path.nodes.truncate(2);
                }
            }
            Ok(())
        })
        .unwrap();
    both(&mut t, "path.setStroke", json!({"shapes": [0], "width": 40}));
    let ends = points(&t, "n");
    let ((x0, y0), (x1, y1)) = (ends[0], ends[1]);
    let middle = Point::new((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let black = |drawn: &Drawn| drawn.bounds.is_some() && drawn.outline.winding(middle) != 0;

    let places = t.app.places.as_ref().unwrap();
    let doc = Rc::clone(places.doc.as_ref().unwrap());
    let weight = doc.weights.iter().position(|w| w.drawn.as_deref() == Some(masters(&t.app.session)[0].as_str())).unwrap();
    let view = View { doc: Rc::clone(&doc), weight, store: Rc::clone(&places.store) };
    assert!(black(&view.get("n")), "in words and lists");
    assert!(black(&Behind::default().outline(&doc.font, "n", &layer(&t, 0).id).unwrap()), "in Layers");
}

/// A letter with nothing in it says what it can be built from, in the words of a beginner, and brings what is missing.
#[test]
fn an_empty_letter_offers_what_it_can_be_built_from() {
    let mut t = high("n");
    for name in ["oacute", "o-cy", "zhe-cy"] {
        t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": name}}));
    }
    let at = |t: &mut TestApp, glyph: &str| {
        go(t, json!({"place": "edit", "glyph": glyph}));
        t.frames(6);
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        let labels = all["elements"].as_array().unwrap().iter().filter_map(|e| e["label"].as_str().map(str::to_string));
        labels.filter(|l| l.ends_with("and Create Composite") || l.starts_with("Create from")).collect::<Vec<_>>()
    };
    let parts = |t: &TestApp, glyph: &str| {
        let font = t.app.session.font().unwrap();
        let base = |s: &Shape| if let Shape::Component(c) = s { Some(c.glyph.clone()) } else { None };
        let of = |id: &String| font.glyph(glyph).unwrap().layer(id).unwrap().shapes.iter().filter_map(base).collect::<Vec<_>>();
        masters(&t.app.session).iter().map(of).collect::<Vec<_>>()
    };
    assert!(at(&mut t, "zhe-cy").is_empty(), "nothing is known for it");

    assert_eq!(at(&mut t, "o-cy"), ["Create from o"]);
    tap(&mut t, "Create from o");
    assert_eq!(parts(&t, "o-cy"), [["o"], ["o"]]);

    assert_eq!(at(&mut t, "oacute"), ["Add acute accent and Create Composite"]);
    let before = steps(&t);
    tap(&mut t, "Add acute accent and Create Composite");
    assert_eq!((parts(&t, "oacute"), steps(&t)), (vec![vec!["o".to_string(), "acutecomb".to_string()]; 2], before + 1));
    assert!(said(&mut t).to_string().contains("acute accent"));
}

/// A letter built with an accent that is not drawn yet keeps the width of its letter, shows the accent as a small sign
/// where it will stand, and the message about it opens the accent.
#[test]
fn an_accent_that_is_not_drawn_is_a_small_sign_and_the_message_opens_it() {
    // The letter, its button, the accent, its character, what stands in the box (the accent alone, or its number), and
    // whether it stands there at every size.
    for (letter, button, mark, sign, told, always) in [
        ("oacute", "Add acute accent and Create Composite", "acutecomb", '\u{301}', "\u{B4}", true),
        ("odotbelow", "Add dot below and Create Composite", "dotbelowcomb", '\u{323}', "U+0323", false),
    ] {
        let mut t = high("n");
        t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": letter}}));
        go(&mut t, json!({"place": "edit", "glyph": letter}));
        t.frames(6);
        tap(&mut t, button);
        t.frames(4);
        let widths = |name: &str| {
            let font = t.app.session.font().unwrap();
            masters(&t.app.session).iter().map(|id| font.glyph(name).unwrap().layer(id).unwrap().width).collect::<Vec<_>>()
        };
        assert_eq!(widths(letter), widths("o"), "{letter}");
        let parts = &t.app.models.canvas.glyph.as_ref().unwrap().components;
        let signs: Vec<_> = parts.iter().filter_map(|part| part.sign.as_ref()).map(|s| (s.character, s.mark)).collect();
        assert_eq!(signs, [(sign, true)], "{letter}");
        assert!(!t.frames.texts().iter().any(|run| run.text.ends_with(": empty")), "{letter}");
        // A number stands only where it can be read: in the box of a large letter, and not in that of a small one.
        let zoom = |t: &mut TestApp, id: &str| {
            t.ok("engine.execute", json!({"command": id, "params": {}}));
            t.frames(3);
            let glyph = t.app.models.canvas.glyph.as_ref().unwrap();
            let room = crate::canvas::paint::components::boxes(glyph, t.app.view.canvas)[0];
            let run = t.frames.texts().iter().find(|run| run.text == told && (always || room.contains(run.rect.center())));
            assert!(always || run.is_none_or(|run| run.rect.width() <= room.width()), "{letter}: wider than its box");
            (room.width(), run.is_some())
        };
        let (wide, stands) = zoom(&mut t, "view.zoomToActiveLayer");
        assert!(wide > 60.0 && stands, "{letter}: no {told} in a box of {wide}");
        let (wide, stands) = (0..40).map(|_| zoom(&mut t, "view.zoomOut")).find(|(wide, _)| *wide < 32.0).unwrap();
        assert!(wide > 10.0 && stands == always, "{letter}: {told} in a box of {wide}: {stands}");

        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let open = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Open").unwrap()["id"].clone();
        t.ok("ui.click", json!({"element": open}));
        t.frames(6);
        let shown = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
        assert_eq!((&shown["place"], &shown["glyph"]), (&json!("edit"), &json!(mark)), "{letter}");
        assert!(said(&mut t).is_null(), "{letter}");
    }
}

/// The list of components has the words of the button over it.
#[test]
fn the_list_of_components_is_called_as_its_button() {
    let mut t = high("n");
    tap(&mut t, "Add Component");
    t.frames(3);
    let all = t.ok("ui.elements", json!({"prefix": "Add Component"}));
    assert!(all["elements"].as_array().unwrap().iter().any(|e| e["role"] == "dialog" && e["label"] == "Add Component"), "{all}");
}
