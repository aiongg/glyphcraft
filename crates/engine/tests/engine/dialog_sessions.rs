//! Dialogs the engine keeps open (H11.dlg.3): `dialog.open`, `dialog.set`, `dialog.tab`, `dialog.confirm` and
//! `dialog.cancel`, and what may happen to a document while one is open.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::dialog::reachable_commands;
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use glyphcraft_engine::model::{Font, Shape};
use glyphcraft_engine::{Session, work};
use glyphcraft_testkit::{rect, snapshot};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value) -> String {
    match s.execute(id, &p) {
        Ok(v) => panic!("{id} {p} ran: {v}"),
        Err(e) => e.to_string(),
    }
}

/// `A` holds a rectangle 400 units wide and 700 high.
fn drawn() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(100.0, 0.0, 500.0, 700.0)}));
    s
}

fn font(s: &Session) -> Arc<Font> {
    Arc::clone(&s.active().unwrap().font)
}

fn undo_steps(s: &Session) -> usize {
    s.active().unwrap().history.undo.len()
}

/// The width and height of `A`'s first path; `None` when it has none.
fn size(s: &Session) -> Option<(f64, f64)> {
    let font = s.font().unwrap();
    let Some(Shape::Path(p)) = font.glyph("A").unwrap().layers[0].shapes.first() else { return None };
    let span = |of: fn(&(f64, f64)) -> f64| {
        let at: Vec<f64> = p.nodes.iter().map(|n| of(&(n.x, n.y))).collect();
        at.iter().copied().fold(f64::MIN, f64::max) - at.iter().copied().fold(f64::MAX, f64::min)
    };
    Some((span(|p| p.0), span(|p| p.1)))
}

/// Opens Transformations on `A` → the session's number.
fn transformations(s: &mut Session) -> u64 {
    run(s, "dialog.open", json!({"dialog": "dialog.transformations", "glyphs": ["A"]}))["session"].as_u64().unwrap()
}

fn set(s: &mut Session, session: u64, key: &str, value: Value) -> Value {
    run(s, "dialog.set", json!({"session": session, "key": key, "value": value}))
}

#[test]
fn a_value_previews_and_cancel_gives_the_very_font_back() {
    let mut s = drawn();
    let (before, steps, journal) = (font(&s), undo_steps(&s), s.journal().len());
    let open = run(&mut s, "dialog.open", json!({"dialog": "dialog.transformations", "glyphs": ["A"]}));
    assert_eq!((&open["id"], &open["mode"], &open["errors"]), (&json!("dialog.transformations"), &json!("preview"), &json!([])), "{open}");
    assert_eq!(open["values"]["scaleX"], json!(100.0));
    let session = open["session"].as_u64().unwrap();

    let half = set(&mut s, session, "scaleX", json!("50"));
    assert_eq!(half["errors"], json!([]), "{half}");
    assert_eq!(half["preview"]["glyphs"], json!(["A"]), "{half}");
    assert_eq!(half["values"]["scaleY"], json!(50.0), "the closed lock brings the other scale along");
    assert_eq!(size(&s), Some((200.0, 350.0)));
    assert_eq!(undo_steps(&s), steps, "a preview is no undo step");
    let state = s.inspect();
    assert_eq!((&state["dialog"]["session"], &state["dialog"]["title"]), (&json!(session), &json!("Transformations")), "{state}");

    assert_eq!(run(&mut s, "dialog.cancel", json!({"session": session})), json!({"cancelled": true}));
    assert!(Arc::ptr_eq(&before, &font(&s)));
    assert_eq!((undo_steps(&s), s.journal().len()), (steps, journal));
    assert!(s.inspect()["dialog"].is_null() && s.interaction().is_none());
    assert!(refused(&mut s, "dialog.set", json!({"session": session, "key": "slant", "value": 5})).contains("no dialog"));
}

#[test]
fn every_preview_starts_from_the_opening_font_and_confirm_is_one_undo_step() {
    let mut s = drawn();
    let steps = undo_steps(&s);
    let session = transformations(&mut s);
    set(&mut s, session, "scaleX", json!(50));
    set(&mut s, session, "scaleX", json!(200));
    assert_eq!(size(&s), Some((800.0, 1400.0)));
    let done = run(&mut s, "dialog.confirm", json!({"session": session}));
    assert_eq!((&done["confirmed"], &done["changed"], &done["command"]), (&json!(true), &json!(true), &json!("path.transformations")), "{done}");
    assert_eq!(done["params"]["scale"], json!({"x": 200.0, "y": 200.0}));
    assert!(done.get("next").is_none(), "{done}");
    assert_eq!(size(&s), Some((800.0, 1400.0)));
    assert_eq!(undo_steps(&s), steps + 1);
    assert_eq!(s.active().unwrap().history.undo.last().unwrap().label.as_ref(), "Transformations");
    assert_eq!(s.journal().last().unwrap().0, "path.transformations");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(size(&s), Some((400.0, 700.0)));
}

