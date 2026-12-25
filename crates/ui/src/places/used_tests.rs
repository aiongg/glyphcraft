//! Delete and Backspace over the whole window: what is used last has them.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, ViewportId, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::color::palette;
use glyphcraft_model::{Font, Shape};
use glyphcraft_spacing::kerning::{Direction, KernIndex};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use crate::app::GlyphCraftApp;
use crate::places::edit::texts::RECORD;
use crate::places::testing::{
    choose, chord, drag, go, key, masters, numbers, open_in_bar, press, rect, reveal, sides, started, steps, two_axes, type_into,
};
use crate::shell::dock::PanelId;
use crate::testing::TestApp;
use crate::testing::native::NativeApp;

/// Opens the app.
type Start = fn() -> TestApp;
/// One thing that is done in the app.
type Step = fn(&mut TestApp);

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(3);
}

/// What is called exactly `name`, in the order it is drawn.
fn called(t: &mut TestApp, name: &str) -> Vec<Value> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name).cloned().collect()
}

/// Presses the first thing called exactly `name`.
fn click_first(t: &mut TestApp, name: &str) {
    let id = called(t, name).first().unwrap_or_else(|| panic!("no `{name}`"))["id"].clone();
    reveal(t, &id);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

fn click(t: &mut TestApp, at: Pos2, mods: &[&str]) {
    t.ok("ui.click", json!({"x": at.x, "y": at.y, "mods": mods}));
    t.frames(4);
}

/// Edit with the tool Kerning at n o, which the group of n and h kerns by -30. The panel Kerning shows that group.
fn kerned() -> TestApp {
    let mut t = started();
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["n", "h"], "group": "n"}));
    run(&mut t, "kerning.setPair", json!({"left": "@n", "right": "o", "value": -30}));
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
    key(&mut t, "G", json!({}));
    press(&mut t, "Right side");
    let row = in_kerning(&mut t, "h")[0];
    click(&mut t, row.center(), &[]);
    t
}

/// Where the things of the panel Kerning called `name` stand, from the top down.
fn in_kerning(t: &mut TestApp, name: &str) -> Vec<Rect> {
    let edge = rect(t, "Delete Group").right() + 12.0;
    let at = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap() as f32;
    let all = called(t, name);
    let shown = all.iter().filter(|e| e["visible"] == true);
    let rects = shown.map(|e| Rect::from_min_max(pos2(at(e, 0), at(e, 1)), pos2(at(e, 2), at(e, 3))));
    let mut rects: Vec<Rect> = rects.filter(|rect| rect.right() <= edge).collect();
    rects.sort_by(|a, b| a.top().total_cmp(&b.top()));
    rects
}

/// Presses the glyph h of the group: under the row of the group, which names it too.
fn letter(t: &mut TestApp) {
    let glyph = in_kerning(t, "h")[1].center();
    click(t, glyph, &[]);
}

/// The kerning of n and o, the glyphs in their group, and the drawing of n.
fn canvas(t: &TestApp) -> (Option<f64>, Vec<String>, usize) {
    let font = t.app.session.font().unwrap();
    let id = masters(&t.app.session)[0].clone();
    let value = KernIndex::new(font).lookup(Direction::Ltr, &id, "n", "o").unwrap().map(|applied| applied.value);
    let group = font.glyphs.iter().filter(|g| g.kern_groups.right.as_deref() == Some("n")).map(|g| g.name.to_string()).collect();
    (value, group, font.glyph("n").unwrap().layer(&id).unwrap().shapes.len())
}

/// Edit with the drawing of n.
fn drawing() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t
}

/// The font as it is now. It is another one after every change.
fn font(t: &TestApp) -> Arc<Font> {
    Arc::clone(&t.app.session.active().unwrap().font)
}

/// How many shapes n has in each master.
fn shapes(t: &TestApp) -> Vec<usize> {
    shapes_in(&t.app)
}

fn shapes_in(app: &GlyphCraftApp) -> Vec<usize> {
    let glyph = app.session.font().unwrap().glyph("n").unwrap();
    masters(&app.session).iter().map(|id| glyph.layer(id).unwrap().shapes.len()).collect()
}

/// Selects on the canvas, as nobody did it with a press or a command: the first node of n, or `all` of its path.
fn hold(t: &mut TestApp, all: bool) {
    let count = match &font(t).glyph("n").unwrap().layers[0].shapes[0] {
        Shape::Path(path) if all => path.nodes.len(),
        _ => 1,
    };
    t.app.select(Selection::from_items((0..count).map(|node| Item::Point(0, node))));
    t.frames(4);
}

/// A press in Layers that picks nothing: with nothing selected its trash can is off.
fn use_layers(t: &mut TestApp) {
    let trash = rect(t, "Delete Layer").center();
    click(t, trash, &[]);
}

fn lists(view: &str) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": view}));
    t
}

/// The masters, styles or axes of a font drawn at two weights in each of two widths.
fn wide(view: &str) -> TestApp {
    let mut t = started();
    t.app.session = two_axes();
    t.frames(2);
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": view}));
    t
}

/// The panel Palettes with two colors.
fn colored() -> TestApp {
    let mut t = drawing();
    panel(&mut t, "edit.palettes", true);
    click_first(&mut t, "New Palette");
    click_first(&mut t, "Add Color");
    t
}

fn colors(t: &TestApp) -> usize {
    palette::read(t.app.session.font().unwrap(), None).unwrap().rows()
}

/// The first color of the panel Palettes.
fn color(t: &mut TestApp) -> Value {
    color_rows(t)[0].clone()
}

/// The colors of the panel Palettes: their rows go over the trash can of the panel.
fn color_rows(t: &mut TestApp) -> Vec<Value> {
    let trash = f64::from(rect(t, "Delete Color").center().x);
    let over = |e: &&Value| e["rect"][0].as_f64().is_some_and(|x| x < trash) && e["rect"][2].as_f64().is_some_and(|x| x > trash);
    called(t, "Color").iter().filter(over).map(|e| e["id"].clone()).collect()
}

