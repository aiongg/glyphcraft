//! `glyphcraft-cli check` and its three shortcuts, run as a user runs them: exit statuses
//! (`audit.exitStatus`), the reference tools' option names, and the ignore list.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

/// The nodes of an axis-aligned rectangle, for `path.addPath`.
fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!([{"x": x0, "y": y0}, {"x": x1, "y": y0}, {"x": x1, "y": y1}, {"x": x0, "y": y1}])
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-check-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A source with overlapping squares in A and a tiny square in B, saved in `dir`, and its
/// static export.
fn fixtures(dir: &std::path::Path) -> (String, String) {
    let mut s = Session::with_document();
    for (glyph, nodes) in [("A", rect(0.0, 0.0, 100.0, 100.0)), ("A", rect(50.0, 50.0, 150.0, 150.0)), ("B", rect(0.0, 0.0, 3.0, 3.0))] {
        s.execute("path.addPath", &json!({"glyph": glyph, "nodes": nodes})).unwrap();
    }
    let source = dir.join("Test.glyphcraft");
    s.execute("file.saveAs", &json!({"path": source})).unwrap();
    let ttf = dir.join("Test.ttf");
    s.execute("file.exportStatic", &json!({"destination": ttf, "timestamp": 0})).unwrap();
    (source.to_string_lossy().into_owned(), ttf.to_string_lossy().into_owned())
}

