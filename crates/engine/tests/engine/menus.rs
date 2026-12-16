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

#[test]
fn a_macro_in_a_subfolder_is_a_submenu_row_that_runs_script_run() {
    let mut s = Session::with_document();
    let macro_at = |title: &str| json!({"format": "glyphcraft.macro", "version": 1, "title": title, "description": "Does it.", "steps": []});
    with_macros(&mut s, &[("Spacing/Tighten.fcmacro", macro_at("Tighten")), ("Top.fcmacro", macro_at("Top"))]);
    let out = rows(&mut s, json!({}));
    let script = out["script"].as_array().unwrap();
    let folder = script.iter().find(|n| n["folder"] == "Spacing").expect("a Spacing submenu");
    let row = &folder["children"][0];
    assert_eq!(row["label"], "Tighten");
    assert_eq!((row["command"].as_str(), &row["params"]), (Some("script.run"), &json!({"macro": "Spacing/Tighten.fcmacro"})));
    assert_eq!((row["enabled"].as_bool(), row["tooltip"].as_str()), (Some(true), Some("Does it.")));
    let top = script.iter().find(|n| n["label"] == "Top").expect("a row at the top");
    assert_eq!(top["params"], json!({"macro": "Top.fcmacro"}));
}

#[test]
fn a_filter_module_row_runs_plugin_run_filter_and_a_reporter_row_follows_the_shown_list() {
    let mut s = Session::with_document();
    install(&mut s, "org.test.flt", "filter");
    install(&mut s, "org.test.rep", "reporter");
    let out = rows(&mut s, json!({}));
    let filter = out["filter"].as_array().unwrap();
    assert_eq!(filter.len(), 1);
    assert_eq!((filter[0]["command"].as_str(), &filter[0]["params"]), (Some("plugin.runFilter"), &json!({"id": "org.test.flt"})));
    assert_eq!(filter[0]["enabled"], true);
    let view = out["view"].as_array().unwrap();
    assert_eq!(view.len(), 1);
    assert_eq!(
        (view[0]["command"].as_str(), &view[0]["params"], &view[0]["checked"]),
        (Some("view.showReporter"), &json!({"id": "org.test.rep", "on": true}), &json!(false))
    );
    let shown = rows(&mut s, json!({"reporters": ["org.test.rep"]}));
    assert_eq!(shown["view"][0]["checked"], true);
    assert_eq!(shown["view"][0]["params"]["on"], false);
}

#[test]
fn strike_rows_appear_only_for_a_font_with_strikes() {
    let mut s = Session::with_document();
    let out = rows(&mut s, json!({}));
    assert_eq!(out["strikes"]["rows"], json!([]));
    assert_eq!(out["strikes"]["menu"], json!(["View", "Font View Strike"]));
    assert_eq!(out["script"], json!([]));
    assert_eq!(out["filter"], json!([]));
    assert!(s.query("menus.dynamicRows", &json!({"strike": {"ppem": "x"}})).is_err());
}

#[test]
fn targets_fill_macro_and_filter_rows_and_several_layers_make_one_batch() {
    let mut s = Session::with_document();
    let macro_at = json!({"format": "glyphcraft.macro", "version": 1, "title": "Top", "description": "", "steps": []});
    with_macros(&mut s, &[("Top.fcmacro", macro_at)]);
    install(&mut s, "org.test.flt", "filter");
    let edited = rows(&mut s, json!({"targets": [{"glyph": "A", "layer": "m01", "points": [[0, 1]]}]}));
    assert_eq!(edited["script"][0]["params"], json!({"macro": "Top.fcmacro", "glyphs": ["A"], "layers": ["m01"]}));
    assert_eq!(edited["filter"][0]["params"], json!({"id": "org.test.flt", "glyph": "A", "layer": "m01", "points": [[0, 1]]}));

    let two = rows(&mut s, json!({"targets": [{"glyphs": ["A", "B"], "layer": "m01"}, {"glyphs": ["B", "C"], "layer": "m02"}]}));
    assert_eq!(two["script"][0]["params"]["glyphs"], json!(["A", "B", "C"]));
    assert_eq!(two["filter"][0]["command"], "command.batch");
    assert_eq!(two["filter"][0]["params"]["steps"].as_array().unwrap().len(), 2);

    let none = rows(&mut s, json!({"targets": []}));
    assert_eq!(none["script"][0]["params"], json!({"macro": "Top.fcmacro"}), "a macro runs without targets");
    assert_eq!(none["filter"][0]["enabled"], false);
    assert!(none["filter"][0]["tooltip"].as_str().unwrap().ends_with(": select a glyph first"));
}
