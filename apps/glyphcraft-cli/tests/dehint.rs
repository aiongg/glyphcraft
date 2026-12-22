//! `glyphcraft-cli dehint` on compiled fonts, run as a user runs it: the TrueType font programs and
//! the CFF stems removed, the options that keep font-wide data, where the output goes, and the
//! lines it refuses. Sources are covered in `tests/autohint.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-dehint-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A session whose `l` is a stem 80 units wide from 0 to 700.
fn session() -> Session {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 100, "y": 0}, {"x": 180, "y": 0}, {"x": 180, "y": 700}, {"x": 100, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "l", "nodes": nodes})).unwrap();
    s
}

/// `Hinted.ttf` in `dir`: the static export with an `fpgm` (one empty function) and a `prep`.
fn hinted_ttf(dir: &Path) -> String {
    let mut s = session();
    let plain = dir.join("Plain.ttf");
    s.execute("file.exportStatic", &json!({"destination": plain, "timestamp": 0})).unwrap();
    let fpgm = dir.join("fpgm.bin");
    std::fs::write(&fpgm, [0xB0, 0, 0x2C, 0x2D]).unwrap();
    let prep = dir.join("prep.bin");
    std::fs::write(&prep, [0xB0, 1]).unwrap();
    let ttf = dir.join("Hinted.ttf");
    let tables = json!([{"tag": "fpgm", "file": fpgm}, {"tag": "prep", "file": prep}]);
    s.execute("tables.add", &json!({"font": plain, "tables": tables, "output": ttf})).unwrap();
    ttf.to_string_lossy().into_owned()
}

fn tags(path: &Path) -> Vec<String> {
    let list = Session::new().execute("tables.list", &json!({"font": path})).unwrap();
    list["faces"][0]["tables"].as_array().unwrap().iter().map(|t| t["tag"].as_str().unwrap().to_string()).collect()
}

