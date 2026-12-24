//! What is held, changed in Properties the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::kurbo::Point;
use egui::PointerButton;
use glyphcraft_engine::components::expressions::anchor_expressions;
use glyphcraft_model::{Alignment, Layer, Path, Shape};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use crate::canvas::camera::Camera;
use crate::places::testing::{drag, found, go, key, masters, reveal, started, steps};
use crate::testing::TestApp;

/// Edit at n, a box from (50, 0) to (450, 500) in both weights, in a window high enough for the whole of Properties.
fn edit() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.frames.screen(egui::vec2(1440.0, 2400.0));
    t.frames(6);
    t
}

/// n at a weight.
fn layer(t: &TestApp, weight: usize) -> &Layer {
    let font = t.app.session.font().unwrap();
    font.glyph("n").unwrap().layer(&font.masters[weight].id).unwrap()
}

/// The first path of n at a weight.
fn path(t: &TestApp, weight: usize) -> &Path {
    let Shape::Path(path) = &layer(t, weight).shapes[0] else { panic!("no path") };
    path
}

/// The points of the first path of n at a weight.
fn drawn(t: &TestApp, weight: usize) -> Vec<(f64, f64)> {
    path(t, weight).nodes.iter().map(|n| (n.x, n.y)).collect()
}

/// The point of n that stands at (x, y).
fn point(t: &TestApp, x: f64, y: f64) -> Item {
    Item::Point(0, drawn(t, 0).iter().position(|at| *at == (x, y)).unwrap())
}

fn hold(t: &mut TestApp, items: impl IntoIterator<Item = Item>) {
    t.app.tools.selection = Selection::from_items(items);
    t.frames(4);
}

/// Runs a command on n in both weights.
fn both(t: &mut TestApp, id: &str, params: Value) {
    for master in masters(&t.app.session) {
        let mut params = params.clone();
        params["glyph"] = json!("n");
        params["layer"] = json!(master);
        t.ok("engine.execute", json!({"command": id, "params": params}));
    }
    t.frames(4);
}

/// The highest control named `name` in the pane at the right, scrolled to where it shows; `field` asks for one to type in.
fn control(t: &mut TestApp, name: &str, field: bool) -> Value {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let at = |e: &Value, side: usize| e["rect"][side].as_f64().unwrap_or(f64::MIN);
    let fits = |e: &&Value| e["label"] == name && at(e, 0) > 1100.0 && (e["role"] == "textInput") == field;
    let found = all["elements"].as_array().unwrap().iter().filter(fits).min_by(|a, b| at(a, 1).total_cmp(&at(b, 1)));
    let id = found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone();
    reveal(t, &id);
    id
}

