//! `glyphcraft-cli stems` beyond the report layout in `tests/autohint.rs`, run as a user runs it:
//! a compiled font as input, `--json`, glyph selections, several inputs with their base paths, and
//! the lines it refuses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).env("SOURCE_DATE_EPOCH", "0").output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// A folder with a source whose `l` is a stem 80 units wide and `I` one 60 units wide, both from
/// 0 to 700, and its static TrueType export.
fn fonts(tag: &str) -> (PathBuf, String, String) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-stems-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    let stem =
        |left: i32, width: i32| json!([{"x": left, "y": 0}, {"x": left + width, "y": 0}, {"x": left + width, "y": 700}, {"x": left, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "l", "nodes": stem(100, 80)})).unwrap();
    s.execute("path.addPath", &json!({"glyph": "I", "nodes": stem(120, 60)})).unwrap();
    let source = dir.join("Src.glyphcraft");
    s.execute("file.saveAs", &json!({"path": source})).unwrap();
    let ttf = dir.join("Src.ttf");
    s.execute("file.exportStatic", &json!({"destination": ttf, "timestamp": 0})).unwrap();
    (dir, source.to_string_lossy().into_owned(), ttf.to_string_lossy().into_owned())
}

/// The widths under `vertical` in a `--json` line.
fn vertical_widths(line: &Value) -> Vec<i64> {
    line["result"]["vertical"].as_array().unwrap().iter().map(|r| r["width"].as_f64().unwrap().round() as i64).collect()
}

