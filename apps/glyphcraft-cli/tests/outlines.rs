//! `glyphcraft-cli outlines` on CFF fonts, run as a user runs it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn outlines_repairs_cff_fonts_one_or_several_at_once() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-outlines-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("out")).unwrap();
    let mut s = Session::with_document();
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| json!([{"x": x0, "y": y0}, {"x": x1, "y": y0}, {"x": x1, "y": y1}, {"x": x0, "y": y1}]);
    for nodes in [rect(0.0, 0.0, 100.0, 100.0), rect(50.0, 50.0, 150.0, 150.0)] {
        s.execute("path.addPath", &json!({"glyph": "A", "nodes": nodes})).unwrap();
    }
    let a = dir.join("A.otf");
    s.execute("file.exportStatic", &json!({"outlines": "cff", "removeOverlap": false, "destination": a, "timestamp": 0})).unwrap();
    let b = dir.join("B.otf");
    std::fs::copy(&a, &b).unwrap();
    let (a_s, b_s, out_s) = (a.to_str().unwrap(), b.to_str().unwrap(), dir.join("out").to_str().unwrap().to_string());

    let merged = dir.join("merged.otf");
    let (code, stdout, stderr) = cli(&["outlines", "remove-overlaps", a_s, "A", "-o", merged.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let r: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!((r["kind"].as_str(), r["changed"].clone()), (Some("otf"), json!(["A"])));

    // Several inputs run through the worker pool; the results keep the order given.
    let (code, stdout, stderr) = cli(&["outlines", "round", a_s, b_s, "--output-dir", &out_s, "-j", "2"]);
    assert_eq!(code, 0, "{stderr}");
    let inputs: Vec<String> = stdout.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()["input"].as_str().unwrap().to_string()).collect();
    assert_eq!(inputs, vec![a_s.to_string(), b_s.to_string()]);
    assert!(dir.join("out").join("B.otf").exists());

    let missing = dir.join("missing.otf");
    let (code, stdout, stderr) = cli(&["outlines", "direction", a_s, missing.to_str().unwrap(), "--output-dir", &out_s, "-j", "2"]);
    assert_eq!(code, 5, "one input of two failed: {stderr}");
    let lines: Vec<Value> = stdout.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(
        lines.iter().map(|l| l["ok"].as_bool()).collect::<Vec<_>>(),
        [Some(true), Some(false)],
        "the input that failed has its object: {stdout}"
    );
    assert!(stderr.contains("missing.otf"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn decompose_list_names_the_glyphs_it_decomposed_and_outlines_fix_runs_the_audit_repair() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-outlines-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| json!([{"x": x0, "y": y0}, {"x": x1, "y": y0}, {"x": x1, "y": y1}, {"x": x0, "y": y1}]);
    s.execute("glyph.newGlyph", &json!({"name": "dot"})).unwrap();
    s.execute("path.addPath", &json!({"glyph": "dot", "nodes": rect(0.0, 0.0, 100.0, 100.0)})).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "colon"})).unwrap();
    s.execute("glyph.addComponent", &json!({"glyph": "colon", "component": "dot"})).unwrap();
    let ttf = dir.join("Dots.ttf");
    s.execute("file.exportStatic", &json!({"destination": ttf, "timestamp": 0})).unwrap();
    let out = dir.join("flat.ttf");

    let (code, stdout, stderr) = cli(&["outlines", "decompose", ttf.to_str().unwrap(), "--list", "-o", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout.lines().collect::<Vec<_>>(), ["colon"]);
    assert!(out.exists());

    let source = dir.join("Dots.glyphcraft");
    s.execute("file.saveAs", &json!({"path": source})).unwrap();
    let fixed = dir.join("fixed.glyphcraft");
    let (code, _, stderr) = cli(&["outlines", "--fix", source.to_str().unwrap(), "-o", fixed.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(fixed.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_input_that_fails_does_not_stop_the_others_and_unread_options_are_refused() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-outlines-batch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let mut s = Session::with_document();
    let nodes = json!([{"x": 0.0, "y": 0.0}, {"x": 100.4, "y": 0.0}, {"x": 100.4, "y": 100.0}, {"x": 0.0, "y": 100.0}]);
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": nodes})).unwrap();
    let source = dir.join("A.glyphcraft");
    s.execute("file.saveAs", &json!({"path": source})).unwrap();
    let ttf = dir.join("A.ttf");
    s.execute("file.exportStatic", &json!({"destination": ttf, "timestamp": 0})).unwrap();
    let twin = dir.join("sub").join("A.ttf");
    std::fs::copy(&ttf, &twin).unwrap();
    let missing = dir.join("missing.ttf");
    let out = dir.join("out");
    let text = |p: &std::path::Path| p.to_str().unwrap().to_string();

    let (code, _, stderr) = cli(&["outlines", "round", &text(&ttf), &text(&twin), "--output-dir", &text(&out)]);
    assert_eq!(code, 2, "one name for two results: {stderr}");
    assert!(!out.exists());

    let (code, stdout, stderr) = cli(&["outlines", "to-cubic", &text(&ttf), &text(&missing), "--output-dir", &text(&out)]);
    assert_eq!(code, 5, "{stderr}");
    let ok: Vec<Option<bool>> = stdout.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()["ok"].as_bool()).collect();
    assert_eq!(ok, [Some(true), Some(false)]);
    assert!(out.join("A.cubic.ttf").exists());

    let new = text(&dir.join("New.glyphcraft"));
    for (more, status) in [
        (&["round", "--mixed"][..], 2),
        (&["direction", "--grid", "10"][..], 2),
        // The engine refuses these on a source.
        (&["round", "--grid", "0"][..], 4),
        (&["remove-overlaps", "--min-area", "900"][..], 4),
    ] {
        let (action, options) = more.split_first().unwrap();
        let (code, _, stderr) = cli(&[&["outlines", action, &text(&source), "-o", &new][..], options].concat());
        assert_eq!(code, status, "{more:?}: {stderr}");
    }
    assert!(!dir.join("New.glyphcraft").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn glyph_list_files_pick_and_leave_out_glyphs() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-outlines-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    for glyph in ["A", "B", "C"] {
        let nodes = json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 700}, {"x": 0, "y": 700}]);
        s.execute("path.addPath", &json!({"glyph": glyph, "nodes": nodes})).unwrap();
    }
    let path = |name: &str| dir.join(name).to_str().unwrap().to_string();
    s.execute("file.exportStatic", &json!({"destination": path("T.ttf"), "timestamp": 0})).unwrap();
    std::fs::write(dir.join("pick.txt"), "# capitals\nU+0041-0042, C # and C\n").unwrap();
    std::fs::write(dir.join("leave.txt"), "B\n").unwrap();
    std::fs::write(dir.join("empty.txt"), "# nothing\n").unwrap();
    let (input, out, pick, leave, empty) = (path("T.ttf"), path("Out.ttf"), path("pick.txt"), path("leave.txt"), path("empty.txt"));
    let args = ["outlines", "direction", input.as_str(), "--flavour", "reverse", "-o", out.as_str(), "--glyphs-file"];
    let (code, stdout, stderr) = cli(&[&args[..], &[pick.as_str(), "--exclude-glyphs-file", leave.as_str()]].concat());
    assert_eq!(code, 0, "{stderr}");
    let r: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(r["changed"], json!(["A", "C"]), "{r}");
    let (code, _, stderr) = cli(&[&args[..], &[empty.as_str()]].concat());
    assert_eq!(code, 3, "an empty list does not stand for every glyph: {stderr}");
    let (code, stdout, stderr) = cli(&[&args[..], &[pick.as_str(), "--exclude-glyphs-file", empty.as_str()]].concat());
    assert_eq!(code, 0, "an empty list leaves nothing out: {stderr}");
    let r: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert!(r["changed"].as_array().unwrap().contains(&json!("B")), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}
