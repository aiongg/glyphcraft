use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{LABELS, NAMES, WORDS, label, plain, said, step, words};
use crate::app::Msg;
use crate::places::testing::{go, window};
use crate::testing::TestApp;

/// The rows of the bar: the way to each, and its name, by command.
fn rows(t: &mut TestApp) -> BTreeMap<String, Vec<(String, String)>> {
    let menus = t.ok("ui.menu.list", json!({}));
    let mut found: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for menu in menus.as_array().unwrap() {
        for item in menu["items"].as_array().unwrap() {
            let way = format!("{} {}", menu["title"].as_str().unwrap(), item["path"]);
            found
                .entry(item["command"].as_str().unwrap_or_default().to_string())
                .or_default()
                .push((way, item["label"].as_str().unwrap().to_string()));
        }
    }
    found
}

#[test]
fn whole_words_are_replaced_once_and_the_dots_stay() {
    assert_eq!(words("Show Font View"), "Show Glyphs", "what a line gives is not looked up again");
    assert_eq!(words("Add Component (all masters)…"), "Add Component (all masters)…");
    assert_eq!(words("Glyphwise Reanchor"), "Glyphwise Reanchor");
    assert_eq!(label("dialog.auditKerningExceptions", "Audit Kerning Exceptions…"), "Check Kerning Exceptions…");
    assert_eq!(step("Set Font Info"), "Font Info");
    assert_eq!(step("Edit Base Glyph"), "Edit Base Glyph", "not Base Letter");
    assert_eq!(plain("Set Anchors for All Masters").as_deref(), Some("Set Mark Places for All Masters"));
    assert_eq!(plain("Reanchor"), None);
}

/// A line of the table that names no command, or a word a longer line would never let through, does nothing.
#[test]
fn every_line_of_the_tables_is_used() {
    assert_eq!(LABELS.len(), NAMES.len(), "{LABELS:?}");
    for (theirs, ours) in WORDS {
        assert_eq!(words(theirs), *ours);
    }
}

/// In the window with places nothing in the bar has a name of the reference app that ours replaces; Search has the name
/// of the row, and finds it by the old one too. The window with panels keeps the names.
#[test]
fn the_bar_and_search_say_the_same() {
    let mut t = window();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    let ours = rows(&mut t);
    for (command, rows) in &ours {
        if command == "file.openRecent" || command == "document.activate" {
            continue;
        }
        for (way, name) in rows {
            // `Glyphs` is the name of a place, too.
            let left = |text: &str| {
                let mut spaced = format!(" {} ", text.replace(|c: char| !c.is_alphanumeric(), " "));
                for (kept, _) in WORDS.iter().filter(|(theirs, ours)| theirs == ours) {
                    spaced = spaced.replace(&format!(" {kept} "), " ");
                }
                WORDS.iter().any(|(theirs, _)| *theirs != "Glyphs" && spaced.contains(&format!(" {theirs} ")))
            };
            assert!(!left(name) && !left(way), "{command}: {way} {name}");
        }
    }
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": false}}));
    t.frames(3);
    let theirs = rows(&mut t);
    assert_eq!(theirs["glyph.addComponent"][0].1, "Add Component…");
    assert_eq!(ours["glyph.addComponent"][0].1, "Add Component…");
    for (id, name) in NAMES {
        for (_, row) in ours.get(*id).into_iter().flatten() {
            assert_eq!(row.trim_end_matches('…'), *name, "{id}");
        }
    }
}

/// The history says what the button said: the field one typed in, the word of the row.
#[test]
fn the_history_says_what_the_button_said() {
    assert_eq!(said("selection.setBoxSize", &json!({"glyph": "n", "width": 300})).as_deref(), Some("Width"));
    assert_eq!(said("selection.setBoxSize", &json!({"width": 300, "height": 20})).as_deref(), Some("Size"));
    assert_eq!(said("glyph.newGlyph", &json!({})), None);
    let mut t = window();
    let newest = |t: &TestApp| t.app.session.active().unwrap().history.undo.last().unwrap().label.to_string();
    t.app.sent.push(Msg::run("font.info.set", json!({"values": {"familyName": "Harbor"}})));
    t.frames(2);
    assert_eq!(newest(&t), "Family Name");
}

/// A font nobody named is called like its file from its first save on. One with a name, and a copy saved later, keep it.
#[test]
fn a_font_without_a_name_is_called_like_its_file() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-first-name-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let family = |t: &TestApp| t.app.session.font().unwrap().family_name.clone();
    let save = |t: &mut TestApp, path: Value| {
        t.app.sent.push(Msg::run("file.saveAs", json!({ "path": path })));
        t.frames(4);
    };
    let mut t = TestApp::new();
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
    let before = family(&t);
    save(&mut t, json!(dir.join("no such folder").join("Harbor.glyphcraft")));
    assert_eq!(family(&t), before, "a save that failed names nothing");
    for (file, name) in [("Harbor.glyphcraft", "Harbor"), ("Copy.glyphcraft", "Harbor")] {
        save(&mut t, json!(dir.join(file)));
        assert_eq!(family(&t), name, "{file}: {}", t.app.status);
        assert!(!t.app.session.active().unwrap().modified(), "{file}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
