#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::{Group, reveal_msg};
use crate::app::Msg;
use crate::testing::TestApp;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-results-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn state(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["exportResults"].clone()
}

/// A font whose `bad name` no export may write.
fn bad_name() -> Session {
    let mut s = Session::with_document();
    s.edit("Add", |font| Ok(font.add_glyph("bad name", vec![0xE000], 500.0)?)).unwrap();
    s
}

/// What the person's export reported tells of the files outside the roots, also by how many rows there are: to a request it
/// looks as if nothing had been exported. It is told of an export it pressed the buttons of.
#[test]
fn the_persons_results_are_not_told_to_a_request() {
    use glyphcraft_engine::file_access::{AutomationRoots, Scope};
    let dir = temp("persons");
    let mut t = TestApp::with(bad_name());
    let request = Scope::request(AutomationRoots::new(Some(&dir), Some(&dir)).unwrap());
    let shown = |t: &TestApp, asks: &Scope| {
        let mut state = serde_json::Map::new();
        asks.run(|| super::inspect(&t.app, &mut state));
        state["exportResults"].clone()
    };
    let row = |t: &mut TestApp, asks: &Scope| {
        let menus = asks.run(|| crate::control::dispatch(&mut t.app, "ui.menu.list", &json!({}))).unwrap();
        let mut items = menus.as_array().unwrap().iter().flat_map(|menu| menu["items"].as_array().unwrap());
        let row = items.find(|item| item["command"] == "file.exportResults").unwrap();
        (row["enabled"].clone(), row["disabled_reason"].clone())
    };
    let (none, no_row) = (shown(&t, &request), row(&mut t, &request));
    for (whose, hidden) in [(Scope::PERSON, true), (request.clone(), false)] {
        let export = Msg::run("file.exportStatic", json!({"destination": dir.join("a")}));
        whose.run(|| t.app.run_now(export, false)).unwrap_err();
        let whole = shown(&t, &Scope::PERSON);
        assert_eq!((&whole["rows"][0]["subject"], &whole["rows"][0]["group"]), (&json!("bad name"), &json!("error")), "{whole}");
        assert_eq!(shown(&t, &request), if hidden { none.clone() } else { whole });
        // Neither does the menu say that there are any.
        assert_eq!(row(&mut t, &Scope::PERSON).0, true);
        assert_eq!(row(&mut t, &request) == no_row, hidden);
        let revealed = request.run(|| t.app.run_now(reveal_msg(0), false));
        assert_eq!(revealed.is_err(), hidden, "{revealed:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A person's export that is stopped lists why in the window, and Show opens the glyph in a new tab; a request that
/// names the command gets the error and no window; a clean export opens no window and says what it wrote.
#[test]
fn the_window_lists_what_stopped_an_export() {
    let dir = temp("errors");
    let mut t = TestApp::with(bad_name());
    t.error("engine.execute", json!({"command": "file.exportStatic", "params": {"destination": dir.join("a")}}));
    assert_eq!(state(&mut t)["open"], false, "a request opens nothing");

    t.app.sent.push(Msg::run("file.exportStatic", json!({"destination": dir.join("a")})));
    t.frames(3);
    let shown = state(&mut t);
    assert_eq!((&shown["open"], &shown["rows"][0]["group"]), (&json!(true), &json!("error")), "{shown}");
    assert_eq!((&shown["rows"][0]["subject"], &shown["rows"][0]["reveals"]), (&json!("bad name"), &json!("glyph")), "{shown}");
    assert!(!dir.join("a").exists());
    assert!(t.app.status.ends_with("nothing was written. Export Results lists 1 problem"), "{}", t.app.status);
    let text = t.app.view.export_results.text(|group| format!("{group:?}"));
    assert!(text.starts_with("Error\n  bad name: ") && text.contains("position 4"), "{text}");
    let tabs = t.app.view.tabs().tabs().len();
    t.app.sent.push(reveal_msg(0));
    t.frames(2);
    assert_eq!(t.app.view.tabs().tabs().len(), tabs + 1, "{}", t.app.status);

    t.app
        .session
        .edit("Leave out", |font| {
            let mut glyph = font.glyph_mut("bad name")?;
            glyph.export = false;
            Ok(())
        })
        .unwrap();
    t.app.sent.push(Msg::run("file.exportStatic", json!({"destination": dir.join("b"), "timestamp": 0})));
    t.frames(3);
    let shown = state(&mut t);
    assert_eq!(shown["open"], false, "{shown}");
    let said = format!("wrote 1 file in {}", dir.join("b").display());
    assert!(t.app.status.ends_with(&said), "{}", t.app.status);
    assert_eq!((shown["rows"].as_array().unwrap().len(), &shown["rows"][0]["reveals"]), (1, &json!("file")), "{shown}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Skipped fonts and warnings of a reply are listed before its files, and a warning that names a glyph shows it.
#[test]
fn a_reply_is_grouped() {
    let mut t = TestApp::new();
    let reply = json!({
        "fonts": [{"instance": "Bold", "warnings": ["glyph `A`: its overlaps were kept"], "files": [{"path": "/x/Bold.ttf"}]}],
        "skipped": [{"instance": "Medium", "reason": "it cannot be interpolated", "glyphs": [{"glyph": "A", "message": "differs"}]}],
        "warnings": ["glyph `A`: its overlaps were kept"],
    });
    let status = super::after_run(&mut t.app, "file.exportStatic", &reply).unwrap();
    assert!(status.ends_with("wrote 1 file, 1 skipped, 2 warnings"), "{status}");
    let groups: Vec<Group> = t.app.view.export_results.rows.iter().map(|r| r.group).collect();
    assert_eq!(groups, [Group::Skipped, Group::Skipped, Group::Warning, Group::Warning, Group::File]);
    t.frames(3);
    assert_eq!(state(&mut t)["rows"][2]["reveals"], "glyph");
    assert_eq!(super::after_run(&mut t.app, "glyph.newGlyph", &reply), None);
}
