//! An accent opens over its letter: every kind of component by every way in, and what closes it again.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::kurbo::{Affine, Point};
use egui::{PointerButton, Pos2, Rect, pos2};
use glyphcraft_engine::Session;
use glyphcraft_model::{Alignment, Component, Path, Shape, Transform};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use super::alone_tests::pick;
use super::tests::labels;
use super::texts::RECORD;
use crate::canvas::tools::apply;
use crate::places::testing::{chord, drag, font, found, go, hover, key, masters, numbers, open_beside, press, rect, reveal, show, steps};
use crate::places::tokens::LIGHT;
use crate::testing::TestApp;

/// The letter with the component, its second shape. The first is the letter n.
const LETTER: &str = "eacute";
const MOVED: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 120.0, 550.0];
const MIRRORED: [f64; 6] = [-1.0, 0.0, 0.0, 1.0, 420.0, 550.0];

/// [`font`] with glyphs to build from, each a rectangle 300 units wide and 200 high from (0, 0) on, and [`LETTER`] with `base` placed
/// by `by` in both masters.
fn built(base: &str, by: [f64; 6]) -> Session {
    let mut s = font();
    #[allow(clippy::type_complexity)]
    let new: [(&str, Option<u32>, Option<(&str, &str)>); 7] = [
        ("acutecomb", Some(0x301), Some(("Mark", "Nonspacing"))),
        ("acute", Some(0xB4), Some(("Mark", "Spacing"))),
        ("sign.beside", None, Some(("Mark", "Spacing Combining"))),
        ("mark.on", None, Some(("Mark", "Nonspacing"))),
        ("_part.bowl", None, None),
        ("small", Some(0x73), Some(("Letter", "Lowercase"))),
        (LETTER, Some(0xE9), Some(("Letter", "Lowercase"))),
    ];
    for (name, code, _) in new {
        let unicodes: Vec<u32> = code.into_iter().collect();
        s.execute("glyph.newGlyph", &json!({"name": name, "unicodes": unicodes, "width": 600})).unwrap();
    }
    let placed = |name: &str, by: [f64; 6]| {
        let mut component = Component::new(name, 0.0, 0.0);
        component.transform = Transform::Matrix(by);
        component.info.alignment = Alignment::Disabled;
        Shape::Component(component)
    };
    s.edit("glyphs with components", |font| {
        for (name, _, kind) in new {
            let mut glyph = font.glyph_mut(name)?;
            glyph.export = name != "_part.bowl";
            glyph.info.category = kind.map(|(category, _)| category.to_string());
            glyph.info.sub_category = kind.map(|(_, sub_category)| sub_category.to_string());
            for layer in &mut glyph.layers {
                layer.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 300.0, 200.0))];
                if name == LETTER {
                    layer.shapes = vec![placed("n", [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), placed(base, by)];
                }
                if name == "mark.on" {
                    layer.shapes.push(placed("acutecomb", [0.5, 0.0, 0.0, 0.5, 60.0, 260.0]));
                }
            }
        }
        Ok(())
    })
    .unwrap();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "n\u{e9}o", "size": 300}]}})).unwrap();
    s
}

/// Edit at [`LETTER`] in the line néo, in a window high enough for the whole of Properties.
fn opened(base: &str, by: [f64; 6]) -> TestApp {
    opened_in(built(base, by), LETTER)
}

/// Edit at `letter`, which stands in the line that `session` has noted.
pub(super) fn opened_in(session: Session, letter: &str) -> TestApp {
    let mut t = TestApp::with(session);
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    t.frames.screen(egui::vec2(1440.0, 2400.0));
    go(&mut t, json!({"place": "edit", "glyph": letter}));
    t.frames(6);
    t
}

/// The same with the accent open.
fn accent() -> TestApp {
    let mut t = opened("acutecomb", MOVED);
    open(&mut t, json!({"component": 1}));
    assert_eq!(now(&t), inside("acutecomb"));
    t
}

pub(super) fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(6);
}

fn open(t: &mut TestApp, params: Value) {
    run(t, "component.editBaseGlyph", params);
}

/// The letter in the line of a side, the glyph that is edited there, the one on today's canvas, and whether it stands in the letter.
pub(super) type Now = (String, String, String, bool);

fn now_on(t: &TestApp, second: bool) -> Now {
    let (letter, glyph) = in_line(t, second);
    (letter, glyph, t.app.view.tab().glyph.clone().unwrap(), t.app.view.stands().is_some())
}

/// The letter in the line of a side, and the glyph that is edited there.
fn in_line(t: &TestApp, second: bool) -> (String, String) {
    let edit = t.edit(second);
    (edit.letter().unwrap().to_string(), edit.glyph().unwrap().to_string())
}

pub(super) fn now(t: &TestApp) -> Now {
    now_on(t, false)
}

fn inside(glyph: &str) -> Now {
    (LETTER.into(), glyph.into(), glyph.into(), true)
}

pub(super) fn itself(glyph: &str) -> Now {
    (glyph.into(), glyph.into(), glyph.into(), false)
}

/// Where a point of the edited glyph is on the screen.
pub(super) fn on_screen(t: &TestApp, x: f64, y: f64) -> Pos2 {
    apply::camera(&t.app).to_screen(Point::new(x, y))
}

/// Where a point of the letter in the line is on the screen, whatever is open in it.
fn in_letter(t: &TestApp, x: f64, y: f64) -> Pos2 {
    apply::camera(&t.app).letter().to_screen(Point::new(x, y))
}

/// Where the letter in the line stands on the screen, and how large.
pub(super) fn stood(t: &TestApp) -> (Pos2, f64) {
    (in_letter(t, 0.0, 0.0), t.app.view.canvas.zoom)
}

pub(super) fn assert_stands(t: &TestApp, before: (Pos2, f64), what: &str) {
    let now = stood(t);
    assert!((now.0 - before.0).length() < 1.0 && (now.1 / before.1 - 1.0).abs() < 1e-6, "{what}: {before:?}, then {now:?}");
}

