//! `glyphcraft-cli compile` and `convert` to compiled fonts, run as a user runs them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A saved source with an outline in `A`.
fn source(dir: &Path) -> PathBuf {
    let mut s = Session::with_document();
    let nodes = json!([{"x": 60, "y": 0}, {"x": 560, "y": 0}, {"x": 560, "y": 700}, {"x": 60, "y": 700}]);
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": nodes})).unwrap();
    let path = dir.join("Source.glyphcraft");
    s.execute("file.saveAs", &json!({"path": path})).unwrap();
    path
}

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn magic(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap().into_iter().take(4).collect()
}

#[test]
fn compile_builds_each_format_and_container_and_plans_without_writing() {
    let dir = temp("compile");
    let src = source(&dir);
    let src = src.to_str().unwrap();
    let out_dir = dir.join("fonts");
    let out = out_dir.to_str().unwrap();

    let plan_dir = dir.join("planned");
    let (code, stdout, stderr) = cli(&["compile", src, "--format", "ttf,otf", "--output-dir", plan_dir.to_str().unwrap(), "--plan"]);
    assert_eq!(code, 0, "{stderr}");
    let plan: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(plan["result"]["outputs"].as_array().unwrap().len(), 2);
    assert!(!plan_dir.exists(), "--plan writes nothing");

    let (code, stdout, stderr) = cli(&[
        "compile",
        src,
        "--format",
        "ttf",
        "--format",
        "otf",
        "--container",
        "plain,woff",
        "--output-dir",
        out,
        "--timestamp",
        "0",
        "--keep-overlaps",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let result: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(result["source"], src);
    assert_eq!((&result["ok"], result["outputs"].as_array().unwrap().len()), (&json!(true), 4));
    assert_eq!(result["result"]["fonts"].as_array().unwrap().len(), 2);
    assert_eq!(magic(&out_dir.join("ttf/Untitled-Regular.ttf")), [0, 1, 0, 0]);
    assert_eq!(magic(&out_dir.join("otf/Untitled-Regular.otf")), b"OTTO");
    assert_eq!(magic(&out_dir.join("ttf/Untitled-Regular.woff")), b"wOFF");
    assert_eq!(magic(&out_dir.join("otf/Untitled-Regular.woff")), b"wOFF");

    // -o names the one file; convert keeps writing a TrueType font and writes CFF to .otf.
    let one = dir.join("one.otf");
    let (code, _, stderr) = cli(&["compile", src, "--format", "otf", "-o", one.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(magic(&one), b"OTTO");
    let ttf = dir.join("converted.ttf");
    let (code, _, stderr) = cli(&["convert", src, ttf.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(magic(&ttf), [0, 1, 0, 0]);
    let otf = dir.join("converted.otf");
    let (code, _, stderr) = cli(&["convert", src, otf.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(magic(&otf), b"OTTO");

    // Usage errors exit with 2, a refused build with 4.
    assert_eq!(cli(&["compile"]).0, 2);
    assert_eq!(cli(&["compile", src, src, "-o", one.to_str().unwrap()]).0, 2);
    assert_eq!(cli(&["compile", src, "--format", "otf,otf-cff2", "--output-dir", out]).0, 4);
    assert_eq!(cli(&["compile", src, "--output-layout", "nested", "--output-dir", out]).0, 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `--output-layout by-format` writes into the reference compiler's folders: a source without
/// instances builds its first master into master_ttf and master_otf.
#[test]
fn compile_writes_the_reference_folders_with_output_layout_by_format() {
    let dir = temp("by-format");
    let src = source(&dir);
    let out_dir = dir.join("fonts");
    let (code, _, stderr) = cli(&[
        "compile",
        src.to_str().unwrap(),
        "--format=ttf,otf",
        "--output-layout",
        "by-format",
        "--output-dir",
        out_dir.to_str().unwrap(),
        "--timestamp",
        "0",
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(magic(&out_dir.join("master_ttf/Untitled-Regular.ttf")), [0, 1, 0, 0]);
    assert_eq!(magic(&out_dir.join("master_otf/Untitled-Regular.otf")), b"OTTO");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn compile_merges_overlaps_unless_told_to_keep_them() {
    let dir = temp("overlaps");
    let mut s = Session::with_document();
    for (x, y) in [(0, 0), (200, 200)] {
        let nodes = json!([{"x": x, "y": y}, {"x": x + 400, "y": y}, {"x": x + 400, "y": y + 400}, {"x": x, "y": y + 400}]);
        s.execute("path.addPath", &json!({"glyph": "A", "nodes": nodes})).unwrap();
    }
    let src = dir.join("Overlaps.glyphcraft");
    s.execute("file.saveAs", &json!({"path": src})).unwrap();
    let src = src.to_str().unwrap();
    let paths_in_a = |file: &Path| {
        let (font, _) = glyphcraft_engine::io::open(file, None).unwrap();
        let glyph = font.glyph("A").unwrap();
        glyph.layers[0].shapes.len()
    };
    for (name, extra) in [("merged.ttf", None), ("kept.ttf", Some("--keep-overlaps"))] {
        let file = dir.join(name);
        let mut args = vec!["compile", src, "-o", file.to_str().unwrap()];
        args.extend(extra);
        let (code, _, stderr) = cli(&args);
        assert_eq!(code, 0, "{stderr}");
        assert_eq!(paths_in_a(&file), if extra.is_some() { 2 } else { 1 }, "{name}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn compile_cbdt_adds_the_bitmap_tables_of_icolor_layers() {
    let dir = temp("cbdt");
    let mut s = Session::with_document();
    s.edit("icolor layer", |font| {
        let mut l = glyphcraft_engine::model::Layer::new("m01", 600.0);
        l.id = "x1".into();
        font.glyph_mut("A")?.layers.push(l);
        Ok(())
    })
    .unwrap();
    let layer = "x1";
    s.execute("layer.convertToIColor", &json!({"glyph": "A", "layer": layer, "size": 64})).unwrap();
    s.execute("layer.setIColorImage", &json!({"glyph": "A", "layer": layer, "path": "A 64.png"})).unwrap();
    let src = dir.join("Color.glyphcraft");
    s.execute("file.saveAs", &json!({"path": src})).unwrap();
    let src = src.to_str().unwrap();

    let tables = |extra: &[&str]| -> Vec<String> {
        let mut args = vec!["compile", src, "--plan"];
        args.extend_from_slice(extra);
        let (code, stdout, stderr) = cli(&args);
        assert_eq!(code, 0, "{stderr}");
        let plan: Value = serde_json::from_str(stdout.trim()).unwrap();
        plan["result"]["outputs"][0]["tables"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect()
    };
    assert!(!tables(&[]).iter().any(|t| t == "CBDT"));
    let with = tables(&["--cbdt"]);
    assert!(with.iter().any(|t| t == "CBDT") && with.iter().any(|t| t == "CBLC"), "{with:?}");

    let (code, _, stderr) = cli(&["compile", src, "--variable", "--cbdt"]);
    assert_ne!(code, 0, "variable fonts have no CBDT option");
    assert!(stderr.contains("cbdt"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Writes `file` holding a property list with `body`.
fn write_plist(file: &Path, body: &str) {
    let text = format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">{body}</plist>\n"
    );
    std::fs::write(file, text).unwrap();
}

#[test]
fn a_project_compile_keeps_composites_as_the_file_places_them() {
    let dir = temp("project-composite");
    let ufo = dir.join("Synth.ufo");
    let glyphs = ufo.join("glyphs");
    std::fs::create_dir_all(&glyphs).unwrap();
    write_plist(
        &ufo.join("metainfo.plist"),
        "<dict><key>creator</key><string>org.example</string><key>formatVersion</key><integer>3</integer></dict>",
    );
    write_plist(
        &ufo.join("fontinfo.plist"),
        "<dict><key>familyName</key><string>Synth</string><key>styleName</key><string>Regular</string><key>postscriptFontName</key><string>Synth-Regular</string><key>unitsPerEm</key><integer>1000</integer></dict>",
    );
    write_plist(&ufo.join("layercontents.plist"), "<array><array><string>public.default</string><string>glyphs</string></array></array>");
    let box_outline = r#"<contour><point x="50" y="0" type="line"/><point x="50" y="700" type="line"/><point x="650" y="700" type="line"/><point x="650" y="0" type="line"/></contour>"#;
    let mark = r#"<contour><point x="-100" y="600" type="line"/><point x="-50" y="800" type="line"/><point x="0" y="800" type="line"/></contour>"#;
    let composite = r#"<component base="O"/><component base="acutecomb" xOffset="400" yOffset="150"/>"#;
    let mut contents = String::new();
    for (name, file, width, outline) in [
        (".notdef", "_notdef", 500, box_outline),
        ("O", "O_", 700, box_outline),
        ("acutecomb", "acutecomb", 0, mark),
        ("Oacute", "O_acute", 720, composite),
    ] {
        contents.push_str(&format!("<key>{name}</key><string>{file}.glif</string>"));
        let glif = format!(
            "<?xml version='1.0' encoding='UTF-8'?>\n<glyph name=\"{name}\" format=\"2\"><advance width=\"{width}\"/><outline>{outline}</outline></glyph>\n"
        );
        std::fs::write(glyphs.join(format!("{file}.glif")), glif).unwrap();
    }
    write_plist(&glyphs.join("contents.plist"), &format!("<dict>{contents}</dict>"));
    let out = dir.join("out.otf");
    let (code, _, stderr) = cli(&["compile", ufo.to_str().unwrap(), "--project-defaults", "-o", out.to_str().unwrap(), "--timestamp", "0"]);
    assert_eq!(code, 0, "{stderr}");
    let (font, _) = glyphcraft_engine::io::open(&out, None).unwrap();
    // The reference keeps the advance the file gives, which is not its base's.
    assert_eq!(font.glyph("Oacute").unwrap().layers[0].width, 720.0);

    // A project file names the source and the output; the reference's short options apply.
    let project = dir.join("build");
    std::fs::create_dir_all(&project).unwrap();
    let fpr = project.join("current.fpr");
    std::fs::write(&fpr, "InputFontPath ../Synth.ufo\nOutputFontPath Synth.otf\n").unwrap();
    let (code, _, stderr) =
        cli(&["compile", "--project-file", fpr.to_str().unwrap(), "-osbOn", "8", "-osbOff", "7", "-osbOff", "9", "-lic", "L1", "--timestamp", "0"]);
    assert_eq!(code, 0, "{stderr}");
    let bytes = std::fs::read(project.join("Synth.otf")).unwrap();
    let tables = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
    let record = (0..tables).map(|i| &bytes[12 + 16 * i..28 + 16 * i]).find(|r| &r[..4] == b"OS/2").unwrap();
    let at = usize::try_from(u32::from_be_bytes([record[8], record[9], record[10], record[11]])).unwrap();
    // Version 4, Regular and bit 8.
    assert_eq!(&bytes[at..at + 2], &[0, 4]);
    assert_eq!(&bytes[at + 62..at + 64], &[0x01, 0x40]);
    let (code, _, stderr) = cli(&["compile", "--project-file", dir.join("none.fpr").to_str().unwrap()]);
    assert_eq!(code, 3, "an input that cannot be read");
    assert!(stderr.contains("none.fpr"), "{stderr}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_build_never_replaces_what_it_reads_and_says_when_two_sources_share_a_file() {
    let dir = temp("compile-own");
    let src = source(&dir);
    let src = src.to_str().unwrap();
    let out = dir.join("out");
    let out_s = out.to_str().unwrap();
    assert_eq!(cli(&["compile", src, "--output-dir", out_s, "--timestamp", "0"]).0, 0);
    let font = std::fs::read_dir(&out).unwrap().next().unwrap().unwrap().path();
    let (font_s, bytes) = (font.to_str().unwrap(), std::fs::read(&font).unwrap());
    // The source is a compiled font: under its own name, or in the folder where its name leads.
    let (code, _, stderr) = cli(&["compile", font_s, "-o", font_s]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("would replace its source"), "{stderr}");
    cli(&["compile", font_s, "--output-dir", out_s]);
    assert_eq!(std::fs::read(&font).unwrap(), bytes, "the source is as it was");
    // The feature code read is not the place for the debug file.
    let fea = dir.join("f.fea");
    std::fs::write(&fea, "feature liga { sub A by B; } liga;\n").unwrap();
    let fea_s = fea.to_str().unwrap();
    assert_eq!(cli(&["compile", src, "--features", fea_s, "--debug-feature-file", fea_s, "--output-dir", out_s]).0, 2);
    assert!(std::fs::read_to_string(&fea).unwrap().starts_with("feature liga"));
    let debug = dir.join("debug.fea");
    assert_eq!(cli(&["compile", src, src, "--debug-feature-file", debug.to_str().unwrap(), "--output-dir", out_s]).0, 2, "one file for two");
    // -o names a font file: any other name would make a folder.
    let odd = dir.join("Font.tmp");
    assert_eq!(cli(&["compile", src, "-o", odd.to_str().unwrap()]).0, 2);
    assert!(!odd.exists());

    // A second source of the same name, with one more glyph: its font is kept, whatever the threads.
    let other = dir.join("Other.glyphcraft");
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": src})).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "Q.alt"})).unwrap();
    s.execute("file.saveAs", &json!({"path": other})).unwrap();
    let other = other.to_str().unwrap();
    let alone = dir.join("Alone.ttf");
    assert_eq!(cli(&["compile", other, "-o", alone.to_str().unwrap(), "--timestamp", "0"]).0, 0);
    for jobs in ["1", "8"] {
        let (code, _, stderr) = cli(&["compile", src, other, "--output-dir", out_s, "--timestamp", "0", "-j", jobs]);
        assert_eq!(code, 0, "{stderr}");
        assert!(stderr.contains("the later one is kept"), "{stderr}");
        assert!(std::fs::read(&font).unwrap() == std::fs::read(&alone).unwrap(), "-j {jobs}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_plan_for_standard_output_and_a_failed_source_print_their_json() {
    let dir = temp("compile-json");
    let src = source(&dir);
    let (code, stdout, stderr) = cli(&["compile", src.to_str().unwrap(), "--plan", "-o", "-"]);
    assert_eq!(code, 0, "{stderr}");
    let plan: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert!(plan["result"]["outputs"].as_array().is_some_and(|o| !o.is_empty()), "{stdout}");
    let missing = dir.join("missing.glyphcraft");
    let (code, stdout, _) = cli(&["compile", missing.to_str().unwrap(), "--json"]);
    assert_eq!((code, stdout.lines().count()), (3, 1), "{stdout}");
    let line: Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!((&line["input"], &line["ok"]), (&json!(missing), &json!(false)));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The bytes of the table `tag` of an sfnt file, if it has one.
fn table(font: &[u8], tag: &[u8; 4]) -> Option<Vec<u8>> {
    let word = |at: usize| font.get(at..at + 4).map(|b| u32::from_be_bytes(b.try_into().unwrap()) as usize).unwrap();
    let count = usize::from(u16::from_be_bytes(font.get(4..6).unwrap().try_into().unwrap()));
    let record = (0..count).map(|i| 12 + 16 * i).find(|at| font.get(*at..at + 4) == Some(tag.as_slice()))?;
    font.get(word(record + 8)..word(record + 8) + word(record + 12)).map(<[u8]>::to_vec)
}

#[test]
fn compile_master_finder_merges_compiled_masters() {
    let dir = temp("master-finder");
    let masters = dir.join("masters");
    std::fs::create_dir_all(&masters).unwrap();
    for (name, right) in [("Light", 300), ("Bold", 500)] {
        let mut s = Session::with_document();
        let nodes = json!([{"x": 60, "y": 0}, {"x": right, "y": 0}, {"x": right, "y": 700}, {"x": 60, "y": 700}]);
        s.execute("path.addPath", &json!({"glyph": "A", "nodes": nodes})).unwrap();
        s.execute("font.compile", &json!({"formats": ["ttf"], "destination": masters.join(format!("{name}.ttf")), "timestamp": 0})).unwrap();
    }
    let source = |name: &str, at: u32| {
        format!("<source filename=\"{name}.ufo\" name=\"{name}\"><location><dimension name=\"Weight\" xvalue=\"{at}\"/></location></source>")
    };
    let document = format!(
        "<?xml version='1.0' encoding='UTF-8'?><designspace format=\"4.1\"><axes><axis tag=\"wght\" name=\"Weight\" minimum=\"300\" default=\"300\" maximum=\"700\"/></axes><sources>{}{}</sources></designspace>",
        source("Light", 300),
        source("Bold", 700)
    );
    let input = dir.join("Family.designspace");
    std::fs::write(&input, document).unwrap();
    let (input, out_dir) = (input.to_str().unwrap(), dir.join("out"));
    let out = out_dir.to_str().unwrap();
    let finder = ["compile", input, "--master-finder", "masters/{stem}.ttf"];

    let (code, stdout, stderr) = cli(&[&finder[..], &["--output-dir", out]].concat());
    assert_eq!(code, 0, "{stderr}");
    let path = out_dir.join("Family-VF.ttf");
    assert_eq!(stdout.trim(), path.to_str().unwrap());
    let font = std::fs::read(&path).unwrap();
    for tag in [b"fvar", b"gvar", b"STAT"] {
        assert!(table(&font, tag).is_some(), "{}", String::from_utf8_lossy(tag));
    }
    let light = std::fs::read(masters.join("Light.ttf")).unwrap();
    assert_eq!(table(&font, b"glyf"), table(&light, b"glyf"), "the default master's outlines");

    let one = dir.join("One.woff2");
    let (code, _, stderr) = cli(&[&finder[..], &["--variable", "-o", one.to_str().unwrap(), "--exclude-table", "MVAR"]].concat());
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(magic(&one), b"wOF2");

    // Options about compiling the sources have nothing to act on.
    for extra in [&["--keep-overlaps"][..], &["--format", "ttf"], &["--glyphs", "A"], &["--bold"], &["--plan"]] {
        let (code, _, stderr) = cli(&[&finder[..], extra].concat());
        assert_eq!(code, 2, "{extra:?}: {stderr}");
        assert!(stderr.contains("--master-finder") && stderr.contains(extra[0]), "{extra:?}: {stderr}");
    }
    // A missing master is a failure of the run, and nothing is written for it.
    let nowhere = dir.join("nowhere");
    let (code, _, stderr) = cli(&["compile", input, "--master-finder", "none/{stem}.ttf", "--output-dir", nowhere.to_str().unwrap()]);
    assert_ne!(code, 0);
    assert!(stderr.contains("Light"), "{stderr}");
    assert!(!nowhere.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Two masters at weight 100 and 700 with an instance at 300: the instance's Scale to UPM and Filter run.
#[test]
fn compile_runs_the_export_steps_of_an_instance_between_the_masters() {
    let dir = temp("between");
    let layer = |id: &str, width: i32, x0: i32, x1: i32| {
        format!("{{layerId = {id}; width = {width}; shapes = ({{closed = 1; nodes = (({x0},0,l),({x1},0,l),({x1},700,l),({x0},700,l));}});}}")
    };
    let text = format!(
        r#"{{
.formatVersion = 3;
axes = ({{name = Weight; tag = wght;}});
familyName = Between;
unitsPerEm = 1000;
versionMajor = 1;
versionMinor = 0;
fontMaster = ({{id = thin; name = Thin; axesValues = (100);}}, {{id = black; name = Black; axesValues = (700);}});
instances = ({{name = Middle; axesValues = (300); customParameters = (
{{name = "Scale to UPM"; value = 2000;}},
{{name = Filter; value = "Transformations;OffsetX:30";}}
);}});
glyphs = ({{glyphname = H; unicode = 72; layers = ({}, {});}});
}}"#,
        layer("thin", 600, 30, 330),
        layer("black", 900, 90, 690)
    );
    let src = dir.join("Between.glyphs");
    std::fs::write(&src, text).unwrap();
    let out = dir.join("Middle.ttf");
    let (code, _, stderr) =
        cli(&["compile", src.to_str().unwrap(), "--format", "ttf", "--instances=Middle", "--timestamp", "0", "-o", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let font = std::fs::read(&out).unwrap();
    let head = table(&font, b"head").unwrap();
    assert_eq!(u16::from_be_bytes([head[18], head[19]]), 2000);
    // H from 50 to 450 between the masters, doubled, then moved by 30 units of the new size.
    let hmtx = table(&font, b"hmtx").unwrap();
    assert_eq!((u16::from_be_bytes([hmtx[4], hmtx[5]]), i16::from_be_bytes([hmtx[6], hmtx[7]])), (1400, 130), "advance and side bearing of H");
    std::fs::remove_dir_all(&dir).unwrap();
}
