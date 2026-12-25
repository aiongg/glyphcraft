//! What each door opens for what is selected, and why it is off.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use glyphcraft_model::LayerSide;
use glyphcraft_tools::{Item, Selection};
use glyphcraft_window::tabs::TabAct;

use super::*;
use crate::places::testing::{font, go, masters, started, steps};
use crate::testing::TestApp;

/// Places among the hints of i, and of l.
const FOOT: Item = Item::Hint(0);
const HEAD_LEFT: Item = Item::Hint(1);
const HEAD_RIGHT: Item = Item::Hint(2);
const OTHER: Item = Item::Hint(3);
const CAP: Item = Item::Hint(0);
const SEGMENT: Item = Item::Hint(1);
/// The parts of n, after its path.
const LETTER: Item = Item::Shape(1);
const MARK: Item = Item::Shape(2);

fn run(t: &mut TestApp, id: &str, params: Value) {
    t.ok("engine.execute", json!({"command": id, "params": params}));
}

/// Draws `name` in both masters.
fn draw(t: &mut TestApp, name: &str, closed: bool, points: &[(f64, f64)]) {
    if t.app.session.font().unwrap().glyph(name).is_none() {
        run(t, "glyph.newGlyph", json!({ "name": name }));
    }
    let nodes: Vec<Value> = points.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
    for master in masters(&t.app.session) {
        run(t, "path.addPath", json!({"glyph": name, "layer": master, "closed": closed, "nodes": nodes}));
    }
}

/// Edit, where i is a stem as high as the x-height with serifs on three corners and another shape on the fourth, l has a cap
/// and a segment component, and n an o and an accent.
fn drawn() -> TestApp {
    let mut t = started();
    draw(&mut t, "_corner.serif", false, &[(0.0, 60.0), (-40.0, 60.0), (-40.0, 0.0), (10.0, 0.0)]);
    draw(&mut t, "_corner.other", false, &[(0.0, 30.0), (-30.0, 0.0), (15.0, 0.0)]);
    draw(&mut t, "_cap.flat", false, &[(0.0, 20.0), (-40.0, 20.0), (-40.0, -30.0), (120.0, -30.0), (120.0, 20.0), (80.0, 20.0)]);
    draw(&mut t, "_segment.wave", false, &[(0.0, 0.0), (40.0, 30.0), (80.0, 0.0)]);
    for (anchor, x) in [("start", 0), ("end", 80)] {
        run(&mut t, "anchor.add", json!({"glyph": "_segment.wave", "name": anchor, "x": x, "y": 0}));
    }
    draw(&mut t, "acutecomb", true, &[(0.0, 550.0), (60.0, 550.0), (60.0, 700.0), (0.0, 700.0)]);
    for name in ["i", "l"] {
        draw(&mut t, name, true, &[(50.0, 0.0), (130.0, 0.0), (130.0, 500.0), (50.0, 500.0)]);
    }
    for (node, corner) in [(0, "_corner.serif"), (3, "_corner.serif"), (2, "_corner.serif"), (1, "_corner.other")] {
        run(&mut t, "cornerComponent.add", json!({"glyph": "i", "points": [[0, node]], "corner": corner}));
    }
    run(&mut t, "capComponent.add", json!({"glyph": "l", "points": [[0, 2], [0, 3]], "cap": "_cap.flat"}));
    run(&mut t, "segmentComponent.add", json!({"glyph": "l", "segments": [[0, 1]], "segmentGlyph": "_segment.wave"}));
    for part in ["o", "acutecomb"] {
        run(&mut t, "glyph.addComponent", json!({"glyph": "n", "component": part, "allMasters": true}));
    }
    t
}

fn hold(t: &mut TestApp, glyph: &str, items: &[Item]) {
    go(t, json!({"place": "edit", "glyph": glyph}));
    t.app.select(Selection::from_items(items.to_vec()));
}

/// [`hold`] in the background. Each side of a drawing has a selection of its own, so the side comes first.
fn hold_behind(t: &mut TestApp, glyph: &str, item: Item) {
    hold(t, glyph, &[]);
    t.app.tab(TabAct::Side(LayerSide::Background));
    t.app.select(Selection::from_items([item]));
}

