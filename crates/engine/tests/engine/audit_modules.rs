//! Check modules in the audit (M13.5, row `plugin.kind.check`): their findings join `audit.run`
//! under `check.plugin.<module>.<name>`, reach the results the canvas markers read, and go away
//! with the module.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Installs a check module `id` that reports `output` on every layer.
fn install_check(s: &mut Session, id: &str, output: Value) {
    let manifest = json!({"id": id, "name": format!("Test {id}"), "version": "1", "kind": "check", "params": {}}).to_string();
    s.extensions_mut().registry.install_bytes(&glyphcraft_plugins::fixtures::returning(&manifest, &output.to_string()), None).unwrap();
}

/// A document whose `A` has one square, with the id of `A`'s master layer.
fn square_doc() -> (Session, String) {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(0.0, 0.0, 100.0, 100.0), "closed": true}));
    let layer = s.font().unwrap().glyph("A").unwrap().layers[0].id.clone();
    (s, layer)
}

fn width_findings() -> Value {
    json!({"findings": [
        {"name": "wide", "severity": "warning", "message": "Too wide", "position": [10, 20]},
        {"name": "tiny", "severity": "error", "message": "Too small"},
    ]})
}

fn result<'a>(doc: &'a Value, check: &str) -> Option<&'a Value> {
    doc["results"].as_array().unwrap().iter().find(|r| r["check"] == check)
}

fn module_results(doc: &Value) -> usize {
    doc["results"].as_array().unwrap().iter().filter(|r| r["check"].as_str().unwrap().starts_with("check.plugin.")).count()
}

fn check_entry<'a>(doc: &'a Value, id: &str) -> Option<&'a Value> {
    doc["checks"].as_array().unwrap().iter().find(|c| c["id"] == id)
}

const WIDE: &str = "check.plugin.org.test.width.wide";
const TINY: &str = "check.plugin.org.test.width.tiny";

#[test]
fn plugin_kind_check_findings_join_audit_run_and_the_markers() {
    let (mut s, layer) = square_doc();
    install_check(&mut s, "org.test.width", width_findings());

    let doc = run(&mut s, "audit.run", json!({"checks": ["check.plugin.*"], "glyphs": ["A"]}));
    let wide = result(&doc, WIDE).unwrap();
    assert_eq!(wide["severity"], "warn");
    assert_eq!(wide["message"], "Too wide");
    assert_eq!(wide["location"]["glyph"], "A");
    assert_eq!(wide["location"]["layer"], layer.as_str());
    assert_eq!(wide["location"]["point"], json!([10.0, 20.0]));
    assert_eq!(wide["fix"]["available"], false);
    assert_eq!(result(&doc, TINY).unwrap()["severity"], "fail");
    assert_eq!(check_entry(&doc, WIDE).unwrap()["status"], "warn");
    assert_eq!(check_entry(&doc, TINY).unwrap()["status"], "fail");
    assert_eq!((doc["summary"]["fail"].clone(), doc["summary"]["warn"].clone()), (json!(1), json!(1)));

    // What the canvas markers read: live audit's call, then the kept run for the edited glyph.
    let live = run(&mut s, "audit.run", json!({"profile": "outlines", "glyphs": ["A"], "layers": [layer]}));
    assert!(result(&live, WIDE).is_some(), "{live:#}");
    let kept = run(&mut s, "audit.results", json!({"glyphs": ["A"]}));
    let wide = result(&kept, WIDE).unwrap();
    assert_eq!((wide["location"]["layer"].clone(), wide["stale"].clone()), (json!(layer), json!(false)));

    // The filters of audit.run apply to module checks like the others.
    let doc = run(&mut s, "audit.run", json!({"checks": ["check.plugin.*"], "exclude": [WIDE], "glyphs": ["A"]}));
    assert!(result(&doc, WIDE).is_none() && result(&doc, TINY).is_some());
    let doc = run(&mut s, "audit.run", json!({"checks": [TINY], "glyphs": ["A"]}));
    assert_eq!(module_results(&doc), 1);
    let doc = run(&mut s, "audit.run", json!({"profile": "outlines", "groups": ["plugin"], "glyphs": ["A"]}));
    assert_eq!(doc["results"].as_array().unwrap().len(), 2);
    let doc = run(&mut s, "audit.run", json!({"profile": "outlines", "groups": ["outlines"], "glyphs": ["A"]}));
    assert_eq!(module_results(&doc), 0);
    let doc = run(&mut s, "audit.run", json!({"checks": ["check.plugin.*"], "minSeverity": "fail", "glyphs": ["A"]}));
    assert!(result(&doc, WIDE).is_none() && result(&doc, TINY).is_some());
}

