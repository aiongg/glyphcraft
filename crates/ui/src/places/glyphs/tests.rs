//! Glyphs, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::ui::runtime::commands::CommandRef;
use craft::ui::testing::input::key_press;
use egui::{CursorIcon, Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
use glyphcraft_engine::model::{ColorLabel, Shape};
use serde_json::{Value, json};

use super::data::{Cover, covers_of, drawn_in, suggested};
use super::pane::KindOf;
use crate::places::Place as _;
use crate::places::shared::doc::Doc;
use crate::places::shared::labels::{COLORS, mark_of};
use crate::places::testing::{
    characters, drag, element, enter, font_of, go, hover, kept, key, press, rect, reveal, said, sides, started, steps, wheel, written,
};
use crate::places::tokens::size;
use crate::testing::TestApp;

/// The window in Glyphs, at n. The grid has the letters A to Z, then a to z.
fn glyphs() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "glyphs", "glyph": "n"}));
    t
}

/// Closes Properties, which has a button of its own that adds the chosen letters, and names similar glyphs.
fn without_properties(t: &mut TestApp) {
    t.app.places.as_mut().unwrap().window.first.right.open = false;
    t.frames(3);
}

fn first(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["places"]["first"].clone()
}

fn chosen(t: &TestApp) -> Vec<String> {
    t.app.view.tabs().selected().to_vec()
}

/// The controls called exactly `name`, from left to right.
fn called(t: &mut TestApp, name: &str) -> Vec<String> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let mut named: Vec<Value> = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name).cloned().collect();
    named.sort_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap()));
    named.iter().map(|e| e["id"].as_str().unwrap().to_string()).collect()
}

fn click(t: &mut TestApp, id: &str) {
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
}

/// Types into the field called exactly `name`, and enters it.
fn type_in(t: &mut TestApp, name: &str, text: &str) {
    let field = called(t, name).remove(0);
    reveal(t, &json!(field));
    click(t, &field);
    t.ok("ui.text", json!({"text": text}));
    key(t, "Return", json!({}));
    t.frames(3);
}

/// Where the control called exactly `name` that is furthest to the left stands.
fn place(t: &mut TestApp, name: &str) -> Rect {
    let id = called(t, name).into_iter().next().unwrap_or_else(|| panic!("no {name}"));
    rect_of(t, &id)
}

fn rect_of(t: &mut TestApp, id: &str) -> Rect {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let rect = &all["elements"].as_array().unwrap().iter().find(|e| e["id"] == json!(id)).unwrap()["rect"];
    let at = |i: usize| rect[i].as_f64().unwrap() as f32;
    Rect::from_min_max(pos2(at(0), at(1)), pos2(at(2), at(3)))
}

/// Presses the row `name` of the left pane, which scrolls to it.
fn press_row(t: &mut TestApp, name: &str) {
    let row = called(t, name).into_iter().next().unwrap_or_else(|| panic!("no {name}"));
    reveal(t, &json!(row));
    click(t, &row);
}

/// Picks `what` in the menu of a right click on the row `name` of the left pane.
fn row_menu(t: &mut TestApp, name: &str, what: &str) {
    let row = called(t, name).into_iter().next().unwrap_or_else(|| panic!("no {name}"));
    reveal(t, &json!(row));
    t.ok("ui.click", json!({"element": row, "button": "right"}));
    t.frames(4);
    let picked = called(t, what).into_iter().next().unwrap_or_else(|| panic!("no {what} for {name}"));
    click(t, &picked);
}

/// How many letters the group "Missing" of the grid has, 0 without the group.
fn missing(t: &TestApp) -> usize {
    let texts = t.frames.texts();
    let left = |a: &Rect, b: &Rect| a.left().total_cmp(&b.left());
    // The left pane has a row of the same name.
    let heads = texts.iter().filter(|run| run.text == "Missing" && run.rect.left() > size::LEFT);
    let Some(head) = heads.min_by(|a, b| left(&a.rect, &b.rect)) else { return 0 };
    let after = |run: &Rect| run.left() >= head.rect.right() && (run.center().y - head.rect.center().y).abs() < 4.0;
    texts.iter().filter(|run| after(&run.rect)).min_by(|a, b| left(&a.rect, &b.rect)).unwrap().text.parse().unwrap()
}

/// What the window keeps of the place `place`.
fn saved(t: &TestApp, place: &str) -> Value {
    t.app.places.as_ref().unwrap().first.made[place].save()
}

/// Whether a text painted in the last pass is `text`. The titles over the letters and the name of Edit's strip are painted
/// and are no controls.
fn reads(t: &TestApp, text: &str) -> bool {
    t.frames.texts().iter().any(|run| run.text == text)
}

fn has(t: &TestApp, name: &str) -> bool {
    t.app.session.font().unwrap().glyph(name).is_some()
}

/// At a weight between masters that don't match, a letter stands in its cell as the nearest master has it.
#[test]
fn a_letter_whose_masters_do_not_match_is_no_empty_cell() {
    let mut t = glyphs();
    let session = &mut t.app.session;
    let removed = session.edit("a point less", |font| {
        if let Some(Shape::Path(path)) = font.glyph_mut("o")?.layers.get_mut(1).and_then(|layer| layer.shapes.first_mut()) {
            path.nodes.pop();
        }
        Ok(())
    });
    removed.unwrap();
    for weight in 0..3 {
        go(&mut t, json!({"place": "glyphs", "glyph": "n", "weight": weight}));
        t.frames(6);
        let ids = called(&mut t, "o");
        let cell = ids.iter().map(|id| rect_of(&mut t, id)).find(|rect| rect.left() > size::LEFT).unwrap();
        // The box of o is 420 wide and 500 high; the sign of a letter without a drawing is a text and narrower.
        let drawn = |r: &&Rect| cell.contains_rect(**r) && r.height() > 20.0 && (r.width() / r.height() - 0.84).abs() < 0.05;
        assert!(t.frames.shape_bounds().iter().any(|r| drawn(&r)), "weight {weight}: nothing drawn in {cell:?}");
    }
}

#[test]
fn a_typed_letter_is_found_and_enter_opens_it() {
    let mut t = glyphs();
    key(&mut t, "o", json!({}));
    assert_eq!((first(&mut t)["glyph"].clone(), chosen(&t)), (json!("o"), vec!["o".to_string()]));
    key(&mut t, "Enter", json!({}));
    t.frames(3);
    let now = first(&mut t);
    assert_eq!((now["place"].clone(), now["glyph"].clone()), (json!("edit"), json!("o")));
}

/// The texts on the canvas of Edit.
fn texts(t: &mut TestApp) -> String {
    let made = t.app.places.as_ref().unwrap().first.made.get("edit");
    made.map(|edit| crate::places::frame::work::whole("edit", edit.as_ref())["texts"].to_string()).unwrap_or_default()
}

#[test]
fn several_chosen_letters_open_side_by_side_in_edit() {
    let mut t = glyphs();
    key(&mut t, "h", json!({}));
    key(&mut t, "ArrowRight", json!({"shift": true}));
    assert_eq!(chosen(&t), ["h", "i"]);
    t.ok("ui.key", json!({"key": "Enter"}));
    // What is held here and in the old window after each pass, for the message.
    let mut passes = Vec::new();
    for _ in 0..6 {
        t.frame();
        let strip = texts(&mut t);
        let slot = &t.app.places.as_ref().unwrap().first;
        let old = &t.app.view;
        passes.push((
            slot.place,
            t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false).to_string(),
            strip,
            old.tabs().font_view_shows(),
            old.tab().glyph.clone(),
            old.tab().text.current_glyph().map(str::to_string),
        ));
    }
    let now = first(&mut t);
    assert_eq!((now["place"].clone(), now["glyph"].clone()), (json!("edit"), json!("h")), "{passes:?}");
    // The line is offered: it is among the person's texts once something is typed in it.
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "o"}));
    t.frames(4);
    let now = texts(&mut t);
    assert!(["ohi", "hoi", "hio"].iter().any(|line| now.contains(line)), "the line has both: {now} {passes:?}");
}

#[test]
fn several_letters_are_marked_in_one_step_and_shown_by_their_mark() {
    let mut t = glyphs();
    let before = steps(&t);
    key(&mut t, "h", json!({}));
    key(&mut t, "ArrowRight", json!({"shift": true}));
    assert_eq!(chosen(&t), ["h", "i"]);
    let dot = called(&mut t, "Done").pop().unwrap();
    reveal(&mut t, &json!(dot));
    click(&mut t, &dot);
    let font = t.app.session.font().unwrap();
    let marks = ["h", "i", "o"].map(|n| mark_of(font.glyph(n).unwrap().info.color.as_ref()));
    assert_eq!((marks, steps(&t)), ([Some(2), Some(2), None], before + 1));
    press_row(&mut t, "Done");
    assert_eq!((called(&mut t, "o").len(), called(&mut t, "i").is_empty()), (0, false), "only the marked ones show");
}

/// Each label is given in Properties and called the same at the left, in the table and in Properties; a color outside them
/// shows as itself and is no label.
#[test]
fn all_five_labels_are_given_and_have_one_name_everywhere() {
    let mut t = glyphs();
    let letters = ["b", "c", "d", "e", "f"];
    let names = ["To check", "To redraw", "Done", "Blue", "Purple"];
    for (letter, name) in letters.into_iter().zip(names) {
        go(&mut t, json!({"place": "glyphs", "glyph": letter}));
        let dot = called(&mut t, name).pop().unwrap();
        reveal(&mut t, &json!(dot));
        click(&mut t, &dot);
    }
    let kept = |t: &TestApp, name: &str| t.app.session.font().unwrap().glyph(name).unwrap().info.color;
    assert_eq!(letters.map(|letter| kept(&t, letter)), COLORS.map(|(color, _)| Some(ColorLabel::Index(color))));
    // Yellow reads as To check and cyan as Blue; pink is none of the labels.
    for (letter, color) in [("g", "pink"), ("i", "yellow"), ("j", "cyan")] {
        t.ok("engine.execute", json!({"command": "glyph.setColorLabel", "params": {"glyphs": [letter], "color": color}}));
    }
    let mut state = saved(&t, "glyphs");
    state["way"] = json!("table");
    state["table"]["columns"] = json!(["name", "color"]);
    t.app.places.as_mut().unwrap().first.made.get_mut("glyphs").unwrap().restore(&state);
    t.frames(4);
    for (letter, name) in letters.into_iter().zip(names) {
        press_row(&mut t, name);
        let cells = called(&mut t, &format!("{letter} Label: {name}")).len();
        assert_eq!((cells, called(&mut t, "g").len()), (1, 0), "{name}");
    }
    for (letter, name) in [("i", "To check"), ("j", "Blue")] {
        press_row(&mut t, name);
        assert_eq!(called(&mut t, &format!("{letter} Label: {name}")).len(), 1, "{letter}");
    }
    go(&mut t, json!({"place": "glyphs", "glyph": "g"}));
    assert_eq!(called(&mut t, "Pink").len(), 1, "its own dot in Properties");
    assert_eq!(mark_of(kept(&t, "g").as_ref()), None);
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
    assert_eq!(names, ('a'..='z').map(String::from).collect::<Vec<_>>());
}

