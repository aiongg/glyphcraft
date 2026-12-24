//! Edit View's on/off switches in the session (P12.surfaces.15): the commands that flip them, the queries that follow
//! them, their events, and what they leave alone (the document, undo, a failed batch, a running drag).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::view_state::{SWITCH_COMMANDS, ViewSwitches};
use glyphcraft_engine::{Session, find_command};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

fn options(s: &mut Session) -> Value {
    s.query("view.getDisplayOptions", &json!({})).unwrap()
}

fn checked(s: &mut Session, command: &str) -> Value {
    let bar = s.query("menus.bar", &json!({})).unwrap();
    let rows = bar["menus"].as_array().unwrap().iter().flat_map(|m| m["rows"].as_array().unwrap().clone());
    rows.into_iter().find(|r| r["command"] == command).unwrap_or_else(|| panic!("{command} has a row"))["checked"].clone()
}

/// Two crossing rectangles on `A`, with a cubic curve beside them: extra nodes, node marks and curve aids to show.
fn drawn() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 100, "y": 0, "width": 200, "height": 300}));
    run(&mut s, "path.addRectangle", json!({"glyph": "A", "x": 200, "y": 100, "width": 300, "height": 50}));
    let curve = json!([
        {"x": 0, "y": 400}, {"x": 40, "y": 400, "type": "offcurve"}, {"x": 90, "y": 450, "type": "offcurve"}, {"x": 90, "y": 500, "type": "curve"},
    ]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "closed": false, "nodes": curve}));
    s
}

/// Every switch command flips its switch and sets it; the report, the menu row and the availability list agree.
#[test]
fn every_switch_command_flips_its_switch() {
    let mut s = Session::new();
    for (command, key) in SWITCH_COMMANDS {
        let spec = find_command(command).unwrap_or_else(|| panic!("{command} is an engine command"));
        let was = ViewSwitches::default().get(key).unwrap();
        run(&mut s, command, json!({}));
        assert_eq!(s.view_switches().get(key), Some(!was), "{command} flips {key}");
        if *key != "indexes" {
            assert_eq!(options(&mut s)[key], !was, "{key}");
            assert_eq!(run(&mut s, command, json!({"on": was})), run(&mut s, command, json!({"on": was})), "`on` sets, not flips");
        } else {
            run(&mut s, command, json!({}));
        }
        if !spec.menu.is_empty() {
            assert_eq!(checked(&mut s, command), was, "{command}");
        }
    }
    assert_eq!(*s.view_switches(), ViewSwitches::default());
    assert!(s.execute("view.showNodes", &json!({"on": "yes"})).is_err());
}

#[test]
fn show_nodes_and_in_foreground_are_one_switch() {
    let mut s = Session::new();
    run(&mut s, "view.showNodesInForeground", json!({}));
    assert_eq!(checked(&mut s, "view.showNodesInForeground"), json!(false), "the one menu row of the switch");
    assert_eq!(options(&mut s)["nodesInBackground"], false);
    let list = s.query("commands.availability", &json!({"ids": []})).unwrap();
    let row = list["switches"].as_array().unwrap().iter().find(|r| r["id"] == "view.showNodes").unwrap().clone();
    assert_eq!(row["checked"], false);
}

#[test]
fn a_flip_changes_no_document_and_undo_leaves_it() {
    let mut s = drawn();
    let font = Arc::clone(&s.doc().unwrap().font);
    let (steps, revision) = (s.doc().unwrap().history.undo.len(), s.doc().unwrap().revision);
    run(&mut s, "view.lockOutline", json!({}));
    run(&mut s, "view.showMetricsBeam", json!({"y": 120}));
    let doc = s.doc().unwrap();
    assert!(Arc::ptr_eq(&doc.font, &font));
    assert_eq!((doc.history.undo.len(), doc.revision), (steps, revision));
    run(&mut s, "edit.undo", json!({}));
    let now = options(&mut s);
    assert_eq!((&now["lockOutline"], &now["metricsBeam"], &now["metricsBeamY"]), (&json!(true), &json!(true), &json!(120.0)));
}

#[test]
fn a_failed_batch_puts_the_switches_back() {
    let mut s = drawn();
    let steps = json!([
        {"command": "view.showNodes", "params": {"on": false}},
        {"command": "view.showMetricsBeam", "params": {"y": 120}},
        {"command": "path.addRectangle", "params": {"glyph": "nowhere", "x": 0, "y": 0, "width": 1, "height": 1}},
    ]);
    assert!(s.execute("command.batch", &json!({"steps": steps})).is_err());
    let now = options(&mut s);
    assert_eq!((&now["nodes"], &now["metricsBeam"], &now["metricsBeamY"]), (&json!(true), &json!(false), &Value::Null));
}

/// A drag goes on while a switch is flipped, and a switch command cannot be its preview.
#[test]
fn switches_flip_during_an_interaction() {
    let mut s = drawn();
    s.begin("Move").unwrap();
    s.preview("path.addRectangle", &json!({"glyph": "A", "x": 0, "y": 0, "width": 10, "height": 10})).unwrap();
    run(&mut s, "view.showNodes", json!({}));
    assert!(s.execute("path.addRectangle", &json!({"glyph": "A", "x": 0, "y": 0, "width": 10, "height": 10})).is_err());
    assert!(s.preview("view.showNodes", &json!({})).is_err());
    assert_eq!(s.interaction(), Some("Move"));
    assert!(s.commit().unwrap());
    assert!(!s.view_switches().nodes);
}

