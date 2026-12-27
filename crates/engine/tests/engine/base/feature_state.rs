//! `feature_state` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine::Session;
use glyphcraft_engine_base::feature_state::*;

#[test]
fn a_compile_is_kept_per_document_and_goes_stale_with_an_edit() {
    let mut s = Session::with_document();
    let Some(id) = s.active().map(|d| d.id) else { panic!("no document") };
    let revision = s.doc().map(|d| d.revision).unwrap_or_default();
    s.set_feature_state(
        id,
        FeatureState {
            revision,
            master: String::new(),
            preview: None,
            features: Vec::new(),
            diagnostics: Vec::new(),
            preview_message: None,
            source_hash: 0,
            stored_hash: 0,
            code_hash: 0,
            includes: 0,
        },
    );
    let Some(state) = s.feature_state() else { panic!("no state kept") };
    assert!(state.is_current(&s, s.doc().unwrap()));
    s.edit("Rename", |f| {
        f.family_name = "Other".into();
        Ok(())
    })
    .unwrap();
    // Zero: a state that hashed nothing describes only the revision it read.
    assert!(!state.is_current(&s, s.doc().unwrap()));
    s.set_feature_state(id + 1000, state.as_ref().clone());
    assert!(s.feature_state_of(id + 1000).is_none());
}
