//! The command tables: their order (menus and listings show commands in it) and their coverage.

use std::collections::HashSet;
use std::path::PathBuf;

use glyphcraft_engine::cmd::{COMMAND_TABLES, Install, registry};

/// Every command id in registry order, one per line. After adding or moving commands on
/// purpose, rewrite it with `GLYPHCRAFT_BLESS=1 cargo test -p glyphcraft-engine --test engine
/// registry::`.
const EXPECTED: &str = include_str!("command_ids.txt");

#[test]
fn registry_order_matches_the_golden_list() {
    let actual: String = glyphcraft_engine::command_specs().iter().map(|c| format!("{}\n", c.id)).collect();
    if std::env::var_os("GLYPHCRAFT_BLESS").is_some() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/engine/command_ids.txt");
        std::fs::write(path, &actual).unwrap();
        return;
    }
    let (want, got): (Vec<&str>, Vec<&str>) = (EXPECTED.lines().collect(), actual.lines().collect());
    if let Some(i) = (0..want.len().max(got.len())).find(|&i| want.get(i) != got.get(i)) {
        panic!(
            "the registry order differs from tests/engine/command_ids.txt at line {}: expected {:?}, got {:?} \
             (set GLYPHCRAFT_BLESS=1 to rewrite the file after a deliberate change)",
            i + 1,
            want.get(i),
            got.get(i)
        );
    }
}

#[test]
fn registry_tables_hold_every_command_once() {
    for (i, a) in COMMAND_TABLES.iter().enumerate() {
        let later = COMMAND_TABLES.get(i + 1..).unwrap_or_default();
        assert!(!later.iter().any(|b| std::ptr::fn_addr_eq(*a, *b)), "table {i} of COMMAND_TABLES is listed twice");
    }
    let ids: Vec<&str> = COMMAND_TABLES.iter().flat_map(|table| table()).map(|c| c.id).collect();
    let mut seen = HashSet::new();
    let twice: Vec<&str> = ids.iter().copied().filter(|id| !seen.insert(*id)).collect();
    assert!(twice.is_empty(), "registered more than once: {twice:?}");
    let installed: Vec<&str> = glyphcraft_engine::command_specs().iter().map(|c| c.id).collect();
    assert_eq!(ids, installed);

    // Installing again: the same tables are a no-op, other tables are refused.
    glyphcraft_engine::cmd::install().unwrap();
    let other = Install { commands: COMMAND_TABLES.iter().take(1).copied().collect(), ..Install::default() };
    assert!(registry::install(other).is_err());
    assert_eq!(glyphcraft_engine::command_specs().len(), ids.len());
}

#[test]
fn commands_list_with_detail_gives_keys_choices_and_a_schema() {
    let mut s = glyphcraft_engine::Session::new();
    let plain = s.query("commands.list", &serde_json::json!({"pattern": "kerning.pairsPreview"})).unwrap();
    assert!(plain["commands"][0].get("inputSchema").is_none());
    let listed = s.query("commands.list", &serde_json::json!({"pattern": "kerning.pairsPreview", "detail": true})).unwrap();
    let entry = &listed["commands"][0];
    let order = entry["paramKeys"].as_array().unwrap().iter().find(|k| k["name"] == "order").unwrap();
    assert_eq!(order["optional"], true);
    assert_eq!(order["choices"], serde_json::json!(["first", "second", "value", "stored"]));
    assert_eq!(order["default"], "first");
    assert!(entry["resultKeys"].as_array().unwrap().iter().any(|k| k["name"] == "rows"));
    assert_eq!(entry["inputSchema"]["properties"]["order"]["enum"].as_array().map(Vec::len), Some(4));
    assert!(s.query("commands.list", &serde_json::json!({"detail": "yes"})).is_err());
}

#[test]
fn every_commands_input_schema_is_an_object_schema_naming_its_required_keys() {
    let mut s = glyphcraft_engine::Session::new();
    let listed = s.query("commands.list", &serde_json::json!({"detail": true})).unwrap();
    let commands = listed["commands"].as_array().unwrap();
    assert_eq!(commands.len(), glyphcraft_engine::command_specs().len());
    for c in commands {
        let id = c["id"].as_str().unwrap();
        let schema = &c["inputSchema"];
        assert_eq!(schema["type"], "object", "{id}");
        assert_eq!(schema["additionalProperties"], true, "{id}");
        let keys = c["paramKeys"].as_array().unwrap();
        assert!(schema["properties"].as_object().is_some_and(|p| p.len() <= keys.len()), "{id}");
        for k in keys.iter().filter(|k| k["optional"] == false && k.get("alternative").is_none()) {
            assert!(schema["required"].as_array().is_some_and(|r| r.contains(&k["name"])), "{id}: {} is not required", k["name"]);
        }
    }
}