/// Edit beside Glyphs shows the letter chosen here, and the menus still act on what is chosen here.
#[test]
fn glyphs_and_edit_stand_beside_each_other() {
    let mut t = glyphs();
    go(&mut t, json!({"place": "edit", "second": true}));
    t.frames(6);
    assert!(!t.app.places.as_ref().unwrap().on_second, "the keys stay with Glyphs");
    let there = |t: &mut TestApp| {
        let places = t.ok("ui.inspect", json!({}))["places"].clone();
        (places["first"]["place"].clone(), places["second"]["place"].clone(), places["second"]["glyph"].clone())
    };
    key(&mut t, "h", json!({}));
    t.frames(3);
    assert_eq!(there(&mut t), (json!("glyphs"), json!("edit"), json!("h")));
    // From the menu as a click fires it: the pass between the click and the command is Edit's too.
    t.app.fire(CommandRef::new("edit.selectAll"));
    t.frames(4);
    assert!(chosen(&t).len() > 50, "{:?}", chosen(&t));
    assert_eq!(there(&mut t).0, json!("glyphs"));
    assert!(!t.app.view.tabs().font_view_shows(), "Edit has its letter back");
}

/// Enter opens the letter in the Edit that shows beside, and the keys go there.
#[test]
fn a_letter_opens_in_the_edit_that_shows_beside() {
    let mut t = glyphs();
    go(&mut t, json!({"place": "edit", "second": true}));
    t.app.places.as_mut().unwrap().on_second = false;
    t.frames(4);
    key(&mut t, "o", json!({}));
    key(&mut t, "Enter", json!({}));
    t.frames(3);
    let now = t.ok("ui.inspect", json!({}))["places"].clone();
    let shown = (now["first"]["place"].clone(), now["second"]["place"].clone(), now["second"]["glyph"].clone());
    assert_eq!(shown, (json!("glyphs"), json!("edit"), json!("o")));
    assert!(t.app.places.as_ref().unwrap().on_second);
}

/// In half of the window the options row keeps its controls apart.
#[test]
fn the_options_row_keeps_its_controls_apart_beside_another_place() {
    let mut t = glyphs();
    press_row(&mut t, "Lowercase");
    go(&mut t, json!({"place": "edit", "second": true}));
    t.frames(6);
    let names = ["Grid", "Lines", "Table", "Display", "Remove Filter: Lowercase", "Glyph size", "Add Glyphs…"];
    let stands = names.map(|name| place(&mut t, name));
    assert!(stands.windows(2).all(|w| w[0].right() <= w[1].left()), "{stands:?}");
}

/// Presses the controls `names` behind Display one after another.
fn display(t: &mut TestApp, names: &[&str]) {
    for name in names {
        if called(t, name).is_empty() {
            let opener = called(t, "Display").remove(0);
            click(t, &opener);
        }
        let id = called(t, name).pop().unwrap_or_else(|| panic!("no {name}"));
        click(t, &id);
    }
}

#[test]
fn what_display_says_shows_and_is_saved() {
    let mut t = glyphs();
    go(&mut t, json!({"place": "glyphs", "language": "latin/cs"}));
    assert!(missing(&t) > 0);
    display(&mut t, &["Show missing glyphs"]);
    assert_eq!(missing(&t), 0);
    display(&mut t, &["Sort by", "Font order", "Accents beside base", "Show label colors", "Sidebearings"]);
    let kept = saved(&t, "glyphs");
    let of = |key: &str| kept[key].clone();
    assert_eq!((of("sort"), of("beside"), of("hideMissing"), of("labelColors")), (json!("font"), json!(true), json!(true), json!(false)));
    assert_eq!(kept["below"], json!({"name": true, "code": false, "width": false, "sides": true, "status": false}));
    let mut other = super::Glyphs::default();
    other.restore(&kept);
    assert_eq!(other.save(), kept);
}

/// "Font order" is the order an export has: first the glyphs the parameter `glyphOrder` names. It follows a change of it.
#[test]
fn font_order_is_the_order_of_the_export() {
    let mut t = glyphs();
    without_properties(&mut t);
    display(&mut t, &["Sort by", "Font order"]);
    t.ok("ui.key", json!({"key": "Escape"}));
    t.frames(3);
    let mut order = |names: Value| {
        let params = json!({"scope": "font", "name": "glyphOrder", "value": names, "addMissing": true});
        t.app.session.execute("font.customParameters.set", &params).unwrap();
        t.frames(3);
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let mut cells: Vec<(f64, f64, String)> = Vec::new();
        for e in all["elements"].as_array().unwrap() {
            if let Some(name) = e["label"].as_str().filter(|name| ["n", "o", "h", "H"].contains(name)) {
                cells.push((e["rect"][1].as_f64().unwrap(), e["rect"][0].as_f64().unwrap(), name.to_string()));
            }
        }
        cells.sort_by(|a, b| a.partial_cmp(b).unwrap());
        cells.into_iter().map(|(.., name)| name).collect::<Vec<_>>()
    };
    assert_eq!(order(json!(["o", "H", "n", "h"])), ["o", "H", "n", "h"]);
    assert_eq!(order(json!(["h", "n", "o", "H"])), ["h", "n", "o", "H"]);
}

/// Glyphs in Font order.
fn in_font_order() -> TestApp {
    let mut t = glyphs();
    display(&mut t, &["Sort by", "Font order"]);
    t.ok("ui.key", json!({"key": "Escape"}));
    t.frames(3);
    t
}

/// The cell of the glyph `name` in the grid.
fn cell(t: &mut TestApp, name: &str) -> (String, Rect) {
    let cells: Vec<(String, Rect)> = called(t, name).into_iter().map(|id| (id.clone(), rect_of(t, &id))).collect();
    cells.into_iter().find(|(_, rect)| rect.left() > size::LEFT).unwrap_or_else(|| panic!("no {name}"))
}

/// The glyphs l to q in the order of the font.
fn l_to_q(t: &TestApp) -> String {
    let font = t.app.session.font().unwrap();
    font.glyphs.iter().map(|g| g.name.as_str()).filter(|name| ["l", "m", "n", "o", "p", "q"].contains(name)).collect()
}

/// The main button goes down or up at `pos`.
fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// In Font order a drag from a selected glyph moves the selected ones, Escape gives it up, and a drag from any other glyph
/// draws the frame that selects.
#[test]
fn glyphs_are_dragged_to_another_place_in_the_font_order() {
    let mut t = in_font_order();
    let (m, from) = cell(&mut t, "m");
    click(&mut t, &m);
    key(&mut t, "ArrowRight", json!({"shift": true}));
    assert_eq!((l_to_q(&t).as_str(), chosen(&t)), ("lmnopq", vec!["m".to_string(), "n".to_string()]));
    let (from, onto, before) = (from.center(), cell(&mut t, "p").1, steps(&t));
    assert_eq!(hover(&mut t, from), CursorIcon::Grab);
    assert_ne!(hover(&mut t, onto.center()), CursorIcon::Grab);
    drag(&mut t, PointerButton::Primary, from, onto.center() + vec2(onto.width() / 4.0, 0.0));
    assert_eq!((l_to_q(&t).as_str(), steps(&t)), ("lopmnq", before + 1));
    assert_eq!(chosen(&t), ["m", "n"]);

    let from = cell(&mut t, "o").1.center();
    drag(&mut t, PointerButton::Primary, from, from + vec2(8.0, 8.0));
    assert_eq!((l_to_q(&t).as_str(), chosen(&t), steps(&t)), ("lopmnq", vec!["o".to_string()], before + 1));

    let to = cell(&mut t, "q").1.right_center() - vec2(4.0, 0.0);
    t.frame_with(vec![Event::PointerMoved(from)]);
    t.frame_with(vec![button(from, true)]);
    t.frame_with(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
    t.frame_with(vec![Event::PointerMoved(to)]);
    let escape = |pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    t.frame_with(vec![escape(true)]);
    t.frame_with(vec![escape(false)]);
    t.frame_with(vec![button(to, false)]);
    t.frames(3);
    assert_eq!((l_to_q(&t).as_str(), chosen(&t), steps(&t)), ("lopmnq", vec!["o".to_string()], before + 1));
}

/// egui calls a press a drag when it is held for long: without a way of the pointer it stays a click.
#[test]
fn a_long_press_on_a_selected_glyph_moves_nothing() {
    let mut t = in_font_order();
    let (m, at) = cell(&mut t, "m");
    click(&mut t, &m);
    let (p, _) = cell(&mut t, "p");
    t.ok("ui.click", json!({"element": p, "mods": ["cmd"]}));
    t.frames(3);
    assert_eq!(chosen(&t), ["m", "p"]);
    let (at, before) = (at.center() + vec2(4.0, 0.0), steps(&t));
    t.frame_with(vec![Event::PointerMoved(at)]);
    t.frame_with(vec![button(at, true)]);
    t.frames.advance(1.0);
    t.frames(3);
    assert_eq!(chosen(&t), ["m", "p"]);
    t.frame_with(vec![button(at, false)]);
    t.frames(3);
    assert_eq!((l_to_q(&t).as_str(), chosen(&t), steps(&t)), ("lmnopq", vec!["m".to_string()], before));
}

/// A glyph that is taken out of the font during the drag is not dragged any more; the others go on.
#[test]
fn a_drag_goes_on_without_a_glyph_that_is_removed_meanwhile() {
    let mut t = in_font_order();
    let (m, from) = cell(&mut t, "m");
    click(&mut t, &m);
    key(&mut t, "ArrowRight", json!({"shift": true}));
    let (from, onto) = (from.center(), cell(&mut t, "p").1);
    let to = onto.center() + vec2(onto.width() / 4.0, 0.0);
    t.frame_with(vec![Event::PointerMoved(from)]);
    t.frame_with(vec![button(from, true)]);
    t.frame_with(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
    t.frame_with(vec![Event::PointerMoved(to)]);
    let params = json!({"glyphs": ["m"], "components": "remove", "metricsKeys": "dissolve"});
    t.ok("engine.execute", json!({"command": "glyph.removeGlyph", "params": params}));
    t.frames(3);
    // Where p stood stands q now.
    t.frame_with(vec![button(to, false)]);
    t.frames(3);
    assert_eq!(l_to_q(&t), "lopqn");
}

#[test]
fn the_cross_of_a_chip_brings_all_letters_back() {
    let mut t = glyphs();
    press_row(&mut t, "Uppercase");
    assert_eq!((called(&mut t, "H").len(), called(&mut t, "n").len()), (1, 0));
    press(&mut t, "Remove Filter: Uppercase");
    assert_eq!((called(&mut t, "H").len(), called(&mut t, "n").len()), (1, 1));
    assert!(called(&mut t, "Remove Filter: Uppercase").is_empty());
}

/// Of two sets that show together a cross takes one away.
#[test]
fn a_cross_takes_away_its_own_set() {
    let mut t = glyphs();
    press_row(&mut t, "Uppercase");
    let row = called(&mut t, "Lowercase").remove(0);
    t.ok("ui.click", json!({"element": row, "mods": ["cmd"]}));
    t.frames(3);
    press(&mut t, "Remove Filter: Uppercase");
    assert_eq!((called(&mut t, "H").len(), called(&mut t, "n").len()), (0, 1));
    assert_eq!(called(&mut t, "Remove Filter: Lowercase").len(), 1);
}

#[test]
fn a_language_shows_what_is_missing_before_what_is_present_and_a_plus_adds_it() {
    for (plus, one) in [("Add Glyph: ccaron", true), ("Add Missing Glyphs", false)] {
        let mut t = glyphs();
        go(&mut t, json!({"place": "glyphs", "language": "latin/cs"}));
        let top = |text: &str| {
            let texts = t.frames.texts();
            texts.iter().find(|run| run.text == text && run.rect.left() > size::LEFT).unwrap_or_else(|| panic!("no {text}")).rect.top()
        };
        assert!(top("Missing") < top("Present"));
        let (before, lacks, count) = (letters(&t), missing(&t), steps(&t));
        assert!(lacks > 10, "{lacks}");
        press(&mut t, plus);
        let new = new_since(&t, &before);
        assert_eq!(steps(&t), count + 1);
        // The mark comes with the glyph that is made of it.
        assert!(if one { new == ["caroncomb", "ccaron"] } else { new.len() >= lacks }, "{new:?}");
        assert!(new.contains(&"ccaron".to_string()) && chosen(&t).contains(&"ccaron".to_string()));
    }
}

/// The wheel with Cmd or Ctrl goes on for some passes, over which rows break anew: the letter it began over stays.
#[test]
fn the_wheel_with_cmd_changes_the_size_and_the_letter_under_the_pointer_stays() {
    let mut t = glyphs();
    let points = |t: &TestApp| saved(t, "glyphs")["points"].as_f64().unwrap();
    let (at, before) = (place(&mut t, "s").center(), points(&t));
    wheel(&mut t, at, 2.0, Modifiers::COMMAND);
    assert!(points(&t) > before, "{}", points(&t));
    assert!((place(&mut t, "s").center().y - at.y).abs() < 3.0, "{at:?} and {:?}", place(&mut t, "s"));
    wheel(&mut t, at, -2.0, Modifiers::COMMAND);
    assert!((points(&t) - before).abs() < 0.5, "{}", points(&t));
    assert!((place(&mut t, "s").center().y - at.y).abs() < 3.0, "{at:?} and {:?}", place(&mut t, "s"));
}

/// The panel in Edit has a size of its own, which is kept with the window.
#[test]
fn the_panel_glyphs_keeps_its_own_size() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.frames(4);
    let points = |state: &Value| state["letters"]["points"].as_f64().unwrap();
    let before = points(&saved(&t, "edit"));
    let at = place(&mut t, "n").center();
    wheel(&mut t, at, 2.0, Modifiers::COMMAND);
    let kept = saved(&t, "edit");
    assert!(points(&kept) > before, "{kept}");
    let mut other = (crate::places::edit::DEF.make)();
    other.restore(&kept);
    assert_eq!(points(&other.save()), points(&kept));
    go(&mut t, json!({"place": "glyphs"}));
    assert_eq!(saved(&t, "glyphs")["points"], json!(super::USUAL));
}

#[test]
fn the_grid_begins_with_the_letters_the_font_has_most_of() {
    for (text, first_one) in [("ABab1กขค", 'ก'), ("ABCabc1กข", 'A')] {
        let mut t = glyphs();
        t.app.session = font_of(&text.chars().map(u32::from).collect::<Vec<_>>(), &[]);
        t.frames(3);
        key(&mut t, "End", json!({}));
        key(&mut t, "Home", json!({}));
        assert_eq!(first(&mut t)["glyph"], json!(format!("uni{:04X}", u32::from(first_one))), "{text}");
    }
}

#[test]
fn name_code_and_width_are_typed_over_where_they_stand() {
    let mut t = glyphs();
    type_in(&mut t, "Advance width", "500");
    assert_eq!(sides(&t, "n", 0).1, 500.0);
    type_in(&mut t, "Unicode", "0416");
    assert_eq!(t.app.session.font().unwrap().glyph("n").unwrap().unicodes, [0x416]);
    // F2 goes into the field of the name.
    key(&mut t, "F2", json!({}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "o.alt"}));
    key(&mut t, "Return", json!({}));
    t.frames(3);
    assert!(has(&t, "o.alt") && !has(&t, "n"));
    assert_eq!(first(&mut t)["glyph"], json!("o.alt"), "the renamed letter stays the one shown");
}

