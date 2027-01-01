//! Changes another program makes to an open document's files (`file.reviewExternalChanges`,
//! `io.watchSourceOnDisk`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::external_changes::{Seen, changed_on_disk, looks};
use glyphcraft_engine::model::Layer;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A new font saved as a package (one file per glyph) in a fresh folder, then opened in a
/// session of its own.
fn saved(name: &str) -> (PathBuf, PathBuf, Session) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-external-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Test.glyphspackage");
    let mut first = Session::new();
    run(&mut first, "file.new", json!({}));
    run(&mut first, "file.saveAs", json!({ "path": path }));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    (dir, path, s)
}

fn parts(r: &Value) -> u64 {
    r["parts"].as_array().unwrap().len() as u64
}

/// Another program opens the file, runs `steps` and saves.
fn other_program(path: &Path, steps: &[(&str, Value)]) {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    for (id, p) in steps {
        run(&mut s, id, p.clone());
    }
    run(&mut s, "file.save", json!({}));
}

fn width(s: &Session, name: &str) -> f64 {
    s.font().unwrap().glyphs.get(name).unwrap().layers.first().unwrap().width
}

fn listed(r: &Value) -> Vec<&str> {
    r["glyphs"].as_array().unwrap().iter().map(|g| g["glyph"].as_str().unwrap()).collect()
}

fn entry<'a>(r: &'a Value, glyph: &str) -> &'a Value {
    r["glyphs"].as_array().unwrap().iter().find(|g| g["glyph"] == glyph).unwrap()
}

#[test]
fn a_glyph_file_changed_on_disk_is_listed_and_one_item_is_taken_as_one_undo_step() {
    let (dir, path, mut s) = saved("accept");
    let (a, b) = (width(&s, "A"), width(&s, "B"));
    assert!(changed_on_disk(&s).is_empty());
    other_program(&path, &[("spacing.setWidth", json!({ "glyphs": ["A", "B"], "value": 1234 })), ("glyph.newGlyph", json!({ "name": "A.alt" }))]);
    assert_eq!(changed_on_disk(&s).len(), 1, "the stamps notice the change");

    let r = run(&mut s, "file.reviewExternalChanges", json!({}));
    assert_eq!(r["changed"], true);
    let mut names = listed(&r);
    names.sort_unstable();
    assert_eq!(names, ["A", "A.alt", "B"]);
    assert_eq!(entry(&r, "A.alt")["change"], "added");
    let layer = &entry(&r, "A")["layers"][0];
    assert_eq!(layer["change"], "changed");
    assert_eq!(layer["name"], "Regular");
    assert_eq!(width(&s, "A"), a, "a review without accept changes nothing");

    let undo = s.doc().unwrap().history.undo.len();
    let r = run(&mut s, "file.reviewExternalChanges", json!({ "accept": [{ "glyph": "A", "layer": layer["layer"] }] }));
    assert_eq!((r["accepted"].as_u64(), r["rejected"].as_u64(), r["saveNeedsForce"].as_bool()), (Some(1), Some(2 + parts(&r)), Some(true)));
    assert_eq!(width(&s, "A"), 1234.0);
    assert_eq!(width(&s, "B"), b, "the rejected change is not taken");
    assert!(s.font().unwrap().glyphs.get("A.alt").is_none());
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1, "one undo step");

    // Saving now would overwrite what the other program wrote to B and A.alt.
    let err = s.execute("file.save", &json!({})).unwrap_err().to_string();
    assert!(err.contains("changed on disk"), "{err}");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(width(&s, "A"), a);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_documents_own_edits_are_not_listed_and_survive_taking_every_change() {
    let (dir, path, mut s) = saved("own");
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["Z"], "value": 777 }));
    other_program(&path, &[("spacing.setWidth", json!({ "glyphs": ["A"], "value": 1234 }))]);

    let r = run(&mut s, "file.reviewExternalChanges", json!({}));
    assert_eq!(listed(&r), ["A"]);
    assert_eq!((r["modified"].as_bool(), entry(&r, "A")["conflict"].as_bool()), (Some(true), Some(false)));

    let r = run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
    assert_eq!((r["rejected"].as_u64(), r["saveNeedsForce"].as_bool()), (Some(0), Some(false)));
    assert_eq!((width(&s, "A"), width(&s, "Z")), (1234.0, 777.0));
    assert!(s.doc().unwrap().modified(), "the document's own edit is still unsaved");
    assert!(changed_on_disk(&s).is_empty());

    // Nothing on disk is left out, so saving writes both without asking.
    run(&mut s, "file.save", json!({}));
    let mut again = Session::new();
    run(&mut again, "file.open", json!({ "path": path }));
    assert_eq!((width(&again, "A"), width(&again, "Z")), (1234.0, 777.0));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The document has a sequence of its own for a glyph the file lost. A new glyph with that name would take it over.
