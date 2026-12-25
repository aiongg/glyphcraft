//! The folders and file names `file.saveAs` gives a designspace: `masterDir` and `instanceDir`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Instance, Layer, Param, plist::Value as Plist};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-layout-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn open_font(font: Font) -> Session {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

/// A designspace in `dir` whose two UFOs have the same name in different folders, and the first a
/// file of its own in its data folder.
fn same_names(dir: &Path) -> PathBuf {
    let mut font = Font::new("Duo");
    let first = font.masters[0].name.clone();
    let mut m = font.masters[0].clone();
    m.id = "m02".into();
    m.name = "Heavy".into();
    Arc::make_mut(&mut font.masters).push(m);
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    for name in names {
        font.glyph_mut(&name).unwrap().layers.push(Layer::new("m02", 700.0));
    }
    let path = dir.join("Duo.designspace");
    run(&mut open_font(font), "file.saveAs", json!({ "path": path }));
    let mut text = std::fs::read_to_string(&path).unwrap();
    for (style, folder) in [(first.as_str(), "Light"), ("Heavy", "Bold")] {
        let old = format!("Duo-{}.ufo", style.replace(' ', ""));
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::rename(dir.join(&old), dir.join(folder).join("Font.ufo")).unwrap();
        assert!(text.contains(&old), "{text}");
        text = text.replace(&old, &format!("{folder}/Font.ufo"));
    }
    std::fs::write(&path, text).unwrap();
    std::fs::create_dir_all(dir.join("Light/Font.ufo/data")).unwrap();
    std::fs::write(dir.join("Light/Font.ufo/data/com.example.note.txt"), "kept").unwrap();
    path
}

#[test]
fn master_dir_keeps_two_ufos_of_the_same_name_apart_and_their_files() {
    let dir = temp("masters");
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": same_names(&dir) }));
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    run(&mut s, "file.saveAs", json!({ "path": out.join("Duo.designspace"), "masterDir": "masters" }));
    let glyph = |ufo: &str| std::fs::read_to_string(out.join("masters").join(ufo).join("glyphs/A_.glif")).unwrap();
    assert!(glyph("Font-2.ufo").contains("width=\"700\""), "the second master has its own UFO");
    assert!(!glyph("Font.ufo").contains("width=\"700\""));
    let note = std::fs::read_to_string(out.join("masters/Font.ufo/data/com.example.note.txt"));
    assert_eq!(note.ok().as_deref(), Some("kept"), "a UFO's other files go with it");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A layer source goes to the new place of its master's UFO, also when it spells the UFO in another way and comes first.
#[test]
fn master_dir_takes_a_layer_source_with_its_ufo() {
    let dir = temp("layer-source");
    let mut font = Font::new("Duo");
    let axis = glyphcraft_engine::model::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() };
    font.axes.edit().push(axis);
    let mut heavy = font.masters[0].clone();
    heavy.id = "m02".into();
    heavy.name = "Heavy".into();
    heavy.location = PerAxis::as_read(vec![1000.0]);
    let list = Arc::make_mut(&mut font.masters);
    list[0].location = PerAxis::as_read(vec![400.0]);
    list.push(heavy);
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    for name in names {
        font.glyph_mut(&name).unwrap().layers.push(Layer::new("m02", 700.0));
    }
    let mut middle = Layer::new("m01", 610.0);
    middle.id = "middle".into();
    middle.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0)]);
    font.glyph_mut("A").unwrap().layers.push(middle);
    let path = dir.join("Duo.designspace");
    run(&mut open_font(font), "file.saveAs", json!({ "path": path }));

    let text = std::fs::read_to_string(&path).unwrap();
    let tag = "<source filename=\"Duo-Regular.ufo\" name=\"m01 {550}\"";
    let (before, rest) = text.split_once(tag).unwrap_or_else(|| panic!("{text}"));
    let (inside, after) = rest.split_once("</source>").unwrap();
    let first = format!("<sources>\n    <source filename=\"./Duo-Regular.ufo\" name=\"mid\"{inside}</source>");
    let text = format!("{before}{after}").replacen("<sources>", &first, 1);
    std::fs::write(&path, text).unwrap();

    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    run(&mut s, "file.saveAs", json!({ "path": out.join("Duo.designspace"), "masterDir": "masters" }));
    let saved = std::fs::read_to_string(out.join("Duo.designspace")).unwrap();
    assert_eq!(saved.matches("filename=\"masters/Duo-Regular.ufo\"").count(), 2, "{saved}");
    let mut ufos: Vec<String> =
        std::fs::read_dir(out.join("masters")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    ufos.sort();
    assert_eq!(ufos, ["Duo-Heavy.ufo", "Duo-Regular.ufo"]);
    let mut again = Session::new();
    run(&mut again, "file.open", json!({ "path": out.join("Duo.designspace") }));
    let a = again.font().unwrap().glyph("A").unwrap().clone();
    assert_eq!(a.layers.iter().find(|l| l.master == "mid").map(|l| l.width), Some(610.0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn instance_dir_gives_every_instance_a_file_in_that_folder() {
    let dir = temp("instances");
    let mut font = Font::new("Duo");
    let instance = |name: &str| Instance { name: name.into(), ..Instance::default() };
    let mut stated = instance("Stated");
    stated.params.0.push(Param::new("fileName", Plist::String("My-File".into())));
    Arc::make_mut(&mut font.instances).extend([instance("Text"), instance("Text"), instance("A/B"), stated]);
    let path = dir.join("Duo.designspace");
    run(&mut open_font(font), "file.saveAs", json!({ "path": path, "instanceDir": "out" }));
    let text = std::fs::read_to_string(&path).unwrap();
    for file in ["out/Duo-Text.ufo", "out/Duo-Text-2.ufo", "out/Duo-A-B.ufo", "out/My-File.ufo"] {
        assert!(text.contains(&format!("filename=\"{file}\"")), "{file}: {text}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
