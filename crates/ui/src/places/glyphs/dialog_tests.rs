//! The dialogs of Glyphs, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::{Component, Shape};
use glyphcraft_window::tabs::TabAct;
use serde_json::{Value, json};

use super::data::own_of;
use crate::app::Msg;
use crate::dialogs::whole_tests::{WINDOWS, cut_off, resize};
use crate::places::Question;
use crate::places::testing::{chord, go, kept, key, open_beside, reveal, started, steps};
use crate::testing::TestApp;

fn glyphs() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "glyphs", "glyph": "n"}));
    t
}

/// The controls called exactly `name`. Those of a dialog come after the ones behind it.
fn called(t: &mut TestApp, name: &str) -> Vec<String> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name);
    named.map(|e| e["id"].as_str().unwrap().to_string()).collect()
}

/// Presses the control of the dialog called exactly `name`.
fn press(t: &mut TestApp, name: &str) {
    let id = called(t, name).pop().unwrap_or_else(|| panic!("no `{name}`"));
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

fn write(t: &mut TestApp, text: &str) {
    t.ok("ui.text", json!({ "text": text }));
    t.frames(4);
}

fn has(t: &TestApp, name: &str) -> bool {
    t.app.session.font().unwrap().glyph(name).is_some()
}

fn reads(t: &TestApp, text: &str) -> bool {
    t.frames.texts().iter().any(|run| run.text == text)
}

#[test]
fn add_glyphs_takes_what_is_typed_checked_sets_and_languages() {
    let mut t = glyphs();
    let before = steps(&t);
    key(&mut t, "Insert", json!({}));
    t.frames(3);
    write(&mut t, "/n.alt/o.alt é n");
    assert!(reads(&t, "Empty: 3"), "n is there already");
    // One that is pressed is left out.
    press(&mut t, "o.alt");
    press(&mut t, "Add 2 Glyphs");
    assert_eq!((has(&t, "n.alt"), has(&t, "o.alt"), has(&t, "eacute"), steps(&t)), (true, false, true, before + 1));
    assert!(called(&mut t, "Cancel").is_empty(), "the dialog closes");

    go(&mut t, json!({"place": "glyphs", "add": "sets"}));
    write(&mut t, "figures");
    press(&mut t, "Figures");
    press(&mut t, "Add 10 Glyphs");
    assert!(('0'..='9').all(|c| t.app.session.font().unwrap().glyphs.iter().any(|g| g.unicodes == [u32::from(c)])));

    // A language can be followed without its glyphs.
    let before = steps(&t);
    go(&mut t, json!({"place": "glyphs", "add": "languages"}));
    write(&mut t, "Čeština");
    press(&mut t, "Czech");
    press(&mut t, "Add Language");
    assert_eq!((called(&mut t, "Czech").len(), steps(&t)), (1, before), "it stands in the left pane");
}

/// The other font is read on another thread.
fn until_reads(t: &mut TestApp, text: &str) {
    for _ in 0..600 {
        if reads(t, text) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        t.frames(2);
    }
    panic!("it never read: {text}");
}

#[test]
fn from_font_adds_the_drawn_glyphs_of_another_open_font_and_of_a_file() {
    let mut t = glyphs();
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-from-font-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Other.glyphcraft");
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": path}}));
    open_beside(&mut t);
    t.ok("engine.execute", json!({"command": "glyph.removeGlyph", "params": {"glyphs": ["o", "h", "H"]}}));
    t.frames(4);
    let before = steps(&t);

    go(&mut t, json!({"place": "glyphs", "add": "font"}));
    until_reads(&mut t, "Add 3 Glyphs");
    press(&mut t, "Uppercase");
    press(&mut t, "h");
    press(&mut t, "Add 1 Glyph");
    assert_eq!((has(&t, "o"), has(&t, "h"), has(&t, "H"), steps(&t)), (true, false, false, before + 1));
    let o = t.app.session.font().unwrap().glyph("o").unwrap();
    assert_eq!((o.unicodes.as_slice(), o.layers[0].width, o.layers[0].shapes.len()), (&[0x6F][..], 490.0, 1));
    assert!(called(&mut t, "Cancel").is_empty(), "the dialog closes");

    go(&mut t, json!({"place": "glyphs", "add": "font", "path": path}));
    until_reads(&mut t, "Add 2 Glyphs");
    press(&mut t, "Add 2 Glyphs");
    assert_eq!((has(&t, "h"), has(&t, "H"), steps(&t)), (true, true, before + 2));
}

/// H is made of o here, so o comes also while it is left out.
#[test]
fn a_kind_that_was_left_out_and_is_needed_is_taken_in_again() {
    let mut t = glyphs();
    let session = &mut t.app.session;
    session
        .edit("H from o", |font| {
            for layer in &mut font.glyph_mut("H")?.layers {
                layer.shapes = vec![Shape::Component(Component::new("o", 0.0, 0.0))];
            }
            Ok(())
        })
        .unwrap();
    open_beside(&mut t);
    for name in ["H", "o"] {
        t.ok("engine.execute", json!({"command": "glyph.removeGlyph", "params": {"glyphs": [name]}}));
    }
    t.frames(4);
    go(&mut t, json!({"place": "glyphs", "add": "font"}));
    until_reads(&mut t, "Add 2 Glyphs");
    press(&mut t, "Lowercase");
    assert!(reads(&t, "Add 2 Glyphs"), "H needs it");
    press(&mut t, "Lowercase");
    press(&mut t, "Uppercase");
    press(&mut t, "Add 1 Glyph");
    assert_eq!((has(&t, "o"), has(&t, "H")), (true, false));
}

#[test]
fn a_smart_set_is_made_of_rules_and_shows() {
    let mut t = glyphs();
    let before = steps(&t);
    press(&mut t, "New Smart Set…");
    assert!(reads(&t, "26 glyphs"), "A to Z are uppercase");
    press(&mut t, "Name");
    chord(&mut t, "a");
    write(&mut t, "Capitals");
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
    press(&mut t, "Add Rule");
    assert_eq!(called(&mut t, "Delete Rule").len(), 2);
    press(&mut t, "Any rule");
    let with_character = t.app.session.font().unwrap().glyphs.iter().filter(|g| !g.unicodes.is_empty()).count();
    assert!(reads(&t, &format!("{with_character} glyphs")), "a new rule finds every glyph with a character");
    press(&mut t, "Delete Rule");
    press(&mut t, "Font");
    press(&mut t, "Add Set");
    assert!(called(&mut t, "Add Set").is_empty(), "the dialog closes");
    let own = own_of(&t.app.session, t.app.session.font().unwrap());
    assert_eq!(own.iter().map(|o| (o.name.as_str(), o.rules.is_some())).collect::<Vec<_>>(), [("Capitals", true)]);
    assert_ne!(kept(&t, "glyphs.sets"), Value::Null, "it is kept in the font");
    assert_eq!(steps(&t), before + 1);
    assert_eq!((called(&mut t, "Remove Filter: Capitals").len(), called(&mut t, "o").len()), (1, 0), "the set shows");
}

#[test]
fn a_new_smart_set_of_this_computer_shows() {
    let mut t = glyphs();
    press(&mut t, "New Smart Set…");
    press(&mut t, "Add Set");
    assert_eq!(called(&mut t, "Remove Filter: New Set").len(), 1);
}

#[test]
fn the_reply_to_a_closed_dialog_leaves_a_newer_one_open() {
    let mut t = glyphs();
    press(&mut t, "New Smart Set…");
    // What a dialog closed before this one had asked for.
    let slot = t.app.places.as_ref().unwrap().first.id;
    let doc = t.app.session.active().unwrap().id;
    let command = CommandRef::with_params("fontView.addListFilter", json!({ "name": "Earlier", "glyphs": ["n"] }));
    t.app.sent.push(Msg::Ask(Question { slot, place: "glyphs", doc, tag: "dialog", command, then: None, regrouped: None }));
    t.frames(4);
    assert!(!called(&mut t, "Add Set").is_empty());
}

/// The three dialogs in windows of every size: the form scrolls where it is higher, and the buttons stay in sight.
#[test]
fn the_buttons_of_a_dialog_stay_in_sight_in_a_small_window() {
    type Open = fn(&mut TestApp);
    let dialogs: [(&str, Open); 3] = [
        ("Add Glyphs", |t| {
            go(t, json!({"place": "glyphs", "add": true}));
            write(t, "0123456789 ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz ÄÖÜäöüß");
        }),
        ("New Smart Set", |t| {
            press(t, "New Smart Set…");
            (0..4).for_each(|_| press(t, "Add Rule"));
        }),
        ("Rename Glyphs", |t| {
            t.app.tab(TabAct::Cells { selected: ('a'..='z').map(String::from).collect(), anchor: None });
            t.app.view_changed();
            t.frames(4);
            key(t, "F2", json!({}));
        }),
    ];
    let mut wrong = Vec::new();
    for (name, open) in dialogs {
        for window in WINDOWS {
            let mut t = glyphs();
            open(&mut t);
            resize(&mut t, window);
            wrong.extend(cut_off(&mut t, window.0, &["Cancel"]).into_iter().map(|cut| format!("{name} in {window:?}: {cut}")));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_changed_set_that_the_font_refuses_keeps_its_dialog() {
    let mut t = glyphs();
    for params in [json!({"name": "Taken", "folder": "fontFilters"}), json!({"name": "Mine"})] {
        t.ok("engine.execute", json!({"command": "fontView.addSmartFilter", "params": params}));
    }
    t.frames(4);
    // The set of this computer gets the name the font has, and moves there.
    let row = called(&mut t, "Mine").pop().unwrap();
    reveal(&mut t, &json!(row));
    t.ok("ui.click", json!({"element": row, "button": "right"}));
    t.frames(4);
    press(&mut t, "Change Set…");
    press(&mut t, "Name");
    chord(&mut t, "a");
    write(&mut t, "Taken");
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
    press(&mut t, "Font");
    press(&mut t, "Save");
    assert!(reads(&t, "Change Smart Set"), "the dialog stays with its rules");
}

#[test]
fn several_glyphs_are_renamed_in_one_step_and_stay_chosen() {
    let mut t = glyphs();
    t.ok("engine.execute", json!({"command": "glyph.addGlyphs", "params": {"text": "n.alt o.alt", "onExisting": "keep"}}));
    t.frames(4);
    t.app.tab(TabAct::Cells { selected: vec!["n.alt".to_string(), "o.alt".to_string()], anchor: None });
    t.app.view_changed();
    t.frames(4);
    let before = steps(&t);
    key(&mut t, "F2", json!({}));
    t.frames(3);
    let left = |t: &TestApp, text: &str| t.frames.texts().iter().find(|run| run.text == text).unwrap().rect.left();
    assert_eq!(left(&t, "Rename Glyphs").round(), left(&t, "Find").round(), "the title stands over the words");
    write(&mut t, ".alt");
    press(&mut t, "Replace with");
    write(&mut t, ".ss01");
    assert!(reads(&t, "n.ss01") && reads(&t, "o.ss01"), "the new names show before");
    press(&mut t, "Rename 2 Glyphs");
    assert!(has(&t, "n.ss01") && has(&t, "o.ss01") && !has(&t, "n.alt"));
    assert_eq!((steps(&t), t.app.view.tabs().selected().to_vec()), (before + 1, vec!["n.ss01".to_string(), "o.ss01".to_string()]));
    assert!(called(&mut t, "Replace with").is_empty(), "the dialog closes");
}

#[test]
fn new_glyph_asks_for_one_name_and_shows_what_it_made() {
    let mut t = glyphs();
    let before = steps(&t);
    t.ok("ui.menu.invoke", json!({"command": "glyph.newGlyph"}));
    t.frames(4);
    write(&mut t, "æ");
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
    assert!(has(&t, "ae"), "a character names its glyph");
    assert_eq!((steps(&t), t.app.view.tabs().selected().to_vec()), (before + 1, vec!["ae".to_string()]));
    assert!(called(&mut t, "Add Glyph").is_empty(), "the window closes");
}

/// New Glyph is for the font it was opened in, which comes to the front with the press.
#[test]
fn new_glyph_adds_to_the_font_it_was_opened_in() {
    let mut t = glyphs();
    let own = t.app.session.active().unwrap().id;
    let run = |t: &mut TestApp, id: &str, params: Value| _ = t.ok("engine.execute", json!({"command": id, "params": params}));
    let has_ae = |t: &TestApp, id: u64| {
        let doc = t.app.session.documents().iter().find(|doc| doc.id == id);
        doc.is_some_and(|doc| doc.font.glyph("ae").is_some())
    };
    t.ok("ui.menu.invoke", json!({"command": "glyph.newGlyph"}));
    t.frames(4);
    run(&mut t, "file.new", json!({}));
    t.frames(4);
    let other = t.app.session.active().unwrap().id;
    let before = std::sync::Arc::clone(&t.app.session.active().unwrap().font);
    assert_ne!(own, other);
    write(&mut t, "æ");
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
    assert!(has_ae(&t, own));
    assert_eq!(t.app.session.active().map(|doc| doc.id), Some(own));
    let same = t.app.session.documents().iter().any(|doc| doc.id == other && std::sync::Arc::ptr_eq(&doc.font, &before));
    assert!(same, "the other font is as it was");

    // It closes with its font.
    t.ok("ui.menu.invoke", json!({"command": "glyph.newGlyph"}));
    t.frames(4);
    assert!(!called(&mut t, "Add Glyph").is_empty());
    run(&mut t, "file.close", json!({"discard": true}));
    t.frames(4);
    assert!(called(&mut t, "Add Glyph").is_empty());
}

#[test]
fn new_glyph_says_when_a_name_has_no_unicode_value() {
    let mut t = glyphs();
    t.ok("ui.menu.invoke", json!({"command": "glyph.newGlyph"}));
    t.frames(4);
    write(&mut t, "nn.alt");
    assert!(reads(&t, "nn.alt  No Unicode value"));
}
