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

#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
fn search(s: &mut glyphcraft_engine::Session, params: serde_json::Value) -> Vec<serde_json::Value> {
    let out = s.execute("commands.search", &params).unwrap();
    out["results"].as_array().unwrap().clone()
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
