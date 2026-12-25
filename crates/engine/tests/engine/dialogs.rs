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
    assert_eq!(keep["params"].get("existing"), None, "a list that only shows its rows is no parameter");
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
fn export_opens_on_its_first_tab_and_profiles_list_every_profile() {
    let mut s = Session::with_document();
    let export = run(&mut s, "dialog.describe", json!({"command": "file.export"}));
    assert_eq!(export["id"], "dialog.exportOtf");
    assert_eq!(export["tabs"]["list"].as_array().unwrap().len(), 4);
    assert_eq!(export["buttons"]["ok"], "Next…");
    assert_eq!(export["needsDestination"], json!(["destination"]));
    let ufo = run(&mut s, "dialog.describe", json!({"command": "file.export", "tab": "ufo"}));
    assert_eq!(ufo["id"], "dialog.exportUfo");

    let metrics = run(&mut s, "dialog.params", json!({"dialog": "dialog.exportMetrics"}));
    assert_eq!((&metrics["params"]["format"], &metrics["params"]["direction"]), (&json!("metrics"), &json!("all")), "{metrics}");
    let afm = run(&mut s, "dialog.params", json!({"dialog": "dialog.exportMetrics", "values": {"format": "afm"}}));
    assert!(afm["params"].get("direction").is_none(), "AFM takes no direction: {afm}");
    let rtl = run(&mut s, "dialog.params", json!({"dialog": "dialog.exportMetrics", "params": {"direction": "rtl"}}));
    assert_eq!(rtl["params"]["direction"], "rtl");

    let profiles = run(&mut s, "dialog.describe", json!({"dialog": "dialog.exportProfiles"}));
    assert!(!field(&profiles, "existing")["rows"].as_array().unwrap().is_empty(), "{profiles}");
    let saved = run(&mut s, "dialog.params", json!({"dialog": "dialog.exportProfiles", "values": {"name": "Web", "keepGlyphs": "A B"}}));
    assert_eq!(saved["command"], "file.saveExportProfile");
    assert_eq!(saved["params"]["settings"]["compile"]["keepGlyphs"], json!(["A", "B"]));
    assert_eq!(saved["params"]["settings"]["compile"]["variable"], Value::Null);
}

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
fn the_languages_checklist_offers_the_script_of_an_own_language() {
    let mut s = Session::with_document();
    let built_in = glyphcraft_engine::glyph_data::language_sets().unwrap();
    assert!(built_in.iter().all(|set| set.script != "phaistosDisc"), "the script is only the own language's");
    run(&mut s, "settings.addLanguage", json!({"name": "Phaistos", "script": "phaistosDisc", "letters": ["a"]}));
    let opened = run(&mut s, "dialog.describe", json!({"dialog": "dialog.languagesList"}));
    assert!(field(&opened, "scripts")["choices"].as_array().unwrap().iter().any(|c| c["value"] == "phaistosDisc"), "{opened}");

    let mut confirm = |ticked: Value| {
        let p = run(&mut s, "dialog.params", json!({"dialog": "dialog.languagesList", "values": {"scripts": ticked}}));
        run(&mut s, p["command"].as_str().unwrap(), p["params"].clone())["scripts"].clone()
    };
    assert_eq!(confirm(json!(["latin", "phaistosDisc"])), json!(["latin", "phaistosDisc"]), "OK lists it and hides the others");
    assert_eq!(confirm(json!(["latin"])), json!(["latin"]), "without its tick it is hidden again");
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
fn export_all_asks_for_a_folder_only_when_a_document_has_none() {
    let mut s = Session::with_document();
    let asked = run(&mut s, "dialog.describe", json!({"command": "file.exportAll"}));
    // A new document has no export folder of its own, so Export All asks for one.
    assert_eq!(asked["id"], "export.promptWhenNoDestination");
    assert_eq!(asked["needsDestination"], json!(["fallbackDestination"]));
}

#[test]
fn a_new_list_filter_opens_with_the_glyphs_given() {
    let mut s = Session::with_document();
    let opened = run(&mut s, "dialog.describe", json!({"command": "fontView.addListFilter", "glyphs": ["A", "B"]}));
    assert_eq!(opened["values"]["glyphs"], "A B");
    assert_eq!(opened["values"]["name"], "New List");
}

#[test]
fn the_palettes_editor_describes_the_palettes_it_opens_on() {
    let mut s = Session::with_document();
    run(&mut s, "colorPalette.addColor", json!({"color": "#FF0000FF"}));
    let opened = run(&mut s, "dialog.describe", json!({"dialog": "dialog.colorPalettes"}));
    let palettes = &field(&opened, "edits")["palettes"];
    assert!(palettes[0].as_array().unwrap().contains(&json!("#FF0000FF")), "{opened}");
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

#[test]
fn the_missing_glyphs_dialog_opens_with_glyphs_chosen() {
    let mut s = Session::with_document();
    let request = json!({"dialog": "dialog.missingGlyphs", "params": {"entry": "languages/latin/de"}});
    let plain = run(&mut s, "dialog.describe", request.clone());
    assert!(field(&plain, "glyphs")["rows"].as_array().is_some_and(|r| !r.is_empty()), "{plain}");
    let mut chosen = request;
    chosen["glyphs"] = json!(["A", "B"]);
    assert_eq!(run(&mut s, "dialog.describe", chosen), plain, "the chosen glyphs are none of the missing ones");
}
