//! The form of one glyph, driven in Glyphs and in Edit the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::{PointerButton, vec2};
use glyphcraft_spacing::kerning::{Direction, KernIndex};
use serde_json::{Value, json};

use crate::places::testing::{drag, go, key, masters, reveal, sides, started, steps, written};
use crate::testing::TestApp;

fn at(place: &str, glyph: &str) -> TestApp {
    let mut t = started();
    go(&mut t, json!({ "place": place, "glyph": glyph }));
    t
}

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({ "command": command, "params": params }));
    t.frames(3);
}

/// The controls called exactly `name`.
fn called(t: &mut TestApp, name: &str) -> Vec<Value> {
    let all = t.ok("ui.elements", json!({ "limit": 2000 }));
    all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name).cloned().collect()
}

/// The first control called exactly `name`, where it shows.
fn shown(t: &mut TestApp, name: &str) -> Value {
    let id = called(t, name).first().unwrap_or_else(|| panic!("no `{name}`"))["id"].clone();
    reveal(t, &id);
    called(t, name).into_iter().find(|e| e["id"] == id).unwrap()
}

fn press(t: &mut TestApp, name: &str) {
    let id = shown(t, name)["id"].clone();
    t.ok("ui.click", json!({ "element": id }));
    t.frames(4);
}

fn enter(t: &mut TestApp, field: &str, text: &str) {
    press(t, field);
    t.ok("ui.text", json!({ "text": text }));
    key(t, "Return", json!({}));
    t.frames(3);
}

fn codes(t: &TestApp, name: &str) -> Vec<u32> {
    t.app.session.font().unwrap().glyph(name).unwrap().unicodes.clone()
}

fn left_group(t: &TestApp, name: &str) -> Option<String> {
    t.app.session.font().unwrap().glyph(name).unwrap().kern_groups.left.clone()
}

/// What applies between two glyphs in the first master.
fn kern(t: &TestApp, left: &str, right: &str) -> Option<f64> {
    let id = masters(&t.app.session)[0].clone();
    KernIndex::new(t.app.session.font().unwrap()).lookup(Direction::Ltr, &id, left, right).unwrap().map(|a| a.value)
}

#[test]
fn a_code_of_another_glyph_is_swapped_and_never_taken() {
    for place in ["glyphs", "edit"] {
        let mut t = at(place, "n");
        let before = steps(&t);
        enter(&mut t, "Unicode", "006F");
        assert_eq!((codes(&t, "n"), codes(&t, "o"), steps(&t)), (vec![0x6E], vec![0x6F], before), "{place}: nothing is taken");
        press(&mut t, "Swap Unicode Values");
        assert_eq!((codes(&t, "n"), codes(&t, "o"), steps(&t)), (vec![0x6F], vec![0x6E], before + 1), "{place}");
        assert!(called(&mut t, "Swap Unicode Values").is_empty());
        enter(&mut t, "Unicode", "0416");
        assert_eq!((codes(&t, "n"), steps(&t)), (vec![0x416], before + 2), "{place}: a free one is entered at once");
        enter(&mut t, "Unicode", "0417");
        assert_eq!((codes(&t, "n"), steps(&t)), (vec![0x417], before + 3), "{place}: the glyph stays in hand");
    }
}

#[test]
fn a_side_is_dragged_in_one_step_and_the_glyphs_that_follow_go_along() {
    for place in ["glyphs", "edit"] {
        let mut t = at(place, "n");
        let before = steps(&t);
        let field = shown(&mut t, "Left sidebearing");
        let side = |i: usize| field["rect"][i].as_f64().unwrap() as f32;
        let from = egui::pos2((side(0) + side(2)) / 2.0, (side(1) + side(3)) / 2.0);
        drag(&mut t, PointerButton::Primary, from, from + vec2(20.0, 0.0));
        t.frames(3);
        let left = sides(&t, "n", 0).0;
        assert!(left > 50.0, "{place}: {left}");
        assert_eq!((sides(&t, "h", 0).0, steps(&t)), (left, before + 1), "{place}: h follows n");
        enter(&mut t, "Left sidebearing", "= o");
        assert_eq!(sides(&t, "n", 0).0, sides(&t, "o", 0).0, "{place}");
    }
}

