//! What is set up for an export beside its formats: variable font settings, filters kept with instances, and the folder
//! of the design apps' fonts.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::cmd::export_setup::DesignFontFolder;
use glyphcraft_engine::file_access::{AutomationRoots, Scope};
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_model::{Alignment, Axis, Component, Font, Instance, Master, PerAxis, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Runs a command that must be refused, with a message holding `needle`, and leave the font as it was.
fn refused(s: &mut Session, id: &str, p: Value, needle: &str) {
    let before = Arc::clone(&s.doc().unwrap().font);
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{id} {p}: {message}"),
        other => panic!("{id} {p}: expected a refusal naming `{needle}`, got {other:?}"),
    }
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{id} {p}: a refused command changed the font");
}

/// Masters Thin and Bold on a weight axis, instances Thin and Bold, and no variable font setting.
fn thin_bold() -> Session {
    let mut f = Font::new("Test");
    f.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
    {
        let masters = Arc::make_mut(&mut f.masters);
        masters[0].name = "Thin".into();
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let metric_values = masters[0].metric_values.clone();
        masters.push(Master { id: "m02".into(), name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), metric_values, ..Default::default() });
    }
    for (name, w) in [("Thin", 100.0), ("Bold", 700.0)] {
        Arc::make_mut(&mut f.instances).push(Instance { name: name.into(), location: PerAxis::as_read(vec![w]), ..Instance::default() });
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn listed(s: &mut Session) -> Value {
    run(s, "font.instance.variableFontSettings", json!({}))["settings"].clone()
}

fn on(settings: &Value) -> Vec<bool> {
    settings[0]["masters"].as_array().unwrap().iter().map(|m| m["on"].as_bool().unwrap()).collect()
}

#[test]
fn a_font_without_a_variable_setting_gets_one_only_when_something_changes() {
    let mut s = thin_bold();
    let before = listed(&mut s);
    assert_eq!((before.as_array().unwrap().len(), &before[0]["instance"], before[0]["name"].as_str()), (1, &Value::Null, Some("Regular")));
    assert_eq!((before[0]["stem"].as_str(), before[0]["fileName"].as_str(), on(&before)), (Some("TestVF"), Some(""), vec![true, true]));

    let same = Arc::clone(&s.doc().unwrap().font);
    run(&mut s, "font.instance.editVariableFontSetting", json!({"setting": 0, "name": "Regular", "fileName": "", "masters": ["Thin", "Bold"]}));
    assert!(Arc::ptr_eq(&same, &s.doc().unwrap().font), "nothing was changed, so nothing is added");

    let out = run(&mut s, "font.instance.editVariableFontSetting", json!({"setting": 0, "fileName": "Harbor-Var", "masters": ["Thin"]}));
    let after = listed(&mut s);
    assert_eq!((&after[0]["instance"], after[0]["stem"].as_str(), on(&after)), (&out["instance"], Some("Harbor-Var"), vec![true, false]));
    assert_eq!(s.font().unwrap().instances.len(), 3);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().instances.len(), 2, "one undo step takes the setting back with its changes");
}

#[test]
fn a_variable_setting_is_renamed_and_takes_its_masters_back() {
    let mut s = thin_bold();
    run(&mut s, "font.instance.addVariableFontSetting", json!({}));
    let id = "font.instance.editVariableFontSetting";
    run(&mut s, id, json!({"instance": 2, "name": "Text", "masters": ["m02"]}));
    assert_eq!(on(&listed(&mut s)), [false, true]);
    run(&mut s, id, json!({"instance": "Text", "masters": [0, 1], "fileName": "A"}));
    run(&mut s, id, json!({"instance": "Text", "fileName": ""}));
    let after = listed(&mut s);
    assert_eq!((after[0]["name"].as_str(), after[0]["stem"].as_str(), on(&after)), (Some("Text"), Some("Test-TextVF"), vec![true, true]));

    refused(&mut s, id, json!({"instance": "Text", "masters": []}), "one at least");
    refused(&mut s, id, json!({"instance": "Text", "name": " "}), "empty");
    refused(&mut s, id, json!({"instance": "Thin", "name": "X"}), "not a variable font setting");
    refused(&mut s, id, json!({"name": "X"}), "`instance` or `setting`");
    refused(&mut s, id, json!({"setting": 7, "name": "X"}), "position");
}

#[test]
fn a_variable_setting_that_is_switched_off_is_not_exported() {
    let mut s = thin_bold();
    run(&mut s, "font.instance.editVariableFontSetting", json!({"setting": 0, "name": "VF"}));
    let at = listed(&mut s)[0]["instance"].clone();
    run(&mut s, "font.instance.set", json!({"instances": [at], "active": false}));
    assert_eq!(listed(&mut s)[0]["active"], false, "it stays in the list");
    assert!(glyphcraft_compile::var::variable_targets(s.font().unwrap()).is_empty());
    refused(&mut s, "file.exportVariable", json!({"destination": std::env::temp_dir()}), "switched off");
}

fn filters_of(s: &Session, instance: usize) -> Vec<String> {
    let params = &s.font().unwrap().instances[instance].params;
    params.0.iter().filter(|p| p.name == "Filter").filter_map(|p| p.value.as_str()).map(str::to_string).collect()
}