/// Gives the line another line spacing in the label over it, as a step of its own.
pub(super) fn space_lines(t: &mut TestApp, percent: &str) {
    let field = numbers(t, "Line spacing").remove(0);
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    chord(t, "a");
    t.ok("ui.text", json!({"text": percent}));
    key(t, "Return", json!({}));
    t.frames(4);
}

fn texts(t: &TestApp) -> usize {
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    state["texts"]["texts"].as_array().unwrap().len()
}

pub(super) fn lead(t: &TestApp) -> f64 {
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    state["texts"]["texts"][0]["lead"].as_f64().unwrap()
}

pub(super) fn undo(t: &mut TestApp) {
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(6);
}

/// [`opened`] with an accent in a line much higher than the paper. `alone`: the letter shows alone.
fn in_high_line(alone: bool) -> TestApp {
    let mut t = opened("acutecomb", MOVED);
    space_lines(&mut t, "300");
    if alone {
        run(&mut t, "view.oneGlyph", json!({"on": true}));
    }
    run(&mut t, "view.setZoom", json!({"size": 1200, "center": [600, 400]}));
    assert_eq!((now(&t), t.app.places.as_ref().unwrap().one_glyph()), (itself(LETTER), Some(alone)));
    t
}

pub(super) fn select(t: &mut TestApp, item: Item) {
    t.app.select(Selection::from_items([item]));
    t.frames(4);
}

/// Presses the control `name` that is the `nth` from the top of those in the panels at the right.
pub(super) fn tap(t: &mut TestApp, name: &str, nth: usize) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let side = |e: &Value, side: usize| e["rect"][side].as_f64().unwrap_or(f64::MIN);
    let fits = |e: &&Value| e["label"] == name && side(e, 0) > 1100.0 && e["role"] != "label";
    let mut found: Vec<&Value> = all["elements"].as_array().unwrap().iter().filter(fits).collect();
    found.sort_by(|a, b| side(a, 1).total_cmp(&side(b, 1)));
    let id = found.get(nth).unwrap_or_else(|| panic!("no `{name}` {nth} in {all}"))["id"].clone();
    reveal(t, &id);
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
}

const EDIT: &str = "Edit Base Glyph";

fn twice(t: &mut TestApp, _: &str, by: [f64; 6]) {
    let at = Affine::new(by) * Point::new(150.0, 70.0);
    let at = on_screen(t, at.x, at.y);
    t.ok("ui.click", json!({"x": at.x, "y": at.y, "count": 2}));
    t.frames(6);
}

fn sign(t: &mut TestApp, _: &str, _: [f64; 6]) {
    select(t, Item::Shape(1));
    tap(t, EDIT, 0);
}

fn menu(t: &mut TestApp, _: &str, _: [f64; 6]) {
    select(t, Item::Shape(1));
    tap(t, "Panel Menu", 0);
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let row = |e: &&Value| e["label"] == EDIT && e["role"].as_str().is_some_and(|role| role.starts_with("menuItem"));
    let id = all["elements"].as_array().unwrap().iter().find(row).unwrap_or_else(|| panic!("no row in {all}"))["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
}

/// The row of the component in the section Components, which shows while nothing is selected. It has its signs under the pointer.
fn list(t: &mut TestApp, base: &str, _: [f64; 6]) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let side = |e: &Value, side: usize| e["rect"][side].as_f64().unwrap_or(f64::MAX);
    let rows = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == base && e["role"] == "button" && side(e, 0) > 1100.0);
    let row = rows.min_by(|a, b| side(a, 1).total_cmp(&side(b, 1))).unwrap_or_else(|| panic!("no row `{base}` in {all}"));
    let id = row["id"].clone();
    reveal(t, &id);
    let at = crate::control::shown_at(&t.app, &id).unwrap();
    hover(t, at);
    tap(t, EDIT, 0);
}

fn by_index(t: &mut TestApp, _: &str, _: [f64; 6]) {
    open(t, json!({"component": 1}));
}

fn by_name(t: &mut TestApp, base: &str, _: [f64; 6]) {
    open(t, json!({"glyph": base}));
}

fn by_letter(t: &mut TestApp, base: &str, _: [f64; 6]) {
    let layer = masters(&t.app.session).remove(0);
    open(t, json!({"in": LETTER, "layer": layer, "glyph": base}));
}

fn selected(t: &mut TestApp, _: &str, _: [f64; 6]) {
    select(t, Item::Shape(1));
    open(t, json!({}));
}