/// All pairs in the panel Kerning, n o on the canvas, and h o kerned at both weights.
fn paired() -> TestApp {
    let mut t = started();
    for master in masters(&t.app.session) {
        run(&mut t, "kerning.setPair", json!({"left": "h", "right": "o", "value": -20, "master": master}));
    }
    go(&mut t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
    choose(&mut t, "Which pairs", "All pairs");
    t
}

/// At how many weights h o is kerned.
fn pairs(t: &TestApp) -> usize {
    let index = KernIndex::new(t.app.session.font().unwrap());
    masters(&t.app.session).iter().filter(|id| index.lookup(Direction::Ltr, id, "h", "o").unwrap().is_some()).count()
}

/// n with a version called Kept, which every master has.
fn kept() -> TestApp {
    let mut t = drawing();
    press(&mut t, "New Version");
    let glyph = Arc::clone(font(&t).glyph("n").unwrap());
    let versions = glyph.layers.iter().filter(|layer| !layer.is_master_layer());
    for id in versions.map(|layer| layer.id.clone()) {
        run(&mut t, "layers.rename", json!({"glyph": "n", "layer": id, "name": "Saved in"}));
    }
    t
}

fn panel(t: &mut TestApp, id: &str, show: bool) {
    run(t, "window.togglePanel", json!({"panel": id, "show": show}));
}

/// Goes to another place and comes back.
fn away(t: &mut TestApp) {
    let place = t.app.places.as_ref().unwrap().first.place;
    go(t, json!({"place": if place == "proof" { "weights" } else { "proof" }}));
    go(t, json!({"place": place}));
}

/// A panel with something selected in it, how much of that kind the font has, and what takes the panel or its tab away.
struct Row {
    name: &'static str,
    open: fn() -> TestApp,
    select: fn(&mut TestApp),
    count: fn(&TestApp) -> usize,
    leave: fn(&mut TestApp),
}

const ROWS: [Row; 13] = [
    Row { name: "a glyph of a kerning group", open: kerned, select: letter, count: |t| canvas(t).1.len(), leave: |t| press(t, "Collisions") },
    Row {
        name: "a pair that comes to the canvas with the press",
        open: paired,
        select: |t| press(t, "ho "),
        count: pairs,
        leave: |t| press(t, "Collisions"),
    },
    Row {
        name: "a layer",
        open: drawing,
        select: |t| {
            press(t, "New Layer");
            click_first(t, "Layer 1");
        },
        count: |t| t.app.session.font().unwrap().glyph("n").unwrap().layers.len(),
        leave: |t| panel(t, "edit.layers", false),
    },
    Row {
        name: "a version, of one weight",
        open: kept,
        select: |t| click_first(t, "Saved in"),
        count: |t| t.app.session.font().unwrap().glyph("n").unwrap().layers.len(),
        leave: |t| panel(t, "edit.layers", false),
    },
    Row {
        name: "a color",
        open: colored,
        select: |t| {
            let id = color(t);
            t.ok("ui.click", json!({"element": id}));
            t.frames(4);
        },
        count: colors,
        leave: |t| panel(t, "edit.palettes", false),
    },
    Row {
        name: "a color pressed twice",
        open: colored,
        select: |t| {
            let id = color(t);
            t.ok("ui.click", json!({"element": id, "count": 2}));
            t.frames(4);
            // What opened to change the color is left.
            key(t, "Escape", json!({}));
        },
        count: colors,
        leave: |t| panel(t, "edit.palettes", false),
    },
    Row {
        name: "a component in Properties",
        open: || {
            let mut t = started();
            run(&mut t, "glyph.addComponentAllMasters", json!({"glyph": "x", "component": "o"}));
            go(&mut t, json!({"place": "glyphs", "glyph": "x"}));
            t
        },
        select: |t| {
            // The first `o` is the glyph in the grid.
            let id = called(t, "o")[1]["id"].clone();
            reveal(t, &id);
            t.ok("ui.click", json!({"element": id}));
            t.frames(3);
        },
        count: |t| t.app.session.font().unwrap().glyph("x").map_or(9, |glyph| glyph.layers[0].shapes.len()),
        leave: away,
    },
    Row {
        name: "a feature",
        open: || {
            let mut t = started();
            run(&mut t, "font.features.addFeature", json!({"tag": "calt", "code": "sub h' n by H;"}));
            go(&mut t, json!({"place": "features"}));
            t
        },
        select: |t| press(t, "Contextual Alternates"),
        count: |t| t.app.session.font().unwrap().features.features.len(),
        leave: away,
    },
    Row {
        name: "a master",
        open: || lists("masters"),
        // The row in the list at the left: it has a longer name in the middle.
        select: |t| click_first(t, "Bold"),
        count: |t| masters(&t.app.session).len(),
        leave: |t| click_first(t, "Instances"),
    },
    Row {
        name: "a master beside others that can go",
        open: || wide("masters"),
        select: |t| click_first(t, "Narrow Regular"),
        count: |t| masters(&t.app.session).len(),
        leave: |t| click_first(t, "Instances"),
    },
    Row {
        name: "a style",
        open: || lists("styles"),
        select: |t| click_first(t, "Medium"),
        count: |t| t.app.session.font().unwrap().instances.len(),
        leave: |t| click_first(t, "Axes"),
    },
    Row {
        name: "a master one came to with the arrows",
        open: || lists("masters"),
        select: |t| key(t, "ArrowDown", json!({})),
        count: |t| masters(&t.app.session).len(),
        leave: |t| click_first(t, "Instances"),
    },
    Row {
        name: "an axis",
        open: || wide("axes"),
        select: |t| click_first(t, "Breadth"),
        count: |t| t.app.session.font().unwrap().axes.len(),
        leave: |t| click_first(t, "Instances"),
    },
];

/// The glyph and the weight one looks at.
fn looks(t: &TestApp) -> (String, usize) {
    let places = t.app.places.as_ref().unwrap();
    (places.glyph_of(&t.app.view.state, false).to_string(), places.view_of(&t.app.view.state, false).unwrap().weight)
}

/// Changes something the panel has nothing to do with.
fn change(t: &mut TestApp, value: i32) {
    run(t, "kerning.setPair", json!({"left": "H", "right": "H", "value": value}));
}

/// Goes to the second master, or from there to the first one, with its key.
fn turn_weight(t: &mut TestApp) {
    let before = looks(t).1;
    chord(t, if before == 0 { "2" } else { "1" });
    t.frames(2);
}

/// Goes to another glyph in the same place, as an agent does.
fn turn_glyph(t: &mut TestApp) {
    let glyph = if looks(t).0 == "H" { "o" } else { "H" };
    let place = t.app.places.as_ref().unwrap().first.place;
    go(t, json!({"place": place, "glyph": glyph}));
    t.frames(4);
}

/// The button goes down and comes up where nothing is.
fn press_nothing(t: &mut TestApp) {
    let pos = pos2(-20.0, -20.0);
    let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(pos)]);
    t.frame_with(vec![button(true)]);
    t.frame_with(vec![button(false)]);
    t.frames(2);
}