#[test]
fn json_reports_the_stems_of_a_source_and_of_a_compiled_font() {
    let (dir, source, ttf) = fonts("json");
    for input in [&source, &ttf] {
        let (code, stdout, stderr) = cli(&["stems", input, "--json"]);
        assert_eq!(code, 0, "{input}: {stderr}");
        let line: Value = serde_json::from_str(stdout.trim()).unwrap();
        assert_eq!(line["input"], json!(input));
        let mut widths = vertical_widths(&line);
        widths.sort_unstable();
        assert_eq!(widths, [60, 80], "{input}: {line}");
        assert!(!dir.join("Src.ttf.vstm.txt").exists() && !dir.join("Src.glyphcraft.vstm.txt").exists(), "--json writes no file");
    }

    let (code, stdout, stderr) = cli(&["stems", &source, "--zones", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    let tops: Vec<i64> = line["result"]["top"].as_array().unwrap().iter().map(|r| r["height"].as_f64().unwrap().round() as i64).collect();
    assert!(tops.contains(&700), "{line}");

    let (code, stdout, stderr) = cli(&["stems", &source, "--all-stems", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert!(vertical_widths(&line).contains(&80), "straight stems are still counted: {line}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_glyph_selection_narrows_the_report() {
    let (dir, source, _) = fonts("select");
    let (code, stdout, stderr) = cli(&["stems", &source, "--glyphs", "l", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(vertical_widths(&serde_json::from_str(stdout.trim()).unwrap()), [80]);

    let (code, stdout, stderr) = cli(&["stems", &source, "-x", "l", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(vertical_widths(&serde_json::from_str(stdout.trim()).unwrap()), [60]);

    let list = dir.join("glyphs.txt");
    std::fs::write(&list, "I\n").unwrap();
    let (code, stdout, stderr) = cli(&["stems", &source, "--glyphs-file", list.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(vertical_widths(&serde_json::from_str(stdout.trim()).unwrap()), [60]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_overlap_options_measure_merged_strokes() {
    let (dir, source, _) = fonts("overlap");
    // `n`: strokes from 100 to 180 and 140 to 220, one stem of 120 once merged.
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": source})).unwrap();
    for left in [100, 140] {
        let nodes = json!([{"x": left, "y": 0}, {"x": left + 80, "y": 0}, {"x": left + 80, "y": 700}, {"x": left, "y": 700}]);
        s.execute("path.addPath", &json!({"glyph": "n", "nodes": nodes})).unwrap();
    }
    let overlapping = dir.join("Overlap.glyphcraft").to_string_lossy().into_owned();
    s.execute("file.saveAs", &json!({"path": overlapping})).unwrap();
    let list = dir.join("overlaps.txt");
    std::fs::write(&list, "l, n\n").unwrap();
    let list = list.to_string_lossy().into_owned();
    let widths = |options: &[&str]| {
        let mut args = vec!["stems", overlapping.as_str(), "--glyphs", "n", "--json"];
        args.extend_from_slice(options);
        let (code, stdout, stderr) = cli(&args);
        assert_eq!(code, 0, "{options:?}: {stderr}");
        vertical_widths(&serde_json::from_str(stdout.trim()).unwrap())
    };
    for options in [&["--force-overlap"][..], &["--overlap-glyphs", "n"][..], &["-m", "n"][..], &["--overlaps-file", &list][..]] {
        assert_eq!(widths(options), [120], "{options:?}");
    }
    let as_drawn = widths(&[]);
    assert_ne!(as_drawn, [120]);
    for options in [&["--force-no-overlap"][..], &["--loose-overlap-mapping"][..], &["--overlap-glyphs", "l"][..]] {
        assert_eq!(widths(options), as_drawn, "{options:?}");
    }
    let (code, stdout, stderr) = cli(&["stems", &overlapping, "--zones", "--force-overlap", "--json"]);
    assert_eq!(code, 0, "{stdout} {stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn several_inputs_take_one_base_path_each() {
    let (dir, source, ttf) = fonts("many");
    let (a, b) = (dir.join("a").to_string_lossy().into_owned(), dir.join("b").to_string_lossy().into_owned());
    let both = format!("{a},{b}");
    let (code, stdout, stderr) = cli(&["stems", &source, &ttf, "-o", &both]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout.lines().count(), 2, "one line per input: {stdout}");
    assert!(std::fs::read_to_string(format!("{a}.vstm.txt")).unwrap().contains("    1       80    [l]"));
    assert!(std::fs::read_to_string(format!("{b}.vstm.txt")).unwrap().contains("    1       60    [I]"));

    // Without -o the report goes beside each input.
    let (code, _, stderr) = cli(&["stems", &ttf]);
    assert_eq!(code, 0, "{stderr}");
    assert!(PathBuf::from(format!("{ttf}.vstm.txt")).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lines_that_cannot_be_run_are_refused() {
    let (dir, source, ttf) = fonts("usage");
    assert_eq!(cli(&["stems"]).0, 2, "no input");
    let (code, _, stderr) = cli(&["stems", &source, &ttf, "-o", &dir.join("a").to_string_lossy()]);
    assert_eq!(code, 2, "two inputs and one base path: {stderr}");
    assert_eq!(cli(&["stems", &source, "--bogus"]).0, 2, "an unknown option");
    let (code, _, stderr) = cli(&["stems", &source, "--force-overlap", "--overlap-glyphs", "l"]);
    assert_eq!(code, 2, "one option of the overlap group: {stderr}");
    let (code, _, stderr) = cli(&["stems", &source, "--overlaps-file", &dir.join("missing.txt").to_string_lossy()]);
    assert_ne!(code, 0, "a glyph list that cannot be read: {stderr}");
    assert_ne!(cli(&["stems", &dir.join("missing.ttf").to_string_lossy()]).0, 0, "an input that cannot be read");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_input_is_named_and_the_common_message_options_apply() {
    let (dir, source, _) = fonts("messages");
    let missing = dir.join("missing.ttf").to_string_lossy().into_owned();
    let (code, stdout, stderr) = cli(&["stems", &source, &missing, "--json", "-vv", "-j", "-1"]);
    assert_eq!(code, 5, "{stderr}");
    let lines: Vec<Value> = stdout.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.iter().map(|l| l["ok"].as_bool().unwrap()).collect::<Vec<_>>(), [true, false], "{stdout}");
    assert_eq!(lines[1]["input"], json!(missing));

    // The unknown glyph is a warning, which `--log error` leaves out.
    let base = dir.join("quiet").to_string_lossy().into_owned();
    let run = |log: &str| cli(&["--log", log, "stems", &source, "--glyphs", "l,nope", "-o", &base]);
    assert!(run("warning").2.contains("nope"));
    assert_eq!(run("error").2, "");

    // Two inputs, one pair of report files.
    let twice = dir.join("twice").to_string_lossy().into_owned();
    let other = dir.join("Other.glyphcraft").to_string_lossy().into_owned();
    std::fs::copy(&source, &other).unwrap();
    let (code, _, stderr) = cli(&["stems", &source, &other, "-o", &format!("{twice},{twice}")]);
    assert_eq!(code, 2, "{stderr}");
    assert!(!PathBuf::from(format!("{twice}.vstm.txt")).exists());
    let _ = std::fs::remove_dir_all(&dir);
}
