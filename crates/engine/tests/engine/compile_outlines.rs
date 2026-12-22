//! The outline, CFF, glyph-set and output options of font.compile (M2.13): the glyph subset, a
//! replaced .notdef, tables left out, post format 3, raw table files, the version bump, the
//! report of unhinted CFF glyphs and the refused options.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{self, Glyph, Layer, Shape};
use serde_json::{Value, json};
use skrifa::raw::TableProvider;
use skrifa::raw::types::Tag;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-compile-outlines-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `A`, `acutecomb`, `B`, and `Aacute` made of the components `A` and `acutecomb`.
fn composites() -> Session {
    let mut s = Session::with_document();
    // A new font holds `.notdef`, `space` and the basic Latin letters; start from none.
    s.edit("fixture", |f| {
        f.glyphs.retain(|_| false);
        Ok(())
    })
    .unwrap();
    for name in ["A", "acutecomb", "B", "Aacute"] {
        run(&mut s, "glyph.newGlyph", json!({ "name": name }));
    }
    for base in ["A", "acutecomb"] {
        run(&mut s, "glyph.addComponent", json!({ "glyph": "Aacute", "component": base }));
    }
    s
}

/// Builds one TTF at `out` with the extra parameters `extra` and returns its bytes.
fn build(s: &mut Session, out: &Path, extra: Value) -> Vec<u8> {
    let mut p = json!({ "formats": ["ttf"], "destination": out, "timestamp": 0 });
    if let (Value::Object(m), Value::Object(more)) = (&mut p, extra) {
        m.extend(more);
    }
    run(s, "font.compile", p);
    std::fs::read(out).unwrap()
}

#[test]
fn glyphs_builds_the_named_glyphs_with_notdef_and_their_components() {
    let mut s = composites();
    let all = run(&mut s, "font.compile", json!({ "formats": ["ttf"] }));
    assert_eq!(all["fonts"][0]["glyphs"], 5, ".notdef and the four glyphs: {all}");
    let some = run(&mut s, "font.compile", json!({ "formats": ["ttf"], "glyphs": ["Aacute"] }));
    assert_eq!(some["fonts"][0]["glyphs"], 4, "B is left out; A and acutecomb stay as Aacute's components: {some}");
    let plan = run(&mut s, "font.compilePlan", json!({ "formats": ["ttf"], "glyphs": ["Aacute"], "sections": ["glyphOrder"] }));
    assert!(!plan["glyphOrder"].as_array().unwrap().contains(&json!("B")), "{plan}");
    let e = s.execute("font.compile", &json!({ "glyphs": ["Nothing"] })).unwrap_err().to_string();
    assert!(e.contains("Nothing"), "{e}");
}

