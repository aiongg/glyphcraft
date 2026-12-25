//! What is typed and not entered while another font comes to the front.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_model::Font;
use serde_json::{Value, json};

use crate::places::testing::{element, go, key, numbers, open_beside, sides_of, started};
use crate::places::{Place, PlaceCx};
use crate::testing::TestApp;

/// A field for the left side of o, by the way it is found: one of a panel, and the one on the paper.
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
