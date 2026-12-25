//! What is typed and not entered while another font comes to the front.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_model::Font;
use serde_json::{Value, json};

use crate::places::testing::{element, go, key, numbers, open_beside, sides_of, started};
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
