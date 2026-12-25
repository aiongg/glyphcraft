//! The state of the window hears of every open font, and a place counts by the going that led there.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_window::DocState;
use serde_json::json;

use crate::places::frame::arrange::Beside;
use crate::places::testing::{font_of, go, optical};
use crate::testing::TestApp;

/// The window over [`optical`], whose first side shows the page Proof at `o`, and a font that came to the front after it. That has
/// nothing drawn: one that has opens in Edit, and where Edit shows, a side stands as its line does in every font.
fn behind() -> (TestApp, u64) {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = optical();
    t.frames(2);
    go(&mut t, json!({"place": "proof", "glyph": "o", "axes": {"wght": 900, "opsz": 6}}));
    t.frames(2);
    let first = t.app.session.active().unwrap().id;
    let other = font_of(&[], &[0x61]).font().unwrap().clone();
    t.app.session.add_document(other, None).unwrap();
    t.frames(3);
    go(&mut t, json!({"place": "proof"}));
    (t, first)
}

fn state(t: &TestApp, doc: u64) -> Option<&DocState> {
    t.app.view.state.doc(doc)
}

/// Renamed while another font is in front, the letter comes back under its new name, at the place where one left.
#[test]
fn a_font_behind_the_front_one_keeps_its_letter_and_place() {
    let (mut t, first) = behind();
    let front = t.app.session.active().unwrap().id;
    assert_ne!(first, front);
    let at = state(&t, first).unwrap().desk(false).at().clone();
    assert_eq!(at.values(), [900.0, 6.0]);
    for (command, params) in [
        ("document.activate", json!({"index": 0})),
        ("glyph.rename", json!({"glyph": "o", "newName": "o.round", "updateInfo": false})),
        ("document.activate", json!({"index": 1})),
    ] {
        t.app.session.execute(command, &params).unwrap();
    }
    t.frames(2);
    let desk = state(&t, first).unwrap().desk(false);
    assert_eq!((&**desk.glyph(), desk.at()), ("o.round", &at));
    t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 0}}));
    t.frames(3);
    let places = t.app.places.as_ref().unwrap();
    assert_eq!(&*places.glyph_of(&t.app.view.state, false), "o.round");
    assert_eq!(places.stand_of(&t.app.view.state, false), Some(at));
}

#[test]
fn a_closed_font_leaves_nothing() {
    let (mut t, first) = behind();
    let front = t.app.session.active().unwrap().id;
    t.app.session.execute("document.activate", &json!({"index": 0})).unwrap();
    t.app.session.execute("file.close", &json!({"discard": true})).unwrap();
    t.frames(2);
    assert!(state(&t, first).is_none() && state(&t, front).is_some());
}

/// What is picked counts for the going it was picked in, and the place reads that number in the same call.
#[test]
fn each_of_two_goings_in_one_call_has_the_number_that_was_read() {
    for (screen, linked) in [("proof", false), ("proof", true), ("edit", true)] {
        let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
        t.app.session = optical();
        t.frames(2);
        go(&mut t, json!({"place": screen, "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
        t.beside(Some(("weights", Beside::Right)));
        t.link(linked);
        t.frames(3);
        let masters = crate::places::testing::masters(&t.app.session);
        let read = t.with_places(|places, app| {
            places.with(app, true, |_, cx| {
                let mut read = vec![cx.visit()];
                for master in [&masters[1], &masters[0]] {
                    cx.move_to_master(master);
                    read.push(cx.visit());
                }
                read
            })
        });
        let read = read.unwrap();
        assert!(read[0] < read[1] && read[1] < read[2], "{screen}, linked: {linked}: {read:?}");
        let now = |t: &mut TestApp| t.with_places(|places, app| places.with(app, true, |_, cx| cx.visit())).unwrap();
        assert_eq!(now(&mut t), read[2], "{screen}, linked: {linked}");
        t.frames(3);
        assert_eq!(now(&mut t), read[2], "{screen}, linked: {linked}: passes in which nobody goes anywhere");
    }
}
