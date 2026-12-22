//! Dialogs as engine data (H11.dlg.1): `dialog.describe`, `dialog.check` and `dialog.params` over the dialog specs.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::{Session, find_command};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn field<'a>(described: &'a Value, key: &str) -> &'a Value {
    described["fields"].as_array().unwrap().iter().find(|f| f["key"] == key).unwrap_or_else(|| panic!("no field {key}"))
}

#[test]
fn transformations_describe_ties_the_two_scales_to_the_lock() {
    let mut s = Session::with_document();
    let d = run(&mut s, "dialog.describe", json!({"dialog": "dialog.transformations", "glyphs": ["A"]}));
    assert_eq!(d["command"], "path.transformations");
    assert_eq!(d["mode"], "preview");
    assert_eq!(field(&d, "scaleX")["lockedWith"], "scaleLocked");
    assert_eq!(field(&d, "scaleY")["lockedWith"], "scaleLocked");
    assert_eq!(field(&d, "scaleLocked")["kind"], "lock");
    assert_eq!(field(&d, "scaleLocked")["links"], json!(["scaleX", "scaleY"]));
    assert_eq!(field(&d, "origin")["choices"][4], json!({"value": "baseline", "label": "Baseline"}));
    assert_eq!(d["values"]["scaleX"], json!(100.0));
    assert_eq!(d["targets"], json!({"glyphs": ["A"]}));
    assert_eq!(d["needsTargets"], false);
    assert_eq!(d["actions"].as_array().unwrap().len(), 2);

    // The same dialog by its command; with nothing to act on it says so.
    let by_command = run(&mut s, "dialog.describe", json!({"command": "path.transformations"}));
    assert_eq!(by_command["id"], "dialog.transformations");
    assert_eq!(by_command["needsTargets"], true);
}

#[test]
fn check_refuses_a_zero_scale_and_an_overlong_text_and_follows_the_lock() {
    let mut s = Session::with_document();
    let zero = run(&mut s, "dialog.check", json!({"dialog": "dialog.transformations", "glyphs": ["A"], "values": {"scaleX": 0}}));
    assert_eq!(zero["ok"], false);
    assert!(zero["errors"].as_array().unwrap().iter().any(|e| e["key"] == "scaleX"), "{zero}");

    // Typed text reads as a number; the closed lock copies the horizontal scale into the vertical one.
    let half = run(&mut s, "dialog.check", json!({"dialog": "dialog.transformations", "glyphs": ["A"], "values": {"scaleX": "50"}}));
    assert_eq!(half["ok"], true, "{half}");
    assert_eq!(half["values"]["scaleY"], json!(50.0));

    let long = "x".repeat(300);
    let text = run(&mut s, "dialog.check", json!({"dialog": "dialog.findAndReplaceGlyphNames", "values": {"find": long, "nothing": 1}}));
    assert_eq!(text["ok"], false);
    let keys: Vec<&Value> = text["errors"].as_array().unwrap().iter().map(|e| &e["key"]).collect();
    assert_eq!(keys, vec![&json!("find"), &json!("nothing")]);
    // A field whose value did not fit keeps what the dialog opens with.
    assert_eq!(text["values"]["find"], "");

    // A previewing dialog with no targets cannot run.
    let bare = run(&mut s, "dialog.check", json!({"dialog": "dialog.transformations"}));
    assert_eq!(bare["errors"][0]["key"], Value::Null);
}

#[test]
fn params_leave_out_a_zero_move_and_a_full_scale() {
    let mut s = Session::with_document();
    let p = run(&mut s, "dialog.params", json!({"dialog": "dialog.transformations", "glyphs": ["A"], "values": {"slant": 10}}));
    assert_eq!(p["command"], "path.transformations");
    let params = p["params"].as_object().unwrap();
    assert!(!params.contains_key("translate") && !params.contains_key("scale"), "{p}");
    assert!(!params.contains_key("scaleLocked"));
    assert_eq!(params["slant"], json!(10.0));
    assert_eq!(params["glyphs"], json!(["A"]));
    assert_eq!(params["origin"], "baseline");

    let scaled =
        run(&mut s, "dialog.params", json!({"dialog": "dialog.transformations", "glyphs": ["A"], "values": {"scaleX": 50, "translateY": 20}}));
    assert_eq!(scaled["params"]["scale"], json!({"x": 50.0, "y": 50.0}));
    assert_eq!(scaled["params"]["translate"], json!({"x": 0.0, "y": 20.0}));
    // What dialog.params returns runs as it is.
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    let command = scaled["command"].as_str().unwrap().to_string();
    run(&mut s, &command, scaled["params"].clone());

    // Several target sets make one batch.
    let batch = run(
        &mut s,
        "dialog.params",
        json!({"dialog": "dialog.transformations", "params": {"glyph": "A"}, "also": [{"glyph": "B"}], "values": {"slant": 5}}),
    );
    assert_eq!(batch["command"], "command.batch");
    assert_eq!(batch["params"]["steps"].as_array().unwrap().len(), 2);
    assert_eq!(batch["params"]["steps"][1]["params"]["glyph"], "B");

    let refused =
        s.execute("dialog.params", &json!({"dialog": "dialog.transformations", "glyphs": ["A"], "values": {"scaleY": 0, "scaleLocked": false}}));
    assert!(refused.is_err());
}

