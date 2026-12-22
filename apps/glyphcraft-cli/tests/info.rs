//! `glyphcraft-cli info`, run as a user runs it: the text and JSON forms for a compiled font and a
//! source, `--section`, `--all-names`, several inputs, and the lines it refuses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// A folder with `Info.glyphcraft` (family "Untitled") and its static export `Info.ttf`.
fn fonts(tag: &str) -> (PathBuf, String, String) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-info-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    let src = dir.join("Info.glyphcraft");
    s.execute("file.saveAs", &json!({"path": src})).unwrap();
    let ttf = dir.join("Info.ttf");
    s.execute("file.exportStatic", &json!({"destination": ttf, "timestamp": 0})).unwrap();
    (dir, src.to_string_lossy().into_owned(), ttf.to_string_lossy().into_owned())
}

#[test]
fn a_compiled_font_is_described_in_text_and_json() {
    let (dir, _, ttf) = fonts("binary");
    let (code, stdout, stderr) = cli(&["info", &ttf]);
    assert_eq!(code, 0, "{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines[0], ttf, "the path heads the block");
    assert!(lines.contains(&"  format:") && lines.contains(&"    kind: TrueType"), "{stdout}");
    assert!(lines.contains(&"    family: Untitled"), "{stdout}");
    let format_at = lines.iter().position(|l| *l == "  format:").unwrap();
    let names_at = lines.iter().position(|l| *l == "  names:").unwrap();
    let metrics_at = lines.iter().position(|l| *l == "  metrics:").unwrap();
    assert!(format_at < names_at && names_at < metrics_at, "sections in their fixed order: {stdout}");
    assert!(stdout.contains("  masters: cannot be read: "), "a section that does not apply is reported in place: {stdout}");

    let (code, stdout, stderr) = cli(&["info", &ttf, "--section", "metrics,tables", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let v: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["metrics"]["unitsPerEm"], 1000);
    assert!(v["tables"].is_array() || v["tables"].is_object(), "{v}");
    assert!(v.get("names").is_none() && v.get("format").is_none(), "only the sections asked for: {v}");

    let (code, stdout, stderr) = cli(&["info", &ttf, "--section", "names", "--all-names", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let v: Value = serde_json::from_str(&stdout).unwrap();
    let records = v["names"].as_array().unwrap();
    assert!(records.iter().any(|r| r["nameId"] == 1 && r["string"] == "Untitled"), "every record: {v}");
    assert!(records.iter().all(|r| r["platform"].is_u64()), "{v}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_source_and_several_inputs() {
    let (dir, src, ttf) = fonts("source");
    let (code, stdout, stderr) = cli(&["info", &src, "--section", "format,masters", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let v: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(v["format"]["kind"], "glyphcraft");
    assert_eq!(v["masters"][0]["ascender"].as_f64(), Some(800.0), "{v}");

    // Several inputs: one object per line in JSON, one block each in text separated by an empty line.
    let (code, stdout, stderr) = cli(&["info", &src, &ttf, "--section", "format", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let lines: Vec<Value> = stdout.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let kinds: Vec<&str> = lines.iter().map(|r| r["format"]["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["glyphcraft", "TrueType"]);
    assert_eq!((&lines[0]["input"], &lines[1]["input"]), (&json!(src), &json!(ttf)));
    let (code, stdout, _) = cli(&["info", &src, &ttf, "--section", "format"]);
    assert_eq!(code, 0);
    assert!(stdout.contains(&format!("\n\n{ttf}\n")), "{stdout}");

    // An input that cannot be read is reported; the others are still described.
    let missing = dir.join("missing.ttf");
    let (code, stdout, stderr) = cli(&["info", &ttf, missing.to_str().unwrap(), "--section", "format"]);
    assert_ne!(code, 0, "one input failed");
    assert!(stdout.contains("kind: TrueType"), "{stdout}");
    assert!(stderr.contains("missing.ttf"), "{stderr}");
    let (code, stdout, _) = cli(&["info", missing.to_str().unwrap(), &ttf, "--section", "format", "--json"]);
    assert_eq!(code, 5);
    let ok: Vec<Value> = stdout.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()["ok"].clone()).collect();
    assert_eq!(ok, [json!(true), json!(false)], "the input that failed comes after the others: {stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lines_that_cannot_be_run_are_refused() {
    let (dir, _, ttf) = fonts("usage");
    assert_eq!(cli(&["info"]).0, 2, "no input");
    assert_eq!(cli(&["info", &ttf, "--section", "nope"]).0, 2, "an unknown section");
    assert_eq!(cli(&["info", &ttf, "--bogus"]).0, 2, "an unknown option");
    assert_eq!(cli(&["info", dir.join("missing.ttf").to_str().unwrap()]).0, 3, "an input that cannot be read");
    let _ = std::fs::remove_dir_all(&dir);
}
