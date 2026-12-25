//! What is typed, picked or open in a place while another font comes to the front.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Color32, Event, Shape, pos2};
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use crate::places::testing::{choose, element, enter, found, go, key, masters, numbers, open_beside, press, rect, sides_of, started};
use crate::places::{PLACES, Place, PlaceCx, info};
use crate::testing::TestApp;

/// A field for the left side of o, by the way it is found: one of a panel, and the one on the paper.
#[allow(clippy::type_complexity)]
const FIELDS: [(&str, fn(&mut TestApp) -> String); 2] =
    [("the panel", |t| numbers(t, "Left sidebearing").remove(0)), ("the paper", |t| element(t, "Left of o"))];

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(4);
}

fn font(t: &TestApp, at: usize) -> Arc<Font> {
    Arc::clone(&t.app.session.documents()[at].font)
}

/// The left side of o in Light.
fn left(font: &Font) -> f64 {
    sides_of(font, "o", 0).0
}

/// Three fonts that differ in nothing, the first in front, with 70 typed in the field and not entered.
fn typed(field: fn(&mut TestApp) -> String) -> TestApp {
    let mut t = started();
    open_beside(&mut t);
    open_beside(&mut t);
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "o"}));
    let id = field(&mut t);
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "70"}));
    t.frames(2);
    assert_eq!(left(&font(&t, 0)), 40.0, "it is not entered");
    t
}

#[test]
fn a_typed_value_is_entered_into_its_own_font_when_a_script_shows_another_one() {
    for (name, field) in FIELDS {
        let mut t = typed(field);
        let (second, others) = (t.app.session.documents()[1].id, [font(&t, 1), font(&t, 2)]);
        run(&mut t, "document.activate", json!({"index": 1}));
        assert_eq!(left(&font(&t, 0)), 70.0, "{name}: {}", t.app.status);
        assert_eq!(t.app.session.active().map(|doc| doc.id), Some(second), "{name}: the font that came is in front");
        // The keyboard did not go over to the same field of the font that came.
        t.ok("ui.text", json!({"text": "5"}));
        key(&mut t, "Return", json!({}));
        run(&mut t, "document.activate", json!({"index": 2}));
        assert!(Arc::ptr_eq(&others[0], &font(&t, 1)) && Arc::ptr_eq(&others[1], &font(&t, 2)), "{name}: another font changed");
    }
}

/// Requests that come right behind the switch, before the window has drawn a frame, wait until the value is entered.
#[test]
fn a_typed_value_is_entered_before_the_next_request() {
    for (command, params) in [("places.go", json!({"place": "weights"})), ("font.info", json!({}))] {
        let mut t = typed(FIELDS[0].1);
        t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 1}}));
        t.ok("engine.execute", json!({"command": command, "params": params}));
        assert_eq!(left(&font(&t, 0)), 70.0, "{command}: {}", t.app.status);
    }
}