/// The kinds of components times the ways in. The Layers panel sends the command as `by_index` does, with the glyph and the layer:
/// `edit::layers::tests` presses its row.
#[test]
fn every_kind_of_component_opens_by_every_way_in() {
    type Kind = (&'static str, &'static str, [f64; 6], bool);
    let kinds: [Kind; 8] = [
        ("an accent", "acutecomb", MOVED, true),
        ("a spacing accent", "acute", MOVED, true),
        ("a mark with a mark on it", "mark.on", MOVED, true),
        ("a part without a place", "_part.bowl", MOVED, true),
        ("a letter", "small", MOVED, false),
        ("a spacing combining mark", "sign.beside", MOVED, false),
        ("a mirrored accent", "acutecomb", MIRRORED, true),
        ("an accent scaled to nothing", "acutecomb", [0.0, 0.0, 0.0, 0.0, 120.0, 550.0], true),
    ];
    type Way = (&'static str, fn(&mut TestApp, &str, [f64; 6]));
    let ways: [Way; 8] = [
        ("a double click", twice),
        ("the sign in Properties", sign),
        ("the menu in Properties", menu),
        ("the list of components", list),
        ("the command with an index", by_index),
        ("the command with a name", by_name),
        ("the command with the letter", by_letter),
        ("the command with the component selected", selected),
    ];
    for (kind, base, by, in_place) in kinds {
        for (way, go_in) in ways {
            if way == "a double click" && by[0] == 0.0 {
                // Nothing shows that one could press.
                continue;
            }
            let mut t = opened(base, by);
            assert_eq!((now(&t), labels(&mut t)), (itself(LETTER), 1), "{kind}, before {way}");
            let before = steps(&t);
            go_in(&mut t, base, by);
            assert_eq!(now(&t), if in_place { inside(base) } else { itself(base) }, "{kind} by {way}");
            // A letter goes behind the held one in its line; the list of components offers it a line of its own.
            let lines = if !in_place && way == "the list of components" { 2 } else { 1 };
            assert_eq!((labels(&mut t), steps(&t)), (lines, before), "{kind} by {way}");
            if in_place {
                // Scaled to nothing it shows alone at the place of the component, as it is drawn.
                let expected = if by[0] == 0.0 { Affine::translate((by[4], by[5])) } else { Affine::new(by) };
                assert_eq!(t.app.view.stands().unwrap().by, expected, "{kind} by {way}");
            }
        }
    }
}

#[test]
fn a_double_click_opens_a_locked_accent() {
    let mut session = built("acutecomb", MOVED);
    session
        .edit("lock", |font| {
            let mut glyph = font.glyph_mut(LETTER)?;
            for layer in &mut glyph.layers {
                if let Some(Shape::Component(part)) = layer.shapes.get_mut(1) {
                    part.info.locked = true;
                }
            }
            Ok(())
        })
        .unwrap();
    let mut t = opened_in(session, LETTER);
    twice(&mut t, "acutecomb", MOVED);
    assert_eq!(now(&t), inside("acutecomb"));
}

/// From another place the letter comes first and the accent opens over it, and Escape leads back to that place in the end.
#[test]
fn an_accent_opens_from_a_place_without_a_canvas() {
    let mut t = opened("acutecomb", MOVED);
    go(&mut t, json!({"place": "glyphs", "glyph": "n"}));
    open(&mut t, json!({"in": LETTER, "component": 1}));
    assert_eq!(now(&t), inside("acutecomb"));
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert_eq!(now(&t), itself(LETTER));
}

#[test]
fn a_command_that_names_no_component_opens_nothing() {
    let mut t = opened("acutecomb", MOVED);
    let wrong = [
        json!({"component": 7}),
        json!({"component": 1, "glyph": "small"}),
        json!({"in": "nothing", "component": 1}),
        json!({"layer": "nothing", "component": 1}),
        json!({"glyph": "nothing"}),
        json!({}),
    ];
    for params in wrong {
        t.error("engine.execute", json!({"command": "component.editBaseGlyph", "params": params}));
        t.frames(4);
        assert_eq!(now(&t), itself(LETTER));
    }
}

/// One level each: what is selected, the accent, the letter. The view is then as it was, and the component is selected.
#[test]
fn escape_leads_back_level_by_level() {
    let mut t = opened("mark.on", MOVED);
    let view = |t: &TestApp| (t.app.view.canvas.zoom, t.app.view.canvas.center);
    let same = |a: (f64, Point), b: (f64, Point)| (a.0 / b.0 - 1.0).abs() < 1e-6 && (a.1 - b.1).hypot() < 0.1;
    let before = view(&t);
    open(&mut t, json!({"component": 1}));
    assert!(t.app.view.selected().selection.is_empty());
    let near = view(&t);
    assert!(near.0 > before.0, "it is small, so the view came nearer");
    open(&mut t, json!({"component": 1}));
    assert_eq!(now(&t), inside("acutecomb"));
    let deep = t.app.view.stands().unwrap().clone();
    assert_eq!((deep.path.len(), deep.root.as_str()), (2, LETTER));
    assert_eq!(deep.by, Affine::new(MOVED) * Affine::new([0.5, 0.0, 0.0, 0.5, 60.0, 260.0]));
    run(&mut t, "view.zoomIn", json!({}));
    select(&mut t, Item::Point(0, 0));

    let escape = |t: &mut TestApp| {
        key(t, "Escape", json!({}));
        t.frames(4);
        (now(t), t.app.view.selected().selection.clone())
    };
    let shape = Selection::from_items([Item::Shape(1)]);
    assert_eq!(escape(&mut t), (inside("acutecomb"), Selection::new()));
    assert_eq!(escape(&mut t), (inside("mark.on"), shape.clone()));
    assert!(same(view(&t), near), "{:?} {near:?}", view(&t));
    assert_eq!(escape(&mut t), (inside("mark.on"), Selection::new()));
    assert_eq!(escape(&mut t), (itself(LETTER), shape));
    assert!(same(view(&t), before), "{:?} {before:?}", view(&t));
}

/// The first Escape with another tool than Select takes Select, and what is open stays.
#[test]
fn a_drawing_tool_goes_before_what_is_open() {
    let mut t = accent();
    key(&mut t, "p", json!({}));
    assert_eq!(now(&t), inside("acutecomb"));
    for expected in [inside("acutecomb"), itself(LETTER)] {
        key(&mut t, "Escape", json!({}));
        t.frames(4);
        assert_eq!(now(&t), expected);
    }
}

#[test]
fn undo_of_a_change_in_the_accent_keeps_it_open() {
    let mut t = accent();
    chord(&mut t, "a");
    key(&mut t, "ArrowRight", json!({}));
    let left = |t: &TestApp| crate::places::testing::sides(t, "acutecomb", 0).0;
    assert_eq!(left(&t), 1.0);
    for (mods, expected) in [(json!({"cmd": true}), 0.0), (json!({"cmd": true, "shift": true}), 1.0)] {
        key(&mut t, "z", mods);
        t.frames(8);
        assert_eq!((left(&t), now(&t), labels(&mut t)), (expected, inside("acutecomb"), 1));
    }
}

#[test]
fn undo_that_takes_the_component_out_closes_it() {
    let mut t = opened("acutecomb", MOVED);
    run(&mut t, "glyph.addComponent", json!({"glyph": LETTER, "component": "mark.on", "allMasters": true}));
    open(&mut t, json!({"component": 2}));
    assert_eq!(now(&t).1, "mark.on");
    chord(&mut t, "z");
    t.frames(8);
    assert_eq!(now(&t), itself(LETTER));
}

#[test]
fn an_accent_that_is_renamed_stays_open_and_one_that_is_gone_closes() {
    let mut t = accent();
    run(&mut t, "glyph.rename", json!({"glyph": "acutecomb", "newName": "acute.over"}));
    t.frames(4);
    assert_eq!(now(&t), inside("acute.over"));
    run(&mut t, "glyph.rename", json!({"glyph": LETTER, "newName": "e.acute"}));
    t.frames(4);
    assert_eq!((now(&t).0.as_str(), now(&t).1.as_str()), ("e.acute", "acute.over"));
    run(&mut t, "glyph.removeGlyph", json!({"glyphs": ["acute.over"], "components": "remove"}));
    t.frames(4);
    assert_eq!(now(&t), itself("e.acute"));
}

#[test]
fn the_next_glyph_is_that_after_the_letter() {
    // In the order of the font, where é stands behind e. The accent stands behind z.
    for (id, there) in [("Home", "e"), ("End", "f")] {
        let mut t = accent();
        key(&mut t, id, json!({}));
        t.frames(6);
        assert_eq!(now(&t), itself(there), "{id}");
    }
}

#[test]
fn tools_that_work_on_the_letter_close_it_and_the_hand_does_not() {
    for (tool, stays) in [("text", false), ("space", false), ("kern", false), ("hint", false), ("hand", true), ("zoom", true), ("pen", true)] {
        let mut t = accent();
        go(&mut t, json!({"place": "edit", "tool": tool}));
        t.frames(4);
        let expected = if stays { "acutecomb" } else { LETTER };
        assert_eq!(in_line(&t, false), (LETTER.to_string(), expected.to_string()), "{tool}");
        assert_eq!(t.app.view.stands().is_some(), stays, "{tool}");
    }
}

#[test]
fn the_linked_side_stays_on_the_letter() {
    let mut t = opened("acutecomb", MOVED);
    go(&mut t, json!({"place": "edit", "glyph": LETTER, "fit": false, "second": true}));
    t.frames(6);
    let active = t.app.places.as_ref().unwrap().active_side();
    open(&mut t, json!({"component": 1}));
    assert_eq!(now_on(&t, active), inside("acutecomb"));
    assert_eq!(in_line(&t, !active), (LETTER.to_string(), LETTER.to_string()));
}

#[test]
fn another_font_in_front_closes_it() {
    let mut t = accent();
    open_beside(&mut t);
    for index in [1, 0] {
        run(&mut t, "document.activate", json!({"index": index}));
        assert_eq!(now(&t).0, now(&t).1, "font {index}");
    }
    assert_eq!(now(&t), itself(LETTER));
}

pub(super) fn to_weight(t: &mut TestApp, at: f64) {
    go(t, json!({"place": "edit", "axes": {"wght": at}}));
    t.frames(6);
}

/// Between two drawings the letter shows whole, and back at one the accent is open again. A master whose letter has no such component
/// closes it.
#[test]
fn the_accent_goes_along_to_every_weight_that_has_it() {
    let mut t = accent();
    to_weight(&mut t, 500.0);
    assert_eq!(now(&t).1, "acutecomb");
    to_weight(&mut t, 900.0);
    assert_eq!(now(&t), inside("acutecomb"));
    let bold = masters(&t.app.session).remove(1);
    to_weight(&mut t, 100.0);
    run(&mut t, "edit.delete", json!({"glyph": LETTER, "layer": bold, "shapes": [1]}));
    assert_eq!(now(&t), inside("acutecomb"), "this weight has it still");
    to_weight(&mut t, 900.0);
    assert_eq!(now(&t), itself(LETTER));
}

/// A node follows the pointer in a mirrored accent, and the accent stands still under it all the while.
#[test]
fn a_node_of_a_mirrored_accent_goes_where_the_pointer_does() {
    let mut t = opened("acutecomb", MIRRORED);
    open(&mut t, json!({"component": 1}));
    let node = |t: &TestApp| {
        let font = t.app.session.font().unwrap();
        let Shape::Path(path) = &font.glyph("acutecomb").unwrap().layer(&font.masters[0].id).unwrap().shapes[0] else { panic!("a path") };
        path.nodes[0].point()
    };
    let place = t.app.view.place();
    let (before, from) = (node(&t), on_screen(&t, node(&t).x, node(&t).y));
    let to = from + egui::vec2(60.0, 40.0);
    drag(&mut t, PointerButton::Primary, from, to);
    let after = node(&t);
    assert!(after.x < before.x && after.y < before.y, "{before:?} {after:?}");
    assert!((on_screen(&t, after.x, after.y) - to).length() < 12.0, "beside the pointer by no more than it snaps");
    assert_eq!(t.app.view.place(), place);
}

/// While a tool drags, the place is the one from before, wherever a change in between would put the accent.
#[test]
fn the_place_stands_still_while_a_tool_drags() {
    let mut t = accent();
    let from = on_screen(&t, 0.0, 0.0);
    let place = t.app.view.place();
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    t.frame_with(vec![egui::Event::PointerMoved(from)]);
    t.frame_with(vec![button(from, true)]);
    for part in 1..=6u8 {
        t.frame_with(vec![egui::Event::PointerMoved(from + egui::vec2(-8.0, 8.0) * f32::from(part))]);
        assert_eq!(t.app.view.place(), place, "step {part}");
    }
    assert!(t.app.tools.changes(), "the drag is under way");
    t.frame_with(vec![button(from + egui::vec2(-48.0, 48.0), false)]);
    t.frames(3);
    assert_eq!(now(&t), inside("acutecomb"));
}

/// A click on another letter opens that one, and the accent closes.
#[test]
fn another_letter_closes_it() {
    let mut t = accent();
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    assert_eq!(now(&t), itself("o"));
    // Asked for by its own name, the accent is a letter of the text.
    let mut t = accent();
    go(&mut t, json!({"place": "edit", "glyph": "acutecomb"}));
    t.frames(6);
    assert_eq!(now(&t), itself("acutecomb"));
}

/// What one pass paints, with the canvas over what the texts painted.
pub(super) fn painted(t: &mut TestApp) -> Vec<egui::Shape> {
    t.frames.record_paint();
    t.frame();
    let mut paint = t.frames.take_paint().unwrap();
    // Nobody draws this frame; egui wants to be told that its textures are not needed.
    paint.textures_delta.clear();
    std::mem::take(&mut paint.shapes).into_iter().map(|clipped| clipped.shape).collect()
}

/// Where the letters of this color are painted on the paper.
pub(super) fn letters_in(t: &mut TestApp, color: egui::Color32) -> Vec<Rect> {
    let is_one = |shape: &&egui::Shape| matches!(shape, egui::Shape::Mesh(mesh) if mesh.vertices.iter().any(|vertex| vertex.color == color));
    let (all, paper) = (painted(t), t.app.view.canvas.rect);
    all.iter().filter(is_one).map(egui::Shape::visual_bounding_rect).filter(|area| paper.intersects(*area)).collect()
}

pub(super) fn pale(t: &mut TestApp) -> Vec<Rect> {
    letters_in(t, LIGHT.pale)
}

/// The letter lies pale under the open accent and has no other accent in it. Between two drawings it shows whole and black, as it does
/// when the accent is closed.
#[test]
fn the_letter_is_pale_and_without_the_open_accent() {
    let mut t = accent();
    let letter = apply::camera(&t.app).letter();
    let stem = Rect::from_two_pos(letter.to_screen(Point::new(50.0, 0.0)), letter.to_screen(Point::new(450.0, 500.0)));
    let shown = pale(&mut t);
    let [area] = shown.as_slice() else { panic!("one letter is pale: {shown:?}") };
    assert!((area.min - stem.min).length() < 3.0 && (area.max - stem.max).length() < 3.0, "{area:?} is the n in the letter: {stem:?}");
    to_weight(&mut t, 500.0);
    assert!(pale(&mut t).is_empty(), "nothing is open between two drawings");
    to_weight(&mut t, 100.0);
    assert_eq!(pale(&mut t).len(), 1);
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert!(pale(&mut t).is_empty());
}

#[test]
fn no_numbers_stand_under_the_letter_while_an_accent_is_open() {
    let mut t = opened("acutecomb", MOVED);
    show(&mut t, "view.showInfo");
    assert!(found(&mut t, "Width 600").is_some());
    open(&mut t, json!({"component": 1}));
    assert!(found(&mut t, "Width 600").is_none());
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert!(found(&mut t, "Width 600").is_some());
}

/// Presses the cross of the bar, beside the button that says `users`.
fn close(t: &mut TestApp, users: &str, clicks: usize) {
    let bar = rect(t, users);
    assert!(t.app.view.canvas.rect.contains_rect(bar));
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let beside = |e: &&Value| e["label"] == "Close" && e["rect"][1].as_f64().is_some_and(|top| (top as f32 - bar.top()).abs() < 4.0);
    let id = all["elements"].as_array().unwrap().iter().find(beside).unwrap_or_else(|| panic!("no way back in {all}"))["id"].clone();
    t.ok("ui.click", json!({"element": id, "count": clicks}));
    t.frames(6);
}

/// Its name, how many glyphs change with it, and the way back one level.
#[test]
fn the_bar_names_what_is_open_shows_its_users_and_closes_it() {
    let mut t = opened("mark.on", MOVED);
    assert!(found(&mut t, "In 1 glyph").is_none());
    open(&mut t, json!({"component": 1}));
    assert!(found(&mut t, "In 1 glyph").is_some(), "{LETTER} alone has it");
    open(&mut t, json!({"component": 1}));
    for expected in [inside("mark.on"), itself(LETTER)] {
        close(&mut t, "In 1 glyph", 1);
        // Later than the second click of a double one.
        t.frames(30);
        assert_eq!((now(&t), &t.app.view.selected().selection), (expected, &Selection::from_items([Item::Shape(1)])));
    }
    assert!(found(&mut t, "In 1 glyph").is_none());

    let mut t = accent();
    press(&mut t, "In 2 glyphs");
    t.frames(4);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "glyphs");
}