fn tap(t: &mut TestApp, name: &str) {
    let id = control(t, name, false);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

fn enter(t: &mut TestApp, name: &str, text: &str) {
    let id = control(t, name, true);
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
}

/// Opens the choice `name` and picks `what`, whose row may lie beside the pane.
fn choose(t: &mut TestApp, name: &str, what: &str) {
    tap(t, name);
    crate::places::testing::press(t, what);
}

#[test]
fn a_line_becomes_a_curve_and_back_in_both_weights() {
    let mut t = edit();
    let (a, b) = (point(&t, 50.0, 0.0), point(&t, 450.0, 0.0));
    hold(&mut t, [a, b]);
    let before = steps(&t);
    tap(&mut t, "Curve");
    assert_eq!([0, 1].map(|w| path(&t, w).nodes.len()), [6, 6], "one side has handles");
    assert_eq!(steps(&t), before + 1);
    let (a, b) = (point(&t, 50.0, 0.0), point(&t, 450.0, 0.0));
    hold(&mut t, [a, b]);
    tap(&mut t, "Straight line");
    assert_eq!([0, 1].map(|w| path(&t, w).nodes.len()), [4, 4]);
}

/// The path begins and ends at the point then, and looks as before.
#[test]
fn a_path_is_opened_at_a_point_in_both_weights() {
    let mut t = edit();
    let corner = point(&t, 450.0, 500.0);
    hold(&mut t, [corner]);
    let before = steps(&t);
    tap(&mut t, "Open here");
    assert_eq!(steps(&t), before + 1);
    for weight in [0, 1] {
        assert_eq!(layer(&t, weight).shapes.len(), 1);
        let (path, at) = (path(&t, weight), drawn(&t, weight));
        assert!(!path.closed && at.len() == 5, "{at:?}");
        assert_eq!((at[0], at[4]), ((450.0, 500.0), (450.0, 500.0)));
    }
}

#[test]
fn a_handle_takes_a_length_and_an_angle_in_its_weight() {
    let mut t = edit();
    let (a, b) = (point(&t, 50.0, 0.0), point(&t, 450.0, 0.0));
    hold(&mut t, [a, b]);
    tap(&mut t, "Curve");
    let (a, b) = (point(&t, 50.0, 0.0), point(&t, 450.0, 0.0));
    hold(&mut t, [a, b]);
    let bold = drawn(&t, 1);
    enter(&mut t, "Start: handle length", "100");
    assert!(drawn(&t, 0).contains(&(150.0, 0.0)), "{:?}", drawn(&t, 0));
    enter(&mut t, "Start: handle angle", "90");
    assert!(drawn(&t, 0).contains(&(50.0, 100.0)), "{:?}", drawn(&t, 0));
    assert_eq!(drawn(&t, 1), bold);
}

/// Sizes are tried until something else is held, and all of it is one step. Sharp gives the corner back.
#[test]
fn a_corner_is_rounded_while_its_size_changes() {
    let mut t = edit();
    let (sharp, before) = (drawn(&t, 0), steps(&t));
    let corner = point(&t, 450.0, 500.0);
    hold(&mut t, [corner.clone()]);
    tap(&mut t, "Round corner");
    enter(&mut t, "Corner size", "30");
    let small = drawn(&t, 0);
    assert_ne!(small, sharp);
    tap(&mut t, "Sharp corner");
    assert_eq!((drawn(&t, 0), steps(&t)), (sharp, before), "as if nothing had been tried");
    assert_eq!(t.app.tools.selection, Selection::from_items([corner.clone()]));

    tap(&mut t, "Round corner");
    enter(&mut t, "Corner size", "60");
    assert_ne!(drawn(&t, 0), small);
    let other = point(&t, 50.0, 0.0);
    hold(&mut t, [other]);
    assert_eq!(steps(&t), before + 1);
    assert_eq!(path(&t, 0).nodes.len(), path(&t, 1).nodes.len());
    assert!(!drawn(&t, 1).contains(&(450.0, 500.0)), "the other weight has it too");
}

/// A corner that was made, let go of and held again has its size, which goes to the weight that has the same one too. The
/// size ends where the corner does.
#[test]
fn a_corner_made_earlier_gets_another_size() {
    let mut t = edit();
    let corner = point(&t, 450.0, 500.0);
    hold(&mut t, [corner]);
    tap(&mut t, "Round corner");
    enter(&mut t, "Corner size", "60");
    let wanted = [drawn(&t, 0), drawn(&t, 1)];
    enter(&mut t, "Corner size", "30");
    let other = point(&t, 50.0, 0.0);
    hold(&mut t, [other]);

    let before = steps(&t);
    let arc = path(&t, 0).segments().into_iter().find(|seg| !seg.handles.is_empty()).unwrap();
    let handle = arc.handles[0];
    let arc = [Item::Point(0, arc.start), Item::Point(0, arc.end)];
    hold(&mut t, arc.clone());
    enter(&mut t, "Corner size", "60");
    assert_eq!(([drawn(&t, 0), drawn(&t, 1)], steps(&t)), (wanted, before + 1));
    assert_eq!(t.app.tools.selection, Selection::from_items(arc));
    // Half of the shorter side is 200: more gives no more.
    enter(&mut t, "Corner size", "900");
    assert!(drawn(&t, 0).contains(&(250.0, 500.0)) && drawn(&t, 0).contains(&(450.0, 300.0)), "{:?}", drawn(&t, 0));

    // Once its curve is another one it has no size any more.
    t.app
        .session
        .edit("bend", |font| {
            let glyph = &mut font.glyph_mut("n")?;
            if let Some(Shape::Path(path)) = glyph.layers[0].shapes.first_mut() {
                path.nodes[handle].x += 40.0;
            }
            Ok(())
        })
        .unwrap();
    t.frames(4);
    assert!(found(&mut t, "Corner size").is_none());
}

#[test]
fn a_width_takes_the_height_along_while_the_chain_is_on() {
    let mut t = edit();
    hold(&mut t, [Item::Shape(0)]);
    enter(&mut t, "W", "200");
    assert!(drawn(&t, 0).contains(&(250.0, 500.0)), "{:?}", drawn(&t, 0));
    tap(&mut t, "Width with height");
    enter(&mut t, "W", "100");
    assert!(drawn(&t, 0).contains(&(150.0, 250.0)), "{:?}", drawn(&t, 0));
}

/// What a line is goes to both weights, how thick it is stays in one.
#[test]
fn a_line_has_two_ends_and_a_thickness() {
    let mut t = edit();
    t.app
        .session
        .edit("open", |font| {
            for layer in &mut font.glyph_mut("n")?.layers {
                if let Some(Shape::Path(path)) = layer.shapes.first_mut() {
                    path.closed = false;
                }
            }
            Ok(())
        })
        .unwrap();
    t.frames(4);
    hold(&mut t, [Item::Shape(0)]);
    both(&mut t, "path.setStroke", json!({"shapes": [0], "width": 40, "capStart": "butt", "capEnd": "butt"}));
    choose(&mut t, "Start", "Round, inside");
    let ends = |t: &TestApp, w: usize| {
        let attrs = &path(t, w).info.attrs;
        (attrs.line_cap_start, attrs.line_cap_end)
    };
    assert_eq!(ends(&t, 0), ends(&t, 1));
    assert_ne!(ends(&t, 0).0, ends(&t, 0).1, "the other end stays flat");
    enter(&mut t, "Thickness", "70");
    assert_ne!(path(&t, 0).info.attrs.stroke_width, path(&t, 1).info.attrs.stroke_width);
}

#[test]
fn a_part_is_scaled_and_reset() {
    let mut t = edit();
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "component": "o", "allMasters": true}}));
    t.frames(4);
    let form = |t: &TestApp, w: usize| {
        let Shape::Component(part) = &layer(t, w).shapes[1] else { panic!("no part") };
        part.transform
    };
    let (plain, bold) = (form(&t, 0), form(&t, 1));
    hold(&mut t, [Item::Shape(1)]);
    enter(&mut t, "Width %", "50");
    assert_ne!(form(&t, 0), plain);
    assert_eq!(form(&t, 1), bold);
    tap(&mut t, "Reset");
    assert_eq!(form(&t, 0), plain);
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
    drag(t, PointerButton::Primary, from, from + egui::vec2(40.0, -30.0));
}

