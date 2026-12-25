//! Small read-only queries on hand-built fonts (H6.test.4): `glyph.listComposites`,
//! `glyph.listDependencies`, `font.expandTextTokens`, `axisMappings.convertCoordinate`,
//! `spacing.evaluateMetricsKey`, `glyphData.compareFiles`, `font.stems.list`, `font.numbers.list`
//! and `font.axes.listPredefined`: the answers, the refusals, and that a query changes nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Axis, Font, Layer, Master};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Runs the query and checks that the document, its undo stack and its dirty flag are as before.
fn query(s: &mut Session, id: &str, p: Value) -> Value {
    let font = s.doc().unwrap().font.clone();
    let undo = s.doc().unwrap().history.undo.len();
    let dirty = s.doc().unwrap().modified();
    let out = run(s, id, p);
    assert_eq!(*s.doc().unwrap().font, *font, "{id} changed the font");
    assert_eq!(s.doc().unwrap().history.undo.len(), undo, "{id} left an undo step");
    assert_eq!(s.doc().unwrap().modified(), dirty, "{id} set the dirty flag");
    out
}

fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let font = s.doc().unwrap().font.clone();
    let err = s.execute(id, &p).expect_err(&format!("{id} {p} should be refused")).to_string();
    assert_eq!(*s.doc().unwrap().font, *font, "{id} changed the font while refusing");
    err
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-queries-misc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// B and D use A; C uses B (so C uses A through B); E uses C.
fn composites() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 500.0, 700.0)}));
    for (glyph, component) in [("B", "A"), ("D", "A"), ("C", "B"), ("E", "C")] {
        run(&mut s, "glyph.addComponent", json!({"glyph": glyph, "component": component}));
    }
    s
}

#[test]
fn list_composites_names_direct_and_indirect_users_and_refuses_unknown_glyphs() {
    let mut s = composites();
    let direct = query(&mut s, "glyph.listComposites", json!({"glyph": "A"}));
    assert_eq!(direct, json!({"glyph": "A", "composites": ["B", "D"]}));
    let all = query(&mut s, "glyph.listComposites", json!({"glyph": "A", "recursive": true}));
    let mut names: Vec<&str> = all["composites"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["B", "C", "D", "E"]);
    // Dependency order: a glyph comes after the glyph it contains.
    let order = all["composites"].as_array().unwrap();
    let pos = |n: &str| order.iter().position(|v| v == n).unwrap();
    assert!(pos("B") < pos("C") && pos("C") < pos("E"), "{order:?}");
    // A glyph nobody uses has no users.
    assert_eq!(query(&mut s, "glyph.listComposites", json!({"glyph": "E", "recursive": true}))["composites"], json!([]));
    assert!(refused(&mut s, "glyph.listComposites", json!({"glyph": "nosuch"})).contains("nosuch"));
    refused(&mut s, "glyph.listComposites", json!({}));
}

#[test]
fn list_dependencies_gives_depth_and_via_and_an_empty_substitution_half_without_rules() {
    let mut s = composites();
    let out = query(&mut s, "glyph.listDependencies", json!({"glyph": "A", "kind": "components"}));
    assert_eq!(out["kind"], "components");
    assert_eq!(
        out["components"],
        json!([
            {"glyph": "B", "depth": 1, "via": "A"},
            {"glyph": "D", "depth": 1, "via": "A"},
            {"glyph": "C", "depth": 2, "via": "B"},
            {"glyph": "E", "depth": 3, "via": "C"}
        ])
    );
    assert!(out.get("substitutions").is_none(), "components alone leaves the substitution half out");

    // `both` answers both halves; the font has no feature code, so no substitution leads anywhere.
    let both = query(&mut s, "glyph.listDependencies", json!({"glyph": "B"}));
    assert_eq!(both["components"].as_array().unwrap().len(), 2);
    assert_eq!(both["substitutions"], json!([]), "{both}");
    assert!(both.get("note").is_none(), "{both}");

    assert_eq!(query(&mut s, "glyph.listDependencies", json!({"glyph": "E", "kind": "components"}))["components"], json!([]));
    let only = query(&mut s, "glyph.listDependencies", json!({"glyph": "A", "kind": "substitutions"}));
    assert_eq!(only["substitutions"], json!([]), "{only}");
    assert!(only.get("components").is_none(), "{only}");
    assert!(refused(&mut s, "glyph.listDependencies", json!({"glyph": "A", "kind": "sideways"})).contains("sideways"));
    assert!(refused(&mut s, "glyph.listDependencies", json!({"glyph": "nosuch", "kind": "components"})).contains("nosuch"));
}

fn token_font() -> Font {
    let mut f = Font::new("Token Sans");
    Arc::make_mut(&mut f.info).properties.set("designers", "Ada", true);
    f
}

