//! Every kind of message, posted for one of three fonts, once another one came to the front before it runs and once its
//! font was closed.

use std::sync::Arc;

use craft::host::Host;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::{Reach, reach};
use crate::app::{APP, GlyphCraftApp, Msg, Preview, ViewMsg};
use crate::canvas::tools::ToolInput;
use crate::places::Question;

/// The window over three fonts with the same glyphs, the first in front with an Edit View tab.
fn app() -> GlyphCraftApp {
    let mut session = Session::with_document();
    for _ in 0..2 {
        session.execute("file.new", &json!({})).unwrap();
    }
    session.execute("document.activate", &json!({"index": 0})).unwrap();
    let mut app = GlyphCraftApp::with_edit_tab(session, Arc::new(Host::builder(APP).build()));
    app.drain();
    app
}

fn fonts(app: &GlyphCraftApp) -> Vec<(u64, Arc<Font>)> {
    app.session.documents().iter().map(|doc| (doc.id, Arc::clone(&doc.font))).collect()
}

/// The fonts that are no longer what they were.
fn changed(app: &GlyphCraftApp, before: &[(u64, Arc<Font>)]) -> Vec<u64> {
    let now = fonts(app);
    let same = |id: u64, font: &Arc<Font>| now.iter().any(|(other, now)| *other == id && Arc::ptr_eq(now, font));
    before.iter().filter(|(id, font)| !same(*id, font)).map(|(id, _)| *id).collect()
}

fn front(app: &GlyphCraftApp) -> Option<u64> {
    app.session.active().map(|doc| doc.id)
}

fn activate(index: usize) -> Msg {
    Msg::run("document.activate", json!({"index": index}))
}

fn width() -> (&'static str, Value) {
    ("spacing.setWidth", json!({"glyphs": ["A"], "value": 640}))
}

/// Messages that change the font they are for.
fn writes() -> Vec<(&'static str, Vec<Msg>)> {
    let (id, params) = width();
    let command = CommandRef::with_params(id, params);
    let question = Question { slot: egui::Id::unique("slot"), place: "edit", doc: 0, tag: "", command: command.clone(), then: None, regrouped: None };
    vec![
        ("a command", vec![Msg::Run(command.clone())]),
        ("a question of a place", vec![Msg::Ask(question)]),
        (
            "a whole change",
            vec![Msg::Change(Preview::Begin("Set Width".into())), Msg::Change(Preview::Update(command.clone())), Msg::Change(Preview::Commit)],
        ),
        ("a command with what it selects", vec![Msg::View(ViewMsg::SelectForNext(Box::default())), Msg::Run(command)]),
    ]
}

#[test]
fn a_message_changes_the_font_it_was_posted_for() {
    for (name, msgs) in writes() {
        let mut app = app();
        let before = fonts(&app);
        let [own, second, _] = [before[0].0, before[1].0, before[2].0];
        app.sent.push(activate(1));
        app.sent.extend(msgs.clone());
        app.drain();
        assert_eq!(changed(&app, &before), [own], "{name}: {}", app.status);
        assert_eq!(front(&app), Some(second), "{name}: the font the person went to stays in front");

        // Posted for the first, it does not run once that is closed, wherever the others stand by then.
        let mut app = self::app();
        let before = fonts(&app);
        app.sent.push(Msg::run("file.close", json!({"discard": true})));
        app.sent.extend(msgs);
        app.drain();
        assert_eq!(changed(&app, &before), [before[0].0], "{name}: only the closed one is gone");
        assert!(app.status_failed && app.status.contains("closed"), "{name}: {}", app.status);
    }
}

/// Two fonts that come to the front one after the other, with messages between: each runs for the font that showed as it
/// was posted, which is the first for all of one pass.
#[test]
fn what_was_posted_waits_with_its_font_over_several_switches() {
    let mut app = app();
    let before = fonts(&app);
    let (id, params) = width();
    app.sent.extend([activate(1), Msg::run(id, params.clone()), activate(2), Msg::run(id, params.clone())]);
    app.drain();
    assert_eq!((changed(&app, &before), front(&app)), (vec![before[0].0], Some(before[2].0)));

    // Of the next pass it is for the font that shows then.
    app.sent.push(Msg::run(id, params));
    app.drain();
    assert_eq!(changed(&app, &before), [before[0].0, before[2].0]);
}

