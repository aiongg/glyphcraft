//! `menus.bar`: the menu bar as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn bar(s: &mut Session, params: Value) -> Vec<Value> {
    s.query("menus.bar", &params).unwrap()["menus"].as_array().unwrap().clone()
}

fn menu<'a>(menus: &'a [Value], title: &str) -> &'a [Value] {
    let menu = menus.iter().find(|m| m["title"] == title).unwrap_or_else(|| panic!("there is a {title} menu"));
    menu["rows"].as_array().unwrap()
}

fn all_rows(menus: &[Value]) -> Vec<&Value> {
    menus.iter().flat_map(|m| m["rows"].as_array().unwrap().iter()).collect()
}

fn row<'a>(menus: &'a [Value], command: &str) -> &'a Value {
    all_rows(menus).into_iter().find(|r| r["command"] == command && r.get("params").is_none()).unwrap_or_else(|| panic!("{command} has a row"))
}

fn rect() -> Value {
    json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 200}, {"x": 0, "y": 200}])
}

#[test]
fn menus_follow_the_menu_order_with_file_first() {
    let mut s = Session::with_document();
    let menus = bar(&mut s, json!({}));
    let order = ["File", "Edit", "Font", "Glyph", "Path", "Filter", "View", "Script", "Window", "Help"];
    let titles: Vec<&str> = menus.iter().map(|m| m["title"].as_str().unwrap()).collect();
    assert_eq!(titles.first(), Some(&"File"));
    let places: Vec<usize> = titles.iter().map(|t| order.iter().position(|o| o == t).unwrap()).collect();
    assert!(places.windows(2).all(|w| w[0] < w[1]), "menus in order: {titles:?}");
    for r in all_rows(&menus) {
        if r["separator"] == true {
            continue;
        }
        let command = r["command"].as_str().unwrap();
        assert!(glyphcraft_engine::find_command(command).is_some(), "only engine commands are listed: {r}");
        assert_eq!(r["path"][0], menus.iter().find(|m| m["rows"].as_array().unwrap().contains(r)).unwrap()["title"]);
    }
}

/// The rows come in groups with a separator between them: none at a menu's start or end, no two in a row. Quit ends File.
#[test]
fn separators_stand_between_the_groups() {
    let mut s = Session::with_document();
    for params in [json!({}), json!({"window": true})] {
        let menus = bar(&mut s, params);
        for m in &menus {
            let rows = m["rows"].as_array().unwrap();
            let line = |r: &Value| r["separator"] == true && r["path"].as_array().unwrap().len() == 1;
            let own: Vec<bool> = rows.iter().map(line).collect();
            assert!(own.first() == Some(&false) && own.last() == Some(&false), "{}", m["title"]);
            assert!(own.windows(2).all(|w| w != [true, true]), "{}", m["title"]);
        }
    }
    let menus = bar(&mut s, json!({"window": true}));
    let file: Vec<&str> = menu(&menus, "File").iter().filter(|r| r["path"] == json!(["File"])).filter_map(|r| r["command"].as_str()).collect();
    let place = |id: &str| file.iter().position(|c| *c == id).unwrap_or_else(|| panic!("{id} is in File itself"));
    let order = ["file.new", "file.open", "file.save", "file.revertToSaved", "file.export", "font.info", "file.print", "app.quit"];
    assert!(order.windows(2).all(|w| place(w[0]) < place(w[1])), "{file:?}");
    assert_eq!(file.last(), Some(&"app.quit"));
}

#[test]
fn undo_reads_nothing_to_undo_then_the_step_it_takes_back() {
    let mut s = Session::with_document();
    let undo = row(&bar(&mut s, json!({})), "edit.undo").clone();
    assert_eq!((&undo["label"], &undo["enabled"], &undo["disabledReason"]), (&json!("Undo"), &json!(false), &json!("nothing to undo")));
    assert_eq!(undo["shortcut"], "Cmd+Z");
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": rect()})).unwrap();
    let menus = bar(&mut s, json!({}));
    let undo = row(&menus, "edit.undo");
    assert_eq!((&undo["label"], &undo["enabled"]), (&json!("Undo Add Path"), &json!(true)));
    assert!(undo.get("disabledReason").is_none());
    assert_eq!(row(&menus, "edit.redo")["label"], "Redo");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(row(&bar(&mut s, json!({})), "edit.redo")["label"], "Redo Add Path");
}

