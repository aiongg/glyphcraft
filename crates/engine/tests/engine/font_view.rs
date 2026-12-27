//! Font View's filtering commands: fontView.queryGlyphs, the filter commands, the Languages list
//! and missing glyphs.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::{EngineError, Session};
use glyphcraft_model::{Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value, needle: &str) {
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{id} {p}: {message}"),
        other => panic!("{id} {p}: expected a refusal naming `{needle}`, got {other:?}"),
    }
}

fn names(v: &Value) -> Vec<String> {
    v["glyphs"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect()
}

/// A second master `m02`; A has a path on m01 only, B on m02 only.
fn two_masters() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut m = font.default_master()?.clone();
        m.id = "m02".into();
        m.name = "Bold".into();
        Arc::make_mut(&mut font.masters).push(m);
        for i in 0..font.glyphs.len() {
            if let Some(mut g) = font.glyphs.get_mut_at(i) {
                g.layers.push(glyphcraft_model::Layer::new("m02", 600.0));
            }
        }
        font.glyph_mut("A")?.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
        font.glyph_mut("B")?.layers[1].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn query_glyphs_refuses_deep_rules_huge_patterns_and_unknown_names() {
    let mut s = two_masters();
    let deep = format!("{}name == 'A'{}", "(".repeat(100), ")".repeat(100));
    refused(&mut s, "fontView.queryGlyphs", json!({"rules": {"all": [{"property": "custom", "value": deep}]}}), "nested");
    refused(&mut s, "fontView.queryGlyphs", json!({"search": {"query": "(?:a{1000}){1000}", "regex": true}}), "regular expression");
    refused(&mut s, "fontView.queryGlyphs", json!({"master": "m09"}), "m09");
    refused(&mut s, "fontView.queryGlyphs", json!({"entries": ["shapes/A"]}), "sidebar path");
    refused(&mut s, "fontView.queryGlyphs", json!({"search": {"query": "A", "fuzzy": true}}), "fuzzy");
}

#[test]
fn missing_glyphs_of_a_list_filter_are_listed_and_generated() {
    let mut s = Session::with_document();
    run(&mut s, "fontView.addListFilter", json!({"name": "Want", "glyphs": "A B zz A-cy"}));
    let r = run(&mut s, "fontView.listMissingGlyphs", json!({"entry": "filters/Want"}));
    assert_eq!(r["missing"], json!(["zz", "A-cy"]));
    assert_eq!((r["present"].clone(), r["expected"].clone()), (json!(2), json!(4)));

    let before = s.doc().unwrap().font.clone();
    refused(&mut s, "fontView.generateMissingGlyphs", json!({"entry": "filters/Want", "glyphs": ["A"]}), "not missing");
    refused(&mut s, "fontView.listMissingGlyphs", json!({"entry": "all"}), "full glyph set");
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));

    assert_eq!(run(&mut s, "fontView.generateMissingGlyphs", json!({"entry": "filters/Want", "glyphs": ["A-cy"]}))["added"], json!(["A-cy"]));
    assert_eq!(s.font().unwrap().glyph("A-cy").unwrap().unicodes, vec![0x410]);
    assert_eq!(run(&mut s, "fontView.generateMissingGlyphs", json!({"entry": "filters/Want"}))["added"], json!(["zz"]));
    assert_eq!(run(&mut s, "fontView.listMissingGlyphs", json!({"entry": "filters/Want"}))["missing"], json!([]));
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().glyph("zz").is_none(), "one undo step");
    assert!(s.font().unwrap().glyph("A-cy").is_some());
}