#[test]
fn values_that_do_not_fit_preview_nothing_and_keep_the_dialog_open() {
    let mut s = drawn();
    let session = transformations(&mut s);
    set(&mut s, session, "scaleX", json!(50));

    // Not a number, and no such field: the values stay, and so does the preview.
    for (key, value) in [("scaleX", json!("wide")), ("nothing", json!(1))] {
        let r = set(&mut s, session, key, value);
        assert_eq!((&r["errors"][0]["key"], r.get("preview")), (&json!(key), None), "{r}");
        assert_eq!(r["values"]["scaleX"], json!(50.0));
        assert_eq!(size(&s), Some((200.0, 350.0)));
    }
    // A scale of 0 % is a number, and the dialog refuses it: OK has nothing to keep until it is changed.
    let zero = set(&mut s, session, "scaleX", json!(0));
    assert!(zero["errors"].as_array().unwrap().iter().any(|e| e["key"] == "scaleX") && zero.get("preview").is_none(), "{zero}");
    assert_eq!(size(&s), Some((200.0, 350.0)), "the last good preview stays");
    let steps = undo_steps(&s);
    assert!(refused(&mut s, "dialog.confirm", json!({"session": session})).contains("scale"));
    assert_eq!((undo_steps(&s), s.inspect()["dialog"]["session"].as_u64()), (steps, Some(session)));
    assert!(refused(&mut s, "dialog.confirm", json!({"session": session, "button": "third"})).contains("button"));

    set(&mut s, session, "scaleX", json!(150));
    run(&mut s, "dialog.confirm", json!({"session": session}));
    assert_eq!(size(&s), Some((600.0, 1050.0)));
}

#[test]
fn a_command_that_fails_is_an_error_of_the_dialog() {
    let mut s = drawn();
    let before = font(&s);
    let open = run(&mut s, "dialog.open", json!({"dialog": "dialog.transformations", "params": {"glyphs": ["nope"]}}));
    assert_eq!(open["errors"][0]["key"], Value::Null, "{open}");
    let session = open["session"].as_u64().unwrap();
    assert!(refused(&mut s, "dialog.confirm", json!({"session": session})).contains("nope"));
    run(&mut s, "dialog.cancel", json!({"session": session}));
    assert!(Arc::ptr_eq(&before, &font(&s)));

    // With nothing to act on it does not open at all.
    let state = snapshot(&s);
    assert!(refused(&mut s, "dialog.open", json!({"dialog": "dialog.transformations"})).contains("select a glyph"));
    assert!(refused(&mut s, "dialog.open", json!({"dialog": "dialog.none"})).contains("dialog.none"));
    assert_eq!(snapshot(&s), state);
}

#[test]
fn an_open_dialog_keeps_out_a_second_one_and_every_other_edit() {
    let mut s = drawn();
    let before = font(&s);
    let session = transformations(&mut s);
    set(&mut s, session, "scaleX", json!(50));
    let shown = snapshot(&s);
    for (id, p) in [
        ("dialog.open", json!({"dialog": "dialog.transformations", "glyphs": ["B"]})),
        ("dialog.open", json!({"dialog": "dialog.addGlyphs"})),
        ("glyph.newGlyph", json!({"name": "other"})),
        ("edit.undo", json!({})),
        ("file.close", json!({"discard": true})),
        ("dialog.cancel", json!({"session": session + 1})),
    ] {
        refused(&mut s, id, p);
        assert_eq!(snapshot(&s), shown, "{id}");
    }
    assert!(s.begin("Drag").is_err());
    assert!(s.preview("glyph.newGlyph", &json!({"name": "other"})).is_err());
    assert!(s.commit().is_err());
    assert_eq!(snapshot(&s), shown);

    // What a host does for a client that went away.
    s.cancel().unwrap();
    assert!(Arc::ptr_eq(&before, &font(&s)));
    assert!(s.inspect()["dialog"].is_null());
    assert!(s.cancel().is_err(), "nothing is left to cancel");
    transformations(&mut s);
}