#[test]
fn defaults_come_from_the_font() {
    let mut s = Session::with_document();
    let upm = f64::from(s.font().unwrap().units_per_em);
    let master = s.font().unwrap().masters[0].id.clone();

    let metrics = run(&mut s, "dialog.describe", json!({"dialog": "dialog.transformMetrics", "glyphs": ["A"]}));
    assert_eq!(metrics["values"]["width"], json!((upm / 2.0).round()));

    // Import Metrics opens on its first tab; the master field on the first master, or on the master given.
    let import = run(&mut s, "dialog.describe", json!({"dialog": "dialog.importMetrics"}));
    assert_eq!(import["id"], "dialog.importMetricsFile");
    assert_eq!(import["tabs"]["active"], 0);
    assert_eq!(import["tabs"]["list"][1]["dialog"], "dialog.importMetricsFont");
    assert_eq!(import["values"]["master"], json!(master));
    assert_eq!(import["buttons"]["ok"], "Import");
    assert_eq!(import["buttons"]["cancel"], "Cancel");
    assert_eq!(field(&import, "file")["kind"], "openFile");
    let font_tab = run(&mut s, "dialog.describe", json!({"dialog": "dialog.importMetrics", "tab": "font", "master": master}));
    assert_eq!(font_tab["id"], "dialog.importMetricsFont");
    assert_eq!(font_tab["tabs"]["active"], 1);
    assert!(s.execute("dialog.describe", &json!({"dialog": "dialog.importMetrics", "tab": "nope"})).is_err());

    // A filter dialog takes its fields from filter.list.
    let round = run(&mut s, "dialog.describe", json!({"command": "filter.roundCorners", "glyphs": ["A"]}));
    assert_eq!(round["id"], "dialog.filterRoundCorners");
    assert!(round["fields"].as_array().unwrap().iter().any(|f| f["key"] == "radius"));
}

#[test]
fn a_follow_up_question_comes_from_the_result_that_asks_it() {
    let mut s = Session::with_document();
    let after = json!({"command": "glyph.addGlyphs", "request": {"text": "A zz", "onExisting": "ask"}, "result": {"existing": ["A"]}});
    let d = run(&mut s, "dialog.describe", json!({"after": after}));
    assert_eq!(d["id"], "dialog.addGlyphsExisting");
    assert_eq!(d["third"]["id"], "replace");
    assert_eq!(d["buttons"]["ok"], "Keep Existing");
    assert_eq!(field(&d, "existing")["rows"], json!(["A"]));

    let replace = run(&mut s, "dialog.params", json!({"after": after, "button": "replace"}));
    assert_eq!(replace["params"]["onExisting"], "replace");
    assert_eq!(replace["params"]["text"], "A zz");
    let keep = run(&mut s, "dialog.params", json!({"after": after}));
    assert_eq!(keep["params"]["onExisting"], "keep");
    assert!(s.execute("dialog.params", &json!({"after": after, "button": "other"})).is_err());

    // A result that asks nothing has no dialog.
    let none =
        run(&mut s, "dialog.describe", json!({"after": {"command": "glyph.addGlyphs", "request": {"text": "zz"}, "result": {"existing": []}}}));
    assert_eq!(none, Value::Null);
}

/// Every dialog runs an existing command, and describing it with nothing given answers or refuses without a panic.
#[test]
fn every_dialog_names_a_command_and_describes_without_a_panic() {
    let all = glyphcraft_engine::dialog::all();
    assert!(all.len() > 40, "{} dialogs", all.len());
    let mut s = Session::with_document();
    for d in &all {
        assert!(find_command(d.command).is_some(), "{} runs the unknown command {}", d.id, d.command);
        let id = glyphcraft_engine::dialog::id_of(d);
        if d.follow_up {
            continue;
        }
        let _ = s.execute("dialog.describe", &json!({"dialog": id, "glyphs": ["A"]}));
        let _ = s.execute("dialog.check", &json!({"dialog": id, "glyphs": ["A"], "values": {}}));
    }
    assert!(s.execute("dialog.describe", &json!({"dialog": "dialog.none"})).is_err());
    assert!(s.execute("dialog.describe", &json!({})).is_err());
}
