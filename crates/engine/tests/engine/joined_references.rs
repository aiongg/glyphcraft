//! TrueType instructions name zones and stems by their place in the lists of the main master. Where a document takes a part of a file
//! whose lists are others (`document.mergeFromFile`, `file.reviewExternalChanges`), each goes on naming what it named, whichever side
//! it is from; where the result does not have that, it is set to Auto and the reply says so. The two sides can also mean different ones by the
//! same number: a merge of everything brings the file's, and a review lists the glyph.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::type_complexity)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn stem(s: &mut Session, name: &str, orientation: &str) {
    run(s, "font.stems.add", json!({ "name": name, "orientation": orientation }));
}

fn square(s: &mut Session, glyph: &str, x: i32, size: i32) {
    let nodes = json!([{ "x": x, "y": 0 }, { "x": x, "y": size }, { "x": x + size, "y": size }, { "x": x + size, "y": 0 }]);
    run(s, "path.addPath", json!({ "glyph": glyph, "nodes": nodes }));
}

/// A font at `path` with the stems thin, slim, bar and thick. `A` names thick and the zone of the x-height, on its second path; `B`
/// names slim.
fn base(path: &Path) {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    for (name, orientation) in [("thin", "vertical"), ("slim", "vertical"), ("bar", "horizontal"), ("thick", "vertical")] {
        stem(&mut s, name, orientation);
    }
    square(&mut s, "A", 600, 50);
    square(&mut s, "A", 100, 300);
    square(&mut s, "B", 100, 300);
    run(&mut s, "hint.tt.addStemHint", json!({ "glyph": "A", "nodes": [[1, 0], [1, 3]], "direction": "horizontal", "stem": "thick" }));
    run(&mut s, "hint.tt.snapPoint", json!({ "glyph": "A", "nodes": [[1, 1]], "direction": "vertical", "zone": "xHeight" }));
    run(&mut s, "hint.tt.addStemHint", json!({ "glyph": "B", "nodes": [[0, 0], [0, 3]], "direction": "horizontal", "stem": "slim" }));
    run(&mut s, "file.saveAs", json!({ "path": path }));
}

/// The font of [`base`] as another program leaves it at `to`: the stems thin, thick, bar and fresh, thick with a width, `A` without its
/// first path, and `B` naming fresh.
fn changed(from: &Path, to: &Path) {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": from }));
    run(&mut s, "edit.delete", json!({ "glyph": "A", "points": [[0, 0], [0, 1], [0, 2], [0, 3]] }));
    run(&mut s, "font.stems.remove", json!({ "stem": "slim" }));
    run(&mut s, "font.stems.remove", json!({ "stem": "bar" }));
    stem(&mut s, "bar", "horizontal");
    stem(&mut s, "fresh", "vertical");
    // A master takes only values of stems the document has: without this one, taking the masters would change nothing.
    run(&mut s, "font.master.setStem", json!({ "masters": [0], "stem": "thick", "value": 90 }));
    run(&mut s, "hint.tt.setStemReference", json!({ "glyph": "B", "instructions": [0], "stem": "fresh" }));
    run(&mut s, "file.saveAs", json!({ "path": to }));
}

/// The font at `path`, opened, without its first stem and its first metric: slim, bar and thick are left.
fn document(path: &Path) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    run(&mut s, "font.stems.remove", json!({ "stem": "thin" }));
    run(&mut s, "font.metrics.remove", json!({ "metric": "Ascender" }));
    s
}

fn files(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-joined-references-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (mine, theirs) = (dir.join("mine.glyphcraft"), dir.join("theirs.glyphcraft"));
    base(&mine);
    changed(&mine, &theirs);
    (dir, mine, theirs)
}

