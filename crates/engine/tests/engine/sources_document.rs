//! `document.compareWithFile` and `document.mergeFromFile`: the open document compared with its
//! saved file, and chosen changes merged back as one undo step, all or nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Component, Font, Glyph, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("glyphcraft-sources-document-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn width(s: &Session, glyph: &str) -> f64 {
    s.font().unwrap().glyphs.get(glyph).unwrap().layer("m01").unwrap().width
}

fn kern_av(s: &Session) -> Option<f64> {
    s.font().unwrap().kerning.ltr.get("m01", "A", "V")
}

/// A document saved to `path`, then edited three times: A wider, the family renamed and a kerning
/// pair A–V added. Returns the session and A's saved width.
fn edited_document(path: &std::path::Path) -> (Session, f64) {
    let mut s = Session::new();
    s.add_document(Font::new("Sample"), None).unwrap();
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let saved = width(&s, "A");
    s.edit("wider", |f| {
        f.glyph_mut("A").unwrap().layer_mut("m01").unwrap().width = saved + 40.0;
        Ok(())
    })
    .unwrap();
    s.edit("rename", |f| {
        f.family_name = "Sample Two".into();
        Ok(())
    })
    .unwrap();
    s.edit("kern", |f| {
        Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "V", -40.0);
        Ok(())
    })
    .unwrap();
    (s, saved)
}

/// The id of the one change in `part`.
fn id_of(diff: &Value, part: &str) -> String {
    let found: Vec<&Value> = diff["changes"].as_array().unwrap().iter().filter(|c| c["part"] == part).collect();
    assert_eq!(found.len(), 1, "one {part} change in {diff}");
    found[0]["id"].as_str().unwrap().to_string()
}

