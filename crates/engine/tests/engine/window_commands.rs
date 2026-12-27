//! The window's commands as engine data (`glyphcraft_engine::window_commands`) and the queries that list them:
//! `menus.bar {window: true}`, `commands.list {host: true}`, `commands.search`, `settings.listShortcuts`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;

use glyphcraft_engine::shortcuts::{Chord, WindowCommand};
use glyphcraft_engine::window_commands::WINDOW_COMMANDS;
use glyphcraft_engine::{Session, find_command};
use serde_json::{Value, json};

fn query(s: &mut Session, id: &str, params: Value) -> Value {
    s.query(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn menu_rows(bar: &Value, title: &str) -> Vec<Value> {
    bar["menus"].as_array().unwrap().iter().find(|m| m["title"] == title).unwrap()["rows"].as_array().unwrap().clone()
}

fn all_rows(bar: &Value) -> Vec<Value> {
    bar["menus"].as_array().unwrap().iter().flat_map(|m| m["rows"].as_array().unwrap().clone()).collect()
}

fn row(bar: &Value, command: &str) -> Value {
    all_rows(bar).into_iter().find(|r| r["command"] == command).unwrap_or_else(|| panic!("{command} has a row"))
}