/// The source's `transformations` and `dottedCircle` filters run once on the way to the font and to the plan.
#[test]
fn the_filter_list_of_the_source_is_applied_once() {
    let dir = temp("filters");
    let mut s = composites();
    let list = "({name = transformations; kwargs = {ScaleX = 50;};}, {name = dottedCircle; pre = 1;}, {name = removeOverlaps;})";
    s.edit("fixture", |f| {
        f.glyph_mut("A").unwrap().layers[0].width = 600.0;
        let list = model::plist::openstep::parse_value(list).unwrap();
        std::sync::Arc::make_mut(&mut f.info).user_data.0.insert("com.github.googlei18n.ufo2ft.filters", list);
        Ok(())
    })
    .unwrap();
    let out = dir.join("Filters.ttf");
    let bytes = build(&mut s, &out, json!({}));
    let font = skrifa::FontRef::new(&bytes).unwrap();
    assert_eq!(font.maxp().unwrap().num_glyphs(), 6, ".notdef, the four glyphs and the dotted circle");
    assert_eq!(font.hmtx().unwrap().advance(skrifa::raw::types::GlyphId::new(1)), Some(300));
    let report = run(&mut s, "font.compile", json!({ "formats": ["ttf"] }));
    let warnings = report["warnings"].to_string();
    assert_eq!(warnings.matches("the removeOverlaps filter").count(), 1, "{report}");
    let plan = run(&mut s, "font.compilePlan", json!({ "formats": ["ttf"], "sections": ["glyphOrder"] }));
    assert_eq!(plan["glyphOrder"].as_array().unwrap().last(), Some(&json!("uni25CC")), "{plan}");
    assert!(s.font().unwrap().glyph("uni25CC").is_none(), "the document is not changed");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn notdef_replace_draws_a_new_notdef() {
    let dir = temp("notdef");
    let mut s = composites();
    s.edit("fixture", |f| {
        let mut g = Glyph::new(".notdef");
        g.layers.push(Layer::new("m01", 123.0));
        f.glyphs.insert(0, g);
        Ok(())
    })
    .unwrap();
    let out = dir.join("Notdef.ttf");
    let advance = |bytes: &[u8]| {
        let font = skrifa::FontRef::new(bytes).unwrap();
        let hmtx = font.table_data(Tag::new(b"hmtx")).unwrap();
        u16::from_be_bytes([hmtx.as_bytes()[0], hmtx.as_bytes()[1]])
    };
    assert_eq!(advance(&build(&mut s, &out, json!({}))), 123, "the source's .notdef by default");
    assert_eq!(advance(&build(&mut s, &out, json!({ "notdef": "allow-missing" }))), 123);
    assert_ne!(advance(&build(&mut s, &out, json!({ "notdef": "replace" }))), 123, "a drawn .notdef");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn exclude_tables_leaves_the_tables_out() {
    let dir = temp("exclude");
    let mut s = composites();
    let out = dir.join("Exclude.ttf");
    let bytes = build(&mut s, &out, json!({ "stubDsig": true }));
    assert!(skrifa::FontRef::new(&bytes).unwrap().table_data(Tag::new(b"DSIG")).is_some());
    let bytes = build(&mut s, &out, json!({ "stubDsig": true, "excludeTables": ["DSIG", "kern"] }));
    let font = skrifa::FontRef::new(&bytes).unwrap();
    assert!(font.table_data(Tag::new(b"DSIG")).is_none(), "DSIG is left out");
    assert!(font.head().is_ok() && font.maxp().is_ok(), "the rest of the font is intact");
    let e = s.execute("font.compile", &json!({ "excludeTables": ["head"] })).unwrap_err().to_string();
    assert!(e.contains("head"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn post_format_3_drops_the_glyph_names() {
    let dir = temp("post");
    let mut s = composites();
    let out = dir.join("Post.ttf");
    let version = |bytes: &[u8]| skrifa::FontRef::new(bytes).unwrap().post().unwrap().version();
    assert_eq!(version(&build(&mut s, &out, json!({}))), skrifa::raw::types::Version16Dot16::VERSION_2_0);
    assert_eq!(version(&build(&mut s, &out, json!({ "postFormat": 2 }))), skrifa::raw::types::Version16Dot16::VERSION_2_0);
    let bytes = build(&mut s, &out, json!({ "postFormat": 3 }));
    assert_eq!(version(&bytes), skrifa::raw::types::Version16Dot16::VERSION_3_0);
    assert_eq!(skrifa::FontRef::new(&bytes).unwrap().table_data(Tag::new(b"post")).unwrap().len(), 32, "the header only");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn tables_writes_raw_table_files_and_bump_version_raises_the_revision() {
    let dir = temp("raw");
    let mut s = composites();
    let r = run(
        &mut s,
        "font.compile",
        json!({ "formats": ["ttf"], "destination": dir, "timestamp": 0, "tables": ["head", "OS/2"], "bumpVersion": true }),
    );
    let tables = r["tables"].as_array().unwrap();
    assert_eq!(tables.len(), 2, "{r}");
    let font_file = r["fonts"][0]["files"][0]["path"].as_str().unwrap();
    let bytes = std::fs::read(font_file).unwrap();
    let font = skrifa::FontRef::new(&bytes).unwrap();
    let head_file = tables.iter().find(|t| t["table"] == "head").unwrap()["path"].as_str().unwrap();
    assert!(head_file.ends_with(".head"), "{head_file}");
    assert_eq!(std::fs::read(head_file).unwrap(), font.table_data(Tag::new(b"head")).unwrap().as_bytes());
    let revision = font.head().unwrap().font_revision().to_f64();
    assert!((revision - 1.005).abs() < 1e-3, "version 1.000 raised by 0.005: {revision}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn options_without_a_counterpart_are_refused_with_a_reason() {
    let mut s = composites();
    for (params, word) in [
        (json!({ "masterFinder": "{stem}.ttf" }), "compiled master"),
        (json!({ "emitDebug": true }), "intermediate"),
        (json!({ "cff": { "optimize": 1 }, "subroutinize": true }), "subroutines"),
    ] {
        let e = s.execute("font.compile", &params).unwrap_err().to_string();
        assert!(e.contains(word), "{params}: {e}");
    }
    // Open corners are erased as asked or not at all.
    for erase in [json!(true), json!(false), json!(null)] {
        run(&mut s, "font.compile", json!({ "formats": ["ttf"], "outlines": { "eraseOpenCorners": erase } }));
    }
}

#[test]
fn debug_lookups_are_accepted_and_write_a_debg_table() {
    let dir = temp("debug-lookups");
    let mut s = composites();
    run(&mut s, "font.features.addFeature", json!({ "tag": "salt", "code": "sub A by B;\n" }));
    for (flag, want) in [(true, true), (false, false)] {
        let bytes = build(&mut s, &dir.join("Debug.ttf"), json!({ "debugLookups": flag }));
        let font = skrifa::FontRef::new(&bytes).unwrap();
        let debg = skrifa::raw::TableProvider::data_for_tag(&font, Tag::new(b"Debg"));
        assert_eq!(debg.is_some(), want, "debugLookups {flag}");
        if let Some(debg) = debg {
            let text = std::str::from_utf8(debg.as_bytes()).unwrap();
            assert!(text.contains("salt"), "{text}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A trial variable font: its setting removes a glyph and moves the outlines, the request writes
/// `post` 3 without `STAT`, a stub `DSIG` and a raw table, and the setting's fonts pack into one
/// collection.
#[test]
fn variable_fonts_take_the_options_of_static_ones() {
    let dir = temp("variable-options");
    let setting = "instances = (\n{\ncustomParameters = (\n{\nname = \"Remove Glyphs\";\nvalue = (\nsecond\n);\n},\n{\nname = Filter;\nvalue = \"Transformations;OffsetX:40\";\n}\n);\nname = Trial;\ntype = variable;\n},";
    let text = crate::export::TWO_MASTERS.replacen("instances = (", setting, 1);
    let path = dir.join("TestSans.glyphs");
    std::fs::write(&path, text).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    s.edit("Add", |font| font.add_glyph("second", vec![0xE000], 500.0).map(|_| ()).map_err(Into::into)).unwrap();
    let options = json!({
        "formats": ["variable", "variable-cff2"], "destination": dir.join("out"), "timestamp": 0, "postFormat": 3,
        "excludeTables": ["STAT"], "tables": ["fvar"], "stubDsig": true, "containers": ["plain", "woff2"],
    });
    let r = run(&mut s, "font.compile", options);
    assert_eq!(r["fonts"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(r["tables"].as_array().unwrap().len(), 2, "a raw fvar per font: {r}");
    let bytes = std::fs::read(r["fonts"][0]["files"][0]["path"].as_str().unwrap()).unwrap();
    let font = skrifa::FontRef::new(&bytes).unwrap();
    assert_eq!(font.post().unwrap().version(), skrifa::raw::types::Version16Dot16::VERSION_3_0);
    assert!(font.table_data(Tag::new(b"DSIG")).is_some() && font.table_data(Tag::new(b"STAT")).is_none());
    assert!(font.table_data(Tag::new(b"fvar")).is_some());
    assert!(skrifa::MetadataProvider::charmap(&font).map(0xE000u32).is_none(), "the setting removes the glyph");
    let a = skrifa::MetadataProvider::charmap(&font).map('A').unwrap();
    let bounds = skrifa::MetadataProvider::glyph_metrics(&font, skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default())
        .bounds(a)
        .unwrap();
    assert_eq!(bounds.x_min, 140.0, "the setting's filter moves A by 40");

    let ttc = dir.join("Trial.ttc");
    let r = run(&mut s, "font.compile", json!({ "formats": ["variable"], "destination": ttc, "timestamp": 0 }));
    assert_eq!(r["collections"][0]["fonts"], 1, "{r}");
    assert_eq!(&std::fs::read(&ttc).unwrap()[..4], b"ttcf");
    let e = s.execute("font.compile", &json!({ "formats": ["variable"], "excludeTables": ["fvar"] })).unwrap_err().to_string();
    assert!(e.contains("fvar"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `outlines.filters` runs a filter on static fonts, and `propagateAnchors` is taken either way.
#[test]
fn filters_run_inside_a_compile() {
    let dir = temp("filters");
    let mut s = composites();
    let nodes = json!([{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 560, "y": 700}, {"x": 60, "y": 700}]);
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": nodes}));
    let x_max = |bytes: &[u8]| {
        let font = skrifa::FontRef::new(bytes).unwrap();
        font.head().unwrap().x_max()
    };
    let plain = build(&mut s, &dir.join("plain.ttf"), json!({}));
    let moved =
        build(&mut s, &dir.join("moved.ttf"), json!({ "outlines": { "filters": ["Transformations;OffsetX:2000"], "propagateAnchors": false } }));
    assert_eq!(x_max(&moved), x_max(&plain) + 2000);
    assert!(s.execute("font.compile", &json!({ "outlines": { "filters": [3] } })).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A line in Regular where Bold has a curve keeps the font from interpolating; `fix` repairs it in
/// what is built, reports it, and leaves the document alone.
#[test]
fn check_compatibility_fix_makes_the_line_of_one_master_a_curve() {
    let dir = temp("fix");
    let curved = "(80,0,l),\n(300,-40,o),\n(400,-40,o),\n(620,0,c)";
    let text = crate::export::TWO_MASTERS.replacen("(80,0,l),\n(620,0,l)", curved, 1);
    assert_ne!(text, crate::export::TWO_MASTERS);
    let open = |name: &str, text: &str| {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        let mut s = Session::new();
        run(&mut s, "file.open", json!({ "path": path }));
        s
    };
    let mut s = open("TestSans.glyphs", &text);
    for request in [
        json!({ "formats": ["variable"], "timestamp": 0 }),
        json!({ "formats": ["variable-cff2"], "timestamp": 0 }),
        json!({ "formats": ["ttf-interpolatable"], "timestamp": 0 }),
        json!({ "formats": ["ttf"], "instances": ["Medium"], "timestamp": 0 }),
    ] {
        let mut fixed = request.clone();
        fixed["checkCompatibility"] = json!("fix");
        assert!(s.execute("font.compile", &request).is_err(), "{request}");
        let r = run(&mut s, "font.compile", fixed);
        let repairs: Vec<String> = all_warnings(&r).into_iter().filter(|w| w.contains("became curves")).collect();
        assert_eq!(repairs, ["glyph `A`, layer Regular: 1 line of shape 0 became curves, as other layers have them"], "{r}");
        assert!(s.execute("font.compile", &request).is_err(), "the document is not repaired: {request}");
    }
    // Another difference is still refused.
    let mut s = open("Other.glyphs", &text.replacen("(620,0,c)", "(620,0,c),\n(620,300,l)", 1));
    let e = s.execute("font.compile", &json!({ "formats": ["variable"], "checkCompatibility": "fix" })).unwrap_err().to_string();
    assert!(e.contains("not compatible"), "{e}");
    // A font of one master has nothing to repair.
    let r = run(&mut composites(), "font.compile", json!({ "formats": ["ttf"], "checkCompatibility": "fix" }));
    assert!(!all_warnings(&r).iter().any(|w| w.contains("became curves")), "{r}");
    assert!(s.execute("font.compile", &json!({ "checkCompatibility": "repair" })).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The options given with `autohint` stand in for the source's on every level.
#[test]
fn autohint_options_replace_the_sources() {
    use glyphcraft_engine::model::plist::Value as Plist;
    let dir = temp("autohint");
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        f.glyph_mut("H")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(model::Path::rect(100.0, 0.0, 500.0, 700.0))];
        let set = |params: &mut model::Params| params.set("TTFAutohint options", Plist::String("--dehint".into()));
        set(&mut std::sync::Arc::make_mut(&mut f.info).params);
        std::sync::Arc::make_mut(&mut f.masters).iter_mut().for_each(|m| set(&mut m.params));
        std::sync::Arc::make_mut(&mut f.instances).iter_mut().for_each(|i| set(&mut i.params));
        Ok(())
    })
    .unwrap();
    let hinted = |bytes: &[u8]| {
        let font = skrifa::FontRef::new(bytes).unwrap();
        let version = skrifa::MetadataProvider::localized_strings(&font, skrifa::string::StringId::VERSION_STRING).next().unwrap().to_string();
        (font.table_data(Tag::new(b"fpgm")).is_some(), version.contains("autohinter ("))
    };
    let out = dir.join("Hinted.ttf");
    assert_eq!(hinted(&build(&mut s, &out, json!({ "autohint": true }))), (false, false), "the source's options dehint");
    assert_eq!(hinted(&build(&mut s, &out, json!({ "autohint": "" }))), (false, false), "no options: the source's stay");
    assert_eq!(hinted(&build(&mut s, &out, json!({ "autohint": "--detailed-info" }))), (true, true));

    let about_cff = |r: &Value| all_warnings(r).iter().filter(|w| w.contains("`autohint`") && w.contains("CFF")).count();
    let r = run(&mut s, "font.compile", json!({ "formats": ["ttf", "otf"], "autohint": "--detailed-info" }));
    assert_eq!(about_cff(&r), 1, "{r}");
    let r = run(&mut s, "font.compile", json!({ "formats": ["ttf"], "autohint": "--detailed-info" }));
    assert_eq!(about_cff(&r), 0, "{r}");
    for bad in [json!("--no-such-option"), json!("file.ttf"), json!(3)] {
        let e = s.execute("font.compile", &json!({ "autohint": bad })).unwrap_err().to_string();
        assert!(e.contains("`autohint`"), "{bad}: {e}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn prefer_simple_glyphs_false_splits_the_contours_off() {
    let mut s = composites();
    let nodes = json!([{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 560, "y": 700}, {"x": 60, "y": 700}]);
    run(&mut s, "path.addPath", json!({ "glyph": "Aacute", "nodes": nodes }));
    for (formats, prefer, glyphs) in [("ttf", json!(null), 5), ("ttf", json!(true), 5), ("ttf", json!(false), 6), ("otf", json!(false), 5)] {
        let p = json!({ "formats": [formats], "outlines": { "preferSimpleGlyphs": prefer } });
        let r = run(&mut s, "font.compile", p.clone());
        assert_eq!(r["fonts"][0]["glyphs"], glyphs, "{p}: {r}");
        let plan = run(&mut s, "font.compilePlan", p);
        assert_eq!(plan["outputs"][0]["glyphs"], glyphs, "{plan}");
        assert_eq!(plan["glyphOrder"].as_array().unwrap().contains(&json!("Aacute.0")), glyphs == 6, "{plan}");
    }
    assert!(s.execute("font.compile", &json!({ "outlines": { "preferSimpleGlyphs": "no" } })).is_err());
}

/// Every warning of a compile result: the run's and each font's.
fn all_warnings(r: &Value) -> Vec<String> {
    let mut out: Vec<String> = r["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    for font in r["fonts"].as_array().into_iter().flatten() {
        out.extend(font["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string));
    }
    out
}

/// `cff.warnUnhinted` names the glyph drawn without stem hints and leaves out the hinted one,
/// the empty ones and `.notdef`; without it no such warning is given.
#[test]
fn warn_unhinted_lists_the_cff_glyphs_without_stem_hints() {
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        f.glyph_mut("I")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(model::Path::rect(100.0, 0.0, 180.0, 700.0))];
        f.glyph_mut("H")?.layer_mut("m01").unwrap().shapes = vec![Shape::Path(model::Path::rect(100.0, 0.0, 500.0, 700.0))];
        Ok(())
    })
    .unwrap();
    // A vertical stem from the bar's bottom left node (100, 0) to its bottom right one (180, 0).
    run(&mut s, "hint.ps.addVerticalHint", json!({ "glyph": "I", "nodes": [[[0, 0], [0, 1]]] }));
    let unhinted = |r: &Value| all_warnings(r).into_iter().filter(|w| w.contains("no stem hints")).collect::<Vec<_>>();

    let r = run(&mut s, "font.compile", json!({ "formats": ["otf"], "timestamp": 0, "cff": { "warnUnhinted": true } }));
    let found = unhinted(&r);
    assert_eq!(found.len(), 1, "one warning per font: {r}");
    assert!(found[0].contains("`H`"), "{}", found[0]);
    assert!(!found[0].contains("`I`") && !found[0].contains(".notdef") && !found[0].contains("`A`"), "{}", found[0]);

    let r = run(&mut s, "font.compile", json!({ "formats": ["otf"], "timestamp": 0 }));
    assert!(unhinted(&r).is_empty(), "off by default: {r}");
    let r = run(&mut s, "font.compile", json!({ "formats": ["otf"], "timestamp": 0, "cff": { "warnUnhinted": false } }));
    assert!(unhinted(&r).is_empty(), "{r}");
    assert!(s.execute("font.compile", &json!({ "formats": ["otf"], "cff": { "warnUnhinted": "yes" } })).is_err());
}

/// Two instances with one name (two families) each get their raw tables, and `OS/2` names a file, not a folder.
#[test]
fn tables_are_written_for_every_font_and_os2_as_one_file() {
    let dir = temp("raw-names");
    let mut s = composites();
    s.edit("instances", |f| {
        for file in ["First", "Second"] {
            let mut instance = model::Instance { name: "Bold".into(), exports: true, ..Default::default() };
            instance.params.set("fileName", model::plist::Value::String(file.into()));
            std::sync::Arc::make_mut(&mut f.instances).push(instance);
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.compile", json!({ "formats": ["ttf"], "destination": dir, "timestamp": 0, "tables": ["name", "OS/2"] }));
    let written: Vec<&str> = r["tables"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(written, ["First.name", "First.OS_2", "Second.name", "Second.OS_2"]);
    assert!(written.iter().all(|name| dir.join(name).is_file()), "{r}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `productionNames: false` holds against an instance whose own parameter asks for production names.
#[test]
fn production_names_false_wins_over_the_instances_parameter() {
    use skrifa::MetadataProvider as _;
    let dir = temp("source-names");
    let mut s = composites();
    run(&mut s, "glyph.newGlyph", json!({ "name": "zz" }));
    s.edit("fixture", |f| {
        f.glyph_mut("zz")?.info.production = Some("myzz".into());
        let mut instance = model::Instance { name: "Regular".into(), exports: true, ..Default::default() };
        instance.params.set(model::DONT_USE_PRODUCTION_NAMES, model::plist::Value::Bool(false));
        std::sync::Arc::make_mut(&mut f.instances).push(instance);
        Ok(())
    })
    .unwrap();
    let mut has = |extra: Value, name: &str| {
        let bytes = build(&mut s, &dir.join("out.ttf"), extra);
        skrifa::FontRef::new(&bytes).unwrap().glyph_names().iter().any(|(_, n)| n.to_string() == name)
    };
    assert!(has(json!({}), "myzz"));
    assert!(has(json!({ "productionNames": false }), "zz"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A variable font takes `uvsFile`, `cff.warnUnhinted` and `autohint`, which do not depend on static outlines.
#[test]
fn variable_fonts_take_sequences_the_unhinted_report_and_autohint() {
    use skrifa::MetadataProvider as _;
    let dir = temp("variable-hints");
    let path = dir.join("TestSans.glyphs");
    std::fs::write(&path, crate::export::TWO_MASTERS).unwrap();
    let sequences = dir.join("seq.uvs");
    std::fs::write(&sequences, "0041 FE00; A\n").unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let r = run(&mut s, "font.compile", json!({ "formats": ["variable-cff2"], "timestamp": 0, "cff": { "warnUnhinted": true } }));
    assert!(all_warnings(&r).iter().any(|w| w.contains("no stem hints") && w.contains("`A`")), "{r}");

    let plain = build(&mut s, &dir.join("plain.ttf"), json!({ "formats": ["variable"] }));
    let with = build(&mut s, &dir.join("with.ttf"), json!({ "formats": ["variable"], "uvsFile": sequences }));
    let variant = |bytes: &[u8]| skrifa::FontRef::new(bytes).unwrap().charmap().map_variant(0x41u32, 0xFE00u32);
    assert_eq!(variant(&plain), None);
    assert_eq!(variant(&with), Some(skrifa::charmap::MapVariant::UseDefault));
    let hinted = build(&mut s, &dir.join("hinted.ttf"), json!({ "formats": ["variable"], "autohint": true }));
    assert_ne!(hinted, plain, "the autohinter runs on the variable font");
    std::fs::remove_dir_all(&dir).unwrap();
}
