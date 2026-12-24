//! Features, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use serde_json::json;

use crate::places::testing::{element, go, started};
use crate::testing::TestApp;

/// Whether an element's name begins with `name`, once the background work had time to end.
fn comes(t: &mut TestApp, name: &str) -> bool {
    for _ in 0..200 {
        t.frames(1);
        let all = t.ok("ui.elements", json!({"prefix": name}));
        if !all["elements"].as_array().unwrap().is_empty() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

fn set(t: &mut TestApp, field: &str, text: &str) {
    let field = element(t, field);
    t.ok("ui.set", json!({"element": field, "value": text}));
    t.frames(3);
}

/// Job 96: the shapes are drawn, one press makes the feature, another switches it off.
#[test]
fn a_set_the_font_has_shapes_for_is_added_and_switched_with_one_press_each() {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": {"glyph": "n.sc", "x": 40, "y": 0, "width": 300, "height": 400}}));
    go(&mut t, json!({"place": "features"}));
    let ready = element(&mut t, "Small Capitals");
    t.ok("ui.click", json!({"element": ready}));
    t.frames(4);
    let of = |t: &TestApp| t.app.session.font().unwrap().features.features.iter().map(|f| (f.name.clone(), f.disabled)).collect::<Vec<_>>();
    assert_eq!(of(&t), [("smcp".to_string(), false)]);
    let switch = element(&mut t, "On or off: Small Capitals");
    t.ok("ui.click", json!({"element": switch}));
    t.frames(3);
    assert_eq!(of(&t), [("smcp".to_string(), true)]);
}

/// Jobs 104 and 106: rules as code, and what they do to a text.
#[test]
fn code_one_writes_shows_what_it_changes_in_the_line() {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "font.features.addFeature", "params": {"tag": "ss01", "code": ""}}));
    go(&mut t, json!({"place": "features"}));
    set(&mut t, "Type a text", "noh");
    set(&mut t, "Feature Code", "sub n by o;");
    assert_eq!(t.app.session.font().unwrap().features.features[0].code, "sub n by o;");
    assert!(comes(&mut t, "Without Stylistic Set 1"));
    assert!(comes(&mut t, "With Stylistic Set 1: one letter changes"));
}
