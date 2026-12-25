//! What a command does in the old window leads the line one draws in, at once and that line alone.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::macros::Macro;
use glyphcraft_engine::prelude::SessionTextExt;
use serde_json::{Value, json};

use crate::places::frame::arrange::Beside;
use crate::places::testing::{go, masters, optical};
use crate::testing::TestApp;

/// Edit with n at Light 18 and at Bold 6, and h at Light 18; the first line is in use.
fn window() -> TestApp {
    let line = |text: &str, at: [f64; 2]| json!({"text": text, "size": 30.0, "weight": {"name": "", "at": at, "axes": true}});
    let texts = json!({"texts": [line("no", [100.0, 18.0]), line("n", [900.0, 6.0]), line("h", [100.0, 18.0])]});
    let mut s = optical();
    s.execute("font.record.note", &json!({"name": "edit.texts", "value": texts})).unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    s.set_host_steps(crate::shell::commands::runs_itself);
    t.app.session = s;
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false}));
    t.frames(6);
    t
}

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
}

fn stands(t: &TestApp, second: bool) -> (Vec<f64>, String) {
    let places = t.app.places.as_ref().unwrap();
    (places.view_of(second).unwrap().weight().unwrap().location.clone(), places.glyph_of(second).to_string())
}

/// The letter and the master of the old window.
fn canvas(t: &TestApp) -> (Option<String>, Option<String>) {
    (t.app.view.glyph.clone(), t.app.view.layers.master.clone())
}

/// The letter after `name` in the font.
fn after(t: &TestApp, name: &str) -> String {
    let font = t.app.session.font().unwrap();
    let at = font.glyphs.position(name).unwrap();
    font.glyphs[at + 1].name.clone()
}

#[test]
fn a_master_or_a_letter_a_command_goes_to_is_gone_to_before_the_next_pass() {
    let mut t = window();
    let at = |glyph: &str, place: [f64; 2]| (place.to_vec(), glyph.to_string());
    assert_eq!(stands(&t, false), at("n", [100.0, 18.0]));
    let ids = masters(&t.app.session);
    run(&mut t, "view.selectMaster", json!({"master": ids[4]}));
    assert_eq!(stands(&t, false), at("n", [100.0, 72.0]), "no pass was needed");
    t.frames(6);
    assert_eq!((stands(&t, false), canvas(&t)), (at("n", [100.0, 72.0]), (Some("n".into()), Some(ids[4].clone()))));
    run(&mut t, "view.selectMaster", json!({"master": ids[0]}));
    run(&mut t, "editView.nextGlyph", json!({}));
    let (place, next) = stands(&t, false);
    assert!(place == [100.0, 18.0] && next != "n", "{next}");
    t.frames(6);
    assert_eq!((stands(&t, false), canvas(&t)), ((place, next.clone()), (Some(next), Some(ids[0].clone()))));
}