/// Another name for the usual one the letter has is taken, one for another letter becomes its usual name with a word about
/// it, and what cannot be is refused with the reason.
#[test]
fn a_typed_name_is_taken_or_the_window_says_why_not() {
    for (from, typed, now, says) in [
        ("n", "uni006E", "uni006E", None),
        ("n", "uni0416", "Zhe-cy", Some("Named Zhe-cy, the usual name of uni0416")),
        ("n", "uni006F", "n", Some("already a glyph “o”, the usual name of “uni006F”")),
        ("n", " ", "n", Some("A glyph needs a name")),
    ] {
        let mut t = glyphs();
        assert_eq!(first(&mut t)["glyph"], json!(from));
        type_in(&mut t, "Name", typed);
        assert!(has(&t, now), "{typed}");
        let words = said(&mut t);
        match says {
            None => assert_eq!(words, Value::Null, "{typed}"),
            Some(says) => assert!(words.as_str().is_some_and(|w| w.contains(says)), "{typed}: {words}"),
        }
    }
}

/// A letter the font lacks is not added in silence: the grid says what Enter does, and Undo stands beside what was done.
#[test]
fn enter_says_that_it_adds_a_letter_before_and_after() {
    let mut t = glyphs();
    without_properties(&mut t);
    t.frame_with(typed_sign('&'));
    t.frames(3);
    assert!(reads(&t, "Add &"));
    let before = steps(&t);
    key(&mut t, "Enter", json!({}));
    t.frames(3);
    assert_eq!((has(&t, "ampersand"), first(&mut t)["place"].clone(), said(&mut t)), (true, json!("edit"), json!("ampersand was added to the font")));
    // The one of the top bar stands further to the right.
    let undo = called(&mut t, "Undo").remove(0);
    click(&mut t, &undo);
    assert_eq!((has(&t, "ampersand"), steps(&t), said(&mut t)), (false, before, Value::Null));
}

/// The button that names what Enter adds does the same, also while the search field has the keyboard.
#[test]
fn a_click_on_add_adds_the_letter_as_enter_does() {
    for in_search in [false, true] {
        let mut t = glyphs();
        without_properties(&mut t);
        if in_search {
            let field = element(&mut t, "Find glyph");
            click(&mut t, &field);
            t.ok("ui.text", json!({"text": "&"}));
        } else {
            t.frame_with(typed_sign('&'));
        }
        t.frames(3);
        let button = element(&mut t, "Add &");
        click(&mut t, &button);
        t.frames(3);
        assert_eq!((has(&t, "ampersand"), first(&mut t)["place"].clone()), (true, json!("edit")), "in the search: {in_search}");
    }
}

/// The chosen letters have one button that adds them: that of Properties while it shows, else the one under the letters.
/// Enter adds them in both cases.
#[test]
fn the_chosen_letters_have_one_button_that_adds_them() {
    for properties in [true, false] {
        for (more, beside, under) in [(0, "Add Glyph", "Add \u{10D}"), (2, "Add Glyphs", "Add 3 Glyphs")] {
            let mut t = glyphs();
            go(&mut t, json!({"place": "glyphs", "language": "latin/cs"}));
            if !properties {
                without_properties(&mut t);
            }
            let cell = called(&mut t, "ccaron, not in the font").remove(0);
            click(&mut t, &cell);
            for _ in 0..more {
                key(&mut t, "ArrowRight", json!({"shift": true}));
            }
            t.frames(3);
            let shown = (called(&mut t, beside).len(), called(&mut t, under).len());
            assert_eq!(shown, if properties { (1, 0) } else { (0, 1) }, "{under}, Properties: {properties}");
            let before = steps(&t);
            key(&mut t, "Enter", json!({}));
            t.frames(3);
            assert_eq!((has(&t, "ccaron"), steps(&t)), (true, before + 1), "{under}, Properties: {properties}");
        }
    }
}

/// The letters behind the button take no press on it: held too long for a click it adds nothing and chooses nothing else.
#[test]
fn a_press_held_on_add_leaves_the_chosen_letters() {
    let mut t = glyphs();
    go(&mut t, json!({"place": "glyphs", "language": "latin/cs"}));
    without_properties(&mut t);
    let cell = called(&mut t, "ccaron, not in the font").remove(0);
    click(&mut t, &cell);
    for _ in 0..2 {
        key(&mut t, "ArrowRight", json!({"shift": true}));
    }
    let button = element(&mut t, "Add 3 Glyphs");
    let (at, before) = (rect_of(&mut t, &button).center(), steps(&t));
    let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(at)]);
    t.frame_with(vec![press(true)]);
    t.frames.advance(1.0);
    t.frames(3);
    t.frame_with(vec![press(false)]);
    t.frames(3);
    assert_eq!(steps(&t), before);
    let button = element(&mut t, "Add 3 Glyphs");
    click(&mut t, &button);
    assert_eq!((has(&t, "ccaron"), steps(&t)), (true, before + 1));
}

/// The window's font has no picture of this accent, which goes by its number in the name of the button, as it does in Edit.
#[test]
fn add_names_a_mark_without_a_picture_by_its_number() {
    let mut t = glyphs();
    without_properties(&mut t);
    let field = element(&mut t, "Find glyph");
    click(&mut t, &field);
    t.ok("ui.text", json!({"text": "\u{301}"}));
    t.frames(3);
    element(&mut t, "Add U+0301");
}

/// With the keyboard in the search the line says what the first Enter does there, whatever was chosen before.
#[test]
fn enter_in_the_search_does_what_the_line_says() {
    let line = "Add &";
    // What is typed, one part after another; whether the line shows then; what one Enter leads to, and whether it adds.
    for (parts, says, place, glyph, adds) in [
        (&["&"][..], true, "edit", "ampersand", true),
        (&["h"][..], false, "edit", "h", false),
        (&["&", "&"][..], false, "glyphs", "n", false),
        (&["&", "\u{8}"][..], false, "glyphs", "A", false),
    ] {
        let mut t = glyphs();
        without_properties(&mut t);
        let before = steps(&t);
        let field = element(&mut t, "Find glyph");
        click(&mut t, &field);
        for part in parts {
            match *part {
                "\u{8}" => key(&mut t, "Backspace", json!({})),
                text => drop(t.ok("ui.text", json!({"text": text}))),
            }
            t.frames(3);
        }
        assert_eq!(reads(&t, line), says, "{parts:?}");
        key(&mut t, "Enter", json!({}));
        t.frames(3);
        let now = first(&mut t);
        assert_eq!((now["place"].clone(), now["glyph"].clone()), (json!(place), json!(glyph)), "{parts:?}");
        assert_eq!((has(&t, "ampersand"), steps(&t) > before), (adds, adds), "{parts:?}");
    }
    // A quick hand: the sign and Enter in one pass.
    let mut t = glyphs();
    enter(&mut t, "Find glyph", "&");
    t.frames(3);
    assert!(has(&t, "ampersand"));
}

#[test]
fn letters_typed_in_the_dialog_are_added_and_chosen() {
    let mut t = glyphs();
    key(&mut t, "Insert", json!({}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "é n"}));
    t.frames(3);
    press(&mut t, "Add 1 Glyph");
    assert!(has(&t, "eacute"), "n was there already");
    assert_eq!((first(&mut t)["glyph"].clone(), chosen(&t)), (json!("eacute"), vec!["eacute".to_string()]));
}

