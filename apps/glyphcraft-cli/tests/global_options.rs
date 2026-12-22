//! The behaviours every subcommand shares (`cli.global.*`): dry runs, no-clobber, standard input
//! and output, options files, traces and parallel builds, run as a user runs them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

struct Ran {
    code: i32,
    stdout: Vec<u8>,
    stderr: String,
}

impl Ran {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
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
    Ran { code: out.status.code().unwrap_or(-1), stdout: out.stdout, stderr: String::from_utf8_lossy(&out.stderr).into_owned() }
}

fn cli(dir: &Path, args: &[&str]) -> Ran {
    cli_with(dir, args, b"")
}

/// A folder with `Font.ttf`, `Source.glyphcraft` and `Old.ufo`.
fn fixture(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-options-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    s.execute("file.exportStatic", &json!({ "destination": dir.join("Font.ttf"), "timestamp": 0 })).unwrap();
    s.execute("file.saveAs", &json!({ "path": dir.join("Old.ufo") })).unwrap();
    s.execute("file.saveAs", &json!({ "path": dir.join("Source.glyphcraft") })).unwrap();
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

/// One line per way files are written: the compile stage, single files, dumps staged together,
/// conversions staged together, sources and UFO folders, in-place edits, extracted tables.
const WRITERS: &[&[&str]] = &[
    &["compile", "Source.glyphcraft", "--output-dir", "new/fonts", "--timestamp", "0"],
    &["subset", "Font.ttf", "--glyphs=space", "-o", "Small.ttf"],
    &["dump", "Font.ttf", "-o", "Font.ttx"],
    &["convert", "Font.ttf", "--to", "otf", "-o", "Font.otf"],
    &["convert", "Source.glyphcraft", "New.ufo"],
    &["convert", "Source.glyphcraft", "Old.ufo"],
    &["convert", "Source.glyphcraft", "New.glyphs"],
    &["woff", "compress", "Font.ttf", "-o", "Font.woff2"],
    &["tables", "extract", "Font.ttf", "head", "--output-dir", "tables"],
    &["dehint", "Font.ttf", "--in-place"],
    &["run", "--in", "Source.glyphcraft", "--cmd", "glyph.newGlyph", "--params", "{\"name\": \"A.alt\"}", "--save", "--export", "Run.ttf"],
];

#[test]
fn a_dry_run_writes_nothing_and_says_what_it_would_write() {
    let dir = fixture("dry");
    let before = contents(&dir);
    for line in WRITERS {
        let mut args = line.to_vec();
        args.extend(["--dry-run", "--log-file", "run.log", "--trace", "run.json"]);
        let ran = cli(&dir, &args);
        assert_eq!(ran.code, 0, "{line:?}: {}", ran.stderr);
        assert!(ran.stderr.contains("would write"), "{line:?}: {}", ran.stderr);
        assert!(ran.stderr.contains("run.log") && ran.stderr.contains("run.json"), "the log and the trace are listed too: {}", ran.stderr);
        assert!(contents(&dir) == before, "{line:?} changed the folder");
    }
    // A script's line keeps its own switch.
    std::fs::write(
        dir.join("s.txt"),
        "glyphcraft-cli subset Font.ttf --glyphs=space -o One.ttf --dry-run\nglyphcraft-cli subset Font.ttf --glyphs=space -o Two.ttf\n",
    )
    .unwrap();
    let ran = cli(&dir, &["run", "--script", "s.txt"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(!dir.join("One.ttf").exists() && dir.join("Two.ttf").exists());
    assert_eq!(cli(&dir, &["bench", "--dry-run", "--", "true"]).code, 2, "other programs write as they like");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_clobber_refuses_before_anything_is_written() {
    let dir = fixture("clobber");
    for line in WRITERS.iter().filter(|l| !l.contains(&"--in-place") && !l.contains(&"run")) {
        let made = cli(&dir, line);
        assert_eq!(made.code, 0, "{line:?}: {}", made.stderr);
        let before = contents(&dir);
        let mut args = line.to_vec();
        args.push("--no-clobber");
        let ran = cli(&dir, &args);
        assert_ne!(ran.code, 0, "{line:?} replaced a file");
        assert!(contents(&dir) == before, "{line:?} changed the folder");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standard_input_and_output_carry_fonts() {
    let dir = fixture("streams");
    let font = std::fs::read(dir.join("Font.ttf")).unwrap();
    let ran = cli_with(&dir, &["subset", "-", "--glyphs=space", "-o", "-"], &font);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(&ran.stdout[..4], [0, 1, 0, 0], "only the font is on standard output");
    let woff = cli_with(&dir, &["woff", "compress", "-", "-o", "-"], &ran.stdout);
    assert_eq!(woff.code, 0, "{}", woff.stderr);
    assert_eq!(&woff.stdout[..4], b"wOF2");
    let built = cli(&dir, &["compile", "Source.glyphcraft", "--format", "otf", "-o", "-"]);
    assert_eq!(built.code, 0, "{}", built.stderr);
    assert_eq!(&built.stdout[..4], b"OTTO");
    let deleted = cli(&dir, &["tables", "delete", "Font.ttf", "post", "-o", "-"]);
    assert_eq!(deleted.code, 0, "{}", deleted.stderr);
    assert_eq!(&deleted.stdout[..4], [0, 1, 0, 0]);
    let folder = cli(&dir, &["glyphs", "rename", "Old.ufo", "A=Alpha", "-o", "-"]);
    assert_ne!((folder.code, folder.stdout.len()), (0, 0), "a UFO cannot be piped: {}", folder.stderr);
    assert!(!dir.join("-").exists() && !dir.join("<stdout>").exists() && !dir.join("<stdout>.otf").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn options_files_traces_and_jobs() {
    let dir = fixture("files");
    std::fs::write(dir.join("o.toml"), "format = [\"otf\"]\noutput = \"From.otf\"\ntimestamp = 0\n").unwrap();
    let ran = cli(&dir, &["compile", "Source.glyphcraft", "--options", "o.toml", "--save-options", "saved.toml", "--trace", "t.json", "--json"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let line: Value = serde_json::from_str(ran.text().trim()).unwrap();
    assert_eq!((&line["ok"], line["outputs"].as_array().unwrap().len()), (&json!(true), 1));
    assert!(dir.join("From.otf").is_file());
    let trace: Value = serde_json::from_slice(&std::fs::read(dir.join("t.json")).unwrap()).unwrap();
    assert!(trace["traceEvents"].as_array().unwrap().iter().any(|e| e["name"] == "font.compile"));
    // What was saved gives the same build; the line overrides it.
    let ran = cli(&dir, &["compile", "Source.glyphcraft", "--options", "saved.toml", "-o", "Again.otf"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(std::fs::read(dir.join("Again.otf")).unwrap(), std::fs::read(dir.join("From.otf")).unwrap());
    let ran = cli(&dir, &["subset", "Font.ttf", "--glyphs=space", "-o", "S.ttf", "--layout-features=kern", "--save-options", "s.toml"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(std::fs::read_to_string(dir.join("s.toml")).unwrap().contains("layout-features"));
    assert_eq!(cli(&dir, &["merge", "Font.ttf", "--layer", "x"]).code, 2);

    std::fs::copy(dir.join("Source.glyphcraft"), dir.join("Other.glyphcraft")).unwrap();
    let build = |jobs: &str, out: &str| {
        let ran = cli(
            &dir,
            &[
                "compile",
                "Source.glyphcraft",
                "Other.glyphcraft",
                "missing.glyphcraft",
                "--output-dir",
                out,
                "-j",
                jobs,
                "--timestamp",
                "0",
                "--json",
            ],
        );
        assert_eq!(ran.code, 5, "one input is missing: {}", ran.stderr);
        ran.text().replace(out, "DIR")
    };
    let one = build("1", "jobs-1");
    assert_eq!(one, build("8", "jobs-8"), "the results do not depend on the threads");
    let last: Value = serde_json::from_str(one.lines().last().unwrap()).unwrap();
    assert_eq!((&last["input"], &last["ok"]), (&json!("missing.glyphcraft"), &json!(false)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_ufo_layer_is_read_in_place_of_the_default_one() {
    let dir = fixture("layer");
    let mut s = Session::with_document();
    let square = json!([{"x": 0, "y": 0}, {"x": 500, "y": 0}, {"x": 500, "y": 500}, {"x": 0, "y": 500}]);
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": square})).unwrap();
    s.edit("a layer", |font| {
        let mut glyph = font.glyph_mut("A")?;
        let mut l = glyphcraft_engine::model::Layer::new("m01", 321.0);
        l.id = "x1".into();
        l.info.name = Some("drawn".into());
        glyph.layers.push(l);
        Ok(())
    })
    .unwrap();
    s.execute("file.saveAs", &json!({ "path": dir.join("Layers.ufo") })).unwrap();
    let advance = |layer: &str, out: &str| {
        let ran = cli(&dir, &["compile", "Layers.ufo", "--layer", layer, "-o", out, "--timestamp", "0"]);
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        let (font, _) = glyphcraft_engine::io::open(&dir.join(out), None).unwrap();
        font.glyph("A").unwrap().layers[0].width
    };
    assert_eq!(advance("drawn", "drawn.ttf"), 321.0);
    assert_ne!(advance("processed", "processed.ttf"), 321.0, "without a processed layer the default one is read");
    assert_ne!(cli(&dir, &["compile", "Layers.ufo", "--layer", "nosuch", "-o", "x.ttf"]).code, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn write_layer_leaves_the_default_layer_as_it_was() {
    let dir = fixture("write-layer");
    let mut s = Session::with_document();
    let square = json!([{"x": 0, "y": 0}, {"x": 500, "y": 0}, {"x": 500, "y": 500}, {"x": 0, "y": 500}]);
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": square})).unwrap();
    s.execute("file.saveAs", &json!({ "path": dir.join("Src.ufo") })).unwrap();
    let before = contents(&dir.join("Src.ufo"));
    let other = json!([{"x": 10, "y": 10}, {"x": 90, "y": 10}, {"x": 90, "y": 90}, {"x": 10, "y": 90}]);
    let params = json!({"glyph": "A", "nodes": other}).to_string();
    let ran = cli(&dir, &["run", "--in", "Src.ufo", "--cmd", "path.addPath", "--params", &params, "--save", "Out.ufo", "--write-layer", "processed"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(contents(&dir.join("Src.ufo")), before, "the input is untouched");
    let shapes = |layer: Option<&str>| {
        let mut s = Session::new();
        let mut open = json!({"path": dir.join("Out.ufo"), "keepGlyphNames": true});
        if let Some(l) = layer {
            open["layer"] = json!(l);
        }
        s.execute("file.open", &open).unwrap();
        s.font().unwrap().glyph("A").unwrap().layers[0].shapes.len()
    };
    assert_eq!(shapes(None), 1, "the default layer keeps the original outline");
    assert_eq!(shapes(Some("processed")), 2, "the processed layer holds the run's result");
    // Not for a subcommand that writes no UFO.
    assert_eq!(cli(&dir, &["info", "Font.ttf", "--write-layer", "processed"]).code, 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_source_comes_from_standard_input() {
    let dir = fixture("stdin-source");
    let source = std::fs::read(dir.join("Source.glyphcraft")).unwrap();
    let ran = cli_with(&dir, &["compile", "-", "-o", "Out.ttf", "--timestamp", "0"], &source);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(&std::fs::read(dir.join("Out.ttf")).unwrap()[..4], [0, 1, 0, 0]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_input_names_its_place_in_json() {
    let dir = fixture("error-place");
    std::fs::write(dir.join("Bad.ttf"), b"not a font").unwrap();
    let ran = cli(&dir, &["info", "Bad.ttf", "--json"]);
    assert_ne!(ran.code, 0);
    let line = ran.text().lines().find(|l| l.contains("\"ok\":false")).map(str::to_string).unwrap_or_default();
    let v: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {}", ran.text()));
    assert_eq!(v["file"], json!("Bad.ttf"));
    let reason = v["errors"][0].as_str().unwrap();
    assert_eq!(ran.stderr.matches(reason).count(), 1, "the error is shown once: {}", ran.stderr);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn options_before_the_name_reach_the_subcommand_or_are_refused() {
    let dir = fixture("leading");
    std::fs::write(dir.join("o.toml"), "output = \"Toml.ttf\"\nglyphs = \"space\"\n").unwrap();
    std::fs::write(dir.join("o.txt"), "Font.ttf --glyphs=space -o Words.ttf").unwrap();
    for (line, made) in [
        (&["--options", "o.toml", "subset", "Font.ttf"][..], "Toml.ttf"),
        (&["-q", "--options=o.txt", "subset"], "Words.ttf"),
        // An abbreviated --options is one too, on either side of the name.
        (&["subset", "Font.ttf", "--opti", "o.toml"], "Toml.ttf"),
    ] {
        let ran = cli(&dir, line);
        assert_eq!(ran.code, 0, "{line:?}: {}", ran.stderr);
        std::fs::remove_file(dir.join(made)).unwrap_or_else(|e| panic!("{line:?} did not write {made}: {e}"));
    }
    for line in [
        &["--layer", "drawn", "info", "Font.ttf"][..],
        &["--write-layer", "drawn", "info", "Font.ttf"],
        &["--save-options", "s.toml", "commands"],
        &["--options", "o.toml", "commands"],
        &["control", "--save-options", "s.toml"],
    ] {
        let ran = cli(&dir, line);
        assert_eq!(ran.code, 2, "{line:?}: {}", ran.stderr);
        assert!(ran.stderr.contains("does not apply to"), "{line:?}: {}", ran.stderr);
    }
    assert!(!dir.join("s.toml").exists());
    // The help and the refusal agree.
    assert!(!cli(&dir, &["mcp", "--help"]).text().contains("--dry-run") && cli(&dir, &["subset", "--help"]).text().contains("--dry-run"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_script_line_keeps_its_switches_and_leaves_standard_output_alone() {
    let dir = fixture("script-line");
    // Extracting a table the font lacks is a warning, which -q hides on its own line only.
    let line = "glyphcraft-cli tables extract Font.ttf head GPOS --output-dir";
    std::fs::write(dir.join("s.txt"), format!("{line} a -q\n{line} b\n")).unwrap();
    let ran = cli(&dir, &["run", "--settings-dir", "", "--script", "s.txt"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(ran.stderr.matches("warning: ").count(), 1, "{}", ran.stderr);
    std::fs::write(dir.join("s.txt"), "glyphcraft-cli subset Font.ttf --glyphs=space -o -\n").unwrap();
    let ran = cli(&dir, &["run", "--settings-dir", "", "--script", "s.txt"]);
    assert_eq!((ran.code, ran.stdout.len()), (2, 0), "{}", ran.stderr);
    assert!(ran.stderr.contains("s.txt:1") && ran.stderr.contains("give -o a file"), "{}", ran.stderr);
    let _ = std::fs::remove_dir_all(&dir);
}

// ── The conventions of the command line (P12.cli.15) ─────────────────────────────────────────────

/// Seconds from 1904, where `head.modified` counts from, to 1970.
const EPOCH_1970: i64 = 2_082_844_800;

fn cli_env(dir: &Path, args: &[&str], name: &str, value: &str) -> Ran {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).current_dir(dir).env(name, value).output().unwrap();
    Ran { code: out.status.code().unwrap_or(-1), stdout: out.stdout, stderr: String::from_utf8_lossy(&out.stderr).into_owned() }
}

fn ok(dir: &Path, args: &[&str]) -> Ran {
    let ran = cli(dir, args);
    assert_eq!(ran.code, 0, "{args:?}: {}", ran.stderr);
    ran
}

/// `head.modified` of the plain font at `path`.
fn modified(path: &Path) -> i64 {
    let bytes = std::fs::read(path).unwrap();
    let count = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
    let record = (0..count).map(|i| &bytes[12 + 16 * i..28 + 16 * i]).find(|r| &r[..4] == b"head").unwrap();
    let head = u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize;
    i64::from_be_bytes(bytes[head + 28..head + 36].try_into().unwrap())
}

#[test]
fn rewritten_fonts_take_the_timestamp_asked_for() {
    let dir = fixture("timestamp");
    for out in ["a.ttf", "b.ttf"] {
        let ran = cli_env(&dir, &["transform", "Font.ttf", "--upem", "2048", "-o", out], "SOURCE_DATE_EPOCH", "0");
        assert_eq!(ran.code, 0, "{}", ran.stderr);
    }
    assert_eq!(std::fs::read(dir.join("a.ttf")).unwrap(), std::fs::read(dir.join("b.ttf")).unwrap());
    assert_eq!(modified(&dir.join("a.ttf")), EPOCH_1970);
    ok(&dir, &["transform", "Font.ttf", "--upem", "2048", "--timestamp", "5", "-o", "five.ttf"]);
    assert_eq!(modified(&dir.join("five.ttf")), EPOCH_1970 + 5);
    ok(&dir, &["subset", "Font.ttf", "--glyphs=space", "--timestamp=7", "-o", "seven.ttf"]);
    assert_eq!(modified(&dir.join("seven.ttf")), EPOCH_1970 + 7);
    for (out, option) in [("kept.ttf", "--timestamp=keep"), ("kept2.ttf", "--no-recalc-timestamp")] {
        ok(&dir, &["subset", "Font.ttf", "--glyphs=space", option, "-o", out]);
        assert_eq!(modified(&dir.join(out)), EPOCH_1970, "{option}");
    }
    // Keeping the time is not the default, so a saved run says it.
    ok(&dir, &["subset", "Font.ttf", "--glyphs=space", "--no-recalc-timestamp", "-o", "kept3.ttf", "--save-options", "kept.toml"]);
    ok(&dir, &["subset", "Font.ttf", "--options", "kept.toml", "-o", "kept4.ttf"]);
    assert_eq!(modified(&dir.join("kept4.ttf")), EPOCH_1970);
    assert_eq!(cli(&dir, &["transform", "Font.ttf", "--upem", "2048", "--timestamp", "soon", "-o", "x.ttf"]).code, 2);
}

/// Options a subcommand reads before the parser are saved like the others, and read back the same.
#[test]
fn saved_options_hold_what_a_subcommand_reads_itself() {
    let dir = fixture("saved-own");
    let saved = |file: &str| toml::from_str::<toml::Table>(&std::fs::read_to_string(dir.join(file)).unwrap()).unwrap();
    for (options, wanted) in [
        (&["--no-gvar-iup", "--varstore=3"][..], "gvar-iup = false\nvarstore = \"3\"\n"),
        (&["--varstore=3", "--varstore", "--cff-widths=exhaustive"], "varstore = true\ncff-widths = \"exhaustive\"\n"),
        (&["--varstore=3", "--no-varstore", "--subroutinize=false"], "varstore = false\nsubroutinize = false\n"),
        (&["--no-varstore", "--varstore=4"], "varstore = \"4\"\n"),
    ] {
        ok(&dir, &[&["optimize", "Font.ttf", "--report", "--save-options", "o.toml"][..], options].concat());
        let mut table = saved("o.toml");
        assert_eq!(table.remove("report"), Some(true.into()));
        assert_eq!(table, toml::from_str::<toml::Table>(wanted).unwrap(), "{options:?}");
        ok(&dir, &["optimize", "Font.ttf", "--options", "o.toml", "--save-options", "again.toml"]);
        assert_eq!(saved("again.toml"), saved("o.toml"), "{options:?}");
    }
    std::fs::write(dir.join("o.toml"), "report = 3\n").unwrap();
    assert_eq!(cli(&dir, &["optimize", "Font.ttf", "--options", "o.toml"]).code, 2, "a plain switch takes no value");

    // A repeated option comes back once per value, commas included.
    let bench = ["bench", "--runs", "1", "--warmup", "0"];
    let compare = ["--compare", "no-such-tool a,b", "--compare=no-such-tool c", "--save-options", "b.toml", "commands", "glyph."];
    ok(&dir, &[&bench[..], &compare].concat());
    let ran = ok(&dir, &["bench", "--options", "b.toml", "--json", "commands", "glyph."]);
    let result: Value = serde_json::from_str(&ran.text()).unwrap();
    let lines: Vec<&Value> = result["compare"].as_array().unwrap().iter().map(|c| &c["command"]).collect();
    assert_eq!(lines, ["no-such-tool a,b", "no-such-tool c"]);

    let show = ["--set", "a=1,2", "--set", "b=3", "--show", "bbox,zones", "--hide", "name"];
    let ran = ok(&dir, &[&["proof", "--list-settings", "--save-options", "p.toml"][..], &show, &["--panel", "1", "--hide", "handles"]].concat());
    assert!(ran.stderr.contains("--panel"), "what the file cannot hold is named: {}", ran.stderr);
    let table = saved("p.toml");
    let list = |key: &str| table[key].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!((list("set"), list("show"), list("hide")), (vec!["a=1,2", "b=3"], vec!["bbox", "zones"], vec!["name"]));
    ok(&dir, &["proof", "--options", "p.toml", "--save-options", "p2.toml"]);
    assert_eq!(saved("p2.toml"), table);

    let ran = ok(&dir, &["merge", "Font.ttf", "--glyphs", ".notdef,space", "-o", "M.ttf", "--save-options", "m.toml"]);
    assert!(ran.stderr.contains("does not hold") && !saved("m.toml").contains_key("glyphs"), "{}", ran.stderr);
}

#[test]
fn a_switch_takes_true_or_false() {
    let dir = fixture("booleans");
    ok(&dir, &["subset", "Font.ttf", "--glyphs=space", "--timestamp=0", "--no-hinting", "-o", "a.ttf"]);
    ok(&dir, &["subset", "Font.ttf", "--glyphs=space", "--timestamp=0", "--hinting=false", "-o", "b.ttf"]);
    assert_eq!(std::fs::read(dir.join("a.ttf")).unwrap(), std::fs::read(dir.join("b.ttf")).unwrap());
    assert_ne!(cli(&dir, &["subset", "Font.ttf", "--glyphs=space", "--no-clobber=true", "-o", "a.ttf"]).code, 0);
    ok(&dir, &["glyphs", "list", "Font.ttf", "--one-per-line=false"]);
    assert_eq!(cli(&dir, &["glyphs", "list", "Font.ttf", "--one-per-line=maybe"]).code, 2);
    assert_eq!(cli(&dir, &["subset", "Font.ttf", "--glyphs=space", "--no-hinting=false", "-o", "c.ttf"]).code, 2);
}

#[test]
fn several_inputs_are_each_worked_on() {
    let dir = fixture("batch");
    std::fs::copy(dir.join("Font.ttf"), dir.join("Second.ttf")).unwrap();
    let ran = ok(&dir, &["transform", "Font.ttf", "Second.ttf", "--upem", "2048", "--output-dir", "scaled"]);
    assert_eq!(ran.text().lines().count(), 2, "{}", ran.text());
    assert!(dir.join("scaled/Font.transformed.ttf").is_file() && dir.join("scaled/Second.transformed.ttf").is_file());
    let text = ok(&dir, &["glyphs", "list", "Font.ttf", "Second.ttf"]).text();
    assert!(text.contains("=== Font.ttf") && text.contains("=== Second.ttf"), "{text}");
    ok(&dir, &["glyphs", "rename", "Font.ttf", "Second.ttf", "A=Alpha", "--output-dir", "named"]);
    assert!(ok(&dir, &["glyphs", "list", "named/Second.renamed.ttf", "named/Font.renamed.ttf"]).text().contains("<Alpha>"));
    assert_eq!(cli(&dir, &["glyphs", "rename", "Font.ttf", "Second.ttf", "A=Alpha", "-o", "one.ttf"]).code, 2);
}

#[test]
fn standard_input_is_read_and_never_names_an_output() {
    let dir = fixture("stdin");
    let font = std::fs::read(dir.join("Font.ttf")).unwrap();
    for args in [&["glyphs", "list", "-"][..], &["features", "list", "-"]] {
        let ran = cli_with(&dir, args, &font);
        assert_eq!(ran.code, 0, "{args:?}: {}", ran.stderr);
    }
    // The second argument of freeze is its output, so `-` there is standard output.
    std::fs::write(dir.join("set.fea"), "feature ss01 { sub A by B; } ss01;\n").unwrap();
    ok(&dir, &["features", "compile", "set.fea", "--font", "Font.ttf", "-o", "Laid.ttf"]);
    let ran = ok(&dir, &["features", "freeze", "Laid.ttf", "-", "-f", "ss01"]);
    assert_eq!(ran.stdout.get(..4), Some(&[0u8, 1, 0, 0][..]), "{}", ran.stderr);
    let before = contents(&dir);
    for args in [&["glyphs", "rename", "-", "A=Alpha"][..], &["check", "-", "--fix"], &["features", "freeze", "-", "-f", "liga"]] {
        let ran = cli_with(&dir, args, &font);
        assert_eq!(ran.code, 2, "{args:?}: {}", ran.stderr);
    }
    assert_eq!(contents(&dir), before);
}

#[test]
fn a_glyph_list_from_standard_input_reaches_the_overlap_removal() {
    let dir = fixture("listpipe");
    let ran = cli_with(&dir, &["outlines", "remove-overlaps", "Font.ttf", "--glyphs-file", "-", "-o", "Merged.ttf"], b"space\n");
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(dir.join("Merged.ttf").exists());
}

#[test]
fn a_name_that_disagrees_with_the_content_is_warned_about() {
    let dir = fixture("mismatch");
    std::fs::copy(dir.join("Font.ttf"), dir.join("Font.woff")).unwrap();
    for args in [
        &["info", "Font.woff"][..],
        &["glyphs", "list", "Font.woff"],
        &["tables", "list", "Font.woff"],
        &["features", "list", "Font.woff"],
        &["collection", "list", "Font.woff"],
    ] {
        let ran = ok(&dir, args);
        assert!(ran.stderr.contains("the name ends in .woff"), "{args:?}: {}", ran.stderr);
    }
    assert!(!ok(&dir, &["info", "Font.ttf"]).stderr.contains("the name ends in"));
}

#[test]
fn a_face_is_chosen_by_its_name() {
    let dir = fixture("face");
    let mut s = Session::new();
    s.execute("file.new", &json!({ "familyName": "Other" })).unwrap();
    s.execute("file.exportStatic", &json!({ "destination": dir.join("Other.ttf"), "timestamp": 0 })).unwrap();
    ok(&dir, &["collection", "pack", "Font.ttf", "Other.ttf", "-o", "Pair.ttc"]);
    let listed = Session::new().execute("collection.list", &json!({ "file": dir.join("Pair.ttc") })).unwrap();
    let name = listed["members"][1]["postscriptName"].as_str().unwrap().to_string();
    for args in [&["glyphs", "list", "Pair.ttc"][..], &["dump", "Pair.ttc", "-t", "name"]] {
        let by_name = ok(&dir, &[args, &["--face", name.as_str()]].concat()).text();
        let by_number = ok(&dir, &[args, &["--face", "1"]].concat()).text();
        assert_eq!(by_name, by_number, "{args:?}");
        assert_eq!(cli(&dir, &[args, &["--face", "Nowhere"]].concat()).code, 2, "{args:?}");
    }
    // A font that is not there is an unreadable input, however the face is named, and does not stop
    // the others.
    let ran = cli(&dir, &["glyphs", "list", "missing.ttc", "Pair.ttc", "--face", name.as_str()]);
    assert_eq!(ran.code, 5, "{}", ran.stderr);
    assert!(ran.text().contains("=== Pair.ttc"), "{}", ran.text());
    assert_eq!(cli(&dir, &["dump", "missing.ttc", "--face", name.as_str()]).code, 3);
    // Neither does a font without a face of that name.
    for args in [&["dump", "Font.ttf", "Pair.ttc", "-t", "name"][..], &["info", "Font.ttf", "Pair.ttc"]] {
        let ran = cli(&dir, &[args, &["--face", name.as_str()]].concat());
        assert_eq!(ran.code, 5, "{args:?}: {}", ran.stderr);
        assert!(!ran.text().is_empty(), "{args:?}");
    }
}

#[test]
fn differences_are_coloured_when_asked() {
    let dir = fixture("color");
    let mut s = Session::new();
    s.execute("file.open", &json!({ "path": dir.join("Source.glyphcraft") })).unwrap();
    s.execute("glyph.newGlyph", &json!({ "name": "A.alt" })).unwrap();
    s.execute("file.saveAs", &json!({ "path": dir.join("Changed.glyphcraft") })).unwrap();
    s.execute("file.exportStatic", &json!({ "destination": dir.join("Changed.ttf"), "timestamp": 0 })).unwrap();
    for args in [&["diff", "Font.ttf", "Changed.ttf"][..], &["sources", "diff", "Source.glyphcraft", "Changed.glyphcraft"]] {
        let coloured = cli(&dir, &[args, &["--color", "always"]].concat());
        let plain = cli(&dir, &[args, &["--color", "never"]].concat());
        assert_eq!((coloured.code, plain.code), (1, 1), "{args:?}: {}", coloured.stderr);
        assert!(coloured.text().contains('\x1b'), "{args:?}: {}", coloured.text());
        assert!(!plain.text().contains('\x1b'), "{args:?}: {}", plain.text());
    }
}

#[test]
fn help_has_a_screen_and_examples() {
    let dir = fixture("help");
    let summary = ok(&dir, &["-h"]).text();
    assert!(summary.lines().count() < 50 && summary.contains("transform") && summary.contains("sources"), "{summary}");
    for name in ["transform", "glyphs"] {
        assert!(!ok(&dir, &[name, "-h"]).text().contains("EXAMPLES:"));
        let full = ok(&dir, &[name, "--help"]).text();
        assert!(full.contains("EXAMPLES:") && full.contains(&format!("  glyphcraft-cli {name} ")), "{full}");
    }
}