/// The command the door `id` sends, or why it is refused, which the grey row says as well.
fn ask(t: &mut TestApp, id: &str) -> Result<CommandRef, String> {
    let done = steps(t);
    t.app.sent.clear();
    let answer = run_door(t, id, Value::Null);
    assert_eq!(lacks(&t.app, id), answer.as_ref().err().cloned(), "{id}");
    assert_eq!(steps(t), done, "{id} changes nothing");
    answer
}

fn run_door(t: &mut TestApp, id: &str, params: Value) -> Result<CommandRef, String> {
    super::run(&mut t.app, &CommandRef::with_params(id, params))?;
    match t.app.sent.pop() {
        Some(Msg::Shell(command)) => Ok(command),
        other => panic!("{id} sent {other:?}"),
    }
}

fn opens(step: Value) -> Result<CommandRef, String> {
    Ok(CommandRef::with_params("places.go", json!({"place": "change", "step": step})))
}

/// The door's command as the window carries it out: the panel and the view are there with its step.
#[test]
fn the_door_opens_the_view_with_its_step() {
    let mut t = drawn();
    t.frames.screen(egui::vec2(1440.0, 1600.0));
    hold(&mut t, "i", &[HEAD_LEFT]);
    t.frames(2);
    let done = steps(&t);
    run(&mut t, ADD, json!({}));
    t.frames(6);
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let all = all["elements"].as_array().unwrap();
    let lists = |name: &str| all.iter().filter(|e| e["label"] == name && e["role"] == "comboBox").map(|e| e["value"].clone()).collect::<Vec<_>>();
    assert!(lists("Shape").contains(&json!("_corner.serif")) && lists("Height").contains(&json!("x-height")), "{all:?}");
    assert!(all.iter().any(|e| e["label"] == "Left" && e["toggled"] == true), "the side it hangs on here");
    assert!(all.iter().any(|e| e["label"] == "Show Changes"), "the view lies over the canvas");
    assert_eq!(steps(&t), done);
}

/// A corner shape goes to other glyphs at the height it has here, on both sides or, higher up, on the side it has here, a stroke end at its height.
#[test]
fn a_shape_goes_to_other_glyphs_where_it_hangs_here() {
    let mut t = drawn();
    let corner = |part: &str, height: &str, side: &str| opens(json!({"kind": "shape", "part": part, "height": height, "source": "i", "side": side}));
    for (items, step) in [
        (vec![FOOT], corner("_corner.serif", "baseline", "both")),
        (vec![HEAD_LEFT], corner("_corner.serif", "xHeight", "left")),
        (vec![HEAD_RIGHT], corner("_corner.serif", "xHeight", "right")),
        (vec![HEAD_LEFT, HEAD_RIGHT], corner("_corner.serif", "xHeight", "both")),
        (vec![OTHER], corner("_corner.other", "baseline", "both")),
        // The node it hangs on.
        (vec![Item::Point(0, 3)], corner("_corner.serif", "xHeight", "left")),
    ] {
        hold(&mut t, "i", &items);
        assert_eq!(ask(&mut t, ADD), step, "{items:?}");
    }
    hold(&mut t, "l", &[CAP]);
    assert_eq!(ask(&mut t, ADD), opens(json!({"kind": "shape", "part": "_cap.flat", "height": "xHeight", "source": "l"})));
    hold(&mut t, "n", &[MARK]);
    assert_eq!(ask(&mut t, ADD), opens(json!({"kind": "accent", "part": "acutecomb"})));
}

/// Replace asks for the glyph, named after what is selected, and fixes what it is about.
#[test]
fn replace_opens_the_picker_for_every_kind_of_part() {
    let mut t = drawn();
    for (glyph, items, purpose, list, at, title) in [
        ("n", vec![LETTER], "baseGlyph", "components", json!([1]), "Replace Component"),
        ("n", vec![LETTER, MARK], "baseGlyph", "components", json!([1, 2]), "Replace Component"),
        ("i", vec![FOOT, HEAD_LEFT], "cornerGlyph", "corners", json!([0, 1]), "Replace Corner Shape"),
        ("l", vec![CAP], "capGlyph", "caps", json!([0]), "Replace Stroke End"),
        ("l", vec![SEGMENT], "segmentGlyph", "segmentComponents", json!([1]), "Replace Segment Component"),
    ] {
        hold(&mut t, glyph, &items);
        let command = ask(&mut t, REPLACE).unwrap();
        assert_eq!(command.id, crate::dialogs::glyph_picker::COMMAND);
        let p = &command.params;
        assert_eq!((&p["purpose"], &p[list], &p["title"], &p["glyph"]), (&json!(purpose), &at, &json!(title), &json!(glyph)));
    }
}

