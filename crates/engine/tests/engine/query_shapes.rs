//! The queries the panels read answer with the keys their params docs promise. Each query of
//! `QUERIES` (the `queries` of `spec/panels.toml`) runs once on a two-master font with outlines,
//! a full-colour layer, kerning and features, with the params of `PARAMS`. Every top-level key of
//! the reply must be a result key of the doc (`params_doc::parse`), and every result key not
//! written `key?` must be in the reply. All drift is collected and shown in one failure; the doc
//! is the contract, and where the doc is wrong the reply decides and the doc is fixed.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::Path;
use std::sync::Arc;

use glyphcraft_engine::{Session, command_specs, params_doc};
use glyphcraft_model::{Axis, Layer, Master, PerAxis};
use glyphcraft_testkit::{oval, rect, temp_dir};
use serde_json::{Value, json};

/// The queries of `spec/panels.toml`, sorted. Add a query here when a panel row names a new one.
const QUERIES: &[&str] = &[
    "annotation.list",
    "attributes.describe",
    "bitmap.glyphView",
    "colorPalette.list",
    "commands.availability",
    "commands.list",
    "compareFamily.report",
    "compareFonts.diff",
    "contextMenu.items",
    "dimensions.getValues",
    "document.compareWithFile",
    "document.inspect",
    "edit.copy",
    "editView.getText",
    "file.recentDocuments",
    "filter.list",
    "fitCurve.getHandleLength",
    "font.axes.list",
    "font.compareLayers",
    "font.diff",
    "font.dumpTables",
    "font.expandTextTokens",
    "font.instance.list",
    "font.master.list",
    "font.note.get",
    "font.overlayPreview",
    "font.settings.get",
    "fontView.glyphMenu",
    "fontView.listMissingGlyphs",
    "fontView.queryGlyphs",
    "glyph.copyGlyphNames",
    "glyph.find",
    "glyph.getInfo",
    "glyph.listComposites",
    "glyph.listDependencies",
    "glyph.properties",
    "glyph.search",
    "glyph.shapeOrderView",
    "glyphData.glyphSets",
    "glyphData.lookup",
    "glyphData.search",
    "hint.tt.debugStep",
    "interpolation.checkCompatibility",
    "interpolation.compatibilityView",
    "interpolation.glyphSources",
    "kerning.copyPairs",
    "kerning.expandPair",
    "kerning.getPair",
    "kerning.groupsEditor",
    "kerning.listGroups",
    "kerning.listPairs",
    "kerning.pairsPreview",
    "kerning.reviewRows",
    "layer.display",
    "layer.inspect",
    "layer.listColorLayers",
    "layers.list",
    "layers.rows",
    "layout.listFeatures",
    "plugin.info",
    "pluginManager.list",
    "preview.compare",
    "preview.render",
    "project.describe",
    "project.list",
    "script.parseText",
    "selection.describe",
    "selection.getInfo",
    "settings.exportText",
    "settings.get",
    "settings.listLanguages",
    "settings.listSampleStrings",
    "settings.listShortcuts",
    "settings.listWordLists",
    "smart.describe",
    "smartGlyph.listProperties",
    "spaceCenter.layout",
    "spacing.getMetrics",
    "tables.list",
    "tables.show",
    "textPreview.fontFiles",
    "textPreview.layout",
    "textPreview.render",
    "textPreview.waterfall",
    "variations.describeModel",
    "view.showSourceInfluence",
];