#[test]
fn the_dialog_commands_are_no_steps_of_another_command() {
    let mut s = drawn();
    let state = snapshot(&s);
    let open = json!({"dialog": "dialog.transformations", "glyphs": ["A"]});
    refused(&mut s, "command.batch", json!({"steps": [{"command": "dialog.open", "params": open}]}));
    assert_eq!(snapshot(&s), state);
    s.begin("Drag").unwrap();
    assert!(s.preview("dialog.open", &open).is_err());
    assert!(refused(&mut s, "dialog.open", open).contains("interaction"), "a drag keeps a dialog out");
    s.cancel().unwrap();
    assert_eq!(undo_steps(&s), 1);
}

#[test]
fn a_run_on_ok_dialog_opens_the_question_its_result_asks() {
    let mut s = drawn();
    let add = |s: &mut Session| {
        let open = run(s, "dialog.open", json!({"dialog": "dialog.addGlyphs"}));
        assert_eq!((&open["mode"], open.get("preview")), (&json!("runOnOk"), None), "{open}");
        let session = open["session"].as_u64().unwrap();
        set(s, session, "text", json!("A zz.one"));
        assert!(s.font().unwrap().glyph("zz.one").is_none(), "nothing runs before OK");
        run(s, "dialog.confirm", json!({"session": session}))
    };
    let before = font(&s);
    let asked = add(&mut s);
    assert_eq!(asked["result"]["existing"], json!(["A"]), "{asked}");
    let next = &asked["next"];
    assert_eq!((&next["id"], &next["third"]["id"]), (&json!("dialog.addGlyphsExisting"), &json!("replace")), "{asked}");
    assert!(s.font().unwrap().glyph("zz.one").is_some(), "Keep Existing previews");
    run(&mut s, "dialog.cancel", json!({"session": next["session"]}));
    assert!(Arc::ptr_eq(&before, &font(&s)));

    // The third button answers the question its own way, and that is what is kept.
    let next = add(&mut s)["next"]["session"].clone();
    let steps = undo_steps(&s);
    let replaced = run(&mut s, "dialog.confirm", json!({"session": next, "button": "replace"}));
    assert_eq!(replaced["params"]["onExisting"], "replace", "{replaced}");
    assert_eq!((size(&s), undo_steps(&s)), (None, steps + 1), "`A` is a new empty glyph");

    // Opened by one who says what becomes of names the font has, it asks nothing.
    let mut s = drawn();
    let before = size(&s);
    let open = run(&mut s, "dialog.open", json!({"dialog": "dialog.addGlyphs", "params": {"onExisting": "keep"}}));
    let session = open["session"].as_u64().unwrap();
    set(&mut s, session, "text", json!("A zz.one"));
    let kept = run(&mut s, "dialog.confirm", json!({"session": session}));
    assert!(kept["next"].is_null(), "{kept}");
    assert_eq!((&kept["result"]["added"], size(&s)), (&json!(["zz.one"]), before), "{kept}");
}

#[test]
fn a_dialog_ends_with_its_document_and_never_acts_on_another() {
    let mut s = drawn();
    run(&mut s, "file.new", json!({"familyName": "Second"}));
    let open = |s: &mut Session| run(s, "dialog.open", json!({"dialog": "dialog.addGlyphs"}))["session"].as_u64().unwrap();
    let session = open(&mut s);
    set(&mut s, session, "text", json!("zz.one"));

    // Another document is active: neither OK nor a value reaches it, and the dialog can wait or go.
    run(&mut s, "document.activate", json!({"index": 0}));
    let first = font(&s);
    assert!(refused(&mut s, "dialog.confirm", json!({"session": session})).contains("active"));
    assert!(refused(&mut s, "dialog.set", json!({"session": session, "key": "text", "value": "zz.two"})).contains("active"));
    assert!(Arc::ptr_eq(&first, &font(&s)));
    run(&mut s, "document.activate", json!({"index": 1}));

    // Its document closes: the dialog is gone, and the first document is as it was.
    run(&mut s, "file.close", json!({"discard": true}));
    assert!(s.inspect()["dialog"].is_null());
    assert!(refused(&mut s, "dialog.confirm", json!({"session": session})).contains("closed"));
    assert!(Arc::ptr_eq(&first, &font(&s)));
    let again = open(&mut s);
    assert!(again > session, "a number is never used twice");

    // One left by a closed document does not cancel a drag that began since.
    run(&mut s, "file.new", json!({}));
    run(&mut s, "dialog.cancel", json!({"session": again}));
    let left = open(&mut s);
    run(&mut s, "file.close", json!({"discard": true}));
    s.begin("Drag").unwrap();
    run(&mut s, "dialog.cancel", json!({"session": left}));
    assert_eq!(s.interaction(), Some("Drag"));
}

