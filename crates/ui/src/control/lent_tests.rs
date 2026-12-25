//! What a request typed or set stays the request's until the person changes it: it reaches no file outside the automation
//! roots, also when the person presses the button.

use std::path::PathBuf;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::testing::input::key_press;
use egui::{Event, Key, Modifiers};
use glyphcraft_engine::file_access::Scope;
use serde_json::{Value, json};

use super::scope_tests::{Folders, press_at};
use super::{SETTLES, persons};
use crate::dialogs::form;
use crate::testing::TestApp;

/// A folder that a request put into the export dialog gets no files when the person presses Write, also once the agent has
/// gone, and the message names the field. The same folder given by the person does.
#[test]
fn a_folder_an_agent_left_in_a_dialog_is_out_of_reach_until_the_person_gives_one() {
    for gone in [false, true] {
        let folders = Folders::new(if gone { "lent-gone" } else { "lent" });
        let mut t = TestApp::new();
        folders.confine(&mut t);
        let destination = folders.outside("ufo");
        t.ok("engine.execute", json!({"command": "dialog.open", "params": {"dialog": "dialog.exportUfo"}}));
        t.ok("ui.dialog.set", json!({"field": "destination", "value": destination}));
        if gone {
            t.app.control.roots = None;
        }
        t.by_person();

        let why = persons(&mut t.app, form::confirm_by_person).unwrap_err();
        assert!(why.contains("An agent filled in Export Folder"), "{why}");
        // Another field of the person's leaves the folder the agent's.
        persons(&mut t.app, |app| form::set(app, "productionNames", &json!(true))).unwrap();
        persons(&mut t.app, form::confirm_by_person).unwrap_err();
        assert!(!destination.exists());

        persons(&mut t.app, |app| form::set(app, "destination", &json!(destination))).unwrap();
        persons(&mut t.app, form::confirm_by_person).unwrap();
        t.frames(SETTLES as usize);
        assert!(destination.exists(), "{}", t.app.status);
    }
}

/// The window with the Actions window open and `text` of a request's in its field for a name or path, not entered.
fn typed(folders: &Folders, text: &str) -> TestApp {
    let mut t = TestApp::new();
    folders.confine(&mut t);
    t.ok("engine.execute", json!({"command": "dialog.actions", "params": {}}));
    t.frames(4);
    t.ok("ui.click", json!({"element": "Name or path"}));
    t.ok("ui.text", json!({"text": text}));
    t.frames(2 * SETTLES as usize);
    assert!(named(&t).is_none(), "nobody left the field");
    t
}

/// What a request typed into that field, as the window keeps it.
fn named(t: &TestApp) -> Option<String> {
    t.app.view.actions.named.as_ref().map(|(name, _)| name.clone())
}

/// A text of a request's in a field is entered as the request's, whatever the person does that ends the typing. Once the
/// person typed in it, it is theirs.
#[test]
fn a_typed_text_is_entered_as_whose_it_is() {
    let folders = Folders::new("lent-typed");
    let path = folders.outside("Set.fcmacro").display().to_string();
    let presses = || vec![press_at(true), press_at(false)];
    let key = |key: Key| vec![key_press(key, Modifiers::NONE)];
    type Ends<'a> = (&'a str, Vec<Vec<Event>>, bool);
    let ways: [Ends; 5] = [
        ("a click elsewhere", vec![presses()], true),
        ("Tab", vec![key(Key::Tab)], true),
        ("Enter and a click", vec![key(Key::Enter), presses()], true),
        ("an arrow and a click", vec![key(Key::ArrowLeft), presses()], true),
        ("a sign and a click", vec![vec![Event::Text("x".into())], presses()], false),
    ];
    for (way, acts, agents) in ways {
        let mut t = typed(&folders, &path);
        for act in acts {
            t.frame_with(act);
            t.frames(4 * SETTLES as usize);
        }
        assert_eq!(named(&t), agents.then(|| path.clone()), "{way}");
        assert!(!t.app.control.scope().is_request(), "{way}: what comes next is the person's");
    }
}

/// The person's Open with a path that a request typed reads as the request, and one they gave themselves as the person.
#[test]
fn a_path_an_agent_typed_opens_no_set_outside() {
    let folders = Folders::new("lent-named");
    let path: PathBuf = folders.outside("Set.fcmacro");
    let drive = |t: &mut TestApp, params: Value| {
        Scope::PERSON.run(|| crate::shell::commands::run(&mut t.app, &CommandRef::with_params("dialog.actions", params)))
    };
    drive(&mut TestApp::new(), json!({"command": "path.removeOverlap", "add": true, "savePath": path})).unwrap();
    let mut t = typed(&folders, &path.display().to_string());
    t.frame_with(vec![press_at(true), press_at(false)]);
    t.frames(4 * SETTLES as usize);
    let why = drive(&mut t, json!({"openSet": path})).unwrap_err();
    assert!(why.contains("An agent typed the name or path"), "{why}");
    assert!(t.app.view.actions.set.is_empty());
    t.app.view.actions.named = None;
    drive(&mut t, json!({"openSet": path})).unwrap();
    assert_eq!(t.app.view.actions.set.len(), 1);
}