/// Two signs link the held weight alone, and so does a key that names no other glyph.
#[test]
fn a_key_with_two_signs_stays_with_the_held_weight() {
    for place in ["glyphs", "edit"] {
        let mut t = at(place, "o");
        go(&mut t, json!({ "place": place, "glyph": "o", "weight": 2 }));
        let keys = |t: &TestApp| {
            let glyph = t.app.session.font().unwrap().glyph("o").unwrap().clone();
            let of = |keys: &glyphcraft_model::MetricsKeys| [keys.left.clone(), keys.width.clone()];
            (
                of(&glyph.info.metrics_keys),
                masters(&t.app.session).iter().map(|id| of(&glyph.layer(id).unwrap().info.metrics_keys)).collect::<Vec<_>>(),
            )
        };
        let light = sides(&t, "o", 0);
        let before = steps(&t);
        for (text, key, left) in [("==n", "=n", 50.0), ("==64", "=64", 64.0)] {
            enter(&mut t, "Left sidebearing", text);
            assert_eq!(keys(&t), ([None, None], vec![[None, None], [Some(key.to_string()), None]]), "{place} {text}");
            assert_eq!((sides(&t, "o", 0), sides(&t, "o", 1).0), (light, left), "{place} {text}");
        }
        enter(&mut t, "Advance width", "==n");
        assert_eq!(keys(&t).1, [[None, None], [Some("=64".to_string()), Some("=n".to_string())]], "{place}");
        assert_eq!((sides(&t, "o", 0), sides(&t, "o", 1).1, steps(&t)), (light, sides(&t, "n", 1).1, before + 3), "{place}");
    }
}

/// A press on another glyph ends the typing: the text goes to the glyph it was begun for.
#[test]
fn what_is_typed_goes_to_the_glyph_it_was_begun_for() {
    let mut t = at("glyphs", "n");
    let other = sides(&t, "o", 0).1;
    press(&mut t, "Advance width");
    t.ok("ui.text", json!({ "text": "700" }));
    t.frames(2);
    press(&mut t, "o");
    assert_eq!((sides(&t, "n", 0).1, sides(&t, "o", 0).1), (700.0, other));
}

#[test]
fn an_accented_glyph_takes_its_sides_from_its_base_and_loses_a_component() {
    let mut t = at("glyphs", "n");
    // Deleting all that is drawn would empty the master in use alone.
    run(&mut t, "glyph.addComponentAllMasters", json!({ "glyph": "x", "component": "o" }));
    run(&mut t, "glyph.addComponentAllMasters", json!({ "glyph": "x", "component": "h" }));
    go(&mut t, json!({ "place": "glyphs", "glyph": "x" }));
    let field = shown(&mut t, "Left sidebearing");
    assert_eq!(field["enabled"], json!(false), "its parts give the room: {field}");
    // The first `o` is the letter in the grid.
    let before = steps(&t);
    let parts = |t: &TestApp| t.app.session.font().unwrap().glyph("x").unwrap().layers.iter().map(|l| l.shapes.len()).collect::<Vec<_>>();
    assert_eq!(parts(&t), [2, 2]);
    let row = called(&mut t, "o")[1]["id"].clone();
    reveal(&mut t, &row);
    t.ok("ui.click", json!({ "element": row }));
    t.frames(3);
    press(&mut t, "Delete Component");
    assert_eq!((parts(&t), steps(&t)), (vec![1, 1], before + 1), "in every master, as one step");
}

#[test]
fn a_side_of_a_glyph_of_two_letters_names_the_letter_that_stands_there() {
    let mut t = at("glyphs", "n");
    for part in ["n", "o"] {
        run(&mut t, "glyph.addComponentAllMasters", json!({ "glyph": "x", "component": part }));
    }
    go(&mut t, json!({ "place": "glyphs", "glyph": "x" }));
    let field = shown(&mut t, "Left sidebearing");
    let edge = |i: usize| field["rect"][i].as_f64().unwrap() as f32;
    // The row under the three fields.
    let under = egui::Rect::from_min_max(egui::pos2(edge(0) - 8.0, edge(3)), egui::pos2(edge(0) + 600.0, edge(3) + 28.0));
    let said: Vec<String> = written(&t, under).into_iter().filter(|text| text.starts_with('=')).collect();
    assert_eq!(said, ["= n", "= o"]);
}