/// The part that is dragged moves in its weight, as one step; the chain says where weights differ and brings them together.
#[test]
fn a_part_beside_another_is_freed_by_a_drag() {
    let mut t = edit();
    built(&mut t, "pair", &["n", "o"]);
    let (before, was) = (steps(&t), placed(&t, "pair", 1));
    drag_from(&mut t, 700.0, 400.0);
    let now = placed(&t, "pair", 1);
    assert!(now[0].1 && now[0].0.0 > was[0].0.0 && now[0].0.1 > was[0].0.1, "{was:?} {now:?}");
    assert_eq!((now[1], steps(&t)), (was[1], before + 1));

    tap(&mut t, "Placed by hand in Regular, for you in the others. Press to have it placed for you in all.");
    assert_eq!((placed(&t, "pair", 1), steps(&t)), (was, before + 2));
    tap(&mut t, "Placed for you. Press to move it by hand.");
    assert_eq!(placed(&t, "pair", 1).map(|p| p.1), [true, true]);
}

/// An arrow does what a drag does: it moves a part beside others in its weight, and says why a held one stays.
#[test]
fn a_part_follows_the_arrows_as_it_follows_a_drag() {
    let mut t = edit();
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
    assert_eq!((placed(&t, "alone", 0), steps(&t)), (was, before));
    assert!(found(&mut t, "Placed for you.").is_some());
    crate::places::testing::press(&mut t, "Move it freely");
    key(&mut t, "ArrowUp", json!({}));
    let now = placed(&t, "alone", 0);
    assert_eq!((now[0].0, now[1].0), ((was[0].0.0, was[0].0.1 + 1.0), was[1].0));
}