/// A module passes in the kept run once all its results are ignored, and stands with them again when they are not.
#[test]
fn a_module_of_the_kept_run_passes_with_its_last_result_ignored() {
    let (mut s, _) = square_doc();
    install_check(&mut s, "org.test.width", width_findings());
    let ask = json!({"checks": ["check.plugin.*"], "glyphs": ["A"], "includePassed": true});
    let mut last = run(&mut s, "audit.run", ask.clone());
    for ignored in [None, Some(WIDE), Some(TINY)] {
        if let Some(check) = ignored {
            let id = result(&last, check).unwrap()["id"].clone();
            run(&mut s, "audit.ignoreIssue", json!({"result": id}));
        }
        let kept = run(&mut s, "audit.results", json!({}));
        last = run(&mut s, "audit.run", ask.clone());
        assert_eq!((&kept["checks"], &kept["summary"]["passed"]), (&last["checks"], &last["summary"]["passed"]), "{ignored:?}");
        assert_eq!(check_entry(&kept, "check.plugin.org.test.width").is_some(), ignored == Some(TINY), "{kept}");
        assert_eq!(check_entry(&kept, TINY).is_some(), ignored != Some(TINY), "{kept}");
    }
    run(&mut s, "edit.undo", json!({}));
    let kept = run(&mut s, "audit.results", json!({}));
    assert_eq!(check_entry(&kept, TINY).unwrap()["status"], "fail");
    assert!(check_entry(&kept, "check.plugin.org.test.width").is_none());
}

#[test]
fn a_layer_module_runs_under_a_profile_with_any_check_of_the_source() {
    let (mut s, _) = square_doc();
    install_check(&mut s, "org.test.width", width_findings());
    // A check of one glyph across the masters, none of a single layer.
    run(&mut s, "audit.profile.save", json!({"profile": "glyphs", "checks": ["check.components.misaligned"]}));
    let doc = run(&mut s, "audit.run", json!({"profile": "glyphs", "glyphs": ["A"]}));
    assert_eq!(module_results(&doc), 2, "{doc:#}");
}

#[test]
fn plugin_kind_check_removing_the_module_removes_its_checks() {
    let (mut s, _) = square_doc();
    install_check(&mut s, "org.test.width", width_findings());
    let audit = |s: &mut Session| run(s, "audit.run", json!({"checks": ["check.plugin.*"], "glyphs": ["A"], "includePassed": true}));
    assert_eq!(module_results(&audit(&mut s)), 2);

    s.extensions_mut().registry.set_enabled("org.test.width", false).unwrap();
    assert_eq!(module_results(&audit(&mut s)), 0);
    s.extensions_mut().registry.set_enabled("org.test.width", true).unwrap();

    s.extensions_mut().safe_mode = true;
    assert_eq!(module_results(&audit(&mut s)), 0);
    s.extensions_mut().safe_mode = false;
    assert_eq!(module_results(&audit(&mut s)), 2);

    assert!(s.extensions_mut().registry.remove("org.test.width"));
    let doc = audit(&mut s);
    assert_eq!(module_results(&doc), 0);
    assert!(check_entry(&doc, WIDE).is_none());
    assert_eq!(module_results(&run(&mut s, "audit.results", json!({}))), 0);
}

