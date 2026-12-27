//! `detached` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine::Session;
use glyphcraft_engine_base::detached::*;
use glyphcraft_model::Font;

use serde_json::json;

#[test]
fn a_detached_document_answers_on_another_thread_and_changes_nothing_here() {
    let mut s = Session::with_document();
    s.execute("font.info.set", &json!({ "values": { "familyName": "Away" } })).unwrap();
    let away = s.detached().unwrap();
    let there = std::thread::spawn(move || {
        let mut own = away.session();
        own.execute("font.info.set", &json!({ "values": { "familyName": "There" } })).unwrap();
        let plan = own.execute("font.compilePlan", &json!({ "formats": ["ttf"], "sections": ["outputs"] })).unwrap();
        (own.doc().unwrap().title.clone(), plan.to_string())
    });
    let (title, plan) = there.join().unwrap();
    assert_eq!(title, s.doc().unwrap().title);
    assert!(plan.contains("There"), "{plan}");
    assert_eq!(s.font().unwrap().family_name, "Away");
}

#[test]
fn a_font_that_is_not_in_front_is_edited_in_one_step_and_the_other_stays() {
    let mut s = Session::with_document();
    let id = s.doc().unwrap().id;
    s.add_document(Font::new("Front"), None).unwrap();
    let front = s.doc().unwrap().id;
    assert!(s.detached_from(id).is_ok() && s.detached_from(u64::MAX).is_err());
    s.edit_in(id, "behind", |font| {
        font.family_name = "Behind".into();
        Ok(())
    })
    .unwrap();
    assert!(s.edit_in(u64::MAX, "nowhere", |_| Ok(())).is_err());
    assert_eq!((s.doc().unwrap().id, s.font().unwrap().family_name.as_str()), (front, "Front"));
    let behind = s.documents().iter().find(|doc| doc.id == id).unwrap();
    assert_eq!((behind.font.family_name.as_str(), behind.history.undo.len()), ("Behind", 1));
}
