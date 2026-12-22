//! `glyphcraft-cli metrics`, `instance`, `diff` and `glyphs`, run as a user runs them on fonts
//! compiled in the test.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Exports a static TrueType font whose `A` is a rectangle from x = 50 to `right`, 700 high.
fn export(dest: &Path, right: f64) {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 50, "y": 0}, {"x": right, "y": 0}, {"x": right, "y": 700}, {"x": 50, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": nodes})).unwrap();
    s.execute("file.exportStatic", &json!({"outlines": "truetype", "removeOverlap": false, "destination": dest, "timestamp": 0})).unwrap();
}

/// A source with two masters (wght 400 and 700) whose stem widens from 100 to 400 units.
const TWO_MASTERS: &str = r#"{
.appVersion = "3343";
.formatVersion = 3;
axes = (
{
name = Weight;
tag = wght;
}
);
familyName = "Plan Sans";
fontMaster = (
{
axesValues = (
400
);
id = m01;
name = Regular;
},
{
axesValues = (
700
);
id = m02;
name = Bold;
}
);
glyphs = (
{
glyphname = A;
layers = (
{
layerId = m01;
shapes = (
{
closed = 1;
nodes = (
(100,0,l),
(200,0,l),
(200,700,l),
(100,700,l)
);
}
);
width = 300;
},
{
layerId = m02;
shapes = (
{
closed = 1;
nodes = (
(100,0,l),
(500,0,l),
(500,700,l),
(100,700,l)
);
}
);
width = 600;
}
);
unicode = 65;
}
);
unitsPerEm = 1000;
versionMajor = 1;
versionMinor = 0;
}
"#;

fn variable_font(dir: &Path) -> PathBuf {
    let source = dir.join("PlanSans.glyphs");
    std::fs::write(&source, TWO_MASTERS).unwrap();
    let mut s = Session::new();
    s.execute("file.open", &json!({ "path": source })).unwrap();
    s.execute("file.exportVariable", &json!({ "destination": dir, "timestamp": 0 })).unwrap();
    dir.join("PlanSansVF.ttf")
}

fn tags(path: &Path) -> Vec<String> {
    let font = glyphcraft_tables::read(&std::fs::read(path).unwrap(), 0).unwrap();
    font.tags().iter().map(|t| String::from_utf8_lossy(t).into_owned()).collect()
}

fn table(path: &Path, tag: &[u8; 4]) -> Vec<u8> {
    let font = glyphcraft_tables::read(&std::fs::read(path).unwrap(), 0).unwrap();
    font.get(*tag).unwrap().to_vec()
}

/// The decompiled glyph `name` as JSON: its first layer's width and shapes, and its code points.
fn glyph(path: &Path, name: &str) -> Value {
    let d = glyphcraft_decompile::decompile(&std::fs::read(path).unwrap(), None).unwrap();
    let g = d.font.glyph(name).unwrap_or_else(|| panic!("{name} missing in {path:?}"));
    let v = serde_json::to_value(&**g).unwrap();
    json!({"width": v["layers"][0]["width"], "shapes": v["layers"][0]["shapes"], "unicodes": v["unicodes"]})
}

fn numbers(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect()
}

