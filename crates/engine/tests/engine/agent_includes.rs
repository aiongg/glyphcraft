//! An agent kept to a folder adds no include, in any kind of font: the reader of each says what a file includes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::file_access::{self, AutomationRoots, confine};
use glyphcraft_engine::{Session, include_files, io};
use serde_json::{Value, json};

use super::automation_roots::{designspace, save_ufo};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Where in a font the text of a way stands.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    /// The code of a prefix, and whether a compile opens what it includes.
    Code(bool),
    /// The code of a prefix that is switched off.
    Off,
    /// The notes of a feature.
    Notes,
}

/// The ways to write an include of `PATH`.
const WAYS: [(&str, &str, Part); 10] = [
    ("plain", "include(PATH);", Part::Code(true)),
    ("vertical tab", "include\u{b}(PATH);", Part::Code(true)),
    ("line breaks", "include(\nPATH\n);", Part::Code(true)),
    ("after a comment with a quote", "# 5\" wide\ninclude(PATH);", Part::Code(true)),
    ("in a comment", "# include(PATH);", Part::Code(false)),
    ("in a comment with a quote", "# 5\" wide, include(PATH);", Part::Code(false)),
    ("switched off", "include(PATH);", Part::Off),
    ("switched off, in two lines", "include\n(PATH);", Part::Off),
    ("names in the notes", "featureNames {\n  include(PATH);\n};", Part::Notes),
    ("notes", "As in include (PATH)", Part::Notes),
];

