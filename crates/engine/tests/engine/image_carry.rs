//! Image files follow a document between a UFO's `images/` folder and `<name> images/` beside a
//! `.glyphs` or native file (`image-png`, `image-jpeg`, `roundtrip.lossReport`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::color::AssetStore as _;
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

/// A package is written file by file: wherever that stops, its files are as they were and the images are gone again.
#[test]
fn a_package_save_that_fails_halfway_leaves_neither_glyphs_nor_images() {
    let dir = folder("failed-package");
    ufo(&dir.join("Pictures.ufo"), &picture(200));
    let mut s = open(&dir.join("Pictures.ufo"));
    // A folder with something in it where the package writes a file stops the save there.
    for (blocked, tag) in [("fontinfo.plist", "early"), ("glyphs/b.glyph", "late")] {
        let out = dir.join(tag);
        let package = out.join("Font.glyphspackage");
        for file in ["fontinfo.plist", "glyphs/a.glyph"].into_iter().filter(|file| *file != blocked) {
            write(&package.join(file), b"old");
        }
        write(&package.join(blocked).join("in the way"), b"x");
        assert!(s.execute("file.saveAs", &json!({"path": package, "force": true})).is_err(), "{blocked}");
        assert_eq!(std::fs::read(package.join("glyphs/a.glyph")).unwrap(), b"old", "{blocked}");
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1, "{blocked}: only the package is there");
        assert_eq!(path_of(&s, "a"), "photo.png", "the document stays as it was");
    }
    let (package, images) = (dir.join("late/Font.glyphspackage"), dir.join("late/Font images"));
    std::fs::remove_dir_all(package.join("glyphs/b.glyph")).unwrap();
    run(&mut s, "file.saveAs", json!({"path": package, "force": true}));
    assert_eq!(std::fs::read_dir(images).unwrap().count(), 1);
    let saved = open(&package);
    assert_eq!([path_of(&saved, "a"), path_of(&saved, "b")], ["Font images/photo.png", "Font images/photo.png"]);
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

/// Two UFOs with an image of the same name and other content, and a designspace of them with one
/// instance nearer to the second.
fn designspace(dir: &Path) -> PathBuf {
    ufo(&dir.join("Light.ufo"), &picture(200));
    ufo(&dir.join("Bold.ufo"), &picture(50));
    let source = |file: &str, at: u32| {
        format!(
            "<source filename=\"{file}.ufo\" name=\"{file}\" stylename=\"{file}\"><location><dimension name=\"Weight\" xvalue=\"{at}\"/></location></source>"
        )
    };
    let document = format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">\n<axes><axis tag=\"wght\" name=\"Weight\" minimum=\"400\" maximum=\"700\" default=\"400\"/></axes>\n<sources>{}{}</sources>\n<instances><instance familyname=\"Pictures\" stylename=\"Semi\"><location><dimension name=\"Weight\" xvalue=\"600\"/></location></instance></instances>\n</designspace>\n",
        source("Light", 400),
        source("Bold", 700)
    );
    let path = dir.join("Pictures.designspace");
    write(&path, document.as_bytes());
    path
}

/// The content of the file of `images/` that the first image of `glyph`'s layer of master `at` names.
fn file_of(s: &Session, glyph: &str, at: usize) -> Vec<u8> {
    use glyphcraft_engine::model::{Family, SourceFormat};
    let font = s.font().unwrap();
    let master = &font.masters[at];
    let layer = font.glyph(glyph).unwrap().layer(&master.id).unwrap();
    let name = layer.info.image.as_ref().unwrap().path.clone().unwrap();
    let prefix = match font.source.format {
        SourceFormat::Designspace => format!("{}/", master.extra.get(Family::Designspace, "filename").and_then(|v| v.as_str()).unwrap()),
        _ => String::new(),
    };
    font.files.0.get(&format!("{prefix}images/{name}")).unwrap_or_else(|| panic!("no file {prefix}images/{name}")).to_vec()
}

