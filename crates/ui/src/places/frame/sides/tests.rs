//! A side keeps its place on every axis and its letter whatever the window shows where, and only a pick leads Edit to a letter.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_textlayout::Item;
use glyphcraft_window::edit::EditAct;
use serde_json::json;

use crate::app::GlyphCraftApp;
use crate::places::frame::Places;
use crate::places::frame::arrange::{Arrangement, Beside};
use crate::places::testing::{font, font_of, go, optical, steps, with_edit_beside};
use crate::testing::TestApp;

fn on(session: glyphcraft_engine::Session) -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = session;
    t.frames(2);
    t
}

/// Where a side stands, by its axes, and its letter.
fn stands(t: &TestApp, second: bool) -> (Vec<f64>, String) {
    let places = t.app.places.as_ref().unwrap();
    (places.view_of(&t.app.view.state, second).unwrap().weight().unwrap().location.clone(), places.glyph_of(&t.app.view.state, second).to_string())
}

/// Every change of what shows where, with the sides at one place and at two.
#[test]
fn no_side_jumps_when_the_window_changes() {
    let screens = ["edit", "glyphs", "proof", "weights", "marks"];
    for first in screens {
        let mut t = on(optical());
        // The Edit behind a screen stands elsewhere.
        go(&mut t, json!({"place": "edit", "glyph": "n", "axes": {"wght": 100, "opsz": 72}}));
        go(&mut t, json!({"place": first, "glyph": "h", "axes": {"wght": 500, "opsz": 30}}));
        t.frames(3);
        let there = (vec![500.0, 30.0], "h".to_string());
        let elsewhere = (vec![900.0, 6.0], "o".to_string());
        assert_eq!(stands(&t, false), there, "{first}");
        // Two Glyphs beside each other share the selection of the old window.
        for second in screens.into_iter().filter(|second| (first, *second) != ("glyphs", "glyphs")) {
            let note = format!("{first} and {second}");
            let both = |t: &TestApp| (stands(t, false), stands(t, true));
            let window = |t: &mut TestApp, change: &dyn Fn(&mut Places, &mut GlyphCraftApp)| {
                t.with_places(change);
                t.frames(3);
            };
            window(&mut t, &|places, app| places.beside(app, Some((second, Beside::Right))));
            assert_eq!(both(&t), (there.clone(), there.clone()), "{note}, beside");
            window(&mut t, &|places, app| places.link(app, false));
            assert_eq!(both(&t), (there.clone(), there.clone()), "{note}, not linked");
            go(&mut t, json!({"place": second, "second": true, "glyph": "o", "axes": {"wght": 900, "opsz": 6}}));
            t.frames(3);
            assert_eq!(both(&t), (there.clone(), elsewhere.clone()), "{note}, the second one elsewhere");
            window(&mut t, &|places, app| places.arrange(app, places.arrangement()));
            assert_eq!(both(&t), (there.clone(), elsewhere.clone()), "{note}, arranged");
            // The side that shows Edit says where both stand; else, or where both do, the first one.
            window(&mut t, &|places, app| places.link(app, true));
            if (first, second) == ("edit", "edit") {
                // They share the letter, and each keeps its own place: it is held in a line that has it.
                assert_eq!((stands(&t, false), stands(&t, true).1), (there.clone(), "h".to_string()), "{note}, linked again");
                window(&mut t, &|places, app| places.beside(app, None));
                assert_eq!(stands(&t, false), there, "{note}, alone again");
                continue;
            }
            let one = if second == "edit" && first != "edit" { &elsewhere } else { &there };
            assert_eq!(both(&t), (one.clone(), one.clone()), "{note}, linked again");
            window(&mut t, &|places, app| places.arrange(app, places.arrangement()));
            assert_eq!(both(&t), (one.clone(), one.clone()), "{note}, linked and arranged");
            window(&mut t, &|places, app| places.beside(app, None));
            assert_eq!(stands(&t, false), *one, "{note}, alone again");
            go(&mut t, json!({"place": first, "glyph": "h", "axes": {"wght": 500, "opsz": 30}}));
            t.frames(3);
        }
    }
}