/// A batch and a macro run in the engine alone: with a step the window runs itself they are refused as a whole, wherever that
/// step stands and before the first one runs, and it runs by itself.
#[test]
fn a_run_with_a_step_of_the_window_changes_nothing() {
    let mut t = window();
    let id = masters(&t.app.session)[4].clone();
    let step = |command: &str, params: Value| json!({"command": command, "params": params});
    let adds = |name: &str| step("glyph.newGlyph", json!({"name": name}));
    let master = step("view.selectMaster", json!({"master": id}));
    let goes = json!([adds("m.alt"), master]);
    let run_macro = |given: Value| step("script.run", json!({"macro": given}));
    let macros = [
        ("Goes", json!({"steps": goes})),
        ("Outer", json!({"steps": [adds("o.alt"), run_macro(json!("Goes"))]})),
        ("Named", json!({"args": {"which": {"type": "string"}}, "steps": [run_macro(json!({"$arg": "which"}))]})),
        ("Round", json!({"steps": [adds("r.alt"), run_macro(json!("Back"))]})),
        ("Back", json!({"steps": [run_macro(json!("Round"))]})),
        ("RoundGoes", json!({"steps": [run_macro(json!("RoundGoes")), master]})),
    ];
    for (name, m) in macros {
        t.app.session.extensions_mut().put_macro(format!("{name}.fcmacro"), Macro::from_value(&m).unwrap());
    }
    let state = |t: &mut TestApp| {
        let text = t.ok("engine.execute", json!({"command": "editView.getText"}));
        let doc = t.app.session.active().unwrap();
        let kept = (doc.revision, doc.history.undo.len(), t.app.session.text_tabs(), t.app.session.edit_tabs().map(|tabs| format!("{tabs:?}")));
        (stands(t, false), canvas(t), text, kept)
    };
    let before = state(&mut t);

    let window = "a window command: send it by itself";
    let set_text = |params: Value| step("editView.setText", params);
    let given_params = |params: Value| {
        let m = json!({"args": {"p": {}}, "steps": [step("editView.setText", json!({"$arg": "p"}))]});
        step("script.run", json!({"macro": m, "args": {"p": params}}))
    };
    for (last, said) in [
        (master.clone(), "step 1 runs `view.selectMaster`"),
        (step("view.setZoom", json!({"zoom": 2})), "step 1 runs `view.setZoom`"),
        (step("command.batch", json!({"steps": goes})), "in step 1, step 1 runs `view.selectMaster`"),
        (run_macro(json!({"steps": goes})), "step 2 runs `view.selectMaster`"),
        (run_macro(json!({"steps": [step("view.setZoom", json!({"zoom": 2}))]})), "step 1 runs `view.setZoom`"),
        (run_macro(json!("Goes")), "step 2 runs `view.selectMaster`"),
        (run_macro(json!("Outer")), "in step 2, step 2 runs `view.selectMaster`"),
        (step("script.run", json!({"macro": "Named", "args": {"which": "Goes"}})), "in step 1, step 2 runs `view.selectMaster`"),
        (run_macro(json!("RoundGoes")), "step 2 runs `view.selectMaster`"),
        (step("script.runActionSet", json!({"set": goes})), "step 2 runs `view.selectMaster`"),
        (step("script.runActionSet", json!({"set": "Goes"})), "step 2 runs `view.selectMaster`"),
        (step("script.runText", json!({"text": "glyph.newGlyph name=m.alt\n\nview.selectMaster master=0"})), "line 3 runs `view.selectMaster`"),
        (step("script.runText", json!({"text": "glyph.newGlyph name=m.alt\nview.zoomIn"})), "line 2 runs `view.zoomIn`"),
        (set_text(json!({"glyphs": ["h", "h"]})), "step 1 runs `editView.setText`"),
        (set_text(json!({"glyphs": ["h", "h"], "tab": null})), "step 1 runs `editView.setText`"),
        (run_macro(json!({"steps": [set_text(json!({"glyphs": ["h", "h"]}))]})), "step 1 runs `editView.setText`"),
        (set_text(json!({"glyphs": ["h", "h"], "tab": "window:1"})), "step 1 runs `editView.setText`"),
        (step("editView.pasteText", json!({"text": "h", "tab": "window:1"})), "step 1 runs `editView.pasteText`"),
        (
            step("font.addVariation", json!({"axis": "wght", "location": 950, "commands": [adds("v.alt"), master]})),
            "`commands[1]` runs `view.selectMaster`",
        ),
        (given_params(json!({"glyphs": ["h", "h"]})), "step 1 runs `editView.setText`"),
        (run_macro(json!({"steps": [adds("m.alt"), step("view.selectMaster", json!({"$step": 1}))]})), "step 2 runs `view.selectMaster`"),
        (run_macro(json!({"args": {"p": {}}, "steps": [step("view.setZoom", json!({"$arg": "p"}))]})), "step 1 runs `view.setZoom`"),
        (run_macro(json!({"steps": [set_text(json!({"glyphs": ["h"], "tab": "window:0"}))]})), "step 1 runs `editView.setText`"),
    ] {
        let batch = json!({"steps": [adds("n.alt"), last]});
        let alone = last["command"].as_str().is_some_and(|id| id.starts_with("script.") || id == "font.addVariation").then(|| last.clone());
        for run in alone.into_iter().chain([step("command.batch", batch)]) {
            let why = t.error("engine.execute", run.clone());
            assert!(why.contains(said) && why.contains(window), "{run}: {why}");
            t.frames(3);
            assert_eq!(state(&mut t), before, "{run}");
        }
    }
    // What else stops a run is said as ever, and undoes what ran.
    for (last, said) in [(run_macro(json!("Round")), "runs itself"), (run_macro(json!("Nowhere")), "there is no macro named")] {
        let why = t.error("engine.execute", step("command.batch", json!({"steps": [adds("n.alt"), last]})));
        assert!(why.contains(said) && !why.contains(window), "{why}");
        t.frames(3);
        assert_eq!(state(&mut t), before, "{said}");
    }

    // The text of a tab that is named is the engine's: what shows stays. A switch is the engine's too.
    let named = set_text(json!({"glyphs": ["h", "h"], "tab": "notes"}));
    let switch = step("view.showNodes", json!({"on": false}));
    run(
        &mut t,
        "command.batch",
        json!({"steps": [named, switch, run_macro(json!({"steps": [named]})), given_params(json!({"glyphs": ["h"], "tab": "notes"}))]}),
    );
    t.frames(3);
    let after = state(&mut t);
    assert_eq!((&after.0, &after.1, &after.2), (&before.0, &before.1, &before.2));
    assert_eq!(after.3.2, ["notes"]);

    run(&mut t, "view.selectMaster", json!({"master": id}));
    assert_eq!(stands(&t, false).0, [100.0, 72.0]);
    // A session without a window has only the engine to follow.
    for (command, params) in [("command.batch", json!({"steps": goes})), ("script.run", json!({"macro": {"steps": goes}}))] {
        optical().execute(command, &params).unwrap();
    }
}

