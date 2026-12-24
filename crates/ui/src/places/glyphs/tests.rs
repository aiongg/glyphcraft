//! Glyphs, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use serde_json::{Value, json};

use crate::places::shared::letters::mark_of;
use crate::places::testing::{enter, go, key, sides, started, steps};
use crate::testing::TestApp;

/// The window in Glyphs, at n. The grid has H, then h, n and o.
fn glyphs() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "glyphs", "glyph": "n"}));
    t
}

fn first(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["places"]["first"].clone()
}

fn chosen(t: &TestApp) -> Vec<String> {
    t.app.view.font_view.selected.clone()
}

/// The controls called exactly `name`, from left to right.
fn called(t: &mut TestApp, name: &str) -> Vec<String> {
    let all = t.ok("ui.elements", json!({"limit": 5000}));
    let mut named: Vec<Value> = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name).cloned().collect();
    named.sort_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap()));
    named.iter().map(|e| e["id"].as_str().unwrap().to_string()).collect()
}

fn click(t: &mut TestApp, id: &str) {
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
}

fn has(t: &TestApp, name: &str) -> bool {
    t.app.session.font().unwrap().glyph(name).is_some()
}

#[test]
fn a_typed_letter_is_found_and_enter_opens_it() {
    let mut t = glyphs();
    key(&mut t, "o", json!({}));
    assert_eq!((first(&mut t)["glyph"].clone(), chosen(&t)), (json!("o"), vec!["o".to_string()]));
    key(&mut t, "Enter", json!({}));
    t.frames(3);
    let now = first(&mut t);
    assert_eq!((now["place"].clone(), now["glyph"].clone()), (json!("draw"), json!("o")));
}

#[test]
fn several_letters_are_marked_in_one_step_and_shown_by_their_mark() {
    let mut t = glyphs();
    let before = steps(&t);
    key(&mut t, "h", json!({}));
    key(&mut t, "ArrowRight", json!({"shift": true}));
    assert_eq!(chosen(&t), ["h", "n"]);
    // The state in the left pane has the same name as the dot in the right one.
    let dot = called(&mut t, "Done").pop().unwrap();
    click(&mut t, &dot);
    let font = t.app.session.font().unwrap();
    let marks = ["h", "n", "o"].map(|n| mark_of(font.glyph(n).unwrap().info.color.as_ref()));
    assert_eq!((marks, steps(&t)), ([Some(2), Some(2), None], before + 1));
    let row = called(&mut t, "Done").remove(0);
    click(&mut t, &row);
    assert_eq!((called(&mut t, "o").len(), called(&mut t, "n").is_empty()), (0, false), "only the marked ones show");
}

#[test]
fn select_all_of_the_menu_chooses_what_the_grid_shows() {
    let mut t = glyphs();
    let row = called(&mut t, "Lowercase").remove(0);
    click(&mut t, &row);
    t.ok("ui.menu.invoke", json!({"command": "edit.selectAll"}));
    t.frames(3);
    let mut names = chosen(&t);
    names.sort();
    assert_eq!(names, ["h", "n", "o"]);
}

#[test]
fn name_code_and_width_are_typed_over_where_they_stand() {
    let mut t = glyphs();
    enter(&mut t, "Width 480", "500");
    assert_eq!(sides(&t, "n", 0).1, 500.0);
    enter(&mut t, "Code U+006E", "006F");
    let codes = |t: &TestApp, name: &str| t.app.session.font().unwrap().glyph(name).unwrap().unicodes.clone();
    assert_eq!((codes(&t, "n"), codes(&t, "o")), (vec![0x6F], vec![]), "o gives its code to n");
    enter(&mut t, "Name n", "o.alt");
    assert!(has(&t, "o.alt") && !has(&t, "n"));
    assert_eq!(first(&mut t)["glyph"], json!("o.alt"), "the renamed letter stays the one shown");
}

#[test]
fn letters_typed_on_the_page_are_added_and_chosen() {
    let mut t = glyphs();
    key(&mut t, "Insert", json!({}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "x n"}));
    t.frames(3);
    let add = called(&mut t, "Add 1").pop().unwrap();
    click(&mut t, &add);
    t.frames(3);
    assert!(has(&t, "x"), "n was there already");
    assert_eq!((first(&mut t)["glyph"].clone(), chosen(&t)), (json!("x"), vec!["x".to_string()]));
}

#[test]
fn a_letter_that_is_taken_out_leaves_the_next_one_chosen() {
    let mut t = glyphs();
    t.ok("engine.execute", json!({"command": "glyph.removeGlyph", "params": {"glyphs": ["n"], "components": "remove", "metricsKeys": "dissolve"}}));
    t.frames(3);
    assert_eq!((first(&mut t)["glyph"].clone(), chosen(&t)), (json!("o"), vec!["o".to_string()]));
}
