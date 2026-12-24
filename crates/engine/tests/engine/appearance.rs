//! The settings screen's data, the resolved appearance and the licences.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::Value as Plist;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

#[test]
fn the_schema_places_every_preference_on_the_screen() {
    let mut s = Session::new();
    let schema = run(&mut s, "settings.schema", json!({}));
    let sections = schema["sections"].as_array().unwrap();
    let ids: Vec<&str> = sections.iter().filter_map(|x| x["id"].as_str()).collect();
    assert_eq!(
        ids,
        ["updates", "userSettings", "appearance", "editing", "export", "sampleStrings", "languages", "wordLists", "sharing", "addons", "shortcuts"]
    );
    assert_eq!(sections[0]["built"], false);
    assert!(sections[0]["reason"].as_str().is_some_and(|r| !r.is_empty()));
    let settings = schema["settings"].as_array().unwrap();
    for e in settings {
        assert!(e["label"].as_str().is_some_and(|l| !l.is_empty()), "{e}");
        assert!(e["help"].as_str().is_some_and(|l| !l.is_empty()), "{e}");
        assert!(ids.contains(&e["section"].as_str().unwrap()), "{e}");
        assert!(e["order"].is_u64(), "{e}");
    }
    let entry = |id: &str| settings.iter().find(|e| e["id"] == id).unwrap();
    assert_eq!(entry("user.disableLocalization")["restart"], true);
    assert!(entry("user.disableLocalization")["inert"].is_string());
    assert!(entry("user.crashReportEmail")["inert"].is_string());
    assert!(entry("user.useVersions").get("inert").is_none() && entry("user.useVersions").get("restart").is_none());
    assert_eq!(entry("start.showAtLaunch")["section"], "userSettings");
    assert!(entry("appearance.color.cornerNodes.light")["order"].as_u64() < entry("appearance.color.canvas.light")["order"].as_u64());
}

#[test]
fn appearance_follows_the_system_always_light_and_the_master_background() {
    let mut s = Session::with_document();
    let add = |s: &mut Session, name: &str, value: &str| {
        run(s, "font.customParameters.add", json!({"scope": "master", "name": name, "value": value}));
    };
    add(&mut s, "Master Background Color", "#336699");
    add(&mut s, "Master Background Color Dark", "10,20,30,255");
    let edit = |s: &mut Session, dark: bool| run(s, "appearance.resolve", json!({"view": "editView", "dark": dark}));

    let light = edit(&mut s, false);
    assert_eq!((&light["dark"], &light["canvas"]), (&json!(false), &json!("#336699")));
    assert_eq!(light["colors"]["canvas"], "#f4f4f4");
    assert_eq!(light["colors"]["foregroundStroke"], "#202020");
    assert_eq!(light["handleSize"], "regular");
    assert_eq!(light["guideOpacity"]["zones"], json!(100.0));
    let dark = edit(&mut s, true);
    assert_eq!((&dark["dark"], &dark["canvas"]), (&json!(true), &json!("#0a141e")));
    assert_eq!(dark["colors"]["foregroundStroke"], "#e6e6e6");

    // Font View takes no master background.
    let font_view = run(&mut s, "appearance.resolve", json!({"view": "fontView", "dark": true}));
    assert_eq!((&font_view["dark"], &font_view["canvas"]), (&json!(true), &json!("#1e1e1e")));

    // Always use Light Mode for Edit View gives the light set and the light background, and leaves Font View dark.
    run(&mut s, "settings.set", json!({"id": "appearance.alwaysLightModeEditView", "value": true}));
    let kept = edit(&mut s, true);
    assert_eq!((&kept["dark"], &kept["canvas"]), (&json!(false), &json!("#336699")));
    assert_eq!(run(&mut s, "appearance.resolve", json!({"view": "fontView", "dark": true}))["dark"], true);
}

#[test]
fn a_master_background_is_painted_over_the_canvas_and_an_unreadable_one_is_ignored() {
    let mut s = Session::with_document();
    run(&mut s, "settings.set", json!({"id": "appearance.color.canvas.light", "value": "#000000"}));
    run(&mut s, "font.customParameters.add", json!({"scope": "master", "name": "Master Background Color", "value": "255,255,255,51"}));
    assert_eq!(run(&mut s, "appearance.resolve", json!({"view": "editView"}))["canvas"], "#333333");

    // The command refuses text that is no colour, so it is put in the font as a file would.
    let mut font = Session::with_document().font().unwrap().clone();
    Arc::make_mut(&mut font.masters)[0].params.set("Master Background Color", Plist::String("white".into()));
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let out = run(&mut s, "appearance.resolve", json!({"view": "editView"}));
    assert_eq!(out["canvas"], "#f4f4f4");
}

#[test]
fn appearance_refuses_a_bad_view_master_or_flag() {
    let mut s = Session::with_document();
    for p in [json!({}), json!({"view": "preview"}), json!({"view": "editView", "dark": "yes"}), json!({"view": "editView", "master": "no such"})] {
        assert!(s.execute("appearance.resolve", &p).is_err(), "{p}");
    }
    let mut empty = Session::new();
    assert_eq!(run(&mut empty, "appearance.resolve", json!({"view": "editView"}))["canvas"], "#f4f4f4");
    assert!(empty.execute("appearance.resolve", &json!({"view": "editView", "master": "m01"})).is_err());
}

#[test]
fn every_asset_row_is_listed_with_the_notice() {
    let out = run(&mut Session::new(), "app.licences", json!({}));
    let rows: Vec<&str> = include_str!("../../../../ASSETS.md").lines().filter(|l| l.starts_with("| `")).collect();
    let assets = out["assets"].as_array().unwrap();
    assert_eq!(assets.len(), rows.len());
    for (asset, row) in assets.iter().zip(&rows) {
        let path = asset["path"].as_str().unwrap();
        assert!(row.starts_with(&format!("| `{path}` |")), "{row}");
        assert!(!asset["author"].as_str().unwrap().is_empty() && !asset["licence"].as_str().unwrap().is_empty(), "{row}");
    }
    let notice = out["notice"].as_array().unwrap();
    assert_eq!(
        notice[0],
        "GlyphCraft Copyright (c) 2026 The GlyphCraft contributors. Licensed under the MIT License or the Apache License, Version 2.0, at your option (LICENSE-MIT, LICENSE-APACHE)."
    );
    assert!(notice.iter().any(|p| p.as_str().is_some_and(|p| p.starts_with("- GlyphsInfo "))), "a list item is its own paragraph");
    assert!(notice.iter().all(|p| p.as_str().is_some_and(|p| !p.is_empty() && !p.contains('\n'))));
}
