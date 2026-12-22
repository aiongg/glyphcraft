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
