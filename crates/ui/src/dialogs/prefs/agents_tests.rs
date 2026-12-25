//! The section AI Agents, by the person's own mouse and keys and by those of a request.

use craft::automation::agents::WhenAppClosed;
use craft::ui::runtime::windows::WindowHost;
use craft::ui::testing::Fixture;
use craft::ui::testing::input::key_press;
use egui::{Event, Key, Modifiers, PointerButton, vec2};
use glyphcraft_host::agents::Saved;
use serde_json::{Value, json};

use super::rows;
use crate::control::agents_tests::{Folder, port, until, window};
use crate::places::testing::{element, rect};
use crate::testing::TestApp;

const SWITCH: &str = "Let AI agents use this window";
const PORT: &str = "Control Port";
const OPEN_FROM: &str = "Folder agents can open from";
const SAVE_TO: &str = "Folder agents can save to";
const CLOSED: &str = "When GlyphCraft is closed";

fn settings(t: &mut TestApp, params: Value) {
    t.ok("engine.execute", json!({"command": "app.settings", "params": params}));
    t.frames(4);
}

fn saved(t: &TestApp) -> Saved {
    t.app.control.agents.as_ref().unwrap().saved().clone()
}

/// The person presses the control called `name`.
fn click(t: &mut TestApp, name: &str) {
    let at = rect(t, name).center();
    t.by_person();
    let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(at)]);
    t.frame_with(vec![button(true)]);
    t.frame_with(vec![button(false)]);
    t.frames(4);
}

/// The person puts `text` into the field called `name`; an empty one clears it.
fn enter(t: &mut TestApp, name: &str, text: &str) {
    click(t, name);
    t.frame_with(vec![key_press(Key::A, Modifiers::COMMAND)]);
    t.frame_with(vec![if text.is_empty() { key_press(Key::Backspace, Modifiers::NONE) } else { Event::Text(text.into()) }]);
    t.frame_with(vec![key_press(Key::Enter, Modifiers::NONE)]);
    t.frames(4);
}

/// Whether a line of the window holds `words`.
fn says(t: &TestApp, words: &str) -> bool {
    t.frames.texts().iter().any(|run| run.text.contains(words))
}

#[test]
fn each_row_writes_at_once_and_reset_section_and_cancel_give_back() {
    let folder = Folder::new("page");
    let mut t = window(&folder, None);
    settings(&mut t, json!({"section": "agents"}));
    assert_eq!(saved(&t), Saved::default());
    assert!(!says(&t, "Agents can connect"), "nothing is said while they are off");

    click(&mut t, SWITCH);
    assert!(saved(&t).consent);
    until(&mut t, "the server starts", |t| port(t).is_some());
    t.frames(2);
    let line = format!("127.0.0.1:{}", port(&t).unwrap());
    assert!(says(&t, &line), "the page says where");

    let fonts = folder.at("outside").to_string_lossy().into_owned();
    enter(&mut t, OPEN_FROM, &fonts);
    enter(&mut t, SAVE_TO, "outside");
    assert_eq!((saved(&t).settings.read_root, saved(&t).settings.write_root.as_str()), (fonts.clone(), ""), "a part of a path is no folder");
    enter(&mut t, SAVE_TO, &fonts);
    click(&mut t, CLOSED);
    click(&mut t, "Work without a window");
    enter(&mut t, PORT, "70000");
    let now = saved(&t).settings;
    assert_eq!((now.write_root, now.when_app_closed, now.control_port), (fonts, WhenAppClosed::Headless, 70_000));
    until(&mut t, "the page says that this is no port", |t| says(t, "outside 0 to 65535"));
    enter(&mut t, PORT, "");
    assert_eq!(saved(&t).settings.control_port, 0, "an empty field is any free port");

    click(&mut t, "Reset Section");
    assert_eq!(saved(&t), Saved::default());
    assert_eq!(Saved::read(&folder.at("settings")), Saved::default());

    click(&mut t, SWITCH);
    enter(&mut t, OPEN_FROM, "/");
    click(&mut t, "Cancel");
    assert_eq!((saved(&t), t.app.view.settings.open), (Saved::default(), false));
}

/// No press, key or text of a request reaches Settings, so nothing of it can be left there for the person's next press to enter.
/// One that is on its way when they open doesn't arrive.
#[test]
fn a_request_reaches_nothing_in_open_settings() {
    let folder = Folder::new("pressed");
    let mut t = window(&folder, None);
    settings(&mut t, json!({"section": "agents"}));
    click(&mut t, SWITCH);
    until(&mut t, "the server starts", |t| port(t).is_some());
    // The person has the keyboard in the field.
    click(&mut t, SAVE_TO);
    let (before, field) = (saved(&t), element(&mut t, SAVE_TO));
    for (method, params) in [
        ("ui.click", json!({"element": field})),
        ("ui.set", json!({"element": field, "value": "/"})),
        ("ui.text", json!({"text": "/"})),
        ("ui.key", json!({"key": "v", "cmd": true})),
        ("ui.dialog.text", json!({"text": "/"})),
        ("ui.menu.invoke", json!({"command": "edit.paste"})),
    ] {
        assert!(t.error(method, params).contains("only the person"), "{method}");
    }
    t.frames(8);
    let other = rect(&mut t, PORT).center();
    let button = |pressed| Event::PointerButton { pos: other, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(other), button(true)]);
    t.frame_with(vec![button(false)]);
    t.frames(8);
    assert_eq!(saved(&t), before);

    click(&mut t, "OK");
    assert!(!t.app.view.settings.open);
    let down = |t: &TestApp| t.frames.ctx.input(|i| i.pointer.any_down());
    assert_eq!(at_once(&mut t, "ui.drag", json!({"x": 300.0, "y": 300.0, "toX": 500.0, "toY": 500.0, "steps": 40}))["ok"], true);
    until(&mut t, "the drag is on its way", |t| down(t));
    settings(&mut t, json!({"section": "agents"}));
    assert!(WindowHost::of(&t.frames.ctx).injected_idle() && !down(&t), "the drag ends as they open, and the button comes up");
}

