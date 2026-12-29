//! The table tree queries a table viewer reads: `tables.tree` and `tables.byteRange` (H11.tv.1).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-table-tree-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// An exported TrueType font in `dir`.
fn font(dir: &Path) -> (Session, PathBuf) {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 560, "y": 700}, {"x": 60, "y": 700}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": nodes}));
    let ttf = dir.join("Font.ttf");
    run(&mut s, "file.exportStatic", json!({ "destination": ttf, "timestamp": 0 }));
    (s, ttf)
}

fn row<'a>(tree: &'a Value, path: &str) -> Option<&'a Value> {
    tree["rows"].as_array().unwrap().iter().find(|r| r["path"] == path)
}

#[test]
fn table_tree_expands_searches_and_finds_record_bytes() {
    let dir = temp("tree");
    let (mut s, ttf) = font(&dir);

    // Collapsed: only the table's own fields, each knowing whether it has children.
    let top = run(&mut s, "tables.tree", json!({ "font": ttf, "table": "cmap" }));
    let records = row(&top, "cmap.encodingRecords").expect("the encoding records are a top row");
    assert_eq!((records["depth"].as_u64(), records["hasChildren"].as_bool(), records["open"].as_bool()), (Some(0), Some(true), Some(false)));
    assert!(row(&top, "cmap.version").is_some());
    assert_eq!(top["total"].as_u64(), Some(top["rows"].as_array().unwrap().len() as u64));
    assert!(row(&top, "cmap.encodingRecords[0]").is_none(), "a collapsed record hides its children");

    // Expanding the records and the first record shows its subtable.
    let open = run(&mut s, "tables.tree", json!({ "font": ttf, "table": "cmap", "expanded": ["cmap.encodingRecords", "cmap.encodingRecords[0]"] }));
    let first = row(&open, "cmap.encodingRecords[0]").expect("the first encoding record");
    assert_eq!((first["depth"].as_u64(), first["open"].as_bool()), (Some(1), Some(true)));
    let subtable = row(&open, "cmap.encodingRecords[0].subtable").expect("its subtable");
    assert_eq!((subtable["depth"].as_u64(), subtable["hasChildren"].as_bool()), (Some(2), Some(true)));
    assert!(subtable["offset"].as_u64().is_some_and(|o| o > 0));
    let window = run(&mut s, "tables.tree", json!({ "font": ttf, "table": "cmap", "expanded": ["cmap.encodingRecords"], "from": 1, "count": 2 }));
    assert_eq!(window["rows"].as_array().unwrap().len(), 2);
    assert!(window["total"].as_u64().unwrap() > 2);

    // A search shows the match and every record above it, opened, and nothing else.
    let found = run(&mut s, "tables.tree", json!({ "font": ttf, "table": "cmap", "search": "u+0041" }));
    let hit = row(&found, "cmap.encodingRecords[0].subtable.mappings.U+0041").expect("the mapping of A");
    assert_eq!(hit["hit"].as_bool(), Some(true));
    assert!(hit["value"].as_str().unwrap().starts_with('A'));
    for above in ["cmap.encodingRecords", "cmap.encodingRecords[0]", "cmap.encodingRecords[0].subtable", "cmap.encodingRecords[0].subtable.mappings"]
    {
        let r = row(&found, above).unwrap_or_else(|| panic!("{above} is shown above the match"));
        assert_eq!((r["hit"].as_bool(), r["open"].as_bool()), (Some(false), Some(true)), "{above}");
    }
    assert!(row(&found, "cmap.version").is_none(), "records without a match are hidden");
    assert!(row(&found, "cmap.encodingRecords[0].subtable.mappings.U+0042").is_none());

    // The bytes of a record lie inside the table, and the hex lines hold them.
    let length = run(&mut s, "tables.show", json!({ "font": ttf, "tables": ["cmap"], "depth": 0 }))["tables"][0]["length"].as_u64().unwrap();
    let range = run(&mut s, "tables.byteRange", json!({ "font": ttf, "table": "cmap", "path": "cmap.encodingRecords[0].subtable" }));
    let (start, end) = (range["start"].as_u64().unwrap(), range["end"].as_u64().unwrap());
    assert_eq!(range["length"].as_u64(), Some(length));
    assert!(0 < start && start < end && end <= length, "{start}..{end} of {length}");
    assert_eq!(start, subtable["offset"].as_u64().unwrap());
    let hex = range["hex"].as_array().unwrap();
    assert!(hex[0].as_str().unwrap().starts_with(&format!("{:08x} ", start / 16 * 16)));
    assert_eq!(hex.len() as u64, end.div_ceil(16) - start / 16);
    assert_eq!(range["line"].as_u64(), Some(start / 16 + 1));
    assert!(s.execute("tables.byteRange", &json!({ "font": ttf, "path": "cmap.nothing" })).is_err());
    assert!(s.execute("tables.byteRange", &json!({ "font": ttf, "table": "head", "path": "cmap.version" })).is_err());
    assert!(s.execute("tables.tree", &json!({ "font": ttf, "table": "cmap", "expanded": ["cmap..x"] })).is_err());

    // The active document is read compiled in memory.
    let head = run(&mut s, "tables.tree", json!({ "document": true, "table": "head" }));
    assert_eq!(row(&head, "head.unitsPerEm").unwrap()["value"], "1000");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_damaged_table_gives_a_message_and_the_others_still_read() {
    let dir = temp("damaged");
    let (mut s, ttf) = font(&dir);
    let mut bytes = std::fs::read(&ttf).unwrap();
    // The directory entry of `cmap` is pointed past its end, so that nothing of the table is left.
    let entry = bytes.windows(4).position(|w| w == b"cmap").unwrap();
    bytes[entry + 12..entry + 16].copy_from_slice(&2u32.to_be_bytes());
    let broken = dir.join("Broken.ttf");
    std::fs::write(&broken, &bytes).unwrap();

    let cmap = run(&mut s, "tables.view", json!({ "font": broken, "table": "cmap" }));
    assert!(cmap["error"].as_str().is_some_and(|e| !e.is_empty()), "{cmap}");
    let head = run(&mut s, "tables.view", json!({ "font": broken, "table": "head" }));
    assert!(head["error"].is_null() && head["total"].as_u64().is_some_and(|n| n > 0), "{head}");
    let _ = std::fs::remove_dir_all(&dir);
}