#[test]
fn a_letter_that_is_taken_out_leaves_the_next_one_chosen() {
    let mut t = glyphs();
    t.ok("engine.execute", json!({"command": "glyph.removeGlyph", "params": {"glyphs": ["n"], "components": "remove", "metricsKeys": "dissolve"}}));
    t.frames(3);
    assert_eq!((first(&mut t)["glyph"].clone(), chosen(&t)), (json!("o"), vec!["o".to_string()]));
}

/// Also after other letters came to show before it.
#[test]
fn the_next_letter_is_told_by_the_letters_that_show_now() {
    let mut t = glyphs();
    let held = |t: &mut TestApp| first(t)["glyph"].as_str().unwrap().to_string();
    go(&mut t, json!({"place": "glyphs", "language": "latin/cs"}));
    assert!(missing(&t) > 0);
    display(&mut t, &["Show missing glyphs"]);
    key(&mut t, "ArrowRight", json!({}));
    let next = held(&mut t);
    // What the font lacks stands before the letters it has, above what shows: the chosen letter stays in sight. It goes again
    // while one of them is chosen.
    display(&mut t, &["Show missing glyphs"]);
    assert_eq!(saved(&t, "glyphs")["hideMissing"], json!(false));
    key(&mut t, "ArrowLeft", json!({}));
    let taken = held(&mut t);
    assert_ne!(taken, next);
    display(&mut t, &["Show missing glyphs"]);
    let params = json!({"glyphs": [taken], "components": "remove", "metricsKeys": "dissolve"});
    t.ok("engine.execute", json!({"command": "glyph.removeGlyph", "params": params}));
    t.frames(3);
    assert_eq!(held(&mut t), next);
}

/// What is chosen stays chosen under another name, by a script and by Undo.
#[test]
fn renamed_letters_stay_chosen() {
    let mut t = table();
    press(&mut t, "o Left: 40");
    let now = |t: &mut TestApp| (first(t)["glyph"].as_str().unwrap().to_string(), chosen(t));
    let run = |t: &mut TestApp, command: &str, params: Value| {
        t.ok("engine.execute", json!({"command": command, "params": params}));
        t.frames(3);
    };
    run(&mut t, "glyph.rename", json!({"glyph": "o", "newName": "o.new"}));
    assert_eq!(now(&mut t), ("o.new".to_string(), vec!["o.new".to_string()]));
    assert_eq!(rows(&mut t, "Width").len(), 4, "the list another place sent has it under its new name");
    run(&mut t, "edit.undo", json!({}));
    assert_eq!(now(&mut t), ("o".to_string(), vec!["o".to_string()]));
    assert_eq!(rows(&mut t, "Width").len(), 4);
    // Text that is being typed for it goes to it as well.
    press(&mut t, "o Left: 40");
    t.ok("ui.text", json!({"text": "45"}));
    run(&mut t, "glyph.rename", json!({"glyph": "o", "newName": "o.new"}));
    key(&mut t, "Return", json!({}));
    t.frames(3);
    assert_eq!(sides(&t, "o.new", 0).0, 45.0);
}

/// Not what was chosen before it: the letter is still there, only its name is another.
#[test]
fn undo_and_redo_of_a_rename_keep_the_letter_chosen() {
    let mut t = glyphs();
    key(&mut t, "ArrowRight", json!({}));
    t.frames(3);
    assert_eq!(chosen(&t), ["o"]);
    t.ok("engine.execute", json!({"command": "glyph.rename", "params": {"glyph": "o", "newName": "o.new"}}));
    t.frames(3);
    for (step, name) in [("edit.undo", "o"), ("edit.redo", "o.new"), ("edit.undo", "o")] {
        t.ok("ui.menu.invoke", json!({"command": step}));
        t.frames(3);
        assert_eq!(chosen(&t), [name], "{step}");
    }
}

#[test]
fn undo_of_an_added_letter_chooses_what_was_chosen_before_it() {
    let mut t = glyphs();
    let before = (first(&mut t)["glyph"].clone(), chosen(&t));
    key(&mut t, "Insert", json!({}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "é"}));
    t.frames(3);
    press(&mut t, "Add 1 Glyph");
    assert_eq!(chosen(&t), ["eacute"]);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert!(!has(&t, "eacute"));
    assert_eq!((first(&mut t)["glyph"].clone(), chosen(&t)), before);
    t.ok("ui.menu.invoke", json!({"command": "edit.redo"}));
    t.frames(3);
    assert_eq!(chosen(&t), ["eacute"], "it is back, and chosen as it was");
}

/// A Redo that Glyphs was not asked for uses up its own step only.
#[test]
fn redo_chooses_what_its_own_step_brings_back() {
    let mut t = glyphs();
    for copy in ["n.001", "n.002"] {
        t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": copy}}));
        t.frames(3);
        go(&mut t, json!({"place": "glyphs", "glyph": copy}));
        t.frames(3);
        assert_eq!(chosen(&t), [copy]);
    }
    for _ in 0..2 {
        t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
        t.frames(3);
    }
    assert!(!has(&t, "n.001") && !has(&t, "n.002"));
    t.app.session.execute("edit.redo", &json!({})).unwrap();
    t.frames(3);
    assert!(has(&t, "n.001"));
    t.ok("ui.menu.invoke", json!({"command": "edit.redo"}));
    t.frames(3);
    assert_eq!(chosen(&t), ["n.002"]);
}

/// The languages a font with the letters `drawn` and the empty ones `empty` suggests.
fn suggests(drawn: &[u32], empty: &[u32]) -> Vec<String> {
    let mut s = font_of(drawn, empty);
    let languages = s.languages().unwrap();
    let doc = Doc::read(&mut s, None).unwrap();
    suggested(&covers_of(&doc, &languages, &drawn_in(&doc.font)))
}

/// The characters of all of `keys`, each once.
fn letters_of(keys: &[&str]) -> Vec<u32> {
    let mut all: Vec<u32> = keys.iter().flat_map(|k| characters(k)).collect();
    all.sort_unstable();
    all.dedup();
    all
}

#[test]
fn a_font_suggests_the_languages_of_its_own_scripts() {
    let one = ["thai/th", "greek/el", "cyrillic/ru", "latin/cs"];
    for key in one {
        let script = key.split_inclusive('/').next().unwrap();
        let all = letters_of(&[key]);
        for (what, drawn) in [("all glyphs", &all[..]), ("all but one", &all[1..])] {
            let list = suggests(drawn, &[]);
            assert!(!list.is_empty() && list.len() <= 8 && list.iter().all(|k| k.starts_with(script)), "{key}, {what}: {list:?}");
        }
        let (few, rest) = all.split_at(all.len() / 4);
        assert!(suggests(few, rest).is_empty(), "{key}: a few letters say nothing");
        assert!(suggests(&[], &all).is_empty(), "{key}: empty letters say nothing");
    }
    assert!(suggests(&letters_of(&["thai/th"])[1..], &[]).contains(&"thai/th".to_string()), "nearly there");
    assert!(suggests(&letters_of(&["cyrillic/ru"]), &[]).contains(&"cyrillic/ru".to_string()));
    for two in [["thai/th", "latin/cs"], ["greek/el", "cyrillic/ru"]] {
        let both = suggests(&letters_of(&two), &[]);
        for key in two {
            let script = key.split_inclusive('/').next().unwrap();
            assert!(both.iter().any(|k| k.starts_with(script)), "{key}: {both:?}");
        }
    }
}

#[test]
fn suggestions_take_turns_between_scripts_and_between_what_is_there_and_nearly_there() {
    let cover = |key: &str, all: usize, undrawn: usize| Cover {
        key: key.to_string(),
        name: key.to_string(),
        built_in: true,
        speakers: 0,
        all: (0..all as u32).collect(),
        lack: Vec::new(),
        undrawn,
    };
    let mut every: Vec<Cover> = (0..20).map(|i| cover(&format!("a/full{i:02}"), 60 - i, 0)).collect();
    every.extend((0..20).map(|i| cover(&format!("a/near{i:02}"), 60, i + 1)));
    let expect = ["a/full00", "a/full01", "a/full02", "a/full03", "a/near00", "a/near01", "a/near02", "a/near03"];
    assert_eq!(suggested(&every), expect);
    every.push(cover("b/only", 90, 1));
    every.push(cover("c/far", 30, 6));
    let expect = ["a/full00", "a/full01", "a/full02", "a/full03", "b/only", "a/near00", "a/near01", "a/near02"];
    assert_eq!(suggested(&every), expect, "a script with one language has its place");
}

#[test]
fn suggestions_go_by_speakers_and_variants_of_a_language_share_a_place() {
    let cover = |key: &str, speakers: u32, all: usize, undrawn: usize| Cover {
        key: key.to_string(),
        name: key.to_string(),
        built_in: true,
        speakers,
        all: (0..all as u32).collect(),
        lack: Vec::new(),
        undrawn,
    };
    let every = [
        cover("a/aa", 0, 90, 0),
        cover("a/bb", 0, 50, 0),
        cover("a/cc", 7, 50, 0),
        cover("a/dd-XX", 9, 60, 0),
        cover("a/dd", 9, 50, 0),
        cover("a/ee", 99, 60, 2),
        cover("a/ee-XX", 99, 58, 0),
        cover("a/ff", 999, 60, 11),
        cover("a/gg", 0, 60, 1),
        cover("a/hh", 3, 60, 9),
        cover("a/own-1", 0, 40, 0),
        cover("a/own-2", 0, 41, 0),
        cover("b/dd-Yyyy", 1, 30, 0),
    ];
    // Of ee the font has only the variant; of ff too little; aa needs more letters than ee; uncounted ones come last.
    assert_eq!(suggested(&every), ["a/ee-XX", "b/dd-Yyyy", "a/aa", "a/dd", "a/cc", "a/bb", "a/hh", "a/gg"]);
    let own = [cover("a/own-1", 0, 40, 0), cover("a/own-2", 0, 41, 0)];
    assert_eq!(suggested(&own), ["a/own-2", "a/own-1"], "the person's own languages are no variants of each other");
}

#[test]
fn two_places_go_to_the_languages_that_need_the_most_letters() {
    let cover = |key: &str, speakers: u32, all: usize, undrawn: usize| Cover {
        key: key.to_string(),
        name: key.to_string(),
        built_in: true,
        speakers,
        all: (0..all as u32).collect(),
        lack: Vec::new(),
        undrawn,
    };
    let mut every = vec![cover("a/most", 90, 52, 0), cover("a/next", 80, 52, 0), cover("a/less", 70, 48, 0), cover("a/near", 95, 60, 2)];
    assert_eq!(suggested(&every), ["a/most", "a/next", "a/less", "a/near"], "none needs more letters than the first");
    every.extend([cover("a/few", 1, 60, 0), cover("a/some", 5, 60, 0), cover("a/rich", 0, 82, 0)]);
    assert_eq!(suggested(&every), ["a/most", "a/rich", "a/some", "a/next", "a/less", "a/few", "a/near"]);
}

#[test]
fn a_font_with_every_letter_of_a_language_suggests_it() {
    for key in ["latin/cs", "latin/is", "cyrillic/kk", "devanagari/mr", "arabic/fa", "thai/th"] {
        let list = suggests(&letters_of(&[key]), &[]);
        assert!(list.iter().take(3).any(|k| k == key), "{key}: {list:?}");
    }
}

