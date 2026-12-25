//! `glyphcraft-cli autohint`, `stems` and `dehint`, run as a user runs them: where the hinted
//! source goes, what a compiled font allows, the reference's hinting options, the report files'
//! layout, and clearing a source's hints.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::model::PerAxis;
use std::path::{Path, PathBuf};
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).env("SOURCE_DATE_EPOCH", "0").output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-autohint-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A source whose `l` is a stem 80 units wide from 0 to 700, saved in `dir`, and its static
/// TrueType export.
fn fixtures(dir: &Path) -> (String, String) {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 100, "y": 0}, {"x": 180, "y": 0}, {"x": 180, "y": 700}, {"x": 100, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "l", "nodes": nodes})).unwrap();
    let source = dir.join("Src.glyphcraft");
    s.execute("file.saveAs", &json!({"path": source})).unwrap();
    let ttf = dir.join("Src.ttf");
    s.execute("file.exportStatic", &json!({"destination": ttf, "timestamp": 0})).unwrap();
    (source.to_string_lossy().into_owned(), ttf.to_string_lossy().into_owned())
}

fn stored_hints(path: &Path) -> usize {
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": path})).unwrap();
    let font = s.font().unwrap();
    font.glyph("l").unwrap().layers.iter().map(|l| l.info.hints.len()).sum()
}

