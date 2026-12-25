//! Compile state, diagnostics and the code editor's queries (Font Info › Features): the
//! font.features.compile, listErrors, applyFix, jumpToError, showErrorDetails, evaluateToken,
//! complete and previewName commands.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::cmd::features_check::check_context;
use glyphcraft_engine::cmd::features_targets::{all_targets, check_targets};
use glyphcraft_engine::feature_state::{SharedBuild, build_previews, compile_ahead};
use glyphcraft_engine::prelude::*;
use glyphcraft_engine::{EngineError, Session, work};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Runs a command that must be refused with a message holding `needle`, and checks that the font
/// is the very same pointer afterwards.
fn refused(s: &mut Session, id: &str, p: Value, needle: &str) {
    let before = Arc::clone(&s.doc().unwrap().font);
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{id} {p}: {message}"),
        other => panic!("{id} {p}: expected a refusal naming `{needle}`, got {other:?}"),
    }
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{id} {p}: a refused command changed the font");
}

fn set_code(s: &mut Session, kind: &str, name: &str, code: &str) {
    run(s, "font.features.setCode", json!({"kind": kind, "name": name, "code": code}));
}

fn code_of(s: &mut Session, kind: &str, name: &str) -> String {
    run(s, "font.features.get", json!({"kind": kind, "name": name}))["code"].as_str().unwrap().to_string()
}

/// The first error of the last compile.
fn first_error(result: &Value) -> &Value {
    result["diagnostics"].as_array().unwrap().iter().find(|d| d["severity"] == "error").unwrap_or_else(|| panic!("no error in {result}"))
}

#[test]
fn compile_reports_a_broken_feature_at_its_entry_and_range_and_keeps_the_state() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addClass", json!({"name": "Upper", "code": "A B"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;\nsub c by zzz;"}));
    let font = Arc::clone(&s.doc().unwrap().font);
    let undo = s.doc().unwrap().history.undo.len();

    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(r["ok"], false);
    assert_eq!(r["cached"], false);
    assert_eq!(r["preview"], false, "no preview font from code with errors");
    let e = first_error(&r);
    assert_eq!(e["message"], "glyph not in font");
    assert_eq!(e["entry"], json!({"kind": "feature", "name": "liga", "index": 0}));
    let range = e["range"].as_array().unwrap();
    let (start, end) = (range[0].as_u64().unwrap() as usize, range[1].as_u64().unwrap() as usize);
    assert_eq!(&"sub a by b;\nsub c by zzz;"[start..end], "zzz");
    assert_eq!((e["line"].clone(), e["column"].clone()), (json!(2), json!(10)));
    // Compile changes no font data and makes no undo step.
    assert!(Arc::ptr_eq(&font, &s.doc().unwrap().font));
    assert_eq!(s.doc().unwrap().history.undo.len(), undo);

    // fontInfo.features.inlineErrors: the sidebar's error flag and the error list.
    let list = run(&mut s, "font.features.list", json!({"kind": "feature"}));
    assert_eq!(list["entries"][0]["errors"], true);
    let errors = run(&mut s, "font.features.listErrors", json!({}));
    assert_eq!((errors["compiled"].clone(), errors["current"].clone(), errors["errors"].clone()), (json!(true), json!(true), json!(1)));
    let only_class = run(&mut s, "font.features.listErrors", json!({"kind": "class", "name": "Upper"}));
    assert_eq!(only_class["diagnostics"], json!([]));

    // The same code again reuses the result; force compiles it again.
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["cached"], true);
    assert_eq!(run(&mut s, "font.features.compile", json!({"force": true}))["cached"], false);

    // An edit makes the state stale; the corrected code compiles and lists its features
    // (features.menuNeedsCompile: the menu reads them from the state).
    set_code(&mut s, "feature", "liga", "sub a by b;\nsub c by d;");
    assert_eq!(run(&mut s, "font.features.listErrors", json!({}))["current"], false);
    let r = run(&mut s, "font.features.compile", json!({"master": "Regular"}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["master"], "m01");
    let liga = r["features"].as_array().unwrap().iter().find(|f| f["tag"] == "liga").unwrap_or_else(|| panic!("{r}"));
    assert_eq!(liga["table"], "GSUB");
    let state = s.feature_state().unwrap();
    assert!(state.is_current(&s, s.doc().unwrap()) && !state.has_errors());
    assert!(state.features.iter().any(|f| f.tag == "liga"));
}

#[test]
fn a_token_error_is_reported_at_the_token_and_a_token_edit_is_not_served_from_the_cache() {
    let mut s = Session::with_document();
    run(&mut s, "font.numbers.add", json!({"name": "shift", "values": {"m01": 10}}));
    run(&mut s, "font.features.addFeature", json!({"tag": "kern", "code": "pos a $missing;"}));
    let r = run(&mut s, "font.features.compile", json!({}));
    let e = first_error(&r);
    assert_eq!(e["entry"]["name"], "kern");
    assert_eq!(e["range"], json!([6, 14]), "{e}");

    set_code(&mut s, "feature", "kern", "pos a $shift;");
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], true);
    // The literal value gives the same compiled text; the stored code is new, so its result is
    // mapped again even when it is reused.
    set_code(&mut s, "feature", "kern", "pos a 10;");
    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!((r["ok"].clone(), r["cached"].clone()), (json!(true), json!(true)));
}

#[test]
fn each_fix_gives_code_that_compiles() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "f_i"}));

    // A glyph name in the wrong case.
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by F_I;"}));
    let r = run(&mut s, "font.features.compile", json!({}));
    let e = first_error(&r).clone();
    assert_eq!(e["fixes"], json!(["Replace `F_I` with `f_i`"]));
    let undo = s.doc().unwrap().history.undo.len();
    let fixed = run(&mut s, "font.features.applyFix", json!({"error": e["id"]}));
    assert_eq!(fixed["code"], "sub f i by f_i;");
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1, "a fix is one undo step");
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], true);

    // A missing semicolon, before a comment.
    set_code(&mut s, "feature", "liga", "sub f i by f_i # ligature\n");
    let r = run(&mut s, "font.features.compile", json!({}));
    let e = first_error(&r).clone();
    assert_eq!(e["fixes"], json!(["Insert a semicolon"]), "{r}");
    run(&mut s, "font.features.applyFix", json!({"error": e["id"], "fix": 0}));
    assert_eq!(code_of(&mut s, "feature", "liga"), "sub f i by f_i; # ligature\n");
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], true);

    // A class used before its entry: the entry moves up.
    run(&mut s, "font.features.addClass", json!({"name": "Both", "code": "@Lower A"}));
    run(&mut s, "font.features.addClass", json!({"name": "Lower", "code": "a b"}));
    let r = run(&mut s, "font.features.compile", json!({}));
    let e = first_error(&r).clone();
    assert_eq!(e["entry"]["name"], "Both");
    assert_eq!(e["fixes"], json!(["Move the class @Lower before @Both"]), "{r}");
    run(&mut s, "font.features.applyFix", json!({"error": e["id"]}));
    let classes = run(&mut s, "font.features.list", json!({"kind": "class"}));
    let names: Vec<&str> = classes["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Lower", "Both"]);
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["ok"], true);
}

