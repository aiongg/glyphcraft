//! The Edit View tabs in the session (P12.surfaces.16): opening, closing and reopening, the master, layers and side each
//! shows, its preview settings, and what follows the document.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;
use std::path::Path;

use glyphcraft_engine::Session;
use glyphcraft_engine::prelude::*;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn refused(s: &mut Session, id: &str, params: Value) -> String {
    let before = tabs(s);
    let error = s.execute(id, &params).expect_err("refused").to_string();
    assert_eq!(tabs(s), before, "{id} {params}: a refused command changes nothing");
    error
}

fn tabs(s: &mut Session) -> Value {
    s.query("tabs.list", &json!({})).unwrap()
}

/// The ids in strip order, and the showing one.
fn strip(s: &mut Session) -> (Vec<u64>, Option<u64>) {
    let list = tabs(s);
    (list["tabs"].as_array().unwrap().iter().map(|t| t["id"].as_u64().unwrap()).collect(), list["active"].as_u64())
}

fn tab(s: &mut Session, id: u64) -> Value {
    tabs(s)["tabs"].as_array().unwrap().iter().find(|t| t["id"] == id).cloned().unwrap_or_else(|| panic!("tab {id}"))
}

/// The id of the first layer of `glyph`.
fn first_layer(s: &Session, glyph: &str) -> String {
    s.font().unwrap().glyph(glyph).unwrap().layers[0].id.clone()
}

/// Regular and Bold, with rectangles of different heights on A, B and C.
fn two_masters() -> (Session, String, String) {
    let mut s = Session::with_document();
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (at, glyph) in ["A", "B", "C"].iter().enumerate() {
        let height = 100 * (at + 1);
        run(&mut s, "path.addRectangle", json!({"glyph": glyph, "x": 0, "y": 0, "width": 50, "height": height}));
    }
    (s, ids[0].clone(), ids[1].clone())
}

#[test]
fn tabs_open_show_close_and_come_back_with_their_text() {
    let mut s = Session::with_document();
    assert_eq!(strip(&mut s), (vec![], None));
    assert!(refused(&mut s, "view.newTab", json!({})).contains("no glyph is selected"));
    assert_eq!(run(&mut s, "view.newTab", json!({"glyphs": ["A", "B"]})), json!({"tab": 1, "position": 2}));
    run(&mut s, "view.newTab", json!({"text": "Hamburg"}));
    // Without glyphs: the glyph the showing tab edits.
    run(&mut s, "view.newTab", json!({}));
    let second = tab(&mut s, 2);
    assert_eq!((&second["title"], &second["more"], &second["glyph"]), (&json!("Hamb"), &json!(true), &json!("H")));
    assert_eq!(tab(&mut s, 3)["title"], "H");

    // The text commands work on the showing tab.
    run(&mut s, "view.showTab", json!({"index": 2}));
    run(&mut s, "editView.insertText", json!({"glyphs": ["C"], "at": 2}));
    assert_eq!(run(&mut s, "editView.getText", json!({}))["items"], json!(["A", "B", "C"]));
    assert_eq!(run(&mut s, "editView.getText", json!({"tab": 3}))["items"], json!(["H"]));

    run(&mut s, "view.showTab", json!({"index": 3}));
    let closed = run(&mut s, "view.closeTab", json!({}));
    assert_eq!(closed, json!({"closed": [2], "tab": 1, "position": 2}), "the tab to the left shows");
    assert!(s.text_session("2").is_none());
    run(&mut s, "view.showNextTab", json!({}));
    run(&mut s, "view.showNextTab", json!({}));
    assert_eq!(strip(&mut s), (vec![1, 3], None), "after the last tab comes Font View");
    assert_eq!(run(&mut s, "view.reopenLastClosedTab", json!({})), json!({"tab": 2, "position": 3}));
    assert_eq!(strip(&mut s), (vec![1, 2, 3], Some(2)));
    assert_eq!(run(&mut s, "editView.getText", json!({}))["items"].as_array().unwrap().len(), 7);

    run(&mut s, "view.closeOtherTabs", json!({}));
    assert_eq!(strip(&mut s), (vec![2], Some(2)));
    assert_eq!(tabs(&mut s)["closed"], 2);
    // An id is never given again.
    assert_eq!(run(&mut s, "view.newTab", json!({"glyphs": ["Z"]}))["tab"], 4);
    assert_eq!(run(&mut s, "fontView.show", json!({})), json!({"tab": null, "position": 1}));
    for (id, params) in [
        ("view.closeTab", json!({})),
        ("view.closeTab", json!({"index": 9})),
        ("view.showTab", json!({"index": 0})),
        ("view.showTab", json!({"index": -1})),
        ("view.newTab", json!({"glyphs": ["nowhere"]})),
        ("view.newTab", json!({"glyphs": []})),
    ] {
        refused(&mut s, id, params);
    }
}