#[test]
fn an_instance_of_a_designspace_takes_the_image_of_its_nearest_ufo_along() {
    let dir = folder("instances");
    let path = designspace(&dir);
    write(&dir.join("scans/new.png"), &picture(70));
    let mut s = open(&path);
    // Placed since, so not in a UFO yet.
    let bold = s.font().unwrap().masters[1].id.clone();
    run(&mut s, "glyph.addImage", json!({"files": [dir.join("scans/new.png")], "glyphs": ["b"], "layer": bold}));

    run(&mut s, "file.generateInstances", json!({}));
    assert_eq!(file_of(&s, "a", 0), picture(50), "a document never saved");
    assert_eq!(path_of(&s, "a"), "photo_1.png", "the instance's own UFO has another photo.png");

    run(&mut s, "document.activate", json!({"index": 0}));
    let made = run(&mut s, "file.generateInstances", json!({"destination": dir.join("out")}));
    assert_eq!(file_of(&s, "a", 0), picture(50));
    let out = open(Path::new(made["documents"][0]["path"].as_str().unwrap()));
    assert_eq!([file_of(&out, "a", 0), file_of(&out, "b", 0)], [picture(50), picture(70)]);

    // An instance made a master of the designspace shares the first master's UFO.
    run(&mut s, "document.activate", json!({"index": 0}));
    run(&mut s, "font.instance.toMaster", json!({"instance": 0}));
    assert_eq!([0, 1, 2].map(|at| file_of(&s, "a", at)), [picture(200), picture(50), picture(50)]);
}

#[test]
fn a_master_added_from_another_font_takes_its_images_along() {
    let dir = folder("add-master");
    ufo(&dir.join("in/Pictures.ufo"), &picture(200));
    ufo(&dir.join("Other.ufo"), &picture(50));
    let add = |s: &mut Session, font: usize| run(s, "font.master.addFromOtherFont", json!({"sources": [{"font": font, "master": 0}]}));

    // Into a UFO that has another image of that name, and on into a designspace.
    let mut s = open(&dir.join("in/Pictures.ufo"));
    run(&mut s, "file.open", json!({"path": dir.join("Other.ufo")}));
    let made = add(&mut s, 0);
    assert!(!made["warnings"].to_string().contains("image"), "{made}");
    assert_eq!([file_of(&s, "a", 0), file_of(&s, "a", 1)], [picture(50), picture(200)]);
    std::fs::create_dir_all(dir.join("both")).unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("both/Both.designspace")}));
    let both = open(&dir.join("both/Both.designspace"));
    assert_eq!([file_of(&both, "a", 0), file_of(&both, "a", 1)], [picture(50), picture(200)]);

    // Into a document that is no UFO: the files on disk.
    let glyphs = |s: &mut Session| {
        run(s, "file.new", json!({}));
        run(s, "file.saveAs", json!({"path": dir.join("both/New.glyphcraft"), "force": true}));
    };
    let last = |s: &Session| {
        let font = s.font().unwrap();
        let id = font.masters.last().unwrap().id.clone();
        font.glyph("a").unwrap().layer(&id).unwrap().info.image.clone().unwrap().path
    };
    glyphs(&mut s);
    add(&mut s, 0);
    assert_eq!(last(&s).as_deref(), Some("../in/Pictures.ufo/images/photo.png"));

    // A compressed UFO has no files on disk to name.
    let mut s = open(&dir.join("in/Pictures.ufo"));
    run(&mut s, "file.saveAs", json!({"path": dir.join("in/Pictures.ufoz")}));
    glyphs(&mut s);
    let made = add(&mut s, 0);
    assert_eq!(last(&s), None);
    assert!(made["warnings"].to_string().contains("1 image file"), "{made}");
}

