//! `cli.check.referenceIds`: the reference checker's ids and configuration files.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use serde_json::{Value, json};

const UPM: &str = "check.metrics.unitsPerEm";
const VERSION: &str = "check.names.versionString";
const SIZE: &str = "check.files.fileSize";

fn run(s: &mut Session, p: Value) -> Value {
    s.execute("audit.run", &p).unwrap_or_else(|e| panic!("audit.run {p}: {e}"))
}

/// The ids of the checks a run listed.
fn checks(doc: &Value) -> Vec<String> {
    let mut ids: Vec<String> = doc["checks"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
    ids.sort_unstable();
    ids
}

fn selected(p: Value) -> Vec<String> {
    let mut p = p;
    p["includePassed"] = json!(true);
    checks(&run(&mut Session::with_document(), p))
}

fn file(tag: &str, name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-reference-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

fn warnings(doc: &Value) -> String {
    doc["warnings"].as_array().map(|w| w.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

#[test]
fn current_and_old_ids_select_the_checks() {
    for id in ["opentype/unitsperem", "com.google.fonts/check/unitsperem", "OpenType/UnitsPerEm"] {
        assert_eq!(selected(json!({"checks": [id]})), [UPM], "{id}");
    }
    // One check carries out both of these.
    for id in ["opentype/font_version", "googlefonts/name/version_format", "com.google.fonts/check/name/version_format"] {
        assert_eq!(selected(json!({"checks": [id]})), [VERSION], "{id}");
    }
    // A part of an id selects every id that holds it, as the reference does.
    // The super-family check is in the strict profile, and a selection narrows the profile.
    let both = selected(json!({"checks": ["family/vertical_metrics"], "profile": "strict"}));
    assert!(both.contains(&"check.family.verticalMetrics".to_string()));
    assert!(both.contains(&"check.family.superfamilyVerticalMetrics".to_string()));
    // Our own ids keep their exact meaning.
    assert_eq!(selected(json!({"checks": [UPM]})), [UPM]);
    let left = selected(json!({"checks": [UPM, VERSION], "exclude": ["com.google.fonts/check/unitsperem"]}));
    assert_eq!(left, [VERSION]);
}

#[test]
fn unknown_ids_are_errors() {
    let mut s = Session::with_document();
    for id in ["no_such_check", "check.no.such", "com.google.fonts/check/no_such"] {
        assert!(s.execute("audit.run", &json!({"checks": [id]})).is_err(), "{id}");
    }
}

#[test]
fn a_toml_file_selects_overrides_and_sets_thresholds() {
    let path = file(
        "toml",
        "fontbakery.toml",
        "explicit_checks = [\"file_size\", \"opentype/unitsperem\", \"not_a_check\"]\n\
         colour = \"blue\"\n\
         [file_size]\nWARN_SIZE = 1\nFAIL_SIZE = 100000000\nOTHER = 3\n\
         [overrides.file_size]\nlarge-font = \"FAIL\"\nno-such-code = \"WARN\"\n",
    );
    let doc = run(&mut Session::with_document(), json!({"configFile": path, "includePassed": true}));
    assert_eq!(checks(&doc), [SIZE, UPM]);
    let large = doc["results"].as_array().unwrap().iter().find(|r| r["code"] == "large-font").expect("over the file's warn size");
    assert_eq!(large["severity"], "fail");
    let warned = warnings(&doc);
    for part in ["not_a_check", "colour", "OTHER", "no-such-code"] {
        assert!(warned.contains(part), "{part}: {warned}");
    }
    // The call's list replaces the file's.
    let doc = run(&mut Session::with_document(), json!({"configFile": path, "checks": [UPM], "includePassed": true}));
    assert_eq!(checks(&doc), [UPM]);
}

#[test]
fn a_yaml_file_reads_the_same_keys() {
    let path = file(
        "yaml",
        "config.yaml",
        "# house rules\nexplicit_checks:\n  - file_size  # sizes\n  - 'opentype/unitsperem'\nexclude_checks: [opentype/unitsperem]\nfile_size:\n  WARN_SIZE: 1\noverrides:\n  file_size:\n    large-font: INFO\n",
    );
    let doc = run(&mut Session::with_document(), json!({"configFile": path, "includePassed": true}));
    assert_eq!(checks(&doc), [SIZE]);
    assert_eq!(doc["results"][0]["severity"], "info");
}

#[test]
fn bad_files_are_refused() {
    let cases: [(&str, &str); 8] = [
        ("a.toml", "explicit_checks = 3\n"),
        ("b.toml", "explicit_checks = [\"nothing_like_it\"]\n"),
        ("c.toml", "[file_size]\nWARN_SIZE = \"big\"\n"),
        ("d.toml", "[file_size]\nWARN_SIZE = -1\n"),
        ("e.toml", "[overrides.file_size]\nlarge-font = \"LOUD\"\n"),
        ("f.yaml", "a: &x 1\n"),
        ("g.yaml", "a:\n\tb: 1\n"),
        ("h.toml", "not toml at all ["),
    ];
    let mut s = Session::with_document();
    for (name, text) in cases {
        let path = file("bad", name, text);
        assert!(s.execute("audit.run", &json!({"configFile": path})).is_err(), "{name}");
    }
    let big = file("bad", "big.toml", &"#".repeat((1 << 20) + 1));
    assert!(s.execute("audit.run", &json!({"configFile": big})).is_err());
    let deep = (0..40).map(|i| format!("{}k:\n", " ".repeat(i))).collect::<String>();
    let deep = file("bad", "deep.yaml", &deep);
    assert!(s.execute("audit.run", &json!({"configFile": deep})).is_err());
}

#[test]
fn a_file_outside_the_automation_root_is_refused() {
    let inside = file("root", "in.toml", "");
    let outside = file("outside", "out.toml", "");
    let roots = AutomationRoots::new(Some(inside.parent().unwrap()), None).unwrap().unwrap();
    let mut s = Session::with_document();
    let refused = confine(Some(&roots), || s.execute("audit.run", &json!({"configFile": outside})));
    assert!(refused.is_err());
}

/// The id map is what the check rows' `ref` fields say.
#[test]
fn the_id_map_matches_the_inventory() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rows: toml::Table = toml::from_str(&std::fs::read_to_string(root.join("spec/inventory/21-qa-checks.toml")).unwrap()).unwrap();
    let mut expected: Vec<String> = Vec::new();
    for row in rows.get("check").and_then(toml::Value::as_array).unwrap() {
        for part in row.get("ref").and_then(toml::Value::as_str).unwrap_or("").split(';') {
            let Some(rest) = part.trim().strip_prefix("fontbakery ") else { continue };
            if part.contains("also reports") || part.contains("rationale") {
                continue;
            }
            let line = format!("{}\t{}", rest.split_whitespace().next().unwrap(), row["id"].as_str().unwrap());
            if !expected.contains(&line) {
                expected.push(line);
            }
        }
    }
    let kept = std::fs::read_to_string(root.join("crates/audit/src/data/reference_ids.txt")).unwrap();
    assert_eq!(kept.lines().collect::<Vec<_>>(), expected);
}

/// Naming the shaping test folder runs its tests, in a profile that leaves the check out too.
#[test]
fn the_shaping_folder_of_a_file_is_run_in_any_profile() {
    let path = file("shaping", "config.yaml", "shaping:\n  test_directory: qa\n");
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir.join("qa")).unwrap();
    std::fs::write(dir.join("qa/a.json"), json!({"tests": [{"input": "A", "expectation": "B"}]}).to_string()).unwrap();
    let doc = run(&mut Session::with_document(), json!({"configFile": path}));
    assert_eq!(doc["profile"], "universal", "{doc}");
    assert!(doc["results"].as_array().unwrap().iter().any(|r| r["code"] == "shaping-differs"), "{}", doc["results"]);
}

#[test]
fn a_selected_check_the_profile_lacks_is_warned_about() {
    let mut s = Session::with_document();
    let doc = run(&mut s, json!({"checks": ["iso15008/proportions", UPM]}));
    let warned = warnings(&doc);
    assert!(warned.contains("check.vendor.iso15008Proportions") && !warned.contains(UPM), "{warned}");
    let doc = run(&mut s, json!({"checks": ["iso15008/proportions"], "profile": "legibility"}));
    assert_eq!(warnings(&doc), "", "the profile holds it");
}
