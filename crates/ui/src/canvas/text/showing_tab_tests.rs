//! The engine's commands on the tab that shows, sent in a window without naming one.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_engine::prelude::SessionTextExt;
use glyphcraft_textlayout::Text;
use glyphcraft_window::tabs::TabAct;
use serde_json::{Value, json};

use super::commands::{NOT_HERE, ON_LIVE_TAB, on_live_tab};
use crate::places::testing::{masters, optical};
use crate::shell::getters::COMPLETED;
use crate::testing::TestApp;

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
}

/// A command, parameters that name no tab, and whether its reply is about the tab that shows: n, h and o in the master of
/// the given id.
type Sent = (&'static str, Value, fn(&Value, &str) -> bool);

/// Every engine command that works on the tab that shows when its parameters name none gets the window's own by itself, or is
/// refused with the reason; as a step it is refused before anything runs, and so is a query that the window completes. The
/// commands are those whose entry says so: the engine gives no other the tab that shows (`Session::shown_tab`). A new one
/// fails here until it is in `ON_LIVE_TAB` or `NOT_HERE`, and in this table.
#[test]
fn a_command_that_names_no_tab_gets_the_one_that_shows_or_is_refused() {
    let tab: fn(&Value, &str) -> bool = |r, _| r["tab"].as_str().is_some_and(|tab| tab.starts_with("window:"));
    let table: &[Sent] = &[
        ("editView.insertText", json!({"glyphs": ["h"]}), tab),
        ("editView.setText", json!({"glyphs": ["o", "h"]}), tab),
        ("editView.getText", json!({}), |r, _| r["items"] == json!(["n", "h", "o"])),
        ("editView.setCursor", json!({"index": 2}), tab),
        ("editView.moveCursor", json!({"by": "item"}), tab),
        ("editView.delete", json!({}), tab),
        ("edit.addPlaceholder", json!({}), tab),
        ("editView.previousGlyph", json!({}), tab),
        ("editView.nextGlyph", json!({}), tab),
        ("editView.previousVisibleGlyph", json!({"listed": ["n", "h", "o"]}), tab),
        ("editView.nextVisibleGlyph", json!({"listed": ["n", "h", "o"]}), tab),
        ("editView.setWritingDirection", json!({"direction": "rtl"}), tab),
        ("kerning.setMode", json!({"mode": "none"}), tab),
        ("editView.copyText", json!({}), tab),
        ("editView.pasteText", json!({"text": "ho"}), tab),
        ("editView.setFeature", json!({"tag": "smcp"}), |r, _| r["features"]["active"] == json!(["smcp"])),
        ("editView.clearTabFeatures", json!({}), |r, _| r["features"]["active"] == json!([])),
        ("editView.setTabLocalizedForms", json!({"on": true, "script": "latn"}), |r, _| r["features"]["script"] == "latn"),
        ("editView.featureList", json!({}), tab),
        ("editView.showPairInTab", json!({"left": "h", "right": "o"}), tab),
        ("editView.setSampleText", json!({"text": "oh"}), tab),
        ("editView.stepSampleText", json!({}), tab),
        ("editView.layout", json!({}), |r, master| r["master"] == master && r["items"].as_array().is_some_and(|items| items.len() == 3)),
        ("editView.hit", json!({"x": 100_000, "y": 0}), |r, _| r["index"] == 3),
        ("editView.kerningContext", json!({}), tab),
        ("preview.editViewLine", json!({}), |r, master| r["line"]["master"] == master && r["line"]["glyphs"] == json!(["n", "h", "o"])),
        ("preview.line", json!({}), |r, _| r["items"].as_array().is_some_and(|items| items.len() == 3)),
        ("preview.render", json!({}), |r, master| r["master"] == master && r["glyphs"] == json!(["n", "h", "o"])),
        ("editView.pointer", json!({"events": [{"kind": "down", "x": 0, "y": 0}]}), tab),
        ("editView.key", json!({"key": "Right"}), tab),
        ("editView.openDisplayStrings", json!({}), tab),
        ("editView.storeDisplayStrings", json!({}), tab),
    ];
    let mut known: Vec<&str> = glyphcraft_engine::command_specs().iter().filter(|c| c.showing_tab.is_some()).map(|c| c.id).collect();
    let mut sides: Vec<&str> = ON_LIVE_TAB.iter().map(|(id, _)| *id).chain(NOT_HERE.iter().map(|(id, _)| *id)).collect();
    let mut sent: Vec<&str> = table.iter().map(|(id, ..)| *id).collect();
    for ids in [&mut known, &mut sides, &mut sent] {
        ids.sort_unstable();
    }
    assert_eq!(sides, known, "ON_LIVE_TAB and NOT_HERE together, each command once");
    assert_eq!(sent, known, "the table of this test");

    let mut t = TestApp::with(optical());
    let master = masters(&t.app.session)[4].clone();
    run(&mut t, "view.selectMaster", json!({"master": master}));
    run(&mut t, "editView.setText", json!({"glyphs": ["n", "h", "o"]}));
    run(&mut t, "editView.setCursor", json!({"index": 1}));
    let (set, text, glyph) = (t.app.view.text.clone(), Text::clone(&t.app.view.tab().text), t.app.view.tab().glyph.clone().unwrap());
    let restore = |t: &mut TestApp| {
        t.app.view.text = set.clone();
        t.app.tab(TabAct::Text { text: text.clone(), goes: false });
        t.app.tab(TabAct::Glyph(glyph.clone()));
    };
    let strings = t.app.session.font().unwrap().display_strings.clone();

    let steps = table.iter().map(|(id, params, _)| (*id, params.clone()));
    for (id, params) in steps.chain(COMPLETED.iter().map(|(id, _)| (*id, json!({})))) {
        let step = json!({"command": id, "params": params});
        let added = json!({"command": "glyph.newGlyph", "params": {"name": "n.alt"}});
        let inner = json!({"command": "script.run", "params": {"macro": {"steps": [step]}}});
        for (last, place) in [(&step, "step 1 runs"), (&inner, "in step 1, step 1 runs")] {
            let why = t.error("engine.execute", json!({"command": "command.batch", "params": {"steps": [added, last]}}));
            assert!(why.contains(&format!("{place} `{id}`, a window command: send it by itself")), "{id}: {why}");
            assert!(t.app.session.font().unwrap().glyph("n.alt").is_none(), "{id}");
        }
    }

    for (id, params, right) in table {
        restore(&mut t);
        let sent = json!({"command": id, "params": params});
        if let Some((_, why)) = NOT_HERE.iter().find(|(other, _)| other == id) {
            assert!(t.error("engine.execute", sent).contains(why), "{id}");
        } else {
            let reply = t.ok("engine.execute", sent);
            assert!(right(&reply, &master), "{id}: {reply}");
            let (shown, set) = (&t.app.view.tab().text, &t.app.view.text);
            let query = !glyphcraft_engine::find_command(id).unwrap().journal;
            assert_eq!(on_live_tab(id).unwrap().is_empty(), query, "{id}: what it sets");
            if !query {
                assert_eq!(reply["cursor"], shown.cursor(), "{id}");
                assert_eq!((&reply["direction"], &reply["kerning"]), (&json!(set.direction.name()), &json!(set.kerning.name())), "{id}");
                let now = t.ok("engine.execute", json!({"command": "editView.getText"}));
                assert_eq!(now["items"], reply["items"], "{id}");
            } else {
                assert_eq!((shown.items(), shown.cursor()), (text.items(), text.cursor()), "{id}: a query");
            }
        }
        assert!(t.app.session.text_tabs().is_empty(), "{id}: the engine keeps no text");
        assert_eq!(t.app.session.font().unwrap().display_strings, strings, "{id}");
    }
    restore(&mut t);
    run(&mut t, "editView.setFeature", json!({"tag": "smcp"}));
    assert_eq!(t.app.view.text.features.active, ["smcp"]);
    run(&mut t, "editView.clearTabFeatures", json!({}));

    // What is left out of a preview is the window's: the letters and the master, whose widths tell it from the first.
    let line = |t: &mut TestApp, params: Value| t.ok("engine.execute", json!({"command": "preview.line", "params": params}))["items"].clone();
    let first = masters(&t.app.session)[0].clone();
    let named = |master: &str| json!({"glyphs": ["n", "h", "o"], "master": master, "direction": "ltr"});
    let shown = line(&mut t, json!({}));
    assert_eq!(shown, line(&mut t, named(&master)));
    assert_ne!(shown, line(&mut t, named(&first)));
    // Named, it is no step of the window.
    run(&mut t, "command.batch", json!({"steps": [{"command": "preview.line", "params": named(&first)}]}));
    let both_ways = json!({"command": "editView.setWritingDirection", "params": {"bidi": true}});
    assert!(t.error("engine.execute", both_ways).contains("lays each line out in one direction"));
}

/// H shows by itself and the tab's text, n h o, stands behind it. A command that fails changes nothing in the window, and one
/// that sets something else than the text leaves the text and H.
#[test]
fn a_command_on_the_tab_that_shows_changes_what_it_sets_and_nothing_when_it_fails() {
    let mut t = TestApp::with(optical());
    run(&mut t, "editView.setText", json!({"glyphs": ["n", "h", "o"]}));
    t.app.tab(TabAct::Glyph("H".into()));
    let before = Text::clone(&t.app.view.tab().text);
    let state = |t: &TestApp| {
        let (tab, set) = (t.app.view.tab(), &t.app.view.text);
        (Text::clone(&tab.text), set.direction, set.kerning, set.features.clone(), set.samples.clone(), tab.glyph.clone())
    };
    let kept = state(&t);
    for (id, params) in [
        ("editView.pasteText", json!({"text": "{\"format\": 1}"})),
        ("editView.insertText", json!({})),
        ("editView.setCursor", json!({"index": 9})),
        ("editView.setWritingDirection", json!({"direction": "up"})),
        ("kerning.setMode", json!({"mode": "no"})),
        ("editView.setFeature", json!({"tag": "too long"})),
        ("editView.setTabLocalizedForms", json!({"on": 1})),
        ("editView.showPairInTab", json!({"left": "no such", "right": "h"})),
        ("editView.setSampleText", json!({"index": 1_000_000})),
    ] {
        t.error("engine.execute", json!({"command": id, "params": params}));
        assert_eq!(state(&t), kept, "{id}");
    }

    run(&mut t, "editView.setFeature", json!({"tag": "smcp"}));
    run(&mut t, "editView.setTabLocalizedForms", json!({"on": true, "script": "latn"}));
    run(&mut t, "editView.setWritingDirection", json!({"direction": "rtl"}));
    run(&mut t, "kerning.setMode", json!({"mode": "none"}));
    let (now, features) = (&t.app.view.text, &t.app.view.text.features);
    assert_eq!((&*t.app.view.tab().text, t.app.view.tab().glyph.as_deref()), (&before, Some("H")));
    assert_eq!((features.active.join(" "), features.localized, features.script.as_deref()), ("smcp".into(), true, Some("latn")));
    assert_eq!((now.direction.name(), now.kerning.name()), ("rtl", "none"));

    // A text command goes on from what shows.
    run(&mut t, "editView.setCursor", json!({"index": 1}));
    let reply = t.ok("engine.execute", json!({"command": "editView.pasteText", "params": {"text": "n"}}));
    assert_eq!((&reply["items"], t.app.view.tab().text.len()), (&json!(["H", "n"]), 2));
}