/// An Edit nobody saw in this font begins where one stands, and later shows as it was left. So does the first Edit of a second
/// side, also where that side went on after it was made.
#[test]
fn edit_begins_where_one_stands_and_goes_on_where_it_was_left() {
    let mut s = optical();
    s.edit("nothing drawn", |font| {
        for name in font.glyphs.iter().map(|glyph| glyph.name.clone()).collect::<Vec<_>>() {
            font.glyph_mut(&name)?.layers.iter_mut().for_each(|layer| layer.shapes.clear());
        }
        Ok(())
    })
    .unwrap();
    let mut t = on(s);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "glyphs", "such a font opens in Glyphs");
    for second in [false, true] {
        if second {
            t.beside(Some(("proof", Beside::Right)));
            t.link(false);
        }
        let to = |place: &str, more: serde_json::Value| {
            let mut at = more;
            (at["place"], at["second"]) = (json!(place), json!(second));
            at
        };
        go(&mut t, to("proof", json!({"axes": {"wght": 900, "opsz": 72}})));
        go(&mut t, to("edit", json!({})));
        t.frames(3);
        assert_eq!(stands(&t, second).0, [900.0, 72.0], "second: {second}");
        go(&mut t, to("proof", json!({"axes": {"wght": 100, "opsz": 6}})));
        go(&mut t, to("edit", json!({})));
        t.frames(3);
        assert_eq!(stands(&t, second).0, [900.0, 72.0], "second: {second}, as it was left");
        // With one axis named the others are those of what opens: the line, or the place where a letter was named.
        go(&mut t, to("proof", json!({"axes": {"wght": 100, "opsz": 6}})));
        go(&mut t, to("edit", json!({"axes": {"wght": 500}})));
        t.frames(3);
        assert_eq!(stands(&t, second).0, [500.0, 72.0], "second: {second}, its own line");
        go(&mut t, to("proof", json!({"axes": {"wght": 100, "opsz": 6}})));
        go(&mut t, to("edit", json!({"glyph": "o", "axes": {"wght": 500}})));
        t.frames(3);
        assert_eq!(stands(&t, second), (vec![500.0, 6.0], "o".to_string()), "second: {second}, a letter");
    }
}

/// A hidden Edit stands as it was left while another font is in front, on every axis: once its own font is back nothing moved,
/// whatever the other font showed, and also where that one lacks the letter.
#[test]
fn a_hidden_edit_is_as_it_was_left_after_another_font() {
    let lines = |t: &TestApp| {
        let edit = t.app.places.as_ref().unwrap().first.made.get("edit").unwrap();
        let texts = crate::places::frame::work::whole("edit", edit.as_ref())["texts"]["texts"].clone();
        texts.as_array().unwrap().iter().map(|text| text["weight"]["at"].clone()).collect::<Vec<_>>()
    };
    // Nothing is drawn in it.
    let other = |keeps: bool| {
        let mut font = glyphcraft_model::Font::clone(if keeps { optical() } else { font_of(&[], &[0x61]) }.font().unwrap());
        for name in font.glyphs.iter().map(|glyph| glyph.name.clone()).collect::<Vec<_>>() {
            font.glyph_mut(&name).unwrap().layers.iter_mut().for_each(|layer| layer.shapes.clear());
        }
        font
    };
    for (keeps, edited) in [(true, false), (false, false), (true, true)] {
        for axes in [json!(null), json!({"wght": 500})] {
            let note = format!("the letter is there: {keeps}, Edit showed it: {edited}, {axes}");
            let mut s = optical();
            let line = |text: &str, at: [f64; 2]| json!({"text": text, "size": 30.0, "weight": {"name": "", "at": at, "axes": true}});
            let texts = json!({"texts": [line("h", [100.0, 6.0]), line("n", [900.0, 72.0])]});
            s.execute("font.record.note", &json!({"name": "edit.texts", "value": texts})).unwrap();
            let mut t = on(s);
            go(&mut t, json!({"place": "edit", "glyph": "n", "axes": {"wght": 900, "opsz": 72}}));
            t.frames(4);
            let (left, before) = (stands(&t, false), lines(&t));
            t.app.session.add_document(other(keeps), None).unwrap();
            t.frames(4);
            assert_eq!(t.app.places.as_ref().unwrap().first.place, "glyphs", "{note}: nothing is drawn in it");
            if edited {
                go(&mut t, json!({"place": "edit"}));
                t.frames(4);
                go(&mut t, json!({"place": "glyphs"}));
                t.frames(2);
            }
            t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 0}}));
            t.frames(4);
            let mut at = json!({"place": "edit"});
            if !axes.is_null() && !edited {
                at["axes"] = axes.clone();
            }
            go(&mut t, at.clone());
            t.frames(4);
            if at["axes"].is_null() {
                assert_eq!((stands(&t, false), lines(&t)), (left, before), "{note}");
            } else {
                assert_eq!(stands(&t, false), (vec![500.0, 72.0], "n".to_string()), "{note}: the other axis is the line's");
            }
        }
    }
}