fn undo(t: &mut TestApp) {
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(4);
}

/// Whatever comes between the pick and the key takes the pick away. Then Delete changes nothing, in the panel or on the
/// canvas, until something is picked again.
#[test]
fn delete_takes_the_very_thing_that_was_picked_or_nothing() {
    let between: [(&str, Step); 5] = [
        ("another weight", turn_weight),
        ("another glyph", turn_glyph),
        ("undo", undo),
        ("a command of an agent", |t| change(t, -7)),
        ("another press", press_nothing),
    ];
    let mut wrong = Vec::new();
    for row in &ROWS {
        for (what, happens) in &between {
            let mut t = (row.open)();
            change(&mut t, -5);
            (row.select)(&mut t);
            let (was, seen) = (font(&t), looks(&t));
            happens(&mut t);
            let bites = match *what {
                "another weight" | "another glyph" => looks(&t) != seen,
                "another press" => true,
                _ => *font(&t) != *was,
            };
            if !bites {
                wrong.push(format!("{}, {what}: it did not happen", row.name));
            }
            let (before, selected) = (font(&t), t.app.view.selected().selection.clone());
            key(&mut t, "Delete", json!({}));
            key(&mut t, "Backspace", json!({}));
            t.frames(2);
            if *before != *font(&t) || t.app.view.selected().selection != selected || t.app.dialogs.open.is_some() {
                let counts = ((row.count)(&t), t.app.view.selected().selection.len());
                wrong.push(format!("{}, {what}: Delete did something, {counts:?} are left", row.name));
            }
        }
        let mut t = (row.open)();
        (row.select)(&mut t);
        let before = (row.count)(&t);
        (row.leave)(&mut t);
        key(&mut t, "Delete", json!({}));
        t.frames(2);
        if (row.count)(&t) != before {
            wrong.push(format!("{}, its panel or tab gone: it went", row.name));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Once the glyph that was picked has left the group, Delete is not for the group.
#[test]
fn delete_never_asks_for_the_group_of_a_glyph_that_was_picked() {
    let mut t = kerned();
    run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["H"], "group": "n"}));
    let glyph = in_kerning(&mut t, "H").last().unwrap().center();
    click(&mut t, glyph, &[]);
    undo(&mut t);
    assert_eq!(canvas(&t).1.len(), 2);
    key(&mut t, "Delete", json!({}));
    assert!(called(&mut t, "Cancel").is_empty(), "nothing is asked");
    let group = in_kerning(&mut t, "h")[0].center();
    click(&mut t, group, &[]);
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert!(!called(&mut t, "Cancel").is_empty(), "a group that is pressed is asked about");
}

/// Undo with a selection on the canvas does not give the canvas the key.
#[test]
fn undo_after_a_press_in_a_panel_leaves_the_canvas_alone() {
    let mut t = colored();
    run(&mut t, "path.addRectangle", json!({"glyph": "n", "x": 500, "y": 0, "width": 40, "height": 40}));
    t.app.select(Selection::from_items((0..2).flat_map(|shape| (0..4).map(move |node| Item::Point(shape, node)))));
    t.frames(2);
    let id = color(&mut t);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
    undo(&mut t);
    let before = font(&t);
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert!(*before == *font(&t), "{:?}", shapes(&t));
}

/// The list of the pairs takes Delete for itself, once for a pick.
#[test]
fn the_list_of_pairs_deletes_once_for_a_press() {
    let mut t = paired();
    press(&mut t, "ho ");
    key(&mut t, "Delete", json!({"alt": true}));
    assert_eq!(pairs(&t), 0);
    undo(&mut t);
    assert_eq!(pairs(&t), 2);
    key(&mut t, "Delete", json!({"alt": true}));
    key(&mut t, "Delete", json!({}));
    assert_eq!(pairs(&t), 2);
}

/// A look into the menu bar leaves the pick, for the key and for the command. A press beside the menu that closes it does not.
#[test]
fn the_menu_bar_leaves_what_was_picked() {
    let ways: [(&str, Step, usize); 3] = [
        (
            "Escape, then the key",
            |t| {
                key(t, "Escape", json!({}));
                t.frames(6);
                key(t, "Delete", json!({}));
            },
            1,
        ),
        (
            "the command",
            |t| {
                t.app.fire(CommandRef::new("edit.delete"));
            },
            1,
        ),
        (
            "a press beside it, then the key",
            |t| {
                press_nothing(t);
                key(t, "Delete", json!({}));
            },
            2,
        ),
    ];
    for (what, goes_on, left) in ways {
        let mut t = paired();
        press(&mut t, "ho ");
        open_in_bar(&mut t, "Edit");
        goes_on(&mut t);
        t.frames(4);
        assert_eq!(pairs(&t), left, "{what}");
    }
}