/// The params of each query that needs some: the keys its doc requires, with values the fixture
/// has. A query not listed runs with `{}`. The string `"$TTF"` stands for the path of a compiled
/// font and `"$SOURCE"` for the path of a `.glyphs` source, both written by [`files`]. A doc whose
/// result has several forms (`{a} | {b}`) is read for its first form, so the params ask for it.
const PARAMS: &[(&str, &str)] = &[
    ("annotation.list", r#"{"glyph": "A"}"#),
    ("attributes.describe", r#"{"glyph": "A", "layer": "color"}"#),
    ("bitmap.glyphView", r#"{"glyph": "A"}"#),
    ("commands.availability", r#"{"ids": ["edit.undo", "path.addPath"]}"#),
    ("compareFamily.report", r#"{"attribute": "glyphs"}"#),
    ("contextMenu.items", r#"{"glyph": "A"}"#),
    ("document.compareWithFile", r#"{"path": "$SOURCE"}"#),
    ("edit.copy", r#"{"glyph": "A", "shapes": [0]}"#),
    ("fitCurve.getHandleLength", r#"{"glyph": "O", "segments": [[0, 3]]}"#),
    ("font.compareLayers", r#"{"layerA": "m01", "layerB": "m02"}"#),
    ("font.diff", r#"{"a": "$TTF", "b": "$TTF"}"#),
    ("font.dumpTables", r#"{"font": "$TTF", "tables": ["head"]}"#),
    ("font.expandTextTokens", r#"{"text": "AVTo"}"#),
    ("font.overlayPreview", r##"{"layers": [{"font": 0, "color": "#FF0000"}], "glyphs": ["A"]}"##),
    ("fontView.glyphMenu", r#"{"glyphs": ["A"]}"#),
    ("fontView.listMissingGlyphs", r#"{"entry": "languages/latin"}"#),
    ("glyph.copyGlyphNames", r#"{"glyphs": ["A", "O"], "format": "spaceSeparated"}"#),
    ("glyph.find", r#"{"query": "small a"}"#),
    ("glyph.getInfo", r#"{"glyphs": ["A"]}"#),
    ("glyph.listComposites", r#"{"glyph": "A"}"#),
    ("glyph.listDependencies", r#"{"glyph": "A"}"#),
    ("glyph.properties", r#"{"glyphs": ["A"]}"#),
    ("glyph.search", r#"{"query": "A"}"#),
    ("glyph.shapeOrderView", r#"{"glyph": "A"}"#),
    ("glyphData.lookup", r#"{"name": "A"}"#),
    ("glyphData.search", r#"{"query": "A", "limit": 10}"#),
    ("hint.tt.debugStep", r#"{"glyph": "A", "ppem": 10}"#),
    ("interpolation.compatibilityView", r#"{"glyph": "A"}"#),
    ("interpolation.glyphSources", r#"{"glyph": "A", "location": {"wght": 550}}"#),
    ("kerning.expandPair", r#"{"left": "T", "right": "o"}"#),
    ("kerning.getPair", r#"{"left": "T", "right": "o"}"#),
    ("layer.display", r#"{"glyph": "A"}"#),
    ("layer.inspect", r#"{"glyph": "A"}"#),
    ("layers.list", r#"{"glyph": "A"}"#),
    ("layers.rows", r#"{"glyphs": ["A"]}"#),
    ("layout.listFeatures", r#"{"font": "$TTF"}"#),
    ("preview.render", r#"{"text": "AV"}"#),
    ("script.parseText", r#"{"text": "path.addPath {\"glyph\": \"A\"}\n"}"#),
    ("selection.describe", r#"{"glyph": "A"}"#),
    ("selection.getInfo", r#"{"glyph": "A", "shapes": [0]}"#),
    ("settings.get", r#"{"id": "file.recentDocuments"}"#),
    ("settings.listLanguages", r#"{"language": "de", "letters": true, "font": true}"#),
    ("smart.describe", r#"{"glyph": "A"}"#),
    ("smartGlyph.listProperties", r#"{"glyph": "A"}"#),
    ("spaceCenter.layout", r#"{"text": "AVTo"}"#),
    ("spacing.getMetrics", r#"{"glyph": "A"}"#),
    ("tables.list", r#"{"font": "$TTF"}"#),
    ("tables.show", r#"{"font": "$TTF", "tables": ["head"]}"#),
    ("textPreview.layout", r#"{"text": "AVTo"}"#),
    ("textPreview.render", r#"{"text": "AVTo"}"#),
    ("textPreview.waterfall", r#"{"text": "AVTo", "sizes": [24, 12]}"#),
    ("variations.describeModel", r#"{"locations": [[0], [1]]}"#),
    ("view.showSourceInfluence", r#"{"glyph": "A", "location": {"wght": 550}}"#),
];

/// Queries that refuse on any test session, and why. They are not run.
const NOT_RUN: &[(&str, &str)] = &[
    ("plugin.info", "a test session has no installed module to describe"),
    ("project.describe", "it describes an open project, and a test session has none"),
];

/// A single-master font with outlines, kerning and a ligature, written to `dir` as `Plain.ttf`
/// and `Plain.glyphs`: the files the file queries read.
fn files(dir: &Path) -> (String, String) {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, 0.0, 560.0, 700.0)}));
    run(&mut s, "path.addPath", json!({"glyph": "V", "nodes": rect(40.0, 0.0, 580.0, 700.0)}));
    run(&mut s, "kerning.setPair", json!({"left": "A", "right": "V", "value": -60}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by a;\n"}));
    let ttf = dir.join("Plain.ttf");
    let source = dir.join("Plain.glyphs");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    run(&mut s, "file.saveAs", json!({"path": source}));
    (ttf.to_string_lossy().into_owned(), source.to_string_lossy().into_owned())
}

/// Regular (`m01`, wght 400) and Bold (`m02`, wght 700); every glyph has a layer in both. `A` and
/// `O` have outlines in both masters, `A` a full-colour layer `color` with a rectangle. Kerning
/// T–o in both masters; a `languagesystems` prefix and a `liga` feature.
fn fixture() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
        let masters = Arc::make_mut(&mut font.masters);
        let regular = masters.get_mut(0).unwrap();
        regular.location = PerAxis::as_read(vec![400.0]);
        let bold = Master {
            id: "m02".into(),
            name: "Bold".into(),
            location: PerAxis::as_read(vec![700.0]),
            metric_values: regular.metric_values.clone(),
            ..Default::default()
        };
        masters.push(bold);
        for i in 0..font.glyphs.len() {
            let mut g = font.glyphs.get_mut_at(i).unwrap();
            let width = g.layers[0].width;
            g.layers.push(Layer::new("m02", width + 40.0));
            if g.name == "A" {
                let mut colour = Layer::new("m01", width);
                colour.id = "color".into();
                colour.info.attrs.full_color = true;
                g.layers.push(colour);
            }
        }
        Ok(())
    })
    .unwrap();
    for (glyph, layer, nodes) in [
        ("A", "m01", rect(60.0, 0.0, 560.0, 700.0)),
        ("A", "m02", rect(40.0, 0.0, 600.0, 700.0)),
        ("A", "color", rect(0.0, 0.0, 100.0, 200.0)),
        ("O", "m01", oval(350.0, 350.0, 300.0, 360.0)),
        ("O", "m02", oval(370.0, 350.0, 330.0, 360.0)),
    ] {
        run(&mut s, "path.addPath", json!({"glyph": glyph, "layer": layer, "nodes": nodes}));
    }
    for (master, value) in [("m01", -40), ("m02", -60)] {
        run(&mut s, "kerning.setPair", json!({"left": "T", "right": "o", "value": value, "master": master}));
    }
    run(&mut s, "font.features.addPrefix", json!({"name": "languagesystems", "code": "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\n"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by a;\n"}));
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("fixture: {id}: {e}"))
}

/// The params of `id`, with the file placeholders replaced by JSON strings of the paths.
fn params_of(id: &str, ttf: &str, source: &str) -> Value {
    let text = PARAMS.iter().find(|(q, _)| *q == id).map_or("{}", |(_, p)| *p);
    let text = text.replace("\"$TTF\"", &json!(ttf).to_string()).replace("\"$SOURCE\"", &json!(source).to_string());
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("PARAMS of {id} is not JSON: {e}"))
}

/// What is wrong with the reply of `id` against its doc; empty when nothing is.
fn drift(s: &mut Session, id: &str, params: &Value) -> Vec<String> {
    let Some(spec) = command_specs().iter().find(|c| c.id == id) else {
        return vec![format!("{id}: not a registered command")];
    };
    if spec.journal {
        return vec![format!("{id}: not a query (it changes the document)")];
    }
    let doc = params_doc::parse(spec.params);
    let reply = match s.query(id, params) {
        Ok(reply) => reply,
        Err(e) => return vec![format!("{id} {params}: refused ({e}); fix its PARAMS or the fixture")],
    };
    let Some(reply) = reply.as_object() else {
        return vec![format!("{id}: the reply is not an object")];
    };
    let mut keys: Vec<&str> = reply.keys().map(String::as_str).collect();
    keys.sort_unstable();
    if doc.result.is_empty() {
        return vec![format!("{id}: the params doc has no result object; the reply has {{{}}}", keys.join(", "))];
    }
    let mut out = Vec::new();
    let undocumented: Vec<&str> = keys.iter().copied().filter(|k| !doc.result.iter().any(|r| r.name == *k)).collect();
    if !undocumented.is_empty() {
        out.push(format!("{id}: reply keys the doc does not name: {}", undocumented.join(", ")));
    }
    let missing: Vec<&str> = doc.result.iter().filter(|r| !r.optional && !reply.contains_key(&r.name)).map(|r| r.name.as_str()).collect();
    if !missing.is_empty() {
        out.push(format!("{id}: result keys the reply lacks (or the doc should write `key?`): {}", missing.join(", ")));
    }
    out
}

#[test]
fn every_panel_query_answers_with_the_keys_its_doc_names() {
    let dir = temp_dir("query-shapes");
    let (ttf, source) = files(&dir);
    let mut s = fixture();
    let mut failures = Vec::new();
    let mut checked = 0usize;
    for id in QUERIES {
        if NOT_RUN.iter().any(|(q, _)| q == id) {
            continue;
        }
        let params = params_of(id, &ttf, &source);
        failures.extend(drift(&mut s, id, &params));
        checked += 1;
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(checked > 70, "only {checked} queries were checked");
    assert!(failures.is_empty(), "{} problems in {checked} query replies:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn the_tables_name_only_listed_queries() {
    for (id, _) in PARAMS.iter().chain(NOT_RUN) {
        assert!(QUERIES.contains(id), "`{id}` has PARAMS or NOT_RUN but is not in QUERIES");
    }
    let mut sorted = QUERIES.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted, QUERIES, "QUERIES is sorted and has no duplicates");
}