/// The second click finds neither the cross of the level that is open now nor its button.
#[test]
fn a_double_click_on_the_cross_closes_one_level() {
    let mut t = opened("mark.on", MOVED);
    open(&mut t, json!({"component": 1}));
    open(&mut t, json!({"component": 1}));
    assert_eq!(now(&t), inside("acutecomb"));
    close(&mut t, "In 1 glyph", 2);
    t.frames(30);
    assert_eq!((now(&t), &t.app.view.selected().selection), (inside("mark.on"), &Selection::from_items([Item::Shape(1)])));
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "edit");
}

/// A field gives way to the bar as its label comes to the height of it, but not while somebody types in it.
#[test]
fn a_number_that_is_typed_outlasts_a_scroll_under_the_bar() {
    let field = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"prefix": "Line spacing"}));
        let paper = t.app.view.canvas.rect;
        // It is a field of text while somebody types in it.
        let on_paper = |e: &&Value| {
            let at = |i: usize| e["rect"][i].as_f64().map(|v| v as f32);
            let is_field = e["role"] == "spinButton" || e["role"] == "textInput";
            is_field && at(0).zip(at(1)).is_some_and(|(x, y)| paper.contains(pos2(x, y)))
        };
        all["elements"].as_array().unwrap().iter().find(on_paper).map(|e| e["id"].clone())
    };
    let mut t = with_lines(&["n\u{e9}o"], LETTER);
    t.frames.screen(egui::vec2(1100.0, 900.0));
    t.frames(4);
    open(&mut t, json!({"component": 1}));
    let middle = t.app.view.canvas.rect.center();
    for types in [false, true] {
        run(&mut t, "view.setZoom", json!({"size": 600, "center": [150, 400]}));
        let bar = rect(&mut t, "In 2 glyphs");
        assert!(rect(&mut t, "Move Line").top() > bar.bottom() + 8.0);
        let id = field(&mut t).unwrap();
        if types {
            t.ok("ui.click", json!({"element": id}));
            t.frames(3);
            chord(&mut t, "a");
            t.ok("ui.text", json!({"text": "200"}));
        }
        for _ in 0..6 {
            t.ok("ui.wheel", json!({"x": middle.x, "y": middle.y, "dy": -80, "unit": "point"}));
        }
        t.frames(30);
        assert!(bar.y_range().contains(rect(&mut t, "Move Line").center().y), "types: {types}");
        assert_eq!(field(&mut t).is_some(), types);
    }
    key(&mut t, "Return", json!({}));
    t.frames(4);
    assert_eq!((lead(&t), now(&t)), (2.0, inside("acutecomb")));
}