/// What is selected in a panel goes, once, and the rest of the font stays. A second press finds nothing and does nothing.
#[test]
fn delete_takes_what_is_selected_in_the_panel_used_last() {
    let mut wrong = Vec::new();
    for row in &ROWS {
        for with in ["Delete", "Backspace"] {
            let mut t = (row.open)();
            let glyphs = t.app.session.font().unwrap().glyphs.len();
            (row.select)(&mut t);
            let ((value, _, shapes), before) = (canvas(&t), (row.count)(&t));
            key(&mut t, with, json!({}));
            t.frames(2);
            let (after, stays) = ((row.count)(&t), canvas(&t));
            if after >= before || (stays.0, stays.2) != (value, shapes) {
                wrong.push(format!("{} with {with}: {before} became {after}, and {:?} {:?}", row.name, (value, shapes), stays));
            }
            if t.app.dialogs.open.is_some() || t.app.session.font().unwrap().glyphs.len() != glyphs {
                wrong.push(format!("{} with {with}: it is about a glyph of the font", row.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Two presses on a color open its picker, also right after a press on another color, which egui counts with them.
#[test]
fn two_presses_on_a_color_open_its_picker_whatever_was_pressed_before() {
    for pause in [0.0, 1.0] {
        let mut t = colored();
        let rows = color_rows(&mut t);
        let [row, other] = [0, 1].map(|nth| crate::control::shown_at(&t.app, &rows[nth]).unwrap());
        t.frames.advance(1.0);
        t.ok("ui.click", json!({"x": other.x, "y": other.y}));
        t.frames.advance(pause);
        t.ok("ui.click", json!({"x": row.x, "y": row.y, "count": 2}));
        t.frames(4);
        assert!(!called(&mut t, "Hex color").is_empty(), "{pause} s after the other press");
    }
}

/// Two presses on a color open its picker. Escape closes the picker alone: the panel stays with the color that was picked, and
/// Delete takes that one.
#[test]
fn escape_closes_the_picker_of_a_color_and_not_its_panel() {
    let mut t = colored();
    let id = color(&mut t);
    let state = |t: &mut TestApp| {
        let picker = !called(t, "Hex color").is_empty();
        (picker, t.app.places.as_ref().unwrap().dock.is_open(PanelId::Own("edit.palettes")))
    };
    t.ok("ui.click", json!({"element": id, "count": 2}));
    t.frames(4);
    assert_eq!(state(&mut t), (true, true), "picker and panel after the presses");
    key(&mut t, "Escape", json!({}));
    assert_eq!(state(&mut t), (false, true), "picker and panel after Escape");
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert_eq!(colors(&t), 1);
}

/// Nothing is selected in what one pressed: neither the pair nor the glyph on the canvas goes, with the key or the command.
#[test]
fn delete_never_goes_from_a_panel_to_the_canvas() {
    let presses: [(&str, Step); 4] = [
        ("a group, which is asked about", |_| {}),
        ("a tab of Kerning", |t| press(t, "Collisions")),
        ("a trash can that is off", |t| {
            let trash = rect(t, "Delete Layer").center();
            click(t, trash, &[]);
        }),
        ("a glyph selected and let go", |t| {
            letter(t);
            let glyph = in_kerning(t, "h")[1].center();
            click(t, glyph, &["cmd"]);
        }),
    ];
    for (what, pressing) in presses {
        let mut t = kerned();
        pressing(&mut t);
        let before = canvas(&t);
        key(&mut t, "Delete", json!({}));
        key(&mut t, "Backspace", json!({}));
        key(&mut t, "Delete", json!({"alt": true}));
        t.app.fire(CommandRef::new("edit.delete"));
        t.frames(4);
        assert_eq!(canvas(&t), before, "{what}");
    }
}

/// The command does what the key does.
#[test]
fn the_command_delete_is_for_the_panel_too() {
    let mut t = kerned();
    letter(&mut t);
    t.app.fire(CommandRef::new("edit.delete"));
    t.frames(4);
    assert_eq!(canvas(&t), (Some(-30.0), vec!["n".to_string()], 1));
}

/// Back on the canvas, with the pointer or with a key that works there, Delete is the canvas's, whatever is still selected
/// in the panel.
#[test]
fn after_the_canvas_was_used_delete_acts_there() {
    let ways: [(&str, Step); 2] = [
        ("a press on the gap", |t| {
            let gap = rect(t, "Kerning \u{2212}30");
            click(t, pos2(gap.center().x, gap.top() - 30.0), &[]);
        }),
        ("an arrow", |t| key(t, "ArrowLeft", json!({}))),
    ];
    for (what, back) in ways {
        let mut t = kerned();
        letter(&mut t);
        back(&mut t);
        assert!(canvas(&t).0.is_some_and(|value| value != 0.0), "{what}");
        key(&mut t, "Delete", json!({}));
        t.frames(2);
        let (value, group, _) = canvas(&t);
        assert!(value.is_none_or(|value| value == 0.0), "{what}: {value:?}");
        assert_eq!(group.len(), 2, "{what}: the glyphs stay in the group");
    }
}

/// The font of these tests with the text nho.
fn with_text() -> Session {
    let mut s = crate::places::testing::font();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": "nho", "size": 60}]}})).unwrap();
    s
}

/// Edit with the Text tool in the text nho, whose caret stands before the last letter.
fn typing() -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = with_text();
    t.frames(2);
    go(&mut t, json!({"place": "edit", "tool": "text"}));
    assert_eq!(written(&t)[0]["text"], "nho");
    key(&mut t, "End", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    t
}

/// While one works in a text of the canvas, a press in a panel that is not on a field leaves the keyboard with the text: the
/// first key after it moves the caret, takes a letter or writes one.
#[test]
fn a_press_in_a_panel_leaves_the_keyboard_with_the_text() {
    let presses: [(&str, Step); 4] = [
        ("a trash can that is off", use_layers),
        ("the empty room of a panel", |t| {
            let trash = rect(t, "Delete Layer").center();
            click(t, trash - vec2(60.0, 40.0), &[]);
        }),
        ("a row of a panel", |t| press(t, "Path 1")),
        ("the empty room of a panel that came out of its icon", |t| {
            panel(t, "edit.palettes", true);
            assert!(popups(t) > 0, "Palettes comes out of its icon");
            let trash = rect(t, "Delete Color").center();
            click(t, trash - vec2(60.0, 40.0), &[]);
            assert!(popups(t) > 0, "Palettes stays open");
        }),
    ];
    let mut wrong = Vec::new();
    for (what, pressing) in presses {
        for (first, wanted) in [("End", "nh"), ("letter", "nhno")] {
            let mut t = typing();
            pressing(&mut t);
            if first == "End" {
                key(&mut t, "End", json!({}));
                key(&mut t, "Backspace", json!({}));
            } else {
                let down = |pressed| Event::Key { key: Key::N, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
                t.frame_with(vec![down(true), Event::Text("n".into())]);
                t.frame_with(vec![down(false)]);
            }
            t.frames(2);
            if written(&t)[0]["text"] != wanted {
                wrong.push(format!("{what}, then {first}: {} and not {wanted}", written(&t)[0]["text"]));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// How many menus, popovers and panels out of their icons are open.
fn popups(t: &TestApp) -> usize {
    craft::ui::runtime::overlay::open_popups(t.app.window.as_ref().unwrap()).len()
}

/// Down and up in one pass, as a slow computer and a tap on a trackpad give it.
fn tap(t: &mut TestApp, at: Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(at)]);
    t.frame_with(vec![button(true), button(false)]);
    t.frames(4);
}

/// Whatever had the keyboard before, a tap on a field gives it to the field, and one on the empty room of a panel to the text.
#[test]
fn a_tap_gives_the_keyboard_where_it_leads() {
    let writes = |t: &mut TestApp| {
        t.frame_with(vec![Event::Text("n".into())]);
        t.frames(2);
        written(t)[0]["text"].as_str().unwrap().to_string()
    };
    let mut t = typing();
    let button = rect(&mut t, "Add Color Layer").center();
    let field = rect(&mut t, "Find glyph").center();
    tap(&mut t, field);
    assert_eq!(writes(&mut t), "nho", "the letter is for the field");
    let empty = rect(&mut t, "Delete Layer").center() - vec2(60.0, 40.0);
    tap(&mut t, empty);
    assert_eq!(writes(&mut t), "nhno", "the letter is for the text");
    tap(&mut t, button);
    key(&mut t, "Escape", json!({}));
    tap(&mut t, field);
    assert_eq!(writes(&mut t), "nhno", "the letter is for the field after a button, too");
}

/// What one types with a question open over the canvas is not for the text behind it, wherever one pressed in the question.
#[test]
fn nothing_typed_in_a_dialog_goes_to_the_text_behind_it() {
    let mut t = typing();
    run(&mut t, "path.addRectangle", json!({"glyph": "n", "x": 500, "y": 0, "width": 40, "height": 40}));
    let _ = crate::app::close::fired(&mut t.app, &CommandRef::with_params("file.close", json!({})));
    t.frames(4);
    assert!(crate::dialogs::windows::modal_open(t.app.window.as_ref().unwrap()), "a question is open");
    for at in [pos2(640.0, 400.0), pos2(640.0, 380.0)] {
        for pressed in [true, false] {
            t.frame_with(vec![
                Event::PointerMoved(at),
                Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
            ]);
        }
        t.frames(2);
        t.frame_with(vec![Event::Text("n".into())]);
        t.frames(2);
    }
    assert_eq!(written(&t)[0]["text"], "nho");
}

/// The texts of Edit.
fn written(t: &TestApp) -> Value {
    written_in(&t.app)
}

fn written_in(app: &GlyphCraftApp) -> Value {
    let state = crate::places::frame::work::whole("edit", app.places.as_ref().unwrap().first.made["edit"].as_ref());
    state["texts"]["texts"].clone()
}

/// A text that comes without a key of its own, as from a dead key, is written once at the caret while a button of a panel has
/// the keyboard, and so are several characters that come with one.
#[test]
fn a_text_without_a_key_goes_to_the_caret_from_a_button_too() {
    let down = Event::Key { key: Key::N, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let cases = [("one character", vec![Event::Text("h".into())], "nhho"), ("several with a key", vec![down, Event::Text("hn".into())], "nhhno")];
    for (what, events, wanted) in cases {
        let mut t = typing();
        let button = rect(&mut t, "Add Color Layer").center();
        tap(&mut t, button);
        // The menu of the button is closed, which leaves the keyboard with it.
        key(&mut t, "Escape", json!({}));
        let paper = t.app.places.as_ref().unwrap().first.id.with("canvas");
        let holds = t.app.window.as_ref().unwrap().memory(|m| m.focused());
        assert!(holds.is_some_and(|id| id != paper), "{what}: a button has the keyboard");
        t.frame_with(events);
        t.frames(2);
        assert_eq!(written(&t)[0]["text"], wanted, "{what}");
    }
}

/// The keyboard is in the window of a panel, on nothing there or on its tab, as the window opened and after a press in it. What
/// one types is written once at the caret on the canvas, although that has the keyboard of the main window, and Backspace takes
/// it back.
#[test]
fn what_is_typed_in_the_window_of_a_panel_goes_to_the_caret() {
    for pressed in [false, true] {
        types_from_a_window(pressed);
    }
}

fn types_from_a_window(pressed: bool) {
    let mut t = NativeApp::places();
    t.app.session = with_text();
    t.frames(2);
    // Without a letter of the text the glyph this window began with is offered in a line of its own, which has the caret then.
    t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "edit", "tool": "text", "glyph": "n"}}));
    let window = own_window(&mut t);
    for key in [Key::End, Key::ArrowLeft] {
        t.press(ViewportId::ROOT, key, Modifiers::NONE);
    }
    t.focus(window);
    if pressed {
        press_in(&mut t, window);
    }
    let down = |pressed| Event::Key { key: Key::N, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    let steps: [(Vec<Event>, &str); 3] = [
        (vec![down(true), Event::Text("n".into())], "nhno"),
        (vec![down(false), Event::Text("h".into())], "nhnho"),
        (vec![Event::Text("on".into())], "nhnhono"),
    ];
    for (events, wanted) in steps {
        t.window_frame(window, events);
        t.frames(2);
        assert_eq!(written_in(&t.app)[0]["text"], wanted, "a press in the window: {pressed}");
    }
    t.press(window, Key::Backspace, Modifiers::NONE);
    assert_eq!(written_in(&t.app)[0]["text"], "nhnhoo", "a press in the window: {pressed}");
}

/// Presses the middle of the window `id`.
fn press_in(t: &mut NativeApp, id: ViewportId) {
    let pos = Rect::from_min_size(Pos2::ZERO, t.place(id).size()).center();
    let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.window_frame(id, vec![Event::PointerMoved(pos), button(true)]);
    t.window_frame(id, vec![button(false)]);
}

/// Opens a panel in a window of its own.
fn own_window(t: &mut NativeApp) -> ViewportId {
    own_window_of(t, "edit.tables")
}

fn own_window_of(t: &mut NativeApp, panel: &str) -> ViewportId {
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": panel}}));
    t.frames(8);
    t.windows()[0]
}

/// Delete and the arrows from the window of a panel that was not used are the canvas's, each once. After a press in that
/// window Delete is not.
#[test]
fn keys_in_the_window_of_a_panel_reach_the_canvas_that_was_used_last() {
    for (key, used) in [(Key::Delete, false), (Key::Backspace, false), (Key::ArrowRight, false), (Key::Delete, true)] {
        let mut t = NativeApp::places();
        t.app.session = crate::places::testing::font();
        t.frames(2);
        t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "edit", "glyph": "n"}}));
        let window = own_window(&mut t);
        t.app.select(Selection::from_items((0..4).map(|node| Item::Point(0, node))));
        t.frames(4);
        if used {
            press_in(&mut t, window);
        }
        let before = corner(&t.app);
        t.press(window, key, Modifiers::NONE);
        let (left, kept) = (shapes_in(&t.app)[0], used || key == Key::ArrowRight);
        assert_eq!(left, usize::from(kept), "{key:?}, a press in the window: {used}");
        if key == Key::ArrowRight {
            assert_eq!(corner(&t.app), before.map(|x| x + 1.0), "one step");
        }
    }
}

/// The nodes of n are selected, the canvas is what was used last, and one goes with Tab to the control `name` in the window of
/// Bitmaps. A key that control has a use for is its own, and Delete is nobody's there.
#[test]
fn a_control_one_went_to_in_the_window_of_a_panel_has_its_keys_alone() {
    let open = |name: &str| {
        let mut t = NativeApp::places();
        t.app.session = crate::places::testing::font();
        t.frames(2);
        t.ok("engine.execute", json!({"command": "bitmap.setStrikes", "params": {"add": [{"ppem": 12, "depth": 4}]}}));
        t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "edit", "glyph": "n"}}));
        let window = own_window_of(&mut t, "edit.bitmaps");
        t.app.select(Selection::from_items((0..4).map(|node| Item::Point(0, node))));
        t.frames(4);
        let focused = |t: &NativeApp| t.window(window, |w| w.tree.as_ref().and_then(|tree| tree.name_of(tree.focused_key()).map(str::to_string)));
        for _ in 0..12 {
            if focused(&t).as_deref() == Some(name) {
                return (t, window);
            }
            t.press(window, Key::Tab, Modifiers::NONE);
        }
        panic!("Tab does not lead to {name}");
    };
    let (mut t, window) = open("Shade");
    let before = corner(&t.app);
    let steps = [
        (Key::ArrowLeft, Modifiers::NONE, 14),
        (Key::ArrowDown, Modifiers::NONE, 13),
        (Key::ArrowLeft, Modifiers::SHIFT, 3),
        (Key::ArrowUp, Modifiers::NONE, 4),
        (Key::ArrowRight, Modifiers::SHIFT, 14),
        (Key::ArrowRight, Modifiers::NONE, 15),
        (Key::ArrowRight, Modifiers::NONE, 15),
    ];
    for (key, modifiers, shade) in steps {
        t.press(window, key, modifiers);
        assert_eq!(t.app.view.bitmap_editor.level, Some(shade), "{key:?} {modifiers:?}");
        assert_eq!(corner(&t.app), before, "{key:?} {modifiers:?}: the nodes stay");
    }
    drop(t);
    for key in [Key::Delete, Key::Backspace, Key::ArrowRight] {
        let (mut t, window) = open("Redraw from Outline");
        t.press(window, key, Modifiers::NONE);
        assert_eq!((shapes_in(&t.app)[0], corner(&t.app)), (1, before), "{key:?} on a button");
    }
}

