//! The window's commands as engine data (`glyphcraft_engine::window_commands`) and the queries that list them:
//! `menus.bar {window: true}`, `commands.list {host: true}`, `commands.search`, `settings.listShortcuts`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;
use std::path::Path;

use glyphcraft_engine::shortcuts::{Chord, WindowCommand};
use glyphcraft_engine::window_commands::{WINDOW_COMMANDS, find, is_alternate};
use glyphcraft_engine::{Session, find_command};
use serde_json::{Value, json};

/// Menu commands the inventory specifies for the window that no window has yet; a row moves out of here with its code.
const NOT_BUILT: &[&str] = &[
    "app.openPreferencesEditor",
    "app.quickHelp",
    "edit.emojiAndSymbols",
    "edit.moreInfo",
    "glyphDataEditor.show",
    "sourceDiff.show",
    "view.showCurvature",
    "view.showOutlineErrors",
];

fn query(s: &mut Session, id: &str, params: Value) -> Value {
    s.query(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn menu_rows(bar: &Value, title: &str) -> Vec<Value> {
    bar["menus"].as_array().unwrap().iter().find(|m| m["title"] == title).unwrap()["rows"].as_array().unwrap().clone()
}

fn all_rows(bar: &Value) -> Vec<Value> {
    bar["menus"].as_array().unwrap().iter().flat_map(|m| m["rows"].as_array().unwrap().clone()).collect()
}

fn row(bar: &Value, command: &str) -> Value {
    all_rows(bar).into_iter().find(|r| r["command"] == command).unwrap_or_else(|| panic!("{command} has a row"))
}

/// The `kind = "ui"` command rows of `spec/inventory/*.toml`.
fn inventory() -> Vec<toml::Table> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/inventory");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "toml") {
            continue;
        }
        let file: toml::Table = std::fs::read_to_string(&path).unwrap().parse().unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let rows = file.get("command").and_then(|c| c.as_array()).cloned().unwrap_or_default();
        out.extend(rows.into_iter().filter_map(|r| r.as_table().cloned()).filter(|r| r.get("kind").and_then(|k| k.as_str()) == Some("ui")));
    }
    out
}

/// The table says of each command what its inventory row says, and holds every window command with a menu row.
#[test]
fn the_table_agrees_with_the_inventory() {
    let rows = inventory();
    let text = |row: &toml::Table, key: &str| row.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string();
    for c in WINDOW_COMMANDS {
        let row = rows.iter().find(|r| text(r, "id") == c.id).unwrap_or_else(|| panic!("{} has a ui row", c.id));
        let menu: Vec<&str> = row.get("menu").and_then(|m| m.as_array()).into_iter().flatten().filter_map(|m| m.as_str()).collect();
        assert_eq!((text(row, "label").as_str(), menu.as_slice()), (c.label, c.menu), "{}", c.id);
        assert_eq!((text(row, "shortcut").as_str(), text(row, "when").as_str()), (c.shortcut.unwrap_or(""), c.when.unwrap_or("")), "{}", c.id);
    }
    // Reset Layout belongs to one toolkit's docking.
    let missing: BTreeSet<String> = rows
        .iter()
        .filter(|r| r.get("menu").and_then(|m| m.as_array()).is_some_and(|m| !m.is_empty()))
        .map(|r| text(r, "id"))
        .filter(|id| id != "window.resetLayout" && find(id).is_none())
        .collect();
    assert_eq!(missing.iter().map(String::as_str).collect::<Vec<_>>(), NOT_BUILT);
}

#[test]
fn ids_are_unique_and_never_the_engines() {
    let mut seen = BTreeSet::new();
    for c in WINDOW_COMMANDS {
        assert!(seen.insert(c.id), "{} is listed twice", c.id);
        assert!(find_command(c.id).is_none(), "{} is an engine command", c.id);
        assert!(c.shortcut.is_none_or(|text| Chord::parse(text).is_ok()), "{}: {:?}", c.id, c.shortcut);
        if let Some(alternate) = c.alternate {
            assert!(find(alternate).is_some_and(|a| !a.menu.is_empty()), "{}: {alternate}", c.id);
        }
    }
}

