//! Image files follow a document between a UFO's `images/` folder and `<name> images/` beside a
//! `.glyphs` or native file (`image-png`, `image-jpeg`, `roundtrip.lossReport`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_imagery::{MAX_PIXELS, Rgba8, decode_rgba, to_png};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// An empty folder of its own for one test.
fn folder(tag: &str) -> PathBuf {
    let dir = temp_dir("image-carry").join(tag);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn picture(red: u8) -> Vec<u8> {
    to_png(&Rgba8 { width: 2, height: 1, pixels: vec![red, 0, 0, 255, 0, 128, 255, 64] }).unwrap()
}

fn plist(body: &str) -> Vec<u8> {
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n{body}\n</plist>\n"
    )
    .into_bytes()
}

/// A UFO at `path` whose glyphs `a` and `b` show one image, placed differently, with one more
/// image file no glyph names.
fn ufo(path: &Path, image: &[u8]) {
    write(
        &path.join("metainfo.plist"),
        &plist("<dict>\n<key>creator</key>\n<string>org.example</string>\n<key>formatVersion</key>\n<integer>3</integer>\n</dict>"),
    );
    write(
        &path.join("fontinfo.plist"),
        &plist("<dict>\n<key>familyName</key>\n<string>Pictures</string>\n<key>unitsPerEm</key>\n<integer>1000</integer>\n</dict>"),
    );
    write(
        &path.join("glyphs/contents.plist"),
        &plist("<dict>\n<key>a</key>\n<string>a.glif</string>\n<key>b</key>\n<string>b.glif</string>\n</dict>"),
    );
    for (glyph, placed) in [("a", "xScale=\"2\" yScale=\"3\" xOffset=\"30\" yOffset=\"40\""), ("b", "xOffset=\"-7\"")] {
        let glif = format!(
            "<?xml version='1.0' encoding='UTF-8'?>\n<glyph name=\"{glyph}\" format=\"2\">\n  <advance width=\"600\"/>\n  <image fileName=\"photo.png\" {placed}/>\n</glyph>\n"
        );
        write(&path.join(format!("glyphs/{glyph}.glif")), glif.as_bytes());
    }
    write(&path.join("images/photo.png"), image);
    write(&path.join("images/unused.png"), &picture(9));
}

fn open(path: &Path) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    s
}

fn image_of(s: &Session, glyph: &str) -> glyphcraft_engine::model::Image {
    s.font().unwrap().glyph(glyph).unwrap().layers[0].info.image.clone().unwrap()
}

fn path_of(s: &Session, glyph: &str) -> String {
    image_of(s, glyph).path.unwrap()
}

/// The files the losses of a save name as left out.
fn left_out(reply: &Value) -> Vec<String> {
    let losses = reply["losses"].as_array().unwrap();
    losses.iter().flat_map(|l| l["files"].as_array().cloned().unwrap_or_default()).filter_map(|f| f.as_str().map(str::to_string)).collect()
}

#[test]
fn a_ufos_images_go_beside_a_glyphs_file_and_back_into_a_ufo() {
    let dir = folder("round-trip");
    ufo(&dir.join("in/Pictures.ufo"), &picture(200));
    let mut s = open(&dir.join("in/Pictures.ufo"));
    let placed = [image_of(&s, "a").transform, image_of(&s, "b").transform];

    let report = run(&mut s, "file.lossReport", json!({"format": "glyphs"}));
    assert_eq!(left_out(&report), ["images/unused.png"], "{report}");
    assert!(!dir.join("out").exists(), "a report writes nothing");

    let glyphs = dir.join("out/Font.glyphs");
    std::fs::create_dir_all(dir.join("out")).unwrap();
    let saved = run(&mut s, "file.saveAs", json!({"path": glyphs}));
    assert_eq!(left_out(&saved), ["images/unused.png"], "{saved}");
    // Two glyphs, one file.
    let beside: Vec<_> = std::fs::read_dir(dir.join("out/Font images")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(beside, ["photo.png"]);
    assert_eq!(std::fs::read(dir.join("out/Font images/photo.png")).unwrap(), picture(200));
    assert_eq!([path_of(&s, "a"), path_of(&s, "b")], ["Font images/photo.png", "Font images/photo.png"]);

    let mut s = open(&glyphs);
    assert_eq!(path_of(&s, "a"), "Font images/photo.png");
    let back = dir.join("back/Back.ufo");
    std::fs::create_dir_all(dir.join("back")).unwrap();
    let saved = run(&mut s, "file.saveAs", json!({"path": back}));
    assert!(!saved["losses"].to_string().contains("image files"), "{saved}");
    assert_eq!(std::fs::read(back.join("images/photo.png")).unwrap(), picture(200));
    let s = open(&back);
    assert_eq!([path_of(&s, "a"), path_of(&s, "b")], ["photo.png", "photo.png"]);
    assert_eq!([image_of(&s, "a").transform, image_of(&s, "b").transform], placed);
}

/// A Save As that fails after the images were written takes them back.
#[test]
fn a_save_that_fails_leaves_no_images() {
    let dir = folder("failed-save");
    ufo(&dir.join("Pictures.ufo"), &picture(200));
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let mut s = open(&dir.join("Pictures.ufo"));
    // `<name> images` still fits in the 255 bytes a name may have, `<name>.glyphcraft` does not.
    let long = out.join(format!("{}.glyphcraft", "x".repeat(246)));
    assert!(s.execute("file.saveAs", &json!({"path": long})).is_err());
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0, "nothing is left behind");
    assert_eq!(path_of(&s, "a"), "photo.png");
}