/// How far to the right the first node of n stands.
fn corner(app: &GlyphCraftApp) -> Option<f64> {
    let glyph = app.session.font().unwrap().glyph("n").unwrap();
    match glyph.layers[0].shapes.first()? {
        Shape::Path(path) => path.nodes.first().map(|node| node.x),
        _ => None,
    }
}

/// What is always selected, or shows what the canvas has selected, stays after a press on something else in its panel.
#[test]
fn delete_takes_nothing_that_was_not_picked() {
    let cases: [(&str, Start, Step); 6] = [
        ("a style after a press on its tab", || lists("masters"), |t| click_first(t, "Instances")),
        ("an axis after a press on its tab", || lists("masters"), |t| click_first(t, "Axes")),
        (
            "a master, picked before the tab in front was pressed",
            || lists("masters"),
            |t| {
                click_first(t, "Bold");
                // The place has the same name.
                let line = |e: &Value| e["rect"][1].as_f64().unwrap();
                let beside = line(&called(t, "Instances")[0]);
                let tab = called(t, "Masters").into_iter().find(|e| (line(e) - beside).abs() < 4.0).unwrap();
                t.ok("ui.click", json!({"element": tab["id"]}));
                t.frames(4);
            },
        ),
        (
            "a bitmap size after a press beside it",
            || {
                let mut t = drawing();
                run(&mut t, "bitmap.setStrikes", json!({"add": [{"ppem": 12}]}));
                run(&mut t, "window.togglePanel", json!({"panel": "edit.bitmaps", "show": true}));
                t.frames(4);
                t
            },
            |t| press(t, "Redraw from Outline"),
        ),
        ("a path of which one node is selected, after a press on an eye", kept, |t| {
            hold(t, false);
            click_first(t, "Show Layer");
        }),
        ("a new layer nobody pressed", drawing, |t| press(t, "New Layer")),
    ];
    for (what, open, pressing) in cases {
        let mut t = open();
        pressing(&mut t);
        let before = font(&t);
        key(&mut t, "Delete", json!({}));
        key(&mut t, "Backspace", json!({}));
        t.app.fire(CommandRef::new("edit.delete"));
        t.frames(4);
        assert!(*before == *font(&t), "{what}");
        assert!(t.app.dialogs.open.is_none(), "{what}: nothing is asked either");
    }
}

