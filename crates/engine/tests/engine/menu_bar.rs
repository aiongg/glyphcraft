//! `menus.bar`: the menu bar as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn bar(s: &mut Session, params: Value) -> Vec<Value> {
    s.query("menus.bar", &params).unwrap()["menus"].as_array().unwrap().clone()
}

fn menu<'a>(menus: &'a [Value], title: &str) -> &'a [Value] {
    let menu = menus.iter().find(|m| m["title"] == title).unwrap_or_else(|| panic!("there is a {title} menu"));
    menu["rows"].as_array().unwrap()
}

fn all_rows(menus: &[Value]) -> Vec<&Value> {
    menus.iter().flat_map(|m| m["rows"].as_array().unwrap().iter()).collect()
}

fn row<'a>(menus: &'a [Value], command: &str) -> &'a Value {
    all_rows(menus).into_iter().find(|r| r["command"] == command && r.get("params").is_none()).unwrap_or_else(|| panic!("{command} has a row"))
}

fn rect() -> Value {
    json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 200}, {"x": 0, "y": 200}])
}
