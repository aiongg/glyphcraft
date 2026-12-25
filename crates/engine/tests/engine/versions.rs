//! Versions of a document's file (H.chrome.3): saves keep the previous file, `file.listVersions`, `file.revertTo`,
//! limits, a hostile version file, closing with Use Versions on.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::versions::{self, Limits};
use serde_json::{Value, json};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-engine-versions-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A session with a document saved at `dir/font.glyphcraft`, versions kept in `dir/Versions`.
fn saved(dir: &Path, use_versions: bool) -> Session {
    let mut s = Session::with_document();
    s.set_versions_dir(Some(dir.join("Versions")));
    s.execute("settings.set", &json!({"id": "user.useVersions", "value": use_versions})).unwrap();
    s.execute("file.saveAs", &json!({"path": dir.join("font.glyphcraft").to_string_lossy()})).unwrap();
    s
}

fn add_and_save(s: &mut Session, glyph: &str) {
    s.execute("glyph.newGlyph", &json!({"name": glyph})).unwrap();
    s.execute("file.save", &json!({})).unwrap();
}

fn versions_of(s: &mut Session) -> Vec<Value> {
    s.execute("file.listVersions", &json!({})).unwrap()["versions"].as_array().unwrap().clone()
}

fn has_glyph(s: &Session, name: &str) -> bool {
    s.font().unwrap().glyphs.get(name).is_some()
}

#[test]
fn three_saves_list_two_versions_and_revert_is_one_undo_step() {
    let dir = folder("revert");
    let mut s = saved(&dir, true);
    add_and_save(&mut s, "first");
    add_and_save(&mut s, "second");
    let list = versions_of(&mut s);
    assert_eq!(list.len(), 2, "{list:?}");
    // Newest first: the file as it was before the third save has `first` but not `second`.
    let newest = list[0]["version"].as_str().unwrap().to_owned();
    let oldest = list[1]["version"].as_str().unwrap().to_owned();
    s.execute("file.revertTo", &json!({"version": oldest})).unwrap();
    assert!(!has_glyph(&s, "first") && !has_glyph(&s, "second"));
    assert!(s.doc().unwrap().modified());
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(has_glyph(&s, "first") && has_glyph(&s, "second"));
    s.execute("file.revertTo", &json!({"version": newest})).unwrap();
    assert!(has_glyph(&s, "first") && !has_glyph(&s, "second"));
    // The file itself is untouched until a save.
    let on_disk = glyphcraft_format::load(&std::fs::read(dir.join("font.glyphcraft")).unwrap()).unwrap();
    assert!(on_disk.glyphs.get("second").is_some());
    s.execute("file.revertToSaved", &json!({})).unwrap();
    assert!(has_glyph(&s, "second") && !s.doc().unwrap().modified());
}

#[test]
fn a_save_that_changes_nothing_keeps_no_version_after_a_removal() {
    let named = |name: &str| json!({"name": name});
    let cases = [
        ("font.axes", json!({"name": "Weight", "tag": "wght"}), json!({"name": "Width", "tag": "wdth"}), json!({"axis": 0})),
        ("font.metrics", json!({"category": "x-height", "name": "Small"}), json!({"category": "x-height", "name": "Large"}), json!({"metric": 0})),
        ("font.stems", json!({"orientation": "vertical", "name": "thin"}), json!({"orientation": "vertical", "name": "thick"}), json!({"stem": 0})),
        ("font.numbers", named("gap"), named("shift"), json!({"number": 0})),
    ];
    for (list, first, second, gone) in cases {
        let dir = folder(&format!("removal-{list}"));
        let mut s = saved(&dir, true);
        s.execute(&format!("{list}.add"), &first).unwrap();
        s.execute(&format!("{list}.add"), &second).unwrap();
        s.execute("file.save", &json!({})).unwrap();
        s.execute("file.save", &json!({})).unwrap();
        assert_eq!(versions_of(&mut s).len(), 1, "{list}: the second save changes nothing");
        s.execute(&format!("{list}.remove"), &gone).unwrap();
        s.execute("file.save", &json!({})).unwrap();
        assert_eq!(versions_of(&mut s).len(), 2, "{list}: the removal is a change");
        s.execute("file.save", &json!({})).unwrap();
        assert_eq!(versions_of(&mut s).len(), 2, "{list}: the save after it is none");
    }
}

#[test]
fn nothing_is_kept_with_use_versions_off() {
    let dir = folder("off");
    let mut s = saved(&dir, false);
    add_and_save(&mut s, "first");
    add_and_save(&mut s, "second");
    assert!(versions_of(&mut s).is_empty());
}

#[test]
fn limits_prune_the_oldest_versions() {
    let dir = folder("limits");
    let path = dir.join("font.glyphcraft");
    let font = glyphcraft_model::Font::new("Limits");
    let store = dir.join("Versions");
    let count = Limits { count: 3, ..Limits::default() };
    for i in 0..6u64 {
        versions::keep_at(&store, &path, &font, &count, 1_000_000 + i).unwrap();
    }
    let kept = versions::list(&store, &path);
    assert_eq!(kept.len(), 3);
    assert!(kept.windows(2).all(|w| w[0].id > w[1].id));
    assert!(kept[0].id.contains("0000001000005"));

    let bytes = Limits { bytes: kept[0].bytes * 2, ..Limits::default() };
    versions::keep_at(&store, &path, &font, &bytes, 1_000_010).unwrap();
    assert_eq!(versions::list(&store, &path).len(), 2);

    // Older than the age limit goes, the newest stays whatever its age.
    let age = Limits { age: 100, ..Limits::default() };
    versions::keep_at(&store, &path, &font, &age, 5_000_000).unwrap();
    assert_eq!(versions::list(&store, &path).len(), 1);
}

#[test]
fn a_hostile_version_is_refused() {
    let dir = folder("hostile");
    let mut s = saved(&dir, true);
    add_and_save(&mut s, "first");
    add_and_save(&mut s, "second");
    let id = versions_of(&mut s)[0]["version"].as_str().unwrap().to_owned();
    let file = dir.join("Versions").join(format!("{id}.glyphcraft"));
    std::fs::write(&file, b"not a font").unwrap();
    let before = s.font().unwrap().clone();
    assert!(s.execute("file.revertTo", &json!({"version": id})).is_err());
    assert!(s.font().unwrap().same_as(&before));
    // Ids that name other files are refused.
    for bad in ["../font", "..", "0000000000000000/../../font", "/etc/passwd", "zzzzzzzzzzzzzzzz/1-1", ""] {
        assert!(s.execute("file.revertTo", &json!({"version": bad})).is_err(), "{bad}");
    }
    #[cfg(unix)]
    {
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(dir.join("font.glyphcraft"), &file).unwrap();
        assert!(s.execute("file.revertTo", &json!({"version": id})).is_err());
    }
}

#[test]
fn closing_with_use_versions_saves_the_document() {
    let dir = folder("close");
    let mut s = saved(&dir, true);
    s.execute("glyph.newGlyph", &json!({"name": "unsavedGlyph"})).unwrap();
    s.execute("file.close", &json!({})).unwrap();
    let on_disk = glyphcraft_format::load(&std::fs::read(dir.join("font.glyphcraft")).unwrap()).unwrap();
    assert!(on_disk.glyphs.get("unsavedGlyph").is_some());

    let mut off = saved(&folder("close-off"), false);
    off.execute("glyph.newGlyph", &json!({"name": "unsavedGlyph"})).unwrap();
    assert!(off.execute("file.close", &json!({})).is_err());
}