/// The command says why it does nothing.
#[test]
fn the_command_delete_tells_when_nothing_is_picked() {
    let mut t = drawing();
    use_layers(&mut t);
    hold(&mut t, true);
    t.app.fire(CommandRef::new("edit.delete"));
    t.frames(4);
    assert_eq!(shapes(&t), [1, 1]);
    assert!(t.frames.texts().iter().any(|run| run.text.starts_with("Nothing is selected to delete")));
}

/// A command that selects on the canvas uses it, whatever was picked in a panel before.
#[test]
fn select_all_after_a_press_in_layers_leaves_the_layer_to_the_canvas() {
    let mut t = drawing();
    choose(&mut t, "Add Color Layer", "Add Color Layer");
    click_first(&mut t, "Color 1");
    let layers = |t: &TestApp| font(t).glyph("n").unwrap().layers.iter().map(|l| (l.id.clone(), l.shapes.len())).collect::<Vec<_>>();
    let (before, drawn) = (layers(&t), shapes(&t));
    chord(&mut t, "a");
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    let after = layers(&t);
    assert_eq!(after.iter().map(|l| &l.0).collect::<Vec<_>>(), before.iter().map(|l| &l.0).collect::<Vec<_>>(), "every layer stays");
    assert_ne!(after, before, "the outlines of the color layer go");
    assert_eq!(shapes(&t), drawn, "the black drawing stays");
}

