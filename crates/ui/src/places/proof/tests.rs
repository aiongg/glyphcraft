//! Proof, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use serde_json::json;

use crate::dialogs::print::Style;
use crate::places::testing::{chord, element, go, keep, kept, key, masters, press, started, steps};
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

/// The lines of the page that read `text`.
fn lines(t: &mut TestApp, text: &str) -> Vec<String> {
    let all = t.ok("ui.elements", json!({"role": "label", "limit": 2000}));
    let found = all["elements"].as_array().unwrap().iter().filter(|e| e["value"].as_str().is_some_and(|v| v.trim_end() == text));
    found.map(|e| e["id"].as_str().unwrap().to_string()).collect()
}

/// Job 160: read, see a letter that sticks out, change it, read on.
#[test]
fn a_press_on_a_letter_opens_it_in_space_and_escape_comes_back_to_the_text() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, "ooo\n\nhon");
    // The line's middle is its middle letter.
    let line = lines(&mut t, "ooo").remove(0);
    t.ok("ui.click", json!({"element": line}));
    t.frames(3);
    assert_eq!(shown(&t), ("space", "o".to_string()));
    key(&mut t, "Escape", json!({}));
    assert_eq!(shown(&t).0, "proof");
    assert_eq!((lines(&mut t, "ooo").len(), lines(&mut t, "hon").len()), (1, 1));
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
    // Small empty lines make the gaps between paragraphs.
    let texts: Vec<(&str, f64)> = print.setup.runs.iter().map(|r| (r.text.as_str(), r.size)).filter(|(text, _)| !text.trim().is_empty()).collect();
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
    assert_eq!(lines(&mut t, "noh").len(), 3, "Light, Medium and Bold");
}

#[test]
fn a_page_is_kept_in_the_font_until_it_is_as_at_first() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    let before = steps(&t);
    write(&mut t, "noh\n\nhon");
    assert_eq!((kept(&t, "proof.texts"), steps(&t)), (json!(null), before));
    keep(&mut t, "In this font");
    write(&mut t, "ooo");
    assert_eq!((kept(&t, "proof.texts"), steps(&t)), (json!({"story": "ooo"}), before + 2));
    press(&mut t, "As it was at first");
    assert_eq!((kept(&t, "proof.texts"), steps(&t)), (json!(null), before + 3));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(lines(&mut t, "ooo").len(), 1);
}