/// The text of the tab that shows has an id for one command alone: what is typed there is no step of a recorded macro, which runs
/// its others.
#[test]
fn a_macro_recorded_while_typing_has_the_other_steps() {
    let mut t = window();
    run(&mut t, "script.recordMacro", json!({"action": "start"}));
    let reply = t.ok("engine.execute", json!({"command": "editView.setText", "params": {"glyphs": ["h", "h"]}}));
    run(&mut t, "glyph.setColorLabel", json!({"glyphs": ["h"], "color": 1}));
    let recorded = t.ok("engine.execute", json!({"command": "script.recordMacro", "params": {"action": "stop"}}));
    assert_eq!((&recorded["steps"], &recorded["leftOut"]), (&json!(1), &json!(1)), "{recorded}");
    assert!(recorded["message"].as_str().is_some_and(|said| said.contains("tab in the window")), "{recorded}");
    assert_eq!(recorded["macro"]["steps"][0]["command"], "glyph.setColorLabel");
    let typed = t.app.session.journal().iter().find(|(id, _)| id == "editView.setText").unwrap();
    assert_eq!(typed.1, json!({"glyphs": ["h", "h"]}));
    run(&mut t, "script.run", json!({"macro": recorded["macro"]}));

    // The id that a reply gives is good for the tab that shows and for no other.
    let set = |tab: &Value| json!({"command": "editView.setText", "params": {"glyphs": ["n"], "tab": tab}});
    assert_eq!(t.ok("engine.execute", set(&reply["tab"]))["items"], json!(["n"]));
    assert!(t.error("engine.execute", set(&json!("window:9999"))).contains("not the tab that shows"));
    let paste = json!({"command": "editView.pasteText", "params": {"text": "h", "tab": reply["tab"]}});
    assert_eq!(t.ok("engine.execute", paste)["tab"], reply["tab"]);
    let press = json!({"command": "editView.pointer", "params": {"events": [], "tab": reply["tab"]}});
    assert!(t.error("engine.execute", press).contains("does not reach"));
    assert!(t.app.session.text_tabs().is_empty());
}

