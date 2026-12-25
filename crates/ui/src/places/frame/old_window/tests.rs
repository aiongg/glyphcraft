//! What a command does in the old window leads the line one draws in, at once and that line alone.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use craft::ui::runtime::commands::CommandRef;
use serde_json::{Value, json};

use crate::places::frame::arrange::Beside;
use crate::places::testing::{go, masters, optical};
use crate::testing::TestApp;

/// Edit with n at Light 18 and at Bold 6, and h at Light 18; the first line is in use.
fn window() -> TestApp {
    let line = |text: &str, at: [f64; 2]| json!({"text": text, "size": 30.0, "weight": {"name": "", "at": at, "axes": true}});
    let texts = json!({"texts": [line("no", [100.0, 18.0]), line("n", [900.0, 6.0]), line("h", [100.0, 18.0])]});
    let mut s = optical();
    s.execute("font.record.note", &json!({"name": "edit.texts", "value": texts})).unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = s;
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false}));
    t.frames(6);
    t
}

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
}

fn stands(t: &TestApp, second: bool) -> (Vec<f64>, String) {
    let places = t.app.places.as_ref().unwrap();
    (places.view_of(second).unwrap().weight().unwrap().location.clone(), places.glyph_of(second).to_string())
}

/// The letter and the master of the old window.
fn canvas(t: &TestApp) -> (Option<String>, Option<String>) {
    (t.app.view.glyph.clone(), t.app.view.layers.master.clone())
}

/// The letter after `name` in the font.
fn after(t: &TestApp, name: &str) -> String {
    let font = t.app.session.font().unwrap();
    let at = font.glyphs.position(name).unwrap();
    font.glyphs[at + 1].name.clone()
}

#[test]
fn a_master_or_a_letter_a_command_goes_to_is_gone_to_before_the_next_pass() {
    let mut t = window();
    let at = |glyph: &str, place: [f64; 2]| (place.to_vec(), glyph.to_string());
    assert_eq!(stands(&t, false), at("n", [100.0, 18.0]));
    let ids = masters(&t.app.session);
    run(&mut t, "view.selectMaster", json!({"master": ids[4]}));
    assert_eq!(stands(&t, false), at("n", [100.0, 72.0]), "no pass was needed");
    t.frames(6);
    assert_eq!((stands(&t, false), canvas(&t)), (at("n", [100.0, 72.0]), (Some("n".into()), Some(ids[4].clone()))));
    run(&mut t, "view.selectMaster", json!({"master": ids[0]}));
    run(&mut t, "editView.nextGlyph", json!({}));
    let (place, next) = stands(&t, false);
    assert!(place == [100.0, 18.0] && next != "n", "{next}");
    t.frames(6);
    assert_eq!((stands(&t, false), canvas(&t)), ((place, next.clone()), (Some(next), Some(ids[0].clone()))));
}

/// A batch runs in the engine alone: with a step the window runs itself it is refused as a whole, and that step runs by itself.
#[test]
fn a_batch_with_a_step_of_the_window_changes_nothing() {
    let mut t = window();
    let id = masters(&t.app.session)[4].clone();
    let step = json!({"command": "view.selectMaster", "params": {"master": id}});
    let steps = json!([{"command": "glyph.newGlyph", "params": {"name": "n.alt"}}, step]);
    let nested = json!([{"command": "command.batch", "params": {"steps": steps}}]);
    let state = |t: &TestApp| {
        (stands(t, false), canvas(t), t.app.session.active().unwrap().revision, t.app.session.edit_tabs().map(|tabs| format!("{tabs:?}")))
    };
    let before = state(&t);
    for steps in [&steps, &nested] {
        let why = t.error("engine.execute", json!({"command": "command.batch", "params": {"steps": steps}}));
        assert!(why.contains("`view.selectMaster`") && why.contains("by itself"), "{why}");
        t.frames(3);
        assert_eq!(state(&t), before);
    }
    run(&mut t, "view.selectMaster", json!({"master": id}));
    assert_eq!(stands(&t, false).0, [100.0, 72.0]);
    // A session without a window has only the engine to follow.
    assert!(optical().execute("command.batch", &json!({"steps": steps})).is_ok());
}

