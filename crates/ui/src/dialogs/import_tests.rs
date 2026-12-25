//! The import dialogs give the font their command gives, and Cancel changes nothing.

use std::path::PathBuf;
use std::sync::Arc;

use craft::host::Host;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Layer};
use glyphcraft_window::tabs::TabAct;
use serde_json::{Value, json};

use crate::app::{APP, GlyphCraftApp, Msg};
use crate::control;

fn call(app: &mut GlyphCraftApp, method: &str, params: Value) -> Value {
    control::dispatch(app, method, &params).unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn font(app: &GlyphCraftApp) -> Arc<Font> {
    app.session.doc().unwrap().font.clone()
}

fn undo_steps(app: &GlyphCraftApp) -> usize {
    app.session.doc().unwrap().history.undo.len()
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-import-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn plain() -> GlyphCraftApp {
    GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()))
}

/// Masters Regular and m02 Bold; A drawn on the first; A–V −40 on the first and −70 on m02.
fn two_masters() -> GlyphCraftApp {
    let mut app = plain();
    app.session
        .edit("setup", |font| {
            let mut m = font.default_master()?.clone();
            m.id = "m02".into();
            m.name = "Bold".into();
            Arc::make_mut(&mut font.masters).push(m);
            Ok(())
        })
        .unwrap();
    app.session.execute("glyph.newGlyph", &json!({"name": "A"})).ok();
    app.session.execute("glyph.newGlyph", &json!({"name": "V"})).ok();
    app.session
        .edit("layers", |font| {
            for i in 0..font.glyphs.len() {
                if let Some(mut g) = font.glyphs.get_mut_at(i)
                    && !g.layers.iter().any(|l| l.master == "m02")
                {
                    let width = g.layers.first().map_or(500.0, |l| l.width);
                    g.layers.push(Layer::new("m02", width));
                }
            }
            Ok(())
        })
        .unwrap();
    app.session.execute("path.addRectangle", &json!({"glyph": "A", "x": 100, "y": 0, "width": 400, "height": 700})).unwrap();
    app.session.execute("kerning.setPair", &json!({"left": "A", "right": "V", "value": -40})).unwrap();
    app.session.execute("kerning.setPair", &json!({"left": "A", "right": "V", "value": -70, "master": "m02"})).unwrap();
    app
}

#[test]
fn the_metrics_file_tab_opens_on_the_current_master_and_equals_the_command() {
    let dir = temp("metrics");
    let file = dir.join("Regular.tsv");
    let text = two_masters().session.execute("file.exportMetrics", &json!({"format": "metrics"})).unwrap()["text"].as_str().unwrap().to_string();
    std::fs::write(&file, text).unwrap();

    let mut app = two_masters();
    app.tab(TabAct::Master("m02".into()));
    let before = font(&app);
    let opened = form_open(&mut app, json!({"command": "file.importMetrics"}));
    assert_eq!(opened["dialog"], "dialog.importMetricsFile", "the menu item opens the file tab");
    assert_eq!(opened["tabs"][1]["id"], "dialog.importMetricsFont");
    assert_eq!(opened["captions"]["ok"], "Import");
    assert_eq!(opened["fields"][0]["kind"], "openFile");
    assert_eq!(opened["params"]["master"], "m02", "the current master");
    assert_eq!(opened["params"]["glyphs"], json!([]), "Selected Glyphs off: every glyph");
    call(&mut app, "ui.dialog.set", json!({"field": "file", "value": file}));
    call(&mut app, "ui.click", json!({"id": "cancel"}));
    assert!(Arc::ptr_eq(&font(&app), &before), "Cancel changes nothing");

    form_open(&mut app, json!({"dialog": "dialog.importMetricsFile"}));
    call(&mut app, "ui.dialog.set", json!({"field": "file", "value": file}));
    call(&mut app, "ui.dialog.set", json!({"field": "importMetrics", "value": true}));
    let shown = call(&mut app, "ui.dialog.set", json!({"field": "mode", "value": "rsbAndWidth"}));
    assert_eq!(shown["params"]["importMetrics"], "rsbAndWidth");
    let steps = undo_steps(&app);
    call(&mut app, "ui.dialog.confirm", json!({}));
    assert_eq!(undo_steps(&app), steps + 1, "one undo step");

    let mut direct = two_masters();
    let params = json!({"file": file, "master": "m02", "importKerning": true, "importKerningGroups": true, "importMetrics": "rsbAndWidth", "keepAlignedComponents": false, "glyphs": []});
    direct.session.execute("file.importMetrics", &params).unwrap();
    assert!(font(&app).same_as(&font(&direct)), "the dialog gives the font the command gives");
    let _ = std::fs::remove_dir_all(&dir);
}

