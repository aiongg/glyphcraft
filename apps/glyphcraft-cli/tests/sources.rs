//! `glyphcraft-cli sources diff` and `merge`, run as a user runs them: exit 1 when the sources
//! differ, the text and JSON forms, narrowing by part and glyph, merging chosen changes, and the
//! lines they refuse.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// A folder with `A.glyphcraft` and `B.glyphcraft`: B has the glyphs `A.alt` and `B.alt` that A
/// lacks.
fn pair(tag: &str) -> (PathBuf, String, String) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-sources-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::new();
    s.execute("file.new", &json!({"familyName": "Sample"})).unwrap();
    let a = dir.join("A.glyphcraft");
    s.execute("file.saveAs", &json!({"path": a})).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "A.alt"})).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "B.alt"})).unwrap();
    let b = dir.join("B.glyphcraft");
    s.execute("file.saveAs", &json!({"path": b})).unwrap();
    (dir, a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned())
}

fn glyph_names(path: &str) -> Vec<String> {
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": path})).unwrap();
    s.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect()
}

#[test]
fn diff_lists_the_changes_and_exits_1_when_the_sources_differ() {
    let (dir, a, b) = pair("diff");
    let (code, stdout, stderr) = cli(&["sources", "diff", &a, &b]);
    assert_eq!(code, 1, "{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.iter().any(|l| l.contains("added") && l.contains("glyph A.alt")), "{stdout}");
    assert!(lines.iter().any(|l| l.contains("glyph B.alt")), "{stdout}");

    let (code, stdout, _) = cli(&["sources", "diff", &a, &b, "--format", "json"]);
    assert_eq!(code, 1);
    let v: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["same"], false);
    let changes = v["changes"].as_array().unwrap();
    assert!(changes.iter().any(|c| c["kind"] == "added" && c["glyph"] == "A.alt" && c["part"] == "glyphs"), "{v}");

    // Narrowed to parts or glyphs that did not change, the sources are the same.
    let (code, stdout, stderr) = cli(&["sources", "diff", &a, &b, "--parts", "info,masters"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.trim().is_empty(), "{stdout}");
    let (code, stdout, _) = cli(&["sources", "diff", &a, &b, "--glyphs", "A.alt", "--format", "json"]);
    assert_eq!(code, 1);
    let v: Value = serde_json::from_str(&stdout).unwrap();
    assert!(v["changes"].as_array().unwrap().iter().all(|c| c["glyph"] != "B.alt"), "only the glyphs asked for: {v}");

    // --glyph-file reads names separated by commas or whitespace, # starting a comment.
    let list = dir.join("glyphs.txt");
    std::fs::write(&list, "# none of the new ones\nB, C\n").unwrap();
    let (code, _, stderr) = cli(&["sources", "diff", &a, &b, "--glyph-file", list.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(cli(&["sources", "diff", &a, &a, "--tolerance", "0.5"]).0, 0, "a source equals itself");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn merge_applies_the_chosen_changes_to_a_copy_of_base() {
    let (dir, a, b) = pair("merge");
    let (_, stdout, _) = cli(&["sources", "diff", &a, &b, "--format", "json"]);
    let v: Value = serde_json::from_str(&stdout).unwrap();
    let id = v["changes"].as_array().unwrap().iter().find(|c| c["glyph"] == "A.alt").unwrap()["id"].as_str().unwrap().to_string();
    let before = std::fs::read(&a).unwrap();

    let one = dir.join("One.glyphcraft");
    let (code, stdout, stderr) = cli(&["sources", "merge", &a, &b, "--take", &id, "-o", one.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let result: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(result["applied"], json!([id]), "{result}");
    let names = glyph_names(one.to_str().unwrap());
    assert!(names.iter().any(|n| n == "A.alt") && !names.iter().any(|n| n == "B.alt"), "{names:?}");
    assert_eq!(std::fs::read(&a).unwrap(), before, "BASE is not touched without --in-place");

    let all = dir.join("All.glyphcraft");
    let (code, _, stderr) = cli(&["sources", "merge", &a, &b, "--take-all", "-o", all.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(cli(&["sources", "diff", all.to_str().unwrap(), &b]).0, 0, "--take-all makes BASE equal to OTHER");
    let (code, _, _) = cli(&["sources", "merge", &a, &b, "--take-all", "-o", all.to_str().unwrap(), "--no-clobber"]);
    assert_ne!(code, 0, "the output exists");

    let (code, _, stderr) = cli(&["sources", "merge", &a, &b, "--take-all", "--in-place"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(cli(&["sources", "diff", &a, &b]).0, 0, "--in-place replaces BASE");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lines_that_cannot_be_run_are_usage_errors() {
    let (dir, a, b) = pair("usage");
    let out = dir.join("Out.glyphcraft");
    let out_s = out.to_str().unwrap();
    assert_eq!(cli(&["sources"]).0, 2, "no action");
    assert_eq!(cli(&["sources", "compare", &a, &b]).0, 2, "an unknown action");
    assert_eq!(cli(&["sources", "diff", &a]).0, 2, "diff needs two sources");
    assert_eq!(cli(&["sources", "diff", &a, &b, "--format", "xml"]).0, 2);
    assert_eq!(cli(&["sources", "diff", &a, &b, "--tolerance", "close"]).0, 2);
    assert_eq!(cli(&["sources", "merge", &a, &b, "-o", out_s]).0, 2, "nothing to take");
    assert_eq!(cli(&["sources", "merge", &a, &b, "--take-all"]).0, 2, "no output");
    assert_eq!(cli(&["sources", "merge", &a, &b, "--take-all", "--take", "x", "-o", out_s]).0, 2);
    assert_eq!(cli(&["sources", "merge", &a, &b, "--take-all", "-o", out_s, "--in-place"]).0, 2);
    assert!(!out.exists(), "a refused line writes nothing");
    let _ = std::fs::remove_dir_all(&dir);
}