/// What the instructions of `glyph` name, and the points of each.
fn named_in(s: &mut Session, glyph: &str) -> Value {
    let r = run(s, "hint.tt.listInstructions", json!({ "glyph": glyph }));
    let list = r["instructions"].as_array().unwrap().iter();
    list.map(|i| match i.get("zone") {
        Some(zone) => json!([zone, i["target"]]),
        None => json!([i["stem"], i["origin"], i["target"]]),
    })
    .collect()
}

fn named(s: &mut Session) -> Value {
    json!([named_in(s, "A"), named_in(s, "B")])
}

/// `A` as its second path has it, and as its only one has it.
fn a_mine() -> Value {
    json!([["thick", [1, 0], [1, 3]], ["xHeight", [1, 1]]])
}

fn a_theirs() -> Value {
    json!([["thick", [0, 0], [0, 3]], ["xHeight", [0, 1]]])
}

fn b(stem: &str) -> Value {
    json!([[stem, [0, 0], [0, 3]]])
}

/// Checks what the instructions name after a part was taken, that the reply says which stem is `missing`, and that one Undo brings
/// everything back.
fn check(s: &mut Session, part: &str, reply: &Value, want: Value, missing: Option<&str>) {
    assert_eq!(named(s), want, "{part}: {reply}");
    let warnings = reply["warnings"].as_array().cloned().unwrap_or_default();
    let told: Vec<&str> = warnings.iter().filter_map(Value::as_str).filter(|w| w.contains("TrueType instructions")).collect();
    match missing {
        Some(stem) => assert!(told.len() == 1 && told[0].contains("`B`") && told[0].contains(&format!("the stem `{stem}`")), "{part}: {told:?}"),
        None => assert!(told.is_empty(), "{part}: {told:?}"),
    }
    run(s, "edit.undo", json!({}));
    assert_eq!(named(s), json!([a_mine(), b("slim")]), "{part}, undone");
}

