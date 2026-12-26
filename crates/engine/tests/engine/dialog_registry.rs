//! The dialogs over several queries or built when they open: Overlay Fonts, the kerning dialogs, a filter module's
//! form and a macro's arguments; and that every dialog of the window has an answer without one.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use base64::Engine as _;
use glyphcraft_engine::{Session, dialog, find_command};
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

/// How the window's dialog in a file is answered without the window.
enum Answer {
    /// `dialog.describe` knows these.
    Dialogs(&'static [&'static str]),
    /// The dialog is a view of this query.
    Query(&'static str),
}

use Answer::{Dialogs, Query};

/// Every file of `crates/ui/src/dialogs` that shows a dialog or a window.
const WINDOW_DIALOGS: &[(&str, Answer)] = &[
    ("about.rs", Query("app.info")),
    ("actions/mod.rs", Query("actions.list")),
    ("actions/view.rs", Query("actions.plan")),
    ("add_pixel_glyph.rs", Dialogs(&["dialog.addPixelGlyph"])),
    ("audit_profile.rs", Query("audit.profileDraft")),
    ("auto_layer.rs", Query("glyph.listComposites")),
    ("axis_mappings.rs", Query("axisMappings.points")),
    ("bitmap_strikes.rs", Query("bitmap.setStrikes")),
    ("changed_on_disk.rs", Query("file.questions")),
    ("check_outlines.rs", Query("audit.checkOutlines")),
    ("cid.rs", Dialogs(&["dialog.convertToCid", "dialog.editCidSubfonts", "dialog.flattenCid"])),
    ("collection_members.rs", Query("file.questions")),
    ("color_palettes.rs", Dialogs(&["dialog.colorPalettes"])),
    ("component_name.rs", Dialogs(&["dialog.componentFromSelection"])),
    ("copy_to.rs", Query("layer.inspect")),
    ("cross_axis.rs", Query("font.crossAxisMappings.draft")),
    ("custom_parameter_picker.rs", Query("font.customParameters.list")),
    (
        "export.rs",
        Dialogs(&[
            "dialog.export",
            "dialog.exportArtwork",
            "dialog.exportFontsAs",
            "dialog.exportMetrics",
            "dialog.exportOtf",
            "dialog.exportProfiles",
            "dialog.exportUfo",
            "dialog.exportVariable",
            "dialog.exportWindowContents",
        ]),
    ),
    ("export_results.rs", Query("export.resultRows")),
    ("extension_indexes.rs", Query("pluginManager.list")),
    ("extension_manager.rs", Query("pluginManager.list")),
    ("external_changes.rs", Query("file.changedOnDisk")),
    ("feature_files.rs", Query("font.features.list")),
    ("feature_picker.rs", Query("font.features.listAvailable")),
    ("field_picker.rs", Query("font.info.listFields")),
    ("filters.rs", Dialogs(&["dialog.filterRoundCorners", "dialog.glyphAsImage"])),
    ("find_glyphs.rs", Query("glyph.search")),
    ("font_data.rs", Dialogs(&["dialog.baselines", "dialog.languagesList", "dialog.mathTable"])),
    ("font_info_tools.rs", Query("font.info.rows")),
    ("font_questions.rs", Query("file.listVersions")),
    ("glyph_data_file.rs", Query("glyphData.lookup")),
    ("glyph_dialogs.rs", Query("layer.inspect")),
    ("glyph_picker.rs", Query("glyph.search")),
    (
        "glyph_set.rs",
        Dialogs(&[
            "dialog.addGlyphs",
            "dialog.addGlyphsExisting",
            "dialog.findAndReplaceGlyphNames",
            "dialog.pasteSpecial",
            "dialog.pastedOutlineBounds",
            "dialog.removeGlyph",
        ]),
    ),
    ("guide_properties.rs", Dialogs(&["dialog.guideProperties"])),
    ("guide_scope.rs", Dialogs(&["dialog.guideScope"])),
    ("hint_tools.rs", Query("hint.tt.getProgramText")),
    (
        "import.rs",
        Dialogs(&["dialog.importFeatures", "dialog.importFeaturesMissingGlyphs", "dialog.importMetrics", "dialog.importOutlinesMissingGlyph"]),
    ),
    ("import_outlines.rs", Query("file.importPlan")),
    ("include_question.rs", Query("file.questions")),
    ("interp/corner_size.rs", Dialogs(&["popover.cornerLayerSize"])),
    ("interp/fonts.rs", Dialogs(&["dialog.generateInstances", "dialog.interpolateFonts"])),
    ("interp/location.rs", Dialogs(&["dialog.axisLocation", "dialog.virtualMaster"])),
    ("interp/masters.rs", Dialogs(&["dialog.setMasterLocations"])),
    ("interp/special.rs", Dialogs(&["popover.alternateLayer", "popover.intermediateLayer"])),
    ("interp/variation.rs", Dialogs(&["dialog.addVariation", "dialog.adjustByVariation", "dialog.interpolateWithBackground"])),
    ("kerning_audit.rs", Dialogs(&["dialog.auditKerningExceptions", "dialog.matchKerning"])),
    ("kerning_batch.rs", Dialogs(&["dialog.autoKern", "dialog.kernToDistance", "dialog.removeKerningPairs", "dialog.verticalKerning"])),
    ("kerning_questions.rs", Dialogs(&["dialog.renameKerningGroup", "dialog.pasteKerningConflict"])),
    ("languages.rs", Query("settings.listLanguages")),
    ("layers.rs", Dialogs(&["dialog.assignBackground", "dialog.compareLayers", "dialog.copyLayerToLayer"])),
    ("loss_question.rs", Query("file.questions")),
    ("macros.rs", Query("actions.list")),
    ("master_color.rs", Dialogs(&["dialog.masterColorPicker"])),
    ("merge_version.rs", Query("document.compareWithFile")),
    ("name_files.rs", Query("font.exportNamelist")),
    ("node_dialogs.rs", Query("layer.inspect")),
    ("open_report.rs", Query("document.openReport")),
    ("os2_bits.rs", Query("font.customParameters.editor")),
    ("overlay_fonts.rs", Dialogs(&["dialog.overlayFonts"])),
    ("panose.rs", Query("font.customParameters.editor")),
    (
        "path.rs",
        Dialogs(&["dialog.transformations", "dialog.transformEach", "dialog.transformMetrics", "dialog.findOutline", "dialog.filterChangeWeight"]),
    ),
    ("primitive_measurements.rs", Dialogs(&["dialog.primitiveMeasurements"])),
    ("print.rs", Query("font.proofStyles")),
    ("record_table.rs", Query("font.customParameters.editor")),
    ("rename_by_namelist.rs", Dialogs(&["dialog.renameGlyphsByNamelist"])),
    ("review_hints.rs", Query("hint.ps.reviewState")),
    ("prefs/canvas.rs", Query("settings.schema")),
    ("prefs/lists.rs", Query("settings.listLanguages")),
    ("prefs/mod.rs", Query("settings.schema")),
    ("prefs/other.rs", Query("settings.schema")),
    ("prefs/page.rs", Query("settings.schema")),
    ("prefs/theme.rs", Query("settings.schema")),
    ("sample_strings.rs", Query("settings.listSampleStrings")),
    ("settings.rs", Query("settings.schema")),
    ("settings_appearance.rs", Query("settings.schema")),
    ("settings_look.rs", Query("settings.schema")),
    ("settings_shortcuts.rs", Query("settings.listShortcuts")),
    ("settings_text.rs", Query("settings.exportText")),
    ("shape_order.rs", Dialogs(&["dialog.shapeOrder"])),
    (
        "sidebar_filters.rs",
        Dialogs(&["dialog.filterFolder", "dialog.listFilterEditor", "dialog.missingGlyphs", "dialog.newFilterFolder", "dialog.smartFilterEditor"]),
    ),
    ("simplify.rs", Dialogs(&["dialog.simplifyPath"])),
    ("smart_settings.rs", Query("smartGlyph.listProperties")),
    ("start_window.rs", Query("glyphData.glyphSets")),
    ("status_definitions.rs", Dialogs(&["dialog.statusDefinitions"])),
    ("stem_width.rs", Query("autometer.measure")),
    ("strike_properties.rs", Dialogs(&["dialog.strikeProperties", "dialog.bitmapWidth"])),
    ("style_name.rs", Query("font.instance.list")),
    ("tt/debugger.rs", Query("hint.tt.debugPlan")),
    ("tt/deltas.rs", Query("hint.tt.listInstructions")),
    ("tt/instructions.rs", Query("hint.tt.listInstructions")),
    // The address is the host's to give: the page it serves is this query's.
    ("tt/preview_address.rs", Query("hint.tt.renderPreview")),
    ("tt/zones.rs", Query("hint.tt.zonesList")),
    // The typed text is the window's own; why a file can't take it is this query's.
    ("typed_question.rs", Query("font.features.includedFiles")),
    ("settings_rows.rs", Query("settings.schema")),
    ("unsaved.rs", Query("app.closePlan")),
    ("word_lists.rs", Query("settings.listWordLists")),
];