#[test]
fn the_truetype_font_programs_go_unless_kept() {
    let dir = scratch("ttf");
    let ttf = hinted_ttf(&dir);
    let before = std::fs::read(&ttf).unwrap();

    let (code, stdout, stderr) = cli(&["dehint", &ttf]);
    assert_eq!(code, 0, "{stderr}");
    let output = dir.join("Hinted.dehinted.ttf");
    assert_eq!(stdout.trim(), format!("{ttf} -> {}: 0 glyphs changed; tables removed: fpgm prep", output.display()));
    let left = tags(&output);
    assert!(!left.iter().any(|t| t == "fpgm" || t == "prep") && left.iter().any(|t| t == "glyf"), "{left:?}");
    assert_eq!(std::fs::read(&ttf).unwrap(), before, "the input is left as it was");

    let kept = dir.join("Kept.ttf");
    let (code, stdout, stderr) = cli(&["dehint", &ttf, "--keep-font-hints", "-o", kept.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(line["input"], json!(ttf));
    assert_eq!(line["result"]["tablesRemoved"], json!([]), "{line}");
    assert!(tags(&kept).iter().any(|t| t == "fpgm"));

    let only_prep = dir.join("OnlyPrep.ttf");
    let (code, _, stderr) = cli(&["dehint", &ttf, "--hinting-tables", "prep", "-o", only_prep.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let left = tags(&only_prep);
    assert!(left.iter().any(|t| t == "fpgm") && !left.iter().any(|t| t == "prep"), "{left:?}");

    // A glyph selection keeps the font-wide data.
    let partial = dir.join("Partial.ttf");
    let (code, stdout, stderr) = cli(&["dehint", &ttf, "--glyphs", "l", "-o", partial.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(line["result"]["tablesRemoved"], json!([]), "{line}");

    // --output-dir, --no-clobber and --in-place.
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let (code, _, stderr) = cli(&["dehint", &ttf, "--output-dir", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(out.join("Hinted.dehinted.ttf").exists());
    let (code, _, _) = cli(&["dehint", &ttf, "--output-dir", out.to_str().unwrap(), "--no-clobber"]);
    assert_ne!(code, 0, "the output exists");
    let (code, _, stderr) = cli(&["dehint", &ttf, "--in-place"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(!tags(Path::new(&ttf)).iter().any(|t| t == "fpgm"), "the input itself is dehinted");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cff_stems_are_removed_from_the_glyphs() {
    let dir = scratch("otf");
    let mut s = session();
    let plain = dir.join("Src.otf");
    s.execute("file.exportStatic", &json!({"destination": plain, "outlines": "cff", "autohint": false, "timestamp": 0})).unwrap();
    let (code, _, stderr) = cli(&["autohint", plain.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let otf = dir.join("Src.autohinted.otf");
    let hinted = std::fs::read(&otf).unwrap();

    let (code, stdout, stderr) = cli(&["dehint", otf.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert!(line["result"]["glyphsChanged"].as_u64() > Some(0), "the stems of l are removed: {line}");
    let output = dir.join("Src.autohinted.dehinted.otf");
    assert_ne!(std::fs::read(&output).unwrap(), hinted);

    // Dehinting again changes no glyph.
    let again = dir.join("Again.otf");
    let (code, stdout, stderr) = cli(&["dehint", output.to_str().unwrap(), "-o", again.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(line["result"]["glyphsChanged"], 0, "{line}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lines_that_cannot_be_run_are_refused() {
    let dir = scratch("usage");
    let ttf = hinted_ttf(&dir);
    let out = dir.join("Out.ttf");
    assert_eq!(cli(&["dehint"]).0, 2, "no input");
    let (code, _, stderr) = cli(&["dehint", &ttf, &ttf, "-o", out.to_str().unwrap()]);
    assert_eq!(code, 2, "-o with two inputs: {stderr}");
    assert_eq!(cli(&["dehint", &ttf, "--bogus"]).0, 2, "an unknown option");
    let (code, _, stderr) = cli(&["dehint", &ttf, "--gasp", "sometimes", "-o", out.to_str().unwrap()]);
    assert_ne!(code, 0, "{stderr}");
    assert!(stderr.contains("gasp"), "{stderr}");
    assert!(!out.exists(), "a refused line writes nothing");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn outputs_are_reported_kept_apart_and_put_into_a_folder() {
    let dir = scratch("outputs");
    let ttf = hinted_ttf(&dir);
    let (sub, out) = (dir.join("sub"), dir.join("out"));
    std::fs::create_dir_all(&sub).unwrap();
    let second = sub.join("Hinted.ttf").to_string_lossy().into_owned();
    std::fs::copy(&ttf, &second).unwrap();

    // One name for two results: refused before anything is written.
    let (code, _, stderr) = cli(&["dehint", &ttf, &second, "--output-dir", out.to_str().unwrap()]);
    assert_eq!(code, 2, "{stderr}");
    assert!(!out.exists());

    // -o with a folder that exists gives the default name in it, and --json lists the file.
    std::fs::create_dir_all(&out).unwrap();
    let (code, stdout, stderr) = cli(&["dehint", &ttf, "-o", out.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    let written = out.join("Hinted.dehinted.ttf");
    assert_eq!(line["outputs"], json!([written.to_string_lossy()]));
    assert!(written.exists());

    assert_eq!(cli(&["dehint", &ttf, "--gasp", "sometimes"]).0, 2);
    assert_eq!(cli(&["dehint", &ttf, "-o", "a.ttf", "--in-place"]).0, 2);
    let junk = dir.join("junk.ttf");
    std::fs::write(&junk, "not a font").unwrap();
    for unreadable in [junk, dir.join("missing.ttf")] {
        assert_eq!(cli(&["dehint", unreadable.to_str().unwrap()]).0, 3, "{}", unreadable.display());
    }
    let _ = std::fs::remove_dir_all(&dir);
}