#[test]
fn steps_are_kept_as_filters_of_the_instances() {
    let mut s = thin_bold();
    let steps = json!([
        {"command": "filter.roundCorners", "params": {"glyphs": ["a"], "layers": ["m01"], "radius": 20}},
        {"command": "spacing.increaseLeftSidebearing", "params": {"amount": 5}},
        {"command": "spacing.increaseRightSidebearing", "params": {"amount": 7}},
        {"command": "path.transformations", "params": {"translate": {"x": 10, "y": 0}}},
        {"command": "path.removeOverlap", "params": {}},
    ]);
    let out = run(&mut s, "filter.addToExport", json!({"instances": ["Thin", "Bold"], "steps": steps, "include": ["a", "b"]}));
    assert_eq!(out["instances"], json!([0, 1]));
    let kept = filters_of(&s, 1);
    assert_eq!(kept, filters_of(&s, 0));
    assert!(kept[0].starts_with("RoundCorner;20;") && kept[0].ends_with("include:a,b;"), "{kept:?}");
    assert_eq!(
        kept[1..],
        ["Transformations;LSB:+5;RSB:+7;Origin:4;include:a,b;", "Transformations;OffsetX:10;Origin:4;include:a,b;", "RemoveOverlap;include:a,b;",]
    );
    // The same choice again changes nothing.
    let again = run(&mut s, "filter.addToExport", json!({"instances": [0, 1], "steps": steps, "include": ["a", "b"]}));
    assert_eq!((&again["instances"], &again["unchanged"], filters_of(&s, 0).len()), (&json!([]), &json!([0, 1]), 4));
    run(&mut s, "edit.undo", json!({}));
    assert!(filters_of(&s, 0).is_empty() && filters_of(&s, 1).is_empty(), "one undo step");
}

/// The export string scales the advance, which Transformations keeps, also where nothing is drawn to place.
#[test]
fn a_scale_of_empty_glyphs_keeps_their_advance() {
    let mut s = thin_bold();
    let scale = json!([{"command": "path.transformations", "params": {"scale": {"x": 80}}}]);
    run(&mut s, "filter.addToExport", json!({"instances": [0], "steps": scale, "include": ["space"]}));
    let kept = filters_of(&s, 0);
    assert!(kept[0].contains("Width:250"), "{kept:?}");
}

/// A filter limited to some glyphs runs on drawn outlines: a glyph built from one of them is not among them.
#[test]
fn a_glyph_built_from_a_chosen_one_is_named_where_the_step_reshapes_it() {
    let mut s = thin_bold();
    s.edit("parts", |font| {
        // `c` takes its width from `a`; `d` is placed by hand.
        for (of, part, alignment) in [("c", "a", Alignment::Default), ("d", "c", Alignment::Disabled)] {
            for layer in &mut font.glyph_mut(of)?.layers {
                let mut component = Component::new(part, 0.0, 0.0);
                component.info.alignment = alignment;
                layer.shapes.push(Shape::Component(component));
            }
        }
        Ok(())
    })
    .unwrap();
    let corners = json!([{"command": "filter.roundCorners", "params": {"radius": 20}}]);
    let out = run(&mut s, "filter.addToExport", json!({"instances": [0], "steps": corners, "include": ["a"]}));
    let warnings = out["warnings"].to_string();
    assert!(warnings.contains("does not name them: c, d"), "{warnings}");
    let sides = json!([{"command": "spacing.increaseLeftSidebearing", "params": {"amount": 5}}]);
    let out = run(&mut s, "filter.addToExport", json!({"instances": [1], "steps": sides, "include": ["a"]}));
    let warnings = out["warnings"].to_string();
    assert!(warnings.contains("does not name them: c\""), "{warnings}");
}

#[test]
fn a_filter_at_export_takes_at_most_64_steps() {
    let mut s = thin_bold();
    let id = "filter.addToExport";
    let fine = json!({"command": "path.addExtremes", "params": {}});
    let many: Vec<Value> = (0..65).map(|_| fine.clone()).collect();
    refused(&mut s, id, json!({"instances": [0], "steps": many}), "at most 64");
}

#[test]
fn the_folder_of_the_design_apps_is_named_and_never_made() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-design-fonts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = Session::new();
    s.slot_mut::<DesignFontFolder>().0 = Some(dir.clone());
    let missing = run(&mut s, "file.designAppsFontFolder", json!({}));
    assert_eq!((missing["folder"].as_str(), &missing["exists"]), (dir.to_str(), &json!(false)));
    assert!(!dir.exists(), "asking does not make it");
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(run(&mut s, "file.designAppsFontFolder", json!({}))["exists"], true);
    let elsewhere = dir.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let request = Scope::request(AutomationRoots::new(Some(&elsewhere), None).unwrap());
    let told = request.run(|| run(&mut s, "file.designAppsFontFolder", json!({})));
    assert_eq!(told, json!({"folder": null, "exists": false}), "to a request confined to another folder");
    let _ = std::fs::remove_dir_all(&dir);
}
