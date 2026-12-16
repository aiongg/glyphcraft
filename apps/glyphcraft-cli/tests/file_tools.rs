//! `glyphcraft-cli transform`, `optimize`, `collection` and `woff`, run as a user runs them on
//! fonts compiled in the test. Outputs are read back with the table reader and the decompiler.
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

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!([{"x": x0, "y": y0}, {"x": x1, "y": y0}, {"x": x1, "y": y1}, {"x": x0, "y": y1}])
}

/// Exports a font whose `A` is a rectangle (the third corner moves with `width`, so two fonts
/// differ in glyf and hmtx but share cmap, name and the rest) to `dest`.
fn export(dest: &Path, outlines: &str, width: f64) {
    let mut s = Session::with_document();
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": rect(50.0, 0.0, width, 700.0)})).unwrap();
    s.execute("path.addPath", &json!({"glyph": "B", "nodes": rect(80.0, 0.0, 400.0, 500.0)})).unwrap();
    s.execute("file.exportStatic", &json!({"outlines": outlines, "removeOverlap": false, "destination": dest, "timestamp": 0})).unwrap();
}

fn tables(bytes: &[u8], face: u32) -> Vec<([u8; 4], Vec<u8>)> {
    let font = glyphcraft_tables::read(bytes, face).unwrap();
    let mut all: Vec<([u8; 4], Vec<u8>)> = font.tags().into_iter().map(|t| (t, font.get(t).unwrap().to_vec())).collect();
    all.sort();
    all
}

fn tables_of(path: &Path) -> Vec<([u8; 4], Vec<u8>)> {
    tables(&std::fs::read(path).unwrap(), 0)
}