/// A new second side begins where the first one shows, not where the Edit behind that was left.
#[test]
fn an_edit_that_is_made_beside_a_screen_begins_where_that_stands() {
    let mut t = on(optical());
    go(&mut t, json!({"place": "edit", "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
    go(&mut t, json!({"place": "proof", "axes": {"wght": 900, "opsz": 6}}));
    go(&mut t, json!({"place": "edit", "second": true, "axes": {"wght": 500}}));
    t.frames(3);
    assert_eq!(stands(&t, true).0, [500.0, 6.0]);
}

/// Glyphs beside Edit shows a set without the held letter: another place for the line leaves the set and its letter alone,
/// another letter does not.
#[test]
fn another_place_for_a_line_leaves_the_linked_screen_its_letter() {
    let mut t = on(optical());
    go(&mut t, json!({"place": "edit", "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
    t.beside(Some(("proof", Beside::Right)));
    t.frames(3);
    let mut places = t.app.places.take().unwrap();
    places.with(&mut t.app, true, |_, cx| cx.hold_own("H"));
    t.app.places = Some(places);
    go(&mut t, json!({"place": "edit", "axes": {"wght": 900}}));
    t.frames(3);
    assert_eq!((stands(&t, false), stands(&t, true)), ((vec![900.0, 18.0], "n".into()), (vec![900.0, 18.0], "H".into())));
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    t.frames(3);
    assert_eq!(stands(&t, true).1, "o");
}

/// Two screens that are not linked: each has its place on both axes and its letter; linked again, the second goes to the first.
#[test]
fn a_side_that_is_not_linked_has_its_own_place_and_letter() {
    let mut t = on(optical());
    go(&mut t, json!({"place": "proof", "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
    t.beside(Some(("weights", Beside::Right)));
    t.link(false);
    t.frames(2);
    go(&mut t, json!({"place": "weights", "second": true, "glyph": "o", "axes": {"wght": 900, "opsz": 6}}));
    t.frames(2);
    let (first, second) = ((vec![100.0, 18.0], "n".to_string()), (vec![900.0, 6.0], "o".to_string()));
    assert_eq!((stands(&t, false), stands(&t, true)), (first.clone(), second));
    t.link(true);
    t.frames(2);
    assert_eq!((stands(&t, false), stands(&t, true)), (first.clone(), first));
}

/// Edit opens the one letter that was picked on the screen before it, once, at the place that shows there; and shows as it was
/// left where none was.
#[test]
fn only_a_picked_letter_opens_in_edit() {
    let mut t = on(optical());
    go(&mut t, json!({"place": "edit", "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
    t.frames(3);
    let left = stands(&t, false);
    go(&mut t, json!({"place": "proof"}));
    go(&mut t, json!({"place": "proof", "axes": {"opsz": 72}}));
    go(&mut t, json!({"place": "edit"}));
    t.frames(3);
    assert_eq!(stands(&t, false), left, "another place on the screen is no pick");
    go(&mut t, json!({"place": "proof", "glyph": "o", "axes": {"opsz": 72}}));
    go(&mut t, json!({"place": "edit"}));
    t.frames(3);
    assert_eq!(stands(&t, false), (vec![100.0, 72.0], "o".to_string()));
    // Once it is open, going there and back picks nothing.
    go(&mut t, json!({"place": "proof"}));
    go(&mut t, json!({"place": "proof", "axes": {"opsz": 6}}));
    go(&mut t, json!({"place": "edit"}));
    t.frames(3);
    assert_eq!(stands(&t, false), (vec![100.0, 72.0], "o".to_string()));
    // Several letters, and one the font lacks, are no letter to open.
    let mut places = t.app.places.take().unwrap();
    for names in [["h", "several"], ["h", "none"]] {
        places.go(&mut t.app, false, "proof", &json!({}));
        places.with(&mut t.app, false, |_, cx| {
            cx.hold(names[0]);
            if names[1] == "several" { cx.hold_several("n") } else { cx.hold("lacks") }
        });
        places.go(&mut t.app, false, "edit", &json!({}));
        assert_eq!(&*places.glyph_of(&t.app.view.state, false), "o", "{names:?}");
    }
    t.app.places = Some(places);
}

/// Masters beside an Edit it is linked to: a press on a drawing selects it, and the line stays; a double click opens that
/// drawing. Where it is not linked, it goes to the drawing by itself.
#[test]
fn a_press_in_masters_moves_no_line_of_the_edit_beside_it() {
    let drawn = |t: &TestApp, second| t.app.places.as_ref().unwrap().view_of(&t.app.view.state, second).unwrap().weight().unwrap().drawn.clone();
    for linked in [true, false] {
        let mut t = on(font());
        go(&mut t, json!({"place": "edit", "glyph": "n", "weight": 0}));
        t.beside(Some(("weights", Beside::Right)));
        t.link(linked);
        go(&mut t, json!({"place": "weights", "second": true, "view": "word"}));
        t.frames(3);
        // The name of a row has the word "drawn" under it.
        let runs = t.frames.texts();
        let under = |at: egui::Rect| {
            runs.iter()
                .any(|run| run.text == "drawn" && (run.rect.left() - at.left()).abs() < 2.0 && (4.0..24.0).contains(&(run.rect.top() - at.top())))
        };
        let row = runs.iter().find(|run| run.text == "Bold" && under(run.rect)).unwrap_or_else(|| panic!("no row Bold in {runs:?}")).rect.center();
        let before = steps(&t);
        t.ok("ui.click", json!({"x": row.x, "y": row.y}));
        t.frames(4);
        let here = if linked { "m01" } else { "m02" };
        assert_eq!((drawn(&t, false).as_deref(), drawn(&t, true).as_deref()), (Some("m01"), Some(here)), "linked: {linked}");
        assert_eq!(steps(&t), before);
        t.ok("ui.click", json!({"x": row.x, "y": row.y, "count": 2}));
        t.frames(6);
        let places = t.app.places.as_ref().unwrap();
        let open = [false, true].into_iter().any(|second| places.edits(second) && drawn(&t, second).as_deref() == Some("m02"));
        assert!(open, "linked: {linked}: the drawing that was pressed opens");
    }
}

/// The first side was to show Edit and has its texts, but another arrangement has a single side before it was drawn. The Edit one worked
/// in goes on there, with what was written in it and its undo steps.
#[test]
fn the_edit_one_worked_in_goes_on_in_the_only_side() {
    let mut t = with_edit_beside("proof", optical());
    go(&mut t, json!({"place": "proof", "glyph": "n"}));
    go(&mut t, json!({"place": "edit", "glyph": "n", "second": true}));
    t.frames(3);
    let text = t.edit(true).texts().mine()[0].id;
    assert!(t.act_edit(true, EditAct::Write { text, range: 0..0, items: vec![Item::Missing('h'), Item::Missing('o')] }));
    let written = t.edit(true).texts().clone();
    t.with_places(|places, app| {
        places.show(app, false, "edit");
        places.read(app);
        let first = app.view.state.doc(app.session.active().unwrap().id).unwrap().desk(false);
        assert!(first.edit().is_some_and(|edit| edit.texts().get(text).is_none()), "it has texts of its own");
        places.arrange(app, Arrangement::default());
    });
    assert_eq!(t.edit(false).texts().mine(), written.mine());
    t.frames(3);
    let texts = t.edit(false).texts();
    assert_eq!(texts.get(text).map(|text| text.items.len()), written.get(text).map(|text| text.items.len()));
    assert!(texts.is_next(false, 0), "the step can be taken back");
    let doc = t.app.session.active().unwrap().id;
    assert!(t.app.view.state.doc(doc).unwrap().desk(true).edit().is_none());
}

/// The letter that Edit holds goes out of the font: that side and the screen linked to it show one the font has. Undo brings the letter
/// back to both.
#[test]
fn a_letter_that_is_removed_gives_way_to_one_the_font_has() {
    let mut t = on(optical());
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    t.beside(Some(("proof", Beside::Right)));
    t.link(true);
    t.frames(3);
    let letters = |t: &TestApp| [false, true].map(|second| stands(t, second).1);
    assert_eq!(letters(&t), ["o", "o"]);
    t.ok("engine.execute", json!({"command": "glyph.removeGlyph", "params": {"glyphs": ["o"]}}));
    t.frames(3);
    assert_eq!(t.edit(false).letter(), None, "the line has it still, and the font does not");
    for letter in letters(&t) {
        assert!(t.app.session.font().unwrap().glyph(&letter).is_some(), "{letter:?}");
    }
    t.ok("engine.execute", json!({"command": "edit.undo", "params": {}}));
    t.frames(4);
    assert_eq!(letters(&t), ["o", "o"]);
}
