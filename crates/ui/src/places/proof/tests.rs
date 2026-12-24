//! Proof, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use serde_json::json;

use crate::dialogs::print::Style;
use crate::places::testing::{chord, element, go, key, masters, started};
use crate::testing::TestApp;

/// The place that shows, and its letter.
fn shown(t: &TestApp) -> (&'static str, String) {
    let first = &t.app.places.as_ref().unwrap().first;
    (first.place, first.focus.glyph.to_string())
}

/// Types `text` over the text of the page.
fn write(t: &mut TestApp, text: &str) {
    let field = element(t, "Text of the page");
    t.ok("ui.set", json!({"element": field, "value": text}));
    t.frames(4);
}

/// Job 160: read, see a letter that sticks out, change it, read on.
#[test]
fn a_press_on_a_letter_opens_it_in_space_and_escape_comes_back_to_the_text() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, "ooo\n\nhon");
    // The line's middle is its middle letter.
    let line = element(&mut t, "ooo");
    t.ok("ui.click", json!({"element": line}));
    t.frames(3);
    assert_eq!(shown(&t), ("space", "o".to_string()));
    key(&mut t, "Escape", json!({}));
    assert_eq!(shown(&t).0, "proof");
    element(&mut t, "ooo");
    element(&mut t, "hon");
}

/// Job 161: the page on paper.
#[test]
fn print_opens_the_dialog_with_the_page_at_the_held_weight() {
    let mut t = started();
    go(&mut t, json!({"place": "proof", "weight": 2}));
    write(&mut t, "noh\n\nhon");
    // The middle of the paper lies below the two paragraphs.
    let paper = element(&mut t, "Paper");
    t.ok("ui.click", json!({"element": paper}));
    t.frames(2);
    chord(&mut t, "p");
    t.frames(3);
    let print = &t.app.printing;
    assert!(print.open);
    let texts: Vec<(&str, f64)> = print.setup.runs.iter().map(|r| (r.text.as_str(), r.size)).collect();
    assert_eq!(texts, [("noh\n", 44.0), ("hon\n", 11.5)]);
    let bold = masters(&t.app.session)[1].clone();
    assert_eq!(t.app.printing.setup.style, Style::Master(bold));
}

#[test]
fn every_weight_stands_below_the_other_under_its_name() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, "noh");
    let button = element(&mut t, "Every weight");
    t.ok("ui.click", json!({"element": button}));
    t.frames(4);
    let all = t.ok("ui.elements", json!({"prefix": "noh", "role": "label"}));
    assert_eq!(all["elements"].as_array().unwrap().len(), 3, "Light, Medium and Bold: {all}");
}