#[test]
fn metrics_reports_exact_bounds_side_bearings_and_a_selection() {
    let dir = temp("metrics");
    let font = dir.join("Font.ttf");
    export(&font, 450.0);
    let font_s = font.to_str().unwrap();

    let (code, stdout, stderr) = cli(&["metrics", font_s, "--format", "json", "--sidebearings", "--glyphs", "A", "--aggregate-bbox"]);
    assert_eq!(code, 0, "{stderr}");
    let r: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(r["unitsPerEm"], 1000);
    let glyphs = r["glyphs"].as_array().unwrap();
    assert_eq!(glyphs.len(), 1, "--glyphs A measures one glyph: {r}");
    let a = &glyphs[0];
    assert_eq!(a["name"], "A");
    assert_eq!(a["unicode"], "U+0041");
    assert_eq!(numbers(&a["bounds"]), [50.0, 0.0, 450.0, 700.0]);
    let advance = a["advance"].as_f64().unwrap();
    assert_eq!(a["lsb"].as_f64().unwrap(), 50.0);
    assert_eq!(a["rsb"].as_f64().unwrap(), advance - 450.0);
    assert_eq!(numbers(&r["aggregate"]["bounds"]).len(), 4, "--aggregate-bbox adds the font box: {r}");

    // Without a selector every glyph is listed, the .notdef first; AFM and text print too.
    let (code, stdout, stderr) = cli(&["metrics", font_s, "--format", "json"]);
    assert_eq!(code, 0, "{stderr}");
    let all: Value = serde_json::from_str(stdout.trim()).unwrap();
    let names: Vec<&str> = all["glyphs"].as_array().unwrap().iter().filter_map(|g| g["name"].as_str()).collect();
    assert_eq!(names[0], ".notdef");
    assert!(names.contains(&"A") && names.contains(&"z"), "{names:?}");
    let (code, stdout, stderr) = cli(&["metrics", font_s, "--format", "afm", "--glyphs", "A"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("StartFontMetrics"), "{stdout}");
    let (code, stdout, _) = cli(&["metrics", font_s, "--glyphs", "A"]);
    assert_eq!(code, 0);
    assert!(stdout.contains('A'), "{stdout}");

    // -o writes the report to a file and prints nothing; --no-clobber then refuses it.
    let report = dir.join("report.json");
    let (code, stdout, stderr) = cli(&["metrics", font_s, "--format", "json", "-o", report.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.trim().is_empty(), "{stdout}");
    assert!(serde_json::from_str::<Value>(&std::fs::read_to_string(&report).unwrap()).unwrap()["glyphs"].is_array());
    let (code, _, _) = cli(&["metrics", font_s, "--format", "json", "-o", report.to_str().unwrap(), "--no-clobber"]);
    assert_ne!(code, 0, "the report exists");

    assert_eq!(cli(&["metrics"]).0, 2);
    assert_eq!(cli(&["metrics", font_s, "--units", "em"]).0, 2);
    assert_eq!(cli(&["metrics", dir.join("missing.ttf").to_str().unwrap()]).0, 3, "an unreadable input");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn instance_pins_an_axis_of_a_variable_font() {
    let dir = temp("instance");
    let vf = variable_font(&dir);
    let vf_s = vf.to_str().unwrap();
    assert!(tags(&vf).contains(&"fvar".to_string()) && tags(&vf).contains(&"gvar".to_string()));

    // wght=650 is five sixths of the way from the 300-wide master to the 600-wide one.
    let out = dir.join("Static650.ttf");
    let (code, stdout, stderr) = cli(&["instance", vf_s, "wght=650", "-o", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout.trim(), out.to_str().unwrap());
    let t = tags(&out);
    assert!(!t.contains(&"fvar".to_string()) && !t.contains(&"gvar".to_string()), "a static font has no variation tables: {t:?}");
    let a = glyph(&out, "A");
    assert_eq!(a["width"].as_f64().unwrap(), 550.0);
    assert!(a["shapes"].to_string().contains("450"), "the right edge moved from 200 to 450: {a}");
    assert!(vf.exists());

    // Beyond the axis the location is clamped to the maximum: the 600-wide master.
    let clamped = dir.join("Clamped.ttf");
    let (code, _, stderr) = cli(&["instance", vf_s, "wght=900", "-o", clamped.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(glyph(&clamped, "A")["width"].as_f64().unwrap(), 600.0);

    // --no-clamp is refused for a compiled font, and nothing is written.
    let refused = dir.join("Refused.ttf");
    let (code, _, stderr) = cli(&["instance", vf_s, "wght=900", "--no-clamp", "-o", refused.to_str().unwrap()]);
    assert_eq!(code, 4, "{stderr}");
    assert!(!refused.exists());

    // A range keeps the axis: a partial instance, which --json reports as not static.
    let partial = dir.join("Partial.ttf");
    let (code, stdout, stderr) = cli(&["instance", vf_s, "wght=400:600", "-o", partial.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let r: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(r["results"][0]["static"], false, "{r}");
    assert!(tags(&partial).contains(&"fvar".to_string()));

    // The default name is INPUT.instance.EXT beside the input.
    let (code, stdout, stderr) = cli(&["instance", vf_s, "--static"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.trim().ends_with("PlanSansVF.instance.ttf"), "{stdout}");
    assert_eq!(glyph(Path::new(stdout.trim()), "A")["width"].as_f64().unwrap(), 300.0, "--static pins the axes at their defaults");

    assert_eq!(cli(&["instance"]).0, 2);
    assert_eq!(cli(&["instance", vf_s, "wght=bold"]).0, 2);
    assert_eq!(cli(&["instance", dir.join("missing.ttf").to_str().unwrap(), "wght=500"]).0, 3, "an unreadable input");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn diff_lists_the_tables_that_differ_and_sets_the_exit_status() {
    let dir = temp("diff");
    let (narrow, wide, copy) = (dir.join("Narrow.ttf"), dir.join("Wide.ttf"), dir.join("Copy.ttf"));
    export(&narrow, 450.0);
    export(&wide, 550.0);
    std::fs::copy(&narrow, &copy).unwrap();
    let (n, w, c) = (narrow.to_str().unwrap(), wide.to_str().unwrap(), copy.to_str().unwrap());

    let (code, stdout, stderr) = cli(&["diff", n, c]);
    assert_eq!(code, 0, "identical fonts: {stderr}");
    assert!(!stdout.contains(": different"), "{stdout}");

    let (code, stdout, stderr) = cli(&["diff", n, w, "--summary"]);
    assert_eq!(code, 1, "{stderr}");
    assert!(stdout.starts_with(&format!("--- A: {n}\n+++ B: {w}")), "{stdout}");
    assert!(stdout.contains("glyf: different"), "{stdout}");
    assert!(!stdout.contains("cmap: different") && !stdout.contains("name: different"), "{stdout}");

    let (code, stdout, _) = cli(&["diff", n, w, "--json"]);
    assert_eq!(code, 1);
    let r: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(r["identical"], false);
    let differing: Vec<&str> = r["differing"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(differing.contains(&"glyf") && !differing.contains(&"cmap"), "{differing:?}");
    assert_eq!(r["tables"]["cmap"]["status"], "same");

    // -t restricts the comparison: the tables that are the same give status 0, -q prints nothing.
    assert_eq!(cli(&["diff", n, w, "-t", "cmap"]).0, 0);
    let (code, stdout, _) = cli(&["diff", n, w, "-q"]);
    assert_eq!((code, stdout.as_str()), (1, ""));

    assert_eq!(cli(&["diff", n]).0, 2);
    assert_eq!(cli(&["diff", n, w, "-t", "head", "-x", "name"]).0, 2);
    assert_eq!(cli(&["diff", n, dir.join("missing.ttf").to_str().unwrap()]).0, 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn glyphs_list_rename_and_reorder_keep_the_font_consistent() {
    let dir = temp("glyphs");
    let font = dir.join("Font.ttf");
    export(&font, 450.0);
    let font_s = font.to_str().unwrap();

    let (code, stdout, stderr) = cli(&["glyphs", "list", font_s, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let listed: Value = serde_json::from_str(stdout.trim()).unwrap();
    let names: Vec<&str> = listed["glyphs"].as_array().unwrap().iter().filter_map(|g| g["name"].as_str()).collect();
    assert_eq!(names[0], ".notdef");
    let gid_a = names.iter().position(|n| *n == "A").unwrap();
    let (code, stdout, _) = cli(&["glyphs", "list", font_s, "--one-per-line"]);
    assert_eq!(code, 0);
    assert!(stdout.starts_with("--- names[glyphId]=<name>\n[0]=<.notdef>\n"), "{stdout}");
    assert!(stdout.contains(&format!("[{gid_a}]=<A>\n")), "{stdout}");
    let (code, stdout, _) = cli(&["glyphs", "list", font_s, "--columns", "gid,name,unicodes", "--glyphs", "A"]);
    assert_eq!(code, 0);
    assert!(stdout.contains(&format!("glyph[{gid_a}] {{A,U+0041}}")), "{stdout}");

    // Renaming changes the post names; the glyph keeps its index, its code point and its outline.
    let renamed = dir.join("Renamed.ttf");
    let (code, stdout, stderr) = cli(&["glyphs", "rename", font_s, "A=Alpha", "-o", renamed.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let r: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(r["renamed"], json!([{"from": "A", "to": "Alpha"}]));
    let (_, stdout, _) = cli(&["glyphs", "list", renamed.to_str().unwrap(), "--one-per-line"]);
    assert!(stdout.contains(&format!("[{gid_a}]=<Alpha>")) && !stdout.contains("=<A>"), "{stdout}");
    assert_eq!(table(&renamed, b"cmap"), table(&font, b"cmap"), "cmap maps to glyph indexes, which did not move");
    assert_eq!(glyph(&renamed, "Alpha"), glyph(&font, "A"));
    assert_eq!(glyph(&renamed, "Alpha")["unicodes"], json!([65]));

    // Two glyphs may not share a name: nothing is written.
    let clash = dir.join("Clash.ttf");
    let (code, _, _) = cli(&["glyphs", "rename", font_s, "A=B", "-o", clash.to_str().unwrap()]);
    assert_ne!(code, 0);
    assert!(!clash.exists());
    assert_eq!(cli(&["glyphs", "rename", font_s, "AB"]).0, 2, "a pair needs OLD=NEW");

    // Reordering puts the named glyphs after .notdef, and the code points follow their glyphs.
    let reordered = dir.join("Reordered.ttf");
    let (code, _, stderr) = cli(&["glyphs", "reorder", font_s, "B", "A", "-o", reordered.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let (_, stdout, _) = cli(&["glyphs", "list", reordered.to_str().unwrap(), "--one-per-line"]);
    assert!(stdout.starts_with("--- names[glyphId]=<name>\n[0]=<.notdef>\n[1]=<B>\n[2]=<A>\n"), "{stdout}");
    assert_eq!(glyph(&reordered, "A")["unicodes"], json!([65]));
    assert_eq!(glyph(&reordered, "A")["shapes"], glyph(&font, "A")["shapes"]);

    assert_eq!(cli(&["glyphs"]).0, 2);
    assert_eq!(cli(&["glyphs", "frobnicate", font_s]).0, 2);
    assert_eq!(cli(&["glyphs", "list", dir.join("missing.ttf").to_str().unwrap()]).0, 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn metrics_prints_a_json_line_per_font_and_never_writes_over_one() {
    let dir = temp("metrics-lines");
    let font = dir.join("Font.ttf");
    export(&font, 450.0);
    let font_s = font.to_str().unwrap();
    let before = std::fs::read(&font).unwrap();
    let missing = dir.join("missing.ttf");
    let missing_s = missing.to_str().unwrap();

    let (code, stdout, stderr) = cli(&["metrics", font_s, missing_s, "--json", "--glyphs", "A"]);
    assert_eq!(code, 5, "{stderr}");
    let lines: Vec<Value> = stdout.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.iter().map(|l| l["input"].as_str().unwrap()).collect::<Vec<_>>(), [font_s, missing_s]);
    assert_eq!(lines[1]["ok"], false);
    let (_, stdout, _) = cli(&["metrics", font_s, "--format", "json", "--glyphs", "A"]);
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap()["input"], font_s);

    for refused in [&["-o", font_s][..], &["--format", "xml"], &["--precision", "exact"], &["--font-only"]] {
        assert_eq!(cli(&[&["metrics", font_s][..], refused].concat()).0, 2, "{refused:?}");
    }
    assert_eq!(std::fs::read(&font).unwrap(), before);
    let (code, stdout, _) = cli(&["metrics", font_s, "--glyphs", "A", "-o", "-"]);
    assert_eq!(code, 0);
    assert!(stdout.contains('A'), "-o - prints the report: {stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}
