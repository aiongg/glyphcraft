//! Pixel rectangles (`bitmap.editRegion`, `bitmap.copyRegion`, `bitmap.pasteRegion`), the Bitmap
//! Glyph Editor's driver run against the engine, and the bitmaps of references a composite gets.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, StrikeGlyph};
use glyphcraft_tools::bitmap_driver::{BitmapDriver, BitmapScene, DriverAction, DriverTool};
use glyphcraft_tools::event::Modifiers;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Runs a command that must fail, checks that the font is the same object as before, and
/// returns the message.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let e = s.execute(id, &p).expect_err(id).to_string();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id}: a refused command changed the font");
    e
}

fn bitmap(s: &Session, glyph: &str) -> StrikeGlyph {
    s.font().unwrap().bitmap_strikes[0].glyph(glyph).unwrap_or_else(|| panic!("no bitmap for {glyph}")).clone()
}

/// A new document with one empty strike of 12 pixels per em at `depth` bits.
fn struck(depth: u8) -> Session {
    let mut s = Session::with_document();
    run(&mut s, "bitmap.setStrikes", json!({"add": [{"ppem": 12, "depth": depth}], "rasterize": false}));
    s
}

fn set(s: &mut Session, glyph: &str, rows: &[&str], origin: [i32; 2]) {
    run(s, "bitmap.setPixels", json!({"glyph": glyph, "strike": {"ppem": 12}, "rows": rows, "origin": origin}));
}

/// The bitmap's rows and bottom-left corner, as `bitmap.glyphView` shows them.
fn shown(s: &mut Session, glyph: &str) -> (Value, Value, Value) {
    let v = run(s, "bitmap.glyphView", json!({"glyph": glyph}));
    (v["bitmap"]["rows"].clone(), v["bitmap"]["left"].clone(), v["bitmap"]["bottom"].clone())
}

fn region(op: &str, rect: [i32; 4]) -> Value {
    json!({"glyph": "A", "strike": {"ppem": 12}, "op": op, "rect": {"x": rect[0], "y": rect[1], "width": rect[2], "height": rect[3]}})
}

fn with(mut base: Value, more: Value) -> Value {
    base.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    base
}

#[test]
fn a_region_moves_over_other_pixels_and_undo_restores_them() {
    let mut s = struck(4);
    set(&mut s, "A", &["12.9", "34.."], [0, 0]);
    let original = bitmap(&s, "A");

    // The 2 × 2 region lands on columns 2 and 3: the darker level stays where pixels overlap.
    let out = run(&mut s, "bitmap.editRegion", with(region("move", [0, 0, 2, 2]), json!({"dx": 2})));
    assert_eq!(out["changed"], json!(true));
    assert_eq!(shown(&mut s, "A"), (json!(["..19", "..34"]), json!(0), json!(0)));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(bitmap(&s, "A"), original);

    // A copy beyond the box grows it and keeps the source.
    run(&mut s, "bitmap.editRegion", with(region("copy", [0, 0, 1, 1]), json!({"dx": -1, "dy": -1})));
    assert_eq!(shown(&mut s, "A"), (json!([".12.9", ".34..", "3...."]), json!(-1), json!(-1)));
    run(&mut s, "edit.undo", json!({}));

    run(&mut s, "bitmap.editRegion", region("flipH", [0, 0, 4, 1]));
    assert_eq!(shown(&mut s, "A").0, json!(["12.9", "..43"]));
    run(&mut s, "bitmap.editRegion", region("flipV", [0, 0, 1, 2]));
    assert_eq!(shown(&mut s, "A").0, json!([".2.9", "1.43"]));
    run(&mut s, "bitmap.editRegion", region("clear", [1, 0, 3, 2]));
    assert_eq!(shown(&mut s, "A").0, json!(["....", "1..."]));

    // Nothing lit under the rectangle: no undo step.
    let before = s.doc().unwrap().font.clone();
    let out = run(&mut s, "bitmap.editRegion", region("clear", [10, 10, 2, 2]));
    assert_eq!(out["changed"], json!(false));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));

    assert!(refused(&mut s, "bitmap.editRegion", region("move", [0, 0, 2, 2])).contains("needs `dx` or `dy`"));
    assert!(refused(&mut s, "bitmap.editRegion", with(region("clear", [0, 0, 2, 2]), json!({"dx": 1}))).contains("go with op"));
    assert!(refused(&mut s, "bitmap.editRegion", with(region("move", [0, 0, 1, 1]), json!({"dx": 2000}))).contains("at most 1024"));
    assert!(refused(&mut s, "bitmap.editRegion", region("turn", [0, 0, 1, 1])).contains("`op` must be"));
    assert!(refused(&mut s, "bitmap.editRegion", region("clear", [0, 0, 0, 1])).contains("`rect`"));
    assert!(refused(&mut s, "bitmap.editRegion", region("clear", [0, 0, 1025, 1])).contains("`rect`"));
    let mut b = region("clear", [0, 0, 1, 1]);
    b["glyph"] = json!("B");
    assert!(refused(&mut s, "bitmap.editRegion", b).contains("no bitmap"));
}