#[test]
fn editing_glyphs_shows_the_tab_that_holds_exactly_them() {
    let mut s = Session::with_document();
    run(&mut s, "view.newTab", json!({"glyphs": ["A", "B"]}));
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    assert_eq!(run(&mut s, "view.editSelectedGlyphs", json!({"glyphs": ["A", "B"]}))["tab"], 1);
    assert_eq!(run(&mut s, "view.editSelectedGlyphs", json!({"glyphs": ["B", "A"]}))["tab"], 3, "another order is another text");
}

#[test]
fn a_new_tab_does_not_take_the_text_an_agent_keeps() {
    let mut s = Session::with_document();
    run(&mut s, "editView.setText", json!({"text": "agent"}));
    run(&mut s, "editView.setText", json!({"tab": "7", "text": "seven"}));
    assert_eq!(run(&mut s, "view.newTab", json!({"glyphs": ["A"]}))["tab"], 8);
    assert_eq!(run(&mut s, "editView.getText", json!({"tab": "1"}))["text"], "agent");
}

#[test]
fn each_tab_keeps_its_master_layers_and_side() {
    let (mut s, regular, bold) = two_masters();
    run(&mut s, "view.newTab", json!({"glyphs": ["A", "B"]}));
    run(&mut s, "view.selectMaster", json!({"master": 1}));
    run(&mut s, "view.newTab", json!({"glyphs": ["C"]}));
    assert_eq!(tab(&mut s, 2)["master"], bold.as_str(), "a new tab draws in the master it was opened from");
    run(&mut s, "view.selectMaster", json!({"master": regular}));
    run(&mut s, "path.editBackground", json!({}));
    let list = tabs(&mut s);
    assert_eq!((&list["tabs"][0]["master"], &list["tabs"][1]["master"]), (&json!(bold), &json!(regular)));
    assert_eq!((&list["tabs"][0]["side"], &list["tabs"][1]["side"]), (&json!("foreground"), &json!("background")));

    // One glyph in another layer; the others stay in the tab's master.
    run(&mut s, "view.showTab", json!({"index": 2}));
    assert_eq!(run(&mut s, "layers.select", json!({"layer": regular})), json!({"layers": {"A": regular}}));
    let first = tab(&mut s, 1);
    assert_eq!((&first["layer"], &first["layers"]), (&json!(regular), &json!({"A": regular})));
    let layout = s.query("editView.layout", &json!({})).unwrap();
    assert_eq!((&layout["master"], &layout["items"][0]["layer"], &layout["items"][1]["layer"]), (&json!(bold), &json!(regular), &json!(bold)));
    // Choosing a master drops it.
    run(&mut s, "view.selectMaster", json!({"master": "Bold"}));
    assert_eq!(tab(&mut s, 1)["layers"], json!({}));

    // Font View draws in the master of the tab shown last, also once that tab is closed.
    run(&mut s, "fontView.show", json!({}));
    run(&mut s, "view.closeTab", json!({"index": 2}));
    assert_eq!(tabs(&mut s)["master"], bold.as_str());
    for (id, params) in [
        ("view.selectMaster", json!({"master": 2})),
        ("view.selectMaster", json!({"master": "Black"})),
        ("view.selectMaster", json!({})),
        ("layers.select", json!({"glyphs": ["A"], "layer": "gone"})),
    ] {
        refused(&mut s, id, params);
    }
}

