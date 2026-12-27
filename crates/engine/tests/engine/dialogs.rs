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

/// Every dialog runs an existing command, and describing it with nothing given answers or refuses without a panic.
#[test]
fn every_dialog_names_a_command_and_describes_without_a_panic() {
    let all = glyphcraft_engine::dialog::all();
    assert!(all.len() > 40, "{} dialogs", all.len());
    let mut s = Session::with_document();
    for d in &all {
        // A dialog with tabs runs what its tabs run; its own command is the window's menu item.
        if matches!(d.fields, glyphcraft_engine::dialog::spec::Fields::Tabs(_)) {
            continue;
        }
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

// ── H11.dlg.2: export, font data, palettes and the other hand-written dialogs ──

#[test]
fn next_to_each_source_takes_the_place_of_the_export_folder() {
    let mut s = Session::with_document();
    let checked = run(&mut s, "dialog.check", json!({"dialog": "dialog.exportFontsAs", "values": {"bySource": true}}));
    assert_eq!(checked["ok"], true, "{checked}");
    assert_eq!(checked["values"]["destination"], "(next to each source file)");
    let p = run(&mut s, "dialog.params", json!({"dialog": "dialog.exportFontsAs", "values": {"bySource": true}}));
    assert_eq!(p["command"], "file.exportWithProfiles");
    assert_eq!(p["params"]["bySource"], true);
    assert!(p["params"].get("destination").is_none(), "{p}");

    // Unticked again, the folder is empty and the export folder is a parameter once given.
    let back = run(&mut s, "dialog.params", json!({"dialog": "dialog.exportFontsAs", "values": {"bySource": false, "destination": "/tmp/out"}}));
    assert!(back["params"].get("bySource").is_none());
    assert_eq!(back["params"]["destination"], "/tmp/out");
}

#[test]
fn baselines_typed_as_text_are_written_and_read_back() {
    let mut s = Session::with_document();
    let opened = run(&mut s, "dialog.describe", json!({"dialog": "dialog.baselines"}));
    assert_eq!(opened["values"]["hTags"], "");
    let p = run(
        &mut s,
        "dialog.params",
        json!({"dialog": "dialog.baselines", "values": {"hTags": "romn ideo", "hScripts": "latn romn 0 -120", "hExtents": "latn dflt -300 900"}}),
    );
    assert_eq!(p["command"], "font.setBaselines");
    let command = p["command"].as_str().unwrap().to_string();
    run(&mut s, &command, p["params"].clone());
    let reopened = run(&mut s, "dialog.describe", json!({"dialog": "dialog.baselines"}));
    assert_eq!(reopened["values"]["hTags"], "ideo romn");
    assert_eq!(reopened["values"]["hScripts"], "latn romn -120 0");
}

#[test]
fn palette_edits_become_one_batch_of_palette_commands() {
    let mut s = Session::with_document();
    let opened = run(&mut s, "dialog.describe", json!({"dialog": "dialog.colorPalettes"}));
    assert_eq!(field(&opened, "edits")["custom"], "palettes");
    let edits = json!([
        {"command": "colorPalette.addColor", "params": {"color": "#FF0000FF"}},
        {"command": "colorPalette.setColor", "params": {"palette": 0, "index": 0, "color": "#00FF00FF"}},
    ]);
    let p = run(&mut s, "dialog.params", json!({"dialog": "dialog.colorPalettes", "values": {"edits": edits}}));
    assert_eq!(p["command"], "command.batch");
    assert_eq!(p["params"]["label"], "Color Palettes");
    assert_eq!(p["params"]["steps"], edits);
    run(&mut s, "command.batch", p["params"].clone());

    // An edit the palettes cannot take is refused before anything runs.
    let bad = run(
        &mut s,
        "dialog.check",
        json!({"dialog": "dialog.colorPalettes", "values": {"edits": [{"command": "colorPalette.removeColor", "params": {"index": 5}}]}}),
    );
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["errors"][0]["key"], "edits");
}

#[test]
fn status_definitions_open_on_the_font_and_send_unit_colours() {
    let mut s = Session::with_document();
    let opened = run(&mut s, "dialog.describe", json!({"dialog": "dialog.statusDefinitions"}));
    assert_eq!(field(&opened, "statuses")["custom"], "statusDefinitions");
    let statuses = json!([{"code": 1, "name": "Done", "color": "#00FF00FF", "isDefault": true}]);
    let p = run(&mut s, "dialog.params", json!({"dialog": "dialog.statusDefinitions", "values": {"statuses": statuses}}));
    assert_eq!(p["command"], "font.setStatusDefinitions");
    assert_eq!(p["params"]["statuses"][0]["color"], json!([0.0, 1.0, 0.0, 1.0]));

    // A colour finer than eight bits is sent as stored while it is not changed.
    let fine = json!([0.123, 0.5, 0.7, 1.0]);
    run(&mut s, "font.setStatusDefinitions", json!({"statuses": [{"code": 1, "name": "Done", "color": fine, "isDefault": false}]}));
    let opened = run(&mut s, "dialog.describe", json!({"dialog": "dialog.statusDefinitions"}));
    let mut statuses = opened["values"]["statuses"].clone();
    statuses[0]["name"] = json!("Ready");
    let p = run(&mut s, "dialog.params", json!({"dialog": "dialog.statusDefinitions", "values": {"statuses": statuses}}));
    assert_eq!(p["params"]["statuses"][0]["color"], fine);
    assert!(p["params"]["statuses"][0].get("was").is_none(), "the number is the one it had");

    statuses[0]["code"] = json!(4);
    let p = run(&mut s, "dialog.params", json!({"dialog": "dialog.statusDefinitions", "values": {"statuses": statuses}}));
    assert_eq!(p["params"]["statuses"][0]["was"], 1);
}

#[test]
fn a_name_list_outside_the_automation_read_root_is_not_read_for_the_preview() {
    use glyphcraft_engine::file_access::{AutomationRoots, confine};
    let dir = std::env::temp_dir().join(format!("glyphcraft-dialog-roots-{}", std::process::id()));
    let inside = dir.join("inside");
    std::fs::create_dir_all(&inside).unwrap();
    let list = dir.join("names.nam");
    std::fs::write(&list, "0x0041 Alpha\n").unwrap();
    let ask = json!({"dialog": "dialog.renameGlyphsByNamelist", "params": {"namelist": list.to_str().unwrap()}});

    let mut s = Session::with_document();
    let open = run(&mut s, "dialog.describe", ask.clone());
    assert_eq!(open["values"]["preview"]["count"], 1, "{open}");
    let roots = AutomationRoots::new(Some(&inside), None).unwrap();
    let confined = confine(roots.as_ref(), || run(&mut s, "dialog.describe", ask));
    assert_eq!(confined["values"]["preview"]["count"], 0, "{confined}");
    assert!(confined["values"]["preview"]["error"].as_str().unwrap().contains("outside"), "{confined}");
    std::fs::remove_dir_all(&dir).unwrap();
}