#[test]
fn fixes_and_error_queries_refuse_what_they_cannot_do() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by zzz;"}));
    refused(&mut s, "font.features.applyFix", json!({"error": 0}), "not been compiled");
    refused(&mut s, "font.features.jumpToError", json!({"kind": "feature", "name": "liga"}), "not been compiled");
    run(&mut s, "font.features.compile", json!({}));
    refused(&mut s, "font.features.applyFix", json!({"error": 0}), "has no fix");
    refused(&mut s, "font.features.applyFix", json!({"error": 7}), "no error 7");
    refused(&mut s, "font.features.showErrorDetails", json!({"error": 0, "kind": "feature", "name": "calt"}), "no feature `calt`");

    set_code(&mut s, "feature", "liga", "sub a by B_;");
    run(&mut s, "font.features.compile", json!({}));
    set_code(&mut s, "feature", "liga", "sub a by b;");
    refused(&mut s, "font.features.applyFix", json!({"error": 0}), "changed since the last compile");
    refused(&mut s, "font.features.jumpToError", json!({"kind": "feature", "name": "liga"}), "changed since the last compile");

    // Automatic code is read-only, also where it is compiled as it is stored.
    set_code(&mut s, "feature", "liga", "sub f i by F;\nsub a by b");
    s.edit("automatic", |font| {
        Arc::make_mut(&mut font.features).features.iter_mut().for_each(|e| e.automatic = true);
        Arc::make_mut(&mut font.info).params.set("Update Features", glyphcraft_model::plist::Value::Bool(false));
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.features.compile", json!({}));
    let id = first_error(&r)["id"].clone();
    refused(&mut s, "font.features.applyFix", json!({"error": id}), "generated automatically");
}

/// An automatic entry that an export writes anew, or leaves out, is no error, and takes nothing from the place of an
/// error in the code after it.
#[test]
fn an_error_in_hand_written_code_keeps_its_place_beside_outdated_automatic_code() {
    let mut s = Session::with_document();
    s.edit("code", |font| {
        let entry =
            |name: &str, code: &str, automatic| glyphcraft_model::Snippet { name: name.into(), code: code.into(), automatic, ..Default::default() };
        // The font has no `gone_gone`, so an export writes no `dlig`.
        Arc::make_mut(&mut font.features).features =
            vec![entry("dlig", "sub gone gone by gone_gone;\n", true), entry("calt", "sub a by b;\nsub c by zzz;", false)];
        Ok(())
    })
    .unwrap();
    let stored = Arc::clone(&s.doc().unwrap().font);
    let at = |d: &Value| (d["entry"].clone(), d["line"].clone(), d["column"].clone());
    let calt = json!({"kind": "feature", "name": "calt", "index": 1});
    for cached in [false, true] {
        let r = run(&mut s, "font.features.compile", json!({"targets": "all"}));
        assert_eq!((&r["errors"], &r["cached"]), (&json!(1), &json!(cached)), "{r}");
        assert_eq!(at(first_error(&r)), (calt.clone(), json!(2), json!(10)));
        assert_eq!(r["targetDiagnostics"], json!([]), "the check of every build finds the same error at the same place");
    }
    let r = run(&mut s, "font.features.check", json!({"kind": "feature", "name": "calt", "code": "\n\nsub c by zzz;"}));
    assert_eq!((&r["errors"], at(first_error(&r))), (&json!(1), (calt, json!(3), json!(10))), "{r}");
    assert!(Arc::ptr_eq(&stored, &s.doc().unwrap().font));
}

#[test]
fn jump_to_error_and_details_point_at_the_faulty_code() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "calt", "code": "sub a by b;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "# ligatures\n  sub a by nope;"}));
    run(&mut s, "font.features.compile", json!({}));
    let jump = run(&mut s, "font.features.jumpToError", json!({"kind": "feature", "name": "liga"}));
    assert_eq!(jump["entry"], json!({"kind": "feature", "name": "liga", "index": 1}));
    assert_eq!((jump["line"].clone(), jump["column"].clone()), (json!(2), json!(12)));
    refused(&mut s, "font.features.jumpToError", json!({"kind": "feature", "name": "calt"}), "found nothing");

    let details = run(&mut s, "font.features.showErrorDetails", json!({"error": jump["id"]}));
    let text = details["details"].as_str().unwrap();
    assert!(text.starts_with("Error in feature `liga`, line 2, column 12: glyph not in font"), "{text}");
    assert!(text.ends_with("\n  sub a by nope;\n           ^^^^"), "{text}");
}

#[test]
fn details_of_a_compile_the_font_moved_on_from_name_no_place() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "# ligatures\n  sub a by nope;"}));
    // A null `instance` is an absent one.
    run(&mut s, "font.features.compile", json!({"instance": null}));
    run(&mut s, "font.features.setCode", json!({"kind": "feature", "name": "liga", "code": "sub a by b;"}));
    let details = run(&mut s, "font.features.showErrorDetails", json!({"error": 0}));
    let text = details["details"].as_str().unwrap();
    assert!(text.starts_with("Error in feature `liga`: glyph not in font"), "{text}");
    assert_eq!(details["current"], json!(false));
}

#[test]
fn evaluate_token_gives_numbers_and_glyph_lists() {
    let mut s = Session::with_document();
    run(&mut s, "font.numbers.add", json!({"name": "tracking", "values": {"m01": 10}}));
    let r = run(&mut s, "font.features.evaluateToken", json!({"token": "$tracking"}));
    assert_eq!(r, json!({"token": "$tracking", "master": "m01", "kind": "number", "value": 10}));
    assert_eq!(run(&mut s, "font.features.evaluateToken", json!({"token": "${tracking * 2 + 1}"}))["value"], 21);
    let r = run(&mut s, "font.features.evaluateToken", json!({"token": "$[name == \"b\" OR name == \"a\"]"}));
    assert_eq!(r["glyphs"], json!(["a", "b"]));
    refused(&mut s, "font.features.evaluateToken", json!({"token": "$nothing"}), "nothing");
    refused(&mut s, "font.features.evaluateToken", json!({"token": "$tracking", "master": "Bold"}), "no master `Bold`");
}

#[test]
fn complete_offers_glyphs_classes_lookups_and_numbers_by_position() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "f_i"}));
    run(&mut s, "font.features.addClass", json!({"name": "Upper", "code": "A B"}));
    run(&mut s, "font.features.addPrefix", json!({"code": "lookup Smallcaps { sub a by A; } Smallcaps;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by f"}));
    let labels = |s: &mut Session, code: &str| -> Vec<String> {
        let r = run(s, "font.features.complete", json!({"kind": "feature", "name": "liga", "position": code.len(), "code": code}));
        r["completions"].as_array().unwrap().iter().map(|c| c["label"].as_str().unwrap().to_string()).collect()
    };
    // The stored code when no text is given.
    let r = run(&mut s, "font.features.complete", json!({"kind": "feature", "name": "liga", "position": 12}));
    assert_eq!(r["completions"][0], json!({"label": "f", "kind": "glyph", "replace": [11, 12]}));
    assert!(labels(&mut s, "sub f i by f").contains(&"f_i".to_string()));
    assert_eq!(labels(&mut s, "sub @Up"), ["@Upper"]);
    assert_eq!(labels(&mut s, "lookup Sm"), ["Smallcaps"]);
    run(&mut s, "font.numbers.add", json!({"name": "tracking"}));
    assert_eq!(labels(&mut s, "pos a $tr"), ["$tracking"]);
    refused(&mut s, "font.features.complete", json!({"kind": "feature", "name": "liga", "position": 99}), "not a character boundary");
}

#[test]
fn complete_offers_no_name_that_only_a_disabled_entry_defines() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addClass", json!({"name": "Upper", "code": "A B"}));
    run(&mut s, "font.features.addPrefix", json!({"code": "lookup Smallcaps { sub a by A; } Smallcaps;"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f by f;"}));
    let labels = |s: &mut Session, kind: &str, code: &str| -> Vec<String> {
        let name = if kind == "feature" { "liga" } else { "" };
        let p = json!({"kind": kind, "name": name, "index": 0, "position": code.len(), "code": code});
        let r = run(s, "font.features.complete", p);
        r["completions"].as_array().unwrap().iter().map(|c| c["label"].as_str().unwrap().to_string()).collect()
    };
    let prefix = s.font().unwrap().features.prefixes[0].name.clone();
    let entries = json!([{"kind": "class", "name": "Upper"}, {"kind": "prefix", "name": prefix}]);
    run(&mut s, "font.features.setDisabled", json!({"entries": entries, "disabled": true}));
    assert!(labels(&mut s, "feature", "sub @Up").is_empty());
    assert!(labels(&mut s, "feature", "lookup Sm").is_empty());
}

#[test]
fn preview_name_shows_a_disabled_class_only_when_nothing_else_has_its_name() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addClass", json!({"name": "Upper", "code": "A B"}));
    run(&mut s, "font.features.setDisabled", json!({"entries": [{"kind": "class", "name": "Upper"}], "disabled": true}));
    let preview = |s: &mut Session| run(s, "font.features.previewName", json!({"name": "@Upper"}))["glyphs"].clone();
    assert_eq!(preview(&mut s), json!(["A", "B"]));
    run(&mut s, "font.features.addPrefix", json!({"code": "@Upper = [c];"}));
    assert_eq!(preview(&mut s), json!(["c"]));
}

#[test]
fn preview_name_lists_a_glyph_or_the_members_of_a_class() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addClass", json!({"name": "Lower", "code": "a b"}));
    run(&mut s, "font.features.addClass", json!({"name": "Mixed", "code": "@Lower A missing @Lower"}));
    let r = run(&mut s, "font.features.previewName", json!({"name": "@Mixed"}));
    assert_eq!(r, json!({"kind": "class", "name": "Mixed", "glyphs": ["a", "b", "A"], "unknown": ["missing"]}));
    let r = run(&mut s, "font.features.previewName", json!({"name": "a"}));
    assert_eq!(r, json!({"kind": "glyph", "name": "a", "unicodes": ["0061"], "export": true}));
    refused(&mut s, "font.features.previewName", json!({"name": "nothing"}), "no glyph or class");
}