/// A panel that is no longer drawn is not what was used last: it was closed, or one went to another place and came back.
#[test]
fn delete_is_the_canvas_s_once_the_panel_is_gone() {
    let ways: [(&str, Step); 2] = [
        ("closed", |t| run(t, "window.togglePanel", json!({"panel": "edit.layers", "show": false}))),
        ("another place", |t| {
            go(t, json!({"place": "weights"}));
            go(t, json!({"place": "edit", "glyph": "n"}));
        }),
    ];
    for (what, leave) in ways {
        let mut t = drawing();
        use_layers(&mut t);
        hold(&mut t, true);
        key(&mut t, "Delete", json!({}));
        assert_eq!(shapes(&t), [1, 1], "{what}: not yet");
        leave(&mut t);
        hold(&mut t, true);
        key(&mut t, "Delete", json!({}));
        t.frames(2);
        assert_eq!(shapes(&t)[0], 0, "{what}");
    }
}

/// A panel that came out of its icon stays open while one works on the canvas: Delete is the canvas's all the same.
#[test]
fn delete_on_the_canvas_beside_a_panel_that_came_out_of_its_icon() {
    let mut t = drawing();
    panel(&mut t, "edit.palettes", true);
    assert!(popups(&t) > 0, "Palettes comes out of its icon");
    // A press on the empty canvas selects nothing, so what goes is selected after it.
    click(&mut t, pos2(600.0, 500.0), &[]);
    chord(&mut t, "a");
    assert_eq!(t.app.view.selected().selection.len(), 4, "every node of n");
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert!(popups(&t) > 0, "Palettes stays open");
    assert_eq!(shapes(&t)[0], 0);
}