/// The label of a line that begins above the paper stands where the bar does. A click there is the bar's alone.
#[test]
fn a_click_on_the_bar_does_not_reach_the_label_under_it() {
    let covered = || {
        let mut t = in_high_line(false);
        open(&mut t, json!({"component": 1}));
        assert_eq!(now(&t), inside("acutecomb"));
        let (bar, label) = (rect(&mut t, "In 2 glyphs"), rect(&mut t, "Move Line"));
        assert!(bar.y_range().contains(label.center().y), "{bar:?} lies over {label:?}");
        (t, bar)
    };
    let (mut t, bar) = covered();
    // On its name.
    t.ok("ui.click", json!({"x": bar.left() - 30.0, "y": bar.center().y}));
    t.frames(30);
    assert_eq!(now(&t), inside("acutecomb"));
    close(&mut t, "In 2 glyphs", 1);
    assert_eq!((now(&t), &t.app.view.selected().selection), (itself(LETTER), &Selection::from_items([Item::Shape(1)])));

    // The second click of two finds no bar any more.
    let (mut line, _) = covered();
    let mut glyph = in_high_line(true);
    open(&mut glyph, json!({"component": 1}));
    for (t, alone) in [(&mut line, false), (&mut glyph, true)] {
        close(t, "In 2 glyphs", 2);
        assert_eq!((now(t), &t.app.view.selected().selection), (itself(LETTER), &Selection::from_items([Item::Shape(1)])), "alone: {alone}");
        assert_eq!(t.app.places.as_ref().unwrap().one_glyph(), Some(alone));
    }

    let (mut t, _) = covered();
    press(&mut t, "In 2 glyphs");
    t.frames(4);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "glyphs");
}