#[test]
fn a_command_on_the_tab_shown_last_says_that_only_other_tabs_are_open() {
    let (mut s, regular, _) = two_masters();
    let pick = json!({"glyphs": ["A"], "layer": regular});
    assert!(refused(&mut s, "layers.select", pick.clone()).contains("view.newTab opens one"));
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    run(&mut s, "view.newTab", json!({"glyphs": ["B"]}));
    run(&mut s, "fontView.show", json!({}));
    run(&mut s, "view.closeTab", json!({"index": 3}));
    assert_eq!(strip(&mut s), (vec![1], None));
    for (id, params) in [("layers.select", pick.clone()), ("path.editBackground", json!({}))] {
        let error = refused(&mut s, id, params);
        assert!(error.contains("view.showTab shows one") && !error.contains("no Edit View tab is open"), "{id}: {error}");
    }
    run(&mut s, "view.showTab", json!({"index": 2}));
    run(&mut s, "layers.select", pick);
}

#[test]
fn a_deleted_layer_falls_back_to_its_master_and_undo_brings_it_back() {
    let (mut s, regular, bold) = two_masters();
    let backup = run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A"], "name": "Backup"}))["layer"].as_str().unwrap().to_string();
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    run(&mut s, "view.selectMaster", json!({"master": bold}));
    run(&mut s, "layers.select", json!({"layer": backup}));
    assert_eq!(tab(&mut s, 1)["layer"], backup.as_str());
    run(&mut s, "layers.delete", json!({"glyphs": ["A"], "layers": [backup]}));
    assert_eq!(tab(&mut s, 1)["layer"], regular.as_str(), "the backup's master, not the tab's");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(tab(&mut s, 1)["layer"], backup.as_str());
}

#[test]
fn undo_leaves_the_tabs_and_a_failed_batch_puts_them_back() {
    let (mut s, _, bold) = two_masters();
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    let (revision, steps) = (s.doc().unwrap().revision, s.doc().unwrap().history.undo.len());
    run(&mut s, "view.selectMaster", json!({"master": bold}));
    run(&mut s, "preview.invert", json!({}));
    assert_eq!((s.doc().unwrap().revision, s.doc().unwrap().history.undo.len()), (revision, steps), "no undo step");
    let before = tabs(&mut s);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(tabs(&mut s), before);

    let steps = json!([
        {"command": "view.closeTab", "params": {}},
        {"command": "view.newTab", "params": {"glyphs": ["B"]}},
        {"command": "view.showTab", "params": {"index": 40}},
    ]);
    assert!(s.execute("command.batch", &json!({"steps": steps})).is_err());
    assert_eq!(tabs(&mut s), before);
    assert_eq!(run(&mut s, "editView.getText", json!({}))["items"], json!(["A"]));

    s.begin("Move").unwrap();
    assert!(s.preview("view.newTab", &json!({"glyphs": ["B"]})).is_err());
    s.cancel().unwrap();
}

#[test]
fn removed_glyphs_leave_the_tabs() {
    let mut s = Session::with_document();
    let backup = run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A"], "name": "Backup"}))["layer"].clone();
    run(&mut s, "view.newTab", json!({"glyphs": ["A", "B"]}));
    run(&mut s, "layers.select", json!({"glyphs": ["A"], "layer": backup}));
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    run(&mut s, "view.closeTab", json!({}));
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["A"]}));
    let list = tabs(&mut s);
    assert_eq!((&list["active"], &list["closed"]), (&Value::Null, &json!(0)), "the showing tab lost its glyphs, the closed one is forgotten");
    assert_eq!(strip(&mut s).0, [1]);
    assert_eq!((&list["tabs"][0]["glyph"], &list["tabs"][0]["layers"]), (&json!("B"), &json!({})));
    assert!(s.text_session("3").is_none());

    run(&mut s, "view.showTab", json!({"index": 2}));
    let own = first_layer(&s, "B");
    run(&mut s, "layers.select", json!({"glyphs": ["B"], "layer": own}));
    run(&mut s, "glyph.rename", json!({"glyph": "B", "newName": "B.alt"}));
    let first = tab(&mut s, 1);
    assert_eq!((&first["glyph"], first["layers"].get("B.alt").is_some()), (&json!("B.alt"), true), "a renamed glyph stays: {first}");
}