/// Writes `text` into the open font.
fn put(s: &mut Session, part: Part, text: &str) {
    if part == Part::Notes {
        run(s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a by b;"}));
        run(s, "font.features.setNotes", json!({"kind": "feature", "name": "liga", "notes": text}));
        return;
    }
    run(s, "font.features.addPrefix", json!({"name": "extra", "code": text}));
    if part == Part::Off {
        run(s, "font.features.setDisabled", json!({"entries": [{"kind": "prefix", "name": "extra"}], "disabled": true}));
    }
}

/// Whether a compile of the font at `path` opens `file`.
fn opens(path: &Path, file: &Path) -> bool {
    let (font, _) = io::open(path, None).unwrap();
    include_files::included_by(&font, io::feature_dir(path), &Default::default()).iter().any(|one| one.path.as_deref() == Some(file))
}

/// Red when an agent can write a font that brings a file from outside its folder into the next export, or when it can't save a
/// font with an include that the person gave it.
#[test]
fn an_agent_adds_no_include_to_a_font_of_any_kind() {
    // The name of the file, its format, and the way from the folder the compiler starts from to the agent's folder.
    let kinds = [
        ("Font.glyphcraft", "glyphcraft", ".."),
        ("Folder.glyphcraft", "glyphcraftfolder", ".."),
        ("Font.ufo", "ufo", ".."),
        ("Plain", "ufo", ".."),
        ("Font.ufoz", "ufoz", ".."),
        ("Font.glyphs", "glyphs", ".."),
        ("Font.glyphspackage", "glyphspackage", ".."),
        ("Font.designspace", "designspace", "../.."),
    ];
    for (file, format, up) in kinds {
        for (way, text, part) in WAYS {
            let what = format!("{file}, {format}, {way}");
            let base = glyphcraft_testkit::temp_dir("agent-includes").canonicalize().unwrap();
            let (kept, secret) = (base.join("kept"), base.join("outside/secret.fea"));
            let _ = std::fs::remove_dir_all(&base);
            std::fs::create_dir_all(kept.join("sub")).unwrap();
            std::fs::create_dir_all(base.join("outside")).unwrap();
            std::fs::write(&secret, "# secret\n").unwrap();
            let path: PathBuf = kept.join("sub").join(file);
            let mut s = Session::with_document();
            if format == "designspace" {
                // The UFOs are in folders of their own, and the compiler looks beside the first.
                std::fs::create_dir_all(path.with_file_name("a")).unwrap();
                std::fs::create_dir_all(path.with_file_name("b")).unwrap();
                save_ufo(&path.with_file_name("a").join("A.ufo"), "zz.one");
                save_ufo(&path.with_file_name("b").join("B.ufo"), "zz.one");
                let second = r#"<source filename="b/B.ufo" name="B"><location><dimension name="Weight" xvalue="700"/></location></source>"#;
                let two = designspace("a/A.ufo").replace("maximum=\"400\"", "maximum=\"700\"").replace("</sources>", &format!("{second}</sources>"));
                std::fs::write(&path, two).unwrap();
                run(&mut s, "file.open", json!({"path": path}));
            }
            let include = format!("{up}/../outside/secret.fea");
            put(&mut s, part, &text.replace("PATH", &include));
            let roots: Arc<AutomationRoots> = AutomationRoots::new(Some(&kept), Some(&kept)).unwrap().unwrap();
            let save = json!({"path": path, "format": format, "force": true});
            let written = confine(Some(&roots), || s.execute("file.saveAs", &save));
            let why = written.expect_err(&what).to_string();
            assert!(why.contains("adds no include") && why.contains(&format!("include({include}) in ")), "{what}: {why}");
            // The person may, and then the agent saves the font as it is.
            run(&mut s, "file.saveAs", save.clone());
            if let Part::Code(followed) = part {
                assert_eq!(opens(&path, &secret), followed, "{what}: what the compiler opens");
            }
            run(&mut s, "glyph.newGlyph", json!({"name": "zz.more"}));
            confine(Some(&roots), || run(&mut s, "file.saveAs", save));
            assert!(io::open(&path, None).unwrap().0.glyph("zz.more").is_some(), "{what}");
            std::fs::remove_dir_all(&base).unwrap();
        }
    }
}

/// Red when feature code in a file of its own, or in a custom parameter with a quote in its name, gets past the check.
#[test]
fn an_agent_adds_no_include_to_a_file_of_any_name() {
    let base = glyphcraft_testkit::temp_dir("agent-includes-loose");
    let roots = AutomationRoots::new(Some(&base), Some(&base)).unwrap().unwrap();
    let write = |name: &str, text: &str| confine(Some(&roots), || file_access::write(&base.join(name), text.as_bytes()));
    for (way, text, _) in WAYS {
        for name in ["code.fea", "code"] {
            let why = write(name, &text.replace("PATH", "near.fea")).expect_err(way).to_string();
            assert!(why.contains(&format!("include(near.fea) in {name}")), "{name}, {way}: {why}");
        }
    }
    write("code.fea", "# what this font includes (so far)\nsub a by b;").unwrap();
    let param = |value: &str| json!({"format": "glyphcraft", "version": 3, "font": {"params": [{"name": "Add Prefix", "value": value}]}}).to_string();
    write("a.glyphcraft", &param("a\"; include(near.fea); # \"")).unwrap_err();
    write("a.glyphcraft", &param("a\"; sub a by b; # \"")).unwrap();
    write("a.glyphcraft", &param("a include(near.fea);sub a by b;")).unwrap_err();
    // Two readers can take two texts from it.
    let twice = r#"{"format": "glyphcraft", "version": 3, "font": {"note": {"lines": ["include"], "lines": ["(near.fea)"]}}}"#;
    assert!(write("a.glyphcraft", twice).unwrap_err().to_string().contains("same key twice"));
    // What is a comment to one reader is code to another, and what no reader takes is refused.
    write("both.fea", "{ /*\ninclude(near.fea);\n*/ }").unwrap_err();
    write("broken.glyphcraft", "{\"format\": \"glyphcraft\", \"generator\": 1e999}").unwrap_err();
    std::fs::write(base.join("old.fea"), "include(near.fea);").unwrap();
    write("old.fea", "include(near.fea);\n# more\n").unwrap();
    write("old.fea", "include(near.fea);\ninclude(./near.fea);\n").unwrap_err();
    std::fs::remove_dir_all(&base).unwrap();
}