#[test]
fn expand_text_tokens_reads_a_font_file_without_opening_it() {
    let dir = scratch("tokens");
    let mut s = Session::new();
    s.add_document(token_font(), None).unwrap();
    let path = dir.join("Token.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path}));
    let mut other = Session::new();
    assert!(other.execute("font.expandTextTokens", &json!({"text": "{{{familyName}}}"})).is_err(), "no document, no font path");
    let out = run(&mut other, "font.expandTextTokens", json!({"text": "{{{familyName}}} by {{{designer}}} {{{x}}}", "font": path}));
    assert_eq!(out["text"], "Token Sans by Ada {{{x}}}");
    assert_eq!(out["unresolved"], json!(["x"]));
    assert_eq!(out["context"], "font");
    assert!(other.doc().is_err(), "the file was read, not opened");
    assert!(other.execute("font.expandTextTokens", &json!({"text": "a", "font": dir.join("missing.glyphcraft")})).is_err());
}

#[test]
fn expand_text_tokens_in_the_open_font_changes_nothing() {
    let mut s = Session::new();
    s.add_document(token_font(), None).unwrap();
    let out = query(&mut s, "font.expandTextTokens", json!({"text": "{{{familyName}}}/{{{unitsPerEm}}}/{{{nonsense}}}"}));
    assert_eq!(out["text"], "Token Sans/1000/{{{nonsense}}}");
    assert_eq!(out["unresolved"], json!(["nonsense"]));
    assert_eq!(query(&mut s, "font.expandTextTokens", json!({"text": "plain"}))["text"], "plain");
    refused(&mut s, "font.expandTextTokens", json!({"text": "{{{x}}}", "master": "nope"}));
    refused(&mut s, "font.expandTextTokens", json!({"text": "{{{x}}}", "instance": 3}));
}

fn weight_session() -> Session {
    let mut f = Font::new("Axis Test");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let template = f.masters[0].clone();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..template.clone() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..template },
    ]);
    // The starter glyphs have layers for the starter master; give them one for each new master.
    for i in 0..f.glyphs.len() {
        let Some(mut g) = f.glyphs.get_mut_at(i) else { continue };
        let Some(base) = g.layers.iter().find(|l| l.is_master_layer()).cloned() else { continue };
        g.layers = ["thin", "black"].map(|m| Layer { id: m.into(), master: m.into(), ..base.clone() }).into();
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

#[test]
fn convert_coordinate_follows_the_axis_mapping_both_ways_and_refuses_bad_input() {
    let mut s = weight_session();
    let convert =
        |s: &mut Session, value: f64, from: &str| query(s, "axisMappings.convertCoordinate", json!({"axis": "wght", "value": value, "from": from}));
    // Without a mapping both systems agree.
    let r = convert(&mut s, 500.0, "external");
    assert_eq!((r["result"].as_f64(), r["from"].as_str(), r["to"].as_str()), (Some(500.0), Some("external"), Some("internal")));
    run(&mut s, "axisMappings.addPoint", json!({"axis": "wght", "internal": 500, "external": 400}));
    let r = convert(&mut s, 400.0, "external");
    assert_eq!((r["result"].as_f64(), r["axis"].as_str()), (Some(500.0), Some("wght")));
    let r = convert(&mut s, 500.0, "internal");
    assert_eq!((r["result"].as_f64(), r["to"].as_str()), (Some(400.0), Some("external")));
    // Between mapped points the conversion is linear.
    assert_eq!(convert(&mut s, 250.0, "external")["result"].as_f64(), Some(300.0));

    assert!(refused(&mut s, "axisMappings.convertCoordinate", json!({"axis": "wdth", "value": 100, "from": "internal"})).contains("wdth"));
    refused(&mut s, "axisMappings.convertCoordinate", json!({"axis": "wght", "value": 100, "from": "sideways"}));
    refused(&mut s, "axisMappings.convertCoordinate", json!({"axis": "wght", "from": "internal"}));
    refused(&mut s, "axisMappings.convertCoordinate", json!({"axis": "wght", "value": 100, "from": "internal", "variableFontSetting": "Nope"}));
}

#[test]
fn evaluate_metrics_key_reads_other_layers_and_refuses_bad_keys_and_glyphs() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "H", "nodes": rect(60.0, 0.0, 540.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "I", "nodes": rect(80.0, 0.0, 120.0, 700.0)}));
    let eval = |s: &mut Session, key: &str, glyph: &str, field: &str| {
        s.execute("spacing.evaluateMetricsKey", &json!({"key": key, "glyph": glyph, "field": field}))
    };
    let font = s.doc().unwrap().font.clone();
    let r = eval(&mut s, "=H", "I", "left").unwrap();
    assert_eq!(r["value"].as_f64(), Some(60.0), "a glyph's key copies the named glyph's left side bearing");
    let r = eval(&mut s, "=H+5", "I", "right").unwrap();
    assert_eq!(r["scope"], "glyph");
    assert_eq!(r["key"], "=H+5");
    assert_eq!(eval(&mut s, "12", "I", "left").unwrap()["key"], Value::Null);
    assert!(eval(&mut s, "=H", "nosuch", "left").is_err());
    assert!(eval(&mut s, "=nosuch", "I", "left").is_err());
    assert!(eval(&mut s, "=H+", "I", "left").is_err());
    assert!(eval(&mut s, &"=H".repeat(200), "I", "left").is_err(), "a key over 256 bytes is refused");
    assert_eq!(*s.doc().unwrap().font, *font);
    assert!(s.execute("spacing.evaluateMetricsKey", &json!({"key": "=H", "glyph": "I", "field": "left", "layer": "nolayer"})).is_err());
}