#[test]
fn a_flip_is_a_session_event_with_the_changed_switches() {
    let mut s = Session::with_document();
    let last = s.events(0).last;
    run(&mut s, "view.showGuides", json!({}));
    run(&mut s, "view.showGuides", json!({"on": false}));
    run(&mut s, "view.showIndexes", json!({"points": true}));
    assert!(s.set_view_switch("hints", true) && !s.set_view_switch("nope", true));
    let events: Vec<Value> = s.events(last).events.into_iter().filter(|e| e["kind"] == "session").collect();
    let switches: Vec<&Value> = events.iter().map(|e| &e["switches"]).collect();
    let indexes = json!({"points": true, "segments": false, "contours": false, "components": false, "anchors": false});
    assert_eq!(switches, [&json!({"guides": false}), &json!({"indexes": indexes}), &json!({"hints": true})], "a flip to the same state is none");
    assert!(events.iter().all(|e| e["area"] == "view"));
}

#[test]
fn layer_display_follows_the_switches_unless_told() {
    let mut s = drawn();
    let show = |s: &mut Session, params: Value| {
        let mut p = json!({"glyph": "A"});
        p.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        s.query("layer.display", &p).unwrap()
    };
    let empty = |v: &Value| v.as_array().unwrap().is_empty();
    let new = show(&mut s, json!({}));
    assert!(new["nodeMarks"].is_object() && !empty(&new["lines"]) && empty(&new["extraNodes"]), "{new}");
    assert!(show(&mut s, json!({"side": "background"}))["nodeMarks"].is_null(), "In Background is off");

    run(&mut s, "view.showNodes", json!({"on": false}));
    run(&mut s, "view.showNodesInBackground", json!({"on": true}));
    run(&mut s, "view.showExtraNodes", json!({"on": true}));
    run(&mut s, "view.showMetrics", json!({"on": false}));
    let flipped = show(&mut s, json!({}));
    assert!(flipped["nodeMarks"].is_null() && empty(&flipped["lines"]) && empty(&flipped["zones"]) && !empty(&flipped["extraNodes"]), "{flipped}");
    assert_eq!(flipped["ascender"], new["ascender"]);
    assert!(show(&mut s, json!({"side": "background"}))["nodeMarks"].is_object());
    let told = show(&mut s, json!({"nodeMarks": true, "metrics": true, "extraNodes": false}));
    assert!(told["nodeMarks"].is_object() && told["lines"] == new["lines"] && empty(&told["extraNodes"]), "{told}");
}

/// Fill Preview fills the edited glyph under the Text, Hand and Zoom tools, so components lose their light fill there.
#[test]
fn fill_preview_counts_under_the_tools_that_fill() {
    let mut s = Session::with_document();
    let fills = |s: &mut Session, tool: &str| s.query("layer.display", &json!({"glyph": "A", "tool": tool})).unwrap()["fillComponents"].clone();
    assert_eq!((fills(&mut s, "hand"), fills(&mut s, "select")), (json!(false), json!(true)));
    run(&mut s, "view.fillPreview", json!({}));
    assert_eq!(fills(&mut s, "hand"), true);
    assert!(s.query("layer.display", &json!({"glyph": "A", "tool": "spoon"})).is_err());
}

#[test]
fn display_aids_default_to_those_switched_on() {
    let mut s = drawn();
    let kinds = |s: &mut Session, params: Value| -> Vec<String> {
        let reply = s.query("layer.displayAids", &params).unwrap();
        let mut kinds: Vec<String> = reply["aids"].as_array().unwrap().iter().map(|a| a["kind"].as_str().unwrap().to_string()).collect();
        kinds.sort();
        kinds.dedup();
        kinds
    };
    assert!(kinds(&mut s, json!({"glyph": "A"})).is_empty());
    run(&mut s, "view.showTunniLines", json!({}));
    run(&mut s, "view.showCurveLength", json!({}));
    run(&mut s, "view.showIndexes", json!({"contours": true}));
    assert_eq!(kinds(&mut s, json!({"glyph": "A"})), ["index", "length", "tunni"]);
    assert_eq!(kinds(&mut s, json!({"glyph": "A", "aids": ["tension"]})), ["tension"], "named aids stand alone");

    run(&mut s, "view.showCurvature", json!({}));
    assert!(kinds(&mut s, json!({"glyph": "A"})).contains(&"comb".to_string()));

    let beam = |s: &mut Session| {
        let reply = s.query("layer.displayAids", &json!({"glyph": "A", "aids": ["beam"]})).unwrap();
        reply["aids"][0]["y"].as_f64().unwrap()
    };
    let half_x_height = {
        let font = s.font().unwrap();
        font.metric(&font.masters[0], "x-height").unwrap().pos / 2.0
    };
    assert_eq!(beam(&mut s), half_x_height);
    run(&mut s, "view.showMetricsBeam", json!({"y": 77}));
    assert_eq!(beam(&mut s), 77.0);
}

/// The beam's height is its document's: another document has its own, and a height needs a document.
#[test]
fn the_beam_height_belongs_to_the_document() {
    let mut s = Session::new();
    assert!(s.execute("view.showMetricsBeam", &json!({"y": 50})).is_err());
    assert!(!s.view_switches().metrics_beam, "a refused command changes nothing");
    let mut s = Session::with_document();
    assert_eq!(run(&mut s, "view.showMetricsBeam", json!({"y": 50})), json!({"on": true, "y": 50.0}));
    assert_eq!(run(&mut s, "view.showMetricsBeam", json!({"y": 60, "on": false})), json!({"on": false, "y": 60.0}));
    run(&mut s, "file.new", json!({}));
    assert_eq!(options(&mut s)["metricsBeamY"], Value::Null);
    assert!(s.execute("view.showMetricsBeam", &json!({"y": 1e9})).is_err());
}
