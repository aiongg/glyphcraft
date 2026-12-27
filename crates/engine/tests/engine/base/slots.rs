//! `slots` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine::Session;
use glyphcraft_engine_base::slots::*;

use serde_json::json;

#[derive(Default)]
struct Counter(u32);

#[test]
fn a_slot_is_created_on_first_use_and_kept() {
    let mut s = Session::new();
    assert!(s.slot::<Counter>().is_none());
    s.slot_mut::<Counter>().0 += 1;
    s.slot_mut::<Counter>().0 += 1;
    assert_eq!(s.slot::<Counter>().map(|c| c.0), Some(2));
}

#[test]
fn a_document_extension_rolls_back_with_a_failing_command() {
    let mut s = Session::with_document();
    s.docs_mut().first_mut().unwrap().set_ext(Counter(1));
    assert_eq!(s.doc().unwrap().ext::<Counter>().map(|c| c.0), Some(1));
    // `audit.run` keeps its run as a document extension; the failing step after it undoes
    // the whole batch, the kept run included.
    let steps = json!({"steps": [
        {"command": "audit.run"},
        {"command": "spacing.setWidth", "params": {"glyphs": ["nope"], "value": 1}},
    ]});
    assert!(s.execute("command.batch", &steps).is_err());
    assert!(s.execute("audit.results", &json!({})).is_err());
    assert_eq!(s.doc().unwrap().ext::<Counter>().map(|c| c.0), Some(1));
    let kept = s.doc().unwrap().ext_arc::<Counter>();
    assert_eq!(s.docs_mut().first_mut().unwrap().remove_ext::<Counter>().map(|c| c.0), Some(1));
    assert!(s.doc().unwrap().ext::<Counter>().is_none());
    assert_eq!(kept.map(|c| c.0), Some(1));
}