/// The table's switches are those `commands.availability` names without a state; the session holds the others'.
#[test]
fn the_switches_are_the_menu_switches() {
    let mut s = Session::with_document();
    let answer = query(&mut s, "commands.availability", json!({}));
    let engine: BTreeSet<&str> =
        answer["switches"].as_array().unwrap().iter().filter(|r| r.get("checked").is_none()).map(|r| r["id"].as_str().unwrap()).collect();
    let table: BTreeSet<&str> = WINDOW_COMMANDS.iter().filter(|c| c.switch.is_some()).map(|c| c.id).collect();
    assert_eq!(table, engine);
    for a in WINDOW_COMMANDS.iter().filter_map(|c| c.switch) {
        assert!(WINDOW_COMMANDS.iter().filter_map(|c| c.switch).all(|b| b.key != a.key || b.default == a.default), "{} has one default", a.key);
    }
}

#[test]
fn the_menu_bar_lists_window_commands_only_when_asked() {
    let mut s = Session::with_document();
    let plain = query(&mut s, "menus.bar", json!({}));
    assert!(all_rows(&plain).iter().all(|r| r.get("host").is_none() && r["command"] != "view.zoomIn"));

    let bar = query(&mut s, "menus.bar", json!({"window": true}));
    for c in WINDOW_COMMANDS.iter().filter(|c| !c.menu.is_empty() && !is_alternate(c.id)) {
        let r = row(&bar, c.id);
        assert_eq!((&r["host"], &r["enabled"], &r["path"], &r["label"]), (&json!(true), &json!(true), &json!(c.menu), &json!(c.label)));
        assert_eq!(r.get("checked").is_some(), c.switch.is_some(), "{r}");
    }
    let own: Vec<Value> = all_rows(&bar).into_iter().filter(|r| r.get("host").is_none()).collect();
    assert_eq!(own, all_rows(&plain), "the engine's rows stay as they are, in their order");

    // The window's rows follow the engine's, and the documents end the Window menu.
    let file = menu_rows(&bar, "File");
    let place = |id: &str| file.iter().position(|r| r["command"] == id).unwrap();
    assert!(place("file.save") < place("app.quit"));
    assert_eq!(menu_rows(&bar, "Window").last().unwrap()["command"], "document.activate");

    // Close Tab carries Reopen Last Closed Tab, which has no row.
    let close = row(&bar, "view.closeTab");
    assert_eq!((&close["alternate"]["command"], &close["alternate"]["host"]), (&json!("view.reopenLastClosedTab"), &json!(true)));
    assert!(!all_rows(&bar).iter().any(|r| r["command"] == "view.reopenLastClosedTab"));
}

/// The window's own switches are as the host says; the session's rows show its state, window or not.
#[test]
fn switch_rows_are_checked_as_the_host_says_or_as_in_a_new_window() {
    let mut s = Session::with_document();
    let bar = query(&mut s, "menus.bar", json!({"window": true}));
    assert_eq!((&row(&bar, "window.palette")["checked"], &row(&bar, "window.previewPanel")["checked"]), (&json!(true), &json!(false)));
    assert_eq!((&row(&bar, "view.showNodes")["checked"], &row(&bar, "path.togglePowerNudge")["checked"]), (&json!(true), &json!(false)));

    s.execute("path.togglePowerNudge", &json!({})).unwrap();
    s.execute("view.showNodes", &json!({})).unwrap();
    let bar = query(&mut s, "menus.bar", json!({"window": true, "switches": {"palette": false, "previewPanel": true}}));
    assert_eq!((&row(&bar, "window.palette")["checked"], &row(&bar, "window.previewPanel")["checked"]), (&json!(false), &json!(true)));
    let plain = query(&mut s, "menus.bar", json!({}));
    for bar in [&bar, &plain] {
        // One switch, two rows.
        assert_eq!((&row(bar, "view.showNodes")["checked"], &row(bar, "view.showNodesInForeground")["checked"]), (&json!(false), &json!(false)));
        assert_eq!(row(bar, "path.togglePowerNudge")["checked"], true);
    }

    for bad in [json!({"pallete": false}), json!({"palette": 1}), json!(["palette"])] {
        assert!(s.query("menus.bar", &json!({"window": true, "switches": bad})).is_err(), "{bad}");
    }
    let held = s.query("menus.bar", &json!({"window": true, "switches": {"nodes": false}})).unwrap_err().to_string();
    assert!(held.contains("held by the session"), "{held}");
}