#[test]
fn a_font_with_the_letters_a_to_z_suggests_languages_many_people_use() {
    let latin: Vec<u32> = ('A'..='Z').chain('a'..='z').map(u32::from).collect();
    let list = suggests(&latin, &[]);
    for key in ["latin/en", "latin/sw", "latin/id"] {
        assert_eq!(list.iter().filter(|k| k.starts_with(key)).count(), 1, "{key}: {list:?}");
    }
}

#[test]
fn a_language_found_by_its_own_name_is_added_and_what_it_lacks_is_missing() {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
    go(&mut t, json!({"place": "glyphs"}));
    press_row(&mut t, "Missing");
    assert!(reads(&t, "No missing glyphs"));
    enter(&mut t, "Find glyph", "Čeština");
    row_menu(&mut t, "Czech", "Add Language");
    press_row(&mut t, "Missing");
    assert!(missing(&t) > 0);
    let row = place(&mut t, "Czech");
    assert!(row.right() <= size::LEFT, "it has its row without the search: {row:?}");
}

/// The names of the filters in the settings that are not built in.
fn on_computer(t: &TestApp) -> Vec<String> {
    use glyphcraft_engine::settings::Reserved;
    use glyphcraft_glyphquery::{Filter, default_filters};
    let stored = t.app.session.settings().reserved::<Vec<Filter>>(Reserved::Filters).unwrap().unwrap_or_default();
    let given = default_filters();
    stored.iter().filter(|f| !given.contains(f)).map(|f| f.name().to_string()).collect()
}

#[test]
fn an_own_set_moves_between_the_font_and_the_computer_and_undo_loses_nothing() {
    let mut t = glyphs();
    let before = steps(&t);
    let set = json!({"name": "Rounds", "glyphs": ["o"], "folder": "fontFilters"});
    t.ok("engine.execute", json!({"command": "fontView.addListFilter", "params": set}));
    t.frames(3);
    let in_font = json!([{"kind": "list", "name": "Rounds", "glyphs": ["o"]}]);
    assert_eq!((kept(&t, "glyphs.sets"), on_computer(&t).len(), steps(&t)), (in_font.clone(), 0, before + 1));
    press_row(&mut t, "Rounds");
    row_menu(&mut t, "Rounds", "Remove from Font");
    assert_eq!((kept(&t, "glyphs.sets"), on_computer(&t), steps(&t)), (Value::Null, vec!["Rounds".to_string()], before + 2));
    assert_eq!(called(&mut t, "Remove Filter: Rounds").len(), 1, "it is still the one that shows");
    // Undo brings the font's back; the computer has the same one already.
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(kept(&t, "glyphs.sets"), in_font);
    press_row(&mut t, "Rounds");
    row_menu(&mut t, "Rounds", "Remove from Font");
    assert_eq!((kept(&t, "glyphs.sets"), on_computer(&t)), (Value::Null, vec!["Rounds".to_string()]));
    row_menu(&mut t, "Rounds", "Save in Font");
    assert_eq!((kept(&t, "glyphs.sets"), on_computer(&t)), (in_font, vec!["Rounds".to_string()]), "the computer keeps its own");
}

/// A script can take the computer's copy away while the window still has it as one that stands back.
#[test]
fn a_set_taken_out_of_the_font_is_on_the_computer_also_when_its_copy_there_went() {
    let mut t = glyphs();
    let set = |folder: Value| json!({"name": "Rounds", "glyphs": ["o"], "folder": folder});
    t.ok("engine.execute", json!({"command": "fontView.addListFilter", "params": {"name": "Rounds", "glyphs": ["o"]}}));
    t.ok("engine.execute", json!({"command": "fontView.addListFilter", "params": set(json!("fontFilters"))}));
    t.frames(3);
    t.ok("engine.execute", json!({"command": "fontView.removeFilter", "params": {"filter": ["filters", "Rounds"]}}));
    t.frames(3);
    assert!(on_computer(&t).is_empty());
    press_row(&mut t, "Rounds");
    row_menu(&mut t, "Rounds", "Remove from Font");
    assert_eq!((kept(&t, "glyphs.sets"), on_computer(&t)), (Value::Null, vec!["Rounds".to_string()]));
}

/// Every letter with whether something is in it, by its name.
fn letters(t: &TestApp) -> std::collections::BTreeMap<String, bool> {
    let filled = |g: &glyphcraft_model::Glyph| g.layers.iter().any(|l| !l.shapes.is_empty());
    t.app.session.font().unwrap().glyphs.iter().map(|g| (g.name.clone(), filled(g))).collect()
}

/// Sets of a script the font has and of one it lacks, which reads from right to left and has forms without a character.
#[test]
fn one_press_adds_what_a_ready_made_set_lacks_and_the_group_says_how_much() {
    for set in ["latin-core", "arabic-core"] {
        let mut t = glyphs();
        go(&mut t, json!({"place": "glyphs", "set": set}));
        let (before, lacks, count) = (letters(&t), missing(&t), steps(&t));
        press(&mut t, "Add Missing Glyphs");
        let new = new_since(&t, &before);
        assert!(lacks > 0);
        assert_eq!((new.len(), steps(&t)), (lacks, count + 1), "{set}");
        let font = t.app.session.font().unwrap();
        assert!(font.glyphs.iter().all(|g| font.masters.iter().all(|m| g.layer(&m.id).is_some())), "{set}: every master has it");
        assert_eq!(missing(&t), 0, "{set}: all of it is there");
        t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
        t.frames(3);
        assert_eq!(letters(&t), before, "{set}");
    }
}

/// An opened font may have its own name for every letter.
#[test]
fn letters_are_known_by_their_character_and_built_from_the_fonts_own_parts() {
    let mut t = glyphs();
    let some = |text: &str| text.chars().map(u32::from).collect::<Vec<u32>>();
    t.app.session = font_of(&some("ae\u{301}\u{30C}"), &some("z"));
    t.frames(3);
    go(&mut t, json!({"place": "glyphs", "language": "latin/cs"}));
    press(&mut t, "Add Missing Glyphs");
    let font = t.app.session.font().unwrap();
    for c in "aeázž\u{301}".chars() {
        let count = font.glyphs.iter().filter(|g| g.unicodes.contains(&u32::from(c))).count();
        assert_eq!(count, 1, "{c}");
    }
    assert!(font.glyph("a").is_none() && font.glyph("uni0061").is_some());
    // The font's z is empty, but it is there.
    let filled = letters(&t);
    assert_eq!(["aacute", "eacute", "ecaron", "n"].map(|name| filled[name]), [true, true, true, false], "built from uni0061 and uni0301");
}

/// A font may keep its joined forms under any names: its rules say what they are.
#[test]
fn a_form_is_there_when_the_rules_of_the_font_give_it_whatever_its_name() {
    let lacks = |forms: bool| {
        let mut t = glyphs();
        let mut s = font_of(&characters("arabic/ar"), &[]);
        if forms {
            for (name, tag) in [("Q1", "init"), ("Q2", "medi"), ("Q3", "fina")] {
                s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
                s.execute("font.features.addFeature", &json!({"tag": tag, "automatic": false, "code": format!("sub uni0628 by {name};")})).unwrap();
            }
        }
        t.app.session = s;
        t.frames(3);
        go(&mut t, json!({"place": "glyphs", "set": "arabic-kernel"}));
        t.frames(3);
        missing(&t)
    };
    let (all, fewer) = (lacks(false), lacks(true));
    assert_eq!(fewer, all - 3, "beh has its three forms");
}

/// Figures and punctuation are in the sets of every script: a font with them has not begun with Cyrillic.
#[test]
fn a_set_of_another_script_is_not_begun_by_the_signs_it_shares() {
    let data = std::sync::Arc::new(glyphcraft_model::glyphdata::GlyphData::new().unwrap());
    let sets = crate::places::shared::ready_sets::Ready::default().sets(&data);
    let set = sets.iter().find(|s| s.id == "cyrillic-core").unwrap();
    assert!(set.shared.len() * 2 > set.letters.len(), "half of the set are signs, else this shows nothing");
    let mut drawn: Vec<u32> = set.shared.iter().copied().chain(('A'..='Z').chain('a'..='z').map(u32::from)).collect();
    drawn.sort_unstable();
    drawn.dedup();
    let mut t = glyphs();
    t.app.session = font_of(&drawn, &[]);
    t.frames(4);
    assert_eq!((called(&mut t, "Latin Core").len(), called(&mut t, "Cyrillic Core").len()), (1, 0));
}

/// Types `text` in the dialog that adds letters.
fn wanted(t: &mut TestApp, text: &str) {
    go(t, json!({"place": "glyphs", "add": true}));
    t.ok("ui.text", json!({ "text": text }));
    t.frames(4);
}

/// Presses the control of the dialog called exactly `name`: the left pane may have a row of that name.
fn press_over(t: &mut TestApp, name: &str) {
    let id = called(t, name).pop().unwrap_or_else(|| panic!("no {name}"));
    click(t, &id);
}

/// The names of the letters that were not there `before`.
fn new_since(t: &TestApp, before: &std::collections::BTreeMap<String, bool>) -> Vec<String> {
    letters(t).into_keys().filter(|name| !before.contains_key(name)).collect()
}

/// The code of the features that lead to joined forms.
fn joining_code(t: &TestApp) -> String {
    let features = &t.app.session.font().unwrap().features.features;
    features.iter().filter(|f| ["init", "medi", "fina"].contains(&f.name.as_str())).map(|f| f.code.as_str()).collect()
}

/// The font has nothing of these scripts, so all of it is to be drawn; what does not join comes alone.
#[test]
fn a_new_letter_brings_the_forms_its_joining_type_asks_for() {
    for (typed, forms) in [
        ("پ", vec!["fina", "init", "medi"]),
        ("ر", vec!["fina"]),
        ("ء", vec![]),
        ("ܒ", vec!["fina", "init", "medi"]),
        ("ߊ", vec!["fina", "init", "medi"]),
        ("ᠠ", vec!["fina", "init", "medi"]),
        ("ж", vec![]),
    ] {
        let mut t = glyphs();
        let (before, count) = (letters(&t), steps(&t));
        wanted(&mut t, typed);
        assert!(reads(&t, &format!("Empty: {}", forms.len() + 1)), "{typed}");
        let of_it = if forms.is_empty() { "Add 1 Glyph".to_string() } else { format!("Add {} Glyphs", forms.len() + 1) };
        press(&mut t, &of_it);
        let new = new_since(&t, &before);
        let base = new.first().unwrap().clone();
        let all: Vec<String> = std::iter::once(base.clone()).chain(forms.iter().map(|f| format!("{base}.{f}"))).collect();
        assert_eq!((&new, steps(&t)), (&all, count + 1), "{typed}");
        let code = joining_code(&t);
        assert!(all.iter().skip(1).all(|form| code.contains(&format!("sub {base} by {form};"))), "{typed}: rules lead there: {code}");
        t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
        t.frames(3);
        assert_eq!((letters(&t), joining_code(&t)), (before, String::new()), "{typed}");
    }
}