#[test]
fn a_master_added_to_a_ufo_names_a_file_on_disk_with_its_folder() {
    let dir = folder("add-from-disk");
    ufo(&dir.join("Pictures.ufo"), &picture(200));
    write(&dir.join("scan.png"), &picture(70));
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({"path": dir.join("Font.glyphcraft")}));
    run(&mut s, "glyph.addImage", json!({"files": [dir.join("scan.png")], "glyphs": ["a"]}));
    assert_eq!(path_of(&s, "a"), "scan.png");
    run(&mut s, "file.open", json!({"path": dir.join("Pictures.ufo")}));
    run(&mut s, "font.master.addFromOtherFont", json!({"sources": [{"font": 0, "master": 0}]}));
    // A bare name would be a file of the UFO's images folder.
    let added = s.font().unwrap().glyph("a").unwrap().layers.last().unwrap().info.image.clone().unwrap();
    assert_eq!(added.path.as_deref(), Some("./scan.png"));
}

#[test]
fn merged_fonts_name_the_images_of_their_ufos_on_disk() {
    use glyphcraft_engine::model::plist::{Number, Value as Plist};
    let dir = folder("merge");
    ufo(&dir.join("Light.ufo"), &picture(200));
    ufo(&dir.join("Bold.ufo"), &picture(50));
    let mut s = Session::new();
    for (name, weight) in [("Light.ufo", 300), ("Bold.ufo", 700)] {
        run(&mut s, "file.open", json!({"path": dir.join(name)}));
        s.edit("weight", |f| {
            std::sync::Arc::make_mut(&mut f.info).params.set("weightClass", Plist::Number(Number::int(weight)));
            Ok(())
        })
        .unwrap();
    }
    let paths: Vec<_> = s.documents().iter().map(|d| d.path.clone().unwrap()).collect();
    let made = run(&mut s, "font.mergeFontsToMasters", json!({"fonts": paths}));
    assert_eq!(made["warnings"], json!([]));
    let layers = &s.font().unwrap().glyph("a").unwrap().layers;
    let shown: Vec<_> = layers.iter().map(|l| std::fs::read(l.info.image.as_ref().unwrap().path.as_ref().unwrap()).unwrap()).collect();
    assert_eq!(shown, [picture(200), picture(50)]);
}

#[test]
fn instances_of_a_native_document_that_was_a_designspace_are_native_files() {
    let dir = folder("native-instances");
    let mut s = open(&designspace(&dir));
    std::fs::create_dir_all(dir.join("native")).unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("native/Font.glyphcraft"), "force": true}));
    let made = run(&mut s, "file.generateInstances", json!({"destination": dir.join("out"), "open": false}));
    let path = PathBuf::from(made["documents"][0]["path"].as_str().unwrap());
    assert_eq!(path.extension().unwrap(), "glyphcraft", "the format the document is saved in");
    assert!(open(&path).font().unwrap().glyph("a").is_some());
}

/// What the session reads for the image of `glyph`'s layer of master `at`.
fn shown(s: &Session, glyph: &str, at: usize) -> Option<Vec<u8>> {
    let font = s.font().unwrap();
    let layer = font.glyph(glyph).unwrap().layer(&font.masters[at].id).unwrap();
    let path = layer.info.image.as_ref().unwrap().path.as_deref().unwrap();
    let seen = s.files_seen();
    let file = seen.on_layer(&layer.master, path);
    let bytes = seen.read(&file).ok().map(|b| b.to_vec());
    assert_eq!(bytes, s.assets().read(&file).ok().map(|b| b.to_vec()));
    assert_eq!(bytes.is_some(), seen.exists(&file) && seen.version(&file).is_some());
    bytes
}

fn info(s: &mut Session, glyph: &str, at: usize) -> Value {
    let layer = s.font().unwrap().masters[at].id.clone();
    run(s, "image.getInfo", json!({"glyph": glyph, "layer": layer}))["image"].clone()
}

