//! What the window draws in another language must not come back into the app: not into the journal, an undo step, a
//! setting, a parameter or an answer of the control channel (docs/decisions/0011-interface-languages.md, "What goes back
//! into the app is English").
//!
//! craft's test language stands around every translated text (`⟦Undo⟧`), so a text that came back shows itself.

use serde_json::{Value, json};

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

fn marked(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) if text.contains(MARK) => vec![text.clone()],
        Value::Array(all) => all.iter().flat_map(marked).collect(),
        Value::Object(all) => all.iter().flat_map(|(key, value)| [marked(&json!(key)), marked(value)].concat()).collect(),
        _ => Vec::new(),
    }
}

/// The controls a person can press, by id and English name.
fn controls(t: &mut TestApp) -> Vec<(String, String)> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let press = |e: &&Value| e["role"].as_str().is_some_and(|role| ["button", "checkBox", "radioButton", "switch", "tab"].contains(&role));
    let name = |e: &Value| e["english"].as_str().or(e["label"].as_str()).unwrap_or_default().to_owned();
    all["elements"].as_array().unwrap().iter().filter(press).filter_map(|e| Some((e["id"].as_str()?.to_owned(), name(e)))).collect()
}

#[test]
fn no_translated_text_comes_back_into_the_app() {
    let mut t = testing::window();
    speak(&mut t, "pseudo");
    let shown = t.ok("ui.elements", json!({"limit": 2000}));
    assert!(!marked(&shown).is_empty(), "the window speaks the test language: {shown}");

    let mut pressed = 0;
    for place in PLACES.iter().filter(|place| place.shows) {
        testing::go(&mut t, json!({"place": place.id, "glyph": "n"}));
        let names: Vec<String> =
            controls(&mut t).into_iter().map(|(_, name)| name).filter(|name| !ENDS.iter().any(|end| name.contains(end))).collect();
        let step = names.len().div_ceil(PRESSES).max(1);
        for name in names.iter().step_by(step) {
            // A press may have changed what there is; the ids go with it.
            let Some((id, _)) = controls(&mut t).into_iter().find(|(_, now)| now == name) else { continue };
            t.call("ui.click", json!({"element": id}));
            t.frames(2);
            t.call("ui.key", json!({"key": "Escape"}));
            pressed += 1;
        }
    }
    assert!(pressed > 50, "{pressed} controls pressed");

    let journal: Vec<Value> = t.app.session.journal().iter().map(|(id, params)| json!([id, params])).collect();
    assert_eq!(marked(&json!(journal)), Vec::<String>::new(), "in the journal");
    for (method, params) in [
        ("engine.execute", json!({"command": "edit.history", "params": {}})),
        ("engine.execute", json!({"command": "settings.list", "params": {}})),
        ("engine.commands", json!({})),
        ("ui.menu.list", json!({})),
        ("app.state", json!({})),
    ] {
        let reply = t.call(method, params.clone());
        assert_eq!(marked(&reply), Vec::<String>::new(), "{method} {params}");
    }
}

/// A person changes the language with a dialog open and a value half typed: the value stays, and the words around it change.
#[test]
fn a_switch_keeps_the_dialog_and_what_is_typed() {
    let mut t = testing::window();
    t.ok("ui.menu.invoke", json!({"id": "glyph.newGlyph"}));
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