#[test]
fn autohint_writes_a_hinted_copy_and_never_changes_the_input() {
    let dir = scratch("run");
    let (source, ttf) = fixtures(&dir);
    let before = std::fs::read(&source).unwrap();

    let (code, stdout, stderr) = cli(&["autohint", &source, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    let output = dir.join("Src.autohinted.glyphcraft");
    assert_eq!(line["output"], json!(output.to_string_lossy()));
    assert_eq!((&line["written"], &line["hinter"]), (&json!(true), &json!("postscript")));
    assert!(line["result"]["hinted"].as_array().unwrap().iter().any(|h| h["glyph"] == "l"), "{line}");
    assert_eq!(std::fs::read(&source).unwrap(), before, "the input is left as it was");
    assert!(stored_hints(&output) > 0, "the hints are stored in the output");

    // A second run would replace the first output: --no-clobber refuses and writes nothing.
    let (code, _, _) = cli(&["autohint", &source, "--no-clobber"]);
    assert_eq!(code, 4);

    // --report-only hints in memory and writes nothing.
    let elsewhere = dir.join("Other.glyphcraft");
    let (code, stdout, stderr) = cli(&["autohint", &source, "--report-only", "-o", &elsewhere.to_string_lossy()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.lines().any(|l| l.starts_with("l ")), "{stdout}");
    assert!(!elsewhere.exists());

    // A compiled TrueType font after a source would get the PostScript autohinter: it is refused.
    let (code, _, stderr) = cli(&["autohint", &source, &ttf, "--output-dir", &dir.join("mixed").to_string_lossy()]);
    assert_ne!(code, 0);
    assert!(stderr.contains("TrueType outlines"), "{stderr}");

    // Unknown glyphs in the selection are warnings, as in the reference tool.
    let (code, _, stderr) = cli(&["autohint", &source, "--report-only", "--glyphs", "l,nope"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("nope"), "{stderr}");
}

#[test]
fn stems_writes_report_files_in_the_reference_layout() {
    let dir = scratch("stems");
    let (source, _) = fixtures(&dir);
    let base = dir.join("report").to_string_lossy().into_owned();

    let (code, stdout, stderr) = cli(&["stems", &source, "-o", &base]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("report.vstm.txt"), "{stdout}");
    let text = std::fs::read_to_string(format!("{base}.vstm.txt")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], format!("Vertical Stem List for {base} on Thu Jan  1 00:00:00 1970"));
    assert_eq!(lines[1], "count    width    glyphs");
    assert!(lines.contains(&"    1       80    [l]"), "{text}");

    let (code, _, stderr) = cli(&["stems", &source, "--zones", "-o", &base]);
    assert_eq!(code, 0, "{stderr}");
    let top = std::fs::read_to_string(format!("{base}.top.txt")).unwrap();
    assert!(top.starts_with("Top Zone List for ") && top.contains("  700    [l"), "{top}");

    let (code, stdout, _) = cli(&["stems", &source, "-o", "-"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Vertical Stem List"), "{stdout}");
    let (code, _, _) = cli(&["stems", &source, "-o", &base, "--no-clobber"]);
    assert_eq!(code, 4, "the report files exist");
}

/// The `horizontal` count of `glyph`'s first entry under `hinted` in a JSON result line.
fn horizontal(line: &Value, glyph: &str) -> Option<u64> {
    line["result"]["hinted"].as_array().unwrap().iter().find(|h| h["glyph"] == glyph).and_then(|h| h["horizontal"].as_u64())
}

/// A UFO written as text, as otfautohint reads it: zones at the baseline and at 700, stems of
/// 80, and `l` and `o` each a stem from x 100 to 180, 0 to 700 high. The glyph files are laid out as a
/// save lays them out, so a save that changes no outline changes no byte.
fn ufo(dir: &Path) -> String {
    let font = dir.join("T.ufo");
    std::fs::create_dir_all(font.join("glyphs")).unwrap();
    let plist = |body: &str| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n{body}\n</plist>\n"
        )
    };
    let write = |name: &str, text: String| std::fs::write(font.join(name), text).unwrap();
    write("metainfo.plist", plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>"));
    write("layercontents.plist", plist("<array><array><string>public.default</string><string>glyphs</string></array></array>"));
    write(
        "fontinfo.plist",
        plist(
            "<dict><key>familyName</key><string>T</string><key>styleName</key><string>Regular</string>\
             <key>unitsPerEm</key><integer>1000</integer><key>ascender</key><integer>800</integer>\
             <key>descender</key><integer>-200</integer><key>xHeight</key><integer>500</integer>\
             <key>capHeight</key><integer>700</integer>\
             <key>postscriptBlueValues</key><array><integer>-10</integer><integer>0</integer><integer>700</integer><integer>710</integer></array>\
             <key>postscriptStemSnapH</key><array><integer>80</integer></array>\
             <key>postscriptStemSnapV</key><array><integer>80</integer></array></dict>",
        ),
    );
    write("glyphs/contents.plist", plist("<dict><key>l</key><string>l.glif</string><key>o</key><string>o.glif</string></dict>"));
    for name in ["l", "o"] {
        let points: String =
            [(100, 0), (180, 0), (180, 700), (100, 700)].iter().map(|(x, y)| format!("      <point x=\"{x}\" y=\"{y}\" type=\"line\"/>\n")).collect();
        write(
            &format!("glyphs/{name}.glif"),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"{name}\" format=\"2\">\n  <advance width=\"600\"/>\n  <outline>\n    <contour>\n{points}    </contour>\n  </outline>\n</glyph>\n"
            ),
        );
    }
    font.to_string_lossy().into_owned()
}

#[test]
fn autohint_hints_with_the_override_sets_beside_each_input() {
    let dir = scratch("fontinfo");
    let font = ufo(&dir);
    // A set for `o` alone: from then on the glyphs no set takes have no alignment zones, so
    // `l` loses the ghost hints at its bottom and top (otfautohint 5.0.1 on this UFO:
    // hstem 21 -21 and hstem 700 -20 without the file, hstem 0 700 with it; `o` keeps both).
    std::fs::write(
        dir.join("fontinfo"),
        "begin FDDict Tall\n  OrigEmSqUnits 1000\n  FontName Tall\n  BaselineOvershoot -10\n  BaselineYCoord 0\n  CapHeight 700\n  CapOvershoot 10\n  DominantV [80]\n  DominantH [80]\nend FDDict Tall\n\nbegin GlyphSet Tall\n  o\nend GlyphSet Tall\n",
    )
    .unwrap();

    let (code, stdout, stderr) = cli(&["autohint", &font, "--report-only", "--json", "--ignore-fontinfo"]);
    assert_eq!(code, 0, "{stderr}");
    let plain: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(horizontal(&plain, "l"), Some(2), "{plain}");

    let (code, stdout, stderr) = cli(&["autohint", &font, "--report-only", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let overridden: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(horizontal(&overridden, "o"), Some(2), "{overridden}");
    assert_ne!(horizontal(&overridden, "l"), Some(2), "{overridden}");

    // --fontinfo-file names the same sets from anywhere; text that cannot be read changes nothing.
    let moved = dir.join("sets.txt");
    std::fs::rename(dir.join("fontinfo"), &moved).unwrap();
    let (code, stdout, stderr) = cli(&["autohint", &font, "--report-only", "--json", "--fontinfo-file", &moved.to_string_lossy()]);
    assert_eq!(code, 0, "{stderr}");
    let named: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(horizontal(&named, "l"), horizontal(&overridden, "l"));
    std::fs::write(&moved, "begin GlyphSet Missing\n  o\nend GlyphSet Missing\n").unwrap();
    let (code, _, _) = cli(&["autohint", &font, "--fontinfo-file", &moved.to_string_lossy()]);
    assert_ne!(code, 0, "a glyph set without its FDDict is refused");
    assert!(!dir.join("T.autohinted.ufo").exists());
}

#[test]
fn autohint_takes_the_overlap_options_for_a_variable_cff2_font() {
    use glyphcraft_engine::model::Axis;
    let dir = scratch("cff2-overlap");
    let source = two_master_source(&dir);
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": source})).unwrap();
    s.edit("axis", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        for (master, wght) in std::sync::Arc::make_mut(&mut font.masters).iter_mut().zip([400.0, 700.0]) {
            master.location = PerAxis::as_read(vec![wght]);
        }
        // The other glyphs draw the same in both masters.
        for i in 0..font.glyphs.len() {
            if let Some(mut g) = font.glyphs.get_mut_at(i) {
                if g.name == "t" || g.name == "l" {
                    continue;
                }
                let shapes = g.layer("m01").map(|l| l.shapes.clone()).unwrap_or_default();
                if let Some(bold) = g.layer_mut("m02") {
                    bold.shapes = shapes;
                }
            }
        }
        Ok(())
    })
    .unwrap();
    let font = dir.join("VF.otf");
    s.execute("file.exportVariable", &json!({"outlines": "cff2", "destination": font, "timestamp": 0})).unwrap();
    let font = font.to_string_lossy().into_owned();
    let output = dir.join("Out.otf").to_string_lossy().into_owned();
    for options in [&[][..], &["--force-overlap"][..], &["--overlap-glyphs", "t"][..], &["--force-no-overlap"][..], &["--loose-overlap-mapping"][..]]
    {
        let mut args = vec!["autohint", font.as_str(), "-o", output.as_str(), "--json"];
        args.extend_from_slice(options);
        let (code, stdout, stderr) = cli(&args);
        assert_eq!(code, 0, "{options:?}: {stderr}");
        let line: Value = serde_json::from_str(stdout.trim()).unwrap();
        assert!(line["result"]["hinted"].as_array().unwrap().iter().any(|h| h["glyph"] == "t"), "{options:?}: {line}");
        assert!(Path::new(&output).exists(), "{options:?}");
        std::fs::remove_file(&output).unwrap();
    }
    let (code, _, stderr) = cli(&["autohint", &font, "-o", &output, "--force-overlap", "--loose-overlap-mapping"]);
    assert_eq!(code, 2, "one option of the overlap group: {stderr}");
    assert!(!Path::new(&output).exists());
}

#[test]
fn a_second_run_on_the_processed_layer_hints_nothing_unless_all() {
    let dir = scratch("write-layer");
    let font = ufo(&dir);
    let hinted = |more: &[&str]| {
        let mut args = vec!["autohint", font.as_str(), "--in-place", "--json", "--write-layer", "processed"];
        args.extend_from_slice(more);
        let (code, stdout, stderr) = cli(&args);
        assert_eq!(code, 0, "{stderr}");
        let line: Value = serde_json::from_str(stdout.trim()).unwrap();
        line["result"]["hinted"].as_array().unwrap().len()
    };
    let before = std::fs::read_to_string(Path::new(&font).join("glyphs/l.glif")).unwrap();
    assert_eq!(hinted(&[]), 2);
    assert_eq!(hinted(&[]), 0);
    assert_eq!(hinted(&["--all"]), 2);
    assert_eq!(std::fs::read_to_string(Path::new(&font).join("glyphs/l.glif")).unwrap(), before, "the default layer is as it was");
}

/// A source with two masters whose `t` is a cross of two overlapping bars and whose `l` is a
/// stem, saved in `dir`.
fn two_master_source(dir: &Path) -> String {
    use glyphcraft_engine::model::plist::openstep::parse_value;
    use glyphcraft_engine::model::{self as m, AlignmentZone, NodeKind, Param};
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let master = &mut std::sync::Arc::make_mut(&mut font.masters)[0];
        master.zones = vec![AlignmentZone { pos: 0.0, size: -10.0 }, AlignmentZone { pos: 700.0, size: 10.0 }];
        for key in ["postscriptStemSnapH", "postscriptStemSnapV"] {
            master.params.0.push(Param::new(key, parse_value("(80)").unwrap()));
        }
        let mut bold = font.default_master()?.clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        std::sync::Arc::make_mut(&mut font.masters).push(bold);
        for i in 0..font.glyphs.len() {
            if let Some(mut g) = font.glyphs.get_mut_at(i) {
                g.layers.push(m::Layer::new("m02", 600.0));
            }
        }
        let bar = |x0: f64, y0: f64, x1: f64, y1: f64| {
            let n = |x, y| m::Node::new(x, y, NodeKind::Line);
            m::Shape::Path(m::Path::new(true, vec![n(x0, y0), n(x1, y0), n(x1, y1), n(x0, y1)]))
        };
        for (layer, w) in [("m01", 80.0), ("m02", 120.0)] {
            font.glyph_mut("t")?.layer_mut(layer).unwrap().shapes = vec![bar(0.0, 300.0, 500.0, 300.0 + w), bar(210.0, 0.0, 210.0 + w, 700.0)];
            font.glyph_mut("l")?.layer_mut(layer).unwrap().shapes = vec![bar(100.0, 0.0, 100.0 + w, 700.0)];
        }
        Ok(())
    })
    .unwrap();
    let source = dir.join("Masters.glyphcraft");
    s.execute("file.saveAs", &json!({"path": source})).unwrap();
    source.to_string_lossy().into_owned()
}

#[test]
fn autohint_passes_the_overlap_and_master_options_through() {
    let dir = scratch("overlap");
    let source = two_master_source(&dir);
    let masters_of = |line: &Value, glyph: &str| -> usize {
        line["result"]["hinted"].as_array().unwrap().iter().filter(|h| h["glyph"] == glyph && h["vertical"].as_u64() > Some(0)).count()
    };
    for options in [
        &[][..],
        // --allow-changes is refused with --report-only (the reference refuses the pair).
        &["--force-overlap", "--keep-conflicts", "--decimal", "-w"][..],
        &["--overlap-glyphs", "t"][..],
        &["--force-no-overlap"][..],
        &["--loose-overlap-mapping"][..],
    ] {
        let mut args = vec!["autohint", source.as_str(), "--report-only", "--json"];
        args.extend_from_slice(options);
        let (code, stdout, stderr) = cli(&args);
        assert_eq!(code, 0, "{options:?}: {stderr}");
        assert!(!stderr.contains("could not be removed"), "{options:?}: {stderr}");
        let line: Value = serde_json::from_str(stdout.trim()).unwrap();
        assert_eq!(masters_of(&line, "t"), 2, "{options:?}: the cross is hinted in both masters: {line}");
        assert_eq!(masters_of(&line, "l"), 2, "{options:?}: {line}");
    }
    let (code, _, stderr) = cli(&["autohint", &source, "--overlap-glyphs", "t", "--loose-overlap-mapping"]);
    assert_eq!(code, 2, "one option of the overlap group: {stderr}");
}

#[test]
fn dehint_clears_the_stored_hints_of_a_source() {
    let dir = scratch("dehint");
    let (source, _) = fixtures(&dir);
    let (code, _, stderr) = cli(&["autohint", &source]);
    assert_eq!(code, 0, "{stderr}");
    let hinted = dir.join("Src.autohinted.glyphcraft");
    assert!(stored_hints(&hinted) > 0);
    let before = std::fs::read(&hinted).unwrap();

    let (code, stdout, stderr) = cli(&["dehint", &hinted.to_string_lossy(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    let output = dir.join("Src.autohinted.dehinted.glyphcraft");
    assert_eq!(line["result"]["output"], json!(output.to_string_lossy()));
    assert!(line["result"]["layersCleared"].as_u64() > Some(0), "{line}");
    assert_eq!(stored_hints(&output), 0, "the output has no hints");
    assert_eq!(std::fs::read(&hinted).unwrap(), before, "the input is left as it was");

    // Options for a compiled font's font-wide data are reported, not applied, on a source.
    let (code, _, stderr) = cli(&["dehint", &hinted.to_string_lossy(), "--keep-flex", "-o", &dir.join("Kept.glyphcraft").to_string_lossy()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.contains("compiled fonts"), "{stderr}");
    // A selection that leaves `l` out leaves its hints.
    let (code, _, stderr) =
        cli(&["dehint", &hinted.to_string_lossy(), "--exclude-glyphs", "l", "-o", &dir.join("Partial.glyphcraft").to_string_lossy()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stored_hints(&dir.join("Partial.glyphcraft")) > 0);
}

#[test]
fn autohint_hints_the_charstrings_of_a_compiled_cff_font() {
    let dir = scratch("otf");
    let mut s = Session::with_document();
    let nodes = json!([{"x": 100, "y": 0}, {"x": 180, "y": 0}, {"x": 180, "y": 700}, {"x": 100, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "l", "nodes": nodes})).unwrap();
    let otf = dir.join("Src.otf");
    s.execute("file.exportStatic", &json!({"destination": otf, "outlines": "cff", "autohint": false, "timestamp": 0})).unwrap();
    let before = std::fs::read(&otf).unwrap();
    let otf = otf.to_string_lossy().into_owned();

    let (code, stdout, stderr) = cli(&["autohint", &otf, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    let output = dir.join("Src.autohinted.otf");
    assert_eq!((&line["output"], &line["written"]), (&json!(output.to_string_lossy()), &json!(true)), "{line}");
    assert!(line["result"]["hinted"].as_array().unwrap().iter().any(|h| h["glyph"] == "l"), "{line}");
    assert_eq!(std::fs::read(&otf).unwrap(), before, "the input is left as it was");
    assert_ne!(std::fs::read(&output).unwrap(), before, "the output has hints");

    // --report-only lists the glyphs it would hint and writes nothing.
    let elsewhere = dir.join("Other.otf");
    let (code, stdout, stderr) = cli(&["autohint", &otf, "--report-only", "-o", &elsewhere.to_string_lossy(), "--glyphs", "l"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.lines().any(|l| l.starts_with("l:")), "{stdout}");
    assert!(!elsewhere.exists());

    // The overlap options hint against the overlap-free outline and write the font.
    let (code, stdout, stderr) = cli(&["autohint", &otf, "--force-overlap", "-o", &elsewhere.to_string_lossy(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert!(line["result"]["hinted"].as_array().unwrap().iter().any(|h| h["glyph"] == "l"), "{line}");
    assert!(elsewhere.exists());
    let listed = dir.join("Listed.otf");
    let (code, _, stderr) = cli(&["autohint", &otf, "--overlap-glyphs", "l", "-o", &listed.to_string_lossy()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(listed.exists());
}

#[test]
fn autohint_hints_the_glyphs_of_a_compiled_truetype_font() {
    let dir = scratch("ttf");
    let (_, ttf) = fixtures(&dir);
    let before = std::fs::read(&ttf).unwrap();

    let (code, stdout, stderr) = cli(&["autohint", &ttf, "--json", "--tt-options", "--hinting-limit=100 --adjust-subglyphs"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    let output = dir.join("Src.autohinted.ttf");
    assert_eq!((&line["output"], &line["written"], &line["hinter"]), (&json!(output.to_string_lossy()), &json!(true), &json!("truetype")), "{line}");
    let l = line["result"]["hinted"].as_array().unwrap().iter().find(|h| h["glyph"] == "l").unwrap();
    assert!(l["instructions"].as_u64() > Some(0), "{line}");
    assert_eq!(line["result"]["ignoredOptions"], json!(["adjust-subglyphs"]));
    assert_eq!(std::fs::read(&ttf).unwrap(), before, "the input is left as it was");
    assert_ne!(std::fs::read(&output).unwrap(), before);

    // --report-only writes nothing; selectors work as for a source.
    let elsewhere = dir.join("Other.ttf");
    let (code, stdout, stderr) = cli(&["autohint", &ttf, "--report-only", "-o", &elsewhere.to_string_lossy(), "--glyphs", "l"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.lines().any(|l| l == "l"), "{stdout}");
    assert!(!elsewhere.exists());

    // Options that cannot be read refuse the run.
    let (code, _, stderr) = cli(&["autohint", &ttf, "-o", &elsewhere.to_string_lossy(), "--tt-options", "--frobnicate"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("frobnicate"), "{stderr}");
    assert!(!elsewhere.exists());

    // The TrueType autohinter does not take a CFF font.
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": dir.join("Src.glyphcraft")})).unwrap();
    let otf = dir.join("Src.otf");
    s.execute("file.exportStatic", &json!({"destination": otf, "outlines": "cff", "autohint": false, "timestamp": 0})).unwrap();
    let (code, _, stderr) = cli(&["autohint", &otf.to_string_lossy(), "--tt-options", "--hinting-limit=100"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("PostScript outlines"), "{stderr}");
}

#[test]
fn autohint_writes_a_type_1_font_as_a_hinted_bare_cff_table() {
    let dir = scratch("type1");
    let zeros = format!("{}\n", "0".repeat(64)).repeat(8);
    // A stem 80 wide and 700 high, in the plain-text form the reader takes after `eexec`.
    let text = format!(
        "%!PS-AdobeFont-1.0: HintTest-Regular 001.000\n11 dict begin\n/FontName /HintTest-Regular def\n/PaintType 0 def\n\
/FontType 1 def\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/Encoding StandardEncoding def\n\
/FontBBox {{0 0 700 700}} readonly def\ncurrentdict end\n%currentfile eexec\n\
dup\n/Private 9 dict dup begin\n/RD{{string currentfile exch readstring pop}}executeonly def\n/ND{{noaccess def}}executeonly def\n\
/NP{{noaccess put}}executeonly def\n/BlueValues [-10 0 700 710] def\n/StdHW [80] def\n/StdVW [80] def\n/lenIV 4 def\n\
/Subrs 1 array\ndup 0 ## RD {{ return }} NP\nND\n2 index /CharStrings 2 dict dup begin\n\
/.notdef ## RD {{ 0 500 hsbw endchar }} ND\n\
/A ## RD {{ 0 280 hsbw 100 0 rmoveto 80 0 rlineto 0 700 rlineto -80 0 rlineto closepath endchar }} ND\n\
end\nend\nreadonly put\nnoaccess put\ndup /FontName get exch definefont pop\nmark currentfile closefile\n{zeros}cleartomark\n"
    );
    let pfa = dir.join("T.pfa");
    std::fs::write(&pfa, &text).unwrap();
    let input = pfa.to_string_lossy().into_owned();

    let (code, _, stderr) = cli(&["autohint", &input, "--in-place"]);
    assert_ne!(code, 0, "a Type 1 font cannot be written: {stderr}");
    assert_eq!(std::fs::read_to_string(&pfa).unwrap(), text);

    let (code, stdout, stderr) = cli(&["autohint", &input, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    let output = dir.join("T.autohinted.cff");
    assert_eq!(line["output"], json!(output.to_string_lossy()), "{line}");
    assert_eq!(std::fs::read(&output).unwrap()[..2], [1, 0]);
    assert!(line["result"]["hinted"].as_array().unwrap().iter().any(|h| h["glyph"] == "A"), "{line}");
}

#[test]
fn autohint_checks_its_outputs_before_it_writes() {
    let dir = scratch("outputs");
    let (source, ttf) = fixtures(&dir);
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    let second = sub.join("Src.glyphcraft").to_string_lossy().into_owned();
    std::fs::copy(&source, &second).unwrap();
    let out = dir.join("out").to_string_lossy().into_owned();
    let before = std::fs::read(&second).unwrap();

    let to_input = format!("{second},{}", dir.join("New.glyphcraft").display());
    for line in [
        vec![source.as_str(), second.as_str(), "--output-dir", out.as_str()],
        vec![source.as_str(), second.as_str(), "-o", to_input.as_str()],
        vec![source.as_str(), "-o", "x.glyphcraft", "--output-dir", out.as_str()],
        vec![source.as_str(), "-o", "-"],
        vec![ttf.as_str(), "--write-layer", "processed", "--output-dir", out.as_str()],
    ] {
        let (code, _, stderr) = cli(&[&["autohint"][..], &line].concat());
        assert_eq!(code, 2, "{line:?}: {stderr}");
    }
    assert!(!Path::new(&out).exists());
    assert_eq!(std::fs::read(&second).unwrap(), before, "an input is not another input's output");

    // --report-only writes nothing, so it lists no output; the warnings are at the top.
    let (code, stdout, stderr) = cli(&["autohint", &source, "--report-only", "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(line["outputs"], json!([]));
    assert_eq!(line["warnings"], line["result"]["warnings"]);

    // A folder that exists takes the default name.
    let (code, stdout, stderr) = cli(&["autohint", &source, "-o", sub.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    let written = sub.join("Src.autohinted.glyphcraft");
    assert_eq!(line["outputs"], json!([written.to_string_lossy()]));
    assert!(written.exists());
}

#[test]
fn a_reference_run_prints_a_line_per_file_and_names_an_unreadable_input() {
    let dir = scratch("reference-json");
    let (source, _) = fixtures(&dir);
    let reference = dir.join("Ref.glyphcraft").to_string_lossy().into_owned();
    std::fs::copy(&source, &reference).unwrap();
    let (code, stdout, stderr) = cli(&["autohint", &source, "--reference", &reference, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let lines: Vec<Value> = stdout.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let inputs: Vec<&str> = lines.iter().filter_map(|l| l["input"].as_str()).collect();
    assert_eq!(inputs, [reference.as_str(), source.as_str()]);
    for line in &lines {
        assert!(Path::new(line["outputs"][0].as_str().unwrap()).exists(), "{line}");
    }
    let missing = dir.join("missing.glyphcraft");
    assert_eq!(cli(&["autohint", missing.to_str().unwrap(), "--reference", &reference]).0, 3);
}

#[test]
fn truetype_instructions_of_a_source_stay_unless_all() {
    let dir = scratch("tt-all");
    let (source, _) = fixtures(&dir);
    // The autohinter keeps the zones drawn letters define: the cap height comes from a capital.
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": source})).unwrap();
    let nodes = json!([{"x": 50, "y": 0}, {"x": 550, "y": 0}, {"x": 550, "y": 700}, {"x": 50, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "H", "nodes": nodes})).unwrap();
    s.execute("file.save", &json!({})).unwrap();
    let hinted = dir.join("Hinted.glyphcraft").to_string_lossy().into_owned();
    let run = |input: &str, more: &[&str]| {
        let (code, stdout, stderr) =
            cli(&[&["autohint", input, "--tt-options=--hinting-range-min=8", "--glyphs", "l", "--json", "-o", &hinted][..], more].concat());
        assert_eq!(code, 0, "{stderr}");
        let line: Value = serde_json::from_str(stdout.trim()).unwrap();
        line["result"]["hinted"].as_array().unwrap().len()
    };
    assert_eq!(run(&source, &[]), 1);
    let first = hinted.clone();
    let again = dir.join("Again.glyphcraft").to_string_lossy().into_owned();
    std::fs::copy(&first, &again).unwrap();
    assert_eq!(run(&again, &[]), 0, "the instructions the source has stay");
    assert_eq!(run(&again, &["--all"]), 1);
}
