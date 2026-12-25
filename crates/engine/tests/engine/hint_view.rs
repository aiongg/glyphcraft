//! The TrueType Instructor's view state and the interpolation axis in the session (H11.view.2): the commands that set
//! them, the queries and commands that take their defaults from them, their events, and what they leave alone.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::hinting::{Direction, tt_instructions};
use glyphcraft_engine::model::{Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn instructor(s: &mut Session) -> Value {
    s.query("view.getDisplayOptions", &json!({})).unwrap()["instructor"].clone()
}

/// `I` with two rectangles.
fn drawn() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)), Shape::Path(Path::rect(300.0, 0.0, 400.0, 700.0))];
        Ok(())
    })
    .unwrap();
    s
}

fn directions(s: &Session) -> Vec<Direction> {
    let layer = s.font().unwrap().glyph("I").unwrap().layer("m01").unwrap();
    tt_instructions(layer).unwrap().into_iter().map(|(_, t)| t.direction).collect()
}

#[test]
fn pixel_size_intent_and_point_numbers_stay_in_the_session_without_an_undo_step() {
    let mut s = drawn();
    let steps = s.doc().unwrap().history.undo.len();
    assert_eq!(
        instructor(&mut s),
        json!({"direction": "vertical", "ppm": 12, "pointIndexes": false, "pixelPreview": true, "intent": "grayscale", "instance": null, "selected": null})
    );
    run(&mut s, "hint.tt.setPixelSize", json!({"ppm": 4}));
    assert_eq!(run(&mut s, "hint.tt.decreasePixelSize", json!({}))["ppm"], 4, "held at the smallest");
    assert_eq!(run(&mut s, "hint.tt.increasePixelSize", json!({}))["ppm"], 5);
    run(&mut s, "hint.tt.setPixelSize", json!({"ppm": 400}));
    assert_eq!(run(&mut s, "hint.tt.increasePixelSize", json!({}))["ppm"], 400, "held at the largest");
    run(&mut s, "hint.tt.setRenderingIntent", json!({"intent": "cleartype"}));
    run(&mut s, "hint.tt.showPointIndexes", json!({}));
    for bad in [json!({}), json!({"ppm": 3}), json!({"ppm": 401}), json!({"ppm": 12.5}), json!({"ppm": "12"})] {
        assert!(s.execute("hint.tt.setPixelSize", &bad).is_err(), "{bad}");
    }
    assert!(s.execute("hint.tt.setRenderingIntent", &json!({"intent": "mono"})).is_err());
    let now = instructor(&mut s);
    assert_eq!((&now["ppm"], &now["intent"], &now["pointIndexes"]), (&json!(400), &json!("cleartype"), &json!(true)));
    assert_eq!(s.doc().unwrap().history.undo.len(), steps);
}

#[test]
fn new_instructions_take_the_direction_unless_one_is_given() {
    let mut s = drawn();
    run(&mut s, "hint.tt.toggleDirection", json!({}));
    run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, 0]]}));
    run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, 1]], "direction": "vertical"}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(directions(&s), [Direction::Horizontal]);
    assert_eq!(instructor(&mut s)["direction"], "horizontal", "undo leaves the view state");
    assert!(s.execute("hint.tt.toggleDirection", &json!({"direction": "diagonal"})).is_err());
}