/// Files of the folder that show no dialog of their own: the framework, widgets and tests.
const NOT_DIALOGS: &[&str] = &[
    "actions/tests.rs",
    "after.rs",
    "axis_mappings_tests.rs",
    "closing_tests.rs",
    "external_changes_tests.rs",
    "export_tests.rs",
    "fields.rs",
    "font_data_tests.rs",
    // Which font a dialog works on, for all of them.
    "fonts.rs",
    "fonts_tests.rs",
    "form.rs",
    "glyph_list.rs",
    "glyph_set/tests.rs",
    "host.rs",
    "import_tests.rs",
    "interp/mod.rs",
    "interp/tests.rs",
    "late_text.rs",
    // Whose the values in a form are, for all of them.
    "lent.rs",
    "layers_tests.rs",
    "menu_questions_tests.rs",
    "mod.rs",
    "path_tests.rs",
    // Whether agents may use the window is the person's to say: no request reads or changes it.
    "prefs/agents.rs",
    "prefs/agents_tests.rs",
    "prefs/model.rs",
    "prefs/preview.rs",
    "prefs/rows.rs",
    "prefs/table.rs",
    "prefs/tests.rs",
    "prefs/words.rs",
    // The templates are the window's own: `places.proofTemplate` with a name keeps one without the dialog.
    "proof_templates.rs",
    "report_list.rs",
    "rule_tree.rs",
    "scope.rs",
    "sidebar_filters_tests.rs",
    "spec.rs",
    "tests.rs",
    "tt/mod.rs",
    "tt/wire_tests.rs",
    "whole_tests.rs",
    "windows.rs",
    "windows_tests.rs",
    // The arrangement is the window's own: no other host has it.
    "workspaces.rs",
];

