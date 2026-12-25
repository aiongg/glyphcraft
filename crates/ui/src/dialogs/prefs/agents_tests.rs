//! The section AI Agents, by the person's own mouse and keys and by those of a request.

use craft::automation::agents::WhenAppClosed;
use craft::ui::testing::Fixture;
use craft::ui::testing::input::key_press;
use egui::{Event, Key, Modifiers, PointerButton, vec2};
use glyphcraft_host::agents::Saved;
use serde_json::{Value, json};

use super::rows;
use crate::control::agents_tests::{Folder, port, until, window};
use crate::places::testing::{element, press, rect, type_into};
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

/// The person puts `text` into the field called `name`.
fn enter(t: &mut TestApp, name: &str, text: &str) {
    click(t, name);
    t.frame_with(vec![key_press(Key::A, Modifiers::COMMAND)]);
    t.frame_with(vec![Event::Text(text.into())]);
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

#[test]
fn a_request_that_presses_the_page_lets_nobody_in_and_opens_no_folder() {
    let folder = Folder::new("pressed");
    let mut t = window(&folder, None);
    settings(&mut t, json!({"section": "agents"}));
    click(&mut t, SWITCH);
    until(&mut t, "the server starts", |t| port(t).is_some());
    let before = saved(&t);
    for (name, text) in [(OPEN_FROM, "/"), (SAVE_TO, "/"), (PORT, "7990")] {
        let field = element(&mut t, name);
        type_into(&mut t, &field, text);
        assert_eq!(saved(&t), before, "{name}");
    }
    press(&mut t, SWITCH);
    assert!(!saved(&t).consent, "a request may turn agents off");
    press(&mut t, SWITCH);
    assert!(!saved(&t).consent, "and not on");
}

/// The person presses `at` as one taps: the button goes up in the frame after.
fn tap(t: &mut TestApp, at: egui::Pos2) {
    let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(at), button(true)]);
    t.frame_with(vec![button(false)]);
    t.frames(8);
}

/// A request types `text` into the field called `name` and leaves it there.
fn leaves(t: &mut TestApp, name: &str, text: &str) {
    let field = element(t, name);
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    t.ok("ui.text", json!({"text": text}));
    t.frames(8);
}

/// What a request typed and did not enter never counts, whether the person's press ends the typing or they go on in the field.
#[test]
fn a_press_of_the_person_does_not_enter_what_a_request_typed() {
    let folder = Folder::new("left");
    let mut t = window(&folder, None);
    settings(&mut t, json!({"section": "agents"}));
    click(&mut t, SWITCH);
    until(&mut t, "the server starts", |t| port(t).is_some());
    let before = saved(&t);
    for (name, text, other) in [(OPEN_FROM, "/", SAVE_TO), (SAVE_TO, "/", PORT), (PORT, "7990", OPEN_FROM)] {
        leaves(&mut t, name, text);
        let at = rect(&mut t, other).center();
        tap(&mut t, at);
        assert_eq!(saved(&t), before, "{name}");
    }
    leaves(&mut t, SAVE_TO, "/");
    t.frame_with(vec![Event::Text(" ".into())]);
    t.frame_with(vec![key_press(Key::Enter, Modifiers::NONE)]);
    t.frames(8);
    assert_eq!(saved(&t), before, "a key of the person's does not make it theirs");

    let fonts = folder.at("outside").to_string_lossy().into_owned();
    leaves(&mut t, SAVE_TO, "/");
    t.frame_with(vec![key_press(Key::A, Modifiers::COMMAND)]);
    t.frame_with(vec![Event::Text(fonts.clone())]);
    t.frame_with(vec![key_press(Key::Enter, Modifiers::NONE)]);
    t.frames(8);
    assert_eq!(saved(&t).settings.write_root, fonts, "nothing of the request's text is left");
}

#[test]
fn a_quick_cancel_takes_everything_back_after_a_request_typed() {
    let folder = Folder::new("tap");
    let mut t = window(&folder, None);
    settings(&mut t, json!({"section": "agents"}));
    click(&mut t, SWITCH);
    until(&mut t, "the server starts", |t| port(t).is_some());
    enter(&mut t, OPEN_FROM, &folder.at("outside").to_string_lossy());
    let before = saved(&t);
    leaves(&mut t, SAVE_TO, "/");
    t.error("engine.execute", json!({"command": "app.settings", "params": {"cancel": true}}));
    assert_eq!((saved(&t), t.app.view.settings.open), (before, true), "a request can't, and the person still can");
    t.frames(8);
    let at = rect(&mut t, "Cancel").center();
    tap(&mut t, at);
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