#[test]
fn instruction_selection_is_checked_whole_and_cleared_by_a_direction_change() {
    let mut s = drawn();
    for node in [0, 1, 2] {
        run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, node]]}));
    }
    let select = |s: &mut Session, params: Value| run(s, "hint.tt.selectInstructions", params)["selected"]["instructions"].clone();
    assert_eq!(select(&mut s, json!({"glyph": "I", "instructions": [2, 0]})), json!([0, 2]));
    assert_eq!(select(&mut s, json!({"glyph": "I", "instructions": [0, 1], "mode": "toggle"})), json!([1, 2]));
    assert_eq!(select(&mut s, json!({"glyph": "I", "instructions": [2], "mode": "remove"})), json!([1]));
    for bad in [
        json!({"glyph": "I", "instructions": [0, 9]}),
        json!({"glyph": "I", "instructions": [-1]}),
        json!({"glyph": "nope", "instructions": []}),
        json!({"glyph": "I", "layer": "m99", "instructions": []}),
        json!({"glyph": "I", "instructions": [0], "mode": "invert"}),
        json!({"instructions": [0]}),
    ] {
        assert!(s.execute("hint.tt.selectInstructions", &bad).is_err(), "{bad}");
    }
    assert_eq!(instructor(&mut s)["selected"]["instructions"], json!([1]));
    assert_eq!(run(&mut s, "hint.tt.selectInstructions", json!({"instructions": []}))["selected"], Value::Null, "needs no open tab");
    select(&mut s, json!({"glyph": "I", "instructions": [1]}));
    run(&mut s, "hint.tt.toggleDirection", json!({}));
    assert_eq!(instructor(&mut s)["selected"], Value::Null);
    let e = s.execute("hint.tt.selectInstructions", &json!({"glyph": "I", "instructions": [0]})).unwrap_err().to_string();
    assert!(e.contains("vertical"), "{e}");
}

/// The selected instructions are the same ones after an edit of the list, and Undo brings back one that went.
#[test]
fn selected_instructions_stay_selected_when_the_list_changes() {
    let mut s = drawn();
    for node in [0, 1, 2] {
        run(&mut s, "hint.tt.snapPoint", json!({"glyph": "I", "nodes": [[0, node]]}));
    }
    run(&mut s, "hint.tt.selectInstructions", json!({"glyph": "I", "instructions": [1, 2]}));
    let selected = |s: &mut Session| instructor(s)["selected"]["instructions"].clone();
    run(&mut s, "hint.tt.deleteInstructions", json!({"glyph": "I", "instructions": [0]}));
    assert_eq!(selected(&mut s), json!([0, 1]));
    run(&mut s, "hint.tt.deleteInstructions", json!({"glyph": "I", "instructions": [0]}));
    assert_eq!(selected(&mut s), json!([0]));
    for expected in [json!([0, 1]), json!([1, 2])] {
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(selected(&mut s), expected);
    }
    // Between the steps of a batch as well.
    run(&mut s, "hint.tt.selectInstructions", json!({"glyph": "I", "instructions": [1]}));
    let steps = json!([
        {"command": "hint.tt.deleteInstructions", "params": {"glyph": "I", "instructions": [0]}},
        {"command": "hint.tt.selectInstructions", "params": {"glyph": "I", "instructions": [], "mode": "add"}},
    ]);
    run(&mut s, "command.batch", json!({"steps": steps}));
    assert_eq!(selected(&mut s), json!([0]));
}

#[test]
fn the_previewed_instance_must_exist() {
    let mut s = drawn();
    let reply = run(&mut s, "hint.tt.showPixelPreview", json!({}));
    assert_eq!(reply["pixelPreview"], false);
    assert!(s.execute("hint.tt.showPixelPreview", &json!({"instance": "Poster"})).is_err());
    assert!(s.execute("hint.tt.showPixelPreview", &json!({"instance": "#99"})).is_err());
    assert_eq!(instructor(&mut s)["pixelPreview"], false, "a refused request changed nothing");
    let reply = run(&mut s, "hint.tt.showPixelPreview", json!({"instance": "master"}));
    assert_eq!((&reply["pixelPreview"], &reply["instance"]), (&json!(true), &Value::Null));
}

#[test]
fn a_change_is_an_event_and_the_axis_must_be_one_of_the_font() {
    let mut s = drawn();
    run(&mut s, "font.axes.add", json!({"name": "Weight"}));
    let since = s.events(0).last;
    run(&mut s, "hint.tt.setPixelSize", json!({"ppm": 20}));
    run(&mut s, "hoi.selectAxis", json!({"axis": "wght"}));
    assert!(s.execute("hoi.selectAxis", &json!({"axis": "none"})).is_err());
    let view: Vec<Value> = s.events(since).events.into_iter().filter(|e| e["kind"] == "session" && e["area"] == "view").collect();
    assert_eq!(view.len(), 2, "{view:?}");
    assert_eq!(view[0]["instructor"]["ppm"], 20);
    assert_eq!(view[1]["hoiAxis"], "wght");
}