#[test]
fn compare_files_matches_by_name_ignores_order_and_refuses_unreadable_files() {
    let dir = scratch("compare");
    let (a, b) = (dir.join("a.xml"), dir.join("b.xml"));
    let mut s = Session::with_document();
    run(&mut s, "glyphData.writeFile", json!({"path": a, "entries": [{"name": "x", "category": "Letter"}, {"name": "z", "category": "Mark"}]}));
    run(&mut s, "glyphData.writeFile", json!({"path": b, "entries": [{"name": "z", "category": "Mark"}, {"name": "x", "category": "Letter"}]}));
    let same = query(&mut s, "glyphData.compareFiles", json!({"a": a, "b": b}));
    assert_eq!(same, json!({"added": [], "removed": [], "changed": []}), "entries are matched by name, not by position");
    assert_eq!(query(&mut s, "glyphData.compareFiles", json!({"a": a, "b": a})), same);
    let (before_a, before_b) = (std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    assert!(s.execute("glyphData.compareFiles", &json!({"a": a, "b": dir.join("missing.xml")})).is_err());
    assert!(s.execute("glyphData.compareFiles", &json!({"a": a})).is_err());
    assert_eq!((std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap()), (before_a, before_b), "both files are untouched");
}

#[test]
fn stems_and_numbers_list_the_font_in_order_with_each_masters_values() {
    let mut s = weight_session();
    run(&mut s, "font.stems.add", json!({"name": "vstem", "orientation": "vertical", "values": {"thin": 40, "black": 160}}));
    run(&mut s, "font.stems.add", json!({"name": "hstem", "orientation": "horizontal"}));
    run(&mut s, "font.numbers.add", json!({"name": "tracking", "values": {"black": 12}}));
    run(&mut s, "font.numbers.add", json!({"name": "gap"}));

    let all = query(&mut s, "font.stems.list", json!({}));
    let names: Vec<&str> = all["stems"].as_array().unwrap().iter().map(|st| st["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["vstem", "hstem"]);
    assert!(all.get("master").is_none_or(Value::is_null));
    assert!(all["stems"][0].get("value").is_none_or(Value::is_null), "no master, no widths");
    let black = query(&mut s, "font.stems.list", json!({"master": "Black"}));
    assert_eq!(black["master"], "black");
    assert_eq!(black["stems"][0]["value"].as_f64(), Some(160.0));
    assert_eq!(black["stems"][1]["value"].as_f64(), Some(0.0));
    assert_eq!(black["stems"][1]["orientation"], "horizontal");
    refused(&mut s, "font.stems.list", json!({"master": "Nope"}));

    let numbers = query(&mut s, "font.numbers.list", json!({"master": 1}));
    assert_eq!(numbers["numbers"][0], json!({"index": 0, "name": "tracking", "values": {"thin": 0.0, "black": 12.0}, "value": 12.0}));
    assert_eq!(numbers["numbers"][1]["name"], "gap");
    let plain = query(&mut s, "font.numbers.list", json!({}));
    assert!(plain["numbers"][0].get("value").is_none_or(Value::is_null));
    refused(&mut s, "font.numbers.list", json!({"master": "Nope"}));

    // A font without stems or numbers answers with empty lists.
    let mut empty = Session::with_document();
    assert_eq!(query(&mut empty, "font.stems.list", json!({}))["stems"], json!([]));
    assert_eq!(query(&mut empty, "font.numbers.list", json!({}))["numbers"], json!([]));
}

#[test]
fn list_predefined_axes_names_each_tag_once_and_is_the_same_on_every_call() {
    let mut s = Session::with_document();
    let first = query(&mut s, "font.axes.listPredefined", json!({}));
    let axes = first["axes"].as_array().unwrap();
    assert!(axes.len() >= 5);
    let tags: Vec<&str> = axes.iter().map(|a| a["tag"].as_str().unwrap()).collect();
    assert!(tags.iter().all(|t| t.len() == 4), "{tags:?}");
    // Registered axes come first, then the proposed ones.
    let flags: Vec<bool> = axes.iter().map(|a| a["registered"].as_bool().unwrap()).collect();
    assert!(flags.windows(2).all(|w| w[0] >= w[1]), "{flags:?}");
    assert_eq!(query(&mut s, "font.axes.listPredefined", json!({})), first);
    // It needs no particular font: it answers on a font with axes too.
    let mut w = weight_session();
    assert_eq!(query(&mut w, "font.axes.listPredefined", json!({})), first);
}