#[test]
fn each_ufo_of_a_designspace_shows_its_own_image_of_one_name() {
    let dir = folder("shown-designspace");
    let path = designspace(&dir);
    write(&dir.join("photo.png"), &picture(1));
    let mut s = open(&path);
    assert_eq!([shown(&s, "a", 0), shown(&s, "a", 1)], [Some(picture(200)), Some(picture(50))]);
    for (at, ufo) in ["Light.ufo", "Bold.ufo"].iter().enumerate() {
        let image = info(&mut s, "a", at);
        assert_eq!((image["path"].as_str(), image["resolved"].as_bool(), image["pixelWidth"].as_u64()), (Some("photo.png"), Some(true), Some(2)));
        assert_eq!(Path::new(image["file"].as_str().unwrap()), dir.join(ufo).join("images/photo.png"));
    }

    // A save leaves the files where they are.
    run(&mut s, "image.setTransform", json!({"glyph": "a", "x": 5}));
    run(&mut s, "file.save", json!({}));
    for (ufo, red) in [("Light.ufo", 200), ("Bold.ufo", 50)] {
        let images = dir.join(ufo).join("images");
        assert_eq!(std::fs::read(images.join("photo.png")).unwrap(), picture(red));
        assert_eq!(std::fs::read_dir(images).unwrap().count(), 2, "{ufo}");
    }
    assert_eq!(std::fs::read(dir.join("photo.png")).unwrap(), picture(1));
    assert_eq!([shown(&s, "a", 0), shown(&s, "a", 1)], [Some(picture(200)), Some(picture(50))]);
    assert_eq!(path_of(&s, "a"), "photo.png");
}

#[test]
fn each_ufo_of_a_designspace_traces_its_own_image() {
    let dir = folder("traced-designspace");
    let path = designspace(&dir);
    let plain = |tone: u8| to_png(&Rgba8 { width: 64, height: 64, pixels: [tone, tone, tone, 255].repeat(64 * 64) }).unwrap();
    write(&dir.join("Light.ufo/images/photo.png"), &plain(0));
    write(&dir.join("Bold.ufo/images/photo.png"), &plain(255));
    let mut s = open(&path);
    let masters: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    let mut traced = |layer: &str| run(&mut s, "image.getTracedOutline", json!({"glyph": "a", "layer": layer}));
    let (light, bold) = (traced(&masters[0]), traced(&masters[1]));
    assert_eq!((light["contours"].as_u64(), bold["reason"].as_str()), (Some(1), Some("empty")), "{light} {bold}");
}

#[test]
fn an_image_its_ufo_lacks_is_looked_up_beside_the_ufo() {
    let dir = folder("shown-beside");
    let path = dir.join("Pictures.ufo");
    ufo(&path, &picture(200));
    write(&dir.join("photo.png"), &picture(1));
    assert_eq!(shown(&open(&path), "a", 0), Some(picture(200)));

    std::fs::remove_file(path.join("images/photo.png")).unwrap();
    // A link in the folder is no file of the UFO, wherever it leads.
    #[cfg(unix)]
    {
        write(&dir.join("elsewhere/other.png"), &picture(77));
        std::os::unix::fs::symlink(dir.join("elsewhere/other.png"), path.join("images/photo.png")).unwrap();
    }
    assert_eq!(shown(&open(&path), "a", 0), Some(picture(1)));

    std::fs::remove_file(dir.join("photo.png")).unwrap();
    let mut s = open(&path);
    assert_eq!(shown(&s, "a", 0), None);
    let image = info(&mut s, "a", 0);
    assert_eq!(image["resolved"].as_bool(), Some(false));
    assert!(image["problem"].as_str().unwrap().contains("`photo.png`"), "{image}");
}