#[test]
fn a_glyph_removed_on_disk_takes_the_documents_sequences_for_it_along() {
    let (dir, path, mut s) = saved("forget");
    for (selector, glyph) in [("FE00", "B"), ("FE01", "Z")] {
        run(&mut s, "font.variationSequences.add", json!({ "base": "0041", "selector": selector, "glyph": glyph }));
    }
    other_program(&path, &[("glyph.removeGlyph", json!({ "glyphs": ["B"] }))]);
    run(&mut s, "file.reviewExternalChanges", json!({ "accept": [{ "glyph": "B" }] }));
    let font = s.font().unwrap();
    assert!(font.glyph("B").is_none());
    let left: Vec<&str> = font.info.variation_sequences.iter().map(|v| v.glyph.as_str()).collect();
    assert_eq!(left, ["Z"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The file puts Y into the group N, whose pair with A comes before the one Y has with the group of A. The document has only
/// another pair of its own.
#[test]
fn taking_every_change_adds_no_kerning_of_its_own() {
    let (dir, path, _) = saved("groups");
    let pair = |left: &str, right: &str, value: i32| ("kerning.setPair", json!({ "left": left, "right": right, "value": value }));
    let start = [
        ("kerning.setRightGroup", json!({ "glyphs": ["A"], "group": "A" })),
        ("kerning.setLeftGroup", json!({ "glyphs": ["C"], "group": "N" })),
        ("kerning.setLeftGroup", json!({ "glyphs": ["Y"], "group": "O" })),
        pair("A", "@N", -70),
        pair("@A", "Y", -30),
        pair("B", "T", -5),
    ];
    other_program(&path, &start);
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let (id, own) = pair("B", "T", -9);
    run(&mut s, id, own);
    let before = s.font().unwrap().kerning.clone();
    let exception = ("kerning.removePair", json!({ "left": "A", "right": "Y" }));
    other_program(&path, &[("kerning.setLeftGroup", json!({ "glyphs": ["Y"], "group": "N" })), exception]);

    let r = run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
    assert_eq!(r["rejected"].as_u64(), Some(0), "{r}");
    let font = s.font().unwrap();
    assert_eq!(font.glyph("Y").unwrap().kern_groups.left.as_deref(), Some("N"));
    assert_eq!(font.kerning, before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_glyph_both_sides_changed_is_marked_and_rejecting_all_keeps_the_document() {
    let (dir, path, mut s) = saved("conflict");
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["B"], "value": 777 }));
    other_program(&path, &[("spacing.setWidth", json!({ "glyphs": ["B"], "value": 1234 }))]);

    let r = run(&mut s, "file.reviewExternalChanges", json!({ "accept": "none" }));
    assert_eq!(listed(&r), ["B"]);
    assert_eq!(entry(&r, "B")["conflict"], true);
    assert_eq!((r["accepted"].as_u64(), r["rejected"].as_u64(), r["saveNeedsForce"].as_bool()), (Some(0), Some(1 + parts(&r)), Some(true)));
    assert_eq!(width(&s, "B"), 777.0);
    assert!(s.execute("file.save", &json!({})).is_err(), "saving after a refusal asks first");
    run(&mut s, "file.save", json!({ "force": true }));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A locked glyph keeps the document's drawing, as if its change had been refused.
#[test]
fn taking_every_change_leaves_a_locked_glyph_as_it_is_and_lists_it() {
    let (dir, path, mut s) = saved("locked");
    let a = width(&s, "A");
    run(&mut s, "glyph.toggleLocked", json!({ "glyphs": ["A"], "locked": true }));
    other_program(&path, &[("spacing.setWidth", json!({ "glyphs": ["A", "B"], "value": 1234 }))]);

    let r = run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
    assert_eq!((width(&s, "A"), width(&s, "B")), (a, 1234.0));
    assert_eq!(r["skipped"], json!([{ "glyph": "A", "reason": "the glyph is locked" }]));
    assert!(r["rejected"].as_u64().unwrap() >= 1, "{r}");
    assert_eq!(r["saveNeedsForce"], true, "a save would overwrite the file's A");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A locked glyph takes what the file changed beside its drawing, and stays locked.
#[test]
fn a_lock_set_here_outlasts_the_attributes_of_the_file() {
    let (dir, path, mut s) = saved("lock-stays");
    run(&mut s, "glyph.toggleLocked", json!({ "glyphs": ["A"], "locked": true }));
    other_program(&path, &[("kerning.setLeftGroup", json!({ "glyphs": ["A"], "group": "N" }))]);

    let r = run(&mut s, "file.reviewExternalChanges", json!({ "accept": [{ "glyph": "A", "attributes": true }] }));
    let a = s.font().unwrap().glyph("A").unwrap().clone();
    assert_eq!((a.kern_groups.left.as_deref(), a.info.locked), (Some("N"), true), "{r}");
    assert!(r["warnings"].to_string().contains("`A` stays locked"), "{r}");
    assert_eq!(r["skipped"], json!([]), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_only_touched_lists_nothing_and_saves_without_asking() {
    let (dir, path, mut s) = saved("touched");
    let info = std::fs::read_dir(&path).unwrap().flatten().map(|e| e.path()).find(|p| p.is_file()).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
    std::fs::File::options().write(true).open(&info).unwrap().set_modified(later).unwrap();
    assert_eq!(changed_on_disk(&s).len(), 1);

    let r = run(&mut s, "file.reviewExternalChanges", json!({}));
    assert_eq!((r["changed"].as_bool(), r["saveNeedsForce"].as_bool()), (Some(false), Some(false)));
    assert!(changed_on_disk(&s).is_empty(), "the review refreshed the stamp");
    run(&mut s, "file.save", json!({}));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The starting font with `masters` masters (`m01`, `m02`), in a document of its own.
fn untitled(masters: usize) -> Session {
    let mut font = Session::with_document().font().unwrap().clone();
    if masters == 2 {
        let mut second = font.masters.first().unwrap().clone();
        second.id = "m02".into();
        second.name = "Heavy".into();
        std::sync::Arc::make_mut(&mut font.masters).push(second);
        for name in font.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
            font.glyph_mut(&name).unwrap().layers.push(Layer::new("m02", 700.0));
        }
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn empty_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-external-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Nothing on disk is another program's, and a save asks nothing.
fn assert_all_ours(s: &mut Session, what: &str) {
    assert!(changed_on_disk(s).is_empty(), "{what}");
    let modified = s.doc().unwrap().modified();
    let r = run(s, "file.reviewExternalChanges", json!({}));
    assert_eq!((&r["glyphs"], &r["parts"]), (&json!([]), &json!([])), "{what}: {r}");
    assert_eq!((&r["changed"], &r["saveNeedsForce"]), (&json!(false), &json!(false)), "{what}: {r}");
    assert_eq!(s.doc().unwrap().modified(), modified, "{what}: a review leaves the document as saved as it was");
}

/// The formats a document is saved in, with the number of masters each is tried with.
const FILES: [(&str, usize); 6] =
    [("Test.glyphcraft", 2), ("Test.glyphs", 2), ("Test.glyphspackage", 2), ("Test.ufo", 1), ("Test.ufoz", 1), ("Test.designspace", 2)];

#[test]
fn what_a_save_here_wrote_is_not_another_programs_change() {
    for (file, masters) in FILES {
        for save in ["save", "saveAs", "saveAs over another font", "layer"] {
            if save == "layer" && !(file.contains(".ufo") || file.ends_with(".designspace")) {
                continue;
            }
            let what = format!("{file}, {save}");
            let dir = empty_dir("ours");
            let first = dir.join(file);
            run(&mut untitled(masters), "file.saveAs", json!({ "path": first }));
            let mut s = Session::new();
            run(&mut s, "file.open", json!({ "path": first }));
            run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 777 }));
            let last = if masters == 2 { "m02" } else { "m01" };
            run(&mut s, "spacing.setWidth", json!({ "glyphs": ["B"], "layer": last, "value": 555 }));
            let path = if save.starts_with("saveAs") { dir.join("copies").join(file) } else { first.clone() };
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            match save {
                "save" => run(&mut s, "file.save", json!({})),
                "layer" => run(&mut s, "file.save", json!({ "layer": "drafts" })),
                "saveAs" => run(&mut s, "file.saveAs", json!({ "path": path })),
                _ => {
                    run(&mut untitled(masters), "file.saveAs", json!({ "path": path }));
                    if file.ends_with(".ufo") {
                        std::fs::create_dir_all(path.join("data")).unwrap();
                        std::fs::write(path.join("data/org.example.note"), "of the font that was there").unwrap();
                    }
                    run(&mut s, "file.saveAs", json!({ "path": path, "force": "path" }))
                }
            };
            assert_eq!(s.doc().unwrap().modified(), save == "layer", "{what}");
            assert_all_ours(&mut s, &what);
            assert_all_ours(&mut s, &format!("{what}, again"));

            // Another program changes a glyph this save wrote too, and one it did not.
            other_program(
                &path,
                &[
                    ("spacing.setWidth", json!({ "glyphs": ["A"], "value": 1234 })),
                    ("spacing.setWidth", json!({ "glyphs": ["C"], "layer": last, "value": 1235 })),
                ],
            );
            assert_eq!(changed_on_disk(&s).len(), 1, "{what}");
            let r = run(&mut s, "file.reviewExternalChanges", json!({}));
            assert_eq!((listed(&r), &r["saveNeedsForce"]), (vec!["A", "C"], &json!(true)), "{what}: {r}");
            for (glyph, layer) in [("A", "m01"), ("C", last)] {
                let e = entry(&r, glyph);
                let layers: Vec<&str> = e["layers"].as_array().unwrap().iter().map(|l| l["layer"].as_str().unwrap()).collect();
                assert_eq!((layers, &e["attributes"]), (vec![layer], &json!(false)), "{what}: {e}");
                // Only a save of another layer leaves the document's own edit of A unsaved.
                assert_eq!(e["conflict"], json!(save == "layer" && glyph == "A"), "{what}: {e}");
            }
            assert!(s.execute("file.save", &json!({})).is_err(), "{what}: a save asks before it writes over them");

            run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
            assert_eq!(width(&s, "A"), 1234.0, "{what}");
            // The other program's work is in the file already; an edit of B may still wait for a save.
            assert_eq!(s.doc().unwrap().modified(), save == "layer", "{what}");
            assert_all_ours(&mut s, &format!("{what}, after taking the changes"));
            run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 888 }));
            run(&mut s, "file.save", json!({}));
            assert_all_ours(&mut s, &format!("{what}, after the next save"));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// A forced save writes over what another program changed in the document's files. A file it added stays there, and a
/// review still lists it.
#[test]
fn a_file_another_program_added_before_a_forced_save_is_still_listed() {
    for (file, masters) in [("Test.ufo", 1), ("Test.designspace", 2)] {
        let dir = empty_dir("added");
        let path = dir.join(file);
        run(&mut untitled(masters), "file.saveAs", json!({ "path": path }));
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": path }));
        other_program(&path, &[("spacing.setWidth", json!({ "glyphs": ["B"], "value": 1234 }))]);
        let ufo = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "ufo")).unwrap();
        std::fs::create_dir_all(ufo.join("data")).unwrap();
        std::fs::write(ufo.join("data/org.example.note"), "added").unwrap();

        let b = width(&s, "B");
        run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A"], "value": 777 }));
        assert!(s.execute("file.save", &json!({})).is_err(), "{file}");
        run(&mut s, "file.save", json!({ "force": true }));
        let r = run(&mut s, "file.reviewExternalChanges", json!({}));
        assert_eq!((&r["glyphs"], &r["parts"]), (&json!([]), &json!([{ "part": "other", "conflict": false }])), "{file}: {r}");

        run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
        assert!(s.font().unwrap().files.0.keys().any(|k| k.ends_with("data/org.example.note")), "{file}");
        assert_eq!((width(&s, "A"), width(&s, "B")), (777.0, b), "{file}");
        assert_all_ours(&mut s, file);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_glyph_the_file_no_longer_has_leaves_the_text_tabs() {
    let (dir, path, mut s) = saved("tabs");
    run(&mut s, "editView.setText", json!({ "text": "ABA" }));
    other_program(&path, &[("glyph.removeGlyph", json!({ "glyphs": ["B"] }))]);
    run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
    assert!(s.font().unwrap().glyph("B").is_none());
    assert_eq!(run(&mut s, "editView.getText", json!({}))["items"], json!(["A", "A"]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bitmap_strikes_another_program_added_are_listed_and_taken() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-external-strikes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Test.glyphcraft");
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    run(&mut s, "file.saveAs", json!({ "path": path }));
    other_program(&path, &[("bitmap.setStrikes", json!({ "add": [{ "ppem": 12 }], "rasterize": false }))]);

    let r = run(&mut s, "file.reviewExternalChanges", json!({}));
    assert!(r["parts"].as_array().unwrap().contains(&json!({ "part": "bitmapStrikes", "conflict": false })), "{r}");
    run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
    assert_eq!(s.font().unwrap().bitmap_strikes.len(), 1);
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().bitmap_strikes.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a look at the files of the only document sees.
fn look(s: &Session) -> Seen {
    let looks = looks(s);
    assert_eq!(looks.len(), 1);
    looks[0].look(Duration::ZERO)
}

/// The files directly in `dir`.
fn files_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect()
}

/// The newest date in the files is `apart` later than it was.
fn touch(file: &Path, apart: Duration) {
    let newest = std::fs::metadata(file).unwrap().modified().unwrap();
    std::fs::File::options().write(true).open(file).unwrap().set_modified(newest + apart).unwrap();
}

/// One file of hundreds changes, and a look sees it. What a save here writes is no change, not even to a look that
/// began before the save.
#[test]
fn a_look_tells_another_programs_change_from_our_own_save() {
    let dir = empty_dir("look");
    let path = dir.join("Many.ufo");
    let mut font = Session::with_document().font().unwrap().clone();
    for n in 0..400 {
        font.add_glyph(&format!("letter{n}"), Vec::new(), 500.0).unwrap();
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    assert!(looks(&s).is_empty(), "there is no file yet");
    run(&mut s, "file.saveAs", json!({ "path": path }));
    assert_eq!(look(&s), Seen::Same);

    let before = looks(&s);
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["letter7"], "value": 12345 }));
    run(&mut s, "file.save", json!({}));
    assert_eq!(look(&s), Seen::Same);
    if let Seen::Changed(state) = before[0].look(Duration::ZERO) {
        assert!(!state.applies(&s), "the save came after the look began");
    }

    let glif = files_in(&path.join("glyphs")).into_iter().find(|p| p.to_string_lossy().contains("letter300")).unwrap();
    let text = std::fs::read_to_string(&glif).unwrap();
    std::fs::write(&glif, text.replace("500", "1500")).unwrap();
    let Seen::Changed(state) = look(&s) else { panic!("one of its files changed") };
    assert!(state.applies(&s) && state.file == path);
    assert!(matches!(look(&s), Seen::Changed(again) if again.same_state(&state)));
    run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
    assert_eq!(width(&s, "letter300"), 1500.0);
    assert!(!state.applies(&s), "the document has it now");
    assert_eq!(look(&s), Seen::Same);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A network folder that is gone, or fails halfway, and files that are being written say nothing.
#[test]
fn a_look_that_cannot_see_everything_says_nothing() {
    let (dir, path, s) = saved("look-gone");
    let away = dir.join("away");
    std::fs::rename(&path, &away).unwrap();
    assert_eq!(look(&s), Seen::Unknown, "the folder is gone");
    std::fs::rename(&away, &path).unwrap();
    assert_eq!(look(&s), Seen::Same, "and back");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let glyphs = path.join("glyphs");
        let mode = |mode| std::fs::set_permissions(&glyphs, std::fs::Permissions::from_mode(mode)).unwrap();
        // The names can be read, the files cannot be looked at.
        mode(0o444);
        // Root sees them all the same.
        if std::fs::metadata(glyphs.join("A_.glyph")).is_err() {
            assert_eq!(look(&s), Seen::Unknown, "a part of it cannot be looked at");
        }
        mode(0o755);
        assert_eq!(look(&s), Seen::Same);
    }

    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut text = String::new();
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                text.push('x');
                std::fs::write(path.join("being written"), &text).unwrap();
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        while !path.join("being written").exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let seen = looks(&s)[0].look(Duration::from_millis(500));
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(seen, Seen::Unknown, "another program is writing");
    });
    assert!(matches!(look(&s), Seen::Changed(_)), "it is done");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A drive can write down the date of our own save late, or rounded.
#[test]
fn a_date_a_moment_later_is_no_change() {
    let dir = empty_dir("look-date");
    let path = dir.join("Test.glyphcraft");
    let mut s = untitled(1);
    run(&mut s, "file.saveAs", json!({ "path": path }));
    touch(&path, Duration::from_millis(1500));
    assert_eq!(look(&s), Seen::Same);
    touch(&path, Duration::from_secs(30));
    assert!(matches!(look(&s), Seen::Changed(_)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each edit gives its glyphs a date. Neither that nor the file's own changes are work of the person: after Reload and after
/// Revert Glyph the font is as its file. Another unsaved change stays one.
#[test]
fn a_font_taken_back_to_its_file_counts_as_saved_unless_something_else_was_changed() {
    let (dir, path, mut s) = saved("as-saved");
    s.set_clock(Some(std::sync::Arc::new(|| Some(1_798_700_000))));
    let wide = |glyph: &str, width: f64| json!({ "glyphs": [glyph], "value": width });
    run(&mut s, "spacing.setWidth", wide("A", 700.0));
    run(&mut s, "file.revertGlyph", json!({ "glyphs": ["A"] }));
    assert!(!s.doc().unwrap().modified());

    run(&mut s, "spacing.setWidth", wide("A", 700.0));
    run(&mut s, "spacing.setWidth", wide("B", 710.0));
    run(&mut s, "file.revertGlyph", json!({ "glyphs": ["A"] }));
    assert!(s.doc().unwrap().modified(), "B is not saved");
    assert_eq!(width(&s, "B"), 710.0);

    // What the window does for Reload.
    other_program(&path, &[("spacing.setWidth", wide("A", 820.0))]);
    let steps = json!([{ "command": "file.revertToSaved" }, { "command": "file.reviewExternalChanges", "params": { "accept": "all" } }]);
    run(&mut s, "command.batch", json!({ "label": "Reload", "steps": steps }));
    assert!(!s.doc().unwrap().modified());
    assert_eq!(width(&s, "A"), 820.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(width(&s, "B"), 710.0, "one step brings the unsaved change back");
    assert!(s.doc().unwrap().modified());
    std::fs::remove_dir_all(dir).unwrap();
}