/// A panel that just came out of its icon was not used: what is selected on the canvas, before it opens or after, goes with
/// Delete and moves with the arrows, once, and nobody has to press on the canvas.
#[test]
fn a_panel_that_comes_out_of_its_icon_leaves_the_keys_to_the_canvas() {
    let opened: [(&str, Step); 2] = [("its icon", |t| click_first(t, "Palettes")), ("a command", |t| panel(t, "edit.palettes", true))];
    let mut wrong = Vec::new();
    for (by, open) in opened {
        for first in [true, false] {
            for name in ["Delete", "Backspace", "ArrowRight"] {
                let mut t = drawing();
                if first {
                    chord(&mut t, "a");
                }
                open(&mut t);
                t.frames(6);
                if !first {
                    chord(&mut t, "a");
                }
                assert!(popups(&t) > 0, "Palettes comes out of its icon by {by}");
                assert_eq!(t.app.view.selected().selection.len(), 4, "every node of n");
                let before = corner(&t.app);
                key(&mut t, name, json!({}));
                t.frames(2);
                let done = if name == "ArrowRight" { corner(&t.app) == before.map(|x| x + 1.0) } else { shapes(&t)[0] == 0 };
                if !done || popups(&t) == 0 {
                    wrong.push(format!("by {by}, selected before: {first}, {name}: {:?}, {} shapes", corner(&t.app), shapes(&t)[0]));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// After Select All a field that is pressed and a question that opens have the keyboard: the canvas asks for it no more.
#[test]
fn a_field_and_a_question_keep_the_keys_after_select_all() {
    let takes: [(&str, Step); 2] = [
        ("a field", |t| {
            let field = rect(t, "Find glyph").center();
            tap(t, field);
        }),
        ("a question", |t| {
            run(t, "path.addRectangle", json!({"glyph": "n", "x": 500, "y": 0, "width": 40, "height": 40}));
            let _ = crate::app::close::fired(&mut t.app, &CommandRef::with_params("file.close", json!({})));
            t.frames(4);
            assert!(crate::dialogs::windows::modal_open(t.app.window.as_ref().unwrap()), "a question is open");
        }),
    ];
    for (what, takes) in takes {
        let mut t = drawing();
        panel(&mut t, "edit.palettes", true);
        chord(&mut t, "a");
        takes(&mut t);
        let before = shapes(&t);
        for name in ["Delete", "Backspace", "ArrowRight"] {
            key(&mut t, name, json!({}));
        }
        t.frames(2);
        assert_eq!(shapes(&t), before, "{what}");
    }
}

/// A number entered in Properties with Enter gives the keyboard back to the canvas, which is then what was used last. Enter
/// itself does nothing to the drawing but what the number says. Tab goes on in Properties.
#[test]
fn enter_in_properties_gives_the_keys_back_to_the_canvas() {
    for name in ["Delete", "Backspace", "ArrowRight"] {
        let mut t = drawing();
        chord(&mut t, "a");
        let (was, before) = (corner(&t.app).unwrap(), steps(&t));
        let to = (sides(&t, "n", 0).0 + 30.0).to_string();
        let field = numbers(&mut t, "Horizontal position").pop().unwrap();
        type_into(&mut t, &field, &to);
        t.frames(3);
        assert_eq!(steps(&t), before + 1, "the number, and nothing by Enter");
        assert_eq!(t.app.view.selected().selection.len(), 4, "what is selected stays selected");
        let now = corner(&t.app).unwrap();
        assert_ne!(now, was, "the number is entered");
        key(&mut t, name, json!({}));
        t.frames(2);
        if name == "ArrowRight" {
            assert_eq!(corner(&t.app), Some(now + 1.0), "one step");
        } else {
            assert_eq!(shapes(&t)[0], 0, "{name}");
        }
    }
    let mut t = drawing();
    chord(&mut t, "a");
    let field = numbers(&mut t, "Horizontal position").pop().unwrap();
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    key(&mut t, "Tab", json!({}));
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert_eq!(shapes(&t), [1, 1], "after Tab the next field has the keyboard");
}

/// One who goes with keys to a control of a docked panel uses that panel: Delete there takes nothing of the drawing, although
/// the nodes are still selected.
#[test]
fn delete_on_a_control_reached_with_keys_leaves_the_drawing() {
    for name in ["Delete", "Backspace"] {
        let mut t = drawing();
        chord(&mut t, "a");
        assert_eq!(t.app.view.selected().selection.len(), 4, "every node of n");
        // Where the panel Layers begins: its trash can stands at the end of the column.
        let corner = pos2(rect(&mut t, "Delete Layer").right() - 220.0, rect(&mut t, "Layers").top());
        let ctx = t.app.window.clone().unwrap();
        for _ in 0..12 {
            let focused = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id));
            if focused.is_none_or(|response| response.rect.center().x < corner.x || response.rect.center().y < corner.y) {
                key(&mut t, "F6", json!({}));
            }
        }
        for _ in 0..12 {
            if super::name(&ctx) != Some("edit.layers") {
                key(&mut t, "Tab", json!({}));
            }
        }
        assert_eq!(super::name(&ctx), Some("edit.layers"), "the panel is what was used last");
        assert!(!craft::ui::runtime::windows::WindowHost::of(&ctx).typing(), "a control has the keyboard, and no field");
        key(&mut t, name, json!({}));
        t.frames(2);
        assert_eq!(shapes(&t), [1, 1], "{name}");
        assert_eq!(t.app.view.selected().selection.len(), 4, "{name}");
    }
}

/// Of two places side by side only the one in which one works has the keys, although the canvas of the other had the keyboard.
#[test]
fn delete_is_for_the_place_one_works_in() {
    let mut t = drawing();
    t.beside(Some(("proof", crate::places::frame::arrange::Beside::Right)));
    t.frames(4);
    chord(&mut t, "a");
    assert_eq!(t.app.view.selected().selection.len(), 4, "every node of n");
    // As a press beside the paper of the second place does.
    t.app.places.as_mut().unwrap().on_second = true;
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert_eq!(shapes(&t), [1, 1], "Proof has the keys");
    t.app.places.as_mut().unwrap().on_second = false;
    t.frames(2);
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert_eq!(shapes(&t)[0], 0, "Edit has them again");
}

/// What says by its name what it deletes runs from a menu or Search, whatever was used last.
#[test]
fn delete_in_all_masters_runs_after_a_press_in_a_panel() {
    let mut t = drawing();
    use_layers(&mut t);
    hold(&mut t, true);
    t.app.fire(CommandRef::new("edit.deleteInAllMasters"));
    t.frames(4);
    assert_eq!(shapes(&t), [0, 0]);
}

/// A dragged edge of a pane is neither the pane nor the middle, and a press as any other.
#[test]
fn a_dragged_edge_lets_go_of_what_was_picked() {
    let mut t = lists("masters");
    click_first(&mut t, "Bold");
    let edge = rect(&mut t, "Width of the left pane").center();
    drag(&mut t, PointerButton::Primary, edge, edge + vec2(20.0, 0.0));
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert_eq!(masters(&t.app.session).len(), 2);
    click_first(&mut t, "Bold");
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert_eq!(masters(&t.app.session).len(), 1);
}
