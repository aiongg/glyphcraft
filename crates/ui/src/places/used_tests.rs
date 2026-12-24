//! Delete and Backspace over the whole window: what is used last has them.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::ui::runtime::commands::CommandRef;
use egui::{Pos2, Rect, pos2};
use glyphcraft_spacing::kerning::{Direction, KernIndex};
use serde_json::{Value, json};

use crate::places::testing::{go, key, masters, press, rect, reveal, started};
use crate::testing::TestApp;

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(3);
}

/// What is called exactly `name`, in the order it is drawn.
fn called(t: &mut TestApp, name: &str) -> Vec<Value> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name).cloned().collect()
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

/// A panel with something selected in it, and how much of that kind the font has.
struct Row {
    name: &'static str,
    open: fn() -> TestApp,
    select: fn(&mut TestApp),
    count: fn(&TestApp) -> usize,
}

const ROWS: [Row; 5] = [
    Row { name: "a glyph of a kerning group", open: kerned, select: letter, count: |t| canvas(t).1.len() },
    Row {
        name: "a layer",
        open: || {
            let mut t = started();
            go(&mut t, json!({"place": "edit", "glyph": "n"}));
            t
        },
        // The new one is selected.
        select: |t| press(t, "New Layer"),
        count: |t| t.app.session.font().unwrap().glyph("n").unwrap().layers.len(),
    },
    Row {
        name: "a component in Properties",
        open: || {
            let mut t = started();
            run(&mut t, "glyph.newGlyph", json!({"name": "x"}));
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
    },
    Row {
        name: "a master",
        open: || {
            let mut t = started();
            go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
            t
        },
        select: |t| {
            // The row in the list at the left: it has a longer name in the middle.
            let id = called(t, "Bold")[0]["id"].clone();
            t.ok("ui.click", json!({"element": id}));
            t.frames(4);
        },
        count: |t| masters(&t.app.session).len(),
    },
];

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
            if after + 1 != before || (stays.0, stays.2) != (value, shapes) {
                wrong.push(format!("{} with {with}: {before} became {after}, and {:?} {:?}", row.name, (value, shapes), stays));
            }
            if t.app.dialogs.open.is_some() || t.app.session.font().unwrap().glyphs.len() != glyphs {
                wrong.push(format!("{} with {with}: it is about a glyph of the font", row.name));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Nothing is selected in what one pressed: neither the pair nor the glyph on the canvas goes, with the key or the command.
#[test]
fn delete_never_goes_from_a_panel_to_the_canvas() {
    let presses: [(&str, fn(&mut TestApp)); 4] = [
        ("Kerning without a selected glyph", |_| {}),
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
    let ways: [(&str, fn(&mut TestApp)); 2] = [
        ("a press on the gap", |t| {
            let gap = rect(t, "\u{2212}30 at the gap");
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

/// While one types on the canvas after a press in a panel, Backspace takes back what was typed.
#[test]
fn backspace_takes_back_what_was_typed_after_a_press_in_a_panel() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    key(&mut t, "t", json!({}));
    let before = written(&t);
    let trash = rect(&mut t, "Delete Layer").center();
    click(&mut t, trash, &[]);
    t.ok("ui.text", json!({"text": "h"}));
    t.frames(3);
    assert_ne!(written(&t), before);
    key(&mut t, "Backspace", json!({}));
    t.frames(2);
    assert_eq!(written(&t), before);
}

/// The texts of Edit.
fn written(t: &TestApp) -> Value {
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    state["texts"]["texts"].clone()
}