#[test]
fn check_exit_statuses_follow_the_fail_on_severity() {
    let dir = scratch("exit");
    let (source, ttf) = fixtures(&dir);
    let overlap = ["--check", "check.outlines.overlap"];

    // The overlap is a warning: status 0 at the default --fail-on fail, 1 at warn.
    let (code, stdout, stderr) = cli(&[&["check", source.as_str()][..], &overlap].concat());
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.lines().any(|l| l.starts_with("WARN check.outlines.overlap [f0] A")), "{stdout}");
    assert!(stdout.trim_end().ends_with("errors"), "a summary line ends the text: {stdout}");
    let (code, _, _) = cli(&[&["check", source.as_str(), "--fail-on", "warn"][..], &overlap].concat());
    assert_eq!(code, 1);
    let (code, stdout, _) = cli(&[&["check", source.as_str(), "--fail-on", "warn", "--min-severity", "fail", "--json"][..], &overlap].concat());
    assert_eq!(code, 1, "hidden results still count toward the status");
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    assert!(doc["results"].as_array().unwrap().is_empty());
    let (code, stdout, _) = cli(&[&["check", source.as_str(), "--fail-on", "warn", "-q"][..], &overlap].concat());
    assert_eq!((code, stdout.as_str()), (1, ""), "--quiet prints nothing");

    // A compiled font and a family of two.
    let (code, stdout, stderr) = cli(&["check", ttf.as_str(), "--json", "--profile", "opentype"]);
    assert!(code == 0 || code == 1, "{stderr}");
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(doc["target"]["kind"], "binary");
    let (_, stdout, _) = cli(&["check", ttf.as_str(), ttf.as_str(), "--json", "--group", "family"]);
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(doc["target"]["kind"], "family");

    // Usage errors are 2, unreadable inputs 3.
    assert_eq!(cli(&["check", source.as_str(), "--profile", "nope"]).0, 2);
    assert_eq!(cli(&["check", source.as_str(), "--fail-on", "loud"]).0, 2);
    assert_eq!(cli(&["check", dir.join("missing.ttf").to_str().unwrap()]).0, 3);
    let junk = dir.join("junk.ttf");
    std::fs::write(&junk, b"not a font at all").unwrap();
    assert_eq!(cli(&["check", junk.to_str().unwrap()]).0, 3);

    // Ignored results never count.
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": source})).unwrap();
    s.execute("audit.ignoreIssue", &json!({"check": "check.outlines.overlap", "glyph": "A"})).unwrap();
    s.execute("file.save", &json!({})).unwrap();
    let (code, stdout, _) = cli(&[&["check", source.as_str(), "--fail-on", "warn"][..], &overlap].concat());
    assert_eq!(code, 0, "{stdout}");
    assert!(stdout.contains("1 ignored"), "{stdout}");
    let (_, stdout, _) = cli(&[&["check", source.as_str(), "--include-ignored"][..], &overlap].concat());
    assert!(stdout.contains("(ignored)"), "{stdout}");

    let (code, stdout, _) = cli(&["check", "--list", "--group", "outlines"]);
    assert_eq!(code, 0);
    assert!(stdout.lines().all(|l| l.starts_with("check.outlines.")));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_shortcuts_take_the_reference_option_names() {
    let dir = scratch("shortcuts");
    let (source, ttf) = fixtures(&dir);

    // check outlines: --no-overlap-checks, --min-area, -g, --glyph-list, -e with -o.
    let (code, stdout, stderr) = cli(&["check", "outlines", source.as_str(), "--json", "--fail-on", "info"]);
    assert_eq!(code, 1, "{stderr}");
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    let checks: Vec<&str> = doc["results"].as_array().unwrap().iter().filter_map(|r| r["check"].as_str()).collect();
    assert!(checks.contains(&"check.outlines.overlap") && checks.contains(&"check.outlines.tinyContour"), "{checks:?}");
    let (_, stdout, _) = cli(&["check", "outlines", source.as_str(), "--json", "--no-overlap-checks", "--min-area", "4", "-g", "B"]);
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    assert!(doc["results"].as_array().unwrap().iter().all(|r| r["check"] != "check.outlines.overlap"));
    assert_eq!(doc["config"]["check.outlines.tinyContour"]["minArea"], 4.0);
    let (_, stdout, _) = cli(&["check", "outlines", source.as_str(), "--json", "--glyph-list", "A", "--no-basic-checks"]);
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    assert!(doc["results"].as_array().unwrap().iter().all(|r| r["location"]["glyph"] == "A"));
    let fixed = dir.join("Fixed.glyphcraft");
    let (code, _, stderr) = cli(&["check", "outlines", source.as_str(), "-e", "-g", "A", "-o", fixed.to_str().unwrap(), "-q"]);
    assert!(code == 0 || code == 1, "{stderr}");
    let (code, stdout, _) = cli(&["check", "outlines", fixed.to_str().unwrap(), "-g", "A", "--fail-on", "info"]);
    assert_eq!(code, 0, "the fixed copy has no overlap left: {stdout}");

    // check family: --single, --family, --no-hints, -d.
    let (code, stdout, stderr) = cli(&["check", "family", ttf.as_str(), ttf.as_str(), "--family", "3", "--single", "5", "--no-hints", "--json"]);
    assert!(code == 0 || code == 1, "{stderr}");
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(doc["target"]["fonts"].as_array().unwrap().len(), 2);
    assert_eq!(cli(&["check", "family", "-d", dir.to_str().unwrap(), "--single", "99"]).0, 2);

    // check interpolation: --tolerance as a percentage, --kinkiness, --show-all, --name.
    let (code, stdout, stderr) = cli(&["check", "interpolation", source.as_str(), "--tolerance", "90", "--kinkiness", "0.4", "--show-all", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    assert!(doc["glyphsWithoutProblems"].as_array().is_some());
    assert_eq!(cli(&["check", "interpolation"]).0, 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A repeated --check runs every check it names, and `check family -l FILE` writes what it would
/// print to FILE instead of standard output.
#[test]
fn repeated_checks_add_up_and_family_logs_to_a_file() {
    let dir = scratch("repeat-log");
    let (source, ttf) = fixtures(&dir);
    let (_, stdout, stderr) = cli(&[
        "check",
        source.as_str(),
        "--json",
        "--profile",
        "strict",
        "--check",
        "check.outlines.overlap",
        "--check",
        "check.outlines.tinyContour",
    ]);
    let doc: Value = serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("{e}: {stderr}"));
    let ran: Vec<&str> = doc["checks"].as_array().unwrap().iter().filter_map(|c| c["id"].as_str()).collect();
    assert!(ran.contains(&"check.outlines.overlap") && ran.contains(&"check.outlines.tinyContour"), "{ran:?}");

    let log = dir.join("family.log");
    let (code, stdout, stderr) = cli(&["check", "family", ttf.as_str(), "--family", "3", "--single", "5", "-l", log.to_str().unwrap()]);
    assert!(code == 0 || code == 1, "{stderr}");
    assert!(stdout.is_empty(), "-l keeps standard output empty: {stdout}");
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.trim_end().ends_with("errors"), "the log ends with the summary line: {text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `check family -l FILE` writes what it printed before a later step failed: here the metrics
/// report, then a test number past the last one, which the family audit refuses.
#[test]
fn family_log_keeps_the_text_printed_before_a_failure() {
    let dir = scratch("log-failure");
    let (_, ttf) = fixtures(&dir);
    let log = dir.join("family.log");
    let (code, stdout, stderr) = cli(&["check", "family", ttf.as_str(), "--metrics", "--single", "99", "-l", log.to_str().unwrap()]);
    assert!(code != 0 && code != 1, "the run fails: {code} {stderr}");
    assert!(stdout.is_empty(), "-l keeps standard output empty: {stdout}");
    let text = std::fs::read_to_string(&log).unwrap_or_else(|e| panic!("no log ({e}): {stderr}"));
    let report: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    assert!(report.get("families").is_some(), "the log holds the metrics report: {text}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_outlines_takes_decimal_contour_order_keep_original_and_clear_cache() {
    let dir = scratch("outlines-options");
    let (source, _) = fixtures(&dir);
    let fixed = dir.join("fixed.glyphcraft");
    let fixed_s = fixed.to_string_lossy().into_owned();
    // Each option is accepted next to --fix; a value the engine does not know is a usage error.
    let (code, _, stderr) =
        cli(&["check", "outlines", &source, "--fix", "--decimal", "--no-keep-contour-order", "--keep-original", "none", "-o", &fixed_s]);
    assert_eq!(code, 0, "{stderr}");
    assert!(fixed.exists());
    assert_eq!(cli(&["check", "outlines", &source, "--keep-original", "elsewhere"]).0, 2);
    let (code, stdout, stderr) = cli(&["check", "outlines", &source, "--clear-cache"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(!stdout.contains("check.outlines"), "--clear-cache runs no audit: {stdout}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_family_compares_the_expected_url_and_vendor() {
    let dir = scratch("family-expect");
    let (_, ttf) = fixtures(&dir);
    let (code, stdout, stderr) =
        cli(&["check", "family", &ttf, "--single", "6", "--expect-vendor", "WXYZ", "--expect-url", "https://example.org", "--json"]);
    assert!(code == 0 || code == 1, "{stderr}");
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    let codes: Vec<&str> = doc["results"].as_array().unwrap().iter().filter_map(|r| r["code"].as_str()).collect();
    assert!(codes.contains(&"vendor-id-mismatch"), "{codes:?}");
    assert_eq!(cli(&["check", "family", &ttf, "--expect-vendor", "TOOLONG"]).0, 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A UFO with clean squares in C and D and overlapping squares in A, saved in `dir`.
fn ufo_fixture(dir: &std::path::Path) -> String {
    let mut s = Session::with_document();
    for (glyph, nodes) in [
        ("A", rect(0.0, 0.0, 100.0, 100.0)),
        ("A", rect(50.0, 50.0, 150.0, 150.0)),
        ("C", rect(0.0, 0.0, 100.0, 100.0)),
        ("D", rect(10.0, 10.0, 200.0, 300.0)),
    ] {
        s.execute("path.addPath", &json!({"glyph": glyph, "nodes": nodes})).unwrap();
    }
    let ufo = dir.join("Test.ufo");
    s.execute("file.saveAs", &json!({"path": ufo})).unwrap();
    ufo.to_string_lossy().into_owned()
}

/// `check outlines` keeps the hashes of the UFO glyphs it examined, leaves unchanged glyphs out of
/// later runs unless `--all`, examines an edited glyph again, keeps reporting a glyph it did not
/// repair, and `--clear-cache` deletes the file.
#[test]
fn check_outlines_skips_unchanged_ufo_glyphs() {
    let dir = scratch("hash-map");
    let ufo = ufo_fixture(&dir);
    let map = std::path::Path::new(&ufo).join("data").join("com.adobe.type.processedHashMap");
    let run = |extra: &[&str]| cli(&[&["check", "outlines", ufo.as_str(), "-g", "C,D"][..], extra].concat());

    let (code, _, stderr) = run(&[]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("2 glyphs examined, 0 unchanged"), "{stderr}");
    let text = std::fs::read_to_string(&map).unwrap();
    assert!(text.contains("'hashMapVersion': (1, 0),") && text.contains("'C': [") && text.contains("'D': ["), "{text}");

    let (code, _, stderr) = run(&[]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("0 glyphs examined, 2 unchanged"), "an unchanged UFO is not examined again: {stderr}");
    let (_, _, stderr) = run(&["--all"]);
    assert!(stderr.contains("2 glyphs examined, 0 unchanged"), "--all examines every glyph: {stderr}");

    let mut s = Session::new();
    s.execute("file.open", &json!({"path": ufo})).unwrap();
    s.execute("path.addPath", &json!({"glyph": "C", "nodes": rect(300.0, 0.0, 400.0, 100.0)})).unwrap();
    s.execute("file.save", &json!({})).unwrap();
    assert!(map.exists(), "saving the UFO keeps its hash map");
    let (_, _, stderr) = run(&[]);
    assert!(stderr.contains("1 glyphs examined, 1 unchanged"), "only the edited glyph is examined again: {stderr}");

    // Other limits than the default ones examine every glyph and leave the hashes alone.
    let kept = std::fs::read_to_string(&map).unwrap();
    let (code, stdout, stderr) = run(&["--min-area", "20000", "--fail-on", "info", "--format", "json"]);
    assert_eq!(code, 1, "the unchanged square of C is tiny now: {stdout} {stderr}");
    assert_eq!(std::fs::read_to_string(&map).unwrap(), kept);

    // A glyph with a finding is reported by every run.
    for _ in 0..2 {
        let (code, _, stderr) = cli(&["check", "outlines", ufo.as_str(), "-g", "A", "--fail-on", "info"]);
        assert_eq!(code, 1, "{stderr}");
        assert!(stderr.contains("1 glyphs examined, 0 unchanged"), "{stderr}");
    }

    let (code, _, stderr) = cli(&["check", "outlines", ufo.as_str(), "--clear-cache"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(!map.exists());
    let (_, _, stderr) = run(&[]);
    assert!(stderr.contains("2 glyphs examined, 0 unchanged"), "{stderr}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The overlapping fixtures as a static CFF font that keeps its overlaps.
fn overlapping_otf(dir: &std::path::Path, source: &str) -> String {
    let otf = dir.join("Test.otf");
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": source})).unwrap();
    s.execute("file.exportStatic", &json!({"destination": otf, "outlines": "cff", "removeOverlap": false, "timestamp": 0})).unwrap();
    otf.to_string_lossy().into_owned()
}

#[test]
fn check_outlines_repairs_a_font_file_to_a_new_file() {
    let dir = scratch("fix-otf");
    let (source, _) = fixtures(&dir);
    let otf = overlapping_otf(&dir, &source);
    let input = std::fs::read(&otf).unwrap();
    let out = dir.join("Out.otf");
    let out_s = out.to_string_lossy().into_owned();
    let overlapped = ["check", "outlines", otf.as_str(), "-g", "A", "--fail-on", "warn"];
    assert_eq!(cli(&overlapped).0, 1, "the export kept the overlap");

    // Nowhere to write: a usage error, and the input stays.
    let (code, _, stderr) = cli(&[&overlapped[..], &["--fix"]].concat());
    assert_eq!(code, 2, "{stderr}");

    let (code, stdout, stderr) = cli(&[&overlapped[..], &["--fix", "-o", out_s.as_str(), "--dry-run"]].concat());
    assert!(stdout.contains("PLAN outlines A"), "{code} {stdout} {stderr}");
    assert!(!out.exists(), "a dry run writes nothing");

    let (code, stdout, stderr) = cli(&[&overlapped[..], &["--fix", "-o", out_s.as_str()]].concat());
    assert_eq!(code, 0, "the status describes the repaired font: {stdout} {stderr}");
    assert_eq!(std::fs::read(&otf).unwrap(), input, "the input is not changed");
    assert_eq!(cli(&["check", "outlines", out_s.as_str(), "-g", "A", "--fail-on", "warn"]).0, 0);

    // Nothing to repair: the output is a copy, for the script that reads it next; a dry run and --in-place write nothing.
    let again = dir.join("Again.otf");
    let again_s = again.to_string_lossy().into_owned();
    let clean = ["check", "outlines", out_s.as_str(), "-g", "A", "--fail-on", "warn", "--fix"];
    let (code, stdout, stderr) = cli(&[&clean[..], &["-o", again_s.as_str(), "--dry-run"]].concat());
    assert!(code == 0 && !again.exists(), "{stdout} {stderr}");
    let (code, stdout, stderr) = cli(&[&clean[..], &["-o", again_s.as_str()]].concat());
    assert_eq!(code, 0, "{stdout} {stderr}");
    assert_eq!(std::fs::read(&again).unwrap(), std::fs::read(&out).unwrap());
    let (code, stdout, stderr) = cli(&[&clean[..], &["--in-place"]].concat());
    assert!(code == 0 && !format!("{stdout}{stderr}").contains("wrote"), "{stdout} {stderr}");

    // An empty glyph has no repair: it is still reported, and the output is a copy too.
    let none = dir.join("None.otf");
    let (code, stdout, stderr) = cli(&["check", "outlines", otf.as_str(), "-g", "C", "--fail-on", "info", "--fix", "-o", none.to_str().unwrap()]);
    assert_eq!(code, 1, "{stdout} {stderr}");
    assert_eq!(std::fs::read(&none).unwrap(), input);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_fix_takes_font_files_and_judges_what_is_left() {
    let dir = scratch("fix-files");
    let (source, _) = fixtures(&dir);
    let otf = overlapping_otf(&dir, &source);
    let input = std::fs::read(&otf).unwrap();
    let overlap = ["--check", "check.outlines.overlap", "--fail-on", "warn", "--fix-unsafe"];

    let out = dir.join("Fixed.otf");
    let out_s = out.to_string_lossy().into_owned();
    let (code, _, stderr) = cli(&[&["check", otf.as_str()][..], &overlap, &["-o", out_s.as_str()]].concat());
    assert_eq!(code, 0, "{stderr}");
    assert!(out.exists());
    assert_eq!(std::fs::read(&otf).unwrap(), input);

    // A source is judged after its repair too.
    let fixed = dir.join("Fixed.glyphcraft");
    let (code, stdout, stderr) = cli(&[&["check", source.as_str()][..], &overlap, &["-o", fixed.to_str().unwrap()]].concat());
    assert_eq!(code, 0, "{stdout} {stderr}");

    // Options that only suit font files, and a mix of the two kinds.
    assert_eq!(cli(&["check", source.as_str(), "--fix", "--output-dir", dir.to_str().unwrap()]).0, 2);
    assert_eq!(cli(&["check", source.as_str(), otf.as_str(), "--fix"]).0, 2);
    assert_eq!(cli(&["check", otf.as_str(), "--in-place"]).0, 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn set_gives_project_values() {
    let dir = scratch("values");
    let (_, ttf) = fixtures(&dir);
    let fs_type = ["check", ttf.as_str(), "--profile", "strict", "--check", "check.tables.fsType", "--fail-on", "warn"];
    let (code, stdout, stderr) = cli(&fs_type);
    assert_eq!(code, 0, "skipped while the value is unset: {stdout} {stderr}");
    // 2 is "restricted licence", which no export of ours sets.
    let (code, stdout, stderr) = cli(&[&fs_type[..], &["--set", "fsType=2"]].concat());
    assert_eq!(code, 1, "{stdout} {stderr}");
    assert!(stdout.contains("check.tables.fsType"), "{stdout}");
    assert_eq!(cli(&[&fs_type[..], &["--set", "noSuchValue=1"]].concat()).0, 2);
    assert_eq!(cli(&[&fs_type[..], &["--set", "allowedTables=cmap,glyf"]].concat()).0, 0);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A single-master UFO in `dir` whose `A` is `nodes` (none: the font has no `A`).
fn master_ufo(dir: &std::path::Path, name: &str, upm: u32, nodes: Option<Value>) -> String {
    let mut s = Session::with_document();
    if upm != 1000 {
        s.execute("font.info.set", &json!({"values": {"unitsPerEm": upm}})).unwrap();
    }
    match nodes {
        Some(nodes) => {
            s.execute("path.addPath", &json!({"glyph": "A", "nodes": nodes})).unwrap();
        }
        None => {
            s.execute("glyph.removeGlyph", &json!({"glyphs": ["A"]})).unwrap();
        }
    }
    let path = dir.join(format!("{name}.ufo"));
    s.execute("file.saveAs", &json!({"path": path})).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn check_interpolation_takes_master_files_in_order() {
    let dir = scratch("masters");
    let square = |w: f64| rect(0.0, 0.0, w, 100.0);
    // The middle master runs its contour the other way.
    let backwards = json!([{"x": 0.0, "y": 0.0}, {"x": 0.0, "y": 100.0}, {"x": 150.0, "y": 100.0}, {"x": 150.0, "y": 0.0}]);
    let light = master_ufo(&dir, "Light", 1000, Some(square(100.0)));
    let middle = master_ufo(&dir, "Middle", 1000, Some(backwards));
    let bold = master_ufo(&dir, "Bold", 1000, Some(square(200.0)));
    let (_, stdout, stderr) = cli(&["check", "interpolation", &light, &middle, &bold, "--glyphs", "A", "--json"]);
    let doc: Value = serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("{e}: {stderr}"));
    let results = doc["results"].as_array().unwrap();
    assert!(results.iter().any(|r| r.to_string().contains("Middle")), "{doc}");
    assert_eq!(
        doc["masterGraph"],
        json!([{"master": "Middle", "comparedWith": "Light"}, {"master": "Bold", "comparedWith": "Middle"}]),
        "neighbours in the order given"
    );

    // The tree alone: as text, as JSON and into a file. The files have an order and no locations.
    let (code, stdout, stderr) = cli(&["check", "interpolation", &light, &middle, &bold, "--show-graph"]);
    assert_eq!((code, stdout.as_str()), (0, "Light\n└── Middle\n    └── Bold\n"), "{stderr}");
    let tree = dir.join("tree.txt");
    let (code, stdout, _) = cli(&["check", "interpolation", &light, &middle, &bold, "--show-graph", "--json", "-o", tree.to_str().unwrap()]);
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(code, 0);
    assert_eq!(doc["masterGraph"][0], json!({"master": "Light", "name": "Light", "comparedWith": null}));
    assert_eq!(std::fs::read_to_string(&tree).unwrap(), "Light\n└── Middle\n    └── Bold\n");
    for refused in [["--glyphs", "A"], ["--tolerance", "0.5"], ["--format", "html"], ["--pdf", "x.pdf"], ["-o", light.as_str()]] {
        let (code, _, stderr) = cli(&["check", "interpolation", &light, &middle, "--show-graph", refused[0], refused[1]]);
        assert_eq!(code, 2, "{refused:?}: {stderr}");
    }
    // Standard error is no terminal here, so nothing is drawn.
    let (_, _, stderr) = cli(&["check", "interpolation", &light, &bold, "--glyphs", "A", "--progress"]);
    assert!(!stderr.contains("[#") && !stderr.contains("[-"), "{stderr}");

    // A glyph two masters have and a third lacks, and two masters restricted by name.
    let without = master_ufo(&dir, "Sparse", 1000, None);
    let (_, stdout, _) = cli(&["check", "interpolation", &light, &middle, &without, "--json"]);
    assert!(stdout.contains("check.variations.glyphMissingInMaster"), "{stdout}");
    let (_, stdout, _) =
        cli(&["check", "interpolation", &light, &middle, &bold, "--glyphs", "A", "--master", "Light", "--master", "Middle", "--json"]);
    let doc: Value = serde_json::from_str(&stdout).unwrap();
    let results = doc["results"].as_array().unwrap();
    assert!(!results.is_empty() && results.iter().all(|r| !r.to_string().contains("Bold")), "{stdout}");

    let other = master_ufo(&dir, "Other", 2048, Some(square(100.0)));
    let (code, _, stderr) = cli(&["check", "interpolation", &light, &other]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("units per em"), "{stderr}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_interpolation_takes_compiled_masters() {
    let dir = scratch("compiled-masters");
    let mut fonts = Vec::new();
    for (name, nodes) in
        [("Thin", rect(0.0, 0.0, 50.0, 100.0)), ("Black", json!([{"x": 0.0, "y": 0.0}, {"x": 200.0, "y": 0.0}, {"x": 200.0, "y": 100.0}]))]
    {
        let source = master_ufo(&dir, name, 1000, Some(nodes));
        let ttf = dir.join(format!("{name}.ttf"));
        let mut s = Session::new();
        s.execute("file.open", &json!({"path": source})).unwrap();
        s.execute("file.exportStatic", &json!({"destination": ttf, "timestamp": 0})).unwrap();
        fonts.push(ttf.to_string_lossy().into_owned());
    }
    // A report is never written over a master.
    let before = std::fs::read(&fonts[0]).unwrap();
    for option in ["-o", "--pdf", "--html"] {
        let (code, stdout, stderr) = cli(&["check", "interpolation", &fonts[0], &fonts[1], "--glyphs", "A", option, &fonts[0]]);
        assert!(code == 2 || code == 4, "{option}: {code} {stdout} {stderr}");
        assert_eq!(std::fs::read(&fonts[0]).unwrap(), before, "{option}");
    }
    let (_, stdout, stderr) = cli(&["check", "interpolation", &fonts[0], &fonts[1], "--glyphs", "A", "--json"]);
    let doc: Value = serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("{e}: {stderr}"));
    assert!(doc["results"].as_array().unwrap().iter().any(|r| r["check"] == "check.variations.nodeCount"), "{stdout}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn to_quadratic_converts_master_ufos_together() {
    let dir = scratch("quadratic-masters");
    // One cubic quarter round, wider in the second master.
    let round = |w: f64| {
        json!([{"x": 0.0, "y": 0.0}, {"x": w, "y": 0.0}, {"x": w, "y": 55.0, "type": "offcurve"}, {"x": w * 0.55, "y": 100.0, "type": "offcurve"},
            {"x": 0.0, "y": 100.0, "type": "curve"}])
    };
    let a = master_ufo(&dir, "A-Light", 1000, Some(round(100.0)));
    let b = master_ufo(&dir, "A-Bold", 1000, Some(round(900.0)));
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let (code, _, stderr) = cli(&["outlines", "to-quadratic", "--interpolatable", &a, &b, "--output-dir", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let outlines = |name: &str| {
        let mut s = Session::new();
        s.execute("file.open", &json!({"path": out.join(name)})).unwrap();
        let font = s.font().unwrap().clone();
        let shapes = &font.glyph("A").unwrap().layers[0].shapes;
        shapes
            .iter()
            .filter_map(|shape| match shape {
                glyphcraft_engine::model::Shape::Path(p) => Some((
                    p.nodes.len(),
                    p.nodes.iter().map(|n| n.x).fold(0.0, f64::max),
                    p.nodes.iter().any(|n| n.kind == glyphcraft_engine::model::NodeKind::QCurve),
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (light, bold) = (outlines("A-Light.quadratic.ufo"), outlines("A-Bold.quadratic.ufo"));
    assert_eq!(light.len(), 1);
    assert_eq!(light[0].0, bold[0].0, "the same number of points");
    assert!(light[0].2 && bold[0].2, "the cubic became quadratics: {light:?} {bold:?}");
    assert_eq!((light[0].1, bold[0].1), (100.0, 900.0), "each file keeps its own outline");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_outlines_judges_its_options_and_each_input() {
    let dir = scratch("outline-lines");
    let ufo = ufo_fixture(&dir);
    let fixed = dir.join("Fixed.ufo");
    let missing = dir.join("missing.ufo").to_string_lossy().into_owned();
    let run = |more: &[&str]| cli(&[&["check", "outlines", ufo.as_str(), "-g", "A,C"][..], more].concat());

    for refused in [&["-o", fixed.to_str().unwrap()][..], &["--in-place"], &["--write-layer", "processed"]] {
        assert_eq!(run(refused).0, 2, "{refused:?} does nothing without --fix");
    }
    assert!(!fixed.exists());

    // An input with findings and one that cannot be read: some inputs failed.
    let (code, stdout, stderr) = run(&["--fail-on", "info", "--json", missing.as_str()]);
    assert_eq!(code, 5, "{stderr}");
    let docs: Vec<Value> = serde_json::Deserializer::from_str(&stdout).into_iter::<Value>().map(Result::unwrap).collect();
    assert_eq!(
        docs.iter().map(|d| (d["input"].clone(), d["ok"].clone())).collect::<Vec<_>>(),
        [(json!(ufo), json!(true)), (json!(missing), json!(false))]
    );

    let hashes = std::path::Path::new(&ufo).join("data/com.adobe.type.processedHashMap");
    assert!(hashes.exists());
    assert_eq!(cli(&["check", "outlines", "--clear-cache", &ufo, "--dry-run"]).0, 0);
    assert!(hashes.exists(), "a dry run deletes nothing");
    assert_eq!(cli(&["check", "outlines", "--clear-cache"]).0, 2, "no UFO is named");

    // A report that cannot be written is not an input that cannot be read.
    let report = dir.join("no/such/folder/report.json");
    assert_eq!(run(&["--report", report.to_str().unwrap()]).0, 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn check_loads_modules_and_profiles_only_from_a_named_settings_folder() {
    let dir = scratch("setup");
    let (source, _) = fixtures(&dir);
    let settings = dir.join("settings");
    let folder = settings.to_str().unwrap();
    let save = r#"{"profile": "mine", "checks": ["check.outlines.overlap"]}"#;
    let (code, _, stderr) = cli(&["run", "--settings-dir", folder, "--cmd", "audit.profile.save", "--params", save]);
    assert_eq!(code, 0, "{stderr}");
    let modules = settings.join("Modules");
    std::fs::create_dir_all(&modules).unwrap();
    let output = json!({"findings": [{"name": "path", "severity": "warning", "message": "a path"}]}).to_string();
    let manifest = glyphcraft_plugins::wat::manifest("org.test.paths", "check", "{}");
    std::fs::write(modules.join("paths.wasm"), glyphcraft_plugins::fixtures::returning(&manifest, &output)).unwrap();

    let from_module = |stdout: &str| {
        let doc: Value = serde_json::from_str(stdout).unwrap();
        doc["results"].as_array().unwrap().iter().any(|r| r["check"].as_str().unwrap().starts_with("check.plugin.org.test.paths"))
    };
    // A module that was never turned on does not run, and the run records nothing about it.
    let (code, stdout, stderr) = cli(&["check", source.as_str(), "--json", "--settings-dir", folder]);
    assert!(code == 0 || code == 1, "{stderr}");
    assert!(!from_module(&stdout), "{stdout}");
    assert!(stderr.contains("org.test.paths"), "{stderr}");
    assert!(!modules.join(".switches.json").exists());

    std::fs::write(modules.join(".switches.json"), r#"{"version": 1, "modules": {"paths.wasm": true}}"#).unwrap();
    let (code, stdout, stderr) = cli(&["check", source.as_str(), "--json", "--settings-dir", folder]);
    assert!(code == 0 || code == 1, "{stderr}");
    assert!(from_module(&stdout), "{stdout}");
    let (_, stdout, _) = cli(&["check", source.as_str(), "--json"]);
    assert!(!from_module(&stdout), "{stdout}");

    let (code, _, stderr) = cli(&["check", source.as_str(), "--profile", "mine", "--settings-dir", folder]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(cli(&["check", source.as_str(), "--profile", "mine"]).0, 2);
    let missing = dir.join("nowhere");
    assert_eq!(cli(&["check", source.as_str(), "--settings-dir", missing.to_str().unwrap()]).0, 3);
    assert!(!missing.exists());
}