/// The controls of the lines at the top of the canvas, and that the bar of the open accent covers none of any line.
fn beside_the_bar(t: &mut TestApp, what: &str) -> Vec<String> {
    const CONTROLS: [&str; 7] = ["Move Line", "Size", "Weight", "Line spacing", "Duplicate Line", "Delete Line", "Add Line"];
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let place = |e: &Value| {
        let at = |i: usize| e["rect"][i].as_f64().map(|v| v as f32);
        Some(Rect::from_min_max(pos2(at(0)?, at(1)?), pos2(at(2)?, at(3)?)))
    };
    // The words of a label are its value.
    let name = |e: &Value| e[if e["role"] == "label" { "value" } else { "label" }].as_str().map(str::to_string);
    let all: Vec<(String, Rect)> = all["elements"].as_array().unwrap().iter().filter_map(|e| Some((name(e)?, place(e)?))).collect();
    let users = all.iter().find(|(name, _)| *name == "In 2 glyphs").unwrap_or_else(|| panic!("{what}: no bar")).1;
    let bar = all.iter().find(|(name, at)| *name == "acutecomb" && at.contains_rect(users)).unwrap().1;
    let controls: Vec<&(String, Rect)> = all.iter().filter(|(name, _)| CONTROLS.contains(&name.as_str())).collect();
    let covered: Vec<_> = controls.iter().filter(|(_, at)| at.intersects(bar)).collect();
    assert!(covered.is_empty(), "{what}: {bar:?} covers {covered:?}");
    let paper = t.app.view.canvas.rect;
    let row = Rect::from_x_y_ranges(paper.x_range(), bar.y_range());
    controls.iter().filter(|(_, at)| row.contains(at.center())).map(|(name, _)| name.clone()).collect()
}

/// The label of a line that begins above the paper stands at the height of the bar. What the bar would cover gives way, at every width
/// of the window and place of the lines, and on either side of a split window. What has room beside it stays.
#[test]
fn the_bar_covers_no_control_of_a_line() {
    for (width, split) in [(1440.0, false), (1200.0, false), (1000.0, false), (1440.0, true)] {
        let mut t = with_lines(&["n\u{e9}o", "hno"], LETTER);
        t.frames.screen(egui::vec2(width, 900.0));
        t.frames(4);
        if split {
            go(&mut t, json!({"place": "edit", "glyph": LETTER, "fit": false, "second": true}));
            t.frames(6);
        }
        open(&mut t, json!({"component": 1}));
        assert_eq!(now_on(&t, split && t.app.places.as_ref().unwrap().active_side()), inside("acutecomb"));
        for y in [200, 0, -100, -200, -600, -1300, -2000] {
            run(&mut t, "view.setZoom", json!({"size": 600, "center": [150, y]}));
            beside_the_bar(&mut t, &format!("{width} wide, split: {split}, at {y}"));
        }
        run(&mut t, "view.setZoom", json!({"size": 1200, "center": [150, 0]}));
        let stay = beside_the_bar(&mut t, &format!("{width} wide, split: {split}, near"));
        if width == 1440.0 && !split {
            for name in ["Move Line", "Size", "Weight", "Duplicate Line", "Delete Line"] {
                assert!(stay.iter().any(|stays| stays == name), "no {name} in {stay:?}");
            }
        }
    }
}

/// An accent at the upper edge of the canvas comes down from under its bar as it opens, and the view from before is back afterwards.
#[test]
fn an_accent_opens_under_its_bar() {
    for alone in [false, true] {
        let mut t = in_high_line(alone);
        t.frames.screen(egui::vec2(1440.0, 900.0));
        t.frames(4);
        run(&mut t, "view.setZoom", json!({"size": 1200, "center": [270, 500]}));
        // Its upper edge, at 750, is that of the canvas.
        let half = f64::from(t.app.view.canvas.rect.height()) / 2.0 / t.app.view.scale();
        run(&mut t, "view.setZoom", json!({"size": 1200, "center": [270, 750.0 - half]}));
        let before = stood(&t);
        assert!((in_letter(&t, 270.0, 750.0).y - t.app.view.canvas.rect.top()).abs() < 2.0, "alone: {alone}");
        open(&mut t, json!({"component": 1}));
        assert_eq!(now(&t), inside("acutecomb"));
        let area = Rect::from_two_pos(on_screen(&t, 0.0, 0.0), on_screen(&t, 300.0, 200.0));
        let users = rect(&mut t, "In 2 glyphs");
        assert!(area.x_range().contains(users.center().x) && area.top() > users.bottom() + 4.0, "alone: {alone}: {area:?} at {users:?}");
        assert!(t.app.view.canvas.rect.contains_rect(area), "alone: {alone}: {area:?}");
        key(&mut t, "Escape", json!({}));
        t.frames(4);
        assert_stands(&t, before, &format!("alone: {alone}"));
    }
}

