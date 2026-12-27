//! The command tables hold every command once.

use std::collections::HashSet;

use glyphcraft_engine::cmd::{COMMAND_TABLES, Install, registry};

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
