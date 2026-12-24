//! `commands.resolveTargets`: what a fired command acts on, from what is in front and selected.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use serde_json::{Value, json};

fn session() -> Session {
    let mut s = Session::new();
    s.add_document(Font::new("Targets"), None).unwrap();
    s
}

fn resolve(s: &mut Session, params: Value) -> Value {
    s.query("commands.resolveTargets", &params).unwrap()
}

fn first_master(s: &Session) -> String {
    s.font().unwrap().masters[0].id.clone()
}

#[test]
fn font_view_selection_fills_glyphs_in_the_current_master() {
    let mut s = session();
    let master = first_master(&s);
    let out = resolve(&mut s, json!({"command": "path.removeOverlap", "front": "fontView", "glyphs": ["A", {"glyph": "B"}, "C", "nope"]}));
    assert_eq!(out, json!({"run": {"command": "path.removeOverlap", "params": {"glyphs": ["A", "B", "C"], "layer": master}}}));
}

#[test]
fn text_selection_on_two_layers_becomes_a_batch_with_a_step_per_layer() {
    let mut s = session();
    s.execute("font.master.add", &json!({"name": "Bold"})).unwrap();
    let (regular, bold) = {
        let font = s.font().unwrap();
        (font.masters[0].id.clone(), font.masters[1].id.clone())
    };
    let bold_layer = s.font().unwrap().glyph("B").unwrap().layer(&bold).unwrap().id.clone();
    let out = resolve(
        &mut s,
        json!({
            "command": "path.removeOverlap",
            "front": "text",
            "editedGlyph": "A",
            "glyphs": [{"glyph": "A", "layer": regular}, {"glyph": "B", "layer": bold_layer}, {"glyph": "A", "layer": regular}],
        }),
    );
    let steps = out["batch"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "{out}");
    assert_eq!(steps[0], json!({"command": "path.removeOverlap", "params": {"glyphs": ["A"], "layer": regular}}));
    assert_eq!(steps[1], json!({"command": "path.removeOverlap", "params": {"glyphs": ["B"], "layer": bold_layer}}));
    assert_eq!(out["batch"]["label"], "Remove Overlap");
    assert_eq!(out["run"]["command"], "command.batch");
    assert_eq!(out["run"]["params"]["steps"], out["batch"]["steps"]);
}

#[test]
fn nothing_chosen_refuses_with_the_window_text() {
    let mut s = session();
    let out = resolve(&mut s, json!({"command": "path.removeOverlap", "front": "fontView"}));
    assert_eq!(out, json!({"refused": "Remove Overlap: select a glyph first"}));
    let out = resolve(&mut s, json!({"command": "path.removeOverlap", "front": "editView", "editedGlyph": "missing"}));
    assert_eq!(out, json!({"refused": "Remove Overlap: select a glyph first"}));
}

#[test]
fn a_command_on_one_glyphs_nodes_refuses_in_font_view() {
    let mut s = session();
    let out = resolve(&mut s, json!({"command": "path.spacePoints", "front": "fontView", "glyphs": ["A"]}));
    assert_eq!(out, json!({"refused": "Space Points Evenly: edit a glyph and select nodes first"}));
}

#[test]
fn a_command_without_glyph_targets_or_fired_with_params_passes_through() {
    let mut s = session();
    let out = resolve(&mut s, json!({"command": "font.master.add", "params": {"name": "Bold"}, "front": "fontView"}));
    assert_eq!(out, json!({"run": {"command": "font.master.add", "params": {"name": "Bold"}}}));
    let out = resolve(&mut s, json!({"command": "font.master.add", "front": "editView"}));
    assert_eq!(out, json!({"run": {"command": "font.master.add", "params": {}}}));
    let given = json!({"glyphs": ["Z"]});
    let out = resolve(&mut s, json!({"command": "path.removeOverlap", "params": given, "front": "fontView", "glyphs": ["A"]}));
    assert_eq!(out["run"]["params"], given);
}

#[test]
fn add_component_runs_once_per_selected_glyph() {
    let mut s = session();
    let out = resolve(&mut s, json!({"command": "glyph.addComponent", "params": {"component": "acute"}, "front": "fontView", "glyphs": ["A", "B"]}));
    let steps = out["batch"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "{out}");
    assert_eq!(steps[0]["params"]["glyph"], "A");
    assert_eq!(steps[1]["params"]["glyph"], "B");
    assert_eq!(steps[1]["params"]["component"], "acute");
}

#[test]
fn the_edit_view_gives_the_edited_glyph_and_its_selected_nodes() {
    let mut s = session();
    s.execute("path.addPath", &json!({"glyph": "A", "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}]})).unwrap();
    let out = resolve(
        &mut s,
        json!({"command": "path.spacePoints", "front": "editView", "editedGlyph": "A", "selection": {"points": [[0, 0], [0, 1], [0, 2]]}}),
    );
    let params = &out["run"]["params"];
    assert_eq!(params["glyph"], "A", "{out}");
    assert_eq!(params["points"], json!([[0, 0], [0, 1], [0, 2]]));
}

#[test]
fn a_macro_takes_what_is_chosen_and_a_filter_refuses_without_a_glyph() {
    let mut s = session();
    let out = resolve(&mut s, json!({"command": "script.run", "params": {"macro": "m"}, "front": "fontView", "glyphs": ["A", "B"]}));
    assert_eq!(out["run"]["params"], json!({"macro": "m", "chosen": {"front": "fontView", "glyphs": ["A", "B"]}}));
    let out = resolve(&mut s, json!({"command": "script.run", "params": {"macro": "m"}, "front": "fontView"}));
    assert_eq!(out["run"]["params"], json!({"macro": "m", "chosen": {"front": "fontView"}}));
    let given = json!({"macro": "m", "glyphs": ["C"]});
    let out = resolve(&mut s, json!({"command": "script.run", "params": given, "front": "fontView", "glyphs": ["A"]}));
    assert_eq!(out["run"]["params"], given, "a run that names its letters keeps them");
    let out = resolve(&mut s, json!({"command": "plugin.runFilter", "params": {"id": "f"}, "front": "fontView"}));
    assert!(out["refused"].as_str().unwrap().ends_with(": select a glyph first"), "{out}");
}

#[test]
fn bad_input_is_an_error_not_a_crash() {
    let mut s = session();
    assert!(s.query("commands.resolveTargets", &json!({"command": "no.such", "front": "fontView"})).is_err());
    assert!(s.query("commands.resolveTargets", &json!({"command": "path.removeOverlap", "front": "sideways"})).is_err());
    assert!(s.query("commands.resolveTargets", &json!({"command": "path.removeOverlap", "front": "text", "glyphs": [3]})).is_err());
}
