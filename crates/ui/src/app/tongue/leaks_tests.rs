//! What the window draws in another language must not come back into the app: not into the journal, an undo step, a
//! setting, a parameter or an answer of the control channel (docs/decisions/0011-interface-languages.md, "What goes back
//! into the app is English").
//!
//! craft's test language stands around every translated text (`⟦Undo⟧`), so a text that came back shows itself.

use serde_json::{Value, json};

use super::Tongue;
use crate::places::{PLACES, testing};
use crate::testing::TestApp;

const MARK: char = '⟦';

/// Presses of one place: enough for each kind of control, few enough for a quick test.
const PRESSES: usize = 40;

/// What a press on it ends the window or its font with.
const ENDS: &[&str] = &["Close", "Quit", "Exit", "New Window"];

fn speak(t: &mut TestApp, language: &str) {
    t.ok("engine.execute", json!({"command": "settings.set", "params": {"id": super::SETTING, "value": language}}));
    t.frames(2);
}

/// The controls a person can press, by id and English name.
fn controls(t: &mut TestApp) -> Vec<(String, String)> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let press = |e: &&Value| e["role"].as_str().is_some_and(|role| ["button", "checkBox", "radioButton", "switch", "tab"].contains(&role));
    let name = |e: &Value| e["english"].as_str().or(e["label"].as_str()).unwrap_or_default().to_owned();
    all["elements"].as_array().unwrap().iter().filter(press).filter_map(|e| Some((e["id"].as_str()?.to_owned(), name(e)))).collect()
}

/// Presses the controls of every place, looks with `after` at what each press left, and returns how many it pressed.
fn press_everything(t: &mut TestApp, after: impl Fn(&mut TestApp, &str)) -> usize {
    let mut pressed = 0;
    for place in PLACES.iter().filter(|place| place.shows) {
        testing::go(t, json!({"place": place.id, "glyph": "n"}));
        let names: Vec<String> = controls(t).into_iter().map(|(_, name)| name).filter(|name| !ENDS.iter().any(|end| name.contains(end))).collect();
        let step = names.len().div_ceil(PRESSES).max(1);
        for name in names.iter().step_by(step) {
            // A press may have changed what there is; the ids go with it.
            let Some((id, _)) = controls(t).into_iter().find(|(_, now)| now == name) else { continue };
            t.call("ui.click", json!({"element": id}));
            t.frames(2);
            after(t, name);
            t.call("ui.key", json!({"key": "Escape"}));
            pressed += 1;
        }
    }
    pressed
}

/// The texts in `value` with one of `signs`.
fn with_signs(value: &Value, signs: &[char]) -> Vec<String> {
    match value {
        Value::String(text) if text.contains(signs) => vec![text.clone()],
        Value::Array(all) => all.iter().flat_map(|value| with_signs(value, signs)).collect(),
        Value::Object(all) => all.iter().flat_map(|(key, value)| [with_signs(&json!(key), signs), with_signs(value, signs)].concat()).collect(),
        _ => Vec::new(),
    }
}

/// What the app says of itself to a program, and what it keeps.
const TOLD: &[(&str, &str)] =
    &[("engine.execute", "edit.history"), ("engine.execute", "settings.list"), ("engine.commands", ""), ("ui.menu.list", ""), ("app.state", "")];

/// The journal and the replies of [`TOLD`] have none of `signs`.
fn assert_none(t: &mut TestApp, signs: &[char]) {
    let journal: Vec<Value> = t.app.session.journal().iter().map(|(id, params)| json!([id, params])).collect();
    assert_eq!(with_signs(&json!(journal), signs), Vec::<String>::new(), "in the journal");
    for (method, command) in TOLD {
        let params = if command.is_empty() { json!({}) } else { json!({"command": command, "params": {}}) };
        let reply = t.call(method, params);
        assert_eq!(with_signs(&reply, signs), Vec::<String>::new(), "{method} {command}");
    }
}

#[test]
fn no_translated_text_comes_back_into_the_app() {
    let mut t = testing::window();
    speak(&mut t, "pseudo");
    let shown = t.ok("ui.elements", json!({"limit": 2000}));
    assert!(!with_signs(&shown, &[MARK]).is_empty(), "the window speaks the test language: {shown}");

    // `ui.inspect` tells what a place said last, which stays in the language it was said in.
    let pressed = press_everything(&mut t, |t, name| {
        let state = t.call("app.state", json!({}));
        assert_eq!(with_signs(&state, &[MARK]), Vec::<String>::new(), "after {name}");
    });
    assert!(pressed > 50, "{pressed} controls pressed");

    assert_none(&mut t, &[MARK]);
}

/// The marks of direction that craft puts around a Hebrew name are for the eye: the undo steps, the journal, the status and
/// the replies have the name alone.
#[test]
fn no_marks_of_direction_come_back_into_the_app() {
    let mut t = testing::window();
    let names: Vec<String> = t.app.session.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (nth, id) in names.iter().enumerate() {
        t.ok("engine.execute", json!({"command": "font.master.set", "params": {"masters": [{"id": id}], "name": format!("שחור{nth}")}}));
    }
    t.frames(2);
    let marks = ['\u{2068}', '\u{2069}'];
    press_everything(&mut t, |t, name| {
        for method in ["app.state", "ui.inspect"] {
            let reply = t.call(method, json!({}));
            assert_eq!(with_signs(&reply, &marks), Vec::<String>::new(), "{method} after {name}");
        }
    });
    assert_none(&mut t, &marks);
}

/// What a view draws through [`Tongue::of`] follows the setting, as the tables of `words!` do.
#[test]
fn the_views_speak_the_language_of_the_window() {
    let mut t = testing::window();
    for (language, shown) in [("en", "Undo"), ("pseudo", "⟦Undo⟧"), ("en", "Undo")] {
        speak(&mut t, language);
        let of_views = Tongue::of_ctx(&t.frames.ctx);
        assert_eq!(of_views.name("Undo"), shown, "{language}");
        assert_eq!(of_views.generation(), t.app.tongue.generation(), "{language}");
    }
}

/// A person changes the language with a dialog open and a value half typed: the value stays, and the words around it change.
#[test]
fn a_switch_keeps_the_dialog_and_what_is_typed() {
    let mut t = testing::window();
    t.ok("ui.menu.invoke", json!({"command": "glyph.newGlyph"}));
    t.frames(4);
    let fields = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"role": "textInput", "limit": 2000}));
        all["elements"].as_array().unwrap().iter().map(|e| (e["id"].clone(), e["value"].clone())).collect::<Vec<_>>()
    };
    let (field, _) = fields(&mut t).last().cloned().expect("the dialog has a field");
    t.ok("ui.click", json!({"element": field}));
    t.ok("ui.text", json!({"text": "Zeta"}));
    t.frames(2);
    let before = fields(&mut t);
    assert!(before.iter().any(|(_, value)| value.as_str().is_some_and(|v| v.contains("Zeta"))), "{before:?}");
    speak(&mut t, "pseudo");
    assert_eq!(fields(&mut t), before);
    t.ok("ui.text", json!({"text": "1"}));
    t.frames(2);
    let after = fields(&mut t);
    assert!(after.iter().any(|(_, value)| value.as_str().is_some_and(|v| v.contains("Zeta1"))), "the field kept the keyboard: {after:?}");
}
