//! Marks, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::{Modifiers, PointerButton, vec2};
use glyphcraft_model::{Component, Shape};
use serde_json::{Value, json};

use crate::places::testing::{choose, drag, element, found, go, key, masters, press, rect, said, steps, two_axes, type_into, wheel, window};
use crate::testing::TestApp;

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(2);
}

/// Gives `glyph` the anchor `name` at the same spot in every drawing.
fn give(t: &mut TestApp, glyph: &str, name: &str, x: f64, y: f64) {
    for layer in masters(&t.app.session) {
        run(t, "anchor.add", json!({"glyph": glyph, "layer": layer, "name": name, "x": x, "y": y}));
    }
}

/// Where the glyph's own anchor stands in a drawing.
fn at(t: &TestApp, glyph: &str, name: &str, master: usize) -> Option<(f64, f64)> {
    let font = t.app.session.font().unwrap();
    let id = font.masters[master].id.clone();
    font.glyph(glyph)?.layer(&id)?.anchors.iter().find(|a| a.name == name).map(|a| (a.x, a.y))
}

/// A mark drawn in both weights, with the anchor it sits by.
fn mark(t: &mut TestApp, name: &str, by: &str) {
    run(t, "glyph.addGlyphs", json!({"text": name}));
    for layer in masters(&t.app.session) {
        run(t, "path.addRectangle", json!({"glyph": name, "layer": layer, "x": 60, "y": 540, "width": 80, "height": 80}));
    }
    give(t, name, by, 100.0, 500.0);
}

/// Marks with an acute, `n` and `o` that have its anchor, and `h` that lacks it.
fn started() -> TestApp {
    let mut t = window();
    mark(&mut t, "acutecomb", "_top");
    for glyph in ["n", "o", "H"] {
        give(&mut t, glyph, "top", 250.0, 500.0);
    }
    go(&mut t, json!({"place": "marks"}));
    t.frames(3);
    t
}

#[test]
fn the_chosen_mark_stands_on_every_glyph_and_a_plus_gives_the_anchor() {
    let mut t = started();
    for name in ["acutecomb on n", "acutecomb on o", "acutecomb on h"] {
        assert!(found(&mut t, name).is_some(), "{name}");
    }
    assert!(found(&mut t, "Anchor top on n").is_some());
    assert!(found(&mut t, "Anchor top on h").is_none());
    let before = steps(&t);
    press(&mut t, "Add Anchor");
    assert_eq!(steps(&t), before + 1);
    assert!(at(&t, "h", "top", 0).is_some() && at(&t, "h", "top", 1).is_some());
}

#[test]
fn a_dragged_anchor_moves_in_the_held_weight_as_one_step() {
    let mut t = started();
    let before = steps(&t);
    let from = rect(&mut t, "Anchor top on n").center();
    drag(&mut t, PointerButton::Primary, from, from + vec2(0.0, -20.0));
    t.frames(3);
    assert_eq!(steps(&t), before + 1);
    let (x, y) = at(&t, "n", "top", 0).unwrap();
    assert_eq!(x, 250.0);
    assert!(y > 600.0, "{y}");
    assert_eq!(at(&t, "n", "top", 1), Some((250.0, 500.0)));
}

#[test]
fn arrows_move_the_anchor_of_the_selected_glyph_and_the_panel_has_its_numbers() {
    let mut t = started();
    press(&mut t, "acutecomb on o");
    assert!(found(&mut t, "Horizontal position").is_some());
    key(&mut t, "ArrowUp", json!({"shift": true}));
    assert_eq!(at(&t, "o", "top", 0), Some((250.0, 510.0)));
    assert_eq!(at(&t, "n", "top", 0), Some((250.0, 500.0)));
}

#[test]
fn a_base_glyph_shows_every_mark_and_marks_stack() {
    let mut t = started();
    mark(&mut t, "gravecomb", "_top");
    give(&mut t, "acutecomb", "top", 100.0, 620.0);
    go(&mut t, json!({"place": "marks", "glyph": "n", "spot": "top"}));
    t.frames(3);
    for name in ["acutecomb on n", "gravecomb on n"] {
        assert!(found(&mut t, name).is_some(), "{name}");
    }
    // A mark with an anchor of its own carries the other one.
    go(&mut t, json!({"place": "marks", "glyph": "gravecomb"}));
    t.frames(3);
    assert!(found(&mut t, "gravecomb on acutecomb").is_some());
}