/// Classes that prefix code defines and `markClass` classes preview their members (a mark class
/// with each statement's anchor), a class entry reaches into them, and a lookup name previews its
/// first rules.
#[test]
fn preview_name_resolves_code_classes_mark_classes_and_lookups() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb"}));
    let prefix = "@Pre = [a b];\nmarkClass [acutecomb] <anchor 0 500> @TOP;\nlookup Smallcaps {\n    sub a by A;\n} Smallcaps;\n";
    run(&mut s, "font.features.addPrefix", json!({"code": prefix}));
    run(&mut s, "font.features.addClass", json!({"name": "Mixed", "code": "@Pre A"}));
    let r = run(&mut s, "font.features.previewName", json!({"name": "@Pre"}));
    assert_eq!(r, json!({"kind": "class", "name": "Pre", "glyphs": ["a", "b"], "unknown": []}));
    let r = run(&mut s, "font.features.previewName", json!({"name": "@Mixed"}));
    assert_eq!(r["glyphs"], json!(["a", "b", "A"]));
    let r = run(&mut s, "font.features.previewName", json!({"name": "@TOP"}));
    assert_eq!(r["glyphs"], json!(["acutecomb"]));
    assert_eq!(r["anchors"], json!([{"glyphs": ["acutecomb"], "anchor": "<anchor 0 500>"}]));
    let r = run(&mut s, "font.features.previewName", json!({"name": "Smallcaps"}));
    assert_eq!(r, json!({"kind": "lookup", "name": "Smallcaps", "rules": ["sub a by A;"], "more": false}));
}

/// Many classes and many short feature entries: completion collects names in time linear in the
/// font, and a class naming every other class is walked through one lookup per name.
#[test]
fn completion_and_class_preview_stay_fast_on_many_classes_and_entries() {
    const N: usize = 50_000;
    let mut s = Session::with_document();
    s.edit("many entries", |font| {
        let features = Arc::make_mut(&mut font.features);
        let mut all = String::new();
        for i in 0..N {
            features.classes.push(glyphcraft_model::Snippet { name: format!("c{i}"), code: "a".into(), ..Default::default() });
            all.push_str(&format!("@c{i} "));
            let code = if i % 2 == 0 { String::new() } else { ";".to_string() };
            features.features.push(glyphcraft_model::Snippet { name: "liga".into(), code, ..Default::default() });
        }
        features.classes.push(glyphcraft_model::Snippet { name: "All".into(), code: all, ..Default::default() });
        Ok(())
    })
    .unwrap();
    let started = std::time::Instant::now();
    let r = run(&mut s, "font.features.complete", json!({"kind": "feature", "name": "liga", "index": 1, "position": 4, "code": "sub "}));
    assert!(!r["completions"].as_array().unwrap().is_empty(), "{r}");
    let r = run(&mut s, "font.features.previewName", json!({"name": "@All"}));
    assert_eq!((r["glyphs"].clone(), r["unknown"].clone()), (json!(["a"]), json!([])));
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "took {:?}", started.elapsed());
}

/// A document whose `liga` feature includes `rules.fea` from a fresh folder named `name`.
fn including_session(name: &str) -> (Session, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-feature-cache-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rules.fea"), "sub a by b;\n").unwrap();
    let font = Session::with_document().font().unwrap().clone();
    let mut s = Session::new();
    s.add_document(font, Some(dir.join("Font.glyphcraft"))).unwrap();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "include(rules.fea);"}));
    (s, dir)
}

/// Compiles and returns whether the last compile was reused; `preview` says whether the preview
/// font must have been built.
fn compile_cached(s: &mut Session, preview: bool) -> bool {
    let r = run(s, "font.features.compile", json!({}));
    assert_eq!(r["ok"], json!(true), "{r}");
    if preview {
        assert_eq!(r["preview"], json!(true), "{r}");
    }
    r["cached"].as_bool().unwrap()
}