/// A font with beh without its dots in every form, and the dots: peh is made of them. The names are the font's own kind, and
/// features written by hand get the rules.
#[test]
fn a_new_letter_and_its_forms_are_built_from_the_fonts_own_parts() {
    let parts = |t: &TestApp, name: &str| {
        let font = t.app.session.font().unwrap();
        let shapes = &font.glyph(name).unwrap_or_else(|| panic!("no {name}")).layers[0].shapes;
        let part = |shape: &glyphcraft_model::Shape| match shape {
            glyphcraft_model::Shape::Component(c) => Some(c.glyph.to_string()),
            _ => None,
        };
        shapes.iter().filter_map(part).collect::<Vec<String>>()
    };
    for (names, dots, by_hand, called) in [
        (["behDotless-ar", "behDotless-ar.init", "behDotless-ar.medi", "behDotless-ar.fina"], "threedotsdownbelow-ar", false, "peh-ar"),
        (["uni066E", "uni066E.init", "uni066E.medi", "uni066E.fina"], "threedotsdownbelowar", true, "uni067E"),
    ] {
        let mut s = font_of(&[0x21], &[]);
        let text = format!("{} {dots}", names.join(" "));
        s.execute("glyph.addGlyphs", &json!({"text": text, "keepNames": true})).unwrap();
        if by_hand {
            for form in ["init", "medi", "fina"] {
                let code = format!("sub uni066E by uni066E.{form};");
                s.execute("font.features.addFeature", &json!({"tag": form, "code": code})).unwrap();
            }
        }
        let mut t = glyphs();
        t.app.session = s;
        t.frames(4);
        let before = letters(&t);
        wanted(&mut t, "پ");
        assert!(reads(&t, "From components: 4") && reads(&t, "Empty: 0"), "{called}");
        press(&mut t, "Add 4 Glyphs");
        assert_eq!(new_since(&t, &before), [called.to_string(), format!("{called}.fina"), format!("{called}.init"), format!("{called}.medi")]);
        assert_eq!(t.app.session.font().unwrap().glyph(called).unwrap().unicodes, [0x67E]);
        for (form, base) in ["", ".init", ".medi", ".fina"].into_iter().zip(names) {
            assert_eq!(parts(&t, &format!("{called}{form}")), [base, dots], "{called}{form}");
        }
        let code = joining_code(&t);
        assert!(["init", "medi", "fina"].iter().all(|f| code.contains(&format!("{called}.{f}"))), "{code}");
        assert!(!by_hand || code.contains("sub uni066E by uni066E.init;"), "the rules of the person stay: {code}");
    }
}

/// The rule names the letter and its parts, and the forms are those of the parts.
#[test]
fn a_letter_the_fonts_rules_put_together_comes_alone_under_the_name_of_the_rule() {
    let mut s = font_of(&[0x628, 0x66E], &[]);
    s.execute("glyph.newGlyph", &json!({"name": "dots"})).unwrap();
    s.execute("font.features.addFeature", &json!({"tag": "ccmp", "code": "sub uni067E by uni066E dots;"})).unwrap();
    let mut t = glyphs();
    t.app.session = s;
    t.frames(4);
    let before = letters(&t);
    wanted(&mut t, "پ");
    assert!(reads(&t, "From components: 1"));
    press(&mut t, "Add 1 Glyph");
    assert_eq!(new_since(&t, &before), ["uni067E"]);
    let font = t.app.session.font().unwrap();
    let made = font.glyph("uni067E").unwrap();
    assert_eq!((made.unicodes.as_slice(), made.layers[0].shapes.len()), ([0x67E].as_slice(), 2));
    assert_eq!(joining_code(&t), "", "no rule for forms that are not there");
}

/// Left out, a letter takes its forms with it.
#[test]
fn a_letter_that_is_left_out_leaves_its_forms_out() {
    let mut t = glyphs();
    wanted(&mut t, "پ ж");
    press_over(&mut t, "peh-ar");
    assert_eq!(called(&mut t, "Add 1 Glyph").len(), 1);
}

#[test]
fn ranges_and_the_set_of_capitals_add_whole_alphabets() {
    let mut t = glyphs();
    t.app.session = font_of(&[0x21], &[]);
    t.frames(4);
    wanted(&mut t, "A-Z 0-9");
    press(&mut t, "Add 36 Glyphs");
    let there = |t: &TestApp, c: char| t.app.session.font().unwrap().glyphs.iter().any(|g| g.unicodes == [u32::from(c)]);
    assert!(('A'..='Z').chain('0'..='9').all(|c| there(&t, c)) && !there(&t, '-'));
    go(&mut t, json!({"place": "glyphs", "add": "sets"}));
    t.ok("ui.text", json!({"text": "lowercase"}));
    t.frames(4);
    press_over(&mut t, "Small letters");
    press(&mut t, "Add 26 Glyphs");
    assert!(('a'..='z').all(|c| there(&t, c)));
}

/// Only the letter called fi becomes a standard ligature, so it comes first; the joined name takes a press.
#[test]
fn a_joined_name_of_a_standard_ligature_proposes_the_letter_first() {
    for (typed, letter, code) in [("f_i", "fi", 0xFB01), ("f_l", "fl", 0xFB02)] {
        let mut t = glyphs();
        wanted(&mut t, typed);
        press(&mut t, "Add 1 Glyph");
        let font = t.app.session.font().unwrap();
        let made = font.glyph(letter).unwrap();
        assert_eq!((made.unicodes.as_slice(), made.layers[0].shapes.len()), ([code].as_slice(), 2), "{letter} is built from two glyphs");
        assert!(font.glyph(typed).is_none());
        // Once it is there, the joined name means itself.
        wanted(&mut t, typed);
        press(&mut t, "Add 1 Glyph");
        assert!(has(&t, typed), "{typed}");
    }
    let mut t = glyphs();
    wanted(&mut t, "f_i");
    press_over(&mut t, "f_i");
    press(&mut t, "Add 2 Glyphs");
    assert!(has(&t, "fi") && has(&t, "f_i"), "both are added when one presses the second");
}

/// The dialog with a name asks before the set is made; letters the font lacks may be in it.
/// Presses New Set… in the right pane: the left one has a plus of the same name.
fn new_set_of_chosen(t: &mut TestApp) {
    let button = called(t, "New Set…").pop().unwrap();
    reveal(t, &json!(button));
    click(t, &button);
}

fn name_the_set(t: &mut TestApp, name: &str) {
    t.ok("ui.dialog.set", json!({"field": "name", "value": name}));
    t.ok("ui.dialog.confirm", json!({}));
    t.frames(4);
}

#[test]
fn a_set_of_ones_own_comes_from_chosen_letters_or_from_a_pasted_list() {
    let mut t = glyphs();
    key(&mut t, "h", json!({}));
    key(&mut t, "ArrowRight", json!({"shift": true}));
    new_set_of_chosen(&mut t);
    name_the_set(&mut t, "Chosen");
    // The plus beside My sets asks for the letters.
    press_row(&mut t, "New Set…");
    t.ok("ui.dialog.set", json!({"field": "glyphs", "value": "n a.ss01 eacute"}));
    name_the_set(&mut t, "Pasted");
    let mut sets: Vec<(String, Vec<String>)> =
        super::data::own_of(&t.app.session, t.app.session.font().unwrap()).into_iter().map(|o| (o.name, o.names)).collect();
    sets.sort();
    let names = |l: &[&str]| l.iter().map(|n| (*n).to_string()).collect::<Vec<String>>();
    assert_eq!(sets, [("Chosen".to_string(), names(&["h", "i"])), ("Pasted".to_string(), names(&["n", "a.ss01", "eacute"]))]);
    press_row(&mut t, "Pasted");
    assert_eq!(missing(&t), 2, "the list shows what the font lacks of it");
}

#[test]
fn the_field_at_the_left_finds_sets_and_languages_by_any_of_their_names() {
    for (typed, row) in [("Čeština", "Czech"), ("ไทย", "Thai"), ("Cyrillic C", "Cyrillic Core")] {
        let mut t = glyphs();
        enter(&mut t, "Find glyph", typed);
        press_row(&mut t, row);
        assert!(missing(&t) > 0, "{typed}: the letters of {row} show, and the font lacks some");
    }
}

/// Glyphs as a table of four letters that differ in every number.
fn table() -> TestApp {
    let mut t = glyphs();
    go(&mut t, json!({"place": "glyphs", "show": {"title": "Some", "names": ["H", "h", "n", "o"]}}));
    press(&mut t, "Table");
    t
}

/// The letters of the table from top to bottom, by the cells of the column `head`.
fn rows(t: &mut TestApp, head: &str) -> Vec<String> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let cell = |e: &Value| {
        let (name, _) = e["label"].as_str()?.split_once(&format!(" {head}: "))?;
        Some((e["rect"][1].as_f64()?, name.to_string()))
    };
    let mut cells: Vec<(f64, String)> = all["elements"].as_array().unwrap().iter().filter_map(cell).collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0));
    cells.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn a_press_on_a_head_sorts_the_table_and_a_second_one_turns_it_round() {
    let mut t = table();
    press(&mut t, "Sort by Width");
    assert_eq!(rows(&mut t, "Width"), ["h", "n", "o", "H"]);
    press(&mut t, "Sort by Width");
    assert_eq!(rows(&mut t, "Width"), ["H", "o", "n", "h"]);
}

/// Enter goes to the cell below, Tab to the one beside it, and each cell is a step of its own.
#[test]
fn cells_of_the_table_are_typed_over_one_after_another() {
    let mut t = table();
    press(&mut t, "Sort by Width");
    let before = steps(&t);
    // The first press stands on the cell, the second writes in it.
    press(&mut t, "n Left: 50");
    press(&mut t, "n Left: 50");
    t.ok("ui.text", json!({"text": "70"}));
    key(&mut t, "Return", json!({}));
    t.frames(4);
    t.ok("ui.text", json!({"text": "45"}));
    key(&mut t, "Tab", json!({}));
    t.frames(4);
    t.ok("ui.text", json!({"text": "40"}));
    key(&mut t, "Return", json!({}));
    t.frames(3);
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "h", 0).0), (70.0, 70.0), "h follows n");
    assert_eq!((sides(&t, "o", 0), steps(&t)), ((45.0, 505.0), before + 3), "the third is its right side");
}

/// Two glyphs with one Unicode value lose one of them in the exported font.
#[test]
fn a_unicode_value_of_another_glyph_is_not_taken_in_the_table() {
    let mut t = table();
    let before = steps(&t);
    let write = |t: &mut TestApp, cell: &str, text: &str| {
        // The first press stands on the cell, the second writes in it.
        while let Some(id) = called(t, cell).pop() {
            click(t, &id);
        }
        t.ok("ui.text", json!({"text": text}));
        key(t, "Return", json!({}));
        t.frames(3);
    };
    let codes = |t: &TestApp, name: &str| t.app.session.font().unwrap().glyph(name).unwrap().unicodes.clone();
    write(&mut t, "o Unicode: 006F", "006E");
    assert_eq!((codes(&t, "o"), codes(&t, "n"), steps(&t)), (vec![0x6F], vec![0x6E], before));
    // What was typed stands there still, and the tooltip names the glyph that has it.
    let cell = place(&mut t, "o Unicode: 006E").center();
    hover(&mut t, cell);
    t.frames.advance(2.0);
    t.frames(3);
    assert!(reads(&t, "Used by n"));
    write(&mut t, "o Unicode: 006E", "0153");
    assert_eq!((codes(&t, "o"), steps(&t)), (vec![0x153], before + 1));
}