/// A mark stays where its anchor holds it, and the pointer says so, with a way out.
#[test]
fn a_part_held_by_a_mark_place_says_so_when_it_is_dragged() {
    let mut t = edit();
    both(&mut t, "anchor.add", json!({"name": "top", "x": 200, "y": 500}));
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "sign"}}));
    for master in masters(&t.app.session) {
        let rect = json!({"glyph": "sign", "layer": master, "x": 150, "y": 520, "width": 100, "height": 80});
        t.ok("engine.execute", json!({"command": "path.addRectangle", "params": rect}));
        let anchor = json!({"glyph": "sign", "layer": master, "name": "_top", "x": 200, "y": 520});
        t.ok("engine.execute", json!({"command": "anchor.add", "params": anchor}));
    }
    built(&mut t, "signed", &["n", "sign"]);
    let (before, was) = (steps(&t), placed(&t, "signed", 1));
    assert_eq!(was.map(|p| p.0), [(0.0, -20.0); 2]);
    drag_from(&mut t, 175.0, 560.0);
    assert_eq!((placed(&t, "signed", 1), steps(&t)), (was, before));
    assert!(found(&mut t, "Held by top.").is_some());
    crate::places::testing::press(&mut t, "Move it freely");
    assert_eq!((placed(&t, "signed", 1).map(|p| p.1), steps(&t)), ([true, true], before + 1));
    assert!(found(&mut t, "Held by top.").is_none());
    drag_from(&mut t, 175.0, 560.0);
    assert_ne!(placed(&t, "signed", 1)[0].0, was[0].0);
}

/// The point numbers are measured from changes with a press on it, not with the keys that come after.
#[test]
fn the_nine_points_take_a_press_and_no_key() {
    let mut t = edit();
    let point = |t: &TestApp| t.app.view.palette.reference_point.clone();
    tap(&mut t, "Measured from: right");
    assert_eq!(point(&t), "right");
    for name in ["ArrowUp", "ArrowLeft", "Space", "Return"] {
        key(&mut t, name, json!({}));
    }
    assert_eq!(point(&t), "right");
}

/// Another part in its place, and none, in both weights, as a new part comes into both.
#[test]
fn a_part_is_changed_and_deleted_in_both_weights() {
    let mut t = edit();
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
    assert!([0, 1].iter().all(|w| layer(&t, *w).shapes.len() == 1) && t.app.tools.selection.is_empty());
}