#[test]
fn a_taken_name_beside_the_file_gets_a_number_and_the_old_file_stays() {
    let dir = folder("taken");
    ufo(&dir.join("Pictures.ufo"), &picture(200));
    write(&dir.join("Font images/photo.png"), b"someone else's");
    let mut s = open(&dir.join("Pictures.ufo"));
    run(&mut s, "file.saveAs", json!({"path": dir.join("Font.glyphs")}));
    assert_eq!(std::fs::read(dir.join("Font images/photo.png")).unwrap(), b"someone else's");
    assert_eq!(std::fs::read(dir.join("Font images/photo_1.png")).unwrap(), picture(200));
    assert_eq!(path_of(&s, "a"), "Font images/photo_1.png");

    // The same content is used as it is.
    let mut s = open(&dir.join("Pictures.ufo"));
    run(&mut s, "file.saveAs", json!({"path": dir.join("Font.glyphs"), "force": true}));
    assert_eq!(path_of(&s, "a"), "Font images/photo_1.png");
    assert!(!dir.join("Font images/photo_2.png").exists());
}

/// A grey baseline JPEG of 8 × 8 pixels.
fn jpeg() -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x43, 0x00];
    b.extend([1u8; 64]);
    b.extend([0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x11, 0x00]);
    for class in [0x00u8, 0x10] {
        b.extend([0xFF, 0xC4, 0x00, 0x14, class, 0x01]);
        b.extend([0u8; 16]);
    }
    b.extend([0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00, 0x3F, 0xFF, 0xD9]);
    b
}

/// A document never saved, with a JPEG on A and B, a PNG of the same stem on C and a missing file on D.
fn placed_images(dir: &Path) -> Session {
    write(&dir.join("scans/photo.jpg"), &jpeg());
    write(&dir.join("other/photo.png"), &picture(50));
    write(&dir.join("other/gone.png"), &picture(60));
    let mut s = Session::with_document();
    run(&mut s, "glyph.addImage", json!({"files": [dir.join("scans/photo.jpg")], "glyphs": ["A", "B"]}));
    run(&mut s, "glyph.addImage", json!({"files": [dir.join("other/photo.png")], "glyphs": ["C"]}));
    run(&mut s, "glyph.addImage", json!({"files": [dir.join("other/gone.png")], "glyphs": ["D"]}));
    std::fs::remove_file(dir.join("other/gone.png")).unwrap();
    s
}

#[test]
fn placed_images_go_into_a_saved_ufo_as_png_files() {
    let dir = folder("into-ufo");
    let mut s = placed_images(&dir);
    let ufo = dir.join("Font.ufo");
    let saved = run(&mut s, "file.saveAs", json!({"path": ufo}));
    assert!(saved["losses"].to_string().contains("image files, which are not PNG files in the UFO's images folder (1)"), "{saved}");
    assert_eq!([path_of(&s, "A"), path_of(&s, "B"), path_of(&s, "C")], ["photo.png", "photo.png", "photo_1.png"]);
    assert!(path_of(&s, "D").ends_with("gone.png"), "a missing file keeps its path");
    let got = decode_rgba(&std::fs::read(ufo.join("images/photo.png")).unwrap(), MAX_PIXELS).unwrap();
    let want = decode_rgba(&jpeg(), MAX_PIXELS).unwrap();
    assert_eq!((got.width, got.height, got.pixels), (want.width, want.height, want.pixels));
    assert_eq!(std::fs::read(ufo.join("images/photo_1.png")).unwrap(), picture(50));
}