/// What was typed goes to the letter it was typed for, also when a press on another one ends the typing.
#[test]
fn a_press_on_another_letter_keeps_what_was_typed_in_a_cell() {
    let mut t = table();
    let n = sides(&t, "n", 0);
    press(&mut t, "o Left: 40");
    press(&mut t, "o Left: 40");
    t.ok("ui.text", json!({"text": "45"}));
    press(&mut t, "n Width: ");
    t.frames(3);
    assert_eq!((sides(&t, "o", 0).0, sides(&t, "n", 0), chosen(&t)), (45.0, n, vec!["n".to_string()]));
}

/// The width of a letter is followed in every weight and goes along; a sum that no key holds is a number, which is said.
#[test]
fn a_width_follows_that_of_a_letter() {
    let mut t = glyphs();
    let type_width = |t: &mut TestApp, letter: &str, text: &str| {
        key(t, letter, json!({}));
        type_in(t, "Advance width", text);
    };
    let widths = |t: &TestApp, glyph: &str| [0, 1].map(|master| sides(t, glyph, master).1);
    let before = steps(&t);
    type_width(&mut t, "n", "=o");
    assert_eq!((widths(&t, "n"), steps(&t)), (widths(&t, "o"), before + 1));
    assert_eq!(said(&mut t), "Follows o");
    type_width(&mut t, "o", "530");
    assert_eq!((widths(&t, "n"), widths(&t, "o")[0]), (widths(&t, "o"), 530.0));
    type_width(&mut t, "o", "=(n + 470) / 2");
    assert_eq!((widths(&t, "o")[0], said(&mut t)), (500.0, json!("Not linked, set to 500")));
}

#[test]
fn a_letter_out_of_step_with_what_it_follows_is_listed_and_set_right() {
    let mut t = glyphs();
    // The left side of h follows n, and moving that side of h by itself leaves it out of step.
    let wider = json!({"glyph": "n", "x": 10, "y": 0, "width": 20, "height": 100});
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": wider}));
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "h", 0).0), (10.0, 10.0));
    t.ok("engine.execute", json!({"command": "spacing.increaseLeftSidebearing", "params": {"glyphs": ["h"], "amount": 5}}));
    t.frames(4);
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "h", 0).0), (10.0, 15.0));
    let before = steps(&t);
    press_row(&mut t, "Sidebearings out of date");
    assert_eq!(first(&mut t)["glyph"], json!("h"));
    row_menu(&mut t, "Sidebearings out of date", "Update 1 Glyph");
    assert_eq!((sides(&t, "h", 0).0, steps(&t)), (10.0, before + 1));
    t.frames(3);
    assert!(called(&mut t, "Update 1 Glyph").is_empty());
}

/// A letter whose masters don't match has a set, and says at the pointer which styles can't be used.
#[test]
fn a_letter_with_unavailable_styles_is_listed_and_says_which() {
    let mut t = glyphs();
    assert!(called(&mut t, "Instances unavailable").is_empty(), "there is none");
    let bold = crate::places::testing::masters(&t.app.session)[1].clone();
    let more = json!({"glyph": "o", "layer": bold, "x": 0, "y": 0, "width": 20, "height": 20});
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": more}));
    t.frames(4);
    press_row(&mut t, "Instances unavailable");
    assert_eq!(first(&mut t)["glyph"], json!("o"));
    let at = place(&mut t, "o");
    hover(&mut t, at.center());
    let told = (0..120).any(|_| {
        t.frame();
        reads(&t, "Medium is unavailable")
    });
    assert!(told);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(4);
    assert_eq!(called(&mut t, "Instances unavailable").len(), 1, "the set one looks at stays, empty");
}

/// m follows h, and h follows n: h alone is out of step, and m goes with it when h is set right.
#[test]
fn setting_the_letters_out_of_step_right_leaves_none_that_follow_them_behind() {
    let mut t = glyphs();
    let run = |t: &mut TestApp, command: &str, params: Value| t.ok("engine.execute", json!({"command": command, "params": params}));
    for layer in crate::places::testing::masters(&t.app.session) {
        run(&mut t, "path.addRectangle", json!({"glyph": "m", "layer": layer, "x": 90, "y": 0, "width": 300, "height": 500}));
        run(&mut t, "spacing.setLeftSidebearing", json!({"glyphs": ["m"], "layer": layer, "value": "=h"}));
    }
    run(&mut t, "path.addRectangle", json!({"glyph": "n", "x": 10, "y": 0, "width": 20, "height": 100}));
    run(&mut t, "spacing.increaseLeftSidebearing", json!({"glyphs": ["h"], "amount": 5}));
    t.frames(4);
    let before = steps(&t);
    press_row(&mut t, "Sidebearings out of date");
    row_menu(&mut t, "Sidebearings out of date", "Update 1 Glyph");
    t.frames(3);
    assert_eq!(["n", "h", "m"].map(|name| sides(&t, name, 0).0), [10.0, 10.0, 10.0]);
    assert_eq!(steps(&t), before + 1);
    assert!(called(&mut t, "Update 1 Glyph").is_empty());
}

/// The dialog that asks for the name of a set is called what the button was.
#[test]
fn the_dialog_of_a_new_set_has_the_words_of_its_button() {
    let mut t = glyphs();
    key(&mut t, "h", json!({}));
    key(&mut t, "ArrowRight", json!({"shift": true}));
    new_set_of_chosen(&mut t);
    assert_eq!(t.ok("ui.dialog.inspect", json!({}))["title"], "New Set");
}

/// What the search field says.
fn sought(t: &mut TestApp) -> String {
    let field = element(t, "Find glyph");
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let field = all["elements"].as_array().unwrap().iter().find(|e| e["id"] == json!(field)).unwrap().clone();
    field["value"].as_str().unwrap_or_default().to_string()
}

/// On a slow screen the press on the field, or the key that asks for it, comes in one pass with what is typed.
#[test]
fn a_quick_hand_types_into_the_search_and_not_over_the_grid() {
    let typed = |key, text: &str| [key_press(key, Modifiers::NONE), Event::Text(text.into())];
    let mut t = glyphs();
    let at = rect(&mut t, "Find glyph").center();
    let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let mut events = vec![Event::PointerMoved(at), button(true), button(false)];
    events.extend(typed(Key::H, "h"));
    t.frame_with(events);
    t.frames(4);
    // The search holds the first letter it finds when it does not show the one that was held.
    assert_eq!((sought(&mut t), first(&mut t)["glyph"].clone()), ("h".to_string(), json!("h")));
    // Back over the grid the same press takes the place of the old word.
    let h = called(&mut t, "h").pop().unwrap();
    click(&mut t, &h);
    let mut events = vec![Event::PointerMoved(at), button(true), button(false), key_press(Key::A, Modifiers::COMMAND)];
    events.extend(typed(Key::O, "o"));
    t.frame_with(events);
    t.frame_with(typed(Key::X, "x").to_vec());
    t.frames(4);
    assert_eq!((sought(&mut t), first(&mut t)["glyph"].clone()), ("ox".to_string(), json!("o")));

    let mut t = glyphs();
    let mut events = typed(Key::Slash, "/").to_vec();
    events.extend(typed(Key::O, "o"));
    t.frame_with(events);
    t.frame_with(typed(Key::X, "x").to_vec());
    t.frames(4);
    assert_eq!((sought(&mut t), first(&mut t)["glyph"].clone()), ("ox".to_string(), json!("o")));
}

#[test]
fn a_typed_sign_is_found_and_enter_in_the_search_opens_the_first() {
    let mut t = glyphs();
    t.ok("engine.execute", json!({"command": "glyph.addGlyphs", "params": {"text": "ampersand germandbls less", "onExisting": "keep"}}));
    t.frames(4);
    // With its key, with a key that does something else without Shift, and with no key at all.
    for (key, text, name) in [(Some(Key::Num7), "&", "ampersand"), (Some(Key::Comma), "<", "less"), (None, "ß", "germandbls")] {
        let mut events: Vec<Event> = key.map(|key| key_press(key, Modifiers::SHIFT)).into_iter().collect();
        events.push(Event::Text(text.into()));
        t.frame_with(events);
        t.frames(3);
        assert_eq!(first(&mut t)["glyph"], json!(name), "{text}");
        t.frames.advance(1.5);
    }
    enter(&mut t, "Find glyph", "h");
    let now = first(&mut t);
    assert_eq!((now["place"].clone(), now["glyph"].clone()), (json!("edit"), json!("h")));
}

/// `c` as the keyboard sends it: the key with what it types, or what it types alone where the window knows no such key.
fn typed_sign(c: char) -> Vec<Event> {
    let (key, mods) = match c {
        '_' => (Some(Key::Minus), Modifiers::SHIFT),
        // Option and s on a Mac; the key of 1 on a French keyboard.
        'ß' => (Some(Key::S), Modifiers::ALT),
        '&' => (Some(Key::Num1), Modifiers::NONE),
        _ if c.is_uppercase() => (Key::from_name(&c.to_string()), Modifiers::SHIFT),
        _ => (Key::from_name(&c.to_uppercase().to_string()), Modifiers::NONE),
    };
    let release = |key| Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: mods };
    let held = mods.shift.then_some(Key::ShiftLeft).or(mods.alt.then_some(Key::AltLeft));
    let mut events: Vec<Event> = held.into_iter().chain(key).map(|key| key_press(key, mods)).collect();
    events.push(Event::Text(c.into()));
    events.extend(key.into_iter().chain(held).map(release));
    events
}

