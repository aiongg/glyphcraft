//! `commands.availability`: the menu bar's greyed-out rows as a query.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn session() -> Session {
    let mut s = Session::new();
    s.add_document(Font::new("Avail"), None).unwrap();
    s
}

fn entry(s: &mut Session, params: Value, id: &str) -> Value {
    let out = s.query("commands.availability", &params).unwrap();
    out["commands"].as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap_or_else(|| panic!("{id} is listed"))
}

#[test]
fn nothing_chosen_disables_every_command_that_takes_targets_with_the_firing_reason() {
    let mut s = session();
    let out = s.query("commands.availability", &json!({})).unwrap();
    let mut checked = 0;
    for c in out["commands"].as_array().unwrap() {
        let spec = glyphcraft_engine::find_command(c["id"].as_str().unwrap()).unwrap();
        assert!(!spec.menu.is_empty(), "only rows of the menu bar are listed: {c}");
        let exempt = [
            "edit.copy",
            "edit.cut",
            "edit.paste",
            "edit.pasteSpecial",
            "edit.selectAll",
            "glyph.addComponent",
            "glyph.addComponentAllMasters",
            "cornerComponent.add",
            "capComponent.add",
            "segmentComponent.add",
            "brush.add",
        ];
        if !spec.targets.is_empty() && !exempt.contains(&spec.id) && (spec.enabled)(&s).is_ok() {
            assert_eq!(c["enabled"], false, "{c}");
            assert_eq!(c["reason"], format!("{}: select a glyph first", spec.label));
            checked += 1;
        }
    }
    assert!(checked > 20, "{checked} commands with targets checked");
}

#[test]
fn a_chosen_glyph_enables_remove_overlap_and_nodes_wait_for_a_selection() {
    let mut s = session();
    let on_a = |extra: Value| {
        let mut targets = json!({"glyphs": ["A"]});
        targets.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json!({"ids": ["path.removeOverlap", "path.spacePoints"], "targets": targets})
    };
    let e = entry(&mut s, on_a(json!({})), "path.removeOverlap");
    assert_eq!(e, json!({"id": "path.removeOverlap", "enabled": true}));
    let e = entry(&mut s, on_a(json!({})), "path.spacePoints");
    assert_eq!(e, json!({"id": "path.spacePoints", "enabled": false, "reason": "select nodes first"}));
    let e = entry(&mut s, on_a(json!({"points": [[0, 0], [0, 2]]})), "path.spacePoints");
    assert_eq!(e["enabled"], true, "{e}");

    let mut font_view = on_a(json!({}));
    font_view["view"] = json!("fontView");
    assert_eq!(entry(&mut s, font_view.clone(), "path.removeOverlap")["enabled"], true);
    assert_eq!(entry(&mut s, font_view, "path.spacePoints")["reason"], "edit a glyph and select nodes first");
}

#[test]
fn the_engine_reason_comes_first_and_matches_commands_list() {
    let mut s = Session::new();
    let out = s.query("commands.availability", &json!({"ids": ["path.removeOverlap"], "targets": {"glyphs": []}})).unwrap();
    let listed = s.query("commands.list", &json!({"pattern": "path.removeOverlap"})).unwrap();
    let want = listed["commands"][0]["disabled_reason"].clone();
    assert_eq!(want, "no document open");
    assert_eq!(out["commands"][0]["reason"], want);
    let refusal = s.execute("path.removeOverlap", &json!({"glyphs": ["A"]})).unwrap_err().to_string();
    assert!(refusal.contains("no document open"), "{refusal}");
}

#[test]
fn bad_parameters_are_refused() {
    let mut s = session();
    assert!(s.query("commands.availability", &json!({"ids": ["no.such"]})).is_err());
    assert!(s.query("commands.availability", &json!({"view": "sideways"})).is_err());
    assert!(s.query("commands.availability", &json!({"targets": {"glyphs": ["nope"]}})).is_err());
    assert!(s.query("commands.availability", &json!({"targets": {"nodes": [1]}})).is_err());
}

#[test]
fn clipboard_rows_and_dialog_commands_are_never_disabled_for_targets() {
    let mut s = session();
    let params = json!({"ids": ["edit.paste", "path.spacePoints"], "dialogs": ["path.spacePoints"], "textMode": true});
    for id in ["edit.paste", "path.spacePoints"] {
        assert_eq!(entry(&mut s, params.clone(), id)["enabled"], true, "{id}");
    }
}

#[test]
fn the_switches_are_listed_and_power_nudge_carries_its_setting() {
    let mut s = session();
    let out = s.query("commands.availability", &json!({"ids": ["path.togglePowerNudge"]})).unwrap();
    let switch = |out: &Value, id: &str| out["switches"].as_array().unwrap().iter().find(|w| w["id"] == id).cloned().unwrap();
    assert_eq!(switch(&out, "view.showNodes"), json!({"id": "view.showNodes", "checked": true}));
    assert_eq!(switch(&out, "window.palette"), json!({"id": "window.palette"}), "a panel's state is the window's");
    assert_eq!(switch(&out, "path.togglePowerNudge")["checked"], false);
    s.execute("path.togglePowerNudge", &json!({})).unwrap();
    let out = s.query("commands.availability", &json!({"ids": ["path.togglePowerNudge"]})).unwrap();
    assert_eq!(switch(&out, "path.togglePowerNudge")["checked"], true);
}