#[test]
fn letters_read_from_right_to_left_carry_their_marks() {
    let mut t = window();
    run(&mut t, "glyph.addGlyphs", json!({"text": "beh-ar"}));
    for layer in masters(&t.app.session) {
        run(&mut t, "path.addRectangle", json!({"glyph": "beh-ar", "layer": layer, "x": 40, "y": 0, "width": 400, "height": 200}));
    }
    mark(&mut t, "fatha-ar", "_top");
    give(&mut t, "beh-ar", "top", 240.0, 250.0);
    go(&mut t, json!({"place": "marks"}));
    t.frames(3);
    assert!(found(&mut t, "Anchor top on beh-ar").is_some());
}

/// A ligature has a cell for each of its parts, and what one does goes to the anchor of that part.
#[test]
fn every_part_of_a_ligature_has_a_cell_of_its_own() {
    let mut t = window();
    mark(&mut t, "acutecomb", "_top");
    give(&mut t, "o", "top_1", 100.0, 500.0);
    give(&mut t, "o", "top_2", 400.0, 500.0);
    // One mark on every base glyph, then every mark on this one.
    for place in [json!({"place": "marks", "page": "marks"}), json!({"place": "marks", "glyph": "o", "spot": "top_2"})] {
        go(&mut t, place);
        t.frames(3);
        for name in ["acutecomb on o, top_1", "acutecomb on o, top_2", "Anchor top_2 on o"] {
            assert!(found(&mut t, name).is_some(), "{name}");
        }
    }
    press(&mut t, "acutecomb on o, top_2");
    key(&mut t, "ArrowUp", json!({"shift": true}));
    assert_eq!(at(&t, "o", "top_2", 0), Some((400.0, 510.0)));
    assert_eq!(at(&t, "o", "top_1", 0), Some((100.0, 500.0)));
}

/// The part one selected can go by Undo: the keys do nothing then, and don't fall to another part.
#[test]
fn a_part_that_is_gone_leaves_the_others_alone() {
    let mut t = window();
    mark(&mut t, "acutecomb", "_top");
    give(&mut t, "o", "top_1", 100.0, 500.0);
    give(&mut t, "o", "top_2", 400.0, 500.0);
    go(&mut t, json!({"place": "marks", "page": "marks"}));
    t.frames(3);
    press(&mut t, "acutecomb on o, top_2");
    for _ in masters(&t.app.session) {
        run(&mut t, "edit.undo", json!({}));
    }
    assert_eq!(at(&t, "o", "top_2", 0), None);
    let before = steps(&t);
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "Delete", json!({}));
    assert_eq!((steps(&t), at(&t, "o", "top_1", 0)), (before, Some((100.0, 500.0))));
}

/// The base glyph and the mark that are selected stay so under another name, whoever gives it.
#[test]
fn a_renamed_glyph_and_mark_stay_selected() {
    let mut t = started();
    press(&mut t, "acutecomb on o");
    run(&mut t, "glyph.rename", json!({"glyph": "o", "newName": "o.new"}));
    run(&mut t, "glyph.rename", json!({"glyph": "acutecomb", "newName": "acutecomb.new"}));
    key(&mut t, "ArrowUp", json!({}));
    assert_eq!(at(&t, "o.new", "top", 0), Some((250.0, 501.0)));
    for _ in 0..3 {
        run(&mut t, "edit.undo", json!({}));
    }
    key(&mut t, "ArrowUp", json!({}));
    assert_eq!((at(&t, "o", "top", 0), at(&t, "n", "top", 0)), (Some((250.0, 501.0)), Some((250.0, 500.0))));
}

#[test]
fn the_wheel_with_command_changes_the_size_of_the_glyphs() {
    let mut t = started();
    let before = rect(&mut t, "acutecomb on n");
    wheel(&mut t, before.center(), 3.0, Modifiers::COMMAND);
    t.frames(3);
    assert!(rect(&mut t, "acutecomb on n").width() > before.width());
}