#[test]
fn plugin_kind_check_failing_module_is_an_error_and_changes_nothing() {
    let (mut s, _) = square_doc();
    install_check(&mut s, "org.test.broken", json!({"error": "no metrics"}));
    install_check(&mut s, "org.test.far", json!({"findings": [{"name": "x", "severity": "info", "message": "far", "position": [1e9, 0]}]}));
    install_check(&mut s, "org.test.quiet", json!({"findings": []}));
    let before = serde_json::to_value(s.font().unwrap()).unwrap();

    let doc = run(&mut s, "audit.run", json!({"checks": ["check.plugin.*"], "includePassed": true}));
    let broken = check_entry(&doc, "check.plugin.org.test.broken").unwrap();
    assert_eq!(broken["status"], "error");
    assert!(broken["message"].as_str().unwrap().contains("no metrics"), "{broken}");
    assert_eq!(check_entry(&doc, "check.plugin.org.test.far").unwrap()["status"], "error");
    assert_eq!(check_entry(&doc, "check.plugin.org.test.quiet").unwrap()["status"], "pass");
    assert_eq!(doc["summary"]["errors"], 2);
    assert_eq!(module_results(&doc), 0);
    assert_eq!(serde_json::to_value(s.font().unwrap()).unwrap(), before);
}

/// Installs a check module from its WebAssembly text.
fn install_wat(s: &mut Session, text: &str) {
    s.extensions_mut().registry.install_bytes(&::wat::parse_str(text).unwrap(), None).unwrap();
}

/// Installs a check module of `scope` that lists the checks `names` and always reports `output`.
fn install_scoped(s: &mut Session, id: &str, scope: &str, names: &[&str], output: Value) {
    let checks: Vec<Value> = names.iter().map(|n| json!({"name": n})).collect();
    let manifest = json!({"id": id, "name": format!("Test {id}"), "kind": "check", "scope": scope, "checks": checks}).to_string();
    s.extensions_mut().registry.install_bytes(&glyphcraft_plugins::fixtures::returning(&manifest, &output.to_string()), None).unwrap();
}

/// Two saved sources, the first with a licence description, the second without.
fn two_sources(tag: &str) -> (std::path::PathBuf, [std::path::PathBuf; 2]) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-audit-modules-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let paths = [dir.join("One.glyphcraft"), dir.join("Two.glyphcraft")];
    for (i, path) in paths.iter().enumerate() {
        let mut s = Session::with_document();
        if i == 0 {
            run(&mut s, "font.info.setLocalizedValue", json!({"scope": "font", "key": "licenses", "language": "dflt", "value": "OFL"}));
        }
        run(&mut s, "file.saveAs", json!({"path": path}));
    }
    (dir, paths)
}

const LICENSE: &str = "check.plugin.org.test.license.license";
const LICENSE_URL: &str = "check.plugin.org.test.license.license-url";