#[test]
fn a_mark_place_is_renamed_in_both_weights_and_follows_a_formula() {
    let mut t = edit();
    both(&mut t, "anchor.add", json!({"name": "top", "x": 200, "y": 500}));
    hold(&mut t, [Item::Anchor("top".into())]);
    enter(&mut t, "Name", "ogonek");
    let names = |t: &TestApp, w: usize| layer(t, w).anchors.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
    assert_eq!([names(&t, 0), names(&t, 1)], [["ogonek"], ["ogonek"]]);
    assert_eq!(t.app.tools.selection, Selection::from_items([Item::Anchor("ogonek".into())]), "it is still held");

    enter(&mut t, "X", "width/2");
    let anchor = &layer(&t, 0).anchors[0];
    assert!(anchor_expressions(anchor).is_some() && (anchor.x - layer(&t, 0).width / 2.0).abs() <= 0.5, "{anchor:?}");
    enter(&mut t, "X", "120");
    let anchor = &layer(&t, 0).anchors[0];
    assert_eq!(anchor.x, 120.0);
    assert!(anchor_expressions(anchor).is_none_or(|e| e.x.is_none()), "a number ends the formula");
    assert_eq!(layer(&t, 1).anchors[0].x, 200.0);
}

/// The words, the lists and the pictures of other weights draw a letter from one store.
#[test]
fn what_is_cut_out_is_a_hole_wherever_the_letter_shows() {
    use std::rc::Rc;

    use craft::behavior::kurbo::Shape as _;

    use crate::places::shared::store::View;

    let mut t = edit();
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

/// A letter that is one open line has its thickness in words, lists and Checks, which draw from one store, and in the small
/// pictures of Layers.
#[test]
fn a_letter_of_one_line_shows_its_thickness_wherever_it_stands() {
    use std::rc::Rc;

    use craft::behavior::kurbo::Shape as _;

    use crate::places::edit::layers::behind::Behind;
    use crate::places::shared::store::{Drawn, View};

    let mut t = edit();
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
    let ends = drawn(&t, 0);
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

/// 0 as the width of two points stands them over each other in one step; a shape says why it cannot take it.
#[test]
fn a_width_of_zero_brings_points_to_one_line() {
    let mut t = edit();
    let (one, two) = (point(&t, 50.0, 0.0), point(&t, 450.0, 500.0));
    let before = steps(&t);
    hold(&mut t, [one, two]);
    enter(&mut t, "W", "0");
    let at: Vec<f64> = t.app.tools.selection.points.iter().map(|(_, n)| drawn(&t, 0)[*n].0).collect();
    assert!(at.len() == 2 && at[0] == at[1], "{at:?}");
    assert_eq!(steps(&t), before + 1);

    hold(&mut t, [Item::Shape(0)]);
    enter(&mut t, "H", "0");
    assert_eq!(steps(&t), before + 1);
    assert!(crate::places::testing::said(&mut t).to_string().contains("one line"));
}

/// An oval has four points, whatever its handles.
#[test]
fn handles_are_not_counted_as_points() {
    let mut t = edit();
    both(&mut t, "path.addEllipse", json!({"x": 150, "y": 100, "width": 200, "height": 300}));
    let count = layer(&t, 0).path(1).unwrap().nodes.len();
    assert_eq!(count, 12);
    hold(&mut t, (0..count).map(|n| Item::Point(1, n)));
    assert!(found(&mut t, "4 points").is_some());
    assert!(found(&mut t, "12 points").is_none());
}

/// One point has the sections that three have, no box of the window with panels.
#[test]
fn one_point_shows_the_same_kind_of_panel_as_several() {
    let mut t = edit();
    let (one, two) = (point(&t, 50.0, 0.0), point(&t, 450.0, 0.0));
    let mut more = |items: Vec<Item>| {
        hold(&mut t, items);
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        all["elements"].as_array().unwrap().iter().any(|e| e["label"] == "More")
    };
    assert!(!more(vec![one.clone()]));
    assert!(!more(vec![one, two]));
}

/// A letter with nothing in it says what it can be built from, in the words of a beginner, and brings what is missing.
#[test]
fn an_empty_letter_offers_what_it_can_be_built_from() {
    let mut t = edit();
    for name in ["oacute", "o-cy", "zhe-cy"] {
        t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": name}}));
    }
    let at = |t: &mut TestApp, glyph: &str| {
        go(t, json!({"place": "edit", "glyph": glyph}));
        t.frames(6);
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        let labels = all["elements"].as_array().unwrap().iter().filter_map(|e| e["label"].as_str().map(str::to_string));
        labels.filter(|l| l.ends_with("and build") || l.starts_with("Build from")).collect::<Vec<_>>()
    };
    let parts = |t: &TestApp, glyph: &str| {
        let font = t.app.session.font().unwrap();
        let base = |s: &Shape| if let Shape::Component(c) = s { Some(c.glyph.clone()) } else { None };
        let of = |id: &String| font.glyph(glyph).unwrap().layer(id).unwrap().shapes.iter().filter_map(base).collect::<Vec<_>>();
        masters(&t.app.session).iter().map(of).collect::<Vec<_>>()
    };
    assert!(at(&mut t, "zhe-cy").is_empty(), "nothing is known for it");

    assert_eq!(at(&mut t, "o-cy"), ["Build from o"]);
    tap(&mut t, "Build from o");
    assert_eq!(parts(&t, "o-cy"), [["o"], ["o"]]);

    assert_eq!(at(&mut t, "oacute"), ["Add acute accent and build"]);
    let before = steps(&t);
    tap(&mut t, "Add acute accent and build");
    assert_eq!((parts(&t, "oacute"), steps(&t)), (vec![vec!["o".to_string(), "acutecomb".to_string()]; 2], before + 1));
    assert!(crate::places::testing::said(&mut t).to_string().contains("acute accent"));
}

/// A letter built with an accent that is not drawn yet keeps the width of its letter, shows the accent as a small sign
/// where it will stand, and the message about it opens the accent.
#[test]
fn an_accent_that_is_not_drawn_is_a_small_sign_and_the_message_opens_it() {
    // The letter, its button, the accent, its character, what stands in the box (the accent alone, or its number), and
    // whether it stands there at every size.
    for (letter, button, mark, sign, told, always) in [
        ("oacute", "Add acute accent and build", "acutecomb", '\u{301}', "\u{B4}", true),
        ("odotbelow", "Add dot below and build", "dotbelowcomb", '\u{323}', "U+0323", false),
    ] {
        let mut t = edit();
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
        assert!(crate::places::testing::said(&mut t).is_null(), "{letter}");
    }
}

/// The list of components has the words of the button over it.
#[test]
fn the_list_of_components_is_called_as_its_button() {
    let mut t = edit();
    tap(&mut t, "Add Component\u{2026}");
    let picker = t.app.view.components.picker.as_ref().unwrap();
    assert_eq!(picker.title.as_deref(), Some("Add Component"));
}

/// What is typed or pressed in Properties changes the held weight, and with "Change every weight" the other one alike.
#[test]
fn the_switch_for_every_weight_reaches_the_numbers_and_the_turns() {
    let parts = |t: &TestApp| [0, 1].map(|w| layer(t, w).shapes.clone());
    // (what is held, the control, what is typed; a button without)
    for (item, name, text) in [
        (Item::Shape(0), "X", Some("70")),
        (Item::Shape(0), "W", Some("300")),
        (Item::Shape(0), "Rotate Clockwise", None),
        (Item::Shape(1), "Width %", Some("50")),
        (Item::Shape(1), "Angle", Some("20")),
        (Item::Shape(1), "Rotate Clockwise", None),
    ] {
        for on in [false, true] {
            let mut t = edit();
            t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "component": "o", "allMasters": true}}));
            t.ok("engine.execute", json!({"command": "transform.setSettings", "params": {"rotate": 30}}));
            t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
            hold(&mut t, [item.clone()]);
            let (before, was) = (steps(&t), parts(&t));
            match text {
                Some(text) => enter(&mut t, name, text),
                None => tap(&mut t, name),
            }
            let now = parts(&t);
            assert_ne!(now[0], was[0], "{name}");
            assert_eq!(now[1] != was[1], on, "{name}, the switch {on}");
            assert_eq!(steps(&t), before + 1, "{name}: one step");
        }
    }
}
