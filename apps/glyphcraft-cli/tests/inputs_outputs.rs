//! What the subcommands that write files share: no output replaces an input or another output,
//! standard input needs `-o`, an option an action does not read is refused, one bad input does not
//! stop the others, and every JSON result names its input and outputs.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

struct Ran {
    code: i32,
    stdout: String,
    stderr: String,
}

fn cli_with(dir: &Path, args: &[&str], input: &[u8]) -> Ran {
    let mut child = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(input);
    let out = child.wait_with_output().unwrap();
    Ran {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

fn cli(dir: &Path, args: &[&str]) -> Ran {
    cli_with(dir, args, b"")
}

/// A folder with `a/Font.ttf`, `b/Font.ttf`, `a/Font.otf`, the source `Font.glyphcraft` and the
/// folders `a` and `b`.
fn fixture(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-io-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("a")).unwrap();
    std::fs::create_dir_all(dir.join("b")).unwrap();
    let mut s = Session::with_document();
    let nodes = json!([{"x": 100, "y": 0}, {"x": 180, "y": 0}, {"x": 180, "y": 700}, {"x": 100, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "l", "nodes": nodes})).unwrap();
    s.execute("file.exportStatic", &json!({"destination": dir.join("a/Font.ttf"), "timestamp": 0})).unwrap();
    s.execute("file.exportStatic", &json!({"destination": dir.join("a/Font.otf"), "timestamp": 0})).unwrap();
    std::fs::copy(dir.join("a/Font.ttf"), dir.join("b/Font.ttf")).unwrap();
    s.execute("file.saveAs", &json!({"path": dir.join("Font.glyphcraft")})).unwrap();
    dir
}

/// Every file under `dir` with its bytes, and every folder.
fn contents(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(contents(&path));
            out.insert(path, None);
        } else {
            out.insert(path.clone(), Some(std::fs::read(&path).unwrap()));
        }
    }
    out
}