/// The font ids of the results of `check`.
fn fonts_of(doc: &Value, check: &str) -> Vec<String> {
    doc["results"].as_array().unwrap().iter().filter(|r| r["check"] == check).map(|r| r["location"]["font"].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_binary_module_reads_name_in_each_font_and_a_profile_turns_a_check_off() {
    let (dir, paths) = two_sources("binary");
    let mut s = Session::with_document();
    install_wat(&mut s, &glyphcraft_plugins::wat::license_check("org.test.license"));

    let doc = run(&mut s, "audit.run", json!({"target": paths, "checks": ["check.plugin.*"]}));
    // f0 and f1 are the sources, f2 and f3 the fonts compiled from them: only Two has no licence.
    assert_eq!(fonts_of(&doc, LICENSE), ["f3"], "{doc:#}");
    assert_eq!(fonts_of(&doc, LICENSE_URL), ["f2", "f3"]);
    let found = result(&doc, LICENSE).unwrap();
    assert_eq!(
        (found["severity"].clone(), found["location"]["table"].clone(), found["location"]["nameId"].clone()),
        (json!("fail"), json!("name"), json!(13))
    );

    run(
        &mut s,
        "audit.profile.save",
        json!({
            "profile": "quiet",
            "include": ["universal"],
            "exclude": [LICENSE_URL],
            "overrides": [{"check": LICENSE, "severity": "info"}],
        }),
    );
    let doc = run(&mut s, "audit.run", json!({"target": paths, "profile": "quiet"}));
    assert!(fonts_of(&doc, LICENSE_URL).is_empty());
    // `universal` has checks of CFF fonts, so each source is compiled as TrueType and as CFF: f2 and f3 are One, f4
    // and f5 Two, and a module's check reads the TrueType font.
    assert_eq!(fonts_of(&doc, LICENSE), ["f4"]);
    assert_eq!(result(&doc, LICENSE).unwrap()["severity"], "info");
    // A profile without binary checks does not run the module, unless it names it.
    let doc = run(&mut s, "audit.run", json!({"target": paths, "profile": "outlines"}));
    assert_eq!(module_results(&doc), 0);
    run(&mut s, "audit.profile.save", json!({"profile": "licences", "checks": [LICENSE]}));
    let doc = run(&mut s, "audit.run", json!({"target": paths, "profile": "licences"}));
    assert_eq!((fonts_of(&doc, LICENSE), module_results(&doc)), (vec!["f3".to_string()], 1));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_module_past_its_budget_is_an_error() {
    let mut s = Session::with_document();
    let manifest = r#"{"id":"org.test.spin","name":"Spin","kind":"check","scope":"binary","checks":[{"name":"x"}],"tables":["head"]}"#;
    install_wat(&mut s, &glyphcraft_plugins::wat::module(manifest, "(loop $l (br $l)) (i64.const 0)", "", 1));
    let doc = run(&mut s, "audit.run", json!({"checks": ["check.plugin.*"]}));
    let entry = check_entry(&doc, "check.plugin.org.test.spin").unwrap();
    assert_eq!(entry["status"], "error");
    assert!(entry["message"].as_str().unwrap().contains("instruction budget"), "{entry}");
    assert_eq!((doc["summary"]["errors"].clone(), module_results(&doc)), (json!(1), 0));
}

#[test]
fn source_and_family_modules_read_their_targets_or_are_skipped() {
    let (dir, paths) = two_sources("family");
    let mut s = Session::with_document();
    let found = |finding: Value| json!({"findings": [finding]});
    install_scoped(
        &mut s,
        "org.test.src",
        "source",
        &["glyph"],
        found(json!({"name": "glyph", "severity": "warning", "message": "m", "glyph": "A"})),
    );
    install_scoped(
        &mut s,
        "org.test.fam",
        "family",
        &["odd"],
        found(json!({"name": "odd", "severity": "error", "message": "m", "font": 1, "table": "OS/2"})),
    );
    install_scoped(&mut s, "org.test.far", "family", &["odd"], found(json!({"name": "odd", "severity": "error", "message": "m", "font": 9})));
    install_scoped(&mut s, "org.test.other", "binary", &["listed"], found(json!({"name": "unlisted", "severity": "info", "message": "m"})));

    let doc = run(&mut s, "audit.run", json!({"checks": ["check.plugin.*"]}));
    assert_eq!(result(&doc, "check.plugin.org.test.src.glyph").unwrap()["location"]["glyph"], "A");
    assert_eq!(check_entry(&doc, "check.plugin.org.test.fam").unwrap()["status"], "skipped");
    assert_eq!(doc["summary"]["skipped"], 2);
    let other = check_entry(&doc, "check.plugin.org.test.other").unwrap();
    assert!(other["message"].as_str().unwrap().contains("not among"), "{other}");

    let doc = run(&mut s, "audit.run", json!({"target": paths, "checks": ["check.plugin.*"]}));
    assert_eq!(fonts_of(&doc, "check.plugin.org.test.src.glyph"), ["f0", "f1"]);
    let odd = result(&doc, "check.plugin.org.test.fam.odd").unwrap();
    assert_eq!((odd["location"]["font"].clone(), odd["location"]["table"].clone()), (json!("f3"), json!("OS/2")));
    assert_eq!(check_entry(&doc, "check.plugin.org.test.far").unwrap()["status"], "error");

    let doc = run(&mut s, "audit.run", json!({"checks": ["check.plugin.*"], "scope": ["source"]}));
    assert_eq!(module_results(&doc), 1);
    assert!(check_entry(&doc, "check.plugin.org.test.fam").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_selected_module_check_that_no_module_has_is_warned_about() {
    let (mut s, _) = square_doc();
    install_scoped(&mut s, "org.test.license", "binary", &["license"], json!({"findings": []}));
    let warned = |s: &mut Session, id: &str| run(s, "audit.run", json!({"checks": [id]}))["warnings"].to_string();
    assert!(!warned(&mut s, LICENSE).contains(LICENSE));
    assert!(warned(&mut s, LICENSE_URL).contains(LICENSE_URL), "the module lists no such check");
    assert!(warned(&mut s, "check.plugin.no.such").contains("check.plugin.no.such"));
}
