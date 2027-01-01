//! Links between images and their files: relinking, files that changed, copies in the font, and safety copies with images.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::links::PACKED;
use glyphcraft_engine::model::{Image, Transform};
use glyphcraft_engine::recovery::{Copies, INTERVAL};
use glyphcraft_imagery::{Rgba8, to_png};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn folder(tag: &str) -> PathBuf {
    let dir = temp_dir("linked-images").join(tag);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A picture of its own for each `red`.
fn picture(red: u8, side: u32) -> Vec<u8> {
    to_png(&Rgba8 { width: side, height: side, pixels: [red, 0, 0, 255].repeat((side * side) as usize) }).unwrap()
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A new font, which has the glyphs a to z, saved at `dir`/Font.glyphcraft.
fn font(dir: &Path, format: &str) -> Session {
    let mut s = Session::with_document();
    std::fs::create_dir_all(dir).unwrap();
    run(&mut s, "file.saveAs", json!({ "path": dir.join("Font.glyphcraft"), "format": format }));
    s
}

fn add(s: &mut Session, glyph: &str, file: &Path, side: &str) {
    run(s, "glyph.addImage", json!({ "files": [file], "glyphs": [glyph], "side": side }));
}

fn image(s: &Session, glyph: &str, side: &str) -> Image {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layers[0].clone();
    if side == "background" { layer.info.background.clone().unwrap().image.unwrap() } else { layer.info.image.clone().unwrap() }
}

fn path(s: &Session, glyph: &str) -> String {
    image(s, glyph, "foreground").path.unwrap()
}

fn scale(image: &Image) -> (f64, f64) {
    match image.transform {
        Transform::Decomposed { scale, .. } => scale,
        Transform::Matrix([a, _, _, d, ..]) => (a, d),
    }
}

/// The name and the state of each link.
fn states(s: &mut Session) -> Vec<(String, String)> {
    let links = run(s, "links.list", json!({}));
    let text = |one: &Value, key: &str| one[key].as_str().unwrap().to_owned();
    links["links"].as_array().unwrap().iter().map(|one| (text(one, "name"), text(one, "state"))).collect()
}

fn ok(name: &str) -> (String, String) {
    (name.to_owned(), "ok".to_owned())
}

/// The bytes the font gets for the image of `glyph`.
fn shown(s: &Session, glyph: &str) -> Vec<u8> {
    let master = s.font().unwrap().glyph(glyph).unwrap().layers[0].master.clone();
    let assets = s.assets();
    let path = path(s, glyph);
    let stored = assets.on_layer(&master, &path).into_owned();
    assets.read(&stored).unwrap().to_vec()
}

#[test]
fn relink_reaches_every_image_of_a_file_as_one_step() {
    let dir = folder("relink");
    let scan = dir.join("scans/page.png");
    write(&scan, &picture(1, 4));
    let mut s = font(&dir, "glyphcraftfolder");
    add(&mut s, "a", &scan, "foreground");
    add(&mut s, "a", &scan, "background");
    add(&mut s, "b", &scan, "foreground");
    run(&mut s, "image.setCrop", json!({ "glyph": "a", "rect": [1, 2, 2, 1] }));
    run(&mut s, "image.lock", json!({ "glyph": "a" }));
    run(&mut s, "glyph.toggleLocked", json!({ "glyphs": ["b"], "locked": true }));
    let before = s.font().unwrap().clone();
    let old = scale(&image(&s, "a", "foreground"));

    // The same page with twice the pixels.
    std::fs::remove_file(&scan).unwrap();
    let new = dir.join("new/page again.png");
    write(&new, &picture(1, 8));
    assert_eq!(states(&mut s), [("page.png".to_owned(), "missing".to_owned())]);
    let reply = run(&mut s, "links.relink", json!({ "link": "page.png", "to": new }));
    assert_eq!(reply["relinked"][0]["glyphs"], 2, "{reply}");

    for (glyph, side) in [("a", "foreground"), ("a", "background"), ("b", "foreground")] {
        let image = image(&s, glyph, side);
        // From inside the folder that the font is.
        assert_eq!(image.path.as_deref(), Some("../new/page again.png"));
        assert_eq!(scale(&image), (old.0 / 2.0, old.1 / 2.0));
    }
    assert_eq!(image(&s, "a", "foreground").stored_crop(), Some([2.0, 4.0, 4.0, 2.0]));
    assert_eq!(states(&mut s), [ok("page again.png")]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*s.font().unwrap(), before);

    // The font and the picture move together.
    run(&mut s, "edit.redo", json!({}));
    run(&mut s, "file.save", json!({}));
    let moved = folder("relink-moved").join("job");
    std::fs::rename(&dir, &moved).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": moved.join("Font.glyphcraft") }));
    assert_eq!(states(&mut s), [ok("page again.png")]);
    assert_eq!(shown(&s, "a"), picture(1, 8));
}

#[test]
fn relink_finds_other_missing_files_and_never_guesses_between_two() {
    let dir = folder("others");
    let mut s = font(&dir, "glyphcraftfolder");
    // Two of one name, one that will lie elsewhere, and two of one name that will be one file.
    let files = ["1/p.png", "2/p.png", "q.png", "x/r.png", "y/r.png"];
    for (at, (file, glyph)) in files.into_iter().zip(["a", "b", "c", "d", "e"]).enumerate() {
        let file = dir.join("scans").join(file);
        write(&file, &picture(at as u8, 2));
        add(&mut s, glyph, &file, "foreground");
    }
    std::fs::remove_dir_all(dir.join("scans")).unwrap();
    for (red, file) in [(0, "1/p.png"), (1, "2/p.png"), (2, "1/q.png"), (3, "1/r.png")] {
        write(&dir.join("moved").join(file), &picture(red, 2));
    }
    let link = path(&s, "a");
    let reply = run(&mut s, "links.relink", json!({ "link": link, "to": dir.join("moved/1/p.png") }));
    assert_eq!(reply["stillMissing"], json!(["r.png", "r.png"]), "{reply}");
    assert_eq!([path(&s, "a"), path(&s, "b"), path(&s, "c")], ["../moved/1/p.png", "../moved/2/p.png", "../moved/1/q.png"]);
    assert_eq!([path(&s, "d"), path(&s, "e")], ["../scans/x/r.png", "../scans/y/r.png"]);
}

#[test]
fn a_file_that_changed_is_told_and_taken_in_by_update() {
    let dir = folder("changed");
    let scan = dir.join("page.png");
    write(&scan, &picture(1, 4));
    let mut s = font(&dir, "glyphcraftfolder");
    add(&mut s, "a", &scan, "foreground");
    run(&mut s, "image.setCrop", json!({ "glyph": "a", "rect": [1, 1, 2, 2] }));
    let old = scale(&image(&s, "a", "foreground"));
    run(&mut s, "file.save", json!({}));
    write(&scan, &picture(2, 8));

    // Also when the font is opened after the change.
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": dir.join("Font.glyphcraft") }));
    assert_eq!(states(&mut s), [("page.png".to_owned(), "changed".to_owned())]);
    run(&mut s, "links.update", json!({}));
    let now = image(&s, "a", "foreground");
    assert_eq!((now.stored_crop(), scale(&now)), (Some([2.0, 2.0, 4.0, 4.0]), (old.0 / 2.0, old.1 / 2.0)));
    assert_eq!(states(&mut s), [ok("page.png")]);
}

#[test]
fn copies_in_the_folder_of_a_font_replace_nothing_and_move_with_it() {
    let dir = folder("copies");
    let mut s = font(&dir.join("font"), "glyphcraftfolder");
    for (glyph, red) in [("a", 1), ("b", 2)] {
        let file = dir.join(glyph).join("p.png");
        write(&file, &picture(red, 2));
        add(&mut s, glyph, &file, "foreground");
    }
    let images = dir.join("font/Font.glyphcraft/images");
    write(&images.join("p.png"), b"something else");
    let reply = run(&mut s, "links.copyToFontFolder", json!({}));
    assert_eq!(reply["copied"].as_array().unwrap().len(), 2, "{reply}");
    assert_eq!(std::fs::read(images.join("p.png")).unwrap(), b"something else");
    run(&mut s, "file.save", json!({}));

    std::fs::remove_dir_all(dir.join("a")).unwrap();
    std::fs::remove_dir_all(dir.join("b")).unwrap();
    std::fs::rename(dir.join("font"), dir.join("moved")).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": dir.join("moved/Font.glyphcraft") }));
    assert_eq!([shown(&s, "a"), shown(&s, "b")], [picture(1, 2), picture(2, 2)]);
}

#[test]
fn a_copy_that_fails_takes_back_what_it_wrote() {
    let dir = folder("failed");
    let mut s = font(&dir, "glyphcraftfolder");
    for (glyph, name) in [("a", "one.png"), ("b", "two.png")] {
        write(&dir.join(name), &picture(1, 2));
        add(&mut s, glyph, &dir.join(name), "foreground");
    }
    std::fs::remove_file(dir.join("two.png")).unwrap();
    let before = s.font().unwrap().clone();
    s.execute("links.copyToFontFolder", &json!({ "links": ["one.png", "two.png"] })).unwrap_err();
    assert!(!dir.join("Font.glyphcraft/images").exists());
    assert_eq!(*s.font().unwrap(), before);
    // Without a list the one that is there is copied, and the other one named.
    let reply = run(&mut s, "links.copyToFontFolder", json!({}));
    assert_eq!((reply["copied"][0]["name"].as_str(), reply["skipped"][0]["name"].as_str()), (Some("one.png"), Some("two.png")), "{reply}");
}

#[test]
fn a_single_file_holds_its_copies_and_a_folder_gets_them_back() {
    let dir = folder("packed");
    let mut s = font(&dir, "glyphcraft");
    for (glyph, red) in [("a", 1), ("b", 2)] {
        let file = dir.join(glyph).join("p.png");
        write(&file, &picture(red, 2));
        add(&mut s, glyph, &file, "foreground");
    }
    run(&mut s, "links.copyToFontFolder", json!({}));
    run(&mut s, "file.save", json!({}));
    std::fs::remove_dir_all(dir.join("a")).unwrap();
    std::fs::remove_dir_all(dir.join("b")).unwrap();

    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": dir.join("Font.glyphcraft") }));
    assert!(path(&s, "a").starts_with(PACKED));
    assert_eq!(states(&mut s), [ok("p.png"), ok("p_1.png")]);
    let all = [picture(1, 2), picture(2, 2)];
    assert_eq!([shown(&s, "a"), shown(&s, "b")], all);

    let other = dir.join("out/Folder.glyphcraft");
    std::fs::create_dir_all(dir.join("out")).unwrap();
    run(&mut s, "file.saveAs", json!({ "path": other, "format": "glyphcraftfolder" }));
    assert_eq!(std::fs::read_dir(other.join("images")).unwrap().count(), 2);
    assert!(!path(&s, "a").starts_with(PACKED));
    assert_eq!([shown(&s, "a"), shown(&s, "b")], all);

    run(&mut s, "file.saveAs", json!({ "path": dir.join("out/Single.glyphcraft"), "format": "glyphcraft" }));
    std::fs::remove_dir_all(&other).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": dir.join("out/Single.glyphcraft") }));
    assert_eq!([shown(&s, "a"), shown(&s, "b")], all);
}

/// A font in a single file that holds `images`, one for each glyph, whose files are gone.
fn holding(dir: &Path, images: &[(&str, &str, Vec<u8>)]) -> Session {
    let mut s = font(dir, "glyphcraft");
    for (glyph, name, bytes) in images {
        let file = dir.join("in").join(name);
        write(&file, bytes);
        add(&mut s, glyph, &file, "foreground");
    }
    run(&mut s, "links.copyToFontFolder", json!({}));
    run(&mut s, "file.save", json!({}));
    let _ = std::fs::remove_dir_all(dir.join("in"));
    s
}

fn svg() -> Vec<u8> {
    b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"><rect width=\"3\" height=\"2\"/></svg>".to_vec()
}

#[test]
fn a_ufo_gets_every_image_a_font_holds() {
    let images = [("a", "p.png", picture(1, 2)), ("b", "drawing.svg", svg())];
    let dir = folder("to-ufo");
    std::fs::create_dir_all(dir.join("out")).unwrap();
    let mut s = holding(&dir, &images);
    let ufo = dir.join("out/Font.ufo");
    run(&mut s, "file.saveAs", json!({ "path": ufo, "version": 3 }));
    assert_eq!([shown(&s, "a"), shown(&s, "b")], [picture(1, 2), svg()]);
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": ufo }));
    assert_eq!([shown(&s, "a"), shown(&s, "b")], [picture(1, 2), svg()]);

    // UFO 2 has no images: the files are kept beside it.
    let mut s = holding(&dir.join("two"), &images);
    run(&mut s, "file.saveAs", json!({ "path": dir.join("out/Two.ufo"), "version": 2 }));
    for (_, name, bytes) in images {
        assert_eq!(std::fs::read(dir.join("out/Two images").join(name)).unwrap(), bytes);
    }
}

#[test]
fn a_save_without_a_place_for_an_image_is_refused_and_loses_nothing() {
    let dir = folder("no-place");
    let mut s = holding(&dir, &[("a", "drawing.svg", svg())]);
    let before = s.font().unwrap().clone();
    std::fs::create_dir_all(dir.join("out")).unwrap();
    // A file where the folder for the images has to be.
    write(&dir.join("out/Font images"), b"in the way");
    s.execute("file.saveAs", &json!({ "path": dir.join("out/Font.ufo") })).unwrap_err();
    assert!(!dir.join("out/Font.ufo").exists());
    assert_eq!(*s.font().unwrap(), before);
    assert_eq!(shown(&s, "a"), svg());
}

#[test]
fn undo_after_copies_gives_the_links_back_and_redo_the_copies() {
    let dir = folder("undo");
    let scan = dir.join("scans/p.png");
    write(&scan, &picture(1, 2));
    let mut s = font(&dir, "glyphcraft");
    add(&mut s, "a", &scan, "foreground");
    let linked = path(&s, "a");
    run(&mut s, "links.copyToFontFolder", json!({}));
    run(&mut s, "file.save", json!({}));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "file.save", json!({}));
    assert_eq!((path(&s, "a"), shown(&s, "a")), (linked, picture(1, 2)));
    run(&mut s, "edit.redo", json!({}));
    run(&mut s, "file.save", json!({}));
    std::fs::remove_file(&scan).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": dir.join("Font.glyphcraft") }));
    assert_eq!(shown(&s, "a"), picture(1, 2));
}

#[test]
fn a_pasted_glyph_brings_its_own_image() {
    let dir = folder("paste");
    let mut s = holding(&dir.join("from"), &[("a", "p.png", picture(1, 2))]);
    let text = run(&mut s, "edit.copy", json!({ "glyphs": ["a"] }))["json"].clone();
    // The save leaves out what no glyph names.
    run(&mut s, "glyph.removeGlyph", json!({ "glyphs": ["a"] }));
    run(&mut s, "file.save", json!({}));
    assert!(s.font().unwrap().files.0.keys().all(|key| !key.starts_with(PACKED)));
    run(&mut s, "edit.paste", json!({ "text": text }));
    assert_eq!(shown(&s, "a"), picture(1, 2));

    // Another font has an image of that name.
    run(&mut s, "file.open", json!({ "path": holding(&dir.join("to"), &[("b", "p.png", picture(2, 2))]).active().unwrap().path }));
    let pasted = run(&mut s, "edit.paste", json!({ "text": text }))["glyphs"][0].as_str().unwrap().to_owned();
    assert_eq!([shown(&s, &pasted), shown(&s, "b")], [picture(1, 2), picture(2, 2)]);
}

#[test]
fn a_cut_picture_whose_file_had_changed_comes_back() {
    let dir = folder("stale");
    let scan = dir.join("page.png");
    write(&scan, &picture(1, 2));
    let mut s = font(&dir, "glyphcraftfolder");
    add(&mut s, "a", &scan, "foreground");
    run(&mut s, "links.copyToFontFolder", json!({}));
    run(&mut s, "file.save", json!({}));
    // Another program changes the copy, and nobody updates the link.
    write(&dir.join("Font.glyphcraft/images/page.png"), &picture(2, 2));
    run(&mut s, "file.saveAs", json!({ "path": dir.join("Single.glyphcraft"), "format": "glyphcraft" }));
    assert_eq!(shown(&s, "a"), picture(2, 2));
    let text = run(&mut s, "edit.cut", json!({ "glyph": "a", "image": true }))["json"].clone();
    run(&mut s, "file.save", json!({}));
    run(&mut s, "edit.paste", json!({ "glyph": "a", "text": text }));
    assert_eq!(shown(&s, "a"), picture(2, 2));
    assert_eq!(states(&mut s), [("page.png".to_owned(), "changed".to_owned())]);
}

#[test]
fn a_reverted_glyph_gets_back_the_image_the_font_held() {
    let dir = folder("revert");
    let mut s = holding(&dir, &[("a", "p.png", picture(1, 2))]);
    let (link, other) = (path(&s, "a"), dir.join("other/p.png"));
    write(&other, &picture(2, 2));
    run(&mut s, "links.relink", json!({ "link": link, "to": other }));
    // Now another file has the name.
    add(&mut s, "b", &other, "foreground");
    run(&mut s, "links.copyToFontFolder", json!({}));
    run(&mut s, "file.revertGlyph", json!({ "glyphs": ["a"] }));
    assert_eq!([shown(&s, "a"), shown(&s, "b")], [picture(1, 2), picture(2, 2)]);
    run(&mut s, "file.save", json!({}));
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": dir.join("Font.glyphcraft") }));
    assert_eq!([shown(&s, "a"), shown(&s, "b")], [picture(1, 2), picture(2, 2)]);
}

/// Two UFOs of a designspace, whose glyph a shows an image `p.png` of its own in each.
fn two_ufos(dir: &Path) -> PathBuf {
    let plist = |body: &str| {
        format!(
            "<?xml version='1.0' encoding='UTF-8'?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>{body}</dict>\n</plist>\n"
        )
    };
    let mut sources = String::new();
    for (name, at, red) in [("Light", 400, 1), ("Bold", 700, 2)] {
        let ufo = dir.join(format!("{name}.ufo"));
        write(
            &ufo.join("metainfo.plist"),
            plist("<key>creator</key><string>org.example</string><key>formatVersion</key><integer>3</integer>").as_bytes(),
        );
        write(
            &ufo.join("fontinfo.plist"),
            plist("<key>familyName</key><string>Pair</string><key>unitsPerEm</key><integer>1000</integer>").as_bytes(),
        );
        write(&ufo.join("glyphs/contents.plist"), plist("<key>a</key><string>a.glif</string>").as_bytes());
        let glif = "<?xml version='1.0' encoding='UTF-8'?>\n<glyph name=\"a\" format=\"2\">\n<advance width=\"600\"/>\n<image fileName=\"p.png\"/>\n</glyph>\n";
        write(&ufo.join("glyphs/a.glif"), glif.as_bytes());
        write(&ufo.join("images/p.png"), &picture(red, 2));
        sources.push_str(&format!("<source filename=\"{name}.ufo\" name=\"{name}\" stylename=\"{name}\"><location><dimension name=\"Weight\" xvalue=\"{at}\"/></location></source>"));
    }
    let path = dir.join("Pair.designspace");
    let axes = "<axes><axis tag=\"wght\" name=\"Weight\" minimum=\"400\" maximum=\"700\" default=\"400\"/></axes>";
    write(
        &path,
        format!("<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">{axes}<sources>{sources}</sources></designspace>\n").as_bytes(),
    );
    path
}

#[test]
fn relink_never_takes_the_image_of_another_ufo_with_that_name() {
    let dir = folder("two-ufos");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": two_ufos(&dir) }));
    let new = dir.join("new.png");
    write(&new, &picture(3, 2));
    let links = run(&mut s, "links.list", json!({}))["links"].clone();
    assert_eq!(links.as_array().unwrap().len(), 2, "{links}");
    let before = s.font().unwrap().clone();
    s.execute("links.relink", &json!({ "link": "p.png", "to": new })).unwrap_err();
    assert_eq!(*s.font().unwrap(), before);

    let bold = &before.masters[1].id;
    let of_bold = links.as_array().unwrap().iter().find(|link| link["glyphs"][0]["master"] == json!(bold)).unwrap();
    run(&mut s, "links.relink", json!({ "link": of_bold["link"], "to": new }));
    let after = s.font().unwrap();
    let layer = |font: &glyphcraft_engine::model::Font, master: &str| font.glyph("a").unwrap().layer(master).unwrap().info.image.clone().unwrap();
    assert_eq!(layer(after, &before.masters[0].id), layer(&before, &before.masters[0].id));
    assert!(layer(after, bold).path.unwrap().ends_with("new.png"));
}

/// Ticks at `now` until the copies that are due are written.
fn copied(s: &mut Session, now: f64) {
    for _ in 0..1_000 {
        if s.recovery_tick(now, false).next.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the safety copies were not written");
}

#[test]
fn safety_copies_write_the_images_a_font_holds_once() {
    let dir = folder("safety");
    let file = dir.join("p.png");
    write(&file, &picture(1, 16));
    let mut s = Session::with_document();
    add(&mut s, "c", &file, "foreground");
    run(&mut s, "links.copyToFontFolder", json!({}));
    std::fs::remove_file(&file).unwrap();

    let copies = dir.join("copies");
    s.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
    let pictures = || std::fs::read_dir(copies.join("pictures")).map_or(0, |read| read.count());
    let step = INTERVAL.as_secs_f64() + 1.0;
    s.recovery_tick(0.0, false);
    copied(&mut s, step);
    run(&mut s, "glyph.newGlyph", json!({ "name": "later" }));
    copied(&mut s, 3.0 * step);
    let font = Arc::clone(&s.active().unwrap().font);
    // The end without closing.
    drop(s);
    assert_eq!(pictures(), 1);

    let mut next = Session::new();
    next.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
    run(&mut next, "app.recoverDocuments", json!({ "answer": "recover" }));
    assert_eq!(*next.active().unwrap().font, *font);
    assert_eq!(shown(&next, "c"), picture(1, 16));
    next.recovery_tick(0.0, false);
    run(&mut next, "file.close", json!({ "discard": true }));
    next.recovery_tick(1.0, false);
    next.recovery_finish();
    drop(next);
    // Once no document is open and no copy is left, they go.
    let mut last = Session::new();
    last.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
    run(&mut last, "app.recoverDocuments", json!({}));
    last.recovery_finish();
    drop(last);
    assert_eq!(pictures(), 0);
}

#[test]
fn a_picture_goes_with_the_last_safety_copy_that_names_it() {
    let dir = folder("sweep");
    let copies = dir.join("copies");
    let names = || {
        let read = std::fs::read_dir(copies.join("pictures")).unwrap();
        read.map(|file| std::fs::read(file.unwrap().path()).unwrap()).collect::<Vec<_>>()
    };
    let mut s = Session::new();
    s.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
    for red in [1, 2] {
        let file = dir.join(format!("{red}.png"));
        write(&file, &picture(red, 2));
        run(&mut s, "file.new", json!({}));
        add(&mut s, "c", &file, "foreground");
        run(&mut s, "links.copyToFontFolder", json!({}));
    }
    let step = INTERVAL.as_secs_f64() + 1.0;
    s.recovery_tick(0.0, false);
    copied(&mut s, step);
    assert_eq!(names().len(), 2);
    // The second document is closed without saving; the first one still has its copy when the run ends.
    run(&mut s, "file.close", json!({ "discard": true }));
    copied(&mut s, 2.0 * step);
    drop(s);

    let mut next = Session::new();
    next.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
    next.recovery_finish();
    drop(next);
    assert_eq!(names(), [picture(1, 2)]);
}

#[test]
fn a_copy_of_an_image_whose_file_was_gone_shows_no_other_one() {
    let dir = folder("gone-copy");
    let mut s = holding(&dir, &[("a", "p.png", picture(1, 2))]);
    // A font that names a file it does not hold, as after a recovery without its images.
    let mut font = s.font().unwrap().clone();
    glyphcraft_engine::links::drop_packed(&mut font, |_| true);
    s.add_document(font, None).unwrap();
    assert_eq!(states(&mut s), [("p.png".to_owned(), "missing".to_owned())]);
    let text = run(&mut s, "edit.copy", json!({ "glyph": "a", "image": true }))["json"].clone();
    run(&mut s, "file.close", json!({ "discard": true }));
    run(&mut s, "edit.paste", json!({ "glyph": "b", "text": text }));
    assert!(path(&s, "b").starts_with("missing images/"), "{}", path(&s, "b"));
}

#[test]
fn changes_on_disk_and_unsaved_ones_each_keep_the_image_they_hold() {
    let accepts = [json!("all"), json!([{ "glyph": "a" }]), json!([{ "part": "other" }])];
    for (accept, locked) in accepts.into_iter().flat_map(|accept| [(accept.clone(), false), (accept, true)]) {
        let dir = folder("external");
        let mut s = holding(&dir, &[]);
        let file = dir.join("Font.glyphcraft");
        // Another program puts p.png on a; here another p.png goes on b, and is not saved.
        let mut other = Session::new();
        run(&mut other, "file.open", json!({ "path": file }));
        write(&dir.join("x/p.png"), &picture(1, 2));
        write(&dir.join("y/p.png"), &picture(2, 2));
        add(&mut other, "a", &dir.join("x/p.png"), "foreground");
        run(&mut other, "links.copyToFontFolder", json!({}));
        run(&mut other, "file.save", json!({}));
        add(&mut s, "b", &dir.join("y/p.png"), "foreground");
        run(&mut s, "links.copyToFontFolder", json!({}));
        if locked {
            run(&mut s, "glyph.toggleLocked", json!({ "glyphs": ["b"], "locked": true }));
        }
        run(&mut s, "file.reviewExternalChanges", json!({ "accept": accept }));
        assert!(!locked || path(&s, "b") == "packed images/p.png", "{accept}: {}", path(&s, "b"));
        assert_eq!(shown(&s, "b"), picture(2, 2), "{accept}");
        if accept != json!([{ "part": "other" }]) {
            assert_eq!(shown(&s, "a"), picture(1, 2), "{accept}");
        }
    }
}

#[test]
fn a_locked_glyph_that_a_merge_renames_keeps_its_image() {
    let dir = folder("merge-rename");
    let mut s = holding(&dir, &[("b", "p.png", picture(1, 2))]);
    let theirs = dir.join("Theirs.glyphcraft");
    std::fs::copy(dir.join("Font.glyphcraft"), &theirs).unwrap();
    let mut other = Session::new();
    run(&mut other, "file.open", json!({ "path": theirs }));
    write(&dir.join("x/p.png"), &picture(2, 2));
    run(&mut other, "links.relink", json!({ "link": "p.png", "to": dir.join("x/p.png") }));
    run(&mut other, "links.copyToFontFolder", json!({}));
    run(&mut other, "glyph.rename", json!({ "glyph": "b", "newName": "b.alt", "updateInfo": false }));
    run(&mut other, "file.save", json!({}));
    run(&mut s, "glyph.toggleLocked", json!({ "glyphs": ["b"], "locked": true }));
    run(&mut s, "document.mergeFromFile", json!({ "path": theirs, "take": "all" }));
    assert_eq!((path(&s, "b.alt").as_str(), shown(&s, "b.alt")), ("packed images/p.png", picture(1, 2)));
}