#[test]
fn an_edited_document_lists_its_changes_against_the_saved_file() {
    let d = dir("diff");
    let path = d.join("sample.glyphcraft");
    let mut s = Session::new();
    s.add_document(Font::new("Sample"), None).unwrap();
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let same = run(&mut s, "document.compareWithFile", json!({ "path": path }));
    assert_eq!(same["same"], true, "a document just saved equals its file: {same}");

    let (mut s, saved) = edited_document(&path);
    let before = s.font().unwrap() as *const Font;
    let diff = run(&mut s, "document.compareWithFile", json!({ "path": path }));
    assert_eq!(diff["same"], false);
    assert_eq!(diff["summary"]["glyphs"], 1, "{diff}");
    assert_eq!(diff["summary"]["info"], 1, "{diff}");
    assert_eq!(diff["summary"]["kerning"], 1, "{diff}");
    let glyph = diff["changes"].as_array().unwrap().iter().find(|c| c["part"] == "glyphs").unwrap();
    assert_eq!(glyph["glyph"], "A");
    assert_eq!(glyph["a"], json!(saved + 40.0), "the document is A: {glyph}");
    assert_eq!(glyph["b"], json!(saved), "the file is B: {glyph}");
    assert!(std::ptr::eq(before, s.font().unwrap()), "comparing changes nothing");

    let only = run(&mut s, "document.compareWithFile", json!({ "path": path, "parts": ["kerning"] }));
    assert_eq!(only["changes"].as_array().unwrap().len(), 1, "{only}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn merging_two_of_three_changes_is_one_undo_step() {
    let d = dir("merge");
    let path = d.join("sample.glyphcraft");
    let (mut s, saved) = edited_document(&path);
    let diff = run(&mut s, "document.compareWithFile", json!({ "path": path }));
    let take = [id_of(&diff, "glyphs"), id_of(&diff, "kerning")];
    let n = steps(&s);

    let out = run(&mut s, "document.mergeFromFile", json!({ "path": path, "take": take }));
    assert_eq!(out["applied"], json!(take));
    assert_eq!(steps(&s), n + 1, "the merge is one undo step");
    assert_eq!(width(&s, "A"), saved, "A has the file's width");
    assert_eq!(kern_av(&s), None, "the pair the file lacks is gone");
    assert_eq!(s.font().unwrap().family_name, "Sample Two", "the change not taken stays");
    let rest = run(&mut s, "document.compareWithFile", json!({ "path": path }));
    assert_eq!(rest["changes"].as_array().unwrap().len(), 1, "only the family name differs: {rest}");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(width(&s, "A"), saved + 40.0);
    assert_eq!(kern_av(&s), Some(-40.0));

    run(&mut s, "document.mergeFromFile", json!({ "path": path, "take": "all" }));
    let none = run(&mut s, "document.compareWithFile", json!({ "path": path }));
    assert_eq!(none["same"], true, "taking all makes the document equal its file: {none}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_merged_rename_is_followed_by_the_text_tabs() {
    let d = dir("rename");
    let path = d.join("sample.glyphcraft");
    let mut s = Session::new();
    s.add_document(Font::new("Sample"), None).unwrap();
    // The comparison pairs a renamed glyph by its outline.
    let triangle = json!([{"x": 0, "y": 0, "type": "line"}, {"x": 90, "y": 0, "type": "line"}, {"x": 0, "y": 70, "type": "line"}]);
    run(&mut s, "path.addPath", json!({ "glyph": "A", "nodes": triangle }));
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let mut other = Session::new();
    run(&mut other, "file.open", json!({ "path": path }));
    run(&mut other, "glyph.rename", json!({ "glyph": "A", "newName": "A.file" }));
    run(&mut other, "file.save", json!({}));

    run(&mut s, "editView.setText", json!({ "text": "AB" }));
    let items = |s: &mut Session| run(s, "editView.getText", json!({}))["items"].clone();
    run(&mut s, "document.mergeFromFile", json!({ "path": path, "take": "all" }));
    assert!(s.font().unwrap().glyph("A").is_none());
    assert_eq!(items(&mut s), json!(["A.file", "B"]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(items(&mut s), json!(["A", "B"]));
    let _ = std::fs::remove_dir_all(&d);
}

/// A locked glyph is known again under the name the file gives it: with a new master among the changes the merge is
/// refused rather than the glyph redrawn, and a merge that only renames it leaves it locked.
#[test]
fn a_locked_glyph_the_file_renames_is_not_redrawn_or_unlocked() {
    let d = dir("locked-rename");
    let path = d.join("sample.glyphcraft");
    let mut s = Session::new();
    s.add_document(Font::new("Sample"), None).unwrap();
    let triangle = json!([{"x": 0, "y": 0, "type": "line"}, {"x": 90, "y": 0, "type": "line"}, {"x": 0, "y": 70, "type": "line"}]);
    run(&mut s, "path.addPath", json!({ "glyph": "A", "nodes": triangle }));
    run(&mut s, "file.saveAs", json!({ "path": path }));
    run(&mut s, "glyph.toggleLocked", json!({ "glyphs": ["A"], "locked": true }));
    let mut other = Session::new();
    run(&mut other, "file.open", json!({ "path": path }));
    run(&mut other, "glyph.rename", json!({ "glyph": "A", "newName": "A.file" }));
    run(&mut other, "file.save", json!({}));
    let before = Arc::clone(&s.doc().unwrap().font);
    let r = run(&mut s, "document.mergeFromFile", json!({ "path": path, "take": "all" }));
    assert!(s.font().unwrap().glyph("A.file").unwrap().info.locked, "{r}");
    assert!(r["warnings"].to_string().contains("`A.file` stays locked"), "{r}");
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));

    run(&mut other, "spacing.setWidth", json!({ "glyphs": ["A.file"], "value": 910 }));
    run(&mut other, "font.axes.add", json!({ "name": "Weight", "tag": "wght", "value": 0 }));
    run(&mut other, "font.master.add", json!({ "name": "Bold" }));
    run(&mut other, "font.master.setAxisLocation", json!({ "masters": [0], "location": [400] }));
    run(&mut other, "font.master.setAxisLocation", json!({ "masters": [1], "location": [700] }));
    run(&mut other, "file.save", json!({}));
    let e = s.execute("document.mergeFromFile", &json!({ "path": path, "take": "all" })).unwrap_err().to_string();
    assert!(e.contains("glyph `A` is locked"), "{e}");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
    let _ = std::fs::remove_dir_all(&d);
}

/// A document with the glyph `A`, the composite `B` of it and the pair A–V of -40, and the file at the path, where `A` is
/// `A.file`, 910 wide, and has the pair with the value `kern`.
fn renamed_in_the_file(name: &str, kern: f64) -> (PathBuf, PathBuf, Session) {
    let d = dir(name);
    let path = d.join("sample.glyphcraft");
    let mut s = Session::new();
    s.add_document(Font::new("Sample"), None).unwrap();
    let triangle = json!([{"x": 0, "y": 0, "type": "line"}, {"x": 90, "y": 0, "type": "line"}, {"x": 0, "y": 70, "type": "line"}]);
    run(&mut s, "path.addPath", json!({ "glyph": "A", "nodes": triangle }));
    s.edit("a composite and a pair", |f| {
        f.glyph_mut("B")?.layers[0].shapes.push(Shape::Component(Component::new("A", 40.0, 0.0)));
        Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "V", -40.0);
        Ok(())
    })
    .unwrap();
    assert_ne!(width(&s, "A"), 910.0);
    run(&mut s, "file.saveAs", json!({ "path": path }));
    let mut other = Session::new();
    run(&mut other, "file.open", json!({ "path": path }));
    run(&mut other, "glyph.rename", json!({ "glyph": "A", "newName": "A.file" }));
    run(&mut other, "spacing.setWidth", json!({ "glyphs": ["A.file"], "value": 910 }));
    other
        .edit("kern", |f| {
            Arc::make_mut(&mut f.kerning).ltr.set("m01", "A.file", "V", kern);
            Ok(())
        })
        .unwrap();
    run(&mut other, "file.save", json!({}));
    (d, path, s)
}

/// `take` from the file at `path`, compared with the options `chosen`.
fn merge(s: &mut Session, path: &std::path::Path, take: Value, chosen: &Value) -> Value {
    let mut params = json!({ "path": path, "take": take });
    params.as_object_mut().unwrap().extend(chosen.as_object().unwrap().clone());
    run(s, "document.mergeFromFile", params)
}

/// The glyphs that the components of `glyph` use.
fn parts(s: &Session, glyph: &str) -> Vec<String> {
    let component = |shape: &Shape| if let Shape::Component(c) = shape { Some(c.glyph.clone()) } else { None };
    s.font().unwrap().glyph(glyph).unwrap().layers[0].shapes.iter().filter_map(component).collect()
}

/// The values of the pairs of `A` and of `A.file` with `V`.
fn pairs_with_v(s: &Session) -> [Option<f64>; 2] {
    ["A", "A.file"].map(|first| s.font().unwrap().kerning.ltr.get("m01", first, "V"))
}

/// A glyph the file renames and widens takes its kerning and its composite along, also where the changes of those are not
/// compared. A locked one gets the name and keeps its width.
#[test]
fn a_merged_rename_leaves_nothing_under_the_old_name() {
    for (i, chosen) in [json!({}), json!({ "parts": ["glyphs"] }), json!({ "glyphs": ["A.file"] })].into_iter().enumerate() {
        for locked in [true, false] {
            let (d, path, mut s) = renamed_in_the_file(&format!("renamed-base-{i}-{locked}"), -40.0);
            let before = width(&s, "A");
            if locked {
                run(&mut s, "glyph.toggleLocked", json!({ "glyphs": ["A"], "locked": true }));
            }
            let r = merge(&mut s, &path, json!("all"), &chosen);
            let font = s.font().unwrap();
            assert!(font.glyph("A").is_none(), "{chosen} {r}");
            assert_eq!(font.glyph("A.file").unwrap().info.locked, locked, "{chosen} {r}");
            assert_eq!(width(&s, "A.file"), if locked { before } else { 910.0 }, "{chosen} {r}");
            assert_eq!(parts(&s, "B"), ["A.file"], "{chosen}, locked: {locked}");
            assert_eq!(pairs_with_v(&s), [None, Some(-40.0)], "{chosen}, locked: {locked}");
            let skipped = if locked { json!([{ "glyph": "A.file", "reason": "the glyph is locked" }]) } else { Value::Null };
            assert_eq!(r["skipped"], skipped, "{chosen}");
            let _ = std::fs::remove_dir_all(&d);
        }
    }
}

/// Changes that use the file's name of a glyph mean the glyph of the document when its rename is not taken: not compared, or
/// left out of the changes chosen.
#[test]
fn a_rename_that_is_not_taken_leaves_the_kerning_and_the_composites_with_the_glyph() {
    for (i, chosen) in [json!({ "parts": ["kerning"] }), json!({ "glyphs": ["B"] }), json!({})].into_iter().enumerate() {
        let (d, path, mut s) = renamed_in_the_file(&format!("rename-left-out-{i}"), -45.0);
        let mut asked = json!({ "path": path });
        asked.as_object_mut().unwrap().extend(chosen.as_object().unwrap().clone());
        let listed = run(&mut s, "document.compareWithFile", asked);
        let changes = listed["changes"].as_array().unwrap();
        let take: Vec<Value> = changes.iter().filter(|c| c["kind"] != "renamed").map(|c| c["id"].clone()).collect();
        assert_eq!(changes.len() - take.len(), usize::from(i == 2), "{chosen} {listed}");
        merge(&mut s, &path, json!(take), &chosen);
        assert!(s.font().unwrap().glyph("A.file").is_none(), "{chosen}");
        assert_eq!(parts(&s, "B"), ["A"], "{chosen}");
        assert_eq!(pairs_with_v(&s), [Some(-45.0), None], "{chosen}");
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// A pair the document has for the new name without such a glyph gives way to the pair of the glyph that gets the name,
/// whatever value the file has: its kerning is not taken.
#[test]
fn the_pair_of_a_renamed_glyph_wins_over_one_left_for_its_new_name() {
    for (i, kern) in [-40.0, -10.0].into_iter().enumerate() {
        let (d, path, mut s) = renamed_in_the_file(&format!("left-over-pair-{i}"), kern);
        s.edit("a pair without a glyph", |f| {
            Arc::make_mut(&mut f.kerning).ltr.set("m01", "A.file", "V", -10.0);
            Ok(())
        })
        .unwrap();
        merge(&mut s, &path, json!("all"), &json!({ "parts": ["glyphs"] }));
        assert_eq!(pairs_with_v(&s), [None, Some(-40.0)], "{kern} in the file");
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// A pair left for the file's name of a glyph with the very value the file has is no change; the glyph, whose rename is not
/// taken, keeps its pair all the same.
#[test]
fn a_left_over_pair_like_the_files_does_not_cost_the_glyph_its_own() {
    let (d, path, mut s) = renamed_in_the_file("left-over-alike", -40.0);
    s.edit("a pair without a glyph", |f| {
        Arc::make_mut(&mut f.kerning).ltr.set("m01", "A.file", "V", -40.0);
        Ok(())
    })
    .unwrap();
    merge(&mut s, &path, json!("all"), &json!({ "parts": ["kerning"] }));
    assert_eq!(pairs_with_v(&s), [Some(-40.0), Some(-40.0)]);
    let _ = std::fs::remove_dir_all(&d);
}

/// A locked composite stays as it is when the file renames its base, and goes on using it; what else the file did to the
/// composite is left out.
#[test]
fn a_locked_composite_keeps_its_base_when_a_merge_renames_it() {
    for moved in [false, true] {
        let d = dir(if moved { "locked-composite-moved" } else { "locked-composite" });
        let path = d.join("sample.glyphcraft");
        let mut s = Session::new();
        s.add_document(Font::new("Sample"), None).unwrap();
        let triangle = json!([{"x": 0, "y": 0, "type": "line"}, {"x": 90, "y": 0, "type": "line"}, {"x": 0, "y": 70, "type": "line"}]);
        run(&mut s, "path.addPath", json!({ "glyph": "A", "nodes": triangle }));
        s.edit("a composite", |f| {
            f.glyph_mut("B")?.layers[0].shapes.push(Shape::Component(Component::new("A", 40.0, 0.0)));
            Ok(())
        })
        .unwrap();
        run(&mut s, "glyph.toggleLocked", json!({ "glyphs": ["B"], "locked": true }));
        run(&mut s, "file.saveAs", json!({ "path": path }));
        let mut other = Session::new();
        run(&mut other, "file.open", json!({ "path": path }));
        run(&mut other, "glyph.rename", json!({ "glyph": "A", "newName": "A.file" }));
        if moved {
            run(&mut other, "glyph.toggleLocked", json!({ "glyphs": ["B"], "locked": false }));
            other
                .edit("moved", |f| {
                    f.glyph_mut("B")?.layers[0].shapes = vec![Shape::Component(Component::new("A.file", 70.0, 0.0))];
                    Ok(())
                })
                .unwrap();
        }
        run(&mut other, "file.save", json!({}));

        let mut wanted = Glyph::clone(s.font().unwrap().glyph("B").unwrap());
        for shape in &mut wanted.layers[0].shapes {
            if let Shape::Component(c) = shape {
                c.glyph = "A.file".into();
            }
        }
        let r = run(&mut s, "document.mergeFromFile", json!({ "path": path, "take": "all" }));
        assert!(s.font().unwrap().glyph("A").is_none(), "{r}");
        assert_eq!(**s.font().unwrap().glyph("B").unwrap(), wanted, "moved in the file: {moved}, {r}");
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[test]
fn a_stale_change_id_refuses_the_merge_and_changes_nothing() {
    let d = dir("stale");
    let path = d.join("sample.glyphcraft");
    let (mut s, _) = edited_document(&path);
    let diff = run(&mut s, "document.compareWithFile", json!({ "path": path }));
    let glyph = id_of(&diff, "glyphs");
    let info = id_of(&diff, "info");
    // The family name changes again after the comparison, so its change has another id now.
    s.edit("rename again", |f| {
        f.family_name = "Sample Three".into();
        Ok(())
    })
    .unwrap();
    let n = steps(&s);
    let before = s.font().unwrap() as *const Font;

    let err = s.execute("document.mergeFromFile", &json!({ "path": path, "take": [glyph, info] })).unwrap_err().to_string();
    assert!(err.contains(&info), "{err}");
    assert_eq!(steps(&s), n, "no undo step");
    assert!(std::ptr::eq(before, s.font().unwrap()), "the document is unchanged");
    assert!(s.execute("document.mergeFromFile", &json!({ "path": path })).is_err(), "take is required");
    let _ = std::fs::remove_dir_all(&d);
}