/// Every document has its own strip; closing it drops the strip, and the other's stays.
#[test]
fn a_document_keeps_its_own_tabs_and_takes_them_along() {
    let mut s = Session::with_document();
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    run(&mut s, "file.new", json!({}));
    assert_eq!(strip(&mut s), (vec![], None), "a document opens on Font View");
    run(&mut s, "view.newTab", json!({"glyphs": ["B"]}));
    run(&mut s, "view.newTab", json!({"glyphs": ["C"]}));
    let last = s.events(0).last;
    let second = s.doc().unwrap().id;
    run(&mut s, "file.close", json!({"discard": [second]}));
    assert_eq!(strip(&mut s), (vec![1], Some(1)));
    assert_eq!(tab(&mut s, 1)["glyph"], "A");
    assert!(!s.events(last).events.iter().any(|e| e["area"] == "tabs"), "the other document's tabs did not change");
}

#[test]
fn a_change_of_tabs_is_a_session_event() {
    let mut s = Session::with_document();
    let id = s.doc().unwrap().id;
    let last = s.events(0).last;
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    run(&mut s, "view.showTab", json!({"index": 2}));
    run(&mut s, "preview.flip", json!({}));
    run(&mut s, "fontView.show", json!({}));
    let events: Vec<Value> = s.events(last).events.into_iter().filter(|e| e["kind"] == "session").collect();
    let shown: Vec<(&Value, &Value, &Value)> = events.iter().map(|e| (&e["area"], &e["document"], &e["tab"])).collect();
    let (area, doc, one) = (json!("tabs"), json!(id), json!(1));
    assert_eq!(shown, [(&area, &doc, &one), (&area, &doc, &one), (&area, &doc, &Value::Null)], "showing the showing tab is no change");
}

