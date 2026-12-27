//! `menus.dynamicRows`: the Script, Filter, View and strike rows as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_plugins::{fixtures, wat};
use serde_json::{Value, json};

fn with_macros(s: &mut Session, files: &[(&str, Value)]) {
    let files = files.iter().map(|(path, m)| ((*path).to_string(), Ok(m.to_string().into_bytes()))).collect();
    s.extensions_mut().sync_macros(files, Default::default());
}

fn install(s: &mut Session, id: &str, kind: &str) {
    let module = fixtures::returning(&wat::manifest(id, kind, "{}"), "{}");
    s.execute(
        "plugin.installFromFile",
        &json!({"dataBase64": base64::engine::general_purpose::STANDARD.encode(module), "name": format!("{id}.wasm")}),
    )
    .unwrap();
}

fn rows(s: &mut Session, params: Value) -> Value {
    s.query("menus.dynamicRows", &params).unwrap()
}