#[test]
fn a_group_shows_four_members_and_the_number_of_the_others_and_a_glyph_changes_it_with_its_kerning() {
    for place in ["glyphs", "edit"] {
        let mut t = at(place, "n");
        let many = ["n", "a", "b", "c", "d", "e", "f"];
        run(&mut t, "kerning.setLeftGroup", json!({ "glyphs": many, "group": "n" }));
        run(&mut t, "kerning.setLeftGroup", json!({ "glyphs": ["o", "q"], "group": "o" }));
        // So that the field of the right side is not called No Group.
        run(&mut t, "kerning.setRightGroup", json!({ "glyphs": ["n"], "group": "n" }));
        for (group, value) in [("@n", -20), ("@o", -70)] {
            run(&mut t, "kerning.setPair", json!({ "left": "H", "right": group, "value": value }));
        }
        let more = shown(&mut t, "+3")["rect"][1].as_f64().unwrap();
        let field = called(&mut t, "7 glyphs")[0]["rect"][3].as_f64().unwrap();
        assert!((more - field - 4.0).abs() < 1.0, "{place}: the members stand close under their field: {}", more - field);
        press(&mut t, "+3");
        assert!(called(&mut t, "+3").is_empty(), "{place}: all of them show");

        let before = steps(&t);
        press(&mut t, "7 glyphs");
        let find = shown(&mut t, "Find Group");
        assert!(find["visible"] == true, "{place}");
        t.ok("ui.text", json!({ "text": "q" }));
        t.frames(3);
        // The row of the group o names its other member; the grid may have a q too, which stands before it.
        let row = called(&mut t, "q").pop().unwrap()["id"].clone();
        t.ok("ui.click", json!({ "element": row }));
        t.frames(4);
        assert_eq!((left_group(&t, "n").as_deref(), kern(&t, "H", "n"), steps(&t)), (Some("o"), Some(-70.0), before + 1), "{place}");

        press(&mut t, "3 glyphs");
        press(&mut t, "No Group");
        assert_eq!((left_group(&t, "n"), kern(&t, "H", "n"), kern(&t, "H", "o")), (None, Some(-70.0), Some(-70.0)), "{place}: it keeps its kerning");

        press(&mut t, "No Group");
        press(&mut t, "New Group with n");
        assert!(left_group(&t, "n").is_some_and(|group| group != "o"), "{place}");
        assert_eq!(kern(&t, "H", "n"), Some(-70.0), "{place}");
    }
}

/// The height and the vertical origin of a glyph's first master, as they are stored, and the key of the height.
fn tall(t: &TestApp, name: &str) -> (Option<f64>, Option<f64>, Option<String>) {
    let glyph = t.app.session.font().unwrap().glyph(name).unwrap();
    let layer = &glyph.layer(&masters(&t.app.session)[0]).unwrap().info;
    (layer.vert_width, layer.vert_origin, glyph.info.metrics_keys.vert_width.clone())
}

#[test]
fn the_height_shows_for_a_glyph_that_has_one_and_reset_gives_the_default_back() {
    for place in ["glyphs", "edit"] {
        let mut t = at(place, "n");
        assert!(called(&mut t, "Vertical origin").is_empty(), "{place}: n is set across");
        run(&mut t, "spacing.setVerticalWidth", json!({ "glyphs": ["n"], "value": 1200 }));
        let before = steps(&t);
        enter(&mut t, "Vertical origin", "\u{2212}50");
        assert_eq!((tall(&t, "n"), steps(&t)), ((Some(1200.0), Some(-50.0), None), before + 1), "{place}");
        enter(&mut t, "Height", "= o");
        assert_eq!((tall(&t, "n").2.as_deref(), steps(&t)), (Some("=o"), before + 2), "{place}");
        press(&mut t, "Reset Height and Vertical Origin");
        assert_eq!((tall(&t, "n"), steps(&t)), ((None, None, None), before + 3), "{place}: both, as one step");
        assert!(called(&mut t, "Vertical origin").is_empty(), "{place}");
    }
}

#[test]
fn a_glyph_of_a_script_that_is_set_from_top_to_bottom_has_the_row_at_its_default() {
    let mut t = at("glyphs", "n");
    run(&mut t, "glyph.setScript", json!({ "glyphs": ["n"], "script": "han" }));
    let reset = shown(&mut t, "Reset Height and Vertical Origin");
    assert_eq!(reset["enabled"], json!(false), "{reset}");
    let before = steps(&t);
    enter(&mut t, "Height", "900");
    assert_eq!((tall(&t, "n"), steps(&t)), ((Some(900.0), None, None), before + 1));
}