#[test]
fn a_door_that_is_off_says_why() {
    let mut t = drawn();
    let no = |why: &str| Err::<CommandRef, String>(why.to_string());
    for (glyph, items, add, replace) in [
        ("i", vec![], no(SELECT), Some(SELECT)),
        ("i", vec![Item::Shape(0)], no(SELECT), Some(SELECT)),
        // Older than the drawing.
        ("i", vec![Item::Hint(90), Item::Shape(90)], no(SELECT), Some(SELECT)),
        ("i", vec![FOOT, OTHER], no(ONE), None),
        ("n", vec![LETTER, MARK], no(ONE), None),
        ("n", vec![LETTER], no(NO_RULE), None),
        ("l", vec![SEGMENT], no(NO_RULE), None),
        ("l", vec![CAP, SEGMENT], no(KINDS), Some(KINDS)),
    ] {
        hold(&mut t, glyph, &items);
        assert_eq!(ask(&mut t, ADD), add, "{glyph} {items:?}");
        assert_eq!(ask(&mut t, REPLACE).err().as_deref(), replace, "{glyph} {items:?}");
    }

    hold(&mut t, "i", &[FOOT]);
    t.app.view.tool = crate::canvas::text::TEXT_TOOL;
    assert_eq!(ask(&mut t, ADD), no(SELECT));
    go(&mut t, json!({"place": "glyphs", "glyph": "i"}));
    t.app.select(Selection::from_items([FOOT]));
    assert_eq!(ask(&mut t, ADD), no(SELECT));

    let mut old = TestApp::with(font());
    assert_eq!(ask(&mut old, ADD), no("only the new window design has this"));
}

/// Adding leaves the glyph as it is, so a lock is no hindrance; replacing does not.
#[test]
fn a_locked_glyph_gives_its_shape_and_keeps_it() {
    let mut t = drawn();
    t.app
        .session
        .edit("lock", |font| {
            font.glyph_mut("i")?.info.locked = true;
            Ok(())
        })
        .unwrap();
    for (items, height, side) in [
        (vec![FOOT], "baseline", "both"),
        (vec![HEAD_LEFT], "xHeight", "left"),
        (vec![HEAD_RIGHT], "xHeight", "right"),
        (vec![HEAD_LEFT, HEAD_RIGHT], "xHeight", "both"),
    ] {
        hold(&mut t, "i", &items);
        let step = ask(&mut t, ADD).unwrap().params["step"].clone();
        assert_eq!((&step["height"], &step["side"]), (&json!(height), &json!(side)), "{items:?}");
        assert_eq!(ask(&mut t, REPLACE), Err("the glyph is locked: unlock it first".into()));
    }

    let master = masters(&t.app.session)[0].clone();
    run(&mut t, "component.lock", json!({"glyph": "n", "layer": master, "components": [2]}));
    let named = |parts: Value| json!({"glyph": "n", "layer": master, "components": parts});
    assert!(run_door(&mut t, ADD, named(json!([2]))).is_ok());
    assert_eq!(run_door(&mut t, REPLACE, named(json!([2]))), Err("the component is locked: unlock it first".into()));
    let both = run_door(&mut t, REPLACE, named(json!([1, 2]))).unwrap();
    assert_eq!(both.params["components"], json!([1]), "the locked one stays");
}

/// The places are looked for on closed paths only; on an open one the drawing says the side.
#[test]
fn a_shape_on_an_open_path_keeps_its_side() {
    let mut t = drawn();
    draw(&mut t, "r", false, &[(130.0, 0.0), (130.0, 500.0), (50.0, 500.0), (50.0, 0.0)]);
    for node in [2, 1] {
        run(&mut t, "cornerComponent.add", json!({"glyph": "r", "points": [[0, node]], "corner": "_corner.serif"}));
    }
    for (nth, side) in [(0, "left"), (1, "right")] {
        hold(&mut t, "r", &[Item::Hint(nth)]);
        let step = ask(&mut t, ADD).unwrap().params["step"].clone();
        assert_eq!((&step["height"], &step["side"]), (&json!("xHeight"), &json!(side)));
    }
}