/// The previews of a tab: each parameter `preview.line` and `preview.render` leave out comes from the showing tab.
#[test]
fn previews_draw_what_the_showing_tab_says() {
    let (mut s, regular, bold) = two_masters();
    assert!(s.query("preview.line", &json!({})).is_err(), "nothing to draw without a tab");
    run(&mut s, "view.newTab", json!({"glyphs": ["A", "B"]}));
    run(&mut s, "view.selectMaster", json!({"master": bold}));
    let line = |s: &mut Session, params: Value| s.query("preview.line", &params).unwrap();
    let glyphs = |reply: &Value| reply["items"].as_array().unwrap().iter().map(|i| i["glyph"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let own = line(&mut s, json!({}));
    assert_eq!((glyphs(&own), &own["items"][0]["source"]), (vec!["A".into(), "B".into()], &json!(bold)));
    let told = line(&mut s, json!({"glyphs": ["C"], "master": regular}));
    assert_eq!((glyphs(&told), &told["items"][0]["source"]), (vec!["C".into()], &json!(regular)));

    let settings = run(&mut s, "preview.setBlur", json!({"amount": 40}));
    assert_eq!(settings["blur"], 10.0, "held to the range");
    run(&mut s, "preview.setBlur", json!({"amount": 0}));
    run(&mut s, "preview.setOffset", json!({"x": 5}));
    assert_eq!(run(&mut s, "preview.setOffset", json!({"dx": -7.5}))["offset"], -2.5);
    let render = |s: &mut Session, params: Value| s.query("preview.render", &params).unwrap()["svg"].as_str().unwrap().to_string();
    let plain = render(&mut s, json!({"format": "svg"}));
    run(&mut s, "preview.invert", json!({}));
    run(&mut s, "preview.flip", json!({"target": "panel"}));
    let inverted = render(&mut s, json!({"format": "svg"}));
    assert_ne!(plain, inverted);
    assert_eq!(render(&mut s, json!({"format": "svg", "invert": false})), plain, "a parameter that is given wins");
    assert_eq!(
        render(&mut s, json!({"format": "svg", "settings": "panel"})),
        render(&mut s, json!({"format": "svg", "invert": false, "flip": true}))
    );

    // Another tab has settings of its own.
    run(&mut s, "view.newTab", json!({"glyphs": ["A", "B"]}));
    assert_eq!(render(&mut s, json!({"format": "svg"})), plain);
    for (id, params) in [
        ("preview.setInstance", json!({"instance": "Nowhere"})),
        ("preview.setInstance", json!({"instance": "location"})),
        ("preview.setOffset", json!({"x": 1, "dx": 1})),
        ("preview.setBlur", json!({})),
        ("preview.invert", json!({"target": "strip"})),
    ] {
        refused(&mut s, id, params);
    }
}

/// Display strings open as tabs behind Font View.
#[test]
fn display_strings_open_in_the_strip() {
    let mut s = Session::with_document();
    run(&mut s, "document.setDisplayStrings", json!({"strings": ["AB", "C"]}));
    run(&mut s, "editView.openDisplayStrings", json!({}));
    assert_eq!(strip(&mut s), (vec![1, 2], None));
    assert_eq!(tab(&mut s, 2)["glyph"], "C");
}

/// The commands whose `tab` is a page of a dialog.
const OF_DIALOGS: &[&str] = &["dialog.describe", "dialog.open"];

/// A command whose parameters may leave out the tab says so in its entry, by which a window hands its own over or refuses.
/// In a session of a window that handed none over, none of these commands goes on to a tab of the engine's.
#[test]
fn a_command_that_may_name_no_tab_says_so_and_finds_none_in_a_window() {
    let of_showing: Vec<_> = glyphcraft_engine::command_specs().iter().filter_map(|c| Some((c, c.showing_tab?))).collect();
    for command in glyphcraft_engine::command_specs().iter().filter(|c| c.params.contains("tab?: id") && !OF_DIALOGS.contains(&c.id)) {
        let leaves = command.showing_tab.unwrap_or_else(|| panic!("{}: `CommandSpec::on_showing_tab`", command.id));
        assert!(leaves(&json!({})) && leaves(&Value::Null) && leaves(&json!({"tab": null})), "{}", command.id);
        assert!(!leaves(&json!({"tab": "1"})) && !leaves(&json!({"tab": 1})), "{}", command.id);
    }

    let (mut s, ..) = two_masters();
    let one = json!({"tab": "1", "text": "A", "tabs": ["1"], "master": 0});
    s.execute("editView.setText", &one).unwrap();
    s.set_host_steps(|_, _| false);
    let before = s.text_session("1").cloned();
    for (command, leaves) in &of_showing {
        // `text` for the one that reads it before it looks for its tab.
        let params = json!({"text": "A"});
        assert!(leaves(&params), "{}", command.id);
        assert_eq!(leaves(&one), command.id == "editView.openDisplayStrings", "{}: it can name no tab", command.id);
        let error = s.execute(command.id, &params).unwrap_err().to_string();
        assert!(error.contains("the window's own"), "{}: {error}", command.id);
        assert_eq!((s.text_tabs(), s.text_session("1").cloned()), (vec!["1".to_string()], before.clone()), "{}", command.id);
    }
}

/// Without a window the side that the tab edits is the session's; in a window it is the window's, and no check mark says so.
#[test]
fn the_check_mark_of_edit_background_is_left_out_in_a_window() {
    let (mut s, ..) = two_masters();
    run(&mut s, "view.newTab", json!({"glyphs": ["A"]}));
    run(&mut s, "path.editBackground", json!({"on": true}));
    let marks = |s: &mut Session| {
        let switches = s.query("commands.availability", &json!({"ids": []})).unwrap()["switches"].clone();
        let bar = s.query("menus.bar", &json!({})).unwrap()["menus"].clone();
        let rows: Vec<Value> = bar.as_array().unwrap().iter().flat_map(|menu| menu["rows"].as_array().unwrap().clone()).collect();
        let mark = |rows: &[Value], key: &str| rows.iter().find(|row| row[key] == "path.editBackground").unwrap().get("checked").cloned();
        [mark(switches.as_array().unwrap(), "id"), mark(&rows, "command")]
    };
    assert_eq!(marks(&mut s), [Some(json!(true)), Some(json!(true))]);
    s.set_host_steps(|_, _| false);
    assert_eq!(marks(&mut s), [None, None]);
}

/// The functions of the commands that use the engine's own tab strip directly, by file.
const ON_THE_STRIP: &[(&str, &[&str])] = &[
    // Leaves it out in a window.
    ("availability.rs", &["switch_state"]),
    // `open_strings` and `store_strings` ask `Session::shown_tab` first; `open_tabs` is theirs and that of `url.show`.
    ("display_strings.rs", &["open_strings", "open_tabs", "store_strings"]),
    // Commands that a window runs itself: `hint.tt.selectInstructions`, `preview.*`, the tab commands and `url.show`.
    ("hint_view.rs", &["select_instructions"]),
    ("tab_previews.rs", &["change"]),
    (
        "tabs.rs",
        &[
            "current_tab",
            "edit_background",
            "edit_glyphs",
            "edited_item",
            "list",
            "new_tab",
            "reopen",
            "select_layer",
            "select_master",
            "showing",
            "strip_change",
        ],
    ),
    // Goes on from `Session::shown_tab`.
    ("text.rs", &["tab"]),
    ("url.rs", &["listed_tab", "show"]),
];

/// A command asks `Session::shown_tab` for the tab that shows, which knows of windows. One that reaches the engine's strip in
/// another way would work on tabs that a window does not show: the functions that do are the ones above.
#[test]
fn commands_reach_the_tab_strip_through_shown_tab() {
    const DIRECT: &[&str] =
        &["showing_tab()", "edit_tabs()", "DEFAULT_TAB", "text_tabs()", "change_tabs(", "add_tab(", "open_tabs(", "current_tab(", "<DocTabs>"];
    fn read(dir: &Path, root: &Path, found: &mut BTreeSet<(String, String)>) {
        for path in std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                read(&path, root, found);
            } else if path.extension().is_some_and(|x| x == "rs") {
                let file = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                let mut function = String::new();
                for line in std::fs::read_to_string(&path).unwrap().lines().map(str::trim_start) {
                    if line.starts_with("//") || line.starts_with("use ") {
                        continue;
                    }
                    let declared = line.split_once("fn ").filter(|(before, _)| before.is_empty() || before.ends_with(' '));
                    if let Some((_, name)) = declared {
                        function = name.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    }
                    if DIRECT.iter().any(|word| line.contains(word)) {
                        found.insert((file.clone(), function.clone()));
                    }
                }
            }
        }
    }
    let mut found = BTreeSet::new();
    for part in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()).unwrap().map(|entry| entry.unwrap().path()) {
        let root = part.join("src/cmd");
        if part.file_name().is_some_and(|name| name.to_string_lossy().starts_with("engine")) && root.is_dir() {
            read(&root, &root, &mut found);
        }
    }
    let named = |(file, functions): &(&str, &[&str])| functions.iter().map(|f| (file.to_string(), f.to_string())).collect::<Vec<_>>();
    let listed: BTreeSet<(String, String)> = ON_THE_STRIP.iter().flat_map(named).collect();
    assert_eq!(found, listed, "left: what the source has; ask Session::shown_tab instead");
}