#[test]
fn shortcuts_are_displayed_as_the_platform_shows_them() {
    let mut s = Session::with_document();
    for (platform, kerning, undo) in [("mac", "⌥⌘K", "⌘Z"), ("windows", "Ctrl+Alt+K", "Ctrl+Z"), ("linux", "Ctrl+Alt+K", "Ctrl+Z")] {
        let bar = query(&mut s, "menus.bar", json!({"window": true, "platform": platform}));
        let r = row(&bar, "window.kerning");
        assert_eq!((&r["shortcut"], &r["display"]), (&json!("Cmd+Alt+K"), &json!(kerning)));
        assert_eq!(row(&bar, "edit.undo")["display"], undo);
        assert_eq!(row(&bar, "view.showNodes")["display"], Value::Null);
        assert!(row(&bar, "view.closeTab")["alternate"]["display"].is_string());
        let r = query(&mut s, "shortcuts.resolve", json!({"key": "Z", "cmd": true, "platform": platform}));
        assert_eq!((&r["command"], &r["display"]), (&json!("edit.undo"), &json!(undo)));
        let list = query(&mut s, "settings.listShortcuts", json!({"search": "window.kerning", "platform": platform}));
        let shown = list["shortcuts"].as_array().unwrap().iter().find(|r| r["command"] == "window.kerning").unwrap().clone();
        assert_eq!(shown["display"], kerning);
    }
    for id in ["menus.bar", "settings.listShortcuts"] {
        assert!(s.query(id, &json!({"platform": "amiga"})).is_err(), "{id}");
    }
}

/// Without a window the shortcut commands know the window's commands and fixed keys: a taken combination is refused.
#[test]
fn window_commands_take_shortcuts_without_a_window() {
    let mut s = Session::with_document();
    let list = query(&mut s, "settings.listShortcuts", json!({}));
    let rows = list["shortcuts"].as_array().unwrap().clone();
    let of = |id: &str| rows.iter().filter(|r| r["command"] == id).cloned().collect::<Vec<_>>();
    assert_eq!((&of("view.newTab")[0]["shortcut"], &of("view.newTab")[0]["section"]), (&json!("Cmd+T"), &json!("View")));
    assert_eq!((&of("tool.draw")[0]["shortcut"], &of("tool.draw")[0]["fixed"]), (&json!("P"), &json!(true)));
    assert_eq!(of("tool.select").len(), 1, "a tool's command is listed as the tool");
    let mode = of("editView.toggleTextMode");
    assert_eq!((mode.len(), &mode[0]["shortcut"], &mode[1]["shortcut"], &mode[1]["fixed"]), (2, &Value::Null, &json!("Escape"), &json!(true)));
    assert_eq!(mode[1]["when"], "editView");
    let ninth = rows.iter().find(|r| r["shortcut"] == "Cmd+9").unwrap();
    assert_eq!((&ninth["command"], &ninth["params"]), (&json!("view.selectMaster"), &json!({"master": 8})));
    assert!(of("fontView.getState").is_empty(), "a report has no shortcut");

    let mut set = |command: &str, shortcut: &str, replace: bool| {
        s.execute("settings.setShortcut", &json!({"command": command, "shortcut": shortcut, "replace": replace})).unwrap()
    };
    let r = set("glyph.newGlyph", "Cmd+T", false);
    assert_eq!((&r["set"], &r["conflicts"][0]["command"]), (&json!(false), &json!("view.newTab")));
    let r = set("glyph.newGlyph", "Cmd+1", true);
    assert_eq!((&r["set"], &r["conflicts"][0]["fixed"]), (&json!(false), &json!(true)), "a numbered key cannot be taken");
    assert_eq!(set("view.newTab", "Cmd+Alt+Shift+E", false)["set"], true);
    assert_eq!(row(&query(&mut s, "menus.bar", json!({"window": true})), "view.newTab")["shortcut"], "Cmd+Alt+Shift+E");
}