#[test]
fn an_anchor_missing_in_another_weight_shows_among_the_missing_ones() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    run(&mut t, "anchor.remove", json!({"glyph": "n", "layer": bold, "anchors": ["top"]}));
    go(&mut t, json!({"place": "marks", "page": "missing"}));
    t.frames(3);
    assert!(found(&mut t, "acutecomb on n").is_some());
    assert!(found(&mut t, "acutecomb on o").is_none());
}

#[test]
fn with_edit_all_masters_an_anchor_moves_in_every_master() {
    let mut t = started();
    press(&mut t, "acutecomb on o");
    key(&mut t, "E", json!({"cmd": true, "shift": true}));
    key(&mut t, "ArrowUp", json!({"shift": true}));
    for master in [0, 1] {
        assert_eq!(at(&t, "o", "top", master), Some((250.0, 510.0)), "master {master}");
    }
}

/// Opens the menu of the row of `mark` and gives its row Add Uppercase Form.
fn case_row(t: &mut TestApp, mark: &str) -> Value {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let row = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == mark).unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": row, "button": "right"}));
    t.frames(3);
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Add Uppercase Form").unwrap().clone()
}

#[test]
fn the_form_for_capitals_is_a_copy_with_the_anchors_made_once() {
    let mut t = started();
    let before = steps(&t);
    let item = case_row(&mut t, "acutecomb");
    assert_eq!(item["enabled"], true, "{item}");
    t.ok("ui.click", json!({"element": item["id"]}));
    t.frames(6);
    assert_eq!(steps(&t), before + 1);
    for master in [0, 1] {
        assert_eq!(at(&t, "acutecomb.case", "_top", master), Some((100.0, 500.0)), "master {master}");
    }
    go(&mut t, json!({"place": "marks", "glyph": "acutecomb"}));
    t.frames(3);
    let item = case_row(&mut t, "acutecomb");
    assert_eq!(item["enabled"], false, "{item}");
}

/// A capital that is built with the mark takes its new form in every master, in the same undo step; a small letter does not.
#[test]
fn capitals_that_are_built_with_the_mark_take_the_form_for_capitals() {
    let mut t = started();
    run(&mut t, "glyph.addGlyphs", json!({"text": "Hcircumflex hcircumflex"}));
    let built = |t: &mut TestApp| {
        t.app
            .session
            .edit("built", |font| {
                for (name, base) in [("Hcircumflex", "H"), ("hcircumflex", "h")] {
                    for layer in &mut font.glyph_mut(name)?.layers {
                        layer.shapes = [base, "acutecomb"].map(|part| Shape::Component(Component::new(part, 0.0, 0.0))).to_vec();
                    }
                }
                Ok(())
            })
            .unwrap();
    };
    built(&mut t);
    let parts = |t: &TestApp, name: &str| -> Vec<Vec<String>> {
        let part = |s: &Shape| if let Shape::Component(c) = s { Some(c.glyph.clone()) } else { None };
        t.app.session.font().unwrap().glyph(name).unwrap().layers.iter().map(|l| l.shapes.iter().filter_map(part).collect()).collect()
    };
    t.frames(3);
    let before = steps(&t);
    let item = case_row(&mut t, "acutecomb");
    t.ok("ui.click", json!({"element": item["id"]}));
    t.frames(6);
    assert_eq!(steps(&t), before + 1);
    assert_eq!(parts(&t, "Hcircumflex"), vec![vec!["H", "acutecomb.case"]; 2]);
    assert_eq!(parts(&t, "hcircumflex"), vec![vec!["h", "acutecomb"]; 2]);
    // The new form is open in Edit, and the window says what took it.
    let first = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
    assert_eq!((&first["place"], &first["glyph"]), (&json!("edit"), &json!("acutecomb.case")));
    let said = said(&mut t).to_string();
    assert!(said.contains("1 glyph uses acutecomb.case"), "{said}");
}