/// The reply to a request that is answered with no frame before it, as several are in one frame.
fn at_once(t: &mut TestApp, method: &str, params: Value) -> Value {
    crate::control::handle(&mut t.app, &json!({"id": 1, "method": method, "params": params}))
}

/// Requests that close and open Settings between two frames find no moment in which the window takes their text.
#[test]
fn settings_that_close_and_open_within_a_frame_take_no_text() {
    let folder = Folder::new("between");
    let mut t = window(&folder, None);
    settings(&mut t, json!({"section": "agents"}));
    click(&mut t, SWITCH);
    until(&mut t, "the server starts", |t| port(t).is_some());
    click(&mut t, "OK");

    let run = |command: &str, params: Value| json!({"command": command, "params": params});
    let close = run("app.settings", json!({"open": false}));
    for (away, back) in [
        (close.clone(), run("app.settings", json!({}))),
        (run("app.settings", json!({"cancel": true})), run("app.settings", json!({}))),
        (run("window.newWindow", json!({"on": false})), run("window.newWindow", json!({"on": true}))),
    ] {
        t.frames(8);
        // A request may close what a request opened.
        settings(&mut t, json!({"section": "agents"}));
        for request in [&away, &back] {
            assert_eq!(at_once(&mut t, "engine.execute", request.clone())["ok"], true, "{request}");
            let typed = at_once(&mut t, "ui.text", json!({"text": "/"}));
            assert!(typed["error"].as_str().unwrap().contains("only the person"), "{request}: {typed}");
        }
        t.frames(4);
        assert!(t.app.view.settings.open && t.app.places.is_some(), "{away}");
        t.ok("engine.execute", close.clone());
        t.frame();
        assert_eq!(at_once(&mut t, "ui.move", json!({"x": 300.0, "y": 300.0}))["ok"], true, "the window was drawn without them");
        settings(&mut t, json!({}));
        assert!(t.app.view.settings.open, "the end of the window before does not close them");
        t.ok("engine.execute", close.clone());
    }
}

/// Cancel puts back what the person changed, so Settings are theirs: they stay as they are, and Cancel still works.
#[test]
fn a_request_cannot_close_settings_the_person_uses() {
    let folder = Folder::new("cancel");
    let mut t = window(&folder, None);
    settings(&mut t, json!({"section": "agents"}));
    click(&mut t, SWITCH);
    until(&mut t, "the server starts", |t| port(t).is_some());
    enter(&mut t, OPEN_FROM, &folder.at("outside").to_string_lossy());
    let before = saved(&t);
    for (command, params) in [
        ("app.settings", json!({"cancel": true})),
        ("app.settings", json!({"open": false})),
        ("app.settings", json!({"section": "canvas"})),
        ("app.settings", json!({"newWindow": false})),
        ("window.newWindow", json!({"on": false})),
    ] {
        let refused = t.error("engine.execute", json!({"command": command, "params": params}));
        assert!(refused.contains("only they close them"), "{command} {params}: {refused}");
    }
    t.frames(4);
    assert_eq!((saved(&t), t.app.view.settings.open), (before, true));
    assert_eq!((t.app.view.settings.section.as_str(), t.app.places.is_some()), ("agents", true));
    click(&mut t, "Cancel");
    assert_eq!((saved(&t), t.app.view.settings.open), (Saved::default(), false));
}

/// A name that is wider than its column stands on several lines, whole, and the control beside the first one.
#[test]
fn a_long_name_takes_more_lines() {
    let long = "Ordner, aus dem KI-Agenten Schriften und andere Dateien öffnen dürfen";
    let mut fixture = Fixture::new(move |ui| {
        let short = rows::labeled(ui, "Port", None);
        let cells = rows::labeled(ui, long, Some("help"));
        assert!((short.row.height() - rows::ROW).abs() < 0.5 && cells.row.height() > rows::ROW + 5.0);
        assert!((cells.control.center().y - cells.row.top() - rows::ROW / 2.0).abs() < 0.5);
        let laid = crate::places::kit::lay_lines(ui.painter(), long, egui::FontId::proportional(13.0), egui::Color32::BLACK, rows::LABEL - 18.0);
        assert!(!laid.elided && laid.size().x <= rows::LABEL);
    });
    fixture.room(vec2(560.0, 200.0)).settle();
}
