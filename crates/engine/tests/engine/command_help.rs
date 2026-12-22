//! The help text of commands: `spec/help.toml`, `commands.help`, the listings that carry it and More Info's panels.

use glyphcraft_engine::window_commands::{self, WINDOW_COMMANDS};
use glyphcraft_engine::{Session, command_specs, help};
use serde_json::{Value, json};

#[test]
fn every_help_text_is_of_a_command() {
    assert!(help::ids().next().is_some(), "spec/help.toml does not parse");
    let unknown: Vec<&str> = help::ids().filter(|id| !command_specs().iter().any(|c| c.id == *id) && window_commands::find(id).is_none()).collect();
    assert!(unknown.is_empty(), "{unknown:?}");
}

#[test]
fn every_command_but_a_query_outside_the_menus_has_help() {
    let engine = command_specs().iter().filter(|c| !c.menu.is_empty() || c.journal).map(|c| c.id);
    let window = WINDOW_COMMANDS.iter().filter(|c| !c.menu.is_empty() || !c.query).map(|c| c.id);
    let missing: Vec<&str> = engine.chain(window).filter(|id| help::text(id).is_none()).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn commands_help_describes_engine_and_window_commands() {
    let mut s = Session::with_document();
    let undo = s.query("commands.help", &json!({"id": "edit.undo"})).unwrap();
    assert_eq!(undo["label"], "Undo");
    assert_eq!(undo["help"], json!(help::text("edit.undo")));
    assert_eq!(undo["shortcut"], "Cmd+Z");
    assert_eq!(undo["menu"], json!(["Edit"]));
    assert_eq!(undo["enabled"], false);
    assert!(undo["reason"].as_str().is_some_and(|r| !r.is_empty()));
    assert!(undo.get("host").is_none());

    let zoom = s.query("commands.help", &json!({"id": "view.zoomIn"})).unwrap();
    assert_eq!(zoom["host"], true);
    assert_eq!(zoom["enabled"], true);
    assert_eq!(zoom["help"], json!(help::text("view.zoomIn")));

    // A query that is in no menu has no text.
    assert_eq!(s.query("commands.help", &json!({"id": "commands.help"})).unwrap()["help"], Value::Null);
    assert!(s.query("commands.help", &json!({"id": "no.such"})).is_err());
    assert!(s.query("commands.help", &json!({})).is_err());
}

#[test]
fn listings_and_menus_carry_the_help() {
    let mut s = Session::with_document();
    let text = json!(help::text("path.removeOverlap"));
    let listed = s.query("commands.list", &json!({"pattern": "path.removeOverlap", "detail": true})).unwrap();
    assert_eq!(listed["commands"][0]["help"], text);
    let plain = s.query("commands.list", &json!({"pattern": "path.removeOverlap"})).unwrap();
    assert!(plain["commands"][0].get("help").is_none());
    let window = s.query("commands.list", &json!({"pattern": "view.zoomIn", "detail": true, "host": true})).unwrap();
    assert_eq!(window["commands"][0]["help"], json!(help::text("view.zoomIn")));

    let found = s.execute("commands.search", &json!({"text": "remove overlap"})).unwrap();
    assert_eq!(found["results"][0]["help"], text);

    let bar = s.query("menus.bar", &json!({"window": true})).unwrap();
    let rows: Vec<&Value> = bar["menus"].as_array().unwrap().iter().flat_map(|m| m["rows"].as_array().unwrap()).collect();
    let row = |id: &str| rows.iter().find(|r| r["command"] == id).copied().unwrap();
    assert_eq!(row("path.removeOverlap")["tooltip"], text);
    assert_eq!(row("view.zoomIn")["tooltip"], json!(help::text("view.zoomIn")));
}

#[test]
fn more_info_puts_the_panel_of_the_selection_first() {
    let mut s = Session::with_document();
    let mut panels = |params: Value| s.query("selection.morePanels", &params).unwrap()["panels"].clone();
    assert_eq!(panels(json!({})), json!(["fontInfo.font", "fontView.inspector", "selectionInfo"]));
    assert_eq!(panels(json!({"front": "editView", "selection": {"anchors": ["top"]}})), json!(["palette.anchorContext", "infoBox", "selectionInfo"]));
    assert_eq!(
        panels(json!({"front": "editView", "selection": {"components": [0], "points": [[0, 0]], "anchors": []}})),
        json!(["infoBox", "palette.fitCurve", "palette.smartComponent", "selectionInfo"])
    );
    assert_eq!(panels(json!({"front": "editView", "tool": "trueTypeInstructor"})), json!(["hinting.tt", "infoBox", "selectionInfo"]));
    assert_eq!(panels(json!({"front": "text"})), json!(["infoBox", "selectionInfo"]));

    for bad in [json!({"front": "side"}), json!({"tool": "brush"}), json!({"selection": {"nodes": []}}), json!({"selection": {"points": 1}})] {
        assert!(s.query("selection.morePanels", &bad).is_err(), "{bad}");
    }
}

#[test]
fn more_info_names_only_listed_panels() {
    let listed: toml::Value = toml::from_str(include_str!("../../../../spec/panels.toml")).unwrap();
    let ids: Vec<&str> = listed["panel"].as_array().unwrap().iter().filter_map(|p| p["id"].as_str()).collect();
    let mut s = Session::with_document();
    let all = json!({"points": [0], "guides": [0], "anchors": [0], "components": [0]});
    for params in
        [json!({}), json!({"front": "editView", "selection": all, "tool": "measurement"}), json!({"front": "editView", "tool": "trueTypeInstructor"})]
    {
        let out = s.query("selection.morePanels", &params).unwrap();
        for id in out["panels"].as_array().unwrap() {
            assert!(ids.contains(&id.as_str().unwrap()), "{id}");
        }
    }
}