/// A mark far over its glyph makes the row higher, so that nothing of it is cut off.
#[test]
fn a_cell_is_high_enough_for_the_whole_of_its_mark() {
    let mut t = started();
    let before = rect(&mut t, "acutecomb on n");
    for layer in masters(&t.app.session) {
        run(&mut t, "anchor.setPosition", json!({"glyph": "n", "layer": layer, "anchor": "top", "y": 1400}));
    }
    t.frames(4);
    let cell = rect(&mut t, "acutecomb on n");
    assert!(cell.height() > before.height(), "{cell:?}, before {before:?}");
    t.frames.record_paint();
    t.frame();
    let mut paint = t.frames.take_paint().unwrap();
    paint.textures_delta.clear();
    let meshes = paint.shapes.iter().filter(|s| matches!(s.shape, egui::Shape::Mesh(_)));
    let inside: Vec<_> = meshes.filter(|s| s.shape.visual_bounding_rect().intersects(cell)).collect();
    assert!(inside.len() >= 2, "the glyph and its mark: {}", inside.len());
    for shape in inside {
        let drawn = shape.shape.visual_bounding_rect();
        assert!(cell.contains_rect(drawn) && shape.clip_rect.contains_rect(drawn), "{drawn:?} in {cell:?}");
    }
}

/// At every stop of every axis the mark of the held cell stands where the drawings there have it.
#[test]
fn a_mark_stands_on_its_glyph_at_the_stops_of_a_further_axis() {
    let mut t = TestApp::with(two_axes());
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    mark(&mut t, "acutecomb", "_top");
    for layer in masters(&t.app.session) {
        // The narrow drawings have it further left, by more than what whole pixels leave open below.
        let x = if ["m03", "m04"].contains(&layer.as_str()) { 50 } else { 250 };
        run(&mut t, "anchor.add", json!({"glyph": "n", "layer": layer, "name": "top", "x": x, "y": 500}));
    }
    go(&mut t, json!({"place": "marks", "glyph": "n", "spot": "top", "weight": 0}));
    t.frames(3);
    press(&mut t, "acutecomb on n");
    t.frames(6);
    for (stop, x) in [("Width 75", 50.0), ("Width 100", 250.0)] {
        let cell = rect(&mut t, stop);
        t.frames.record_paint();
        t.frame();
        let mut paint = t.frames.take_paint().unwrap();
        // Nobody draws this frame; egui wants to be told that its textures are not needed.
        paint.textures_delta.clear();
        let meshes = paint.shapes.iter().filter(|s| matches!(s.shape, egui::Shape::Mesh(_))).map(|s| s.shape.visual_bounding_rect());
        // A smooth edge takes half a point outside the drawing on every side, which is much of a mark this small.
        let mut drawn: Vec<egui::Rect> = meshes.filter(|r| cell.contains(r.center())).map(|r| r.shrink(0.5)).collect();
        drawn.sort_by(|a, b| a.top().total_cmp(&b.top()));
        let [mark, base] = drawn[..] else { panic!("{stop}: {drawn:?}") };
        // The mark has its anchor in the middle; n begins 50 units from its origin and is 400 wide. The mark, two or three
        // pixels wide, is no measure.
        let unit = base.width() / 400.0;
        let units = (mark.center().x - base.left()) / unit;
        // A small letter is drawn on whole pixels, so that each of the two can be off by almost one. Half of the way between
        // the two places tells them apart.
        let near = 2.0 / unit;
        assert!((units - (x - 50.0)).abs() < near && near < 100.0, "{stop}: {units}, {near}");
    }
}

/// The row of `mark` in the list at the left.
fn row(t: &mut TestApp, mark: &str) -> Value {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let row = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == mark && !e["toggled"].is_null());
    row.unwrap_or_else(|| panic!("no row `{mark}` in {all}")).clone()
}

/// Whether the row of `mark` is the chosen one, and whether it shows.
fn chosen(t: &mut TestApp, mark: &str) -> (bool, bool) {
    let row = row(t, mark);
    (row["toggled"] == true, row["visible"] == true)
}

/// Types `text` in the dialog of Add Mark, and leaves it by `end`.
fn add(t: &mut TestApp, text: &str, end: &str) {
    press(t, "Add Mark");
    t.ok("ui.dialog.set", json!({"field": "text", "value": text}));
    t.ok(end, json!({}));
    t.frames(4);
}

const OK: &str = "ui.dialog.confirm";
const CANCEL: &str = "ui.dialog.cancel";

/// The glyph of the character `code`.
fn named(t: &TestApp, code: u32) -> String {
    t.app.session.font().unwrap().glyphs.iter().find(|g| g.unicodes.contains(&code)).unwrap().name.clone()
}