/// The glyphs of the line stand where the bar does, over one glyph alone. They come back with the letter.
#[test]
fn the_bar_takes_the_place_of_the_glyphs_of_the_line() {
    let mut t = in_high_line(true);
    assert!(found(&mut t, "Next Glyph in Line").is_some());
    open(&mut t, json!({"component": 1}));
    assert!(found(&mut t, "In 2 glyphs").is_some() && found(&mut t, "Next Glyph in Line").is_none());
    close(&mut t, "In 2 glyphs", 1);
    t.frames(30);
    assert_eq!(now(&t), itself(LETTER));
    assert!(found(&mut t, "Next Glyph in Line").is_some());
}

/// Undo can take a step of the line back while the accent is open. The letter then has another place on the canvas, and one goes back to
/// it there.
#[test]
fn the_way_back_finds_the_letter_after_the_lines_were_laid_out_anew() {
    for alone in [false, true] {
        let mut t = opened("acutecomb", MOVED);
        space_lines(&mut t, "300");
        if alone {
            run(&mut t, "view.oneGlyph", json!({"on": true}));
        }
        let before = stood(&t);
        open(&mut t, json!({"component": 1}));
        assert_eq!((now(&t), lead(&t)), (inside("acutecomb"), 3.0));
        undo(&mut t);
        assert_eq!((now(&t), lead(&t)), (inside("acutecomb"), 1.0), "alone: {alone}");
        key(&mut t, "Escape", json!({}));
        t.frames(4);
        assert_eq!((now(&t), &t.app.view.selected().selection), (itself(LETTER), &Selection::from_items([Item::Shape(1)])));
        assert_stands(&t, before, &format!("alone: {alone}"));
    }
}

/// [`built`] with these lines, and `glyph` held.
fn with_lines(texts: &[&str], glyph: &str) -> TestApp {
    let mut s = built("acutecomb", MOVED);
    let texts: Vec<Value> = texts.iter().map(|text| json!({"text": text, "size": 300})).collect();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": texts}})).unwrap();
    opened_in(s, glyph)
}

/// Opens the accent of the held letter, and comes so near that nothing else is in sight.
fn open_near(t: &mut TestApp) {
    open(t, json!({"component": 1}));
    run(t, "view.setZoom", json!({"size": 6000, "center": [150, 150]}));
    assert_eq!(now(t), inside("acutecomb"));
}

/// The step puts another letter in the place of the one with the open accent, or takes that one out.
#[test]
fn undo_that_takes_the_letter_away_goes_back_to_the_view_from_before() {
    for alone in [false, true] {
        let mut t = with_lines(&["no"], "n");
        if alone {
            run(&mut t, "view.oneGlyph", json!({"on": true}));
        }
        run(&mut t, "view.setZoom", json!({"size": 1200, "center": [240, 250]}));
        let before = stood(&t);
        pick(&mut t, LETTER);
        assert_eq!(now(&t), itself(LETTER));
        open_near(&mut t);
        undo(&mut t);
        assert_eq!(now(&t), itself("n"), "alone: {alone}");
        assert!((stood(&t).1 / before.1 - 1.0).abs() < 1e-6, "alone: {alone}: {} and not {}", stood(&t).1, before.1);
        let drawn = Rect::from_two_pos(in_letter(&t, 50.0, 0.0), in_letter(&t, 450.0, 500.0));
        assert!(t.app.view.canvas.rect.contains_rect(drawn), "alone: {alone}: {drawn:?} in {:?}", t.app.view.canvas.rect);
        if !alone {
            assert_stands(&t, before, "in the line");
        }
    }
}

/// The view is then the one the person had, and not one of the line that went.
#[test]
fn an_offered_line_with_an_open_accent_goes_back_to_the_lines() {
    let mut t = with_lines(&["no"], "n");
    run(&mut t, "view.setZoom", json!({"size": 900, "center": [240, 250]}));
    let before = stood(&t);
    go(&mut t, json!({"place": "edit", "glyph": LETTER}));
    t.frames(6);
    assert_eq!(now(&t), itself(LETTER));
    open(&mut t, json!({"component": 1}));
    assert_eq!(now(&t), inside("acutecomb"));
    press(&mut t, "Delete Line");
    t.frames(6);
    assert_eq!((now(&t), labels(&mut t)), (itself("n"), 1));
    assert_stands(&t, before, "without the offered line");
}

/// No letter is held then, and the line that is in use shows.
#[test]
fn a_line_that_is_deleted_or_copied_with_an_open_accent_leaves_letters_in_sight() {
    for (button, left) in [("Delete Line", 1), ("Duplicate Line", 3)] {
        let mut t = with_lines(&["n\u{e9}o", "hno"], LETTER);
        run(&mut t, "view.setZoom", json!({"size": 1200, "center": [600, 400]}));
        open_near(&mut t);
        press(&mut t, button);
        t.frames(6);
        assert!(t.app.view.stands().is_none(), "{button}");
        assert!(!letters_in(&mut t, LIGHT.ink).is_empty(), "{button}");
        assert_eq!(texts(&t), left, "{button}");
    }
}

