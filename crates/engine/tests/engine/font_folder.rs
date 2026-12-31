//! A font that is a folder of files: what a save writes, what it leaves alone, and what is there after one that failed.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-font-folder-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn collect(dir: &Path, folder: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(dir, &path, out);
        } else {
            out.insert(path.strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(&path).unwrap());
        }
    }
}

fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    collect(dir, dir, &mut out);
    out
}

/// Gives every file an old date, so that the ones a save writes, also with the same bytes, stand out.
fn age(dir: &Path) {
    for path in tree(dir).keys() {
        std::fs::File::options().write(true).open(dir.join(path)).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
    }
}

/// The files written since [`age`], without the one that holds only what the window shows.
fn written(dir: &Path) -> BTreeSet<String> {
    let new = |path: &String| std::fs::metadata(dir.join(path)).unwrap().modified().unwrap() != SystemTime::UNIX_EPOCH;
    tree(dir).into_keys().filter(|path| path != "view.json" && new(path)).collect()
}

fn set(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|path| (*path).to_owned()).collect()
}

/// A saved font with the glyphs `n` and `a_` beside those of a new font, and its folder.
fn saved(dir: &Path) -> (Session, PathBuf) {
    let path = dir.join("Font.glyphcraft");
    let mut s = Session::with_document();
    for name in ["n", "a_"] {
        if s.font().unwrap().glyph(name).is_none() {
            run(&mut s, "glyph.newGlyph", json!({ "name": name }));
        }
    }
    run(&mut s, "file.saveAs", json!({ "path": path, "format": "glyphcraftfolder" }));
    (s, path)
}

fn names(path: &Path) -> Vec<String> {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    assert_eq!(s.active().unwrap().path.as_deref().and_then(Path::file_name), Some("Font.glyphcraft".as_ref()));
    s.font().unwrap().glyphs.iter().map(|glyph| glyph.name.to_string()).collect()
}

/// Red when a save writes more than what changed, leaves the file of a glyph that is gone, or touches what isn't the font's.
#[test]
fn a_save_writes_what_changed_and_leaves_the_rest() {
    let dir = temp("changes");
    let (mut s, path) = saved(&dir);
    let others = [".git/HEAD", "README.md", "features/mine.fea", "glyphs/notes.txt"];
    for other in others {
        std::fs::create_dir_all(path.join(other).parent().unwrap()).unwrap();
        std::fs::write(path.join(other), other).unwrap();
    }
    let was = tree(&path);
    assert!(was.contains_key("glyphs/n.json") && was.contains_key("glyphs/A_.json"), "{:?}", was.keys());

    age(&path);
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["n"], "value": 640 }));
    run(&mut s, "file.save", json!({ "force": true }));
    assert_eq!(written(&path), set(&["glyphs/n.json"]));

    age(&path);
    run(&mut s, "glyph.rename", json!({ "glyph": "n", "newName": "n.alt" }));
    run(&mut s, "glyph.removeGlyph", json!({ "glyphs": ["a_"] }));
    run(&mut s, "file.save", json!({ "force": true }));
    let now = tree(&path);
    assert_eq!(written(&path), set(&["glyphs/n.alt.json", "order.txt"]));
    assert_eq!(was.keys().filter(|file| !now.contains_key(*file)).count(), 2, "{:?}", now.keys());

    run(&mut s, "glyph.rename", json!({ "glyph": "n.alt", "newName": "n" }));
    run(&mut s, "file.save", json!({}));
    let now = tree(&path);
    assert!(now.contains_key("glyphs/n.json") && !now.contains_key("glyphs/n.alt.json"));
    for other in others {
        assert_eq!(now.get(other).map(Vec::as_slice), Some(other.as_bytes()), "{other}");
    }
    let own: Vec<String> = s.font().unwrap().glyphs.iter().map(|glyph| glyph.name.to_string()).collect();
    assert_eq!(names(&path), own);
    assert_eq!(names(&path.join("font.glyphcraft")), own);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Red when a save that can't write one file leaves a mix of the old and the new font.
