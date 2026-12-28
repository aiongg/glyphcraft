//! Static and variable fonts as one export (`file.exportFonts`): all files or none.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use serde_json::{Value, json};

use crate::export::TWO_MASTERS;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-export-fonts-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn open(dir: &Path, text: &str) -> Session {
    let path = dir.join("TestSans.glyphs");
    std::fs::write(&path, text).unwrap();
    let mut s = Session::new();
    s.execute("file.open", &json!({ "path": path })).unwrap();
    s
}

fn files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let all = std::fs::read_dir(dir).unwrap().map(|file| file.unwrap());
    all.map(|file| (file.file_name().to_string_lossy().into_owned(), std::fs::read(file.path()).unwrap())).collect()
}

/// A variable part that fails leaves the static files of the last export as they were, and adds none.
#[test]
fn a_failing_variable_part_leaves_the_old_static_files() {
    let dir = temp("fails");
    let out = dir.join("out");
    let mut s = open(&dir, TWO_MASTERS);
    let made = s.execute("file.exportFonts", &json!({"static": [{"strict": false}], "destination": out})).unwrap();
    assert!(!made["fonts"].as_array().unwrap().is_empty(), "{made}");
    for name in files(&out).keys() {
        std::fs::write(out.join(name), b"old").unwrap();
    }
    let before = files(&out);

    // Without `strict` the static run builds the instances at the masters; the variable font can't be made.
    let mut s = open(&dir, &TWO_MASTERS.replacen("(80,0,l),", "", 1));
    s.execute("file.exportStatic", &json!({"strict": false})).expect("the static part alone can be exported");
    let both = json!({"static": [{"strict": false}], "variable": {}, "destination": out});
    assert!(s.execute("file.exportFonts", &both).is_err());
    assert_eq!(files(&out), before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two files of one name, here of a static and of the variable font, are refused, by the check too.
#[test]
fn two_files_of_one_name_are_refused() {
    let dir = temp("names");
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let mut s = open(&dir, TWO_MASTERS);
    let made = s.execute("file.exportStatic", &json!({"strict": false})).unwrap();
    let name = made["fonts"][0]["files"][0]["name"].as_str().unwrap().trim_end_matches(".ttf").to_owned();
    s.execute("font.instance.editVariableFontSetting", &json!({"setting": 0, "fileName": name})).unwrap();
    std::fs::write(out.join(format!("{name}.ttf")), b"old").unwrap();
    let before = files(&out);

    let both = json!({"static": [{"strict": false}], "variable": {}, "destination": out});
    let found: Value = s.query("file.exportFontsCheck", &both).unwrap();
    assert!(found["errors"].as_array().unwrap().iter().any(|error| error["kind"] == "file"), "{found}");
    let refused = s.execute("file.exportFonts", &both).unwrap_err().to_string();
    assert!(refused.contains(&name), "{refused}");
    assert_eq!(files(&out), before);
    let _ = std::fs::remove_dir_all(&dir);
}
