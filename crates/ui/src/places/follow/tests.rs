//! What follows a command: every kind of it, with everything that can come between the command and its reply.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Response, Ui};
use serde_json::json;

use super::*;
use crate::app::{GlyphCraftApp, Msg};
use crate::places::testing::{font, go, started, steps};
use crate::places::{Place, PlaceCx};
use crate::testing::TestApp;

/// What comes after the command: its name in this table, and the messages.
type Between = (&'static str, fn() -> Vec<Msg>);
/// What followed, each with the id of the font it came over.
type Heard = Rc<RefCell<Vec<(u64, Then, Made)>>>;

/// Keeps what follows.
struct Probe(Heard);

impl Place for Probe {
    fn middle(&mut self, _: &mut Ui, _: &Response, _: &mut PlaceCx<'_>) {}

    fn follow(&mut self, then: Then, made: &Made, _: &Value, cx: &mut PlaceCx<'_>) {
        self.0.borrow_mut().push((cx.view.doc.id, then, made.clone()));
    }
}

/// The window with a probe in the place of Masters, over a font with a mark. A second font is open behind it, with a master at
/// 700 that the first one lacks.
fn probed() -> (TestApp, Heard) {
    let mut t = started();
    t.app.session.execute("glyph.addGlyphs", &json!({"text": "acutecomb"})).unwrap();
    let mut other = font();
    other.execute("glyph.addGlyphs", &json!({"text": "acutecomb"})).unwrap();
    other
        .edit("another weight", |font| {
            let black = &mut Arc::make_mut(&mut font.masters)[1];
            (black.name, black.location) = ("Black".into(), font.axes.at([700.0]));
            Ok(())
        })
        .unwrap();
    t.app.session.add_document(other.font().unwrap().clone(), None).unwrap();
    t.app.session.execute("document.activate", &json!({"index": 0})).unwrap();
    t.frames(3);
    go(&mut t, json!({"place": "weights", "glyph": "n"}));
    let heard = Heard::default();
    t.app.places.as_mut().unwrap().first.made.insert("weights", Box::new(Probe(Rc::clone(&heard))));
    (t, heard)
}

/// Has the probe ask for `command` and `then`.
fn ask(t: &mut TestApp, command: &CommandRef, then: Then) {
    let mut places = t.app.places.take().unwrap();
    places.with(&mut t.app, false, |_, cx| cx.run_then("", command.clone(), then)).unwrap();
    t.app.places = Some(places);
}

fn message(command: &str, params: Value) -> Msg {
    GlyphCraftApp::route(CommandRef::with_params(command, params))
}

fn step(command: &str, params: Value) -> Value {
    json!({"command": command, "params": params})
}

/// What the font in front calls the thing that was made.
fn name(t: &mut TestApp, made: &Made) -> String {
    let font = t.app.session.font().unwrap().clone();
    match made {
        Made::Master(id) => font.master(id).unwrap().name.clone(),
        Made::Style(i) => font.instances[*i].name.clone(),
        Made::Axis(i) => font.axes[*i].tag.clone(),
        Made::Rule(id) => {
            let rules = t.app.session.execute("font.features.rules", &json!({"ids": [id]})).unwrap();
            format!("{} rule", rules["rules"].as_array().unwrap().len())
        }
        Made::Feature(i) => font.features.features[*i].name.clone(),
        Made::Glyph(name) => name.to_string(),
        Made::Glyphs(names) => names.join(" "),
    }
}

/// What can follow, the command it follows, parameters that command refuses, and what it makes.
fn wishes() -> Vec<(Then, &'static str, Value, Value, &'static str)> {
    let black = json!({"styleName": "Black", "weightClass": 900, "axes": {"wght": 850}});
    let thin = json!({"styleName": "Thin", "weightClass": 100, "axes": {"wght": 150}});
    let batch = |steps: Vec<Value>| json!({"label": "Add", "steps": steps});
    let add = |params: &Value| step("font.instance.add", params.clone());
    let nowhere = || step("font.instance.add", json!({"axes": {"nope": 1}}));
    let drawn = step("font.instance.toMaster", json!({"instance": {"name": "Black"}}));
    vec![
        // The lighter style goes before the one that is held.
        (Then::Hold(0), "command.batch", batch(vec![add(&black), add(&thin)]), batch(vec![add(&black), nowhere()]), "Black"),
        (Then::Style(1), "command.batch", batch(vec![add(&black), add(&thin)]), batch(vec![nowhere()]), "Thin"),
        (Then::Style(0), "font.instance.add", black.clone(), json!({"axes": {"nope": 1}}), "Black"),
        (Then::Master(1), "command.batch", batch(vec![add(&black), drawn.clone()]), batch(vec![drawn]), "Black"),
        (Then::Master(0), "font.instance.toMaster", json!({"instance": {"index": 0}}), json!({"instance": {"index": 99}}), "Medium"),
        (Then::Axis(0), "font.axes.add", json!({"name": "Optical", "tag": "opsz", "value": 0}), json!({"name": "Weight", "tag": "wght"}), "opsz"),
        (
            Then::Rule,
            "font.features.addRule",
            json!({"feature": "calt", "input": ["n"], "results": ["h"]}),
            json!({"feature": "calt", "input": ["n"], "results": ["nope"]}),
            "1 rule",
        ),
        (Then::Feature, "font.features.addFeature", json!({"tag": "zero"}), json!({"tag": "no tag"}), "zero"),
        (Then::Glyph, "glyph.addFormForCapitals", json!({"glyphs": ["acutecomb"]}), json!({"glyphs": ["n"]}), "acutecomb.case"),
        // The new glyph goes before the one the font had.
        (
            Then::Mark,
            "glyph.addGlyphs",
            json!({"text": "acutecomb gravecomb"}),
            json!({"text": "gravecomb", "onExisting": "nope"}),
            "gravecomb acutecomb",
        ),
    ]
}

#[test]
fn what_follows_comes_once_with_what_the_command_made() {
    for (then, command, params, _, made) in wishes() {
        let (mut t, heard) = probed();
        ask(&mut t, &CommandRef::with_params(command, params), then);
        t.frames(4);
        let all = heard.borrow().clone();
        let [(_, followed, what)] = all.as_slice() else { panic!("{then:?} of {command}: {all:?}") };
        assert_eq!((*followed, name(&mut t, what).as_str()), (then, made), "{command}");
    }
}

/// A command runs in the font it was asked for, also when another one came to the front before it did, and what follows comes
/// over that font. The other one is in front all the same, and nothing follows twice.
#[test]
fn what_follows_comes_over_the_font_that_asked_when_another_is_in_front() {
    let front = |index: usize| message("document.activate", json!({"index": index}));
    for first in [true, false] {
        for (then, id, params, _, made) in wishes() {
            let (mut t, heard) = probed();
            let asked = t.app.session.active().unwrap().id;
            let command = CommandRef::with_params(id, params.clone());
            if first {
                t.app.sent.push(front(1));
            }
            ask(&mut t, &command, then);
            if !first {
                t.app.sent.push(front(1));
            }
            t.frames(4);
            let case = format!("{then:?} of {id}, the other font came first: {first}");
            let all = heard.borrow().clone();
            let [(over, followed, what)] = all.as_slice() else { panic!("{case}: {all:?}") };
            assert_eq!((*over, *followed), (asked, then), "{case}");
            assert_ne!(t.app.session.active().unwrap().id, asked, "{case}");
            t.app.sent.push(front(0));
            t.frames(4);
            assert_eq!(name(&mut t, what), made, "{case}");
            t.app.sent.push(message(id, params));
            t.frames(4);
            assert_eq!(*heard.borrow(), all, "{case}: later");
        }
    }
}

/// Also not later, when the font that asked is in front again and the same command runs by itself.
#[test]
fn nothing_follows_a_command_that_was_refused_or_that_something_came_after() {
    let front = |index: usize| vec![message("document.activate", json!({"index": index}))];
    let between: [Between; 5] = [
        ("refused", Vec::new),
        ("the font is closed", || vec![message("file.close", json!({"discard": true}))]),
        ("Undo", || vec![message("edit.undo", json!({}))]),
        ("another change", || vec![message("glyph.newGlyph", json!({"name": "fresh"}))]),
        ("another place shows", || vec![message("places.go", json!({"place": "marks"}))]),
    ];
    for (case, after) in between {
        for (then, id, params, refused, _) in wishes() {
            let (mut t, heard) = probed();
            let (asked, before_it) = (t.app.session.active().unwrap().id, steps(&t));
            let command = CommandRef::with_params(id, if case == "refused" { refused } else { params.clone() });
            ask(&mut t, &command, then);
            t.app.sent.extend(after());
            t.frames(4);
            assert_eq!(*heard.borrow(), [], "{case}: {then:?} of {id}");
            if case == "refused" {
                assert_eq!(steps(&t), before_it, "{id} is refused");
            }
            if t.app.session.documents().iter().any(|doc| doc.id == asked) {
                t.app.sent.extend(front(0));
                t.app.sent.push(message(id, params));
                t.frames(4);
                assert_eq!(*heard.borrow(), [], "{case}, later: {then:?} of {id}");
            }
        }
    }
}

/// A dialog that a command opens keeps what follows: it comes with OK, also after an OK that was refused, and goes with Cancel
/// and with the font.
#[test]
fn a_dialog_keeps_what_follows_until_its_command_ran() {
    let open = CommandRef::with_params("dialog.open", json!({"dialog": "fontInfo.addOtherFont", "params": {}}));
    let add = || message("font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": 1}]}));
    let begun = || {
        let (mut t, heard) = probed();
        ask(&mut t, &open, Then::Master(0));
        t.frames(3);
        assert!(t.app.dialogs.open.is_some());
        assert_eq!(*heard.borrow(), [], "nothing ran yet");
        (t, heard)
    };

    let (mut t, heard) = begun();
    // No master is ticked yet.
    t.error("ui.dialog.confirm", json!({}));
    t.frames(3);
    assert_eq!(*heard.borrow(), [], "refused");
    let other = t.app.session.documents()[1].id;
    t.ok("ui.dialog.set", json!({"field": "sources", "value": [format!("document:{other}/m02")]}));
    t.ok("ui.dialog.confirm", json!({}));
    t.frames(3);
    let all = heard.borrow().clone();
    let [(_, Then::Master(0), what)] = all.as_slice() else { panic!("{all:?}") };
    assert_eq!(name(&mut t, what), "Black");

    let (mut t, heard) = begun();
    t.ok("ui.dialog.cancel", json!({}));
    t.app.sent.push(add());
    t.frames(4);
    assert_eq!(t.app.session.font().unwrap().masters.len(), 3);
    assert_eq!(*heard.borrow(), [], "cancelled");

    let (mut t, heard) = begun();
    t.app.sent.push(message("file.close", json!({"discard": true})));
    t.frames(4);
    assert!(t.app.dialogs.open.is_none());
    assert_eq!(*heard.borrow(), [], "closed");
}