/// File › Export reads the files the feature code includes from the source's folder, as
/// font.compile does: the instance is built, with the included rule in GSUB.
#[test]
fn export_static_reads_includes_from_the_source_folder() {
    let (mut s, dir) = including_session("export");
    let ttf = dir.join("out").join("Font.ttf");
    let r = run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    assert_eq!(r["skipped"], json!([]), "{r}");
    let listed = run(&mut s, "layout.listFeatures", json!({"font": ttf}));
    let features = listed["features"].as_array().unwrap();
    assert!(features.iter().any(|f| f["feature"] == "liga" && f["table"] == "GSUB"), "{listed}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// For a designspace, the code editor's compile reads includes from the folder of its first UFO,
/// as export does, not from the designspace's own folder.
#[test]
fn a_designspace_compile_reads_includes_beside_its_first_ufo() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-feature-designspace-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("masters")).unwrap();
    std::fs::write(dir.join("masters/rules.fea"), "sub a by b;\n").unwrap();
    let designspace = dir.join("Family.designspace");
    std::fs::write(&designspace, r#"<designspace format="5.0"><sources><source filename="masters/A.ufo"/></sources></designspace>"#).unwrap();
    let font = Session::with_document().font().unwrap().clone();
    let mut s = Session::new();
    s.add_document(font, Some(designspace)).unwrap();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "include(rules.fea);"}));
    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(r["ok"], json!(true), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reused compile follows the files the code includes.
#[test]
fn a_reused_compile_follows_included_files() {
    let (mut s, dir) = including_session("includes");
    assert!(!compile_cached(&mut s, false));
    assert!(compile_cached(&mut s, false));
    std::fs::write(dir.join("rules.fea"), "sub a by c;\nsub b by d;\n").unwrap();
    assert!(!compile_cached(&mut s, false), "an included file changed");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The preview font of a reused compile is built again after an edit elsewhere in the document
/// (outlines and widths are not in the code).
#[test]
fn a_reused_compile_rebuilds_the_preview_after_other_edits() {
    let (mut s, dir) = including_session("preview");
    let preview = |s: &Session| s.feature_state_of(s.doc().unwrap().id).unwrap().preview.clone().unwrap();
    assert!(!compile_cached(&mut s, true));
    let first = preview(&s);
    run(&mut s, "font.numbers.add", json!({"name": "gap", "values": {"m01": 1}}));
    assert!(compile_cached(&mut s, true), "the code and glyph order are the same");
    let rebuilt = preview(&s);
    assert!(!Arc::ptr_eq(&first, &rebuilt), "the preview of an older revision was served");
    assert!(compile_cached(&mut s, true));
    assert!(Arc::ptr_eq(&rebuilt, &preview(&s)), "the same revision reuses its preview");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The cache key follows an included file outside the document's folder, as the compiler reads
/// it, skips an absolute path, which the compiler refuses, and a large included file stops the
/// compile from being reused.
#[test]
fn a_reused_compile_follows_includes_outside_the_folder_and_caps_what_it_reads() {
    let root = std::env::temp_dir().join(format!("glyphcraft-feature-cache-outside-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("source");
    std::fs::create_dir_all(&dir).unwrap();
    let outside = root.join("outside.fea");
    std::fs::write(&outside, "sub a by b;\n").unwrap();
    let absolute = root.join("absolute.fea");
    let big = "# filler\n".repeat(600_000);
    std::fs::write(&absolute, &big).unwrap();
    let font = Session::with_document().font().unwrap().clone();
    let mut s = Session::new();
    s.add_document(font, Some(dir.join("Font.glyphcraft"))).unwrap();
    let code = format!("include(../outside.fea);\n# include({})\n", absolute.to_str().unwrap());
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": code}));
    let cached = |s: &mut Session| run(s, "font.features.compile", json!({}))["cached"].as_bool().unwrap();
    assert!(!cached(&mut s));
    assert!(cached(&mut s), "an absolute path is not read for the key");
    std::fs::write(&outside, "sub a by c;\nsub b by d;\n").unwrap();
    assert!(!cached(&mut s), "a file outside the folder is in the key");

    std::fs::write(dir.join("inside.fea"), &big).unwrap();
    run(&mut s, "font.features.addFeature", json!({"tag": "calt", "code": "include(inside.fea);"}));
    assert!(!cached(&mut s));
    assert!(!cached(&mut s), "more included bytes than the key reads");
    let _ = std::fs::remove_dir_all(&root);
}

/// What a linked file includes is looked for beside the link, where the compiler reads it, and not beside the file the
/// link leads to: a change there is found.
#[cfg(unix)]
#[test]
fn a_change_beside_a_linked_include_is_compiled() {
    let root = std::env::temp_dir().join(format!("glyphcraft-feature-beside-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("source");
    std::fs::create_dir_all(dir.join("parts")).unwrap();
    std::fs::create_dir_all(root.join("shared")).unwrap();
    std::fs::write(root.join("shared/all.fea"), "include(more.fea);\n").unwrap();
    std::os::unix::fs::symlink(root.join("shared/all.fea"), dir.join("parts/all.fea")).unwrap();
    std::fs::write(dir.join("parts/more.fea"), "sub a by b;\n").unwrap();
    let font = Session::with_document().font().unwrap().clone();
    let mut s = Session::new();
    s.add_document(font, Some(dir.join("Font.glyphcraft"))).unwrap();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "include(parts/all.fea);"}));
    let mut compile = || run(&mut s, "font.features.compile", json!({}));
    assert_eq!(compile()["ok"], json!(true));
    assert_eq!(compile()["cached"], json!(true));
    std::fs::write(dir.join("parts/more.fea"), "sub a by nothing.like.it;\n").unwrap();
    let after = compile();
    assert_eq!(after["ok"], json!(false), "{after}");
    let _ = std::fs::remove_dir_all(&root);
}

/// A link to the folder it stands in gives every included file ever new names. The compiler stops at its deepest include, and
/// so does the look at the files: the refused compile is kept like any other, and a change is found.
#[cfg(unix)]
#[test]
fn a_link_to_its_own_folder_does_not_stop_the_reuse_of_a_compile() {
    let root = std::env::temp_dir().join(format!("glyphcraft-feature-link-loop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::os::unix::fs::symlink(&root, root.join("again")).unwrap();
    std::fs::write(root.join("all.fea"), "include(again/all.fea);\n").unwrap();
    let font = Session::with_document().font().unwrap().clone();
    let mut s = Session::new();
    s.add_document(font, Some(root.join("Font.glyphcraft"))).unwrap();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "include(all.fea);"}));
    let mut compile = || run(&mut s, "font.features.compile", json!({}));
    assert_eq!(compile()["ok"], json!(false));
    assert_eq!(compile()["cached"], json!(true));
    std::fs::write(root.join("all.fea"), "sub a by b;\n").unwrap();
    let after = compile();
    assert_eq!((&after["ok"], &after["cached"]), (&json!(true), &json!(false)), "{after}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Under a read root, an include whose first candidate (from the root file's folder) is outside
/// the root and whose second (from the including file's folder) is inside reads the second.
#[test]
fn a_confined_compile_reads_the_allowed_candidate_of_an_include() {
    use glyphcraft_engine::file_access::{AutomationRoots, confine};
    let root = std::env::temp_dir().join(format!("glyphcraft-feature-candidates-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("source");
    std::fs::create_dir_all(dir.join("inc/deep")).unwrap();
    std::fs::write(root.join("x.fea"), "# outside\n").unwrap();
    std::fs::write(dir.join("inc/x.fea"), "# inside\n").unwrap();
    std::fs::write(dir.join("inc/deep/a.fea"), "sub a by b;\ninclude(../x.fea);\n").unwrap();
    let roots = AutomationRoots::new(Some(&dir), None).unwrap().unwrap();
    let font = Session::with_document().font().unwrap().clone();
    let mut s = Session::new();
    s.add_document(font, Some(dir.join("Font.glyphcraft"))).unwrap();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "include(inc/deep/a.fea);"}));
    let r = confine(Some(&roots), || run(&mut s, "font.features.compile", json!({})));
    assert_eq!(r["ok"], json!(true), "{r}");
    let r = confine(Some(&roots), || run(&mut s, "font.features.compile", json!({})));
    assert_eq!(r["cached"], json!(true), "{r}");
    let _ = std::fs::remove_dir_all(&root);
}

/// With automation roots in force, an include that climbs out of the read root is refused with a
/// message; one inside it is read.
#[test]
fn a_confined_compile_refuses_an_include_outside_the_read_root() {
    use glyphcraft_engine::file_access::{AutomationRoots, confine};
    let root = std::env::temp_dir().join(format!("glyphcraft-feature-confined-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("source");
    std::fs::create_dir_all(dir.join("features")).unwrap();
    std::fs::write(root.join("outside.fea"), "sub a by b;\n").unwrap();
    std::fs::write(dir.join("features/inside.fea"), "sub a by b;\n").unwrap();
    let roots = AutomationRoots::new(Some(&dir), None).unwrap().unwrap();
    let font = Session::with_document().font().unwrap().clone();
    let mut s = Session::new();
    s.add_document(font, Some(dir.join("Font.glyphcraft"))).unwrap();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "include(features/../features/inside.fea);"}));
    let r = confine(Some(&roots), || run(&mut s, "font.features.compile", json!({})));
    assert_eq!(r["ok"], json!(true), "{r}");
    run(&mut s, "font.features.addFeature", json!({"tag": "calt", "code": "include(../outside.fea);"}));
    let r = confine(Some(&roots), || run(&mut s, "font.features.compile", json!({})));
    assert_eq!(r["ok"], json!(false), "{r}");
    assert!(first_error(&r)["message"].as_str().unwrap().contains("may not be read"), "{r}");
    // Without roots, the same include is read.
    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(r["ok"], json!(true), "{r}");
    let _ = std::fs::remove_dir_all(&root);
}

/// An include that names a named pipe does not stop the compile: opening it would wait for a
/// writer forever.
#[cfg(unix)]
#[test]
fn an_included_named_pipe_is_not_opened() {
    let (mut s, dir) = including_session("fifo");
    std::fs::remove_file(dir.join("rules.fea")).unwrap();
    let made = std::process::Command::new("mkfifo").arg(dir.join("rules.fea")).status().unwrap();
    assert!(made.success());
    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(r["ok"], json!(false), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// How many times the feature compiler has run on this thread.
fn compiles() -> u64 {
    glyphcraft_engine::fea::compiles_on_this_thread()
}

/// The preview build kept for the active document's revision and `master`.
fn kept(s: &Session, master: &str) -> Option<Arc<SharedBuild>> {
    let doc = s.doc().unwrap();
    s.preview_builds().get(doc.id, doc.revision, master, s.includes_seen(doc).key)
}

/// One edit, one run of the feature compiler: `font.features.compile` takes its diagnostics,
/// Edit View's font and Text Preview's font from one build and keeps the build; it takes a
/// build Text Preview already made of the same revision without compiling.
#[test]
fn one_edit_runs_the_feature_compiler_once() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    let before = compiles();
    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!((r["ok"].clone(), r["preview"].clone(), r["cached"].clone()), (json!(true), json!(true), json!(false)), "{r}");
    assert_eq!(compiles() - before, 1, "one compile for the state and both preview fonts");
    let state = s.feature_state().unwrap();
    let master = state.master.clone();
    let build = kept(&s, &master).unwrap();
    let fonts = build.result.as_ref().unwrap();
    assert!(Arc::ptr_eq(state.preview.as_ref().unwrap(), &fonts.gsub_only), "Edit View shapes with the kept build");

    let before = compiles();
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["cached"], true);
    assert_eq!(compiles() - before, 0, "the same code is not compiled again");

    // An edit, then a build of the new revision such as Text Preview makes.
    set_code(&mut s, "feature", "liga", "sub a by c;");
    let doc = s.doc().unwrap();
    let options =
        glyphcraft_engine::compile::Options { glyph_data: glyphcraft_engine::compile::DataRef(Some(s.glyph_data().unwrap())), ..Default::default() };
    let made = build_previews(&doc.font, &master, &options).map(Arc::new).map_err(Arc::new);
    let made_preview = made.as_ref().unwrap().gsub_only.clone();
    s.preview_builds().put(SharedBuild {
        doc: doc.id,
        revision: doc.revision,
        master: master.clone(),
        includes: s.includes_seen(doc).key,
        result: made,
    });
    let before = compiles();
    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!((r["ok"].clone(), r["cached"].clone()), (json!(true), json!(false)), "{r}");
    assert_eq!(compiles() - before, 0, "the build of this revision is taken");
    assert!(Arc::ptr_eq(s.feature_state().unwrap().preview.as_ref().unwrap(), &made_preview));

    let before = compiles();
    run(&mut s, "font.features.compile", json!({"force": true}));
    assert_eq!(compiles() - before, 1, "force compiles again");
}

/// The build holds the compiled code: Edit View's font has the substitutions only, Text
/// Preview's font adds the generated kerning, and the state lists the code's features, not the
/// generated ones.
#[test]
fn the_preview_fonts_hold_the_compiled_code() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    run(&mut s, "kerning.setPair", json!({"left": "A", "right": "B", "value": -50}));
    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(r["ok"], true, "{r}");
    let tags = |r: &Value| {
        r["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| format!("{}:{}", f["tag"].as_str().unwrap(), f["table"].as_str().unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(tags(&r), ["liga:GSUB"], "the code's features only");
    let state = s.feature_state().unwrap();
    let build = kept(&s, &state.master).unwrap();
    let fonts = build.result.as_ref().unwrap();
    let listed = |f: &glyphcraft_engine::compile::preview::PreviewFont| f.features.iter().map(|f| (f.tag.to_string(), f.table)).collect::<Vec<_>>();
    use glyphcraft_engine::fea::LayoutTable::{Gpos, Gsub};
    assert_eq!(listed(&fonts.gsub_only), [("liga".to_string(), Gsub)]);
    assert!(listed(&fonts.full).contains(&("liga".to_string(), Gsub)));
    assert!(listed(&fonts.full).contains(&("kern".to_string(), Gpos)), "{:?}", listed(&fonts.full));
    assert_eq!(fonts.full.glyph_order, fonts.gsub_only.glyph_order);
    assert!(fonts.gsub_only.bytes.len() < fonts.full.bytes.len(), "no GPOS in Edit View's font");
}

/// A compile that fails keeps the fallbacks: code with errors gives the errors at their entry,
/// no preview font and a failed build Text Preview shows the reason of; a build that fails
/// outside the code (two glyphs with one code point) still gives the code's own diagnostics and
/// the reason Edit View has no font.
#[test]
fn a_failed_compile_keeps_the_fallbacks_of_the_preview() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by zzz;"}));
    let before = compiles();
    let r = run(&mut s, "font.features.compile", json!({}));
    assert!(compiles() - before <= 1);
    assert_eq!((r["ok"].clone(), r["preview"].clone()), (json!(false), json!(false)), "{r}");
    let e = first_error(&r);
    assert_eq!((e["message"].clone(), e["entry"]["name"].clone()), (json!("glyph not in font"), json!("liga")));
    assert_eq!(e["range"], json!([9, 12]));
    let master = s.feature_state().unwrap().master.clone();
    assert!(kept(&s, &master).unwrap().result.is_err());

    let mut font = Session::with_document().font().unwrap().clone();
    font.glyph_mut("B").unwrap().unicodes = vec![0x41];
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!((r["ok"].clone(), r["preview"].clone()), (json!(true), json!(false)), "{r}");
    assert!(r["previewMessage"].as_str().is_some_and(|m| !m.is_empty()), "{r}");
    assert!(r["features"].as_array().unwrap().iter().any(|f| f["tag"] == "liga"), "{r}");
}

fn corpus() -> std::path::PathBuf {
    std::env::var_os("GLYPHCRAFT_CORPUS")
        .map_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), std::path::PathBuf::from)
}

/// Measure: from a feature edit to the compile state and both preview fonts ready, on Inter
/// Roman. "Before" runs the steps as separate compiles (the code on its own, Edit View's font,
/// Text Preview's font); "after" runs `font.features.compile`, whose build Text Preview takes.
/// `cargo test --release -p glyphcraft-engine --test engine feature_compile::measure_ -- --ignored --nocapture`
#[test]
#[ignore = "corpus measure"]
fn measure_edit_to_preview_on_inter() {
    use glyphcraft_engine::compile::preview::{PreviewKind, layout_font_with};
    use glyphcraft_engine::features::{MasterValues, Target, assemble};
    use std::time::{Duration, Instant};
    let path = corpus().join("inter/src/Inter-Roman.glyphspackage");
    if !path.is_dir() {
        eprintln!("corpus not fetched: skipped");
        return;
    }
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    run(&mut s, "font.features.addFeature", json!({"tag": "zfcm", "code": "sub a by b;"}));
    let master = s.font().unwrap().masters.first().unwrap().id.clone();
    let data = s.glyph_data().unwrap();
    // Inter's feature code includes files from beside the source, as the command reads them.
    let include_dir = glyphcraft_engine::io::feature_dir(&path);
    let options = glyphcraft_engine::compile::Options {
        glyph_data: glyphcraft_engine::compile::DataRef(Some(data.clone())),
        feature_dir: include_dir.clone(),
        ..Default::default()
    };
    const ROUNDS: u32 = 3;
    let (mut before, mut after) = (Duration::ZERO, Duration::ZERO);
    for round in 0..ROUNDS {
        set_code(&mut s, "feature", "zfcm", if round % 2 == 0 { "sub b by a;" } else { "sub a by b;" });
        let font = s.font().unwrap().clone();
        let t = Instant::now();
        let values = MasterValues::new(&font, &data, &master).unwrap();
        let assembly = assemble(&font, &font.features, &Target::Master(master.clone()), &values).unwrap();
        let mut names = vec![".notdef".to_string()];
        names.extend(font.glyphs.iter().filter(|g| g.export && g.name != ".notdef").map(|g| g.name.clone()));
        let order = glyphcraft_engine::fea::GlyphOrder::new(names).unwrap();
        let files = match &include_dir {
            Some(dir) => assembly.files.clone().with_include_dir(dir.clone()),
            None => assembly.files.clone(),
        };
        let code = glyphcraft_engine::fea::compile(&glyphcraft_engine::fea::CompileRequest::new(&files, &order));
        assert!(code.is_ok(), "{:?}", code.err());
        layout_font_with(&font, &master, PreviewKind::GsubOnly, &options).unwrap();
        layout_font_with(&font, &master, PreviewKind::Full, &options).unwrap();
        before += t.elapsed();

        let t = Instant::now();
        let r = run(&mut s, "font.features.compile", json!({"master": master}));
        assert!(kept(&s, &master).unwrap().result.is_ok());
        after += t.elapsed();
        assert_eq!((r["ok"].clone(), r["cached"].clone()), (json!(true), json!(false)), "{r}");
    }
    println!("edit to compile state and preview fonts on Inter Roman, mean of {ROUNDS}: before {:?}, after {:?}", before / ROUNDS, after / ROUNDS);
}

/// When the code includes more files than the cache key can follow, a compile at the same
/// revision reads the included files again rather than taking the build kept for Text Preview.
#[test]
fn a_compile_whose_includes_are_not_keyed_reads_them_again() {
    let (mut s, dir) = including_session("unkeyed");
    // Names in a comment count towards the key's limit; the file that changes comes after them.
    let names: String = (0..300).map(|i| format!("# include(missing{i}.fea)\n")).collect();
    // In the feature code itself: fea-rs reads an include inside an included file at top level.
    std::fs::write(dir.join("last.fea"), "sub a by b;\n").unwrap();
    set_code(&mut s, "feature", "liga", &format!("{names}include(last.fea);\n"));
    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(r["ok"], json!(true), "{r}");
    std::fs::write(dir.join("last.fea"), "sub a by nosuchglyph;\n").unwrap();
    let r = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(r["ok"], json!(false), "the changed file is read again: {r}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_compile_inside_a_rolled_back_batch_is_not_current_after_a_later_edit() {
    // The batch compiles code that never survives: its last step fails, so the font and its
    // revision go back. A different edit afterwards must not count that compile as current, or
    // listErrors and applyFix would serve diagnostics of a font that never existed.
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    let failing = s.execute(
        "command.batch",
        &json!({"steps": [
            {"command": "font.features.setCode", "params": {"kind": "feature", "name": "liga", "code": "sub c by zzz;"}},
            {"command": "font.features.compile", "params": {}},
            {"command": "spacing.setWidth", "params": {"glyphs": ["no.such.glyph"], "value": 640}},
        ]}),
    );
    assert!(failing.is_err(), "{failing:?}");
    assert_eq!(code_of(&mut s, "feature", "liga"), "sub a by b;");
    set_code(&mut s, "feature", "liga", "sub a by c;");
    let errors = run(&mut s, "font.features.listErrors", json!({}));
    assert_eq!(errors["current"], false, "{errors}");
    assert!(!s.feature_state().unwrap().is_current(&s, s.doc().unwrap()));
}

#[test]
fn an_error_survives_a_node_move_and_goes_with_a_code_or_glyph_set_edit() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by zzz;"}));
    assert_eq!(run(&mut s, "font.features.compile", json!({}))["errors"], 1);
    // An outline edit leaves the compiler's input alone: the diagnostics stay, with their fixes and sidebar mark.
    run(&mut s, "path.addRectangle", json!({"glyph": "a", "x": 10, "y": 10, "width": 100, "height": 100}));
    let errors = run(&mut s, "font.features.listErrors", json!({}));
    assert_eq!((errors["current"].clone(), errors["errors"].clone()), (json!(true), json!(1)), "{errors}");
    assert_eq!(run(&mut s, "font.features.list", json!({"kind": "feature"}))["entries"][0]["errors"], true);
    // A new exporting glyph changes the glyph order.
    run(&mut s, "glyph.newGlyph", json!({"name": "zzz"}));
    assert_eq!(run(&mut s, "font.features.listErrors", json!({}))["current"], false);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(run(&mut s, "font.features.listErrors", json!({}))["current"], true);
    set_code(&mut s, "feature", "liga", "sub a by zzz; ");
    assert_eq!(run(&mut s, "font.features.listErrors", json!({}))["current"], false);
}

#[test]
fn check_reports_the_drafts_line_and_range_and_changes_nothing() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    run(&mut s, "font.features.compile", json!({}));
    let font = Arc::clone(&s.doc().unwrap().font);
    let state = s.feature_state().unwrap();
    let draft = "sub a by b;\nsub c by qqq;";
    let r = run(&mut s, "font.features.check", json!({"kind": "feature", "name": "liga", "code": draft}));
    assert_eq!((r["ok"].clone(), r["errors"].clone()), (json!(false), json!(1)), "{r}");
    let e = first_error(&r);
    assert_eq!(e["entry"], json!({"kind": "feature", "name": "liga", "index": 0}));
    let range = e["range"].as_array().unwrap();
    let (start, end) = (range[0].as_u64().unwrap() as usize, range[1].as_u64().unwrap() as usize);
    assert_eq!(&draft[start..end], "qqq");
    assert_eq!((e["line"].clone(), e["column"].clone()), (json!(2), json!(10)));
    // Nothing changed: the font, the stored code and the last compile.
    assert!(Arc::ptr_eq(&font, &s.doc().unwrap().font));
    assert_eq!(code_of(&mut s, "feature", "liga"), "sub a by b;");
    assert!(Arc::ptr_eq(&state, &s.feature_state().unwrap()));
    assert_eq!(run(&mut s, "font.features.check", json!({"kind": "feature", "name": "liga", "code": "sub a by b;"}))["ok"], true);
    let big = "#".repeat(glyphcraft_engine::cmd::features_check::MAX_DRAFT_BYTES + 1);
    refused(&mut s, "font.features.check", json!({"kind": "feature", "name": "liga", "code": big}), "`code`");
}