#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
fn search(s: &mut glyphcraft_engine::Session, params: serde_json::Value) -> Vec<serde_json::Value> {
    let out = s.execute("commands.search", &params).unwrap();
    out["results"].as_array().unwrap().clone()
}

#[test]
fn commands_search_matches_word_prefixes_of_label_menu_and_id() {
    let mut s = glyphcraft_engine::Session::with_document();
    let found = search(&mut s, serde_json::json!({"text": "remove ov"}));
    assert_eq!(found.first().and_then(|r| r["id"].as_str()), Some("path.removeOverlap"));
    assert_eq!(found.first().map(|r| r["label"].clone()), Some(serde_json::json!("Remove Overlap")));
    // Every word must start a word: "ov remove" finds the same, "overlap zzz" nothing.
    let swapped = search(&mut s, serde_json::json!({"text": "OV  Remove"}));
    assert_eq!(swapped.first().and_then(|r| r["id"].as_str()), Some("path.removeOverlap"));
    assert!(search(&mut s, serde_json::json!({"text": "overlap zzz"})).is_empty());
    // The id splits at capital letters, the menu path counts too.
    let by_id = search(&mut s, serde_json::json!({"text": "path overlap", "limit": 1000}));
    assert!(by_id.iter().any(|r| r["id"] == "path.removeOverlap"));
    // limit and includeDisabled.
    assert_eq!(search(&mut s, serde_json::json!({"text": "a", "limit": 3})).len(), 3);
    assert!(search(&mut s, serde_json::json!({"text": "undo", "includeDisabled": false})).iter().all(|r| r["enabled"] == true));
}

#[test]
fn commands_search_reports_whether_a_command_can_run() {
    let mut s = glyphcraft_engine::Session::with_document();
    let found = search(&mut s, serde_json::json!({"text": "undo"}));
    let undo = found.iter().find(|r| r["id"] == "edit.undo").unwrap();
    assert_eq!(undo["enabled"], false);
    assert!(undo["reason"].as_str().is_some_and(|r| !r.is_empty()));
    assert_eq!(undo["shortcut"], "Cmd+Z");
    assert_eq!(undo["menu"], serde_json::json!(["Edit"]));
}

#[test]
fn commands_search_without_text_lists_the_commands_run_last() {
    let mut s = glyphcraft_engine::Session::with_document();
    assert!(search(&mut s, serde_json::json!({})).is_empty());
    let square = serde_json::json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}, {"x": 0, "y": 100}]);
    s.execute("path.addPath", &serde_json::json!({"glyph": "A", "nodes": square, "closed": true})).unwrap();
    s.execute("path.removeOverlap", &serde_json::json!({"glyph": "A"})).ok();
    s.execute("edit.undo", &serde_json::json!({})).unwrap();
    let recent = search(&mut s, serde_json::json!({}));
    let ids: Vec<&str> = recent.iter().filter_map(|r| r["id"].as_str()).collect();
    assert_eq!(ids.first(), Some(&"edit.undo"));
    assert!(ids.contains(&"path.addPath"));
    // A command run lately also ranks above an otherwise equal one.
    let add = search(&mut s, serde_json::json!({"text": "add path"}));
    assert_eq!(add.first().and_then(|r| r["id"].as_str()), Some("path.addPath"));
}

#[test]
fn commands_search_refuses_a_huge_text_and_bad_limits() {
    let mut s = glyphcraft_engine::Session::new();
    assert!(s.execute("commands.search", &serde_json::json!({"text": "a".repeat(10 * 1024)})).is_err());
    assert!(s.execute("commands.search", &serde_json::json!({"text": "undo", "limit": 0})).is_err());
    assert!(s.execute("commands.search", &serde_json::json!({"text": 5})).is_err());
    // Many words are cut, not refused.
    assert!(s.execute("commands.search", &serde_json::json!({"text": "a ".repeat(500)})).is_ok());
}