fn form_open(app: &mut GlyphCraftApp, params: Value) -> Value {
    crate::dialogs::form::open_command(app, &params).unwrap()
}

#[test]
fn import_features_equals_the_command() {
    let dir = temp("features");
    let file = dir.join("features.fea");
    std::fs::write(&file, "languagesystem DFLT dflt;\n\n@Upper = [A B];\n\nfeature smcp {\n  sub a by A;\n} smcp;\n").unwrap();
    let mut app = plain();
    let opened = form_open(&mut app, json!({"command": "file.importFeatures"}));
    assert_eq!(opened["dialog"], "dialog.importFeatures");
    call(&mut app, "ui.dialog.set", json!({"field": "file", "value": file}));
    let done = call(&mut app, "ui.dialog.confirm", json!({}));
    assert_eq!(done["result"]["counts"], json!({"prefixes": 1, "classes": 1, "features": 1}));
    let mut direct = plain();
    direct.session.execute("file.importFeatures", &json!({"file": file})).unwrap();
    assert_eq!(app.session.font().unwrap().features, direct.session.font().unwrap().features);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file that names glyphs the font does not have changes nothing until its list was seen.
#[test]
fn features_for_missing_glyphs_come_in_after_a_list_of_them() {
    let dir = temp("foreign-features");
    let file = dir.join("foreign.fea");
    std::fs::write(&file, "feature liga {\n  sub f i by f_i;\n} liga;\n\nfeature smcp {\n  sub a by A;\n} smcp;\n").unwrap();
    let mut app = plain();
    let before = app.session.font().unwrap().features.clone();
    form_open(&mut app, json!({"command": "file.importFeatures"}));
    call(&mut app, "ui.dialog.set", json!({"field": "file", "value": file}));
    call(&mut app, "ui.dialog.confirm", json!({}));
    assert_eq!(app.session.font().unwrap().features, before, "nothing is imported yet");
    let asked = call(&mut app, "ui.dialog.inspect", json!({}));
    assert_eq!(asked["dialog"], "dialog.importFeaturesMissingGlyphs");
    assert_eq!(asked["params"]["onMissingGlyphs"], "leaveOut");
    call(&mut app, "ui.dialog.confirm", json!({}));
    let names: Vec<String> = app.session.font().unwrap().features.features.iter().map(|f| f.name.clone()).collect();
    assert_eq!(names, ["smcp"], "the rule for f_i stays out");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A feature the font has too changes nothing until it was asked about, together with the glyphs the font lacks.
#[test]
fn a_feature_the_font_has_is_asked_about_before_the_import() {
    let dir = temp("same-features");
    let file = dir.join("other.fea");
    std::fs::write(&file, "feature liga {\n  sub f i by f_i;\n  sub a by A;\n} liga;\n").unwrap();
    let mut app = plain();
    app.session.execute("font.features.addFeature", &json!({"tag": "liga", "code": "sub A by a;"})).unwrap();
    let before = app.session.font().unwrap().features.clone();
    form_open(&mut app, json!({"command": "file.importFeatures"}));
    call(&mut app, "ui.dialog.set", json!({"field": "file", "value": file}));
    call(&mut app, "ui.dialog.confirm", json!({}));
    assert_eq!(app.session.font().unwrap().features, before, "nothing is imported yet");
    let asked = call(&mut app, "ui.dialog.inspect", json!({}));
    assert_eq!((&asked["params"]["onMissingGlyphs"], &asked["params"]["onSameTag"]), (&json!("leaveOut"), &json!("replace")));
    call(&mut app, "ui.dialog.confirm", json!({}));
    let codes: Vec<String> = app.session.font().unwrap().features.features.iter().map(|f| f.code.trim().to_string()).collect();
    assert_eq!(codes, ["sub a by A;"], "one entry, the file's");
    assert_eq!(app.status, "Import Features: replaced liga");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Only what the run asked about is asked: this one brings code in whatever glyphs it names, as it does by itself.
#[test]
fn a_run_that_asked_about_features_alone_is_not_asked_about_glyphs() {
    let mut app = plain();
    app.session.execute("font.features.addFeature", &json!({"tag": "liga", "code": "sub A by a;"})).unwrap();
    let request = json!({"text": "feature liga {\n  sub f i by f_i;\n} liga;\n", "onSameTag": "ask"});
    let reply = app.session.execute("file.importFeatures", &request).unwrap();
    let given = super::ask_about_features(&request, &reply).unwrap();
    assert_eq!((&given["onMissingGlyphs"], given.get("onSameTag")), (&json!("keep"), None));
    let fields = super::question_fields(&mut app.session, &given).unwrap();
    let keys: Vec<&str> = fields.iter().map(|field| field.key.as_str()).collect();
    assert_eq!(keys, ["same", "onSameTag"]);
}

/// OK waits for the file a dialog reads, and not for one it can do without: another source, typed rules, an optional
/// CMap. Confirming before that names the field in plain words.
#[test]
fn ok_waits_until_a_needed_file_is_chosen() {
    let mut app = plain();
    let can = |app: &GlyphCraftApp| app.dialogs.open.as_ref().unwrap().can_confirm();
    // A dialog, its file field, and the field and value that make the file unneeded.
    type Case = (&'static str, &'static str, Option<(&'static str, Value)>);
    let rows: &[Case] = &[
        ("dialog.importFeatures", "file", None),
        ("dialog.importMetrics", "file", None),
        ("dialog.importKerningFile", "path", None),
        ("dialog.importKerning", "path", None),
        ("dialog.compareWithFile", "path", None),
        ("dialog.editGlyphData", "path", None),
        ("dialog.renameGlyphsByNamelist", "file", Some(("source", json!("nice")))),
        ("dialog.buildFromConstructions", "path", Some(("rules", json!("Aacute=A+acute")))),
    ];
    for (dialog, file, without) in rows {
        form_open(&mut app, json!({"dialog": dialog}));
        assert!(!can(&app), "{dialog} opens with no file");
        let refused = crate::dialogs::form::confirm(&mut app).unwrap_err();
        assert!(refused.contains("choose a file") && !refused.contains('`'), "{dialog}: {refused}");
        call(&mut app, "ui.dialog.set", json!({"field": file, "value": "/nowhere/font.txt"}));
        assert!(can(&app), "{dialog} has a file");
        if let Some((key, value)) = without {
            call(&mut app, "ui.dialog.set", json!({"field": file, "value": ""}));
            assert!(!can(&app), "{dialog} lost its file");
            call(&mut app, "ui.dialog.set", json!({"field": key, "value": value}));
            assert!(can(&app), "{dialog} needs no file with {key}");
        }
        crate::dialogs::form::cancel(&mut app).unwrap();
    }
    form_open(&mut app, json!({"dialog": "dialog.convertToCid"}));
    assert!(can(&app), "the CMap file is optional");
}

#[test]
fn an_import_with_files_for_missing_glyphs_asks_and_add_glyphs_adds_them() {
    let dir = temp("outlines");
    let path = dir.join("newglyph.svg");
    std::fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000"><rect x="0" y="0" width="100" height="800"/></svg>"#)
        .unwrap();
    let file = path.to_string_lossy().into_owned();

    let mut app = plain();
    app.run_now(Msg::run("file.importOutlines", json!({"files": [file]})), false).unwrap();
    let asked = call(&mut app, "ui.dialog.inspect", json!({}));
    assert_eq!(asked["dialog"], "dialog.importOutlinesMissingGlyph", "the import's result asks the question");
    assert_eq!(asked["captions"], json!({"ok": "Add Glyphs", "cancel": "Skip"}));
    assert_eq!(asked["params"]["files"], json!([file]));
    call(&mut app, "ui.dialog.confirm", json!({}));
    assert!(app.session.font().unwrap().glyph("newglyph").is_some(), "Add Glyphs created the glyph");

    let mut skipped = plain();
    skipped.run_now(Msg::run("file.importOutlines", json!({"files": [file]})), false).unwrap();
    call(&mut skipped, "ui.dialog.cancel", json!({}));
    assert!(skipped.session.font().unwrap().glyph("newglyph").is_none(), "Skip leaves the file out");
    let _ = std::fs::remove_dir_all(&dir);
}