#[test]
fn effective_properties_are_computed_again_only_for_changed_glyphs_and_new_glyph_data() {
    let mut s = Session::with_document();
    let n = s.font().unwrap().glyphs.len() as u64;
    let computed = |s: &mut Session| s.effective_props().unwrap().computed();
    assert_eq!(computed(&mut s), n);
    let sidebar = run(&mut s, "fontView.queryGlyphs", json!({"sidebar": true}));
    assert_eq!(computed(&mut s), n, "a query computes nothing new");

    // One glyph changed: only it is computed again, and the sidebar counts it where it went.
    run(&mut s, "glyph.setCategory", json!({"glyphs": ["A"], "category": "Symbol"}));
    assert_eq!(computed(&mut s), n + 1);
    let symbols = |s: &mut Session| names(&run(s, "fontView.queryGlyphs", json!({"entries": ["categories/Symbol"]})));
    assert!(symbols(&mut s).contains(&"A".to_string()));
    assert_ne!(run(&mut s, "fontView.queryGlyphs", json!({"sidebar": true}))["sidebar"], sidebar["sidebar"]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(computed(&mut s), n + 2, "the glyph undo gives back is a different value again");
    assert!(!symbols(&mut s).contains(&"A".to_string()));

    // A custom glyph data file: every glyph is computed from it.
    let custom = br#"<glyphData><glyph name="B" unicode="0042" category="Symbol"/></glyphData>"#;
    assert!(s.set_user_glyph_data(&[("GlyphData.xml", custom)]).is_empty());
    assert_eq!(computed(&mut s), 2 * n + 2);
    assert_eq!(symbols(&mut s), ["B"]);
}

#[test]
fn query_glyphs_rule_metrics_keys_out_of_sync_follows_edits() {
    let mut s = Session::with_document();
    for name in ["A", "B"] {
        run(&mut s, "path.addRectangle", json!({"glyph": name, "x": 50, "y": 0, "width": 400, "height": 500}));
    }
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["B"], "value": "=A"}));
    let rule = json!({"all": [{"property": "metricsKeysOutOfSync", "op": "is", "value": true}]});
    let q = |s: &mut Session| names(&run(s, "fontView.queryGlyphs", json!({"rules": rule})));
    assert!(q(&mut s).is_empty(), "a key just applied is in sync");
    // B's width key reads A, whose width changes: B follows. A shortcut on B itself leaves the key behind.
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 700}));
    assert!(q(&mut s).is_empty(), "B follows A");
    run(&mut s, "spacing.increaseRightSidebearingBy10", json!({"glyphs": ["B"]}));
    assert_eq!(q(&mut s), vec!["B"]);
    run(&mut s, "spacing.updateMetricsKey", json!({"glyph": "B", "field": "width"}));
    assert!(q(&mut s).is_empty(), "updating the key brings B back in sync");
}

#[test]
fn query_glyphs_rules_metrics_keys_invalid_and_has_background_image() {
    let mut s = Session::with_document();
    for name in ["A", "B", "C"] {
        run(&mut s, "path.addRectangle", json!({"glyph": name, "x": 50, "y": 0, "width": 400, "height": 500}));
    }
    s.edit("setup", |f| {
        f.glyph_mut("B")?.info.metrics_keys.left = Some("=NoSuchGlyph".into());
        f.glyph_mut("C")?.layers[0].info.image = Some(glyphcraft_model::Image::default());
        Ok(())
    })
    .unwrap();
    let q = |s: &mut Session, property: &str| {
        names(&run(s, "fontView.queryGlyphs", json!({"rules": {"all": [{"property": property, "op": "is", "value": true}]}})))
    };
    assert_eq!(q(&mut s, "metricsKeysInvalid"), vec!["B"]);
    assert!(q(&mut s, "metricsKeysOutOfSync").is_empty(), "a key to a missing glyph is invalid, not out of sync");
    assert_eq!(q(&mut s, "hasBackgroundImage"), vec!["C"]);
}

#[test]
fn undo_brings_back_a_filter_kept_on_the_computer_and_leaves_newer_ones_alone() {
    use glyphcraft_engine::cmd::font_view::stored_filters;
    let mut s = Session::with_document();
    let has = |s: &Session, name: &str| stored_filters(s).unwrap().iter().any(|f| f.name() == name);
    run(&mut s, "glyph.newGlyph", json!({"name": "A.alt"}));
    run(&mut s, "fontView.addListFilter", json!({"name": "Rounds", "glyphs": ["o O"]}));
    run(&mut s, "fontView.removeFilter", json!({"filter": "Rounds"}));
    assert!(!has(&s, "Rounds"));
    let undone = run(&mut s, "edit.undo", json!({}));
    assert!(has(&s, "Rounds") && s.font().unwrap().glyph("A.alt").is_some(), "{undone}");
    run(&mut s, "edit.redo", json!({}));
    assert!(!has(&s, "Rounds"));
    run(&mut s, "edit.undo", json!({"steps": 2}));
    assert!(!has(&s, "Rounds") && s.font().unwrap().glyph("A.alt").is_some(), "the filter was added in a step of its own");

    // Another font's window adds one: what is undone here does not take it away.
    run(&mut s, "edit.redo", json!({}));
    let first = s.active().unwrap().id;
    run(&mut s, "file.new", json!({}));
    run(&mut s, "fontView.addListFilter", json!({"name": "Stems", "glyphs": ["n"]}));
    let undone = run(&mut s, "edit.undo", json!({"document": first}));
    assert_eq!(undone["filtersStay"], json!(true));
    assert!(has(&s, "Rounds") && has(&s, "Stems"));
}