#[test]
fn inputs_with_one_output_name_are_refused_before_anything_is_written() {
    let dir = fixture("same");
    let before = contents(&dir);
    for line in [
        &["subset", "a/Font.ttf", "b/Font.ttf", "--unicodes=6C", "--output-dir", "out"][..],
        &["optimize", "a/Font.ttf", "b/Font.ttf", "--output-dir", "out"],
        &["optimize", "a/Font.ttf", "./a/Font.ttf"],
        &["woff", "compress", "a/Font.ttf", "a/Font.otf"],
        &["convert", "a/Font.ttf", "b/Font.ttf", "--to", "otf", "--output-dir", "out"],
        &["dump", "a/Font.ttf", "a/Font.otf", "--output-dir", "out"],
        &["tables", "checksum", "a/Font.ttf", "b/Font.ttf", "--fix", "--output-dir", "out"],
    ] {
        let ran = cli(&dir, line);
        assert_eq!(ran.code, 2, "{line:?}: {}", ran.stderr);
        assert!(contents(&dir) == before, "{line:?} wrote something");
    }
    // Names that differ are written.
    let ran = cli(&dir, &["optimize", "a/Font.ttf", "a/Font.otf", "--output-dir", "out", "-j", "-1"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(dir.join("out/Font.optimized.ttf").is_file() && dir.join("out/Font.optimized.otf").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_output_replaces_a_file_the_run_reads() {
    let dir = fixture("inputs");
    std::fs::write(dir.join("text.txt"), "l").unwrap();
    std::fs::write(dir.join("meta.xml"), "<metadata version=\"1.0\"/>").unwrap();
    std::fs::create_dir_all(dir.join("ds")).unwrap();
    assert_eq!(cli(&dir, &["convert", "Font.glyphcraft", "ds/In.designspace"]).code, 0);
    let before = contents(&dir);
    for line in [
        &["subset", "a/Font.ttf", "--text-file", "text.txt", "-o", "text.txt"][..],
        &["woff", "compress", "a/Font.ttf", "--metadata", "meta.xml", "-o", "meta.xml"],
        &["tables", "copy", "a/Font.ttf", "b/Font.ttf", "head", "-o", "b/../a/Font.ttf"],
        &["convert", "Font.glyphcraft", "./Font.glyphcraft"],
        &["convert", "ds/In.designspace", "ds/../ds/In.designspace"],
    ] {
        let ran = cli(&dir, line);
        assert_ne!(ran.code, 0, "{line:?}");
        assert!(ran.stderr.contains("input"), "{line:?}: {}", ran.stderr);
        assert!(contents(&dir) == before, "{line:?} changed a file");
    }
    // A folder gets the output under its default name.
    let ran = cli(&dir, &["subset", "a/Font.ttf", "--unicodes=6C", "-o", "b"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(dir.join("b/Font.subset.ttf").is_file());
    // An output that cannot be written is not an input that cannot be read.
    assert_eq!(cli(&dir, &["tables", "reorder", "a/Font.ttf", "-o", "b/Font.ttf", "--no-clobber"]).code, 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standard_input_needs_an_output_and_is_read_as_a_file_is() {
    let dir = fixture("stdin");
    let font = std::fs::read(dir.join("a/Font.ttf")).unwrap();
    let before = contents(&dir);
    for line in [
        &["subset", "-", "--unicodes=6C"][..],
        &["transform", "-", "--upem", "2000"],
        &["instance", "-", "--static"],
        &["optimize", "-"],
        &["woff", "compress", "-"],
        &["convert", "-", "--to", "otf"],
        &["tables", "delete", "-", "GPOS"],
        &["tables", "extract", "-", "head"],
        &["optimize", "-", "--in-place"],
        &["convert", "-", "--to", "otf", "--in-place"],
    ] {
        let ran = cli_with(&dir, line, &font);
        assert_eq!(ran.code, 2, "{line:?}: {}", ran.stderr);
        assert!(contents(&dir) == before, "{line:?} wrote something");
    }
    assert_eq!(cli_with(&dir, &["optimize", "-", "--report"], &font).code, 0, "a report writes nothing");

    let ran = cli_with(&dir, &["convert", "-", "Out.woff"], &font);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(&std::fs::read(dir.join("Out.woff")).unwrap()[..8], b"wOFF\0\x01\0\0", "the outlines of the input are kept");
    assert_eq!(cli(&dir, &["dump", "a/Font.ttf", "-o", "Font.ttx"]).code, 0);
    let ttx = std::fs::read(dir.join("Font.ttx")).unwrap();
    let ran = cli_with(&dir, &["convert", "-", "FromTtx.ttf"], &ttx);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn options_an_action_does_not_read_are_refused() {
    let dir = fixture("options");
    assert_eq!(cli(&dir, &["collection", "pack", "a/Font.ttf", "b/Font.ttf", "-o", "Both.ttc"]).code, 0);
    let before = contents(&dir);
    for line in [
        &["collection", "list", "Both.ttc", "-o", "x"][..],
        &["collection", "unpack", "Both.ttc", "--container", "woff2"],
        &["collection", "pack", "a/Font.ttf", "-o", "x.ttc", "--face", "1"],
        &["woff", "decompress", "a/Font.ttf", "--quality", "11"],
        &["woff", "compress", "a/Font.ttf", "--extract-metadata", "x"],
        &["woff", "compress", "a/Font.ttf", "--format", "woff", "--no-glyf-transform"],
        &["sources", "diff", "Font.glyphcraft", "Font.glyphcraft", "-o", "x"],
        &["sources", "merge", "Font.glyphcraft", "Font.glyphcraft", "--take-all", "-o", "x.glyphcraft", "--format", "json"],
        &["convert", "Font.glyphcraft", "x.ttf", "--post-format", "3"],
        &["convert", "Font.glyphcraft", "x.ttf", "--no-subroutinize"],
        &["convert", "Font.glyphcraft", "x.ttf", "--timestamp", "0"],
        &["convert", "Font.glyphcraft", "x.ttf", "--in-place"],
        &["convert", "Font.glyphcraft", "x.ttf", "-o", "y.ttf"],
        &["convert", "a/Font.ttf", "x.ufo", "--smart-components", "outlines"],
        &["tables", "checksum", "a/Font.ttf", "-o", "x.ttf"],
        &["merge", "a/Font.ttf", "--fd", "x", "-o", "x.ttf"],
        &["glyphs", "rename", "a/Font.ttf", "l=x", "l=y"],
        &["subset", "Font.glyphcraft", "--unicodes=6C", "--xml", "-o", "x.glyphcraft"],
        &["subset", "a/Font.ttf", "--unicodes=6C", "--xml", "--dry-run"],
    ] {
        let ran = cli(&dir, line);
        assert_eq!(ran.code, 2, "{line:?}: {}", ran.stderr);
        assert!(contents(&dir) == before, "{line:?} wrote something");
    }
    // -o may name the output of a line without --to.
    assert_eq!(cli(&dir, &["convert", "Font.glyphcraft", "-o", "x.ufo"]).code, 0);
    assert!(dir.join("x.ufo/metainfo.plist").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_bad_input_does_not_stop_the_others() {
    let dir = fixture("batch");
    let bad = cli(&dir, &["tables", "checksum", "a/Font.ttf"]);
    assert_eq!(bad.code, 0, "{}", bad.stderr);
    for (line, made) in [
        (&["convert", "missing.ttf", "a/Font.ttf", "--to", "otf", "--output-dir", "out"][..], "out/Font.otf"),
        (&["dump", "missing.ttf", "a/Font.ttf", "--output-dir", "out"], "out/Font.ttx"),
        (&["tables", "checksum", "missing.ttf", "a/Font.ttf", "--fix", "--output-dir", "out"], "out/Font.fixed.ttf"),
        (&["woff", "compress", "missing.ttf", "a/Font.ttf", "--output-dir", "out", "-q"], "out/Font.woff2"),
    ] {
        let ran = cli(&dir, line);
        assert_eq!(ran.code, 5, "{line:?}: {}", ran.stderr);
        assert!(ran.stderr.contains("missing.ttf"), "{line:?}: {}", ran.stderr);
        assert!(dir.join(made).is_file(), "{line:?}");
    }
    assert_eq!(cli(&dir, &["collection", "pack", "a/Font.ttf", "b/Font.ttf", "-o", "Both.ttc"]).code, 0);
    let ran = cli(&dir, &["collection", "list", "missing.ttc", "Both.ttc"]);
    assert_eq!(ran.code, 5, "{}", ran.stderr);
    assert!(ran.stdout.contains("Both.ttc: 2 fonts"), "{}", ran.stdout);
    assert_eq!(cli(&dir, &["sources", "diff", "missing.glyphs", "Font.glyphcraft"]).code, 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn json_results_name_the_input_and_the_outputs() {
    let dir = fixture("json");
    for (line, input, output) in [
        (&["optimize", "a/Font.otf", "-o", "o.otf", "--json"][..], "a/Font.otf", Some("o.otf")),
        (&["woff", "compress", "a/Font.ttf", "-o", "w.woff2", "--json"], "a/Font.ttf", Some("w.woff2")),
        (&["subset", "a/Font.ttf", "--unicodes=6C", "-o", "s.ttf", "--json"], "a/Font.ttf", Some("s.ttf")),
        (&["transform", "a/Font.ttf", "--upem", "2000", "-o", "t.ttf", "--json"], "a/Font.ttf", Some("t.ttf")),
        (&["convert", "Font.glyphcraft", "c.ufo", "--json"], "Font.glyphcraft", Some("c.ufo")),
        (&["tables", "reorder", "a/Font.ttf", "-o", "d.ttf"], "a/Font.ttf", Some("d.ttf")),
        (&["tables", "list", "a/Font.ttf", "--json"], "a/Font.ttf", None),
        (&["glyphs", "list", "a/Font.ttf", "--json"], "a/Font.ttf", None),
    ] {
        let ran = cli(&dir, line);
        assert_eq!(ran.code, 0, "{line:?}: {}", ran.stderr);
        let v: Value = serde_json::from_str(&ran.stdout).unwrap_or_else(|e| panic!("{line:?}: {e}: {}", ran.stdout));
        assert_eq!((&v["input"], &v["ok"]), (&json!(input), &json!(true)), "{line:?}");
        assert_eq!(v["outputs"], json!(output.into_iter().collect::<Vec<_>>()), "{line:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn common_options_and_the_steps_named_off_count() {
    let dir = fixture("common");
    // -vv, and a level given with --log, reach the subcommands that write WOFF and collections.
    let ran = cli(&dir, &["woff", "compress", "a/Font.ttf", "-o", "v.woff2", "-vv"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(ran.stderr.contains("debug: ") && ran.stderr.contains("running woff.compress"), "{}", ran.stderr);
    let ran = cli(&dir, &["collection", "pack", "a/Font.ttf", "b/Font.ttf", "-o", "q.ttc", "--log", "error"]);
    assert_eq!((ran.code, ran.stderr.as_str()), (0, ""));
    let ran = cli(&dir, &["merge", "a/Font.ttf", "b/Font.ttf", "-o", "m.ttf", "--log", "error", "-vv"]);
    assert_eq!(ran.code, 0, "the value of a common option is not a font: {}", ran.stderr);
    std::fs::write(dir.join("dsig"), [0, 0, 0, 1, 0, 0, 0, 0]).unwrap();
    assert_eq!(cli(&dir, &["tables", "add", "a/Font.ttf", "DSIG=dsig", "-o", "signed.ttf"]).code, 0);
    let ran = cli(&dir, &["subset", "signed.ttf", "--unicodes=6C", "-o", "s.ttf", "--timing", "-v"]);
    assert!(ran.stderr.contains("timing: font.subset") && ran.stderr.contains("dropped 'DSIG'"), "{}", ran.stderr);

    let steps = |more: &[&str]| -> Vec<String> {
        let mut line = vec!["optimize", "a/Font.otf", "--report", "--json"];
        line.extend(more);
        let ran = cli(&dir, &line);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        let v: Value = serde_json::from_str(&ran.stdout).unwrap();
        v["result"]["steps"].as_array().unwrap().iter().map(|s| s["step"].as_str().unwrap().to_string()).collect()
    };
    assert!(steps(&[]).iter().any(|s| s == "subroutinize"));
    let without = steps(&["--no-subroutinize"]);
    assert!(!without.iter().any(|s| s == "subroutinize") && without.iter().any(|s| s == "cffWidths"), "{without:?}");

    // Every -t is saved, and compared.
    assert_eq!(cli(&dir, &["dump", "a/Font.ttf", "-t", "head", "-t", "name", "--save-options", "o.toml"]).code, 0);
    let saved = std::fs::read_to_string(dir.join("o.toml")).unwrap();
    assert!(saved.contains("head") && saved.contains("name"), "{saved}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_instance_says_which_glyphs_it_leaves_out() {
    let dir = fixture("instance");
    let mut s = Session::with_document();
    s.execute("font.axes.add", &json!({"name": "Weight"})).unwrap();
    let added = s.execute("font.master.add", &json!({"name": "Bold", "axes": {"wght": 700}})).unwrap();
    let bold = added["master"]["id"].as_str().unwrap();
    // `l` has another shape in Bold. `i` is drawn in Regular alone: that drawing stands in for the empty one.
    let nodes = json!([{"x": 100, "y": 0}, {"x": 180, "y": 0}, {"x": 180, "y": 700}, {"x": 100, "y": 700}]);
    let other = json!([{"x": 100, "y": 0}, {"x": 220, "y": 0}, {"x": 160, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "i", "nodes": nodes})).unwrap();
    s.execute("path.addPath", &json!({"glyph": "l", "nodes": nodes})).unwrap();
    s.execute("path.addPath", &json!({"glyph": "l", "layer": bold, "nodes": other})).unwrap();
    s.execute("file.saveAs", &json!({"path": dir.join("Two.glyphcraft")})).unwrap();
    let ran = cli(&dir, &["instance", "Two.glyphcraft", "wght=550", "--no-autohint", "-o", "Mid.ufo"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(ran.stderr.contains("warning: ") && ran.stderr.contains("`l` cannot be interpolated"), "{}", ran.stderr);
    assert!(!ran.stderr.contains("`i`"), "{}", ran.stderr);
    let _ = std::fs::remove_dir_all(&dir);
}