#[test]
fn only_a_bare_name_is_a_file_of_the_ufo() {
    let dir = folder("bare-names");
    let s = open(&designspace(&dir));
    let store = s.assets();
    let light = s.font().unwrap().masters[0].id.clone();
    let outside = dir.join("photo.png");
    let others = ["", ".", "..", "gone.png", "./photo.png", "../photo.png", "../images/photo.png", "..\\photo.png", "images/photo.png"];
    for path in others.into_iter().chain(["Bold.ufo/images/photo.png", outside.to_str().unwrap()]) {
        assert_eq!(store.on_layer(&light, path), path);
    }
    assert_eq!(store.on_layer("no such master", "photo.png"), "photo.png");
    assert_ne!(store.on_layer(&light, "photo.png"), "photo.png");
}

#[test]
fn an_image_changed_in_the_ufo_shows_once_the_change_is_taken_in() {
    let dir = folder("taken-in");
    let path = dir.join("Pictures.ufo");
    ufo(&path, &picture(200));
    let mut s = open(&path);
    let number = |s: &Session| s.files_seen().number();
    let before = number(&s);
    assert_eq!(shown(&s, "a", 0), Some(picture(200)));
    write(&path.join("images/photo.png"), &picture(70));
    s.look_again();
    assert_eq!((shown(&s, "a", 0), number(&s)), (Some(picture(200)), before), "the document holds the file it read");
    run(&mut s, "file.reviewExternalChanges", json!({"accept": "all"}));
    assert_eq!(shown(&s, "a", 0), Some(picture(70)));
    assert_ne!(number(&s), before);
}

/// What the color drawing of `a` shows at `at` on the axis, and on instance 0.
fn between(s: &mut Session, at: f64) -> [Option<Vec<u8>>; 2] {
    use glyphcraft_engine::prelude::SessionInterpExt;
    let glyphs = ["a".to_string()];
    let views = [s.location_color_view(&[at], &glyphs).unwrap(), s.instance_color_view(0, &glyphs).unwrap()];
    let seen = s.files_seen();
    views.map(|view| {
        let layer = view.glyph("a").unwrap().layers.iter().find(|l| glyphcraft_engine::color::layers::kind(l).is_some()).unwrap();
        let path = layer.info.image.as_ref().unwrap().path.as_deref().unwrap();
        seen.read(&seen.on_layer(&layer.master, path)).ok().map(|b| b.to_vec())
    })
}

#[test]
fn a_color_drawing_between_masters_shows_the_image_of_its_own_ufo() {
    use glyphcraft_engine::color::layers::{ColorLayerKind, with_kind};
    let dir = folder("between-masters");
    let path = designspace(&dir);
    write(&dir.join("photo.png"), &picture(1));
    let mut s = open(&path);
    s.edit("iColor layers", |font| {
        let masters: Vec<String> = font.masters.iter().map(|m| m.id.clone()).collect();
        let mut glyph = font.glyph_mut("a")?;
        for master in masters {
            let mut layer = glyph.layer(&master).unwrap().clone();
            layer.id = format!("{master}-icolor");
            layer.info.attrs = with_kind(&layer.info.attrs, Some(ColorLayerKind::IColor(64)));
            glyph.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    // The origin's image goes with every place between the masters.
    assert_eq!(between(&mut s, 500.0), [Some(picture(200)), Some(picture(200))]);

    // In a native file a bare name is a file beside it, whatever UFO the font was read from.
    std::fs::create_dir_all(dir.join("native")).unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("native/Font.glyphcraft"), "force": true}));
    assert_eq!(between(&mut s, 500.0), [Some(picture(200)), Some(picture(200))]);
    write(&dir.join("native/photo.png"), &picture(70));
    let light = format!("{}-icolor", s.font().unwrap().masters[0].id);
    run(&mut s, "layer.setIColorImage", json!({"glyph": "a", "layer": light, "path": "photo.png"}));
    assert_eq!(between(&mut s, 500.0), [Some(picture(70)), Some(picture(70))]);
}

