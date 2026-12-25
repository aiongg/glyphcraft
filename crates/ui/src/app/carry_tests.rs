//! What is picked goes along with a change of the font, whoever made it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use craft::host::Host;
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use crate::app::{APP, GlyphCraftApp, Msg};

fn run(app: &mut GlyphCraftApp, id: &str, params: Value) {
    app.run_now(Msg::run(id, params), false).unwrap();
}

/// A glyph keeps its place in Font View's selection and in the tabs under each name it gets, also by Undo and Redo, and by a change
/// the window did not run.
#[test]
fn a_renamed_glyph_stays_picked_whichever_way_its_name_changes() {
    let mut app = GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()));
    run(&mut app, "glyph.newGlyph", json!({"name": "x.one"}));
    crate::shell::tabs::open_glyphs(&mut app, &["x.one".into()]).unwrap();
    app.view.font_view.selected = vec!["x.one".into()];
    let names = |app: &GlyphCraftApp| {
        let text = app.view.text.text.current_glyph().map(str::to_string);
        (app.view.font_view.selected.clone(), text)
    };
    let picked = |name: &str| (vec![name.to_string()], Some(name.to_string()));
    run(&mut app, "glyph.rename", json!({"glyph": "x.one", "newName": "x.two"}));
    assert_eq!(names(&app), picked("x.two"));
    run(&mut app, "edit.undo", json!({}));
    assert_eq!(names(&app), picked("x.one"), "after undo");
    run(&mut app, "edit.redo", json!({}));
    assert_eq!(names(&app), picked("x.two"), "after redo");
    app.session.execute("glyph.rename", &json!({"glyph": "x.two", "newName": "x.three"})).unwrap();
    app.drain();
    assert_eq!(names(&app), picked("x.three"), "by another host of the session");
}
