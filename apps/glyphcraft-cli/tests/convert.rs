//! `glyphcraft-cli convert`, run as a user runs it: a source written as another source format and
//! as a compiled font, a compiled font given other outlines, a container and a glyph selection,
//! and the lines it refuses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Extra, Localized, Properties, Property, PropertyValue};
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-convert-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A source whose `l` is a box from (100, 0) to (180, 700), saved as `Src.glyphcraft` in `dir`.
fn source(dir: &Path) -> String {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 100, "y": 0}, {"x": 180, "y": 0}, {"x": 180, "y": 700}, {"x": 100, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "l", "nodes": nodes})).unwrap();
    let path = dir.join("Src.glyphcraft");
    s.execute("file.saveAs", &json!({"path": path})).unwrap();
    path.to_string_lossy().into_owned()
}

fn head(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap().into_iter().take(4).collect()
}

/// `font.inspect` of `path`, through `info --json`.
fn inspect(path: &Path, section: &str) -> Value {
    let (code, stdout, stderr) = cli(&["info", path.to_str().unwrap(), "--section", section, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    serde_json::from_str(&stdout).unwrap()
}

#[test]
fn a_source_is_written_in_the_format_its_output_names() {
    let dir = scratch("source");
    let src = source(&dir);

    let ufo = dir.join("Src.ufo");
    let (code, stdout, stderr) = cli(&["convert", &src, ufo.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(serde_json::from_str::<Value>(stdout.trim()).is_ok(), "the save result is printed: {stdout}");
    assert!(ufo.join("metainfo.plist").exists() && ufo.join("glyphs").is_dir());
    assert_eq!(inspect(&ufo, "format")["format"]["kind"], "ufo");

    let ttf = dir.join("Src.ttf");
    let (code, _, stderr) = cli(&["convert", &src, ttf.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(head(&ttf), [0, 1, 0, 0], "a TrueType font");
    let otf = dir.join("Src.otf");
    let (code, _, stderr) = cli(&["convert", &src, otf.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(head(&otf), b"OTTO", "an OpenType font with CFF outlines");

    let plain = dir.join("Plain.glyphcraft");
    let (code, _, stderr) = cli(&["convert", &src, plain.to_str().unwrap(), "--indent-json"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(std::fs::read(&plain).unwrap().first(), Some(&b'{'), "--indent-json writes JSON text, not gzip");

    let ds = dir.join("ds").join("Src.designspace");
    std::fs::create_dir_all(ds.parent().unwrap()).unwrap();
    let (code, _, stderr) = cli(&["convert", &src, "--to", "designspace", "-o", ds.to_str().unwrap(), "--family-name", "Other"]);
    assert_eq!(code, 0, "{stderr}");
    let text = std::fs::read_to_string(&ds).unwrap();
    assert!(text.contains("<designspace") && text.contains(".ufo"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_compiled_font_gets_other_outlines_a_container_and_a_glyph_subset() {
    let dir = scratch("font");
    let src = source(&dir);
    let ttf = dir.join("Src.ttf");
    let (code, _, stderr) = cli(&["convert", &src, ttf.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let ttf_s = ttf.to_str().unwrap();

    // --to with the default output name beside the input, one JSON line per input.
    let (code, stdout, stderr) = cli(&["convert", ttf_s, "--to", "otf", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.lines().next().unwrap()).unwrap();
    let output = PathBuf::from(line["output"].as_str().unwrap());
    assert_eq!(line["input"], json!(ttf_s), "{line}");
    assert_eq!(head(&output), b"OTTO", "{line}");

    // IN OUT: the extension of OUT picks the container and keeps the outlines.
    let woff2 = dir.join("Src.woff2");
    let (code, stdout, stderr) = cli(&["convert", ttf_s, woff2.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains(" -> "), "the text result names input and output: {stdout}");
    assert_eq!(head(&woff2), b"wOF2");
    assert_eq!(inspect(&woff2, "format")["format"]["kind"], "WOFF2");

    // A glyph selection keeps only those glyphs and .notdef.
    let kept = dir.join("Kept.otf");
    let (code, stdout, stderr) = cli(&["convert", ttf_s, "--to", "otf", "--glyphs", "l", "-o", kept.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.lines().next().unwrap()).unwrap();
    assert_eq!(line["glyphs"], 2, "{line}");
    let listed = Session::new().execute("font.listGlyphs", &json!({"font": kept})).unwrap();
    let names: Vec<&str> = listed["glyphs"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap()).collect();
    assert_eq!(names, [".notdef", "l"]);

    // --output-dir collects the outputs; --no-clobber refuses to replace one.
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let (code, _, stderr) = cli(&["convert", ttf_s, "--to", "otf", "--output-dir", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let written: Vec<PathBuf> = std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(written.len(), 1, "{written:?}");
    let (code, _, _) = cli(&["convert", ttf_s, "--to", "otf", "--output-dir", out.to_str().unwrap(), "--no-clobber"]);
    assert_ne!(code, 0, "the output exists");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lines_that_cannot_be_run_are_usage_errors() {
    let dir = scratch("usage");
    let src = source(&dir);
    let out = dir.join("Out.ufo");
    let out_s = out.to_str().unwrap();

    assert_eq!(cli(&["convert"]).0, 2, "no input");
    assert_eq!(cli(&["convert", &src]).0, 2, "a source needs OUT");
    let (code, _, stderr) = cli(&["convert", &src, out_s, "--glyphs", "A"]);
    assert_eq!(code, 2, "a compiled-font option on a source: {stderr}");
    assert!(stderr.contains("--glyphs"), "{stderr}");
    assert_eq!(cli(&["convert", &src, out_s, "--smart-components", "maybe"]).0, 2);
    assert_eq!(cli(&["convert", &src, dir.join("Out.ttf").to_str().unwrap(), "--smart-components", "outlines"]).0, 2);
    assert_eq!(cli(&["convert", &src, dir.join("Out.txt").to_str().unwrap()]).0, 2, "an extension nothing writes");
    assert_eq!(cli(&["convert", &src, "--to", "designspace", "-o", dir.join("Out.ufo").to_str().unwrap()]).0, 2);
    assert!(!out.exists(), "a refused line writes nothing");

    let ttf = dir.join("Src.ttf");
    assert_eq!(cli(&["convert", &src, ttf.to_str().unwrap()]).0, 0);
    let ttf_s = ttf.to_str().unwrap();
    assert_eq!(cli(&["convert", ttf_s, "--to", "otf", "--max-error", "much"]).0, 2);
    assert_eq!(cli(&["convert", ttf_s, "--to", "otf", "--normalize"]).0, 2, "a source option on a compiled font");
    assert_eq!(cli(&["convert", ttf_s, dir.join("Out.txt").to_str().unwrap()]).0, 2);
    assert_eq!(cli(&["convert", dir.join("missing.ttf").to_str().unwrap(), "--to", "otf"]).0, 3, "an input that cannot be read");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A native file of an earlier build can have two family names where its version has one place. Whatever opens it says which name goes.
#[test]
fn a_name_that_opening_a_source_replaces_is_said_once_by_each_command() {
    let dir = scratch("two-names");
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": source(&dir)})).unwrap();
    let mut font = s.font().unwrap().clone();
    font.family_name = "Foon".into();
    font.source.glyphs_version = Some(4);
    let names = vec![Localized { language: "dflt".into(), value: "Anna".into(), extra: Extra::new() }];
    let names = Property { key: "familyNames".into(), value: PropertyValue::Localized(names), extra: Extra::new() };
    Arc::make_mut(&mut font.info).properties = Properties(vec![names]);
    let path = dir.join("Two.glyphcraft");
    std::fs::write(&path, glyphcraft_engine::format::save(&font).unwrap()).unwrap();
    let src = path.to_str().unwrap();
    let said = |text: &str| text.lines().filter(|l| l.contains("Foon") && l.contains("Anna")).count();
    let out = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let listed = |stdout: &str| {
        let answer: Value = serde_json::from_str(stdout.trim()).unwrap();
        answer["warnings"].as_array().unwrap().iter().filter(|w| said(w.as_str().unwrap()) == 1).count()
    };

    let (code, stdout, stderr) = cli(&["convert", src, &out("Two.glyphs")]);
    assert_eq!((code, said(&stderr), listed(&stdout)), (0, 1, 1), "{stdout}{stderr}");
    let (code, _, stderr) = cli(&["convert", src, &out("Checked.glyphs"), "--validate-sources"]);
    assert_eq!((code, said(&stderr)), (3, 1), "{stderr}");
    let (code, _, stderr) = cli(&["compile", src, "-o", &out("Two.ttf")]);
    assert_eq!((code, said(&stderr)), (0, 1), "{stderr}");
    let (code, stdout, stderr) = cli(&["compile", src, "-o", &out("Json.ttf"), "--json"]);
    assert_eq!((code, said(&stderr), listed(&stdout)), (0, 0, 1), "{stdout}{stderr}");
    let (code, _, stderr) = cli(&["compile", src, "-o", &out("Quiet.ttf"), "--warnings", "none"]);
    assert_eq!((code, said(&stderr)), (0, 0), "{stderr}");
    // A compile that fails says it too: the output is a folder.
    std::fs::create_dir_all(dir.join("Folder.ttf/in")).unwrap();
    let folder = out("Folder.ttf");
    for (warnings, times) in [("default", 1), ("none", 0)] {
        let (code, _, stderr) = cli(&["compile", src, "-o", &folder, "--warnings", warnings]);
        assert!(code != 0 && said(&stderr) == times, "{code} {stderr}");
    }
    let other = out("Src.glyphcraft");
    let (code, _, stderr) = cli(&["autohint", &other, "--reference", src, "--glyphs", "l", "--report-only"]);
    assert_eq!((code, said(&stderr)), (0, 1), "{stderr}");
    let (code, _, stderr) = cli(&["autohint", src, "-o", &out("Hinted.glyphcraft")]);
    assert_eq!((code, said(&stderr)), (0, 1), "{stderr}");
    let (code, _, stderr) = cli(&["run", "--settings-dir", "", "--in", src, "--save", &out("Run.glyphcraft")]);
    assert_eq!((code, said(&stderr)), (0, 1), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}