#[test]
fn a_tab_keeps_its_values_and_hands_on_the_shared_ones() {
    let mut s = drawn();
    let open = run(&mut s, "dialog.open", json!({"command": "file.export", "tab": "ufo"}));
    let session = open["session"].as_u64().unwrap();
    assert_eq!((&open["id"], &open["tabs"]["active"]), (&json!("dialog.exportUfo"), &json!(2)), "{open}");
    set(&mut s, session, "destination", json!("/tmp/glyphcraft-out"));
    set(&mut s, session, "productionNames", json!(true));

    let metrics = run(&mut s, "dialog.tab", json!({"session": session, "index": 3}));
    assert_eq!((&metrics["session"], &metrics["id"]), (&json!(session), &json!("dialog.exportMetrics")), "{metrics}");
    assert_eq!(metrics["values"]["destination"], "/tmp/glyphcraft-out");
    set(&mut s, session, "destination", json!("/tmp/glyphcraft-other"));
    assert!(refused(&mut s, "dialog.tab", json!({"session": session, "index": "nope"})).contains("nope"));
    assert_eq!(s.inspect()["dialog"]["id"], "dialog.exportMetrics");

    let back = run(&mut s, "dialog.tab", json!({"session": session, "index": "ufo"}));
    assert_eq!((&back["values"]["productionNames"], &back["values"]["destination"]), (&json!(true), &json!("/tmp/glyphcraft-out")), "{back}");
    run(&mut s, "dialog.cancel", json!({"session": session}));

    let plain = transformations(&mut s);
    assert!(refused(&mut s, "dialog.tab", json!({"session": plain, "index": 0})).contains("no tabs"));
}

#[test]
fn a_filter_dialog_opens_with_its_last_values() {
    let mut s = drawn();
    let open = json!({"dialog": "dialog.filterRoundCorners", "glyphs": ["A"]});
    let first = run(&mut s, "dialog.open", open.clone());
    let radius = first["values"]["radius"].as_f64().unwrap() + 7.0;
    set(&mut s, first["session"].as_u64().unwrap(), "radius", json!(radius));
    run(&mut s, "dialog.cancel", json!({"session": first["session"]}));
    let cancelled = run(&mut s, "dialog.open", open.clone());
    assert_eq!(cancelled["values"]["radius"], first["values"]["radius"], "only OK keeps the values");
    set(&mut s, cancelled["session"].as_u64().unwrap(), "radius", json!(radius));
    run(&mut s, "dialog.confirm", json!({"session": cancelled["session"]}));

    let again = run(&mut s, "dialog.open", open.clone());
    assert_eq!(again["values"]["radius"], json!(radius));
    run(&mut s, "dialog.cancel", json!({"session": again["session"]}));
    let mut given = open;
    given["params"] = json!({"radius": 3});
    assert_eq!(run(&mut s, "dialog.open", given)["values"]["radius"], json!(3.0), "a value given wins");
}

#[test]
fn several_target_sets_are_one_undo_step() {
    let mut s = drawn();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 300.0, 300.0)}));
    let steps = undo_steps(&s);
    let open = json!({"dialog": "dialog.transformations", "params": {"glyph": "A"}, "also": [{"glyph": "B"}]});
    let session = run(&mut s, "dialog.open", open)["session"].as_u64().unwrap();
    let shown = set(&mut s, session, "scaleX", json!(50));
    assert_eq!(shown["preview"]["glyphs"], json!(["A", "B"]), "{shown}");
    run(&mut s, "dialog.confirm", json!({"session": session}));
    assert_eq!(undo_steps(&s), steps + 1);
}

#[test]
fn a_dialog_with_a_plan_runs_what_the_plan_says() {
    let mut s = drawn();
    let pairs = json!({"pairs": [{"left": "A", "right": "B", "value": -10}, {"left": "A", "right": "C", "value": -60}]});
    run(&mut s, "kerning.pastePairs", pairs);
    let session = run(&mut s, "dialog.open", json!({"dialog": "dialog.removeKerningPairs"}))["session"].as_u64().unwrap();
    assert!(refused(&mut s, "dialog.confirm", json!({"session": session})).contains("smallerThan"));
    set(&mut s, session, "smallerThan", json!(20));
    let done = run(&mut s, "dialog.confirm", json!({"session": session}));
    assert_eq!(done["command"], "kerning.removePairsByRule");
    assert_eq!(done["result"]["removed"].as_array().map(Vec::len), Some(1), "{done}");
}