/// One sign jumps to its letter. Signs that follow soon are a name or a word, all of which goes into the search.
#[test]
fn one_sign_jumps_and_several_in_a_row_are_searched() {
    let mut wrong = Vec::new();
    // What is typed, the seconds before each sign, what the search field has then, and the letter Enter opens.
    for (text, pause, field, opens) in [
        ("f_f_k", 0.0, "f_f_k", Some("f_f_k")),
        ("f_f_k", 0.4, "f_f_k", Some("f_f_k")),
        ("beh", 0.0, "beh", Some("beh-ar")),
        ("Re", 0.4, "Re", None),
        ("no", 1.5, "", Some("o")),
        ("ß", 0.0, "", Some("germandbls")),
        ("ب", 0.0, "", Some("beh-ar")),
        ("بب", 0.4, "بب", None),
        ("&", 0.0, "", Some("ampersand")),
        ("nß", 0.4, "nß", None),
        ("n&", 0.4, "n&", None),
        ("n2", 0.4, "n2", None),
    ] {
        let mut t = glyphs();
        t.ok("engine.execute", json!({"command": "glyph.addGlyphs", "params": {"text": "f_f_k germandbls beh-ar ampersand", "onExisting": "keep"}}));
        t.frames(4);
        let weight = first(&mut t)["weight"].clone();
        if pause == 0.0 {
            // A quick hand on a slow screen: all in one frame.
            t.frame_with(text.chars().flat_map(typed_sign).collect());
        } else {
            for c in text.chars() {
                t.frames.advance(pause);
                t.frame_with(typed_sign(c));
            }
        }
        t.frames(3);
        if sought(&mut t) != field {
            wrong.push(format!("{text} after {pause}: the field has {:?}", sought(&mut t)));
        }
        if first(&mut t)["weight"] != weight {
            wrong.push(format!("{text} after {pause}: another weight"));
        }
        let Some(opens) = opens else { continue };
        key(&mut t, "Enter", json!({}));
        t.frames(3);
        let now = first(&mut t);
        if (&now["place"], &now["glyph"]) != (&json!("edit"), &json!(opens)) {
            wrong.push(format!("{text} after {pause}: Enter leads to {now}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn escape_empties_the_search_that_typing_began_and_the_next_sign_jumps() {
    let mut t = glyphs();
    t.frame_with("no".chars().flat_map(typed_sign).collect());
    t.frames(3);
    assert_eq!(sought(&mut t), "no");
    key(&mut t, "Escape", json!({}));
    t.frames(3);
    t.frame_with(typed_sign('h'));
    t.frames(3);
    let now = first(&mut t);
    assert_eq!((sought(&mut t), now["place"].clone(), now["glyph"].clone()), (String::new(), json!("glyphs"), json!("h")));
}

/// Without the panes there is no field: what is typed narrows the letters, and the field does not take the keyboard when
/// it comes back.
#[test]
fn a_name_typed_without_the_panes_narrows_the_letters() {
    let mut t = glyphs();
    t.ok("engine.execute", json!({"command": "glyph.addGlyphs", "params": {"text": "f_f_k", "onExisting": "keep"}}));
    t.app.places.as_mut().unwrap().show_panes(Some(false));
    t.frames(4);
    t.frame_with("f_f_k".chars().flat_map(typed_sign).collect());
    t.frames(3);
    assert_eq!(first(&mut t)["glyph"], json!("f_f_k"));
    t.app.places.as_mut().unwrap().show_panes(Some(true));
    t.frames.advance(1.5);
    t.frames(4);
    t.frame_with(typed_sign('h'));
    t.frames(3);
    assert_eq!((sought(&mut t), first(&mut t)["glyph"].clone()), (String::new(), json!("h")));
}

/// Whatever is built of a letter is found with it, whichever of its parts comes first.
#[test]
fn what_is_built_with_a_letter_is_found_under_a_title_of_its_own() {
    let mut t = glyphs();
    for (name, parts) in [("b", ["n", "o"]), ("d", ["o", "n"])] {
        t.ok("engine.execute", json!({"command": "glyph.addGlyphs", "params": {"text": name, "onExisting": "keep"}}));
        for part in parts {
            t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": name, "component": part}}));
        }
    }
    t.frames(4);
    assert!(!reads(&t, "Built with n"));
    let field = element(&mut t, "Find glyph");
    t.ok("ui.click", json!({"element": field}));
    t.ok("ui.text", json!({"text": "n"}));
    t.frames(4);
    assert!(reads(&t, "Built with n"));
    // The right pane has b and d as well, further to the right.
    let mut place = |name: &str| {
        let id = called(&mut t, name).into_iter().next().unwrap_or_else(|| panic!("no {name}"));
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        all["elements"].as_array().unwrap().iter().find(|e| e["id"] == json!(id)).unwrap()["rect"][1].as_f64().unwrap()
    };
    let (n, b, d) = (place("n"), place("b"), place("d"));
    assert!(n < b && b == d, "{n} {b} {d}");
    // The right pane has the glyphs that share a side with n.
    let pane = self::place(&mut t, "Properties").left();
    assert!(called(&mut t, "o").iter().all(|id| rect_of(&mut t, id).left() > pane));
}

/// Every kind one can choose is read back as itself, a space of a new font as a space.
#[test]
fn a_kind_is_kept_as_what_it_is_read_from() {
    for kind in KindOf::ALL.into_iter().filter(|kind| *kind != KindOf::ByName) {
        let (category, case) = kind.kept();
        assert_eq!(KindOf::read(category.as_str(), case.as_str()), kind);
    }
    let mut t = glyphs();
    let info = t.ok("engine.execute", json!({"command": "glyph.getInfo", "params": {"glyphs": ["space"]}}));
    assert_eq!(KindOf::read(info["glyphs"][0]["properties"]["category"]["value"].as_str(), None), KindOf::Space, "{info}");
}

/// The space of a new font stands among the letters, and the width between words is set there.
#[test]
fn the_space_is_listed_and_found_and_its_width_is_set() {
    let mut t = glyphs();
    let row = called(&mut t, "Spaces").remove(0);
    click(&mut t, &row);
    assert_eq!((called(&mut t, "space").len(), called(&mut t, "n").len()), (1, 0));
    for text in ["0020", "space"] {
        let row = called(&mut t, "All glyphs").remove(0);
        click(&mut t, &row);
        let field = element(&mut t, "Find glyph");
        click(&mut t, &field);
        t.ok("ui.text", json!({"text": text}));
        t.frames(4);
        assert_eq!((called(&mut t, "space").len(), called(&mut t, "n").len()), (1, 0), "{text}");
    }
    let space = called(&mut t, "space").remove(0);
    click(&mut t, &space);
    assert_eq!(chosen(&t), ["space"]);
    let (before, bold) = (steps(&t), sides(&t, "space", 1).1);
    type_in(&mut t, "Advance width", "310");
    assert_eq!((sides(&t, "space", 0).1, sides(&t, "space", 1).1, steps(&t)), (310.0, bold, before + 1));
}

#[test]
fn a_second_group_with_cmd_is_added_to_the_first() {
    let mut t = glyphs();
    press(&mut t, "Lowercase");
    assert_eq!((called(&mut t, "H").len(), called(&mut t, "n").len()), (0, 1));
    let row = element(&mut t, "Uppercase");
    t.ok("ui.click", json!({"element": row, "mods": ["cmd"]}));
    t.frames(3);
    assert_eq!((called(&mut t, "H").len(), called(&mut t, "n").len()), (1, 1));
}

#[test]
fn a_font_with_nothing_drawn_shows_pale_letters_beside_its_sets() {
    let mut t = started();
    t.app.session = font_of(&[], &[0x41, 0x61]);
    go(&mut t, json!({"place": "glyphs"}));
    t.frames(4);
    let row = rect(&mut t, "All glyphs");
    let words = written(&t, row);
    assert!(["A", "a"].iter().all(|letter| words.iter().any(|w| w == letter)), "{words:?}");
}

/// The middle of the row called `name` in the left pane.
fn row_middle(t: &mut TestApp, name: &str) -> (f64, f64) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let row = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == name).unwrap_or_else(|| panic!("no {name}"));
    let at = |i: usize| row["rect"][i].as_f64().unwrap();
    ((at(0) + at(2)) / 2.0, (at(1) + at(3)) / 2.0)
}

#[test]
fn a_folder_of_sets_is_made_takes_a_dragged_set_and_goes_without_it() {
    let mut t = glyphs();
    t.ok("engine.execute", json!({"command": "fontView.addListFilter", "params": {"name": "Rounds", "glyphs": ["o"]}}));
    t.frames(3);
    // From the menu of the left pane, the first of the two that have one.
    let dots = called(&mut t, "Panel Menu").remove(0);
    click(&mut t, &dots);
    let item = called(&mut t, "New Folder").remove(0);
    click(&mut t, &item);
    name_the_set(&mut t, "Shapes");
    assert_eq!(on_computer(&t), ["Rounds", "Shapes"]);
    let folder = called(&mut t, "Shapes").remove(0);
    reveal(&mut t, &json!(folder));
    let (from, to) = (row_middle(&mut t, "Rounds"), row_middle(&mut t, "Shapes"));
    t.ok("ui.drag", json!({"x": from.0, "y": from.1, "toX": to.0, "toY": to.1, "steps": 8}));
    t.frames(4);
    assert_eq!(on_computer(&t), ["Shapes"], "the set is in the folder");
    press_row(&mut t, "Shapes");
    row_menu(&mut t, "Shapes", "Change Set…");
    name_the_set(&mut t, "Forms");
    assert_eq!(on_computer(&t), ["Forms"], "the folder takes a new name");
    assert_eq!(called(&mut t, "Remove Filter: Forms").len(), 1, "and goes on showing");
    row_menu(&mut t, "Forms", "Delete Folder");
    assert_eq!(on_computer(&t), ["Rounds"], "and stays when the folder goes");
}

/// A font's own statuses stand at the left, each with the glyphs in it; a font without any has no such rows.
#[test]
fn the_fonts_own_statuses_stand_at_the_left_and_filter() {
    let mut t = glyphs();
    // Properties has the glyphs that share a side with the chosen one, under their names.
    without_properties(&mut t);
    assert!(called(&mut t, "Proofread").is_empty());
    let run = |t: &mut TestApp, command: &str, params: Value| {
        t.ok("engine.execute", json!({"command": command, "params": params}));
        t.frames(3);
    };
    let statuses = json!({"statuses": [{"code": 1, "name": "Proofread", "color": [0.2, 0.6, 0.2, 1]}]});
    run(&mut t, "font.setStatusDefinitions", statuses);
    run(&mut t, "glyph.setStatus", json!({"glyphs": ["o"], "status": "Proofread"}));
    press_row(&mut t, "Proofread");
    assert_eq!((called(&mut t, "o").len(), called(&mut t, "n").len()), (1, 0));
    // The set goes with its status: all glyphs show again.
    run(&mut t, "font.setStatusDefinitions", json!({"statuses": []}));
    assert!(called(&mut t, "Proofread").is_empty());
    assert_eq!(called(&mut t, "n").len(), 1);
}

/// The find field finds the words of a note too.
#[test]
fn the_find_field_finds_words_of_notes() {
    let mut t = glyphs();
    without_properties(&mut t);
    let note = json!({"command": "glyph.setNote", "params": {"glyphs": ["o"], "note": "Redraw the Bowl"}});
    t.ok("engine.execute", note);
    t.frames(3);
    let field = element(&mut t, "Find glyph");
    click(&mut t, &field);
    t.ok("ui.text", json!({"text": "bowl redraw"}));
    t.frames(3);
    assert_eq!((called(&mut t, "o").len(), called(&mut t, "n").len()), (1, 0));
}

/// Choosing With issues has the font checked when nobody looked at it yet, and shows the glyphs with a fault.
#[test]
fn the_set_with_issues_has_the_font_checked_and_shows_the_glyphs_with_a_fault() {
    let mut t = glyphs();
    let opened = t.app.session.edit("an open path", |font| {
        if let Some(Shape::Path(path)) = font.glyph_mut("o")?.layers.first_mut().and_then(|layer| layer.shapes.first_mut()) {
            path.closed = false;
        }
        Ok(())
    });
    opened.unwrap();
    t.frames(4);
    press_row(&mut t, "With issues");
    let in_grid = |t: &mut TestApp, name: &str| called(t, name).iter().any(|id| rect_of(t, id).left() > size::LEFT);
    // The checks run on another thread.
    let shown = (0..600).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        t.frames(2);
        in_grid(&mut t, "o")
    });
    assert!(shown && !in_grid(&mut t, "n"));
    assert_eq!(first(&mut t)["glyph"], json!("o"));
}

/// The line under the grid counts the glyphs of the grid and the selected ones, and a click on it selects nothing else.
#[test]
fn the_line_under_the_grid_counts_the_glyphs_and_the_selected_ones() {
    let mut t = glyphs();
    press_row(&mut t, "Lowercase");
    let h = cell(&mut t, "h").0;
    click(&mut t, &h);
    key(&mut t, "ArrowRight", json!({"shift": true}));
    // What a label says is its value.
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let line = all["elements"].as_array().unwrap().iter().find(|e| e["value"] == "2 of 26 glyphs selected");
    click(&mut t, line.unwrap()["id"].as_str().unwrap());
    assert_eq!(chosen(&t), ["h", "i"]);
}