#[test]
fn a_detached_document_reads_the_images_its_window_reads() {
    let dir = folder("detached");
    let path = dir.join("Pictures.ufo");
    let plain = |tone: u8| to_png(&Rgba8 { width: 64, height: 64, pixels: [tone, tone, tone, 255].repeat(64 * 64) }).unwrap();
    ufo(&path, &plain(0));
    let mut s = open(&path);
    let traced = |s: &mut Session| {
        let mut away = glyphcraft_engine::Session::from(s.detached().unwrap().session());
        let [here, there] = [s, &mut away].map(|s| run(s, "image.getTracedOutline", json!({"glyph": "a"})));
        assert_eq!(here, there);
        (here["contours"].as_u64(), here["reason"].as_str().map(str::to_string))
    };
    assert_eq!(traced(&mut s), (Some(1), None));

    // Saved as a native file, a bare name is a file beside it, not the one of that name the UFO had.
    std::fs::create_dir_all(dir.join("native")).unwrap();
    run(&mut s, "file.saveAs", json!({"path": dir.join("native/Font.glyphcraft"), "force": true}));
    write(&dir.join("native/photo.png"), &plain(255));
    run(&mut s, "glyph.addImage", json!({"files": [dir.join("native/photo.png")], "glyphs": ["a"]}));
    assert_eq!(path_of(&s, "a"), "photo.png");
    assert_eq!(traced(&mut s), (Some(0), Some("empty".to_string())));
}

/// Two UFOs with another picture under one name: what leaves one of them keeps its own.
#[test]
fn a_picture_of_a_ufo_stays_its_own_in_an_instance_and_in_another_ufo() {
    let dir = folder("one-name");
    ufo(&dir.join("Light.ufo"), &picture(200));
    ufo(&dir.join("Bold.ufo"), &picture(10));
    write(
        &dir.join("Pictures.designspace"),
        br#"<?xml version='1.0' encoding='UTF-8'?>
<designspace format="4.1">
  <axes><axis tag="wght" name="Weight" minimum="100" maximum="900" default="100"/></axes>
  <sources>
    <source filename="Light.ufo" name="Light"><location><dimension name="Weight" xvalue="100"/></location></source>
    <source filename="Bold.ufo" name="Bold"><location><dimension name="Weight" xvalue="900"/></location></source>
  </sources>
  <instances><instance familyname="Pictures" stylename="Medium" name="Pictures Medium"><location><dimension name="Weight" xvalue="500"/></location></instance></instances>
</designspace>"#,
    );
    let mut s = open(&dir.join("Pictures.designspace"));
    let out = dir.join("a.svg");
    let made = run(&mut s, "file.exportWindowContents", json!({"text": "/a", "format": "svg", "images": true, "instance": 0, "path": out}));
    let svg = std::fs::read_to_string(&out).unwrap();
    assert!(svg.contains("<image") && !made["warnings"].to_string().contains("image"), "{made}");

    let mut s = open(&dir.join("Light.ufo"));
    run(&mut s, "file.open", json!({"path": dir.join("Bold.ufo")}));
    s.set_active(0).unwrap();
    s.edit("image", |font| {
        let image = glyphcraft_engine::model::Image { path: Some("photo.png".into()), ..Default::default() };
        font.glyph_mut("a")?.layers[0].shapes.push(glyphcraft_engine::model::Shape::Image(Box::new(image)));
        Ok(())
    })
    .unwrap();
    let row = json!({"category": "glyph", "key": "a"});
    run(&mut s, "compareFonts.useLeft", json!({"left": {"document": 0}, "right": {"document": 1}, "row": row}));
    let font = &s.documents()[1].font;
    let layer = &font.glyph("a").unwrap().layers[0];
    let Some(glyphcraft_engine::model::Shape::Image(image)) = layer.shapes.last() else { panic!("no image came") };
    let name = image.path.as_deref().unwrap();
    assert_eq!(font.files.0[&format!("images/{name}")].as_ref(), picture(200));
    // The receiving glyph's own picture is still its own.
    assert_eq!(layer.info.image.as_ref().unwrap().path.as_deref(), Some("photo.png"));
    assert_eq!(font.files.0["images/photo.png"].as_ref(), picture(10));
}