fn table(path: &Path, tag: &[u8; 4]) -> Vec<u8> {
    tables_of(path).into_iter().find(|(t, _)| t == tag).map(|(_, d)| d).unwrap()
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

/// The outline of glyph `name` as the decompiler reads the font: the first layer's width and
/// shapes.
fn glyph_shapes(path: &Path, name: &str) -> Value {
    let d = glyphcraft_decompile::decompile(&std::fs::read(path).unwrap(), None).unwrap();
    let g = d.font.glyph(name).unwrap_or_else(|| panic!("{name} missing in {path:?}"));
    let v = serde_json::to_value(&**g).unwrap();
    let layer = &v["layers"][0];
    json!({"width": layer["width"], "shapes": layer["shapes"]})
}

fn json_line(stdout: &str) -> Value {
    serde_json::from_str(stdout.trim().lines().next().unwrap()).unwrap()
}

#[test]
fn transform_scales_units_per_em_and_follows_a_glyph_table() {
    let dir = temp("transform");
    let ttf = dir.join("Font.ttf");
    export(&ttf, "truetype", 450.0);
    let ttf_s = ttf.to_str().unwrap();
    let before = std::fs::read(&ttf).unwrap();

    // --upem scales the whole font; the result is named FONT.transformed.ttf.
    let (code, stdout, stderr) = cli(&["transform", ttf_s, "--upem", "2000"]);
    assert_eq!(code, 0, "{stderr}");
    let scaled = dir.join("Font.transformed.ttf");
    assert!(stdout.contains("units per em 1000 -> 2000"), "{stdout}");
    assert_eq!(u16_at(&table(&scaled, b"head"), 18), 2000);
    assert_eq!(std::fs::read(&ttf).unwrap(), before, "the input is not changed");
    let shapes = glyph_shapes(&scaled, "B").to_string();
    assert!(shapes.contains("800") && shapes.contains("1000") && shapes.contains("160"), "B's 400 and 500 doubled, 80 became 160: {shapes}");
    assert_eq!(glyph_shapes(&scaled, "B")["width"].as_f64().unwrap(), glyph_shapes(&ttf, "B")["width"].as_f64().unwrap() * 2.0);

    // --scale on one glyph, as JSON.
    let one = dir.join("one.ttf");
    let (code, stdout, stderr) =
        cli(&["transform", ttf_s, "--scale", "2", "--glyphs", "B", "--widths", "keep", "-o", one.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let r = json_line(&stdout);
    assert!(r["glyphsChanged"].as_u64().unwrap() >= 1, "{r}");
    assert_eq!(r["unitsPerEm"], Value::Null);
    assert!(r["output"].as_str().unwrap().ends_with("one.ttf"), "{r}");
    assert_eq!(glyph_shapes(&one, "A"), glyph_shapes(&ttf, "A"), "a glyph not named stays as it was");
    assert_ne!(glyph_shapes(&one, "B"), glyph_shapes(&ttf, "B"));
    assert_eq!(glyph_shapes(&one, "B")["width"], glyph_shapes(&ttf, "B")["width"], "--widths keep");

    // A glyph table keeps only the listed glyphs, renamed, given their advance (rotated as a
    // quarter turn, as for vertical text).
    let list = dir.join("glyphs.txt");
    std::fs::write(&list, "# source output advance x y\n.notdef .notdef None 0 0\nB B.rot 1000 0 880\n").unwrap();
    let table_out = dir.join("table.ttf");
    let (code, _, stderr) = cli(&["transform", ttf_s, "--rotate", "90", "--glyph-table", list.to_str().unwrap(), "-o", table_out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(u16_at(&table(&table_out, b"maxp"), 4), 2, "only the listed glyphs are kept");
    // .notdef takes the em as its advance too, so hmtx may store a single long metric: read the
    // advance through the decompiler rather than at a fixed offset.
    assert_eq!(glyph_shapes(&table_out, "B.rot")["width"].as_f64().unwrap(), 1000.0, "the table's advance");
    let d = glyphcraft_decompile::decompile(&std::fs::read(&table_out).unwrap(), None).unwrap();
    assert!(d.font.glyph("B.rot").is_some(), "the glyph is renamed");
    assert!(d.font.glyph("A").is_none(), "a glyph the table leaves out is dropped");

    // Exit statuses.
    assert_eq!(cli(&["transform", ttf_s]).0, 4, "nothing to do is a refused operation");
    assert_eq!(cli(&["transform"]).0, 2);
    assert_eq!(cli(&["transform", ttf_s, "--scale", "x"]).0, 2);
    assert_eq!(cli(&["transform", dir.join("missing.ttf").to_str().unwrap(), "--upem", "2000"]).0, 3);
    let no_clobber = cli(&["transform", ttf_s, "--upem", "2000", "--no-clobber"]);
    assert_ne!(no_clobber.0, 0, "the output exists");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn optimize_makes_cff_smaller_and_keeps_the_outlines() {
    let dir = temp("optimize");
    let otf = dir.join("Font.otf");
    export(&otf, "cff", 450.0);
    let otf_s = otf.to_str().unwrap();
    let out = dir.join("small.otf");

    let (code, stdout, stderr) = cli(&["optimize", otf_s, "-o", out.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let r = json_line(&stdout);
    assert_eq!(r["input"], otf_s);
    let result = &r["result"];
    assert!(result["bytesAfter"].as_u64().unwrap() <= result["bytesBefore"].as_u64().unwrap(), "{result}");
    assert!(std::fs::metadata(&out).unwrap().len() <= std::fs::metadata(&otf).unwrap().len());
    for name in ["A", "B", ".notdef"] {
        assert_eq!(glyph_shapes(&out, name), glyph_shapes(&otf, name), "outlines of {name} are the same");
    }
    let cmap_before = table(&otf, b"cmap");
    assert_eq!(table(&out, b"cmap"), cmap_before);

    // --report measures and writes nothing.
    let (code, stdout, stderr) = cli(&["optimize", otf_s, "--report"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("(report)") && stdout.contains(" bytes"), "{stdout}");
    assert!(!dir.join("Font.optimized.otf").exists(), "--report writes nothing");

    // Naming an optimisation runs only that one, and the result still reads back.
    let desub = dir.join("desub.otf");
    let (code, _, stderr) = cli(&["optimize", otf_s, "--desubroutinize", "-o", desub.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(glyph_shapes(&desub, "A"), glyph_shapes(&otf, "A"));

    // Several inputs go to --output-dir; one failing input gives status 5, a lone bad line 2/3.
    let outdir = dir.join("out");
    let missing = dir.join("missing.otf");
    let (code, _, stderr) = cli(&["optimize", otf_s, missing.to_str().unwrap(), "--output-dir", outdir.to_str().unwrap()]);
    assert_eq!(code, 5, "{stderr}");
    assert_eq!(std::fs::read_dir(&outdir).unwrap().count(), 1, "the input that could be read was written to the folder");
    assert_eq!(cli(&["optimize", otf_s, otf_s, "-o", "x.otf"]).0, 2, "-o with two inputs");
    assert_eq!(cli(&["optimize"]).0, 2);
    assert_eq!(cli(&["optimize", missing.to_str().unwrap()]).0, 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn collection_pack_list_and_unpack_round_trip_every_table() {
    let dir = temp("collection");
    let (a, b) = (dir.join("A.ttf"), dir.join("B.ttf"));
    export(&a, "truetype", 450.0);
    export(&b, "truetype", 300.0);
    let ttc = dir.join("Both.ttc");
    let (code, _, stderr) = cli(&["collection", "pack", a.to_str().unwrap(), b.to_str().unwrap(), "-o", ttc.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let bytes = std::fs::read(&ttc).unwrap();
    assert_eq!(&bytes[..4], b"ttcf");

    let (code, stdout, stderr) = cli(&["collection", "list", ttc.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let listed: Value = serde_json::from_str(stdout.trim()).unwrap();
    let members = listed["members"].as_array().unwrap();
    assert_eq!(members.len(), 2, "{listed}");
    assert_eq!((members[0]["index"].as_u64(), members[1]["index"].as_u64()), (Some(0), Some(1)));
    let shared: Vec<&str> = members[0]["shared"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(shared.contains(&"cmap"), "identical tables are stored once: {shared:?}");
    assert!(!shared.contains(&"glyf"), "different glyf tables are not shared: {shared:?}");
    // Text list marks shared tables with *; a bare FILE lists.
    let (code, stdout, _) = cli(&["collection", ttc.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(stdout.starts_with(&format!("{}: 2 fonts", ttc.display())), "{stdout}");
    assert!(stdout.contains("cmap*") && !stdout.contains("glyf*"), "{stdout}");

    // Unpacking gives each member's tables back byte for byte.
    let out = dir.join("unpacked");
    let (code, stdout, stderr) = cli(&["collection", "unpack", ttc.to_str().unwrap(), "--output-dir", out.to_str().unwrap(), "--name-by", "index"]);
    assert_eq!(code, 0, "{stderr}");
    let files: Vec<&str> = stdout.lines().collect();
    assert_eq!(files.len(), 2, "{stdout}");
    for (file, original) in files.iter().zip([&a, &b]) {
        assert_eq!(tables_of(Path::new(file)), tables_of(original), "{file}");
    }
    // --face picks one member.
    let one = dir.join("second.ttf");
    let (code, _, stderr) = cli(&["collection", "unpack", ttc.to_str().unwrap(), "--face", "1", "-o", one.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(tables_of(&one), tables_of(&b));

    // Sharing: --no-share stores each table per font, so the file is larger; --share-table forces one.
    let apart = dir.join("Apart.ttc");
    let (code, _, stderr) = cli(&["collection", "pack", a.to_str().unwrap(), b.to_str().unwrap(), "--no-share", "-o", apart.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(std::fs::metadata(&apart).unwrap().len() > std::fs::metadata(&ttc).unwrap().len());
    let forced = dir.join("Forced.ttc");
    let (code, _, stderr) =
        cli(&["collection", "pack", a.to_str().unwrap(), b.to_str().unwrap(), "--share-table", "glyf=0", "-o", forced.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(tables(&std::fs::read(&forced).unwrap(), 1).into_iter().find(|(t, _)| t == b"glyf").unwrap().1, table(&a, b"glyf"));

    assert_eq!(cli(&["collection", "pack", a.to_str().unwrap()]).0, 2, "no -o");
    assert_eq!(cli(&["collection", "frobnicate", a.to_str().unwrap()]).0, 2);
    assert_eq!(cli(&["collection", "list", dir.join("none.ttc").to_str().unwrap()]).0, 3);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn woff_and_woff2_round_trip_to_the_same_tables() {
    let dir = temp("woff");
    for (name, outlines) in [("T.ttf", "truetype"), ("C.otf", "cff")] {
        let font = dir.join(name);
        export(&font, outlines, 450.0);
        let original = tables_of(&font);
        for format in ["woff", "woff2"] {
            let packed = dir.join(format!("{name}.{format}"));
            let (code, stdout, stderr) =
                cli(&["woff", "compress", font.to_str().unwrap(), "--format", format, "-o", packed.to_str().unwrap(), "--json"]);
            assert_eq!(code, 0, "{stderr}");
            let r = json_line(&stdout);
            assert!(r["output"].as_str().unwrap().ends_with(&format!("{name}.{format}")), "{r}");
            let magic = std::fs::read(&packed).unwrap();
            assert_eq!(&magic[..4], if format == "woff" { b"wOFF" } else { b"wOF2" });
            let plain = dir.join(format!("{name}.{format}.out"));
            let (code, stdout, stderr) = cli(&["woff", "decompress", packed.to_str().unwrap(), "-o", plain.to_str().unwrap()]);
            assert_eq!(code, 0, "{stderr}");
            assert!(stdout.trim_end().ends_with(".out"), "the output path is printed: {stdout}");
            let back = tables_of(&plain);
            let tags = |t: &[([u8; 4], Vec<u8>)]| t.iter().map(|(tag, _)| *tag).collect::<Vec<_>>();
            assert_eq!(tags(&back), tags(&original), "{name} {format}: same tables");
            for ((tag, a), (_, b)) in original.iter().zip(&back) {
                let label = format!("{name} {format}: table {}", String::from_utf8_lossy(tag));
                if tag == b"head" {
                    // checkSumAdjustment is recomputed; WOFF2 sets head flags bit 11 (font data transformed).
                    assert_eq!(a[..8], b[..8], "{label}");
                    assert_eq!(a[18..], b[18..], "{label}");
                } else if format == "woff2" && (tag == b"glyf" || tag == b"loca") {
                    // The glyf transform may write an equivalent encoding; the outlines are compared below.
                    assert!(!b.is_empty(), "{label}");
                } else {
                    assert_eq!(a, b, "{label}");
                }
            }
            for glyph in ["A", "B", ".notdef"] {
                assert_eq!(glyph_shapes(&plain, glyph), glyph_shapes(&font, glyph), "{name} {format}: outline of {glyph}");
            }
        }
    }

    // The default name replaces the extension, and the file is smaller than the font.
    let font = dir.join("T.ttf");
    let (code, stdout, stderr) = cli(&["woff", "compress", font.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.trim().ends_with("T.woff2"), "{stdout}");
    assert!(std::fs::metadata(dir.join("T.woff2")).unwrap().len() < std::fs::metadata(&font).unwrap().len());

    assert_eq!(cli(&["woff", "squash", font.to_str().unwrap()]).0, 2);
    assert_eq!(cli(&["woff", "compress"]).0, 2);
    assert_eq!(cli(&["woff", "compress", dir.join("none.ttf").to_str().unwrap()]).0, 3);
    let garbage = dir.join("garbage.woff2");
    std::fs::write(&garbage, b"not a font at all").unwrap();
    let code = cli(&["woff", "decompress", garbage.to_str().unwrap()]).0;
    assert!(code == 3 || code == 4, "a file that is not WOFF2: {code}");
    let _ = std::fs::remove_dir_all(&dir);
}
