//! `glyphcraft-cli convert` of a source to a designspace and the leftover convert options
//! (`--master-dir`, `--instance-dir`, `--family-name`, `--normalize`, `--validate-sources`,
//! `--emit-designspace`, `--indent-json`, `--cid-info`, `compile --cid-keyed`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::Command;

use glyphcraft_engine::Session;
use serde_json::json;

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_glyphcraft-cli")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A gzip-compressed `.glyphcraft` file of a font with a Weight axis, Regular and Bold masters
/// and a Bold instance.
fn source(dir: &Path) -> PathBuf {
    let mut s = Session::with_document();
    s.execute("font.axes.add", &json!({"name": "Weight"})).unwrap();
    s.execute("font.master.add", &json!({"name": "Bold", "axes": {"wght": 700}})).unwrap();
    s.execute("font.instance.add", &json!({"name": "Bold", "axes": {"wght": 700}})).unwrap();
    let path = dir.join("Source.glyphcraft");
    s.execute("file.saveAs", &json!({"path": path, "compress": true})).unwrap();
    path
}

#[test]
fn a_designspace_takes_the_master_and_instance_folders_and_the_family_name() {
    let dir = folder("ds");
    let src = source(&dir);
    let out = dir.join("Out.designspace");
    let (code, _, stderr) = cli(&[
        "convert",
        src.to_str().unwrap(),
        "--to",
        "designspace",
        "-o",
        out.to_str().unwrap(),
        "--master-dir",
        "masters",
        "--instance-dir",
        "inst",
        "--family-name",
        "Renamed",
        "--normalize",
        "--validate-sources",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("filename=\"masters/Renamed-Bold.ufo\""), "{text}");
    assert!(text.contains("filename=\"inst/Renamed-Regular.ufo\""), "{text}");
    assert!(dir.join("masters/Renamed-Regular.ufo").is_dir() && dir.join("masters/Renamed-Bold.ufo").is_dir());

    // --emit-designspace is --to designspace -o, and the result opens again.
    let emitted = dir.join("Emitted.designspace");
    let (code, _, stderr) = cli(&["convert", src.to_str().unwrap(), "--emit-designspace", emitted.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(std::fs::read_to_string(&emitted).unwrap().contains("instance_ufos/"));
    let (code, _, stderr) = cli(&["convert", emitted.to_str().unwrap(), dir.join("Back.glyphcraft").to_str().unwrap(), "--validate-sources"]);
    assert_eq!(code, 0, "{stderr}");
}

/// A second run replaces its own output; a UFO the output does not name is not replaced, whatever the command.
#[test]
fn a_designspace_output_replaces_the_ufos_it_names_and_no_other() {
    let dir = folder("ds-again");
    let src = source(&dir);
    let src = src.to_str().unwrap();
    let out = dir.join("Out.designspace");
    let bold = dir.join("Untitled-Bold.ufo");
    for _ in 0..2 {
        let (code, _, stderr) = cli(&["convert", src, "--to", "designspace", "-o", out.to_str().unwrap()]);
        assert_eq!(code, 0, "{stderr}");
    }
    let info = std::fs::read(bold.join("fontinfo.plist")).unwrap();
    let other = dir.join("Other.designspace");
    let (code, _, stderr) = cli(&["convert", src, "--to", "designspace", "-o", other.to_str().unwrap(), "--normalize"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("Untitled-Bold.ufo") && stderr.contains("already there"), "{stderr}");
    assert!(!other.exists());
    assert_eq!(std::fs::read(bold.join("fontinfo.plist")).unwrap(), info);
}

#[test]
fn designspace_options_refuse_other_outputs() {
    let dir = folder("ds-refuse");
    let src = source(&dir);
    let ufo = dir.join("Out.ufo");
    let (code, _, stderr) = cli(&["convert", src.to_str().unwrap(), ufo.to_str().unwrap(), "--master-dir", "masters"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("--master-dir applies to .designspace output"), "{stderr}");
    let (code, _, stderr) =
        cli(&["convert", src.to_str().unwrap(), "--to", "designspace", "-o", dir.join("A.designspace").to_str().unwrap(), "--master-dir", "../up"]);
    assert_ne!(code, 0);
    assert!(stderr.contains("masterDir"), "{stderr}");
}

#[test]
fn indent_json_writes_a_native_file_as_plain_text() {
    let dir = folder("indent");
    let src = source(&dir);
    assert_eq!(&std::fs::read(&src).unwrap()[..2], &[0x1f, 0x8b], "the source is gzip");
    let out = dir.join("Plain.glyphcraft");
    let (code, _, stderr) = cli(&["convert", src.to_str().unwrap(), out.to_str().unwrap(), "--indent-json"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(std::fs::read_to_string(&out).unwrap().starts_with("{\n  \"format\""));
}

/// An OpenType font with CFF outlines built from a new document.
fn otf(dir: &Path) -> PathBuf {
    let mut s = Session::with_document();
    let path = dir.join("Font.otf");
    s.execute("file.exportStatic", &json!({"destination": path, "timestamp": 0})).unwrap();
    path
}

fn contains(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn a_cidfontinfo_file_makes_the_result_cid_keyed() {
    let dir = folder("cid");
    let font = otf(&dir);
    let info = dir.join("cidfontinfo");
    std::fs::write(
        &info,
        "FontName (Test-Regular)\nFullName (Test Regular)\nFamilyName (Test)\nWeight (Regular)\nversion (1.0)\nRegistry (Foo)\nOrdering (Bar)\nSupplement 3\nAdobeCopyright (none)\n",
    )
    .unwrap();
    let out = dir.join("Cid.otf");
    assert!(!contains(&std::fs::read(&font).unwrap(), b"Bar"));
    let (code, _, stderr) = cli(&["convert", font.to_str().unwrap(), out.to_str().unwrap(), "--cid-info", info.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let bytes = std::fs::read(&out).unwrap();
    assert!(contains(&bytes, b"Foo") && contains(&bytes, b"Bar"), "the ROS strings are in the CFF table");
}

#[test]
fn compile_cid_keyed_writes_a_cid_keyed_font() {
    let dir = folder("compile-cid");
    let src = source(&dir);
    let out = dir.join("Keyed.otf");
    let (code, _, stderr) = cli(&["compile", src.to_str().unwrap(), "--cid-keyed=Foo-Bar-3", "-o", out.to_str().unwrap(), "--format", "otf"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(contains(&std::fs::read(&out).unwrap(), b"Bar"));
}