#[test]
fn a_save_that_fails_leaves_the_old_font() {
    let dir = temp("fails");
    let (mut s, path) = saved(&dir);
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["A", "n"], "value": 640 }));
    run(&mut s, "glyph.newGlyph", json!({ "name": "b.new" }));
    // A folder is in the way of the last glyph.
    let (n, aside) = (path.join("glyphs/n.json"), dir.join("aside"));
    std::fs::rename(&n, &aside).unwrap();
    std::fs::create_dir(&n).unwrap();
    std::fs::write(n.join("in the way"), "x").unwrap();
    let was = tree(&dir);
    s.execute("file.save", &json!({ "force": true })).unwrap_err();
    assert_eq!(tree(&dir), was);
    std::fs::remove_dir_all(&n).unwrap();
    std::fs::rename(&aside, &n).unwrap();
    run(&mut s, "file.save", json!({ "force": true }));
    assert!(names(&path).contains(&"b.new".to_owned()));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A single file becomes a folder of the same name. The other way round is refused: the folder may hold a repository.
#[test]
fn a_single_file_becomes_a_folder_and_never_the_other_way() {
    let dir = temp("forms");
    let path = dir.join("Font.glyphcraft");
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({ "path": path }));
    assert!(path.is_file());
    run(&mut s, "file.saveAs", json!({ "path": path, "format": "glyphcraftfolder", "force": true }));
    let folder = tree(&dir);
    assert!(folder.contains_key("Font.glyphcraft/font.glyphcraft"), "{:?}", folder.keys());
    assert!(folder.keys().all(|file| file.starts_with("Font.glyphcraft/")), "nothing is left beside it: {:?}", folder.keys());
    s.execute("file.saveAs", &json!({ "path": path, "format": "glyphcraft", "force": true })).unwrap_err();
    s.execute("file.saveAs", &json!({ "path": path.join("font.glyphcraft"), "format": "glyphcraft", "force": true })).unwrap_err();
    assert_eq!(tree(&dir), folder);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Red when a font from elsewhere makes the app read as a part of it, or write to, a file outside its folder.
#[cfg(unix)]
#[test]
fn a_link_that_leads_out_of_the_folder_is_not_followed() {
    let dir = temp("links");
    let (mut s, path) = saved(&dir);
    let outside = dir.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::rename(path.join("glyphs/n.json"), outside.join("n.json")).unwrap();
    std::os::unix::fs::symlink(outside.join("n.json"), path.join("glyphs/n.json")).unwrap();
    let was = tree(&outside);
    assert!(!names(&path).contains(&"n".to_owned()));
    run(&mut s, "spacing.setWidth", json!({ "glyphs": ["n"], "value": 640 }));
    let _ = s.execute("file.save", &json!({ "force": true }));
    assert_eq!(tree(&outside), was);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Red when a copy of the font in another folder shows no pictures once the first is gone, or a save writes over a user's code.
#[test]
fn a_copy_in_another_folder_has_its_pictures_and_leaves_the_users_code() {
    let dir = temp("copy");
    let (mut s, path) = saved(&dir);
    std::fs::create_dir_all(path.join("images")).unwrap();
    std::fs::write(path.join("images/scan.png"), "picture").unwrap();
    s.edit("image", |font| {
        let image = glyphcraft_engine::model::Image { path: Some("images/scan.png".into()), ..Default::default() };
        font.glyph_mut("n")?.layers[0].info.image = Some(image);
        Ok(())
    })
    .unwrap();
    std::fs::create_dir_all(path.join("features")).unwrap();
    std::fs::write(path.join("features/mark.fea"), "mine").unwrap();
    run(&mut s, "font.features.addFeature", json!({ "tag": "mark", "code": "# ours" }));
    run(&mut s, "file.save", json!({ "force": true }));
    let now = tree(&path);
    assert_eq!((now["features/mark.fea"].as_slice(), now["features/mark.2.fea"].as_slice()), (&b"mine"[..], &b"# ours\n"[..]));

    let copy = dir.join("Copy.glyphcraft");
    run(&mut s, "file.saveAs", json!({ "path": copy, "format": "glyphcraftfolder" }));
    assert_eq!(tree(&copy).get("images/scan.png").map(Vec::as_slice), Some(&b"picture"[..]));
    assert!(String::from_utf8_lossy(&tree(&copy)["glyphs/n.json"]).contains("\"images/scan.png\""));
    std::fs::remove_dir_all(&dir).unwrap();
}