#[test]
fn an_option_alternate_rides_on_its_base_row_and_dialog_rows_are_left_out() {
    let mut s = Session::with_document();
    let menus = bar(&mut s, json!({}));
    let tidy = row(&menus, "path.tidyUpPaths");
    assert_eq!(tidy["alternate"]["command"], "path.tidyUpPathsForAllMasters");
    assert_eq!(tidy["alternate"]["label"], glyphcraft_engine::find_command("path.tidyUpPathsForAllMasters").unwrap().label);
    let rows = all_rows(&menus);
    for gone in ["path.tidyUpPathsForAllMasters", "path.forceExtremes", "kerning.autoKern", "font.overlayFonts"] {
        assert!(!rows.iter().any(|r| r["command"] == gone), "{gone} has no row of its own");
    }
}

#[test]
fn a_custom_shortcut_is_shown_in_place_of_the_default() {
    let mut s = Session::with_document();
    let set = s.execute("settings.setShortcut", &json!({"command": "path.tidyUpPaths", "shortcut": "Cmd+Alt+Shift+K", "replace": true})).unwrap();
    assert_eq!(set["set"], true, "{set}");
    let menus = bar(&mut s, json!({}));
    assert_eq!(row(&menus, "path.tidyUpPaths")["shortcut"], set["shortcut"]);
    assert_eq!(row(&menus, "edit.undo")["shortcut"], "Cmd+Z");
}

#[test]
fn enabled_rows_are_the_answer_of_command_availability() {
    let mut s = Session::with_document();
    for params in [json!({}), json!({"view": "fontView", "targets": {"glyphs": ["A"]}}), json!({"targets": {"glyphs": ["A"], "points": [[0, 0]]}})] {
        let menus = bar(&mut s, params.clone());
        let answer = s.query("commands.availability", &params).unwrap();
        for r in all_rows(&menus).into_iter().filter(|r| r.get("params").is_none() && r["separator"] != true) {
            let id = r["command"].as_str().unwrap();
            let a =
                answer["commands"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap_or_else(|| panic!("{id} is in commands.availability"));
            assert_eq!((&r["enabled"], r.get("disabledReason")), (&a["enabled"], a.get("reason")), "{id} with {params}");
        }
    }
    assert!(s.query("menus.bar", &json!({"view": "sideways"})).is_err());
}

#[test]
fn open_recent_follows_open_and_the_window_menu_ends_with_the_documents() {
    let mut s = Session::with_document();
    s.add_document(Font::new("Second"), None).unwrap();
    let menus = bar(&mut s, json!({}));
    let file = menu(&menus, "File");
    let open = file.iter().position(|r| r["command"] == "file.open").unwrap();
    let next = &file[open + 1];
    assert_eq!((&next["command"], &next["path"]), (&json!("file.openRecent"), &json!(["File", "Open Recent"])));
    let window = menu(&menus, "Window");
    let docs: Vec<&Value> = window.iter().filter(|r| r["command"] == "document.activate").collect();
    assert_eq!(docs.len(), 2);
    assert_eq!((&docs[0]["params"], &docs[1]["params"]), (&json!({"index": 0}), &json!({"index": 1})));
    assert_eq!(docs.iter().filter(|d| d["checked"] == true).count(), 1, "one document is active");
    assert!(docs.iter().all(|d| d["edited"] == false));
    assert_eq!(window[window.len() - 3]["separator"], true, "a line before the documents");
    assert_eq!(window.last().unwrap()["command"], "document.activate");
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": rect()})).unwrap();
    let menus = bar(&mut s, json!({}));
    let active = menu(&menus, "Window").iter().find(|r| r["checked"] == true).unwrap().clone();
    assert_eq!(active["edited"], true);
}
