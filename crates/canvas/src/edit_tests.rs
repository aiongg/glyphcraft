use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::LayerSide;
use glyphcraft_kit::{Value, json};
use glyphcraft_tools::Selection;

use crate::edit::{Letter, ROWS};

/// A black and white page of 2 × 2 pixels.
const PAGE: &[u8] = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x02\x00\x00\x00\x02\x08\x00\x00\x00\x00\x57\xdd\x52\xf8\x00\x00\x00\x0c\x49\x44\x41\x54\x78\xda\x63\x60\xf8\x0f\x84\x00\x06\x00\x01\xff\xad\x2c\x37\x25\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";

/// Turns red when a row of the menu Edit reaches past the mask that is open: what it did to the letter or its background isn't
/// seen there. A new row is red until it is tried here.
#[test]
fn no_row_of_edit_changes_the_letter_or_its_background_while_a_mask_is_open() {
    let page = std::env::temp_dir().join(format!("glyphcraft-mask-edit-{}.png", std::process::id()));
    std::fs::write(&page, PAGE).unwrap();
    let square = |x: i32, side: &str| {
        let node = |x: i32, y: i32| json!({ "x": x, "y": y, "type": "line" });
        json!({ "glyph": "A", "side": side, "closed": true, "nodes": [node(x, 0), node(x + 200, 0), node(x + 200, 300), node(x, 300)] })
    };
    let mut session = Session::new();
    for (id, params) in [
        ("file.new", json!({})),
        ("path.addPath", square(0, "foreground")),
        ("path.addPath", square(50, "background")),
        ("glyph.addImage", json!({ "files": [page], "glyphs": ["A"] })),
        ("image.addMask", json!({ "glyph": "A" })),
        ("path.addPath", square(100, "mask")),
    ] {
        session.execute(id, &params).unwrap();
    }
    std::fs::remove_file(&page).unwrap();
    let master = session.font().unwrap().masters.first().unwrap().id.clone();
    let on = |side| Letter { glyph: "A", master: &master, layer: &master, side, alone: None };
    let (front, back, mask) = (on(LayerSide::Foreground), on(LayerSide::Background), on(LayerSide::Mask));
    let copied = front.copy(&mut session, &Selection::new(), false).unwrap().unwrap();
    let inspect = |session: &mut Session, side: &str| -> Value { session.query("layer.inspect", &json!({ "glyph": "A", "side": side })).unwrap() };
    let beside = |session: &mut Session| (inspect(session, "foreground"), inspect(session, "background"));
    let (before, shape) = (beside(&mut session), inspect(&mut session, "mask"));
    assert!(back.paste(&mut session, &Selection::new(), &copied, true).is_err());
    assert_eq!(beside(&mut session), before);
    let all = mask.all(&session, &Selection::new()).unwrap();
    for row in ROWS.map(|row| row.row) {
        let changes = match row {
            "edit.copy" => mask.copy(&mut session, &all, false).map(|_| false),
            "edit.cut" => mask.cut(&mut session, &all, false).map(|_| true),
            "edit.paste" => mask.paste(&mut session, &Selection::new(), &copied, false).map(|_| true),
            // It widens the letter, so it has to be refused.
            "edit.paste-after" => mask.paste(&mut session, &Selection::new(), &copied, true).map_or(Ok(false), |_| Err("pasted".to_owned())),
            "edit.duplicate" => mask.duplicate(&mut session, &all).map(|_| true),
            "edit.delete" => {
                let params = Value::Object(all.targets(&mask.scene(&session).unwrap()));
                session.execute("edit.delete", &params).map(|_| true).map_err(|e| e.to_string())
            }
            "edit.select-all" | "edit.deselect-all" => Ok(false),
            _ => Err("is not tried here".to_owned()),
        };
        assert_eq!(beside(&mut session), before, "{row}");
        let changed = inspect(&mut session, "mask") != shape;
        assert_eq!(changes, Ok(changed), "{row}");
        if changed {
            session.execute("edit.undo", &json!({})).unwrap();
        }
    }
}
