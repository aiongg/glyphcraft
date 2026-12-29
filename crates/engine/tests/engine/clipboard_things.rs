//! Copy and Paste of notes and of the picture behind the letter.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::LayerInfo;
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn info(s: &Session, glyph: &str) -> LayerInfo {
    (*s.font().unwrap().glyph(glyph).unwrap().layers[0].info).clone()
}

#[test]
fn a_note_and_a_picture_paste_into_another_letter_as_one_step_each() {
    let file = temp_dir("clipboard-things").join("drawing.svg");
    std::fs::write(&file, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><path d="M0 0H10V80Z"/></svg>"#).unwrap();
    let mut s = Session::with_document();
    run(&mut s, "glyph.addGlyphs", json!({"text": "B"}));
    run(&mut s, "annotation.add", json!({"glyph": "A", "type": "text", "position": [10.0, 20.0]}));
    run(&mut s, "glyph.addImage", json!({"files": [file.to_string_lossy()], "glyphs": ["A"]}));

    for (what, mut taken) in [("note", json!({"annotations": [0]})), ("picture", json!({"image": true}))] {
        taken["glyph"] = json!("A");
        let copied = run(&mut s, "edit.copy", taken);
        let before = info(&s, "B");
        run(&mut s, "edit.paste", json!({"glyph": "B", "text": copied["json"]}));
        let (pasted, from) = (info(&s, "B"), info(&s, "A"));
        match what {
            "note" => assert_eq!(pasted.annotations, from.annotations),
            _ => assert_eq!(pasted.image, from.image),
        }
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(info(&s, "B"), before, "{what}: one Undo takes the paste back");
    }
}
