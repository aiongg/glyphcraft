//! TrueType instructions name zones and stems by their place in the lists of the main master. Where a document takes a part of a file
//! whose lists are others (`document.mergeFromFile`, `file.reviewExternalChanges`), each goes on naming what it named, whichever side
//! it is from; where the result does not have that, it is set to Auto and the reply says so.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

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

/// The font of [`base`] as another program leaves it at `to`: the stems thin, thick, bar and fresh, `A` without its first path, and `B`
/// naming fresh.
fn changed(from: &Path, to: &Path) {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": from }));
    run(&mut s, "edit.delete", json!({ "glyph": "A", "points": [[0, 0], [0, 1], [0, 2], [0, 3]] }));
    run(&mut s, "font.stems.remove", json!({ "stem": "slim" }));
    run(&mut s, "font.stems.remove", json!({ "stem": "bar" }));
    stem(&mut s, "bar", "horizontal");
    stem(&mut s, "fresh", "vertical");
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

/// What the instructions of `A` and `B` name, and the points of each.
fn named(s: &mut Session) -> Value {
    let mut of = |glyph: &str| -> Vec<Value> {
        let r = run(s, "hint.tt.listInstructions", json!({ "glyph": glyph }));
        let list = r["instructions"].as_array().unwrap().clone();
        list.iter()
            .map(|i| match i.get("zone") {
                Some(zone) => json!([zone, i["target"]]),
                None => json!([i["stem"], i["origin"], i["target"]]),
            })
            .collect()
    };
    json!([of("A"), of("B")])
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