#[test]
fn a_part_merged_from_a_file_goes_on_naming_its_stems_and_zones() {
    let (dir, mine, theirs) = files("merge");
    let mut s = document(&mine);
    let changes = run(&mut s, "document.compareWithFile", json!({ "path": theirs }))["changes"].as_array().unwrap().clone();
    let mut take = |part: &str, chosen: &dyn Fn(&Value) -> bool, want: Value, missing: Option<&str>| {
        let ids: Vec<&Value> = changes.iter().filter(|c| chosen(c)).map(|c| &c["id"]).collect();
        assert!(!ids.is_empty(), "{part}: {changes:?}");
        let reply = run(&mut s, "document.mergeFromFile", json!({ "path": theirs, "take": ids }));
        check(&mut s, part, &reply, want, missing);
        let again = run(&mut s, "document.compareWithFile", json!({ "path": theirs }));
        assert_eq!(again["changes"].as_array(), Some(&changes), "{part}: the Undo took back this step and no other");
    };
    take("the stem list", &|c| c["field"] == "stems", json!([a_mine(), b("auto")]), Some("slim"));
    take("the masters", &|c| c["part"] == "masters", json!([a_mine(), b("slim")]), None);
    take("A", &|c| c["glyph"] == "A", json!([a_theirs(), b("slim")]), None);
    take("B", &|c| c["glyph"] == "B", json!([a_mine(), b("auto")]), Some("fresh"));
    take("everything", &|_| true, json!([a_theirs(), b("fresh")]), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_part_of_an_external_change_goes_on_naming_its_stems_and_zones() {
    for saved in [false, true] {
        let (dir, mine, theirs) = files(if saved { "review-saved" } else { "review" });
        let mut s = document(&mine);
        if saved {
            run(&mut s, "file.save", json!({}));
        }
        std::fs::copy(&theirs, &mine).unwrap();
        let mut accept = |part: &str, items: Value, want: Value, missing: Option<&str>| {
            let reply = run(&mut s, "file.reviewExternalChanges", json!({ "accept": items }));
            check(&mut s, part, &reply, want, missing);
        };
        // The masters come with the lists of stems and metrics.
        accept("the masters", json!([{ "part": "masters" }]), json!([a_mine(), b("auto")]), Some("slim"));
        accept("A", json!([{ "glyph": "A" }]), json!([a_theirs(), b("slim")]), None);
        accept("B", json!([{ "glyph": "B" }]), json!([a_mine(), b("auto")]), Some("fresh"));
        accept("everything", json!("all"), json!([a_theirs(), b("fresh")]), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Two fonts in which `A` stores the same instruction: `mine` with the stems thin and thick, `A` naming thin, and `theirs`, the same font
/// with the stem thick only, `A` naming that, and one more path in `B`.
fn same_number(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-same-number-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (mine, theirs) = (dir.join("mine.glyphcraft"), dir.join("theirs.glyphcraft"));
    let mut s = Session::new();
    run(&mut s, "file.new", json!({}));
    stem(&mut s, "thin", "vertical");
    stem(&mut s, "thick", "vertical");
    square(&mut s, "A", 100, 300);
    square(&mut s, "B", 100, 300);
    run(&mut s, "hint.tt.addStemHint", json!({ "glyph": "A", "nodes": [[0, 0], [0, 3]], "direction": "horizontal", "stem": "thin" }));
    run(&mut s, "file.saveAs", json!({ "path": mine }));
    first_stem_to_thick(&mut s);
    square(&mut s, "B", 600, 50);
    run(&mut s, "file.saveAs", json!({ "path": theirs }));
    (dir, mine, theirs)
}

/// Removes the stem thin and has `A` name thick, which has its number then.
fn first_stem_to_thick(s: &mut Session) {
    run(s, "font.stems.remove", json!({ "stem": "thin" }));
    run(s, "hint.tt.setStemReference", json!({ "glyph": "A", "instructions": [0], "stem": "thick" }));
}

fn open(path: &Path, locked: bool) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    if locked {
        run(&mut s, "glyph.toggleLocked", json!({ "glyph": "A", "locked": true }));
    }
    s
}

#[test]
fn everything_of_a_file_brings_what_its_instructions_mean_by_an_unchanged_number() {
    let (dir, mine, theirs) = same_number("merge");
    for locked in [false, true] {
        let mut s = open(&mine, locked);
        let changes = run(&mut s, "document.compareWithFile", json!({ "path": theirs }))["changes"].clone();
        let hints_of_a = |c: &Value| c["glyph"] == "A" && c["master"].is_string();
        assert!(!changes.as_array().unwrap().iter().any(hints_of_a), "the case is one the comparison does not list: {changes}");
        let reply = run(&mut s, "document.mergeFromFile", json!({ "path": theirs, "take": "all" }));
        assert_eq!(named_in(&mut s, "A"), b("thick"), "locked: {locked}, {reply}");
        assert!(!reply["warnings"].to_string().contains("TrueType"), "locked: {locked}, {reply}");
    }
    // Only Font Info was compared, so nothing says that `A` of the file means another stem.
    let mut s = open(&mine, false);
    let reply = run(&mut s, "document.mergeFromFile", json!({ "path": theirs, "take": "all", "parts": ["info"] }));
    assert_eq!(named_in(&mut s, "A"), b("auto"), "{reply}");
    assert!(reply["warnings"].to_string().contains("the stem `thin`"), "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The document at `mine` after `edit`, with `theirs` put in its place on disk by another program.
fn reviewed(mine: &Path, theirs: &Path, locked: bool, edit: impl Fn(&mut Session)) -> Session {
    let mut s = open(mine, locked);
    edit(&mut s);
    std::fs::copy(theirs, mine).unwrap();
    s
}

fn lists_a(review: &Value) -> bool {
    review["glyphs"].as_array().unwrap().iter().any(|g| g["glyph"] == "A")
}

/// Accepts what is left of the review: `A` names `stem` then, also in the file after a save, and nothing is left to review.
fn accept_the_rest(s: &mut Session, path: &Path, stem: &str, case: &str) {
    let reply = run(s, "file.reviewExternalChanges", json!({ "accept": "all" }));
    assert_eq!(named_in(s, "A"), b(stem), "{case}: {reply}");
    assert!(!reply["warnings"].to_string().contains("TrueType"), "{case}: {reply}");
    assert_eq!(run(s, "file.reviewExternalChanges", json!({}))["changed"], false, "{case}");
    run(s, "file.save", json!({}));
    assert_eq!(named_in(&mut open(path, false), "A"), b(stem), "{case}, saved");
}

#[test]
fn a_review_lists_an_instruction_that_means_another_stem_by_an_unchanged_number() {
    let no_edit = |_: &mut Session| {};
    for locked in [false, true] {
        let (dir, mine, theirs) = same_number("review");
        let mut s = reviewed(&mine, &theirs, locked, no_edit);
        let listed = run(&mut s, "file.reviewExternalChanges", json!({}));
        assert!(lists_a(&listed), "{listed}");
        accept_the_rest(&mut s, &mine, "thick", &format!("at once, locked: {locked}"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    // The lists first: the document's own stem is gone, and the file's is still offered.
    let (dir, mine, theirs) = same_number("review-lists");
    let mut s = reviewed(&mine, &theirs, false, no_edit);
    let reply = run(&mut s, "file.reviewExternalChanges", json!({ "accept": [{ "part": "masters" }] }));
    assert_eq!(named_in(&mut s, "A"), b("auto"), "{reply}");
    assert!(reply["warnings"].to_string().contains("the stem `thin`"), "{reply}");
    accept_the_rest(&mut s, &mine, "thick", "the lists first");
    let _ = std::fs::remove_dir_all(&dir);
    // The letter first: thick is the second stem of the document.
    let (dir, mine, theirs) = same_number("review-letter");
    let mut s = reviewed(&mine, &theirs, false, no_edit);
    let reply = run(&mut s, "file.reviewExternalChanges", json!({ "accept": [{ "glyph": "A" }] }));
    assert_eq!(named_in(&mut s, "A"), b("thick"), "{reply}");
    accept_the_rest(&mut s, &mine, "thick", "the letter first");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_review_finds_the_stem_of_the_file_beside_an_unsaved_edit_of_the_stems() {
    // The document's numbers are others than the file's, or its lists the same with `A` on Auto.
    let edits: [(&str, fn(&mut Session)); 2] = [
        ("another stem in front", |s| {
            run(s, "font.stems.remove", json!({ "stem": "thin" }));
            run(s, "font.stems.remove", json!({ "stem": "thick" }));
            stem(s, "fresh", "vertical");
            stem(s, "thin", "vertical");
            stem(s, "thick", "vertical");
            run(s, "hint.tt.setStemReference", json!({ "glyph": "A", "instructions": [0], "stem": "thin" }));
        }),
        ("thin removed", |s| {
            run(s, "font.stems.remove", json!({ "stem": "thin" }));
        }),
    ];
    for (case, edit) in edits {
        let (dir, mine, theirs) = same_number("review-edited");
        let mut s = reviewed(&mine, &theirs, false, edit);
        let listed = run(&mut s, "file.reviewExternalChanges", json!({}));
        assert!(lists_a(&listed), "{case}: {listed}");
        accept_the_rest(&mut s, &mine, "thick", case);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn paths_of_a(s: &Session) -> usize {
    s.font().unwrap().glyph("A").unwrap().layers[0].shapes.len()
}

/// Makes `theirs` the font at `mine` with another name for thin and one stem more. All glyphs are stored as in `mine`.
fn rename_first_stem(mine: &Path, theirs: &Path) {
    let mut other = open(mine, false);
    run(&mut other, "font.stems.set", json!({ "stem": "thin", "name": "hair" }));
    stem(&mut other, "extra", "vertical");
    run(&mut other, "file.saveAs", json!({ "path": theirs, "force": true }));
}

#[test]
fn a_letter_or_layer_removed_here_stays_away_when_only_its_stem_changed_in_the_file() {
    let (dir, mine, theirs) = same_number("review-removed");
    let mut font = open(&mine, false);
    let backup = run(&mut font, "layers.addBackupLayer", json!({ "glyphs": ["A"] }))["layer"].clone();
    run(&mut font, "file.save", json!({}));
    rename_first_stem(&mine, &theirs);
    let before = std::fs::read(&mine).unwrap();
    let layers = |s: &Session| s.font().unwrap().glyph("A").map(|g| g.layers.len());
    let edits = [("glyph.removeGlyph", json!({ "glyphs": ["A"] }), None), ("layers.delete", json!({ "glyphs": ["A"], "layers": [backup] }), Some(1))];
    for (command, params, left) in edits {
        std::fs::write(&mine, &before).unwrap();
        let mut s = reviewed(&mine, &theirs, false, |s| {
            run(s, command, params.clone());
        });
        assert_eq!(layers(&s), left, "{command}");
        let reply = run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
        assert_eq!(layers(&s), left, "{command}: {reply}");
        assert_eq!(reply["rejected"], 0, "{command}: {reply}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stem_of_the_file_comes_without_the_drawing_it_did_not_change() {
    let draw = |s: &mut Session| square(s, "A", 600, 50);
    // The file means thick by the number of thin. At once, or the lists first, which leave `A` without its stem.
    for lists_first in [false, true] {
        let (dir, mine, theirs) = same_number("review-drawn");
        let mut s = reviewed(&mine, &theirs, false, draw);
        if lists_first {
            run(&mut s, "file.reviewExternalChanges", json!({ "accept": [{ "part": "masters" }] }));
        }
        accept_the_rest(&mut s, &mine, "thick", &format!("drawn here, the lists first: {lists_first}"));
        assert_eq!(paths_of_a(&s), 2, "the path that was not saved");
        let _ = std::fs::remove_dir_all(&dir);
    }
    // The file has another name for thin, and one stem more.
    let (dir, mine, theirs) = same_number("review-renamed");
    rename_first_stem(&mine, &theirs);
    let mut s = reviewed(&mine, &theirs, false, draw);
    accept_the_rest(&mut s, &mine, "hair", "renamed there");
    assert_eq!(paths_of_a(&s), 2, "the path that was not saved");
    let _ = std::fs::remove_dir_all(&dir);
    // An instruction was added here, so the file's do not fit: the document's stay, and the reply says so.
    let (dir, mine, theirs) = same_number("review-both");
    let mut s = reviewed(&mine, &theirs, false, |s| {
        run(s, "hint.tt.snapPoint", json!({ "glyph": "A", "nodes": [[0, 1]], "direction": "vertical", "zone": "xHeight" }));
    });
    let reply = run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
    assert_eq!(named_in(&mut s, "A"), json!([["auto", [0, 0], [0, 3]], ["xHeight", [0, 1]]]), "{reply}");
    assert!(reply["warnings"].to_string().contains("the TrueType instructions of `A` were changed here"), "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_external_change_leaves_what_only_the_document_changed_by_the_same_number() {
    let (dir, mine, theirs) = same_number("mine");
    // Another program adds a path to `B` and nothing else.
    let mut other = open(&mine, false);
    square(&mut other, "B", 600, 50);
    run(&mut other, "file.saveAs", json!({ "path": theirs }));
    let mut s = reviewed(&mine, &theirs, false, first_stem_to_thick);
    let listed = run(&mut s, "file.reviewExternalChanges", json!({}));
    assert!(!lists_a(&listed), "{listed}");
    let reply = run(&mut s, "file.reviewExternalChanges", json!({ "accept": "all" }));
    assert_eq!(reply["rejected"], 0, "{reply}");
    assert_eq!(named_in(&mut s, "A"), b("thick"), "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}
