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

/// A font saved at `dir`/Font.glyphcraft with the glyphs a, b and c.
fn font(dir: &Path, format: &str) -> Session {
    let mut s = Session::with_document();
    for name in ["a", "b", "c"] {
        if s.font().unwrap().glyph(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({ "name": name }));
        }
    }
    run(&mut s, "file.saveAs", json!({ "path": dir.join("Font.glyphcraft"), "format": format }));
    s
}

fn add(s: &mut Session, glyph: &str, file: &Path, side: &str) {
    run(s, "glyph.addImage", json!({ "files": [file], "glyphs": [glyph], "side": side }));
}

fn image(s: &Session, glyph: &str, side: &str) -> Image {
    let layer = s.font().unwrap().glyph(glyph).unwrap().layers[0].clone();
    if side == "background" { layer.info.background.unwrap().image.clone().unwrap() } else { layer.info.image.clone().unwrap() }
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
        assert_eq!(image.path.as_deref(), Some("new/page again.png"));
        assert_eq!(scale(&image), (old.0 / 2.0, old.1 / 2.0));
    }
    assert_eq!(image(&s, "a", "foreground").crop, Some([2.0, 4.0, 4.0, 2.0]));
    assert_eq!(states(&mut s), [ok("page again.png")]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(*s.font().unwrap(), before);
}

#[test]
fn relink_finds_other_missing_files_and_never_guesses_between_two() {
    let dir = folder("others");
    let mut s = font(&dir, "glyphcraftfolder");
    for name in ["d", "e", "f"] {
        run(&mut s, "glyph.newGlyph", json!({ "name": name }));
    }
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
    assert_eq!([path(&s, "a"), path(&s, "b"), path(&s, "c")], ["moved/1/p.png", "moved/2/p.png", "moved/1/q.png"]);
    assert_eq!([path(&s, "d"), path(&s, "e")], ["scans/x/r.png", "scans/y/r.png"]);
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
    assert_eq!((now.crop, scale(&now)), (Some([2.0, 2.0, 4.0, 4.0]), (old.0 / 2.0, old.1 / 2.0)));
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

#[test]
fn safety_copies_write_the_images_a_font_holds_once() {
    let dir = folder("safety");
    let file = dir.join("p.png");
    write(&file, &picture(1, 16));
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({ "name": "c" }));
    add(&mut s, "c", &file, "foreground");
    run(&mut s, "links.copyToFontFolder", json!({}));
    std::fs::remove_file(&file).unwrap();

    let copies = dir.join("copies");
    s.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
    let pictures = || std::fs::read_dir(copies.join("pictures")).map_or(0, |read| read.count());
    let step = INTERVAL.as_secs_f64() + 1.0;
    s.recovery_tick(0.0, false);
    s.recovery_tick(step, false);
    run(&mut s, "glyph.newGlyph", json!({ "name": "later" }));
    s.recovery_tick(2.0 * step, false);
    s.recovery_tick(3.0 * step, false);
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