/// A reply reaches its place over the font the command ran in. Once that is closed it comes as a refusal, so that nothing
/// waits for it.
#[test]
fn a_reply_comes_over_the_font_it_is_about() {
    type Heard = Rc<RefCell<Vec<(u64, bool)>>>;
    /// Keeps the font it is told over, and whether the reply is one.
    struct Asking(Heard);
    impl Place for Asking {
        fn middle(&mut self, _: &mut egui::Ui, _: &egui::Response, _: &mut PlaceCx<'_>) {}
        fn answer(&mut self, _: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
            self.0.borrow_mut().push((cx.view.doc.id, out.is_ok()));
        }
    }
    for closed in [false, true] {
        let mut t = started();
        open_beside(&mut t);
        let ids: Vec<u64> = t.app.session.documents().iter().map(|doc| doc.id).collect();
        let heard = Heard::default();
        let mut places = t.app.places.take().unwrap();
        places.first.made.insert("weights", Box::new(Asking(Rc::clone(&heard))));
        places.with(&mut t.app, false, |_, cx| cx.ask("made", "glyph.newGlyph", json!({"name": "fresh"})));
        t.app.places = Some(places);
        t.app.drain();
        // Not through the channel, which would draw a frame between.
        let (command, params) = if closed { ("file.close", json!({"discard": true})) } else { ("document.activate", json!({"index": 1})) };
        t.app.session.execute(command, &params).unwrap();
        t.frames(4);
        assert_eq!(*heard.borrow(), [if closed { (ids[1], false) } else { (ids[0], true) }], "closed: {closed}");
        assert_eq!(t.app.session.active().map(|doc| doc.id), Some(ids[1]));
    }
}

#[test]
fn a_typed_value_goes_with_its_font_when_that_is_closed() {
    for (name, field) in FIELDS {
        let mut t = typed(field);
        let others = [font(&t, 1), font(&t, 2)];
        run(&mut t, "file.close", json!({"discard": true}));
        t.ok("ui.text", json!({"text": "5"}));
        key(&mut t, "Return", json!({}));
        assert_eq!(t.app.session.documents().len(), 2, "{name}");
        assert!(Arc::ptr_eq(&others[0], &font(&t, 0)) && Arc::ptr_eq(&others[1], &font(&t, 1)), "{name}: another font changed");
    }
}

#[test]
fn a_typed_value_waits_while_a_script_changes_its_font() {
    for (name, field) in FIELDS {
        let mut t = typed(field);
        run(&mut t, "spacing.setWidth", json!({"glyphs": ["H"], "value": 640}));
        assert_eq!(left(&font(&t, 0)), 40.0, "{name}: it is still typed");
        key(&mut t, "Return", json!({}));
        let now = font(&t, 0);
        assert_eq!((left(&now), sides_of(&now, "H", 0).1), (70.0, 640.0), "{name}");
    }
}

/// Something of the font in front that is picked, open or being typed in a place.
struct Row {
    /// The id of the place, [`info::ID`] or [`SEARCH`].
    place: &'static str,
    what: &'static str,
    /// Picks it, wherever the window is.
    pick: fn(&mut TestApp),
    /// Whether it is picked.
    is: fn(&mut TestApp) -> bool,
}

/// Search is no place, and is told of another font as the places are.
const SEARCH: &str = "search";

/// The letter only the first font has.
const OWN: &str = "zebra";

const ROWS: &[Row] = &[
    Row {
        place: "start",
        what: "the row of another font",
        pick: |t| {
            go(t, json!({"place": "start"}));
            key(t, "ArrowDown", json!({}));
        },
        is: |t| {
            // Start gives way to the font that comes.
            go(t, json!({"place": "start"}));
            let titles: Vec<String> = t.app.session.documents().iter().map(|doc| doc.title.clone()).collect();
            let all = elements(t);
            let rows = all.iter().filter(|e| e["toggled"].is_boolean() && titles.iter().any(|title| e["label"] == title.as_str()));
            let on: Vec<bool> = rows.map(is_on).collect();
            assert_eq!((on.len(), on.iter().filter(|on| **on).count()), (titles.len(), 1), "a row for each font, and one is chosen");
            !on[0]
        },
    },
    Row {
        place: "glyphs",
        what: "the chosen glyphs",
        pick: |t| {
            go(t, json!({"place": "glyphs", "choose": ["o", "h"]}));
            t.frames(3);
        },
        is: |t| ["o", "h"].iter().all(|name| t.app.view.font_view.selected.iter().any(|chosen| chosen == name)),
    },
    Row {
        place: "edit",
        what: "the chosen pairs of the list",
        pick: |t| {
            go(t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
            choose(t, "Which pairs", "All pairs");
            for (pair, more) in [("no ", false), ("ho ", true)] {
                let id = element(t, pair);
                t.ok("ui.click", json!({"element": id, "cmd": more}));
                t.frames(4);
            }
        },
        is: |t| row_is_on(t, "no ") && row_is_on(t, "ho "),
    },
    Row {
        place: "edit",
        what: "the value at a gap",
        pick: |t| {
            go(t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
            key(t, "=", json!({}));
            t.frames(4);
        },
        is: types,
    },
    Row {
        place: "edit",
        what: "the side under a letter",
        pick: |t| {
            go(t, json!({"place": "edit", "tool": "space", "glyph": "o"}));
            press(t, "Left of o");
        },
        is: types,
    },
    Row {
        place: "edit",
        what: "a field of Properties",
        pick: |t| {
            go(t, json!({"place": "edit", "tool": "space", "glyph": "o"}));
            let id = numbers(t, "Left sidebearing").remove(0);
            t.ok("ui.click", json!({"element": id}));
            t.frames(4);
        },
        is: types,
    },
    Row {
        place: "edit",
        what: "the question before a kerning group goes",
        pick: |t| {
            go(t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
            // The tab stays in front when another font comes, and G once more would show the pairs.
            if found(t, "Groups from Shapes…").is_none() {
                key(t, "G", json!({}));
            }
            press(t, "Right side");
            press(t, "Delete Group…");
        },
        is: |t| found(t, "Cancel").is_some(),
    },
    Row {
        place: "edit",
        what: "the row of Palettes",
        pick: |t| {
            go(t, json!({"place": "edit", "tool": "select", "glyph": "n"}));
            run(t, "window.togglePanel", json!({"panel": "edit.palettes", "show": true}));
            // The swatch selects its row, the first one, which the other font has too.
            press(t, "Edit Color");
        },
        is: |t| {
            let id = element(t, "Delete Color");
            elements(t).iter().any(|e| e["id"] == id.as_str() && e["enabled"] == true)
        },
    },
    Row {
        place: "marks",
        what: "the selected cell",
        pick: |t| {
            go(t, json!({"place": "marks"}));
            t.frames(3);
            press(t, "acutecomb on o");
        },
        is: |t| {
            assert!(found(t, "acutecomb on o").is_some(), "the cell is there");
            found(t, "Edit Glyph o").is_some()
        },
    },
    Row {
        place: "features",
        what: "the chosen rule",
        pick: |t| {
            go(t, json!({"place": "features"}));
            // A press on its glyphs changes the rule.
            let row = rect(t, "h → o");
            t.ok("ui.click", json!({"x": row.left() + 20.0, "y": row.center().y}));
            t.frames(4);
        },
        is: |t| row_is_on(t, "h → o"),
    },
    Row {
        place: "features",
        what: "the rule that is made",
        pick: |t| {
            go(t, json!({"place": "features"}));
            // It is there again with its own font.
            if found(t, "Kind of rule").is_none() {
                press(t, "Add Rule");
            }
        },
        is: |t| found(t, "Kind of rule").is_some(),
    },
    Row {
        place: "weights",
        what: "the glyphs whose problems were asked for",
        pick: |t| {
            let bold = masters(&t.app.session)[1].clone();
            go(t, json!({"place": "weights", "view": "masters", "glyph": "o", "problems": ["o"], "master": bold}));
        },
        is: |t| {
            t.frames(20);
            found(t, "Show All").is_some()
        },
    },
    Row {
        place: "proof",
        what: "the letter that was pressed",
        pick: |t| {
            go(t, json!({"place": "proof"}));
            t.app.places.as_mut().unwrap().first.made.get_mut("proof").unwrap().restore(&json!({"text": "own"}));
            t.frames(4);
            let field = element(t, "Text of the page");
            t.ok("ui.set", json!({"element": field, "value": "ooo\n\nhon"}));
            t.frames(4);
            // The middle of the line is its middle letter. The press leads to Edit.
            let line = page_line(t)["id"].clone();
            t.ok("ui.click", json!({"element": line}));
            t.frames(6);
        },
        is: |t| {
            go(t, json!({"place": "proof"}));
            let colours = line_colours(t);
            assert!(colours.len() >= 3, "the letters of the line: {colours:?}");
            colours.iter().any(|colour| *colour != colours[0])
        },
    },
    Row {
        place: "release",
        what: "what was typed for a folder and is none",
        pick: |t| {
            go(t, json!({"place": "release", "page": "files"}));
            enter(t, "Folder", "nowhere");
        },
        is: |t| elements(t).iter().any(|e| e["label"] == "Folder" && e["value"] == "nowhere"),
    },
    Row {
        place: info::ID,
        what: "what a field refused",
        pick: |t| {
            run(t, "font.info", json!({"page": "font"}));
            enter(t, "Subdivision", "x");
        },
        is: |t| t.frames.texts().iter().any(|run| run.text == "A number"),
    },
    Row {
        place: SEARCH,
        what: "the glyphs it found",
        pick: |t| {
            if t.app.places.as_ref().unwrap().search.open {
                key(t, "Escape", json!({}));
            }
            key(t, "K", json!({"cmd": true}));
            t.ok("ui.text", json!({"text": OWN}));
            t.frames(3);
        },
        is: |t| elements(t).iter().any(|e| e["role"] == "button" && e["label"].as_str().is_some_and(|name| name.contains(OWN))),
    },
];

fn elements(t: &mut TestApp) -> Vec<Value> {
    t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().unwrap().clone()
}

fn is_on(e: &Value) -> bool {
    e["toggled"] == true || e["selected"] == true
}

/// Whether the row whose name starts with `name`, which must be there, is chosen.
fn row_is_on(t: &mut TestApp, name: &str) -> bool {
    let id = element(t, name);
    elements(t).iter().any(|e| e["id"] == id.as_str() && is_on(e))
}

/// Whether a field has the keyboard.
fn types(t: &mut TestApp) -> bool {
    let field = |e: &Value| e["role"].as_str().is_some_and(|role| role == "spinButton" || role.ends_with("Input"));
    elements(t).iter().any(|e| e["focused"] == true && field(e))
}

/// The line `ooo` on the page of Proof.
fn page_line(t: &mut TestApp) -> Value {
    let all = elements(t);
    let line = all.iter().find(|e| e["role"] == "label" && e["value"].as_str().is_some_and(|text| text.trim_end() == "ooo"));
    line.unwrap_or_else(|| panic!("no line in {all:?}")).clone()
}

/// The colour of each letter of that line.
fn line_colours(t: &mut TestApp) -> Vec<Color32> {
    // A letter under the pointer has the colour of the one that was pressed.
    t.frame_with(vec![Event::PointerMoved(pos2(1.0, 1.0))]);
    let at = page_line(t)["rect"].clone();
    let at = |i: usize| at[i].as_f64().unwrap() as f32;
    let line = egui::Rect::from_min_max(pos2(at(0), at(1)), pos2(at(2), at(3)));
    t.frames.record_paint();
    t.frame();
    let mut paint = t.frames.take_paint().unwrap();
    // Nobody draws this frame; egui wants to be told that its textures are not needed.
    paint.textures_delta.clear();
    let mut colours = Vec::new();
    for shape in &paint.shapes {
        if let Shape::Mesh(mesh) = &shape.shape
            && line.contains(mesh.calc_bounds().center())
        {
            // The rim of a letter is clear.
            colours.extend(mesh.vertices.iter().map(|vertex| vertex.color).max_by_key(|colour| colour.a()));
        }
    }
    colours
}

/// Gives the font what the rows pick: two kerned pairs, a kerning group, a color, a mark, a feature with rules, and glyphs with a problem.
fn furnish(s: &mut Session) {
    let mut run = |command: &str, params: Value| _ = s.execute(command, &params).unwrap();
    run("kerning.setPair", json!({"left": "n", "right": "o", "value": -10}));
    run("kerning.setPair", json!({"left": "h", "right": "o", "value": -20}));
    // The one group there is, so that it shows; its glyph is in neither pair.
    run("kerning.setRightGroup", json!({"glyphs": ["H"], "group": "H"}));
    run("colorPalette.addColor", json!({"colors": ["#00AA55FF"]}));
    run("font.features.addFeature", json!({"tag": "ss01", "code": "sub n by o;\nsub h by o;"}));
    run("glyph.addGlyphs", json!({"text": "acutecomb"}));
    for master in ["m01", "m02"] {
        run("path.addRectangle", json!({"glyph": "acutecomb", "layer": master, "x": 60, "y": 540, "width": 80, "height": 80}));
        run("anchor.add", json!({"glyph": "acutecomb", "layer": master, "name": "_top", "x": 100, "y": 500}));
        run("anchor.add", json!({"glyph": "o", "layer": master, "name": "top", "x": 250, "y": 500}));
    }
    for glyph in ["h", "o"] {
        run("path.makeNodeFirst", json!({"glyph": glyph, "layer": "m02", "point": [0, 2]}));
    }
}

/// Two fonts with the same glyphs, ids and code, the first in front. Both have shown before, so that going from one to the
/// other leaves the place.
fn furnished() -> TestApp {
    let mut t = started();
    furnish(&mut t.app.session);
    open_beside(&mut t);
    t.app.session.execute("glyph.newGlyph", &json!({"name": OWN})).unwrap();
    for index in [1, 0] {
        run(&mut t, "document.activate", json!({"index": index}));
    }
    t
}

/// A new place has no row, and fails here until somebody says what it keeps of the font in front.
#[test]
fn every_place_has_a_row_for_what_it_keeps_of_the_font_in_front() {
    for id in PLACES.iter().map(|def| def.id).chain([info::ID, SEARCH]) {
        assert!(ROWS.iter().any(|row| row.place == id), "no row for `{id}`");
    }
}

#[test]
fn what_is_picked_in_a_place_does_not_go_over_to_another_font() {
    for Row { place, what, pick, is } in ROWS {
        let name = format!("{place}, {what}");
        let mut t = furnished();
        pick(&mut t);
        assert!(is(&mut t), "{name}: the row picks nothing");
        let second = font(&t, 1);
        run(&mut t, "document.activate", json!({"index": 1}));
        assert!(!is(&mut t), "{name}: picked in the font that came");

        run(&mut t, "document.activate", json!({"index": 0}));
        pick(&mut t);
        assert!(is(&mut t), "{name}: not to be picked with its own font back");
        run(&mut t, "file.close", json!({"discard": true}));
        assert_eq!(t.app.session.documents().len(), 1, "{name}: {}", t.app.status);
        assert!(!is(&mut t), "{name}: picked in the font that came after its own was closed");
        assert!(Arc::ptr_eq(&second, &font(&t, 0)), "{name}: the other font changed");
    }
}
