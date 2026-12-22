//! `actions.list` and `actions.plan`: which commands are actions, and the glyphs, layers and steps of an action over a scope.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn two_masters() -> (Session, Vec<String>) {
    let mut s = Session::with_document();
    run(&mut s, "font.master.add", json!({}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    let ids = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    (s, ids)
}

#[test]
fn the_list_holds_editing_commands_that_take_glyphs_and_searches_label_and_id() {
    let mut s = Session::with_document();
    let all = run(&mut s, "actions.list", json!({}));
    let all = all["actions"].as_array().unwrap();
    assert!(all.iter().any(|a| a["id"] == "transform.mirrorHorizontal"));
    assert!(all.iter().all(|a| !a["id"].as_str().unwrap().starts_with("script.")), "script commands are no actions");
    assert!(all.iter().all(|a| a["group"].is_string() && a["label"].is_string()));
    let found = run(&mut s, "actions.list", json!({"search": "SLANT"}));
    let found = found["actions"].as_array().unwrap();
    assert!(found.iter().any(|a| a["id"] == "transform.slantLeft"), "{found:?}");
    assert!(found.len() < all.len());
}

#[test]
fn a_category_scope_lists_its_letters_only() {
    let mut s = Session::with_document();
    let r = run(&mut s, "actions.plan", json!({"command": "transform.mirrorHorizontal", "scope": "category", "category": "letter"}));
    let glyphs: Vec<&str> = r["glyphs"].as_array().unwrap().iter().map(|g| g.as_str().unwrap()).collect();
    assert!(glyphs.contains(&"A") && glyphs.contains(&"z"));
    assert!(!glyphs.contains(&"space") && !glyphs.contains(&".notdef"), "{glyphs:?}");
    assert_eq!(glyphs.len(), 52);
}

#[test]
fn master_layers_make_a_step_per_layer_for_a_command_that_takes_one_layer() {
    let (mut s, ids) = two_masters();
    let r =
        run(&mut s, "actions.plan", json!({"command": "transform.mirrorHorizontal", "scope": "shown", "shown": {"glyph": "A"}, "layers": "masters"}));
    assert_eq!(r["layers"], json!(ids));
    let steps = r["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2);
    for (step, id) in steps.iter().zip(&ids) {
        assert_eq!(
            (step["command"].as_str(), &step["params"]["layer"], &step["params"]["glyphs"]),
            (Some("transform.mirrorHorizontal"), &json!(id), &json!(["A"]))
        );
    }
    let active = run(&mut s, "actions.plan", json!({"command": "transform.mirrorHorizontal", "scope": "shown", "shown": {"glyph": "A"}}));
    assert_eq!(active["steps"].as_array().unwrap().len(), 1);
    assert_eq!(active["layers"], json!([ids[0]]));
}

#[test]
fn an_action_set_gets_placeholders_and_may_have_no_glyphs() {
    let (mut s, _) = two_masters();
    let r = run(&mut s, "actions.plan", json!({"command": "transform.mirrorHorizontal", "scope": "selection", "asSet": true}));
    assert_eq!(r["glyphs"], json!([]));
    assert_eq!(r["steps"][0]["params"]["glyphs"], json!({"$arg": "glyphs"}));
}

#[test]
fn bad_plans_are_refused() {
    let (mut s, _) = two_masters();
    for bad in [
        json!({"command": "edit.undo"}),
        json!({"command": "script.run"}),
        json!({"command": "nope.nothing"}),
        json!({"command": "transform.mirrorHorizontal", "params": {"glyphs": ["A"]}}),
        json!({"command": "transform.mirrorHorizontal", "params": {"nonsense": 1}}),
        json!({"command": "transform.mirrorHorizontal", "scope": "category"}),
        json!({"command": "transform.mirrorHorizontal", "scope": "shown"}),
        json!({"command": "transform.mirrorHorizontal", "scope": "selection"}),
        json!({"command": "transform.mirrorHorizontal", "scope": "galaxy"}),
        json!({"command": "transform.mirrorHorizontal", "scope": "shown", "shown": {"glyph": "A", "layer": "nope"}}),
    ] {
        assert!(s.execute("actions.plan", &bad).is_err(), "{bad}");
    }
}

/// With nothing selected the shown glyph is the selection, in the layer it is shown in.
#[test]
fn an_empty_selection_takes_the_shown_glyph_in_its_shown_layer() {
    let (mut s, ids) = two_masters();
    let plan = |selected: Value| json!({"command": "transform.mirrorHorizontal", "shown": {"glyph": "A", "layer": ids[1]}, "selected": selected});
    let r = run(&mut s, "actions.plan", plan(json!([])));
    assert_eq!((&r["glyphs"], &r["layers"]), (&json!(["A"]), &json!([ids[1]])));
    let r = run(&mut s, "actions.plan", plan(json!(["B"])));
    assert_eq!((&r["glyphs"], &r["layers"]), (&json!(["B"]), &json!([ids[0]])), "the shown layer is the shown glyph's only");
}