#[test]
fn copied_rows_paste_into_another_depth_with_darker_levels_clamped() {
    let mut s = struck(4);
    run(&mut s, "bitmap.setStrikes", json!({"add": [{"ppem": 12, "depth": 1}], "rasterize": false}));
    let at = |v: Value, depth: u8| with(v, json!({"strike": {"ppem": 12, "depth": depth}}));
    run(&mut s, "bitmap.setPixels", json!({"glyph": "A", "strike": {"ppem": 12, "depth": 4}, "rows": ["8.", ".F"], "origin": [1, 1]}));

    // The rectangle reaches one pixel beyond the bitmap on every side.
    let copied = run(&mut s, "bitmap.copyRegion", at(region("clear", [0, 0, 4, 4]), 4));
    assert_eq!(
        (copied["rows"].clone(), copied["at"].clone(), copied["depth"].clone()),
        (json!(["....", ".8..", "..#.", "...."]), json!([0, 0]), json!(4))
    );

    let paste = json!({"glyph": "B", "strike": {"ppem": 12, "depth": 1}, "rows": copied["rows"], "at": [2, 0], "depth": copied["depth"]});
    let out = run(&mut s, "bitmap.pasteRegion", paste);
    assert_eq!(out["changed"], json!(true));
    // 8 and 15 are darker than a black-and-white strike's 1.
    assert!(out["warnings"][0].as_str().unwrap().starts_with("2 pixel(s) darker than level 1"), "{out}");
    let b = s.font().unwrap().bitmap_strikes.iter().find(|st| st.depth == 1).unwrap().glyph("B").unwrap().clone();
    assert_eq!((b.width, b.height, b.left, b.bottom, b.data), (2, 2, 3, 1, vec![0x80, 0x40]));

    // Without `depth`, a digit above the strike's level still clamps.
    let out = run(&mut s, "bitmap.pasteRegion", json!({"glyph": "C", "strike": {"ppem": 12, "depth": 1}, "rows": ["9"], "at": [0, 0]}));
    assert!(out["warnings"][0].as_str().unwrap().starts_with("1 pixel(s)"), "{out}");

    // Blank rows make no bitmap.
    let out = run(&mut s, "bitmap.pasteRegion", json!({"glyph": "D", "strike": {"ppem": 12, "depth": 4}, "rows": [".."], "at": [0, 0]}));
    assert_eq!(out["changed"], json!(false));
    assert!(s.font().unwrap().bitmap_strikes.iter().all(|st| st.glyph("D").is_none()));

    let bad = |rows: Value, depth: u8| json!({"glyph": "A", "strike": {"ppem": 12, "depth": 4}, "rows": rows, "at": [0, 0], "depth": depth});
    assert!(refused(&mut s, "bitmap.pasteRegion", bad(json!(["g"]), 4)).contains("is not"));
    assert!(refused(&mut s, "bitmap.pasteRegion", bad(json!(["#", "##"]), 4)).contains("pixels long"));
    assert!(refused(&mut s, "bitmap.pasteRegion", bad(json!(["#"]), 3)).contains("`depth`"));
}