fn rust_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path: PathBuf = entry.unwrap().path();
        if path.is_dir() {
            rust_files(root, &path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
        }
    }
}

#[test]
fn every_window_dialog_is_described_or_served_by_a_query() {
    for (file, answer) in WINDOW_DIALOGS {
        match answer {
            Dialogs(ids) => {
                for id in *ids {
                    assert!(dialog::find(id).is_some(), "{file}: dialog.describe does not know {id}");
                }
            }
            Query(id) => assert!(find_command(id).is_some(), "{file}: there is no query {id}"),
        }
    }
    // A dialog file added to the window needs a row above.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/src/dialogs");
    if root.is_dir() {
        let mut files = Vec::new();
        rust_files(&root, &root, &mut files);
        for file in &files {
            let listed = WINDOW_DIALOGS.iter().any(|(f, _)| f == file) || NOT_DIALOGS.contains(&file.as_str());
            assert!(listed, "{file} has no row: give its dialog to dialog.describe or name the query that serves it");
        }
    }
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
fn a_module_form_comes_from_its_manifest_and_refuses_an_int_out_of_range() {
    let mut s = with_module();
    let open = json!({"command": "plugin.runFilter", "params": {"id": "org.test.form"}, "glyphs": ["A"]});
    let d = run(&mut s, "dialog.describe", open.clone());
    assert_eq!(d["id"], "palette.pluginSections");
    assert_eq!(field(&d, "params.amount")["kind"], "integer");
    assert_eq!(field(&d, "params.amount")["max"], json!(10.0));
    assert_eq!(d["values"], json!({"params.amount": 3, "params.mode": "b", "params.glyph": false}));
    assert_eq!(d["needsTargets"], false);

    let mut over = open.clone();
    over["values"] = json!({"params.amount": 11});
    assert_eq!(errors(&run(&mut s, "dialog.check", over.clone())), ["params.amount"]);
    assert!(s.execute("dialog.params", &over).is_err());

    // A parameter named like a target stays apart from it.
    let mut set = open;
    set["values"] = json!({"params.amount": 7, "params.glyph": true});
    let p = run(&mut s, "dialog.params", set);
    assert_eq!(p["command"], "plugin.runFilter");
    assert_eq!(p["params"], json!({"id": "org.test.form", "glyphs": ["A"], "params": {"amount": 7, "mode": "b", "glyph": true}}));
    run(&mut s, "plugin.runFilter", p["params"].clone());

    let none = run(&mut s, "dialog.describe", json!({"command": "plugin.runFilter", "params": {"id": "org.test.form"}}));
    assert_eq!(none["needsTargets"], true);
    let wrong = json!({"command": "plugin.runFilter", "params": {"id": "org.test.form", "params": {"amount": 99}}});
    assert!(s.execute("dialog.describe", &wrong).is_err());
    assert!(s.execute("dialog.describe", &json!({"command": "plugin.runFilter", "params": {"id": "org.test.none"}})).is_err());
}

// ── Macros ──

#[test]
fn a_macro_argument_without_a_default_is_required() {
    let mut s = Session::with_document();
    let m = json!({
        "title": "Make Glyph",
        "args": {"name": {"type": "string"}, "count": {"type": "int", "min": 1, "max": 5, "default": 2}},
        "steps": [{"command": "glyph.newGlyph", "params": {"name": {"$arg": "name"}}}],
    });
    let open = json!({"command": "script.run", "params": {"macro": m}});
    let d = run(&mut s, "dialog.describe", open.clone());
    assert_eq!(d["title"], "Make Glyph");
    assert_eq!(field(&d, "args.name")["required"], true);
    assert_eq!(field(&d, "args.count").get("required"), None);
    assert_eq!(d["values"], json!({"args.name": null, "args.count": 2}));

    assert_eq!(errors(&run(&mut s, "dialog.check", open.clone())), ["args.name"]);
    assert!(s.execute("dialog.params", &open).is_err());

    let mut named = open;
    named["values"] = json!({"args.name": "x.alt"});
    let p = run(&mut s, "dialog.params", named);
    assert_eq!(p["command"], "script.run");
    assert_eq!(p["params"]["args"], json!({"name": "x.alt", "count": 2}));
    run(&mut s, "script.run", p["params"].clone());
    assert!(s.font().unwrap().glyph("x.alt").is_some());

    // A file is never read by its path to build a form.
    let by_path = json!({"command": "script.run", "params": {"macro": "/tmp/x.fcmacro"}});
    assert!(s.execute("dialog.describe", &by_path).is_err());
}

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
fn audit_and_match_dialogs_run_their_commands() {
    let mut s = Session::with_document();
    let audit = run(&mut s, "dialog.params", json!({"dialog": "dialog.auditKerningExceptions"}));
    assert_eq!(audit["params"], json!({"threshold": 0.0, "direction": "ltr", "fix": false}));
    let fix = run(&mut s, "dialog.params", json!({"dialog": "dialog.auditKerningExceptions", "button": "addExceptions"}));
    assert_eq!(fix["params"]["fix"], true);
    let master = s.font().unwrap().masters[0].id.clone();
    let one = run(&mut s, "dialog.params", json!({"dialog": "dialog.auditKerningExceptions", "values": {"master": master}}));
    assert_eq!(one["params"]["masters"], json!([master]));
    run(&mut s, "kerning.auditExceptions", one["params"].clone());

    let matched = run(&mut s, "dialog.params", json!({"dialog": "dialog.matchKerning"}));
    assert_eq!(matched["command"], "kerning.matchAcrossMasters");
    assert_eq!(matched["params"], json!({}));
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

#[test]
fn overlay_fonts_takes_source_rows_of_the_stated_shape() {
    let mut s = Session::with_document();
    let d = run(&mut s, "dialog.describe", json!({"command": "font.overlayFonts"}));
    assert_eq!(field(&d, "layers")["custom"], "overlaySources");
    assert!(field(&d, "layers")["row"]["font"].is_string(), "{d}");
    assert_eq!(d["values"]["layers"][0]["font"], glyphcraft_engine::doc_ref::of(s.doc().unwrap().id));

    for bad in [
        json!([]),
        json!([{"color": "#000000"}]),
        json!([{"font": 0, "opacity": 2}]),
        json!([{"font": 0, "scale": 0}]),
        json!([{"font": 0, "offset": [1]}]),
        json!([{"font": 0, "colour": "#000000"}]),
    ] {
        let checked = run(&mut s, "dialog.check", json!({"dialog": "dialog.overlayFonts", "values": {"layers": bad}}));
        assert_eq!(errors(&checked), ["layers"], "{bad}");
    }

    let rows = json!([{"font": 0, "color": "#FF0000", "master": null}, {"font": 0, "opacity": 0.5, "offset": [10, -10]}]);
    let p = run(&mut s, "dialog.params", json!({"dialog": "dialog.overlayFonts", "values": {"layers": rows, "glyphs": "A B"}}));
    assert_eq!(p["command"], "font.overlayFonts");
    assert!(p["params"].get("glyphs").is_none(), "{p}");
    assert!(p["params"]["layers"][0].get("master").is_none(), "{p}");
    run(&mut s, "font.overlayFonts", p["params"].clone());
    assert_eq!(s.documents().len(), 2);
}