/// The accent may have been so near that nothing of the next letter would show, and its line is higher than the paper.
#[test]
fn the_next_glyph_in_the_line_comes_into_sight_from_an_open_accent() {
    for alone in [false, true] {
        let mut t = in_high_line(alone);
        let zoom = t.app.view.canvas.zoom;
        open_near(&mut t);
        run(&mut t, "view.nextGlyphInLine", json!({}));
        assert_eq!(now(&t), itself("o"));
        assert!((t.app.view.canvas.zoom / zoom - 1.0).abs() < 1e-6, "alone: {alone}: {} and not {zoom}", t.app.view.canvas.zoom);
        let drawn = Rect::from_two_pos(in_letter(&t, 40.0, 0.0), in_letter(&t, 460.0, 500.0));
        assert!(t.app.view.canvas.rect.contains_rect(drawn), "alone: {alone}: {drawn:?} in {:?}", t.app.view.canvas.rect);
    }
}

/// A small accent comes nearer until one can work on it, around its middle, and the view from before is back when it closes. One that
/// is large already leaves the zoom as it is.
#[test]
fn a_small_accent_comes_nearer() {
    let long = |t: &TestApp| 300.0 * t.app.view.scale();
    let mut t = opened("acutecomb", MOVED);
    run(&mut t, "view.setZoom", json!({"size": 600, "center": [300, 400]}));
    let zoom = t.app.view.canvas.zoom;
    assert!(long(&t) > 150.0);
    open(&mut t, json!({"component": 1}));
    assert!((t.app.view.canvas.zoom / zoom - 1.0).abs() < 1e-6);
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    for _ in 0..12 {
        if long(&t) > 60.0 {
            run(&mut t, "view.zoomOut", json!({}));
        }
    }
    let before = (t.app.view.canvas.zoom, t.app.view.canvas.center);
    assert!(long(&t) <= 60.0);
    open(&mut t, json!({"component": 1}));
    assert_eq!(now(&t), inside("acutecomb"));
    assert!((long(&t) - 150.0).abs() < 1.0, "{}", long(&t));
    let area = Rect::from_two_pos(on_screen(&t, 0.0, 0.0), on_screen(&t, 300.0, 200.0));
    assert!(t.app.view.canvas.rect.contains_rect(area), "{area:?}");
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    let after = (t.app.view.canvas.zoom, t.app.view.canvas.center);
    assert!((after.0 / before.0 - 1.0).abs() < 1e-6 && (after.1 - before.1).hypot() < 0.1, "{before:?} {after:?}");
}

/// One level for a double click, on the pale letter as on the paper. The component that lies there does not open, and a single click
/// closes nothing.
#[test]
fn a_double_click_beside_the_accent_closes_it() {
    for on_paper in [false, true] {
        let mut t = accent();
        let paper = t.app.view.canvas.rect;
        // In the black of the n of the letter, in units of the accent.
        let at = if on_paper { pos2(paper.center().x, paper.bottom() - 30.0) } else { on_screen(&t, 130.0, -300.0) };
        assert!(paper.contains(at));
        t.ok("ui.click", json!({"x": at.x, "y": at.y}));
        t.frames(30);
        assert_eq!(now(&t), inside("acutecomb"), "on the paper: {on_paper}");
        t.ok("ui.click", json!({"x": at.x, "y": at.y, "count": 2}));
        t.frames(6);
        assert_eq!((now(&t), labels(&mut t)), (itself(LETTER), 1), "on the paper: {on_paper}");
        assert_eq!(t.app.view.selected().selection, Selection::from_items([Item::Shape(1)]));
    }
}

/// Another letter opens by its black alone while an accent is open. In its white the first click of the two that lead back opens
/// nothing.
#[test]
fn the_white_of_another_letter_is_beside_the_accent() {
    for alone in [false, true] {
        let mut t = in_high_line(alone);
        let before = stood(&t);
        open(&mut t, json!({"component": 1}));
        // Over the o, which begins at 640. In the line the view went along to the accent, and the right of the o is out of it.
        let at = in_letter(&t, 700.0, 800.0);
        assert!(t.app.view.canvas.rect.contains(at));
        t.ok("ui.click", json!({"x": at.x, "y": at.y}));
        t.frames(30);
        assert_eq!(now(&t), inside("acutecomb"), "alone: {alone}");
        t.ok("ui.click", json!({"x": at.x, "y": at.y, "count": 2}));
        t.frames(6);
        assert_eq!((now(&t), &t.app.view.selected().selection), (itself(LETTER), &Selection::from_items([Item::Shape(1)])), "alone: {alone}");
        assert_eq!(t.app.places.as_ref().unwrap().one_glyph(), Some(alone));
        assert_stands(&t, before, &format!("alone: {alone}"));
    }

    let mut t = in_high_line(false);
    open(&mut t, json!({"component": 1}));
    let zoom = t.app.view.canvas.zoom;
    let at = in_letter(&t, 700.0, 250.0);
    assert!(t.app.view.canvas.rect.contains(at));
    t.ok("ui.click", json!({"x": at.x, "y": at.y}));
    t.frames(6);
    assert_eq!((now(&t), t.app.view.canvas.zoom), (itself("o"), zoom), "the view stays under the pointer");
}

/// The list has the components of the letter, whichever of its two drawings the canvas shows.
#[test]
fn the_list_of_components_opens_its_own_while_the_background_is_edited() {
    let mut t = opened("acutecomb", MOVED);
    run(&mut t, "path.editBackground", json!({"on": true}));
    assert!(t.app.view.edits_background());
    list(&mut t, "acutecomb", MOVED);
    assert_eq!(now(&t), inside("acutecomb"));
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    // The canvas left the background as the accent opened, so the letter shows its components again.
    let back = (itself(LETTER), Selection::from_items([Item::Shape(1)]));
    assert_eq!((now(&t), t.app.view.selected().selection.clone()), back, "the component is selected again");
}

/// Properties are those of the node of the accent, not of what has its number in the letter.
#[test]
fn properties_are_about_the_open_accent() {
    let mut t = accent();
    select(&mut t, Item::Point(0, 2));
    let field = numbers(&mut t, "Horizontal position").pop().unwrap();
    crate::places::testing::type_into(&mut t, &field, "310");
    t.frames(4);
    let font = t.app.session.font().unwrap();
    let Shape::Path(path) = &font.glyph("acutecomb").unwrap().layer(&font.masters[0].id).unwrap().shapes[0] else { panic!("a path") };
    assert_eq!(path.nodes[2].x, 310.0);
}