#[test]
fn a_new_mark_is_chosen_and_in_view_and_pressed_twice_it_opens_in_edit() {
    let mut t = started();
    // More marks than the list shows at once. They stand by script and name: zigzagbelowcomb goes behind all of them, then
    // Gcomb before them.
    let ends = [0x1DCF, 0x1DDB];
    let many: Vec<String> = (0x1DC4..=0x1DF5).filter(|code| !ends.contains(code)).map(|code| format!("uni{code:04X}")).collect();
    run(&mut t, "glyph.addGlyphs", json!({"text": many.join(" ")}));
    t.frames(3);
    let ends = ends.map(|code| {
        add(&mut t, &format!("uni{code:04X}"), OK);
        let name = named(&t, code);
        assert_eq!(chosen(&mut t, &name), (true, true), "{name}");
        name
    });
    assert_eq!(chosen(&mut t, &ends[0]), (false, false), "the list is longer than its room");

    let id = row(&mut t, &ends[1])["id"].clone();
    t.ok("ui.click", json!({"element": id, "count": 2}));
    t.frames(4);
    let shown = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
    assert_eq!((&shown["place"], &shown["glyph"]), (&json!("edit"), &json!(ends[1])));
}

/// What is chosen after Add Mark, by what was typed and how the dialog was left. Before it the acute is chosen and stands on
/// the selected o.
#[test]
fn add_mark_chooses_the_first_mark_that_was_asked_for() {
    let rows = [
        ("a new one", "gravecomb", OK, "gravecomb"),
        ("the first of several", "eacute tildecomb gravecomb", OK, "tildecomb"),
        ("a new one before one the font has", "dieresiscomb gravecomb", OK, "gravecomb"),
        ("one the font has", "dieresiscomb", OK, "dieresiscomb"),
        ("a letter", "x", OK, "acutecomb"),
        ("the dialog cancelled", "gravecomb", CANCEL, "acutecomb"),
    ];
    for (name, text, end, wanted) in rows {
        let mut t = started();
        mark(&mut t, "dieresiscomb", "_top");
        press(&mut t, "acutecomb on o");
        assert_eq!(chosen(&mut t, "acutecomb"), (true, true), "{name}");
        add(&mut t, text, end);
        assert_eq!(t.ok("ui.dialog.inspect", json!({}))["open"], false, "{name}: nothing is asked");
        assert_eq!(chosen(&mut t, wanted), (true, true), "{name}");
        let drawn = t.app.session.font().unwrap().glyph("dieresiscomb").unwrap().layers[0].shapes.len();
        assert_eq!(drawn, 1, "{name}: a mark the font has stays as it is");
        // What was cancelled does not come back with the next glyph that is added.
        if end == CANCEL {
            run(&mut t, "glyph.addGlyphs", json!({"text": "gravecomb"}));
            t.frames(3);
            assert_eq!(chosen(&mut t, "acutecomb"), (true, true), "{name}, added later");
        }
    }
}

/// A list that would not have the new mark gives way to one that has it.
#[test]
fn a_new_mark_is_chosen_from_a_search_and_from_the_base_glyphs() {
    let mut t = started();
    let field = element(&mut t, "Find mark");
    type_into(&mut t, &field, "acute");
    add(&mut t, "gravecomb", OK);
    assert_eq!(chosen(&mut t, "gravecomb"), (true, true), "the search did not find it");
    press(&mut t, "Base glyphs");
    add(&mut t, "tildecomb", OK);
    assert_eq!(chosen(&mut t, "tildecomb"), (true, true), "the base glyphs were listed");
}

#[test]
fn of_the_missing_marks_that_are_added_the_first_is_chosen() {
    let mut t = started();
    choose(&mut t, "Panel Menu", "Add Missing Marks…");
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let label = |e: &Value| e["label"].as_str().unwrap_or_default().to_string();
    let counted = |e: &Value| label(e).strip_prefix("Add ").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    let add = all["elements"].as_array().unwrap().iter().find(|e| counted(e)).unwrap();
    t.ok("ui.click", json!({"element": add["id"]}));
    t.frames(4);
    assert_eq!(chosen(&mut t, "gravecomb"), (true, true));
}