#[test]
fn filters_under_font_filters_are_kept_in_the_font_as_edits() {
    use glyphcraft_engine::cmd::font_view::font_filters;
    let mut s = Session::with_document();
    let settings = s.settings().revision();
    let steps = |s: &Session| s.active().unwrap().history.undo.len();
    let sets = |s: &Session| serde_json::to_value(font_filters(s.font().unwrap())).unwrap();
    let list = |name: &str, glyphs: Value| json!({"kind": "list", "name": name, "glyphs": glyphs});

    let made = run(&mut s, "fontView.addListFilter", json!({"name": "Rounds", "glyphs": ["o O"], "folder": "fontFilters"}));
    assert_eq!(made["filter"], json!(["fontFilters", "Rounds"]));
    run(&mut s, "fontView.editFilter", json!({"filter": "fontFilters/Rounds", "glyphs": ["O"]}));
    let renamed = run(&mut s, "fontView.renameFilter", json!({"filter": "fontFilters/Rounds", "name": "Bowls"}));
    assert_eq!(renamed["filter"], json!(["fontFilters", "Bowls"]));
    assert_eq!((sets(&s), steps(&s)), (json!([list("Bowls", json!(["O"]))]), 3));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(sets(&s), json!([list("Rounds", json!(["o", "O"]))]));

    run(&mut s, "fontView.addFilterFolder", json!({"name": "Work", "parent": "fontFilters"}));
    let moved = run(&mut s, "fontView.moveFilter", json!({"filter": "fontFilters/Rounds", "parent": "fontFilters/Work", "index": 0}));
    assert_eq!(moved["filter"], json!(["fontFilters", "Work", "Rounds"]));
    let across = json!({"filter": "fontFilters/Work/Rounds", "parent": "filters/Work", "index": 0});
    refused(&mut s, "fontView.moveFilter", across, "does not move between");
    refused(&mut s, "fontView.removeFilter", json!({"filter": "fontFilters/Rounds"}), "no filter");
    run(&mut s, "fontView.removeFilter", json!({"filter": "fontFilters/Work"}));
    assert_eq!(run(&mut s, "font.record.list", json!({}))["values"], json!([]), "the last filter takes the record with it");
    assert_eq!(s.settings().revision(), settings);

    // What a file holds there is untrusted: it counts as none, and the next filter replaces it.
    for hostile in [json!(7), json!({"kind": "list"}), json!([list(" padded ", json!([]))]), json!([list("A", json!([])), list("A", json!([]))])] {
        run(&mut s, "font.record.set", json!({"name": "glyphs.sets", "value": hostile}));
        assert_eq!(sets(&s), json!([]), "{hostile}");
        run(&mut s, "fontView.addListFilter", json!({"name": "B", "folder": "fontFilters"}));
        assert_eq!(sets(&s), json!([list("B", json!([]))]));
    }
}

/// Lost without a sign of it: a language ticked for a font that is gone when the file is opened again.
#[test]
fn a_font_keeps_its_languages_through_a_save_and_undo() {
    let latin = |s: &mut Session| {
        let r = run(s, "fontView.queryGlyphs", json!({"sidebar": true}));
        let scripts = r["sidebar"][2]["children"].as_array().unwrap().clone();
        let latin = scripts.iter().find(|e| e["label"] == "Latin").unwrap();
        latin["children"].as_array().unwrap().iter().map(|e| e["label"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    let mut s = Session::with_document();
    let before = Arc::clone(&s.doc().unwrap().font);
    run(&mut s, "fontView.setVisibleScripts", json!({"show": ["latin/nan-Latn-pehoeji"]}));
    assert_eq!(latin(&mut s), ["Taiwanese (Pe̍h-ōe-jī)"]);
    // What is counted as needed is what the font's languages need, not every language of the script.
    let expected = |s: &mut Session, entry: &str| run(s, "fontView.listMissingGlyphs", json!({"entry": entry}))["expected"].as_u64().unwrap();
    let language = expected(&mut s, "languages/latin/nan-Latn-pehoeji");
    assert_eq!(expected(&mut s, "languages/latin"), language);
    assert!(expected(&mut s, "categories/Letter") < 1000, "Latin, Greek and Cyrillic in full need more");
    let dir = std::env::temp_dir().join(format!("glyphcraft-languages-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.glyphcraft").to_string_lossy().into_owned();
    run(&mut s, "file.saveAs", json!({"path": file}));
    let mut other = Session::new();
    run(&mut other, "file.open", json!({"path": file}));
    assert_eq!(latin(&mut other), ["Taiwanese (Pe̍h-ōe-jī)"]);
    std::fs::remove_dir_all(&dir).unwrap();
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc().unwrap().font, before);
}