#[test]
fn escape_in_a_drag_restores_the_bitmap_and_a_release_keeps_one_step() {
    let mut s = struck(1);
    set(&mut s, "A", &["##", "##"], [0, 0]);
    let original = bitmap(&s, "A");

    let mut driver = BitmapDriver::default();
    driver.set_tool(DriverTool::Select);
    let apply = |s: &mut Session, action: DriverAction| match action {
        DriverAction::None => {}
        DriverAction::Preview { label, command, params } => {
            if s.interaction().is_none() {
                s.begin(label).unwrap();
            }
            s.preview(command, &params).unwrap();
        }
        DriverAction::Commit => {
            s.commit().unwrap();
        }
        DriverAction::Cancel => s.cancel().unwrap(),
        DriverAction::Run { command, params } => {
            s.execute(command, &params).unwrap();
        }
    };
    macro_rules! scene {
        ($b:ident) => {
            BitmapScene { glyph: "A", ppem: 12, depth: 1, bitmap: Some(&$b) }
        };
    }
    let b = bitmap(&s, "A");
    apply(&mut s, driver.press(&scene!(b), [0.5, 0.5], Modifiers::NONE));
    for action in driver.release(&scene!(b), [1.5, 1.5]) {
        apply(&mut s, action);
    }

    apply(&mut s, driver.press(&scene!(b), [0.5, 0.5], Modifiers::NONE));
    apply(&mut s, driver.drag([4.5, 0.5]));
    assert_eq!(bitmap(&s, "A").width, 6, "the drag previews the move");
    apply(&mut s, driver.cancel());
    assert_eq!(bitmap(&s, "A"), original);

    apply(&mut s, driver.press(&scene!(b), [0.5, 0.5], Modifiers::NONE));
    apply(&mut s, driver.drag([4.5, 0.5]));
    for action in driver.release(&scene!(b), [2.5, 0.5]) {
        apply(&mut s, action);
    }
    assert_eq!(shown(&mut s, "A").0, json!(["..##", "..##"]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(bitmap(&s, "A"), original, "the whole drag is one step");
}

#[test]
fn the_tools_are_listed() {
    let mut s = Session::new();
    let tools = run(&mut s, "bitmap.toolList", json!({}));
    assert_eq!(tools["tools"][0], json!({"tool": "select", "id": "bitmapSelect", "label": "Bitmap Select"}));
    assert_eq!(tools["tools"].as_array().unwrap().len(), 8);
}

/// A document with a 12 px strike where `A` has two pixels at the origin, `acutecomb` one pixel
/// 6 up, and anchors that place the mark at (300, 200) units: 4 and 2 pixels.
fn accented() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "glyph.addGlyphs", json!({"text": "acutecomb"}));
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": glyphcraft_testkit::rect(0.0, 0.0, 500.0, 500.0), "closed": true}));
    run(&mut s, "path.addPath", json!({"glyph": "acutecomb", "nodes": glyphcraft_testkit::rect(-50.0, 520.0, 50.0, 620.0), "closed": true}));
    s.edit("anchors", |f| {
        let master = f.default_master()?.id.clone();
        for (glyph, name, x, y) in [("A", "top", 300.0, 700.0), ("acutecomb", "_top", 0.0, 500.0)] {
            let mut g = f.glyph_mut(glyph)?;
            g.layer_mut(&master).unwrap().anchors.push(Anchor::new(name, x, y));
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "bitmap.setStrikes", json!({"add": [{"ppem": 12, "depth": 1}], "rasterize": false}));
    set(&mut s, "A", &["##"], [0, 0]);
    set(&mut s, "acutecomb", &["#"], [0, 6]);
    s
}

#[test]
fn a_new_composite_draws_its_parts_bitmaps() {
    let mut s = accented();
    let out = run(&mut s, "glyph.addGlyphs", json!({"text": "Aacute"}));
    assert_eq!(out["composed"], json!(["Aacute"]));
    let composed = s.font().unwrap().bitmap_strikes[0].composed("Aacute").unwrap().unwrap();
    // A's pixels at (0, 0) and (1, 0), the acute's at (0 + 4, 6 + 2).
    assert_eq!((composed.width, composed.height, composed.left, composed.bottom), (5, 9, 0, 0));
    assert_eq!(composed.data, vec![0x08, 0, 0, 0, 0, 0, 0, 0, 0xC0]);

    // A recipe does the same, and Create Composite puts the references back after they are gone.
    run(&mut s, "glyph.addGlyphs", json!({"text": "A+acutecomb=Aacute.alt"}));
    assert_eq!(bitmap(&s, "Aacute.alt").references.len(), 2);
    run(&mut s, "bitmap.removeGlyphs", json!({"glyphs": ["Aacute"]}));
    let out = run(&mut s, "glyph.createComposite", json!({"glyph": "Aacute"}));
    assert!(out.get("warnings").is_none(), "{out}");
    assert_eq!(bitmap(&s, "Aacute").references.len(), 2);

    // Hand-drawn pixels are not replaced.
    set(&mut s, "Aacute", &["#"], [0, 0]);
    let drawn = bitmap(&s, "Aacute");
    let out = run(&mut s, "glyph.createComposite", json!({"glyph": "Aacute"}));
    assert!(out["warnings"][0].as_str().unwrap().contains("keeps its own pixels"), "{out}");
    assert_eq!(bitmap(&s, "Aacute"), drawn);
}

#[test]
fn a_composite_gets_no_references_without_all_parts_or_through_a_loop() {
    let mut s = accented();
    run(&mut s, "bitmap.removeGlyphs", json!({"glyphs": ["acutecomb"]}));
    run(&mut s, "glyph.addGlyphs", json!({"text": "Aacute"}));
    assert!(s.font().unwrap().bitmap_strikes[0].glyph("Aacute").is_none());

    // A's bitmap draws Aacute's, so Aacute cannot draw A's back.
    let mut s = accented();
    run(&mut s, "glyph.addGlyphs", json!({"text": "Aacute"}));
    set(&mut s, "Aacute", &[], [0, 0]);
    run(&mut s, "bitmap.setPixels", json!({"glyph": "Aacute", "strike": {"ppem": 12}, "references": []}));
    run(&mut s, "bitmap.setPixels", json!({"glyph": "A", "strike": {"ppem": 12}, "references": [{"glyph": "Aacute"}]}));
    let out = run(&mut s, "glyph.createComposite", json!({"glyph": "Aacute"}));
    assert!(out["warnings"][0].as_str().unwrap().contains("lead back"), "{out}");
    assert!(bitmap(&s, "Aacute").references.is_empty());
}