#[test]
fn export_ufo_takes_the_images_and_leaves_the_document_alone() {
    let dir = folder("export");
    let mut s = placed_images(&dir);
    let before = path_of(&s, "A");
    let out = run(&mut s, "file.exportUfo", json!({"destination": dir.join("out")}));
    assert!(out["losses"].to_string().contains("images folder (1)"), "only the missing file: {out}");
    let ufo = PathBuf::from(out["files"][0]["path"].as_str().unwrap());
    assert!(ufo.join("images/photo.png").is_file() && ufo.join("images/photo_1.png").is_file());
    let glif = std::fs::read_to_string(ufo.join("glyphs/C_.glif")).unwrap();
    assert!(glif.contains("fileName=\"photo_1.png\""), "{glif}");
    assert_eq!(path_of(&s, "A"), before);
}

#[test]
fn images_placed_in_an_opened_ufo_go_into_its_images_folder_on_save() {
    let dir = folder("placed-in-ufo");
    let ufo_path = dir.join("Pictures.ufo");
    ufo(&ufo_path, &picture(200));
    // `b` names a file its images folder lacks; one of that name lies beside the UFO.
    std::fs::remove_file(ufo_path.join("images/photo.png")).unwrap();
    let missing = std::fs::read_to_string(ufo_path.join("glyphs/b.glif")).unwrap().replace("photo.png", "gone.png");
    write(&ufo_path.join("glyphs/b.glif"), missing.as_bytes());
    write(&dir.join("gone.png"), &picture(1));
    write(&dir.join("beside.png"), &picture(70));
    write(&dir.join("scans/unused.png"), &picture(80));
    let mut s = open(&ufo_path);
    let add = |s: &mut Session, file: PathBuf| run(s, "glyph.addImage", json!({"files": [file], "glyphs": ["a"]}));

    // Beside the UFO.
    add(&mut s, dir.join("beside.png"));
    assert_eq!(path_of(&s, "a"), "./beside.png");
    let report = run(&mut s, "file.lossReport", json!({}));
    assert!(report["losses"].to_string().contains("images folder (1)"), "only the missing file: {report}");
    let exported = run(&mut s, "file.exportUfo", json!({"destination": dir.join("out")}));
    assert!(exported["losses"].to_string().contains("images folder (1)"), "{exported}");
    let one = PathBuf::from(exported["files"][0]["path"].as_str().unwrap());
    assert_eq!(std::fs::read(one.join("images/beside.png")).unwrap(), picture(70));
    let saved = run(&mut s, "file.save", json!({}));
    assert!(saved["losses"].to_string().contains("images folder (1)"), "{saved}");
    assert_eq!(std::fs::read(ufo_path.join("images/beside.png")).unwrap(), picture(70));
    assert_eq!([path_of(&s, "a"), path_of(&s, "b")], ["beside.png", "gone.png"]);
    assert!(!ufo_path.join("images/gone.png").exists(), "a missing file of the UFO is not taken from beside it");

    // From another folder, under a name the images folder has for another picture.
    add(&mut s, dir.join("scans/unused.png"));
    assert_eq!(path_of(&s, "a"), "scans/unused.png");
    run(&mut s, "file.save", json!({}));
    assert_eq!(std::fs::read(ufo_path.join("images/unused.png")).unwrap(), picture(9));
    assert_eq!(std::fs::read(ufo_path.join("images/unused_1.png")).unwrap(), picture(80));
    assert_eq!(path_of(&open(&ufo_path), "a"), "unused_1.png");

    // An undone step names the file on disk from the folder the UFO was saved into since.
    add(&mut s, dir.join("beside.png"));
    add(&mut s, dir.join("scans/unused.png"));
    std::fs::create_dir_all(dir.join("moved")).unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("moved/Pictures.ufo")}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(path_of(&s, "a"), "../beside.png");
}

#[cfg(unix)]
#[test]
fn an_images_folder_leading_out_of_the_write_root_refuses_the_save() {
    use glyphcraft_engine::file_access::{AutomationRoots, confine};
    let dir = folder("roots");
    ufo(&dir.join("in/Pictures.ufo"), &picture(200));
    std::fs::create_dir_all(dir.join("outside")).unwrap();
    std::os::unix::fs::symlink(dir.join("outside"), dir.join("in/Font images")).unwrap();
    let mut s = open(&dir.join("in/Pictures.ufo"));
    let roots = AutomationRoots::new(Some(&dir.join("in")), Some(&dir.join("in"))).unwrap().unwrap();
    confine(Some(&roots), || {
        let e = s.execute("file.saveAs", &json!({"path": dir.join("in/Font.glyphs")})).unwrap_err().to_string();
        assert!(e.contains("refusing to write"), "{e}");
    });
    assert!(!dir.join("in/Font.glyphs").exists());
    assert_eq!(std::fs::read_dir(dir.join("outside")).unwrap().count(), 0);
    assert_eq!(path_of(&s, "a"), "photo.png");
}