#[test]
fn the_view_state_of_a_message_goes_to_its_font() {
    let mut app = app();
    let tabs = app.view.tabs().tabs().len();
    app.sent.extend([
        activate(1),
        Msg::Shell(CommandRef::with_params("view.newTab", json!({"glyphs": ["B"]}))),
        Msg::View(ViewMsg::SelectGlyph("C".into())),
    ]);
    app.drain();
    assert!(app.view.tabs().tabs().is_empty(), "the second font has no tab: {}", app.status);
    assert_ne!(app.view.tab().glyph.as_deref(), Some("C"));
    app.sent.push(activate(0));
    app.drain();
    assert_eq!((app.view.tabs().tabs().len(), app.view.tab().glyph.as_deref()), (tabs + 1, Some("C")));
}

#[test]
fn what_is_of_the_window_runs_whatever_is_in_front() {
    let set = |on: bool| Msg::run("settings.set", json!({"id": "start.showAtLaunch", "value": on}));
    for msg in [set(true), Msg::Shell(CommandRef::new("app.commandPalette")), activate(1)] {
        assert_eq!(reach(&msg), Reach::Window, "{msg:?}");
    }
    // Next Font pressed twice in one pass goes on by two.
    let mut app = app();
    let third = fonts(&app)[2].0;
    app.sent.extend([Msg::run("document.showNext", json!({})), Msg::run("document.showNext", json!({}))]);
    app.drain();
    assert_eq!(front(&app), Some(third));
}

/// A step of a drag was for what lay under the pointer.
#[test]
fn a_step_on_the_canvas_ends_with_its_font() {
    let mut app = app();
    let before = fonts(&app);
    let press = Msg::Tool(ToolInput::Key(glyphcraft_tools::KeyEvent::press(glyphcraft_tools::Key::Right, Default::default())));
    let menu = Msg::View(ViewMsg::LayerMenu(Some("l1".into())));
    app.sent.extend([Msg::View(ViewMsg::SelectGlyph("A".into())), activate(1), press, menu]);
    app.drain();
    assert!(changed(&app, &before).is_empty() && !app.status_failed, "{}", app.status);
    assert_eq!(app.view.layers.menu_row, None, "a menu of the first font opened over the second");
}

/// What the font before left to do lends it, and does not take the next step from the font in front.
#[test]
fn a_step_in_the_font_in_front_runs_behind_a_loan() {
    let mut app = app();
    let before = fonts(&app);
    let (id, params) = width();
    app.sent.push(Msg::run(id, params));
    app.session.execute("document.activate", &json!({"index": 1})).unwrap();
    crate::shell::tabs::follow_document(&mut app);
    app.sent.push(Msg::View(ViewMsg::LayerMenu(Some("l1".into()))));
    app.drain();
    assert_eq!((changed(&app, &before), front(&app)), (vec![before[0].0], Some(before[1].0)), "{}", app.status);
    assert_eq!(app.view.layers.menu_row.as_deref(), Some("l1"));
}

/// A command of the window that names something in a font is for that font.
#[test]
fn a_place_is_the_windows_and_a_glyph_in_it_the_fonts() {
    let shell = |id: &str, params: Value| reach(&Msg::Shell(CommandRef::with_params(id, params)));
    for (id, params) in [
        ("places.go", json!({"place": "glyphs", "choose": ["A"]})),
        ("window.shapeOrder", json!({"glyph": "A"})),
        ("window.spaceCenter", json!({"select": 1})),
        ("window.kerning", json!({"edit": {"left": "A", "right": "V", "column": 0}})),
        ("window.ttfZones", json!({"family": true})),
        ("window.ttDebugger", json!({"action": "step"})),
    ] {
        assert_eq!(shell(id, params.clone()), Reach::Font, "{id} {params}");
    }
    for (id, params) in [
        ("places.go", json!({"place": "glyphs", "second": true})),
        ("window.togglePanel", json!({"panel": "layers"})),
        ("window.project.select", json!({"rows": [0]})),
        ("window.shapeOrder", Value::Null),
    ] {
        assert_eq!(shell(id, params.clone()), Reach::Window, "{id} {params}");
    }
}