/// What isn't a going somewhere leads nobody: a letter that is taken out, another font in front, a command that changes the font.
#[test]
fn what_goes_nowhere_leads_no_line() {
    let mut t = window();
    let ids = masters(&t.app.session);
    run(&mut t, "path.addRectangle", json!({"glyph": "h", "layer": ids[3], "x": 0, "y": 600, "width": 50, "height": 50}));
    t.frames(4);
    assert_eq!(stands(&t, false), (vec![100.0, 18.0], "n".to_string()));
    let other = glyphcraft_model::Font::clone(optical().font().unwrap());
    t.app.session.add_document(other, None).unwrap();
    t.frames(6);
    run(&mut t, "view.selectMaster", json!({"master": ids[4]}));
    t.frames(4);
    run(&mut t, "document.activate", json!({"index": 0}));
    t.frames(6);
    assert_eq!(stands(&t, false), (vec![100.0, 18.0], "n".to_string()), "the first font");
    run(&mut t, "glyph.removeGlyph", json!({"glyphs": ["n"], "metricsKeys": "keep"}));
    t.frames(6);
    assert_eq!(stands(&t, false).0, [100.0, 18.0]);
}

/// Of two that show Edit the one used last goes along.
#[test]
fn of_two_edits_the_one_in_use_goes_along() {
    for used in [false, true] {
        let mut t = window();
        go(&mut t, json!({"place": "edit", "second": true, "glyph": "n", "fit": false, "axes": {"wght": 900, "opsz": 6}}));
        t.app.places.as_mut().unwrap().on_second = used;
        t.frames(6);
        let ids = masters(&t.app.session);
        let mut stood = [vec![100.0, 18.0], vec![900.0, 6.0]];
        assert_eq!([false, true].map(|second| stands(&t, second).0), stood, "used: {used}");
        run(&mut t, "view.selectMaster", json!({"master": ids[4]}));
        t.frames(6);
        stood[usize::from(used)] = vec![100.0, 72.0];
        assert_eq!([false, true].map(|second| stands(&t, second).0), stood, "used: {used}");
    }
}

/// Marks beside Edit has the keys and another letter: a command that goes on from that letter leads Edit, which stays at its place.
#[test]
fn a_command_that_begins_at_the_letter_beside_leads_edit() {
    let mut t = window();
    t.app.places.as_mut().unwrap().beside(Some(("marks", Beside::Right)));
    t.app.places.as_mut().unwrap().link(false);
    t.app.places.as_mut().unwrap().on_second = true;
    t.frames(4);
    let mut places = t.app.places.take().unwrap();
    places.with(&mut t.app, true, |_, cx| cx.hold("h")).unwrap();
    t.app.places = Some(places);
    t.frames(4);
    assert_eq!((stands(&t, false).1.as_str(), stands(&t, true).1.as_str()), ("n", "h"));
    let next = after(&t, "h");
    t.app.fire(CommandRef::new("editView.nextGlyph"));
    t.frames(6);
    assert_eq!(stands(&t, false), (vec![100.0, 18.0], next));
}

/// Edit went to another letter and no pass came since: a command goes on from the letter one is at, not from the one before.
#[test]
fn a_command_right_after_a_step_goes_on_from_there() {
    let mut t = window();
    let mut places = t.app.places.take().unwrap();
    places.with(&mut t.app, false, |_, cx| cx.hold("h")).unwrap();
    t.app.places = Some(places);
    assert_eq!((stands(&t, false).1.as_str(), canvas(&t).0.as_deref()), ("h", Some("n")));
    let next = after(&t, "h");
    run(&mut t, "editView.nextGlyph", json!({}));
    t.frames(6);
    assert_eq!((stands(&t, false).1, canvas(&t).0), (next.clone(), Some(next)));
}
