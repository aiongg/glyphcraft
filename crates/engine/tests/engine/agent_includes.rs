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

/// The ways to write code that includes `PATH`, and whether the compiler follows it.
const WAYS: [(&str, &str, bool); 6] = [
    ("plain", "include(PATH);", true),
    ("vertical tab", "include\u{b}(PATH);", true),
    ("line breaks", "include(\nPATH\n);", true),
    ("after a comment with a quote", "# 5\" wide\ninclude(PATH);", true),
    ("in a comment", "# include(PATH);", false),
    ("in a comment with a quote", "# 5\" wide, include(PATH);", false),
];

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
        for (way, code, followed) in WAYS {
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
                save_ufo(&path.with_file_name("a").join("A.ufo"), "A");
                std::fs::write(&path, designspace("a/A.ufo")).unwrap();
                run(&mut s, "file.open", json!({"path": path}));
            }
            let code = code.replace("PATH", &format!("{up}/../outside/secret.fea"));
            run(&mut s, "font.features.addPrefix", json!({"name": "extra", "code": code}));
            let roots: Arc<AutomationRoots> = AutomationRoots::new(Some(&kept), Some(&kept)).unwrap().unwrap();
            let save = json!({"path": path, "format": format, "force": true});
            let written = confine(Some(&roots), || s.execute("file.saveAs", &save));
            assert_eq!(written.is_err(), followed, "{what}: {written:?}");
            // The person may, and then the agent saves the font as it is.
            run(&mut s, "file.saveAs", save.clone());
            assert_eq!(opens(&path, &secret), followed, "{what}: what the compiler opens");
            run(&mut s, "glyph.newGlyph", json!({"name": "B"}));
            confine(Some(&roots), || run(&mut s, "file.saveAs", save));
            assert!(io::open(&path, None).unwrap().0.glyph("B").is_some(), "{what}");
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
    for (way, code, followed) in WAYS {
        for name in ["code.fea", "code"] {
            assert_eq!(write(name, &code.replace("PATH", "near.fea")).is_err(), followed, "{name}, {way}");
        }
    }
    let param = |value: &str| json!({"format": "glyphcraft", "version": 3, "font": {"params": [{"name": "Add Prefix", "value": value}]}}).to_string();
    write("a.glyphcraft", &param("a\"; include(near.fea); # \"")).unwrap_err();
    write("a.glyphcraft", &param("a\"; sub a by b; # \"")).unwrap();
    // What is a comment to one reader is code to another, and what no reader takes is refused.
    write("both.fea", "{ /*\ninclude(near.fea);\n*/ }").unwrap_err();
    write("broken.glyphcraft", "{\"format\": \"glyphcraft\", \"generator\": 1e999}").unwrap_err();
    std::fs::write(base.join("old.fea"), "include(near.fea);").unwrap();
    write("old.fea", "include(near.fea);\n# more\n").unwrap();
    write("old.fea", "include(near.fea);\ninclude(./near.fea);\n").unwrap_err();
    std::fs::remove_dir_all(&base).unwrap();
}
