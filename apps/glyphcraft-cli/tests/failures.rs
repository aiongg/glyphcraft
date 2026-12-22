//! How `check`, `autohint`, `compile` and the font file tools fail (`cli.global.exitCodes`, `.json`,
//! `.batch`): an input that cannot be read is 3, a refused operation 4, some inputs of a batch 5.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).env("SOURCE_DATE_EPOCH", "0").output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-failures-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A UFO whose `l` is a stem, saved in `dir`.
fn source(dir: &Path) -> String {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 100, "y": 0}, {"x": 180, "y": 0}, {"x": 180, "y": 700}, {"x": 100, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "l", "nodes": nodes})).unwrap();
    let path = dir.join("Good.ufo");
    s.execute("file.saveAs", &json!({"path": path})).unwrap();
    text(&path)
}

/// Files that are not the fonts their names say: text, a cut-off collection header, broken JSON.
fn malformed(dir: &Path) -> Vec<String> {
    [("Junk.ttf", &b"not a font at all"[..]), ("Cut.ttc", &b"ttcf\x00\x01"[..]), ("Broken.glyphs", &b"{ .formatVersion = "[..])]
        .iter()
        .map(|(name, bytes)| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            text(&path)
        })
        .collect()
}

/// The JSON values on standard output.
fn documents(stdout: &str) -> Vec<Value> {
    serde_json::Deserializer::from_str(stdout).into_iter::<Value>().map(Result::unwrap).collect()
}

/// The result line of the input that failed.
fn failed(stdout: &str) -> Value {
    documents(stdout).into_iter().find(|d| d["ok"] == json!(false)).unwrap_or_else(|| panic!("no failed line: {stdout}"))
}

#[test]
fn a_missing_or_malformed_input_is_status_3_with_its_json_line() {
    let dir = scratch("unreadable");
    let out = text(&dir.join("out"));
    let mut inputs = malformed(&dir);
    inputs.push(text(&dir.join("missing.ufo")));
    for input in &inputs {
        for line in [vec!["check", input], vec!["autohint", input, "--output-dir", &out], vec!["compile", input, "--output-dir", &out]] {
            let (code, stdout, stderr) = cli(&[&line[..], &["--json"]].concat());
            assert_eq!(code, 3, "{line:?}: {stderr}");
            let doc = failed(&stdout);
            assert!(doc["errors"][0].as_str().is_some_and(|e| !e.is_empty()), "{line:?}: {doc}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_damaged_container_is_status_3_in_the_file_tools() {
    let dir = scratch("containers");
    let file = |name: &str, bytes: &[u8]| {
        std::fs::write(dir.join(name), bytes).unwrap();
        text(&dir.join(name))
    };
    let (ttc, woff, woff2) = (file("Cut.ttc", b"ttcf\x00\x01"), file("Cut.woff", b"wOFF\x00\x01"), file("Cut.woff2", b"wOF2\x00\x01"));
    let (junk, broken) = (file("Junk.ttf", b"not a font at all"), file("Broken.designspace", b"<designspace><sources>"));
    let out = text(&dir.join("out.ttf"));
    for line in [
        vec!["collection", "list", &ttc],
        vec!["collection", "unpack", &ttc],
        vec!["woff", "decompress", &woff, "-o", &out],
        vec!["woff", "decompress", &woff2, "-o", &out],
        vec!["woff", "compress", &ttc],
        vec!["tables", "delete", &woff, "GSUB", "-o", &out],
        vec!["tables", "checksum", &ttc],
        vec!["optimize", &ttc, "-o", &out],
        vec!["optimize", &woff2, "-o", &out],
        vec!["convert", &junk, "--to", "otf", "-o", &out],
        vec!["merge", &junk, &ttc, "-o", &out],
        vec!["instance", &broken, "wght=500"],
    ] {
        let (code, _, stderr) = cli(&line);
        assert_eq!(code, 3, "{line:?}: {stderr}");
    }
    assert!(!Path::new(&out).exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_face_the_font_does_not_have_is_not_an_unreadable_input() {
    let dir = scratch("face");
    let font = dir.join("Font.ttf");
    Session::with_document().execute("file.exportStatic", &json!({"destination": font, "timestamp": 0})).unwrap();
    let (font, out) = (text(&font), text(&dir.join("out.ttf")));
    for line in [vec!["dump", &font, "-t", "head", "--face", "5"], vec!["subset", &font, "--glyphs", "A", "--face", "5", "-o", &out]] {
        let (code, _, stderr) = cli(&line);
        assert_eq!(code, 4, "{line:?}: {stderr}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_refused_operation_is_status_4_with_its_json_line() {
    let dir = scratch("refused");
    let ufo = source(&dir);
    let report = text(&dir.join("no/such/folder/report.json"));
    let taken = dir.join("Taken.ufo");
    std::fs::create_dir_all(&taken).unwrap();
    let taken = text(&taken);
    let out = text(&dir.join("out"));
    for line in [
        vec!["check", "outlines", &ufo, "--report", &report],
        vec!["autohint", &ufo, "-o", &taken, "--no-clobber"],
        vec!["compile", &ufo, "--format", "otf,otf-cff2", "--output-dir", &out],
    ] {
        let (code, stdout, stderr) = cli(&[&line[..], &["--json"]].concat());
        assert_eq!(code, 4, "{line:?}: {stderr}");
        if line[0] != "check" {
            assert_eq!(failed(&stdout)["input"], json!(ufo), "{line:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn one_bad_input_of_a_batch_is_status_5_and_the_others_are_done() {
    let dir = scratch("batch");
    let ufo = source(&dir);
    let missing = text(&dir.join("missing.ufo"));
    for command in [&["check", "outlines"][..], &["autohint"], &["compile"]] {
        let out = dir.join(format!("out-{}", command[0]));
        let out_text = text(&out);
        let mut line = command.to_vec();
        line.extend([ufo.as_str(), missing.as_str(), "--json"]);
        if command[0] != "check" {
            line.extend(["--output-dir", out_text.as_str()]);
        }
        let (code, stdout, stderr) = cli(&line);
        assert_eq!(code, 5, "{line:?}: {stderr}");
        let docs = documents(&stdout);
        assert!(docs.iter().any(|d| d["input"] == json!(ufo) && d["ok"] == json!(true)), "{line:?}: {stdout}");
        assert_eq!(failed(&stdout)["input"], json!(missing), "{line:?}");
        if command[0] != "check" {
            assert!(std::fs::read_dir(&out).is_ok_and(|mut d| d.next().is_some()), "{line:?} wrote the good input");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_extension_that_fails_has_its_json_line() {
    let dir = scratch("extensions");
    let settings = text(&dir);
    for action in ["install", "update", "remove"] {
        let index = text(&dir.join("index.json"));
        std::fs::write(&index, r#"{"format": "glyphcraft.extensions", "version": 1, "entries": []}"#).unwrap();
        let mut line = vec!["extensions", action, "org.test.one", "org.test.two", "--json", "--settings-dir", &settings];
        if action != "remove" {
            line.extend(["--index", &index]);
        }
        let (code, stdout, stderr) = cli(&line);
        assert_ne!(code, 0, "{action}: {stderr}");
        let docs = documents(&stdout);
        let inputs: Vec<&Value> = docs.iter().map(|d| &d["input"]).collect();
        assert_eq!(inputs, [&json!("org.test.one"), &json!("org.test.two")], "{action}: {stdout}");
        assert!(docs.iter().all(|d| d["ok"] == json!(false) && d["errors"][0].is_string()), "{action}: {stdout}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