/// A window that hands its own list over is listed instead of the table.
#[test]
fn a_windows_own_list_replaces_the_table() {
    let mut s = Session::with_document();
    let search = |s: &mut Session, text: &str| query(s, "commands.search", json!({ "text": text }))["results"].as_array().unwrap().clone();
    let found = search(&mut s, "zoom in");
    assert_eq!((&found[0]["id"], &found[0]["host"], &found[0]["enabled"]), (&json!("view.zoomIn"), &json!(true), &json!(true)));
    let undo = search(&mut s, "undo");
    assert!(undo.iter().any(|r| r["id"] == "edit.undo" && r.get("host").is_none()));

    let own = WindowCommand { id: "my.command".into(), label: "Mine".into(), shortcut: Some("Cmd+Alt+Shift+9".into()), ..WindowCommand::default() };
    s.set_window_commands(vec![own]);
    assert!(search(&mut s, "zoom in").iter().all(|r| r.get("host").is_none()));
    let list = query(&mut s, "settings.listShortcuts", json!({}));
    let ids: BTreeSet<&str> = list["shortcuts"].as_array().unwrap().iter().map(|r| r["command"].as_str().unwrap()).collect();
    assert!(ids.contains("my.command") && !ids.contains("view.newTab") && !ids.contains("tool.draw"));
}

#[test]
fn commands_list_gives_the_table_for_a_host() {
    let mut s = Session::new();
    let list = |s: &mut Session, params: Value| query(s, "commands.list", params)["commands"].as_array().unwrap().clone();
    assert!(list(&mut s, json!({})).iter().all(|c| c.get("host").is_none()));
    let host = list(&mut s, json!({"host": true}));
    assert_eq!(host.len(), WINDOW_COMMANDS.len());
    let entry = |id: &str| host.iter().find(|c| c["id"] == id).unwrap().clone();
    assert_eq!(entry("window.palette")["switch"], json!({"key": "palette", "default": true}));
    let own = list(&mut s, json!({"pattern": "view.showBoundingBox"}));
    assert_eq!((&own[0]["switch"], own[0].get("host")), (&json!({"key": "boundingBox", "default": false}), None));
    assert_eq!(entry("view.closeTab")["alternate"], "view.reopenLastClosedTab");
    assert_eq!(
        (&entry("hint.tt.toggleDirection")["when"], &entry("hint.tt.toggleDirection")["fixed"]),
        (&json!("tool:trueTypeInstructor"), &json!(true))
    );
    assert_eq!((&entry("fontView.getState")["query"], &entry("view.zoomIn")["query"]), (&json!(true), &json!(false)));
    assert!(entry("view.setZoom").get("inputSchema").is_none());
    let detailed = list(&mut s, json!({"host": true, "pattern": "SET ZOOM", "detail": true}));
    assert_eq!((detailed.len(), &detailed[0]["inputSchema"]["required"]), (1, &json!(["size"])));
    assert!(s.query("commands.list", &json!({"host": "yes"})).is_err());
}