#[test]
fn ok_needs_a_folder_and_stays_inside_the_write_root() {
    let base = std::env::temp_dir().join(format!("glyphcraft-dialog-session-{}", std::process::id()));
    let (inside, outside) = (base.join("in"), base.join("out"));
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let roots = AutomationRoots::new(Some(&inside), Some(&inside)).unwrap();
    let mut s = drawn();
    confine(roots.as_ref(), || {
        let session = run(&mut s, "dialog.open", json!({"dialog": "dialog.exportUfo"}))["session"].as_u64().unwrap();
        assert!(refused(&mut s, "dialog.confirm", json!({"session": session})).contains("destination"));
        set(&mut s, session, "destination", json!(outside.to_str().unwrap()));
        let e = refused(&mut s, "dialog.confirm", json!({"session": session}));
        assert!(e.contains("outside"), "{e}");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing was written");
        // The dialog is still open, and a folder inside does it.
        set(&mut s, session, "destination", json!(inside.to_str().unwrap()));
        run(&mut s, "dialog.confirm", json!({"session": session}));
    });
    assert!(std::fs::read_dir(&inside).unwrap().count() > 0);
    std::fs::remove_dir_all(&base).unwrap();
}

/// The values of a dialog can name the person's files: a confined request neither sees nor runs one of theirs, nor one of
/// its own once the person worked on it. It may close it.
#[test]
fn a_dialog_the_person_worked_on_is_not_a_confined_requests() {
    let folder = glyphcraft_testkit::temp_dir("dialog-of-the-person");
    let roots = AutomationRoots::new(Some(&folder), Some(&folder)).unwrap();
    let open = json!({"dialog": "dialog.exportUfo"});
    let mut s = drawn();
    for asked in [false, true] {
        let session =
            if asked { confine(roots.as_ref(), || run(&mut s, "dialog.open", open.clone())) } else { run(&mut s, "dialog.open", open.clone()) };
        let session = session["session"].as_u64().unwrap();
        set(&mut s, session, "destination", json!("/home/person/secret-folder"));
        confine(roots.as_ref(), || {
            let value = json!({"session": session, "key": "destination", "value": folder});
            for (id, params) in
                [("dialog.set", value), ("dialog.tab", json!({"session": session, "index": 0})), ("dialog.confirm", json!({"session": session}))]
            {
                let e = refused(&mut s, id, params);
                assert!(e.contains("the person's") && !e.contains("secret-folder"), "{id}: {e}");
            }
            run(&mut s, "dialog.cancel", json!({"session": session}));
        });
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_cancelled_request_leaves_no_dialog_behind() {
    let mut s = drawn();
    let before = snapshot(&s);
    let token = work::Token::new();
    token.cancel();
    let open = json!({"dialog": "dialog.transformations", "glyphs": ["A"]});
    assert!(work::with(Arc::clone(&token), None, || s.execute("dialog.open", &open)).is_err());
    assert_eq!(snapshot(&s), before);
    let session = transformations(&mut s);
    set(&mut s, session, "scaleX", json!(50));
    let change = json!({"session": session, "key": "scaleX", "value": 200});
    assert!(work::with(token, None, || s.execute("dialog.set", &change)).is_err());
    assert_eq!(size(&s), Some((200.0, 350.0)));
    let done = run(&mut s, "dialog.confirm", json!({"session": session}));
    assert_eq!(done["params"]["scale"]["x"], json!(50.0), "the value that was cancelled is not kept: {done}");
}

#[test]
fn a_host_can_ask_what_a_dialog_may_run() {
    let of = |params: Value| {
        let mut ids = reachable_commands(&params);
        ids.sort_unstable();
        ids
    };
    assert_eq!(of(json!({"dialog": "dialog.transformations"})), ["path.transformations"]);
    let tabs = ["file.exportMetrics", "file.exportStatic", "file.exportUfo", "file.exportVariable"];
    assert_eq!(of(json!({"command": "file.export"})), tabs);
    assert_eq!(of(json!({"dialog": "dialog.exportUfo"})), tabs, "a tab can switch to its siblings");
    assert_eq!(of(json!({"dialog": "dialog.autoKern"})), ["kerning.autoKern", "kerning.batchPlan"]);
    assert_eq!(of(json!({"dialog": "dialog.colorPalettes"})), ["command.batch"]);
    assert!(of(json!({"dialog": "dialog.none"})).is_empty() && of(json!({})).is_empty() && of(Value::Null).is_empty());
}
