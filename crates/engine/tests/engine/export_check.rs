//! What stops an export, listed at once (`file.exportCheck` and the errors of the export commands).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Instance, Path as ModelPath, Shape};
use serde_json::{Value, json};

use crate::export::TWO_MASTERS;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-export-check-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The test family; with `broken`, its `A` is not compatible.
fn two_masters(dir: &Path, broken: bool) -> Session {
    let path = dir.join("TestSans.glyphs");
    let text = if broken { TWO_MASTERS.replacen("(80,0,l),", "", 1) } else { TWO_MASTERS.to_string() };
    std::fs::write(&path, text).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    s
}

fn kinds(errors: &Value) -> Vec<&str> {
    errors.as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap()).collect()
}

/// Three bad names, a code point on two glyphs and feature code that does not compile are five
/// errors of one run, which writes nothing; the check lists the same without exporting.
#[test]
fn one_run_lists_every_problem_and_writes_nothing() {
    let dir = temp("names");
    let mut s = two_masters(&dir, false);
    s.edit("Add", |font| {
        for (name, cp) in [("a b", 0xE000), ("1one", 0xE001), ("d\u{e9}", 0xE002), ("second", 0x41)] {
            font.add_glyph(name, vec![cp], 500.0)?;
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub A by A;\nsub nothere by A;"}));
    let out = dir.join("out");
    for (command, tab) in [("file.exportStatic", "otf"), ("file.exportVariable", "variable"), ("file.exportAll", "otf")] {
        let error = s.execute(command, &json!({ "destination": out, "timestamp": 0 })).unwrap_err();
        let data = error.data().cloned().unwrap_or_else(|| panic!("{command}: {error}"));
        let found = kinds(&data["errors"]);
        assert_eq!(found.iter().filter(|k| **k == "glyphName").count(), 3, "{command}: {data}");
        assert!(found.contains(&"features"), "{command}: {data}");
        assert!(error.to_string().contains("`1one`") && error.to_string().contains("problems stop the export"), "{error}");
        assert!(!out.exists(), "{command} wrote something");
        let check = run(&mut s, "file.exportCheck", json!({ "tab": tab }));
        assert_eq!((&check["ok"], kinds(&check["errors"])), (&json!(false), found), "{command}: {check}");
    }
    let data = s.execute("file.exportVariable", &json!({})).unwrap_err().data().cloned().unwrap();
    let of = |kind: &str| data["errors"].as_array().unwrap().iter().find(|e| e["kind"] == kind).unwrap().clone();
    assert_eq!((&of("glyphName")["glyph"], &of("glyphName")["position"]), (&json!("a b"), &json!(2)));
    assert_eq!(of("codepoint")["glyphs"], json!(["A", "second"]));
    assert_eq!((&of("features")["entry"]["name"], &of("features")["line"]), (&json!("liga"), &json!(2)), "{data}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// By default an instance with incompatible layers stops every static export and the plan, naming
/// the glyph, and nothing is written; instances at the masters export on their own.
#[test]
fn an_incompatible_instance_stops_a_static_export() {
    let dir = temp("strict");
    let mut s = two_masters(&dir, true);
    let out = dir.join("out");
    for command in ["file.exportStatic", "file.exportAll", "font.compile", "font.compilePlan"] {
        let params = match command {
            "font.compilePlan" => json!({ "formats": ["ttf"] }),
            "font.compile" => json!({ "formats": ["ttf"], "destination": out, "timestamp": 0 }),
            _ => json!({ "destination": out, "timestamp": 0 }),
        };
        let error = s.execute(command, &params).unwrap_err().to_string();
        assert!(error.contains("`A`") && error.contains("not compatible"), "{command}: {error}");
        assert!(!out.exists(), "{command} wrote something");
    }
    let check = run(&mut s, "file.exportCheck", json!({}));
    assert_eq!((&check["ok"], kinds(&check["errors"])), (&json!(false), vec!["incompatible"]), "{check}");
    assert_eq!((&check["errors"][0]["glyph"], &check["errors"][0]["instances"]), (&json!("A"), &json!(["Medium"])), "{check}");
    let data = s.execute("file.exportStatic", &json!({ "destination": out })).unwrap_err().data().cloned().unwrap();
    assert_eq!(kinds(&data["errors"]), ["incompatible"], "{data}");
    run(&mut s, "file.exportStatic", json!({ "instances": ["Regular"], "destination": out, "timestamp": 0 }));
    assert!(out.join("TestSans-Regular.ttf").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A path that runs the other way round in one master joins node by node and turns inside out in
/// between. Every export that blends it writes its files and warns of it before all else, and so does
/// the check; a person who means it, or turns it round, hears nothing.
#[test]
fn a_path_that_runs_the_other_way_round_is_the_first_warning_of_an_export() {
    const CHECK: &str = "check.variations.wrongStartPoint";
    let dir = temp("opposite");
    let mut s = two_masters(&dir, false);
    let turn = json!({ "glyph": "A", "layer": "m02", "shapes": [0] });
    let good = s.font().unwrap().glyph("A").unwrap().layers.clone();
    run(&mut s, "path.reverseContours", turn.clone());
    let told = |v: &Value| v["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains("turns inside out")).count();
    let exports = [
        ("file.exportStatic", json!({})),
        ("file.exportVariable", json!({})),
        ("font.compile", json!({ "formats": ["ttf"] })),
        ("font.compile", json!({ "formats": ["variable"], "instances": false })),
        ("font.compile", json!({ "formats": ["ttf-interpolatable"] })),
        ("file.exportCheck", json!({ "tab": "otf" })),
        ("file.exportCheck", json!({ "tab": "variable" })),
    ];
    for (i, (command, params)) in exports.iter().enumerate() {
        let mut params = params.clone();
        if *command != "file.exportCheck" {
            params["destination"] = json!(dir.join(i.to_string()));
            params["timestamp"] = json!(0);
        }
        let out = run(&mut s, command, params.clone());
        assert_eq!(told(&out), 1, "{command} {params}: {out}");
        let first = out["warnings"][0].as_str().unwrap();
        assert!(first.starts_with("glyph `A` turns inside out between its drawings: shape 1 runs the other way round"), "{command}: {out}");
        assert!(out.get("ok").is_none_or(|ok| ok == &json!(true)), "{command} {params}: {out}");
    }
    run(&mut s, "audit.fix", json!({ "checks": [CHECK], "glyphs": ["A"], "safeOnly": false, "keepOriginal": "none" }));
    assert_eq!(s.font().unwrap().glyph("A").unwrap().layers, good);
    assert_eq!(told(&run(&mut s, "file.exportCheck", json!({}))), 0);

    run(&mut s, "path.reverseContours", turn);
    run(&mut s, "audit.ignoreIssue", json!({ "check": CHECK, "glyph": "A" }));
    for tab in ["otf", "variable"] {
        assert_eq!(told(&run(&mut s, "file.exportCheck", json!({ "tab": tab }))), 0, "{tab}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A small counter that closes past itself in the heavy master looks like one that runs the other way
/// round. The font is right, and its files are written.
#[test]
fn a_counter_that_closes_past_itself_stops_no_export() {
    let dir = temp("closed-counter");
    let mut s = two_masters(&dir, false);
    s.edit("Add", |font| {
        let mut glyph = font.glyph_mut("A").unwrap();
        for (layer, (w, h)) in glyph.layers.iter_mut().zip([(50.0, 40.0), (-20.0, 38.0)]) {
            let mut path = ModelPath::rect(0.0, 0.0, 50.0, 40.0);
            for (node, (x, y)) in path.nodes.iter_mut().zip([(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]) {
                (node.x, node.y) = (x, y);
            }
            layer.shapes.push(Shape::Path(path));
        }
        Ok(())
    })
    .unwrap();
    for (command, tab) in [("file.exportStatic", "otf"), ("file.exportVariable", "variable")] {
        run(&mut s, command, json!({ "destination": dir.join(tab), "timestamp": 0 }));
        assert_eq!(run(&mut s, "file.exportCheck", json!({ "tab": tab }))["ok"], json!(true), "{tab}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A path that begins at another node and folds stops nothing: fonts in use have such paths. The
/// warning stands before all others.
#[test]
fn a_path_that_folds_is_the_first_warning_of_an_export() {
    let dir = temp("folds");
    let mut s = two_masters(&dir, false);
    let before = run(&mut s, "file.exportStatic", json!({ "destination": dir.join("before"), "timestamp": 0 }));
    let folds = |v: &Value| v["warnings"].as_array().unwrap().iter().filter(|w| w.as_str().unwrap().contains("folds")).count();
    assert_eq!(folds(&before), 0, "{before}");
    run(&mut s, "path.makeNodeFirst", json!({ "glyph": "A", "layer": "m02", "point": [0, 2] }));
    for (command, tab) in [("file.exportStatic", "otf"), ("file.exportVariable", "variable")] {
        let out = run(&mut s, command, json!({ "destination": dir.join(tab), "timestamp": 0 }));
        assert_eq!(folds(&out), 1, "{command}: {out}");
        assert!(out["warnings"][0].as_str().unwrap().starts_with("glyph `A` folds between its drawings: shape 1 begins"), "{command}: {out}");
        let check = run(&mut s, "file.exportCheck", json!({ "tab": tab }));
        assert_eq!((&check["ok"], folds(&check)), (&json!(true), 1), "{command}: {check}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// An incompatible glyph that Remove Glyphs leaves out stops neither the export nor the check, and
/// with `strict: false` no instance is skipped for it; as a component of an exported glyph it stops
/// both, which name it.
#[test]
fn the_check_and_the_export_agree_about_a_removed_incompatible_glyph() {
    use glyphcraft_engine::model::plist::openstep::parse_value;
    let dir = temp("removed");
    let mut s = two_masters(&dir, true);
    s.edit("Remove Glyphs", |font| {
        let value = parse_value("(A)").unwrap();
        std::sync::Arc::make_mut(&mut font.info).params.0.push(glyphcraft_engine::model::Param::new("Remove Glyphs", value));
        font.add_glyph("B", vec![0x42], 500.0)?;
        Ok(())
    })
    .unwrap();
    for (strict, out) in [(true, "strict"), (false, "lenient")] {
        let params = json!({ "destination": dir.join(out), "strict": strict, "timestamp": 0 });
        let check = run(&mut s, "file.exportCheck", json!({ "params": params }));
        let skips_medium = |reply: &Value| reply["skipped"].as_array().is_some_and(|l| l.iter().any(|v| v["instance"] == "Medium"));
        assert!(check["ok"] == json!(true) && !skips_medium(&check), "{check}");
        let export = run(&mut s, "file.exportStatic", params);
        assert!(!skips_medium(&export), "{export}");
        assert!(export["fonts"].as_array().unwrap().iter().any(|f| f["instance"] == "Medium"), "{export}");
    }

    s.edit("Use A", |font| {
        for layer in &mut font.glyph_mut("B")?.layers {
            layer.shapes.push(glyphcraft_engine::model::Shape::Component(glyphcraft_engine::model::Component::new("A", 0.0, 0.0)));
        }
        Ok(())
    })
    .unwrap();
    let check = run(&mut s, "file.exportCheck", json!({}));
    assert_eq!((kinds(&check["errors"]), &check["errors"][0]["glyph"]), (vec!["incompatible"], &json!("A")), "{check}");
    assert_eq!(check["errors"][0]["instances"], json!(["Medium"]), "{check}");
    let error = s.execute("file.exportStatic", &json!({ "destination": dir.join("base"), "timestamp": 0 })).unwrap_err();
    assert!(error.to_string().contains("`A`") && !dir.join("base").exists(), "{error}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An incompatible glyph whose own export flag is off stops the static and the variable export, and
/// the checks of both name it, once an exported glyph draws it; with `strict: false` the skipped
/// instance names it. Until then it stops nothing.
#[test]
fn an_incompatible_glyph_that_does_not_export_stops_an_export_that_draws_it() {
    use glyphcraft_engine::model::{Component, Shape};
    let dir = temp("hidden");
    let mut s = two_masters(&dir, true);
    s.edit("Hide A", |font| {
        font.glyph_mut("A")?.export = false;
        font.add_glyph("B", vec![0x42], 500.0)?;
        Ok(())
    })
    .unwrap();
    for tab in ["otf", "variable"] {
        let check = run(&mut s, "file.exportCheck", json!({ "tab": tab }));
        assert_eq!(check["ok"], json!(true), "{tab}: {check}");
    }
    s.edit("Use A", |font| {
        for layer in &mut font.glyph_mut("B")?.layers {
            layer.shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
        }
        Ok(())
    })
    .unwrap();
    for (command, tab) in [("file.exportStatic", "otf"), ("file.exportVariable", "variable")] {
        let check = run(&mut s, "file.exportCheck", json!({ "tab": tab }));
        assert_eq!((kinds(&check["errors"]), &check["errors"][0]["glyph"]), (vec!["incompatible"], &json!("A")), "{tab}: {check}");
        let error = s.execute(command, &json!({ "destination": dir.join(tab), "timestamp": 0 })).unwrap_err();
        assert!(error.to_string().contains("`A`") || error.to_string().contains(": A"), "{command}: {error}");
        assert!(!dir.join(tab).exists(), "{command} wrote something");
    }
    let reply = run(&mut s, "file.exportStatic", json!({ "destination": dir.join("lenient"), "strict": false, "timestamp": 0 }));
    let skipped = &reply["skipped"][0];
    assert_eq!((&skipped["instance"], &skipped["glyphs"][0]["glyph"]), (&json!("Medium"), &json!("A")), "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// With `strict: false` an instance that cannot be interpolated is skipped with its reason and the
/// glyph that keeps it from being; the fonts at the masters are written, and the check says so
/// before.
#[test]
fn a_skipped_instance_names_its_glyphs() {
    let dir = temp("skipped");
    let mut s = two_masters(&dir, true);
    let check = run(&mut s, "file.exportCheck", json!({ "params": { "destination": dir.join("out"), "strict": false } }));
    let reply = run(&mut s, "file.exportStatic", json!({ "destination": dir.join("out"), "strict": false, "timestamp": 0 }));
    assert_eq!((&check["ok"], &check["files"]), (&json!(true), &json!(reply["fonts"].as_array().unwrap().len())), "{check}");
    assert_eq!(check["skipped"], reply["skipped"], "{check} {reply}");
    let skipped = &reply["skipped"][0];
    assert_eq!((&skipped["instance"], &skipped["glyphs"][0]["glyph"]), (&json!("Medium"), &json!("A")), "{reply}");
    assert!(skipped["glyphs"][0]["layer"].is_string(), "{reply}");

    // The plan names the files that will be missing.
    let plan =
        run(&mut s, "font.compilePlan", json!({ "formats": ["ttf"], "containers": ["plain", "woff2"], "strict": false, "sections": ["outputs"] }));
    let missing: Vec<&str> = plan["skipped"][0]["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!((&plan["skipped"][0]["instance"], missing), (&json!("Medium"), vec!["TestSans-Medium.ttf", "TestSans-Medium.woff2"]), "{plan}");

    let only = s.execute("file.exportStatic", &json!({ "instances": ["Medium"], "strict": false })).unwrap_err();
    assert_eq!(only.data().unwrap()["skipped"][0]["instance"], "Medium");
    let variable = run(&mut s, "file.exportCheck", json!({ "tab": "variable" }));
    assert_eq!((kinds(&variable["errors"]), &variable["errors"][0]["glyph"]), (vec!["incompatible"], &json!("A")), "{variable}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The errors of an export of two documents of one title say which of them they are about.
#[test]
fn errors_of_documents_with_one_title_name_the_document() {
    let dir = temp("titles");
    let mut s = Session::new();
    for folder in ["one", "two"] {
        let path = dir.join(folder).join("TestSans.glyphs");
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::write(&path, TWO_MASTERS).unwrap();
        run(&mut s, "file.open", json!({ "path": path }));
    }
    s.edit("Add", |font| {
        font.add_glyph("1one", vec![0xE001], 500.0)?;
        Ok(())
    })
    .unwrap();
    let id = s.active().unwrap().id;
    let error = s.execute("file.exportAll", &json!({ "destination": dir.join("out"), "timestamp": 0 })).unwrap_err();
    let data = error.data().cloned().unwrap();
    let bad = data["errors"].as_array().unwrap().iter().find(|e| e["kind"] == "glyphName").unwrap();
    assert_eq!((&bad["document"], &bad["documentId"]), (&json!("TestSans"), &json!(id)), "{data}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The `features` errors of a check of the Variable Fonts tab.
fn variable_feature_errors(s: &mut Session) -> Vec<Value> {
    let check = run(s, "file.exportCheck", json!({ "tab": "variable" }));
    check["errors"].as_array().unwrap().iter().filter(|e| e["kind"] == "features").cloned().collect()
}

const HEAVY: &str = "conditionset heavy {\n  wght 600 700;\n} heavy;\n";

/// H4.cmpl.1: the Variable Fonts tab compiles the feature code as the variable export does,
/// variable syntax included, and names the masters an error is met at.
#[test]
fn the_variable_tab_checks_variable_feature_code_at_every_master() {
    let dir = temp("variable-code");
    let mut s = two_masters(&dir, false);

    // A clean variation block: nothing to report.
    let block = |glyph: &str| format!("{HEAVY}variation rvrn heavy {{\n  sub A by {glyph};\n}} rvrn;\n");
    run(&mut s, "font.features.addPrefix", json!({ "name": "conditions", "code": block("A") }));
    assert_eq!(variable_feature_errors(&mut s), Vec::<Value>::new());

    // A bad glyph name inside it is the variable export's error.
    run(&mut s, "font.features.setCode", json!({ "kind": "prefix", "name": "conditions", "code": block("nothere") }));
    let errors = variable_feature_errors(&mut s);
    assert!(errors.iter().any(|e| e["entry"]["name"] == "conditions" && e["line"] == 5), "{errors:?}");
    assert!(errors.iter().all(|e| e.get("masters").is_none()), "{errors:?}");
    run(&mut s, "font.features.setCode", json!({ "kind": "prefix", "name": "conditions", "code": block("A") }));

    // A number value the second master lacks reads 0 there, where the token divides by it.
    s.edit("Numbers", |font| {
        font.numbers.edit().push(glyphcraft_model::NumberDef { name: "shift".into(), ..Default::default() });
        std::sync::Arc::make_mut(&mut font.masters)[0].number_values = glyphcraft_model::Keyed::as_read(vec![2.0]);
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.features.addFeature", json!({ "tag": "kern", "code": "pos A ${100 / shift};" }));
    let errors = variable_feature_errors(&mut s);
    let zero = errors.iter().find(|e| e["message"].as_str().unwrap().contains("divides by zero")).unwrap_or_else(|| panic!("{errors:?}"));
    assert_eq!(zero["masters"], json!(["Bold"]), "{errors:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A check looks at 64 fonts; when the export has more, a warning says so.
#[test]
fn a_check_of_more_fonts_than_it_looks_at_says_so() {
    let dir = temp("many");
    let mut s = two_masters(&dir, false);
    s.edit("Add", |font| {
        let master = font.default_master()?.location.clone();
        let instance = |i: usize| Instance { name: format!("Style {i}"), location: master.clone(), ..Default::default() };
        *Arc::make_mut(&mut font.instances) = (0..64).map(instance).collect();
        Ok(())
    })
    .unwrap();
    let limited = |check: &Value| check["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().starts_with("only the first 64 of"));
    let check = run(&mut s, "file.exportCheck", json!({}));
    assert!(!limited(&check), "{check}");
    s.edit("Add", |font| {
        let last = Instance { name: "Last".into(), ..font.instances[0].clone() };
        Arc::make_mut(&mut font.instances).push(last);
        Ok(())
    })
    .unwrap();
    let check = run(&mut s, "file.exportCheck", json!({}));
    assert!(limited(&check), "{check}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `Axis Mappings` of the Weight axis, `(user, design)`.
fn map_weight(s: &mut Session, points: &[(f64, f64)]) {
    s.edit("Map", |font| {
        let info = Arc::make_mut(&mut font.info);
        info.params = glyphcraft_interp::params::set_axis_mappings(&info.params, "wght", points).unwrap();
        Ok(())
    })
    .unwrap();
}

/// The left and right edge and the advance of `A` in the font at `path`, at `wght`.
fn letter(path: &Path, wght: f32) -> (f32, f32, f32) {
    use skrifa::MetadataProvider;
    use skrifa::instance::Size;
    let bytes = std::fs::read(path).unwrap();
    let font = skrifa::FontRef::new(&bytes).unwrap();
    let at = font.axes().location([("wght", wght)]);
    let glyph = font.charmap().map('A').unwrap();
    let metrics = font.glyph_metrics(Size::unscaled(), &at);
    let bounds = metrics.bounds(glyph).unwrap();
    (bounds.x_min, bounds.x_max, metrics.advance_width(glyph).unwrap())
}

/// One code on two glyphs stops the files that hold both, static and variable, and they say which glyphs and which code. A
/// style whose Remove Glyphs takes one of them out is written.
#[test]
fn a_code_on_two_glyphs_stops_only_the_files_that_hold_both() {
    use glyphcraft_engine::model::plist::openstep::parse_value;
    let dir = temp("one-code");
    let out = dir.join("out");
    let mut s = two_masters(&dir, false);
    s.edit("One code twice", |font| {
        font.add_glyph("second", vec![0x41], 500.0)?;
        let style = std::sync::Arc::make_mut(&mut font.instances).iter_mut().find(|i| i.name == "Medium").unwrap();
        style.params.0.push(glyphcraft_engine::model::Param::new("Remove Glyphs", parse_value("(second)").unwrap()));
        Ok(())
    })
    .unwrap();
    let styles = s.font().unwrap().instances.iter().filter(|i| i.exports).count();
    assert!(styles > 1, "an exported style beside Medium");

    let check = run(&mut s, "file.exportCheck", json!({}));
    let error = &check["errors"][0];
    assert_eq!(
        (kinds(&check["errors"]), &error["glyphs"], &error["codepoint"]),
        (vec!["codepoint"], &json!(["A", "second"]), &json!(0x41)),
        "{check}"
    );
    let stopped = error["instances"].as_array().unwrap();
    assert!(stopped.len() == styles - 1 && !stopped.contains(&json!("Medium")), "{check}");
    assert_eq!(check["files"], json!(1), "{check}");

    let both = json!({ "formats": ["ttf", "variable"], "destination": out });
    for command in ["font.compilePlan", "font.compile"] {
        let reply = run(&mut s, command, both.clone());
        let made = reply[if command == "font.compile" { "fonts" } else { "outputs" }].as_array().unwrap();
        assert_eq!(made.iter().map(|f| f["instance"].as_str().unwrap()).collect::<Vec<_>>(), ["Medium"], "{command}: {reply}");
        let left = reply["skipped"].as_array().unwrap();
        assert_eq!(left.len(), styles, "the other styles and the variable font: {reply}");
        for entry in left {
            assert!(entry["reason"].as_str().unwrap().starts_with("U+0041 is mapped to both `A` and `second`"), "{entry}");
            assert!(entry["error"] == true && !entry["files"].as_array().unwrap().is_empty(), "{entry}");
        }
    }
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1);

    // An export that is left without a file fails with the same words.
    let error = s.execute("file.exportVariable", &json!({ "destination": dir.join("vf") })).unwrap_err();
    assert_eq!(error.to_string(), "U+0041 is mapped to both `A` and `second`");
    assert_eq!(kinds(&error.data().unwrap()["errors"]), ["codepoint"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without a master at the end of the axis the variable font's Bold would have the outlines of the lightest master. It is an
/// error of that file: an older one stays as it was, and the single styles are written.
#[test]
fn a_variable_font_whose_axis_turns_back_is_not_written_and_the_others_are() {
    let dir = temp("turns-back");
    let out = dir.join("out");
    let mut s = two_masters(&dir, false);
    map_weight(&mut s, &[(400.0, 400.0), (600.0, 700.0), (700.0, 850.0)]);
    let both = json!({ "formats": ["ttf", "variable"], "destination": out, "timestamp": 0 });

    let check = run(&mut s, "file.exportCheck", json!({ "tab": "variable" }));
    assert_eq!((kinds(&check["errors"]), &check["errors"][0]["axis"], &check["ok"]), (vec!["axis"], &json!("wght"), &json!(false)), "{check}");
    let plan = run(&mut s, "font.compilePlan", json!({ "formats": ["ttf", "variable"], "destination": out }));
    let name = plan["skipped"][0]["files"][0]["name"].as_str().unwrap_or_else(|| panic!("{plan}")).to_string();
    assert!(plan["outputs"].as_array().unwrap().iter().all(|o| o["source"] != "variable"), "{plan}");

    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join(&name), b"an older font").unwrap();
    let made = run(&mut s, "font.compile", both.clone());
    let left = made["skipped"].as_array().unwrap().iter().find(|e| e["error"] == true).unwrap_or_else(|| panic!("{made}"));
    let reason = left["reason"].as_str().unwrap();
    assert!(reason.contains("Weight axis stands at 600, but the axis goes on to 700") && reason.contains("end the axis at 600"), "{reason}");
    assert!(!made["fonts"].as_array().unwrap().is_empty(), "{made}");
    for font in made["fonts"].as_array().unwrap() {
        assert_ne!(font["source"], "variable", "{made}");
        assert!(Path::new(font["files"][0]["path"].as_str().unwrap()).is_file(), "{made}");
    }
    assert_eq!(std::fs::read(out.join(&name)).unwrap(), b"an older font");

    let alone = s.execute("file.exportVariable", &json!({ "destination": out })).unwrap_err().to_string();
    assert!(alone.contains("the axis goes on to 700"), "{alone}");
    assert_eq!(std::fs::read(out.join(&name)).unwrap(), b"an older font");

    // With the axis ended at the last master the font is written, and its Bold is the drawing of Bold.
    map_weight(&mut s, &[(400.0, 400.0), (700.0, 700.0)]);
    let made = run(&mut s, "font.compile", both);
    assert!(made["skipped"].as_array().unwrap().iter().all(|e| e["error"] != true), "{made}");
    assert_eq!(letter(&out.join(&name), 700.0), (80.0, 620.0, 700.0));
    assert_eq!(letter(&out.join(&name), 400.0), (100.0, 500.0, 600.0));
    let _ = std::fs::remove_dir_all(&dir);
}

/// One variable font setting with a fault costs its own file alone.
#[test]
fn of_two_variable_fonts_the_one_that_turns_back_stays_out() {
    let dir = temp("two-settings");
    let mut s = two_masters(&dir, false);
    let wide = glyphcraft_interp::params::set_axis_mappings(&Default::default(), "wght", &[(400.0, 400.0), (900.0, 900.0)]).unwrap();
    s.edit("Settings", |font| {
        let setting = |name: &str, params| Instance { name: name.into(), kind: Some("variable".into()), params, ..Default::default() };
        *Arc::make_mut(&mut font.instances) = vec![setting("Sound", Default::default()), setting("Wide", wide)];
        Ok(())
    })
    .unwrap();
    let made = run(&mut s, "file.exportVariable", json!({ "destination": dir.join("out"), "timestamp": 0 }));
    assert_eq!((made["fonts"].as_array().unwrap().len(), &made["fonts"][0]["setting"]), (1, &json!("Sound")), "{made}");
    assert_eq!((&made["skipped"][0]["instance"], &made["skipped"][0]["error"]), (&json!("Wide"), &json!(true)), "{made}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An opened font whose `avar` map turns back, as a broken or hostile file has it, is not written again.
#[test]
fn an_opened_avar_that_turns_back_stops_the_variable_font() {
    let dir = temp("avar");
    let mut s = two_masters(&dir, false);
    map_weight(&mut s, &[(400.0, 400.0), (475.0, 550.0), (550.0, 625.0), (700.0, 700.0)]);
    let made = run(&mut s, "file.exportVariable", json!({ "destination": dir.join("out"), "timestamp": 0 }));
    let path = PathBuf::from(made["fonts"][0]["files"][0]["path"].as_str().unwrap());
    let mut bytes = std::fs::read(&path).unwrap();
    let word = |bytes: &[u8], at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let record = (12..).step_by(16).find(|at| &bytes[*at..*at + 4] == b"avar").unwrap();
    // The header, the count of the only axis, then pairs from -1, 0, 0.25, 0.5 and 1: what 0.5 leads to becomes 0.25.
    let value = word(&bytes, record + 8) + 8 + 2 + 3 * 4 + 2;
    bytes[value..value + 2].copy_from_slice(&0x1000u16.to_be_bytes());
    let broken = dir.join("Broken.ttf");
    std::fs::write(&broken, &bytes).unwrap();

    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": broken }));
    let refused = s.execute("file.exportVariable", &json!({ "destination": dir.join("again") })).unwrap_err().to_string();
    assert!(refused.contains("the mapping of the Weight axis turns back: 475 stands for 550, but 550 for 475"), "{refused}");
    let _ = std::fs::remove_dir_all(&dir);
}
