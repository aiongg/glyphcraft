//! `oracle`'s own options, as a user gives them. Nothing here runs a reference compiler: the
//! runs that need one are refused before it is looked for, or use a stand-in.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).env_remove("NO_COLOR").output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-oracle-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn contradictory_or_incomplete_options_are_refused() {
    let dir = scratch("usage");
    let src = dir.join("F.glyphs");
    std::fs::write(&src, "{}").unwrap();
    let src = src.to_str().unwrap();
    for (args, message) in [
        (vec!["--mode", "fast"], "--mode must be default or gftools"),
        (vec!["--rebuild", "fontc"], "--rebuild must be both, ours, reference or none"),
        (vec!["--rebuild", "ours"], "give --cache or --output-dir"),
        (vec!["--off-by-one-budget", "120"], "from 0 to 100"),
        (vec!["--off-by-one-budget", "NaN"], "from 0 to 100"),
        (vec!["--expect-hash", "abc"], "64 hex digits"),
        (vec!["--keep-overlaps", "--remove-overlaps"], "contradict"),
        (vec!["--production-names", "--no-production-names"], "contradict"),
        (vec!["--unwrap-extensions", "--no-unwrap-extensions"], "contradict"),
        (vec!["--remove-overlaps", "--against", "fontc"], "fontc does not remove overlaps"),
        (vec!["--mode", "default", "--config", "c.yaml"], "needs --mode gftools"),
        (vec!["--gftools-bin", "/x"], "for --mode gftools"),
        (vec!["--variable", "--cache", "c"], "applies to the static comparison"),
        (vec!["--report", "html"], "--report needs --output-dir"),
        (vec!["--report=pdf"], "--report must be json or html"),
        (vec!["-x"], "unknown oracle option `-x`"),
        (vec!["--report", "pdf"], "--report must be json or html"),
        (vec!["--html-only"], "--html-only runs nothing"),
    ] {
        let mut all = vec!["oracle", src];
        all.extend(&args);
        let (code, _, stderr) = cli(&all);
        assert_eq!(code, 2, "{args:?}: {stderr}");
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
    let (code, _, stderr) = cli(&["oracle", src, src, "--expect-hash", &"a".repeat(64)]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("give one source"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn html_only_renders_the_page_again_from_the_json_report() {
    let dir = scratch("html");
    let (code, _, stderr) = cli(&["oracle", "--html-only", "--output-dir", dir.to_str().unwrap()]);
    assert_eq!(code, 3, "no report yet is an unreadable input: {stderr}");
    let doc = r#"{"sources": [{"source": "a&b.glyphs", "oracle": "fontc", "flavour": "truetype", "outcome": "referenceFailed", "messages": ["fontc failed"], "tables": []}], "summary": {"sources": 1, "compared": 0}}"#;
    std::fs::write(dir.join("oracle-report.json"), doc).unwrap();
    let (code, stdout, stderr) = cli(&["oracle", "--html-only", "--output-dir", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("oracle-report.html"), "{stdout}");
    let page = std::fs::read_to_string(dir.join("oracle-report.html")).unwrap();
    assert!(page.contains("a&amp;b.glyphs") && page.contains("fontc failed") && page.contains("referenceFailed"), "{page}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn gftools_mode_says_when_gftools_is_missing() {
    let dir = scratch("gftools");
    let src = dir.join("F.glyphs");
    std::fs::write(&src, "{}").unwrap();
    let missing = dir.join("no-gftools");
    let (code, _, stderr) = cli(&["oracle", src.to_str().unwrap(), "--mode", "gftools", "--gftools-bin", missing.to_str().unwrap()]);
    assert_eq!(code, 4, "{stderr}");
    assert!(stderr.contains("gftools not found"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The one readable source has one master, so the stand-in for the reference compiler never runs.
#[test]
fn a_variable_run_with_an_unreadable_source_is_a_partial_failure() {
    let dir = scratch("unreadable");
    let good = dir.join("Good.glyphcraft");
    Session::with_document().execute("file.saveAs", &json!({"path": good})).unwrap();
    let bad = dir.join("Bad.glyphs");
    std::fs::write(&bad, "not a source").unwrap();
    let (good, bad) = (good.to_str().unwrap(), bad.to_str().unwrap());
    let run = |sources: &[&str]| {
        cli(&[&["oracle"][..], sources, &["--variable", "--json", "--reference-bin", env!("CARGO_BIN_EXE_glyphcraft-cli")]].concat())
    };

    let (code, stdout, stderr) = run(&[good, bad]);
    assert_eq!(code, 5, "{stderr}");
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!((&doc["skipped"], &doc["unreadable"]), (&json!([good]), &json!([bad])));
    assert!(stderr.contains("1 of 2 sources could not be read"), "{stderr}");

    assert_eq!(run(&[good]).0, 0, "a source with one master is skipped");
    assert_eq!(run(&[bad]).0, 3, "no source could be read");
    let _ = std::fs::remove_dir_all(&dir);
}
