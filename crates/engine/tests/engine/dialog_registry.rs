//! The dialogs over several queries or built when they open: Overlay Fonts, the kerning dialogs, a filter module's
//! form and a macro's arguments.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_plugins::{fixtures, wat};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn field<'a>(described: &'a Value, key: &str) -> &'a Value {
    described["fields"].as_array().unwrap().iter().find(|f| f["key"] == key).unwrap_or_else(|| panic!("no field {key}: {described}"))
}

fn errors(checked: &Value) -> Vec<&str> {
    checked["errors"].as_array().unwrap().iter().filter_map(|e| e["key"].as_str()).collect()
}

// ── Filter modules ──

/// A session with the filter module `org.test.form` installed for this session.
fn with_module() -> Session {
    let params = r#"{"amount":{"type":"int","min":0,"max":10,"default":3},"mode":{"type":"choice","options":["a","b"],"default":"b"},"glyph":{"type":"bool"}}"#;
    let bytes = fixtures::returning(&wat::manifest("org.test.form", "filter", params), r#"{"shapes":[]}"#);
    let mut s = Session::with_document();
    run(&mut s, "plugin.installFromFile", json!({"dataBase64": base64::engine::general_purpose::STANDARD.encode(bytes)}));
    s
}

#[test]
fn a_module_parameter_named_like_a_target_stays_apart_from_it() {
    let mut s = with_module();
    let open = json!({"command": "plugin.runFilter", "params": {"id": "org.test.form"}, "glyphs": ["A"]});
    // A parameter named like a target stays apart from it.
    let mut set = open;
    set["values"] = json!({"params.amount": 7, "params.glyph": true});
    let p = run(&mut s, "dialog.params", set);
    assert_eq!(p["command"], "plugin.runFilter");
    assert_eq!(p["params"], json!({"id": "org.test.form", "glyphs": ["A"], "params": {"amount": 7, "mode": "b", "glyph": true}}));
    run(&mut s, "plugin.runFilter", p["params"].clone());
}

// ── Macros ──

// ── Kerning ──

#[test]
fn a_batch_dialog_gives_what_the_batch_plan_takes() {
    let mut s = Session::with_document();
    let p = run(&mut s, "dialog.params", json!({"dialog": "dialog.autoKern", "glyphs": ["A", "V"], "values": {"separation": "40"}}));
    assert_eq!(p["command"], "kerning.batchPlan");
    assert_eq!(p["params"]["kind"], "autoKern");
    assert_eq!(p["params"]["source"], "glyphs");
    assert_eq!(p["params"]["settings"]["separation"], json!(40.0));
    assert!(p["params"].get("master").is_none() && p["params"].get("typed").is_none(), "{p}");
    let plan = run(&mut s, "kerning.batchPlan", p["params"].clone());
    assert_eq!(plan["command"], "kerning.autoKern");
    assert_eq!(plan["count"], 4);

    // Kern to Distance needs the distance; Remove Pairs a rule.
    let open = json!({"command": "kerning.kernToDistance"});
    assert_eq!(errors(&run(&mut s, "dialog.check", open)), ["distance"]);
    let d = run(&mut s, "dialog.describe", json!({"dialog": "dialog.kernToDistance"}));
    assert_eq!(field(&d, "distance")["required"], true);
    assert_eq!(d["through"], "kerning.batchPlan");
    assert_eq!(errors(&run(&mut s, "dialog.check", json!({"dialog": "dialog.removeKerningPairs"}))), ["smallerThan"]);
    for (dialog, values) in [
        ("dialog.kernToDistance", json!({"distance": 30})),
        ("dialog.removeKerningPairs", json!({"smallerThan": 5, "direction": "vertical"})),
        ("dialog.verticalKerning", json!({})),
    ] {
        let p = run(&mut s, "dialog.params", json!({"dialog": dialog, "values": values}));
        run(&mut s, "kerning.batchPlan", p["params"].clone());
    }
    let also = json!({"dialog": "dialog.verticalKerning", "also": [{}]});
    assert!(s.execute("dialog.params", &also).is_err());
}

#[test]
fn the_kerning_windows_questions_give_both_answers() {
    let mut s = Session::with_document();
    let rename = json!({"dialog": "dialog.renameKerningGroup", "params": {"side": "left", "from": "O", "pair": {"left": "@O", "right": "A"}}, "values": {"to": "@round"}});
    let all = run(&mut s, "dialog.params", rename.clone());
    assert_eq!((all["params"]["to"].as_str(), all["params"]["scope"].as_str()), (Some("round"), Some("font")));
    let mut one = rename;
    one["button"] = json!("thisPair");
    assert_eq!(run(&mut s, "dialog.params", one)["params"]["scope"], "pair");
    assert!(s.execute("dialog.describe", &json!({"dialog": "dialog.renameKerningGroup"})).is_err());

    let pair = |value: i64| json!({"pairs": [{"left": "A", "right": "B", "value": value}]});
    let stored = run(&mut s, "kerning.pastePairs", pair(-10));
    let quiet = json!({"after": {"command": "kerning.pastePairs", "request": pair(-10), "result": stored}});
    assert_eq!(run(&mut s, "dialog.describe", quiet), Value::Null);
    let asked = run(&mut s, "kerning.pastePairs", pair(-20));
    let after = json!({"after": {"command": "kerning.pastePairs", "request": pair(-20), "result": asked}});
    let d = run(&mut s, "dialog.describe", after.clone());
    assert_eq!(d["id"], "dialog.pasteKerningConflict");
    assert_eq!(d["values"]["conflicts"][0]["existing"].as_f64(), Some(-10.0));
    assert_eq!(d["buttons"]["ok"], "Overwrite");
    let mut keep = after.clone();
    keep["button"] = json!("keepExisting");
    let kept = run(&mut s, "dialog.params", keep);
    assert_eq!(kept["params"]["onConflict"], "keepExisting");
    assert!(kept["params"].get("conflicts").is_none(), "{kept}");
    let over = run(&mut s, "dialog.params", after);
    assert_eq!(run(&mut s, "kerning.pastePairs", over["params"].clone())["overwritten"], 1);
}

// ── Overlay Fonts ──