/// What isn't a going somewhere leads nobody: a letter that is taken out, another font in front, a command that changes the font.
#[test]
fn what_goes_nowhere_leads_no_line() {
    let mut t = window();
    let ids = masters(&t.app.session);
    run(&mut t, "path.addRectangle", json!({"glyph": "h", "layer": ids[3], "x": 0, "y": 600, "width": 50, "height": 50}));
    t.frames(4);
    assert_eq!(stands(&t, false), (vec![100.0, 18.0], "n".to_string()));
    let other = glyphcraft_model::Font::clone(optical().font().unwrap());
    t.app.session.add_document(other, None).unwrap();
    t.frames(6);
    run(&mut t, "view.selectMaster", json!({"master": ids[4]}));
    t.frames(4);
    run(&mut t, "document.activate", json!({"index": 0}));
    t.frames(6);
    assert_eq!(stands(&t, false), (vec![100.0, 18.0], "n".to_string()), "the first font");
    run(&mut t, "glyph.removeGlyph", json!({"glyphs": ["n"], "metricsKeys": "keep"}));
    t.frames(6);
    assert_eq!(stands(&t, false).0, [100.0, 18.0]);
}

/// Of two that show Edit the one used last goes along.
#[test]
fn of_two_edits_the_one_in_use_goes_along() {
    for used in [false, true] {
        let mut t = window();
        go(&mut t, json!({"place": "edit", "second": true, "glyph": "n", "fit": false, "axes": {"wght": 900, "opsz": 6}}));
        t.app.places.as_mut().unwrap().on_second = used;
        t.frames(6);
        let ids = masters(&t.app.session);
        let mut stood = [vec![100.0, 18.0], vec![900.0, 6.0]];
        assert_eq!([false, true].map(|second| stands(&t, second).0), stood, "used: {used}");
        run(&mut t, "view.selectMaster", json!({"master": ids[4]}));
        t.frames(6);
        stood[usize::from(used)] = vec![100.0, 72.0];
        assert_eq!([false, true].map(|second| stands(&t, second).0), stood, "used: {used}");
    }
}

/// Marks beside Edit has the keys and another letter: a command that goes on from that letter leads Edit, which stays at its place.
#[test]
fn a_command_that_begins_at_the_letter_beside_leads_edit() {
    let mut t = window();
    t.app.places.as_mut().unwrap().beside(Some(("marks", Beside::Right)));
    t.app.places.as_mut().unwrap().link(false);
    t.app.places.as_mut().unwrap().on_second = true;
    t.frames(4);
    let mut places = t.app.places.take().unwrap();
    places.with(&mut t.app, true, |_, cx| cx.hold("h")).unwrap();
    t.app.places = Some(places);
    t.frames(4);
    assert_eq!((stands(&t, false).1.as_str(), stands(&t, true).1.as_str()), ("n", "h"));
    let next = after(&t, "h");
    t.app.fire(CommandRef::new("editView.nextGlyph"));
    t.frames(6);
    assert_eq!(stands(&t, false), (vec![100.0, 18.0], next));
}

/// Edit went to another letter and no pass came since: a command goes on from the letter one is at, not from the one before.
#[test]
fn a_command_right_after_a_step_goes_on_from_there() {
    let mut t = window();
    let mut places = t.app.places.take().unwrap();
    places.with(&mut t.app, false, |_, cx| cx.hold("h")).unwrap();
    t.app.places = Some(places);
    assert_eq!((stands(&t, false).1.as_str(), canvas(&t).0.as_deref()), ("h", Some("n")));
    let next = after(&t, "h");
    run(&mut t, "editView.nextGlyph", json!({}));
    t.frames(6);
    assert_eq!((stands(&t, false).1, canvas(&t).0), (next.clone(), Some(next)));
}