/// An instance compile applies the instance's feature parameters as export does: a broken Replace Feature reports its
/// line against that parameter, and the master compile is unaffected.
#[test]
fn an_instance_compile_reports_a_broken_replace_feature_at_its_parameter() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    run(&mut s, "font.instance.add", json!({"styleName": "Bold"}));
    let value = "liga; sub a by b;\nsub c by zzz;";
    run(&mut s, "font.customParameters.add", json!({"scope": "instance", "targets": ["Bold"], "name": "Replace Feature", "value": value}));
    let font = Arc::clone(&s.doc().unwrap().font);
    let r = run(&mut s, "font.features.compile", json!({"instance": {"name": "Bold"}}));
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(r["instance"], "Bold");
    let d = first_error(&r);
    assert_eq!(d["param"], json!({"name": "Replace Feature", "index": 0}), "{d}");
    assert_eq!(d["line"], 2, "{d}");
    assert!(Arc::ptr_eq(&font, &s.doc().unwrap().font), "an instance compile changes nothing");
    let master = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(master["ok"], true, "{master}");
}

/// Regular at 400 and Bold at 700 with a number value `gap` of -100 and 100, and the instance Middle between them, where
/// `gap` is zero.
fn two_masters() -> Session {
    use glyphcraft_engine::model::{Axis, Font, Glyph, GlyphTable, Instance, NumberDef};
    let mut f = Font::new("Targets Sans");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    f.numbers = vec![NumberDef { name: "gap".into(), ..Default::default() }].into();
    let mut masters = (*f.masters).clone();
    masters[0].name = "Regular".into();
    masters[0].location = PerAxis::as_read(vec![400.0]);
    masters[0].number_values = glyphcraft_model::Keyed::as_read(vec![-100.0]);
    let mut bold = masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    bold.location = PerAxis::as_read(vec![700.0]);
    bold.number_values = glyphcraft_model::Keyed::as_read(vec![100.0]);
    masters.push(bold);
    f.masters = Arc::new(masters);
    let glyphs = f
        .glyphs
        .iter()
        .map(|g| {
            let mut g = Glyph::clone(g);
            let mut layer = g.layers[0].clone();
            layer.id = "m02".into();
            layer.master = "m02".into();
            g.layers.push(layer);
            Arc::new(g)
        })
        .collect();
    f.glyphs = GlyphTable::from_glyphs(glyphs);
    Arc::make_mut(&mut f.instances).push(Instance {
        name: "Middle".into(),
        location: PerAxis::as_read(vec![550.0]),
        exports: true,
        ..Default::default()
    });
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

/// The target diagnostics of the last compile, as (message, targets).
fn by_target(s: &mut Session) -> Vec<(String, Vec<String>)> {
    let listed = run(s, "font.features.listErrors", json!({}));
    let list = listed["targetDiagnostics"].as_array().unwrap().clone();
    list.iter()
        .map(|d| {
            let names = d["targets"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect();
            (d["message"].as_str().unwrap().to_string(), names)
        })
        .collect()
}

/// An instance away from the masters has the parameters of the origin master, so its automatic code is compiled as
/// stored where that master says so: the check finds what the export does, for every master as the origin.
#[test]
fn an_instance_between_the_masters_takes_update_features_from_the_origin() {
    use glyphcraft_compile::{CompileError, Flavour, Options, compile};
    use glyphcraft_engine::cmd::features_targets::CheckTarget;
    use glyphcraft_model::Target;
    use glyphcraft_model::plist::{Str, Value as Plist};
    for (origin, as_stored) in [("m01", true), ("m02", false)] {
        let mut s = two_masters();
        s.edit("outdated code", |font| {
            let code = "sub gone gone by gone_gone;".into();
            Arc::make_mut(&mut font.features).features =
                vec![glyphcraft_model::Snippet { name: "dlig".into(), code, automatic: true, ..Default::default() }];
            Arc::make_mut(&mut font.masters)[0].params.set("Update Features", Plist::Bool(false));
            Arc::make_mut(&mut font.info).params.set("Variable Font Origin", Plist::String(Str::new(origin)));
            Ok(())
        })
        .unwrap();
        let font = Arc::clone(&s.doc().unwrap().font);
        let found = check_targets(&font, &font.features, &check_context(&s).unwrap(), vec![CheckTarget::Instance(0)]).unwrap().found;
        assert_eq!(found.iter().any(|d| d.found.diagnostic.is_error()), as_stored, "{origin}: {found:?}");
        let export = compile(&font, &Target::Instance(0), Flavour::TrueType, &Options::default());
        assert_eq!(matches!(export, Err(CompileError::Features(_))), as_stored, "{origin}: {:?}", export.err());
    }
}

/// Targets whose code assembles to the same text compile once; the variable font, whose values vary, apart.
#[test]
fn equal_targets_compile_once() {
    let mut s = two_masters();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    let r = run(&mut s, "font.features.compile", json!({"targets": "all"}));
    assert_eq!(r["targets"], json!(["master Regular", "master Bold", "instance Middle", "variable font"]), "{r}");
    assert_eq!(r["targetsCompiled"], 2, "{r}");
    assert_eq!((r["ok"].clone(), r["targetErrors"].clone()), (json!(true), json!(0)), "{r}");
}

/// P12.layout.1: the standard variable syntax compiles for every target, each static one at its own location; code
/// that is wrong at one location is reported for the targets there.
#[test]
fn variable_syntax_is_checked_at_each_static_target() {
    let mut s = two_masters();
    // The instance's weight class is its location, so the axis keeps the masters' range.
    s.edit("weight class", |font| {
        Arc::make_mut(&mut font.instances)[0].weight_class = Some(glyphcraft_engine::model::StyleClass::Number(550.0));
        Ok(())
    })
    .unwrap();
    let set = "conditionset heavy {\n  wght 600 700;\n} heavy;\n";
    run(&mut s, "font.features.addPrefix", json!({"name": "sets", "code": format!("{set}variation rvrn heavy {{\n  sub a by b;\n}} rvrn;")}));
    run(&mut s, "font.features.addFeature", json!({"tag": "cpsp", "code": "pos a (<0 0 10 0> wght=700:<0 0 30 0>);"}));
    let r = run(&mut s, "font.features.compile", json!({"targets": "all"}));
    assert_eq!((r["ok"].clone(), r["targetErrors"].clone()), (json!(true), json!(0)), "{r}");
    let r = run(&mut s, "font.features.check", json!({"kind": "feature", "name": "cpsp", "code": "pos a (10 wght=700:40);"}));
    assert_eq!(r["ok"], true, "{r}");

    // Negative at Bold only.
    run(&mut s, "font.features.addPrefix", json!({"name": "metrics", "code": "table OS/2 {\n  winAscent (700 wght=700:-1000);\n} OS/2;"}));
    run(&mut s, "font.features.compile", json!({"targets": "all"}));
    let found = by_target(&mut s);
    let negative = found.iter().find(|(message, _)| message.contains("cannot be negative")).unwrap_or_else(|| panic!("{found:?}"));
    assert!(negative.1.iter().any(|t| t == "master Bold"), "{found:?}");
    assert!(!negative.1.iter().any(|t| t == "master Regular"), "{found:?}");
}

/// A value at a named location, the name defined in another entry, is checked at each target's own location.
#[test]
fn a_value_at_a_named_location_is_checked_at_each_static_target() {
    let mut s = two_masters();
    // The instance's weight class is its location, so the axis keeps the masters' range.
    s.edit("weight class", |font| {
        Arc::make_mut(&mut font.instances)[0].weight_class = Some(glyphcraft_engine::model::StyleClass::Number(550.0));
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.features.addPrefix", json!({"name": "places", "code": "locationDef wght=700 @bold;"}));
    run(&mut s, "font.features.addPrefix", json!({"name": "metrics", "code": "table OS/2 {\n  winAscent (700 @bold:-1000);\n} OS/2;"}));
    run(&mut s, "font.features.compile", json!({"targets": "all"}));
    let found = by_target(&mut s);
    let negative = found.iter().find(|(message, _)| message.contains("cannot be negative")).unwrap_or_else(|| panic!("{found:?}"));
    assert!(negative.1.iter().any(|t| t == "master Bold"), "{found:?}");
    assert!(!negative.1.iter().any(|t| t == "master Regular"), "{found:?}");
}

/// The check of every target goes with the names of the number values, which variable code may use.
#[test]
fn a_renamed_number_drops_the_check_of_every_target() {
    let mut s = two_masters();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    run(&mut s, "font.features.compile", json!({"targets": "all"}));
    s.edit("date", |font| {
        Arc::make_mut(&mut font.info).date = Some("2026-01-02 03:04:05 +0000".into());
        Ok(())
    })
    .unwrap();
    assert!(s.target_check().is_some(), "the code does not read the date");
    s.edit("number", |font| {
        font.numbers.edit()[0].name = "space".into();
        Ok(())
    })
    .unwrap();
    assert!(s.target_check().is_none());
}

/// A cancelled check of every target gives nothing, nor does the compile ahead that asked for it, and its stopped build
/// is not kept for others.
#[test]
fn a_cancelled_check_of_every_target_gives_nothing() {
    let mut s = two_masters();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    let cx = check_context(&s).unwrap();
    let (id, revision, font) = s.active().map(|d| (d.id, d.revision, Arc::clone(&d.font))).unwrap();
    let master = font.masters[0].id.clone();
    let token = work::Token::new();
    assert!(token.cancel());
    let builds = s.preview_builds();
    work::with(token, None, || {
        let found = check_targets(&font, &font.features, &cx, all_targets(&font));
        assert!(matches!(found, Err(EngineError::Cancelled)), "{found:?}");
        assert!(compile_ahead(&font, id, revision, &master, &cx, None, &builds, true).is_none());
    });
    assert!(builds.get(id, revision, &master, cx.includes_key).is_none());
    assert!(compile_ahead(&font, id, revision, &master, &cx, None, &builds, true).is_some_and(|c| c.targets.is_some()));
}

/// The window compiles ahead for the person; a request inside the automation roots does not get what that read outside.
#[test]
fn a_compile_ahead_without_roots_is_not_served_inside_them() {
    use glyphcraft_engine::file_access::{AutomationRoots, confine};

    let dir = std::env::temp_dir().join(format!("glyphcraft-engine-ahead-{}", std::process::id()));
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(dir.join("outside.fea"), "sub a by b;\n").unwrap();
    let mut s = two_masters();
    run(&mut s, "file.saveAs", json!({"path": root.join("Mine.glyphcraft")}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "include(../outside.fea);"}));
    let cx = check_context(&s).unwrap();
    let (id, revision, font) = s.active().map(|d| (d.id, d.revision, Arc::clone(&d.font))).unwrap();
    let ahead = compile_ahead(&font, id, revision, &font.masters[0].id, &cx, None, &s.preview_builds(), false).unwrap();
    assert!(ahead.reader.is_free() && ahead.state.diagnostics.is_empty(), "{:?}", ahead.state.diagnostics);
    s.keep_ahead_compile(ahead);
    let roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    let asked = confine(roots.as_ref(), || run(&mut s, "font.features.compile", json!({})));
    assert_eq!(asked["ok"], json!(false), "{asked}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An error inside `#ifdef VARIABLE` is the variable font's alone, and a jump to the entry finds it; the check of a draft
/// finds it too.
#[test]
fn an_error_in_a_variable_block_is_the_variable_fonts() {
    let mut s = two_masters();
    let code = "sub a by b;\n#ifdef VARIABLE\nsub c by zzz;\n#endif";
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
    set_code(&mut s, "feature", "liga", code);
    let r = run(&mut s, "font.features.compile", json!({"targets": "all"}));
    assert_eq!((r["ok"].clone(), r["errors"].clone(), r["targetErrors"].clone()), (json!(false), json!(0), json!(1)), "{r}");
    assert_eq!(by_target(&mut s), vec![("glyph not in font".to_string(), vec!["variable font".to_string()])]);
    let jump = run(&mut s, "font.features.jumpToError", json!({"kind": "feature", "name": "liga"}));
    let range = jump["range"].as_array().unwrap();
    let (start, end) = (range[0].as_u64().unwrap() as usize, range[1].as_u64().unwrap() as usize);
    assert_eq!(&code[start..end], "zzz", "{jump}");
    // The check stays with the code it read.
    set_code(&mut s, "feature", "liga", "sub a by b;");
    assert!(by_target(&mut s).is_empty());

    let draft = json!({"kind": "feature", "name": "liga", "code": code, "targets": "all"});
    let checked = run(&mut s, "font.features.check", draft);
    assert_eq!(checked["errors"], 1, "{checked}");
    assert_eq!(checked["diagnostics"][0]["targets"], json!(["variable font"]), "{checked}");
    refused(&mut s, "font.features.check", json!({"kind": "feature", "name": "liga", "code": code, "targets": ["nothing"]}), "`targets`");
}

/// A token's value in every build, at an instance by name and by a glyph's interpolated width; a predicate lists glyphs.
#[test]
fn a_tokens_value_is_given_for_each_master_and_instance() {
    let mut s = two_masters();
    s.edit("width", |font| {
        let mut a = font.glyphs.get_mut("a").unwrap();
        a.layers[0].width = 500.0;
        a.layers[1].width = 600.0;
        Ok(())
    })
    .unwrap();
    let values = |s: &mut Session, token: &str| -> Vec<(String, Value)> {
        let r = run(s, "font.features.evaluateToken", json!({"token": token, "targets": "all"}));
        r["targets"].as_array().unwrap().iter().map(|t| (t["name"].as_str().unwrap().to_string(), t["value"].clone())).collect()
    };
    let named = |regular: i64, bold: i64, middle: i64| {
        vec![("master Regular".to_string(), json!(regular)), ("master Bold".to_string(), json!(bold)), ("instance Middle".to_string(), json!(middle))]
    };
    assert_eq!(values(&mut s, "$gap"), named(-100, 100, 0));
    assert_eq!(values(&mut s, "${a:width * 2}"), named(1000, 1200, 1100));
    let r = run(&mut s, "font.features.evaluateToken", json!({"token": "${a:width}", "instance": "Middle"}));
    assert_eq!(r, json!({"token": "${a:width}", "instance": 0, "kind": "number", "value": 550}));
    let r = run(&mut s, "font.features.evaluateToken", json!({"token": "$[name == \"a\"]", "instance": 0, "targets": "all"}));
    assert_eq!(r, json!({"token": "$[name == \"a\"]", "instance": 0, "kind": "glyphs", "glyphs": ["a"]}));
    // A token with no value at one build still shows the others'.
    let r = run(&mut s, "font.features.evaluateToken", json!({"token": "${gap / gap}", "targets": "all"}));
    assert_eq!(r["targets"][1]["value"], 1, "{r}");
    assert!(r["targets"][2]["problem"].is_string(), "{r}");
    refused(&mut s, "font.features.evaluateToken", json!({"token": "$gap", "targets": ["variable"]}), "expandCode");
}

/// P12.layout.3: tokens and predicates read the anchors a composite inherits, property tokens
/// vary in the variable font, and an instance's text tokens are interpolated.
#[test]
fn tokens_read_inherited_anchors_and_instances() {
    use glyphcraft_engine::model::{Anchor, Component, Shape};
    let mut s = two_masters();
    s.edit("composite", |font| {
        let masters = [(0, 500.0, 100.0), (1, 600.0, 200.0)];
        let mut a = font.glyphs.get_mut("a").unwrap();
        for (i, width, x) in masters {
            a.layers[i].width = width;
            a.layers[i].anchors.push(Anchor::new("top", x, 600.0));
        }
        drop(a);
        let mut b = font.glyphs.get_mut("b").unwrap();
        for (i, width, _) in masters {
            b.layers[i].width = width + 20.0;
            b.layers[i].shapes.push(Shape::Component(Component::new("a", 10.0, 0.0)));
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.features.evaluateToken", json!({"token": "${b:anchors.top.x}", "master": "Bold"}));
    assert_eq!(r["value"], 210, "{r}");
    let r = run(&mut s, "font.features.evaluateToken", json!({"token": "$[layer.anchors.top.x > 105]"}));
    assert_eq!(r["glyphs"], json!(["b"]), "{r}");

    run(&mut s, "font.features.addFeature", json!({"tag": "cpsp", "code": "pos a 10;"}));
    set_code(&mut s, "feature", "cpsp", "pos a ${b:width};");
    let r = run(&mut s, "font.features.expandCode", json!({"target": {"variable": true}}));
    let code = r["code"].as_str().unwrap();
    assert!(code.contains(":520 ") && code.contains(":620)"), "{code}");

    let r = run(&mut s, "font.expandTextTokens", json!({"text": "{{{gap}}} {{{a:width}}}", "instance": "Middle"}));
    assert_eq!(r["text"], "0 550", "{r}");
}

/// The expanded code of an instance and of the variable font; with the generated features it is what an export compiles.
#[test]
fn code_expands_for_an_instance_and_the_variable_font() {
    let mut s = two_masters();
    run(&mut s, "font.features.addFeature", json!({"tag": "cpsp", "code": "pos a 10;"}));
    set_code(&mut s, "feature", "cpsp", "pos a ${gap + 5};\n#ifdef VARIABLE\npos b 7;\n#endif");
    let code = |s: &mut Session, params: Value| run(s, "font.features.expandCode", params)["code"].as_str().unwrap().to_string();
    let middle = code(&mut s, json!({"target": {"instance": "Middle"}}));
    assert!(middle.contains("pos a 5;") && !middle.contains("pos b"), "{middle}");
    let variable = code(&mut s, json!({"target": {"variable": true}}));
    assert!(variable.contains("pos b 7;"), "{variable}");
    let exported = code(&mut s, json!({"target": {"instance": 0}, "includeImplicit": true}));
    let plan = run(&mut s, "font.compilePlan", json!({"formats": ["ttf"], "instances": ["Middle"], "sections": ["outputs", "features"]}));
    assert_eq!(plan["outputs"][0]["features"], json!(exported), "{plan}");
    refused(&mut s, "font.features.expandCode", json!({"target": {"instance": "Nowhere"}}), "target.instance");
    refused(&mut s, "font.features.expandCode", json!({"target": {"master": "Bold", "variable": true}}), "one of");
}

/// A token that fails at one instance, and a parameter that breaks one instance's code, name that instance.
#[test]
fn a_token_or_parameter_that_fails_at_an_instance_names_it() {
    let mut s = two_masters();
    run(&mut s, "font.features.addFeature", json!({"tag": "cpsp", "code": "pos a 10;"}));
    set_code(&mut s, "feature", "cpsp", "pos a ${gap/gap};");
    run(&mut s, "font.features.compile", json!({"targets": "all"}));
    let found = by_target(&mut s);
    assert!(found.iter().any(|(_, targets)| *targets == ["instance Middle"]), "{found:?}");

    set_code(&mut s, "feature", "cpsp", "pos a 10;");
    let value = "liga; sub a by zzz;";
    run(&mut s, "font.customParameters.add", json!({"scope": "instance", "targets": ["Middle"], "name": "Add Feature", "value": value}));
    run(&mut s, "font.features.compile", json!({"targets": [{"instance": {"name": "Middle"}}]}));
    let r = run(&mut s, "font.features.compile", json!({"targets": "all"}));
    let d = &r["targetDiagnostics"][0];
    assert_eq!((d["entry"].clone(), d["targets"].clone()), (Value::Null, json!(["instance Middle"])), "{r}");
    assert!(d["message"].as_str().unwrap().starts_with("liga: "), "{d}");
}

/// A glyph that does not export gets its production name from its code point: with one it did not have, the same code is
/// compiled anew.
#[test]
fn a_code_point_of_a_glyph_that_does_not_export_makes_the_last_compile_out_of_date() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "strange"}));
    s.edit("no export", |font| {
        font.glyph_mut("strange")?.export = false;
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "sub uni0431 by b;\nsub a by b;"}));
    let before = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(before["ok"], json!(false), "no glyph has that name yet: {before}");
    s.edit("code point", |font| {
        font.glyph_mut("strange")?.unicodes = vec![0x0431];
        Ok(())
    })
    .unwrap();
    assert!(!s.feature_state().unwrap().is_current(&s, s.doc().unwrap()));
    let after = run(&mut s, "font.features.compile", json!({}));
    assert_eq!((&after["ok"], &after["cached"]), (&json!(true), &json!(false)), "{after}");
}

#[test]
fn feature_code_may_name_a_glyph_by_its_production_name() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "be-cy"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "ss01", "code": "sub uni0431 by b;"}));
    let listed = run(&mut s, "font.features.listErrors", json!({}));
    assert_eq!(listed["errors"], 0, "{listed}");
    let compiled = run(&mut s, "font.features.compile", json!({}));
    assert_eq!(compiled["errors"], 0, "{compiled}");
    assert!(compiled["features"].as_array().unwrap().iter().any(|f| f["tag"] == "ss01"), "{compiled}");
}