/// The rows of the right click on `kinds`, by command.
fn right_click(t: &TestApp, kinds: &[&'static str]) -> Vec<(&'static str, Option<String>)> {
    let sections = crate::app::context_menu::sections(&t.app, kinds);
    sections.into_iter().flat_map(|s| s.items).map(|i| (i.command, i.disabled_reason)).collect()
}

/// The right click looks for the part in the drawing that is edited: here the foreground has nothing at its place.
#[test]
fn the_right_click_in_the_background_says_why() {
    let mut t = drawn();
    run(&mut t, "glyph.newGlyph", json!({"name": "pair"}));
    run(&mut t, "glyph.addComponent", json!({"glyph": "pair", "component": "o", "allMasters": true}));
    let master = masters(&t.app.session)[0].clone();
    run(&mut t, "path.selectionToBackground", json!({"glyph": "pair", "layer": master, "side": "foreground"}));
    t.app
        .session
        .edit("clear", |font| {
            font.glyph_mut("pair")?.layers.iter_mut().for_each(|layer| layer.shapes.clear());
            Ok(())
        })
        .unwrap();
    hold_behind(&mut t, "pair", Item::Shape(0));
    let rows = right_click(&t, &[crate::app::context_menu::COMPONENT]);
    for id in [ADD, REPLACE] {
        assert!(rows.contains(&(id, Some(BACKGROUND.into()))), "{rows:?}");
    }
}

/// Replace takes parts of one kind. With a serif held as well, Change Component Glyph is the way to the component.
#[test]
fn the_right_click_on_parts_of_two_kinds_still_changes_the_component() {
    let mut t = drawn();
    run(&mut t, "glyph.addComponent", json!({"glyph": "i", "component": "o", "allMasters": true}));
    hold(&mut t, "i", &[Item::Shape(1), FOOT]);
    let rows = right_click(&t, &[crate::app::context_menu::COMPONENT]);
    assert!(rows.contains(&(REPLACE, Some(KINDS.into()))) && rows.contains(&("component.setBaseGlyph", None)), "{rows:?}");
}

/// A part of the background is in no other glyph's drawing.
#[test]
fn the_background_has_no_door() {
    let mut t = drawn();
    let master = masters(&t.app.session)[0].clone();
    run(&mut t, "path.selectionToBackground", json!({"glyph": "n", "layer": master, "side": "foreground"}));
    hold_behind(&mut t, "n", MARK);
    assert_eq!(ask(&mut t, ADD), Err(BACKGROUND.into()));
    assert_eq!(ask(&mut t, REPLACE), Err(BACKGROUND.into()));
}

/// The second side of the window counts while it has the keys, and so does the font in front.
#[test]
fn the_side_and_the_font_in_front_count() {
    let mut t = drawn();
    hold(&mut t, "n", &[MARK]);
    go(&mut t, json!({"place": "edit", "glyph": "l", "second": true}));
    t.app.places.as_mut().unwrap().on_second = true;
    t.frames(4);
    t.app.select(Selection::from_items([CAP]));
    let step = ask(&mut t, ADD).unwrap().params["step"].clone();
    assert_eq!((&step["part"], &step["source"]), (&json!("_cap.flat"), &json!("l")));

    let mut t = drawn();
    hold(&mut t, "i", &[FOOT]);
    // It has no serifs, and the selection is still the one of the font before.
    t.app.session.add_document(font().font().unwrap().clone(), None).unwrap();
    assert_eq!(ask(&mut t, ADD), Err(SELECT.into()));
}

/// Explicit places need no selection, and wrong ones are refused.
#[test]
fn a_part_can_be_named() {
    let mut t = drawn();
    hold(&mut t, "n", &[]);
    let accent = opens(json!({"kind": "accent", "part": "acutecomb"}));
    assert_eq!(run_door(&mut t, ADD, json!({"components": [2]})), accent);
    assert_eq!(run_door(&mut t, ADD, json!({"glyph": "l", "hints": [0]})).unwrap().params["step"]["part"], "_cap.flat");
    for wrong in
        [json!({"components": [0]}), json!({"components": [9]}), json!({"hints": [0]}), json!({"glyph": "i"}), json!({"glyph": "none", "hints": [0]})]
    {
        assert!(run_door(&mut t, ADD, wrong.clone()).is_err(), "{wrong}");
    }
}

/// The right click on a component names what it replaces, and its Replace stands in for Change Component Glyph.
#[test]
fn the_right_click_on_a_component_has_both() {
    let mut t = drawn();
    run(&mut t, "glyph.newGlyph", json!({"name": "pair"}));
    run(&mut t, "glyph.addComponent", json!({"glyph": "pair", "component": "o", "allMasters": true}));
    go(&mut t, json!({"place": "edit", "glyph": "pair"}));
    t.frames(3);
    let menu = t.ok("ui.contextMenu.list", json!({"x": 250, "y": 250}));
    let items: Vec<Value> = menu["sections"].as_array().unwrap().iter().flat_map(|s| s["items"].as_array().unwrap().clone()).collect();
    let item = |id: &str| items.iter().find(|i| i["command"] == id);
    let (add, replace) = (item(ADD).unwrap(), item(REPLACE).unwrap());
    assert_eq!((&add["label"], &add["enabled"], &add["disabled_reason"]), (&json!("Add to Other Glyphs…"), &json!(false), &json!(NO_RULE)));
    assert_eq!((&replace["label"], &replace["enabled"]), (&json!("Replace Component…"), &json!(true)));
    assert!(item("component.setBaseGlyph").is_none());

    t.ok("ui.contextMenu.invoke", json!({"command": REPLACE}));
    t.frames(4);
    let picker = t.app.view.components.picker.clone().unwrap();
    assert_eq!(picker.from.as_deref(), Some("o"));
}

/// All Glyphs… hands the glyph that was chosen to Batch Edit and changes nothing; This Glyph changes this glyph alone.
#[test]
fn the_picker_replaces_here_or_everywhere() {
    let picker = |t: &mut TestApp, params: Value| {
        t.app.apply_msg(Msg::Shell(CommandRef::with_params(crate::dialogs::glyph_picker::COMMAND, params)))?;
        Ok::<Option<Msg>, String>(t.app.sent.pop())
    };
    let mut t = drawn();
    hold(&mut t, "n", &[LETTER]);
    let open = ask(&mut t, REPLACE).unwrap();
    assert_eq!(picker(&mut t, open.params.clone()), Ok(None));
    let first = t.app.view.components.picker.clone().unwrap();
    assert_eq!((first.results[0].name.as_str(), first.selected.as_deref()), ("o", None), "it stands first, and nothing is chosen");
    let before = Arc::clone(&t.app.session.doc().unwrap().font);
    assert!(picker(&mut t, json!({"everywhere": true})).is_err(), "nothing is highlighted");
    assert!(picker(&mut t, json!({"select": "o", "everywhere": true})).is_err(), "it is the glyph that is replaced");
    assert!(picker(&mut t, json!({"select": "_corner.serif", "everywhere": true})).is_err(), "a corner shape is no component");
    assert!(t.app.view.components.picker.is_some());
    let sent = picker(&mut t, json!({"select": "H", "everywhere": true})).unwrap();
    assert_eq!(sent, Some(Msg::Shell(opens(json!({"kind": "replace", "from": "o", "part": "H"})).unwrap())));
    assert!(Arc::ptr_eq(&before, &t.app.session.doc().unwrap().font) && t.app.view.components.picker.is_none());

    picker(&mut t, open.params.clone()).unwrap();
    let Some(Msg::Run(here)) = picker(&mut t, json!({"select": "H", "pick": true})).unwrap() else { panic!("no command") };
    assert_eq!((here.id.as_str(), &here.params["glyph"], &here.params["base"]), ("component.setBaseGlyph", &json!("n"), &json!("H")));

    // The font changed under it.
    picker(&mut t, open.params.clone()).unwrap();
    t.app.view.components.picker.as_mut().unwrap().from = Some("gone".into());
    assert!(picker(&mut t, json!({"select": "H", "everywhere": true})).is_err());
    assert!(t.app.view.components.picker.is_some(), "it stays open");

    // Parts that draw with different glyphs, and a pick for one master, have no other glyphs.
    for params in [json!({"components": [1, 2]}), json!({"components": [1], "matchLayers": false})] {
        let mut all = open.params.clone();
        all.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        picker(&mut t, all).unwrap();
        assert_eq!(t.app.view.components.picker.as_ref().unwrap().from, None, "{params}");
        assert!(picker(&mut t, json!({"select": "H", "everywhere": true})).is_err());
    }
}
