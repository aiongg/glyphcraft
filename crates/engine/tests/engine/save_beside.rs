//! Saving on a thread of its own while the font is being changed.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::save_beside::SaveRun;
use serde_json::json;

/// What is changed during a save stays, is unsaved, and an undo back to the saved font leaves nothing unsaved.
#[test]
fn a_font_changed_while_it_is_saved_keeps_the_change_as_unsaved() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-save-beside-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    let add = |s: &mut Session, name: &str| s.execute("glyph.newGlyph", &json!({ "name": name })).unwrap();
    for file in ["a.glyphcraft", "a.ufo"] {
        let path = dir.join(file);
        s.execute("file.saveAs", &json!({ "path": path })).unwrap();
        add(&mut s, "before");
        let job = s.begin_save("file.save", &json!({})).unwrap();
        add(&mut s, "during");
        let SaveRun::Ended(ended) = std::thread::spawn(move || job.run()).join().unwrap() else { panic!("nothing is asked") };
        s.end_save(*ended).unwrap();

        let has = |s: &Session, name: &str| s.active().unwrap().font.glyph(name).is_some();
        assert!(has(&s, "during") && s.active().unwrap().modified(), "{file}");
        let mut again = Session::new();
        again.execute("file.open", &json!({ "path": path })).unwrap();
        assert!(has(&again, "before") && !has(&again, "during"), "{file}: the file has the font as the save began");
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(has(&s, "before") && !s.active().unwrap().modified(), "{file}: back at the saved font");
        // The next save finds its own file, not one another program changed.
        s.execute("edit.redo", &json!({})).unwrap();
        s.execute("file.save", &json!({})).unwrap();
        s.execute("edit.undo", &json!({ "steps": 2 })).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
