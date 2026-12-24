//! Features, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::path::PathBuf;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::shell::embed::CloseDecision;
use egui::{PointerButton, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::Snippet;
use serde_json::{Value, json};

use crate::app::Msg;
use crate::places::testing::{drag, element, enter, font, go, key, masters, press, rect, started, steps, typed_at_the_start};
use crate::testing::TestApp;

/// The field of the line, and those of a rule.
const TEXT: &str = "Type a text to try a feature on";
const FROM: &str = "Any of these letters";
const TO: &str = "Become";

/// Code by hand with what an edit must leave alone: comments, odd spaces, a class, a lookup with a flag, a language.
const HAND: &str = "# By hand\n@Low = [n  o\th];\n\nlookup up {\n    lookupflag IgnoreMarks; # marks\n    sub n by H;\n} up;\n\nsub  o  by  H ;   # the big one\nlookupflag 0;\nscript latn;\nlanguage TRK exclude_dflt;\n  sub @Low' n by H;\n";

/// Whether an element's name or the words of a text begin with `name`, once the background work had time to end.
fn comes(t: &mut TestApp, name: &str) -> bool {
    // A text has its words as its value and no name.
    let is = |e: &Value| {
        let words = if e["role"] == "label" { &e["value"] } else { &e["label"] };
        words.as_str().is_some_and(|w| w.starts_with(name))
    };
    for _ in 0..200 {
        t.frames(1);
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        if all["elements"].as_array().unwrap().iter().any(is) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

/// The element that is called just `name`: the field of a slot, and not the letters under it.
fn exact(t: &mut TestApp, name: &str) -> String {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == name);
    found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].as_str().unwrap().to_string()
}

/// How many elements have a name that begins with `name`.
fn count(t: &mut TestApp, name: &str) -> usize {
    t.ok("ui.elements", json!({"prefix": name, "limit": 1000}))["elements"].as_array().unwrap().len()
}

/// Adds the letter `name`, for the character `code`, a low box at every weight.
fn add_letter(s: &mut Session, name: &str, code: Option<&str>) {
    let codes: Vec<&str> = code.into_iter().collect();
    s.execute("glyph.newGlyph", &json!({"name": name, "unicodes": codes})).unwrap();
    for master in masters(s) {
        s.execute("path.addRectangle", &json!({"glyph": name, "layer": master, "x": 40, "y": 0, "width": 300, "height": 400})).unwrap();
    }
}

fn run(t: &mut TestApp, command: &str, params: serde_json::Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
}

/// The window in Features with the feature `tag` chosen, which holds `code`.
fn feature(tag: &str, code: &str) -> TestApp {
    let mut t = started();
    run(&mut t, "font.features.addFeature", json!({"tag": tag, "code": code}));
    go(&mut t, json!({"place": "features"}));
    t
}

/// The code of the first feature.
fn code(t: &TestApp) -> String {
    t.app.session.font().unwrap().features.features[0].code.clone()
}

fn set(t: &mut TestApp, field: &str, text: &str) {
    let field = exact(t, field);
    t.ok("ui.set", json!({"element": field, "value": text}));
    t.frames(3);
}

/// Job 96: the shapes are drawn, one press makes the feature, another switches it off.
#[test]
fn a_set_the_font_has_shapes_for_is_added_and_switched_with_one_press_each() {
    let mut t = started();
    add_letter(&mut t.app.session, "n.sc", None);
    go(&mut t, json!({"place": "features"}));
    // With N in the font "Small Capitals From Capitals" is ready too.
    let ready = exact(&mut t, "Small Capitals");
    t.ok("ui.click", json!({"element": ready}));
    t.frames(4);
    let of = |t: &TestApp| t.app.session.font().unwrap().features.features.iter().map(|f| (f.name.clone(), f.disabled)).collect::<Vec<_>>();
    assert_eq!(of(&t), [("smcp".to_string(), false)]);
    let switch = element(&mut t, "On or off: Small Capitals");
    t.ok("ui.click", json!({"element": switch}));
    t.frames(3);
    assert_eq!(of(&t), [("smcp".to_string(), true)]);
}

/// Jobs 104 and 106: rules as code, and what they do to a text.
#[test]
fn code_one_writes_shows_what_it_changes_in_the_line() {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "font.features.addFeature", "params": {"tag": "ss01", "code": ""}}));
    go(&mut t, json!({"place": "features"}));
    set(&mut t, TEXT, "noh");
    let button = exact(&mut t, "Code");
    t.ok("ui.click", json!({"element": button}));
    t.frames(3);
    let field = element(&mut t, "Feature Code");
    t.ok("ui.set", json!({"element": field, "value": "sub n by o;"}));
    t.frames(3);
    assert_eq!(t.app.session.font().unwrap().features.features[0].code, "sub n by o;");
    assert!(comes(&mut t, "Without Stylistic Set 1"));
    assert!(comes(&mut t, "With Stylistic Set 1: one letter changes"));
}

/// The first press in the code puts the caret where it is, not after the last line.
#[test]
fn the_first_press_in_the_code_puts_the_caret_there() {
    let mut t = feature("ss01", "sub n by o;\nsub h by o;");
    let button = exact(&mut t, "Code");
    t.ok("ui.click", json!({"element": button}));
    t.frames(3);
    assert_eq!(typed_at_the_start(&mut t, "Feature Code"), "~sub n by o;\nsub h by o;");
}

#[test]
fn rules_show_as_letters_and_only_those_in_view_are_drawn() {
    let mut t = feature("calt", &format!("sub h' n by H;\n{}", "sub n by o;\n".repeat(3_000)));
    assert_eq!(count(&mut t, "(h) n → H"), 1);
    let drawn = count(&mut t, "n → o");
    assert!((1..40).contains(&drawn), "{drawn} rows");
}

#[test]
fn a_rule_is_made_by_typing_letters_seen_at_work_and_kept_as_one_step() {
    let mut t = feature("ss01", "");
    set(&mut t, TEXT, "noh");
    let before = steps(&t);
    press(&mut t, "Make a rule");
    set(&mut t, FROM, "n");
    set(&mut t, TO, "o");
    assert!(comes(&mut t, "With Stylistic Set 1: one letter changes"), "the line shows the rule before it is kept");
    assert_eq!((code(&t), steps(&t)), (String::new(), before));
    press(&mut t, "Keep the rule");
    assert!(code(&t).contains("sub n by o;"), "{}", code(&t));
    assert_eq!(steps(&t), before + 1);
    assert!(comes(&mut t, "n → o"));
}

#[test]
fn every_letter_with_a_form_of_an_ending_gets_it_at_once() {
    let mut t = started();
    for name in ["n.swsh", "o.swsh", "h.alt"] {
        run(&mut t, "glyph.newGlyph", json!({"name": name}));
    }
    run(&mut t, "font.features.addFeature", json!({"tag": "swsh", "code": ""}));
    go(&mut t, json!({"place": "features"}));
    press(&mut t, "Make a rule");
    press(&mut t, "Every letter with a form ending in");
    press(&mut t, ".swsh");
    press(&mut t, "Keep the rule");
    assert!(code(&t).contains("sub [n o] by [n.swsh o.swsh];"), "{}", code(&t));
}

#[test]
fn making_changing_and_taking_out_a_rule_leaves_every_other_byte_of_the_code() {
    let mut t = feature("calt", HAND);
    press(&mut t, "Make a rule");
    set(&mut t, FROM, "h");
    set(&mut t, TO, "n");
    press(&mut t, "Keep the rule");
    let made = code(&t);
    assert!(made.contains("sub h by n;"), "{made}");
    // What was there stands in the same order, with the new lines between.
    let mut lines = made.lines();
    assert!(HAND.lines().all(|old| lines.any(|new| new == old)), "{made}");
    press(&mut t, "h → n");
    press(&mut t, "Take out");
    assert_eq!(code(&t), HAND);

    press(&mut t, "o → H");
    press(&mut t, "Change…");
    set(&mut t, TO, "n");
    press(&mut t, "Keep the rule");
    let changed = HAND.replace("by  H ;", "by  n ;");
    assert_eq!(code(&t), changed);

    press(&mut t, "(@Low) n → H");
    press(&mut t, "Take out");
    assert_eq!(code(&t), changed.replace("  sub @Low' n by H;\n", ""));
}

#[test]
fn a_rule_runs_before_another_and_goes_by_a_key() {
    let mut t = feature("calt", "sub h' n by H;\nsub h' o by n;\n");
    press(&mut t, "(h) o → n");
    press(&mut t, "Run earlier");
    assert_eq!(code(&t), "sub h' o by n;\nsub h' n by H;\n");
    key(&mut t, "Escape", json!({}));
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "Delete", json!({}));
    t.frames(3);
    assert_eq!(code(&t), "sub h' n by H;\n");
}

#[test]
fn a_rule_the_app_wrote_is_taken_over_when_a_change_of_it_is_kept() {
    let mut t = started();
    add_letter(&mut t.app.session, "n.sc", None);
    run(&mut t, "font.features.addFeature", json!({"tag": "smcp", "automatic": true}));
    go(&mut t, json!({"place": "features"}));
    let (was, before) = (code(&t), steps(&t));
    press(&mut t, "n → n.sc");
    assert_eq!((count(&mut t, "Take over"), count(&mut t, "Take out")), (1, 0));
    press(&mut t, "Change…");
    set(&mut t, TO, "o");
    press(&mut t, "Take over and keep");
    let entry = &t.app.session.font().unwrap().features.features[0];
    assert!(!entry.automatic);
    assert_eq!((entry.code.clone(), steps(&t)), (was.replace("n.sc", "o"), before + 1));
}

#[test]
fn a_place_in_the_code_chooses_its_rule() {
    let mut t = feature("calt", "sub h' n by H;\nsub h' o by n;");
    let button = exact(&mut t, "Code");
    t.ok("ui.click", json!({"element": button}));
    t.frames(3);
    assert_eq!(count(&mut t, "Take out"), 0);
    // The middle of the field lies under the last line, so the caret goes to the end.
    let field = element(&mut t, "Feature Code");
    t.ok("ui.click", json!({"element": field}));
    t.frames(4);
    press(&mut t, "Take out");
    assert_eq!(code(&t).trim_end(), "sub h' n by H;");
}

#[test]
fn a_rule_can_be_for_one_language_the_font_names() {
    let mut t = started();
    run(&mut t, "font.features.addPrefix", json!({"name": "Languages", "code": "languagesystem DFLT dflt;\nlanguagesystem latn TRK;"}));
    run(&mut t, "font.features.addFeature", json!({"tag": "locl", "code": ""}));
    go(&mut t, json!({"place": "features"}));
    press(&mut t, "Make a rule");
    set(&mut t, FROM, "n");
    set(&mut t, TO, "o");
    press(&mut t, "For which language");
    press(&mut t, "Turkish");
    press(&mut t, "Keep the rule");
    let code = code(&t);
    let at = |what: &str| code.find(what).unwrap_or_else(|| panic!("no `{what}` in {code}"));
    assert!(at("script latn;") < at("language TRK") && at("language TRK") < at("sub n by o;"), "{code}");
}

/// Shared code stands before the features in the font, and in Features only once one chooses it.
#[test]
fn a_feature_shows_when_the_chosen_one_is_removed() {
    let mut t = started();
    run(&mut t, "font.features.addPrefix", json!({"name": "Languages", "code": "languagesystem DFLT dflt;"}));
    for tag in ["ss01", "calt"] {
        run(&mut t, "font.features.addFeature", json!({"tag": tag, "code": ""}));
    }
    go(&mut t, json!({"place": "features"}));
    press(&mut t, "Contextual Alternates calt");
    let button = exact(&mut t, "Remove");
    t.ok("ui.click", json!({"element": button}));
    t.frames(4);
    assert_eq!(t.app.session.font().unwrap().features.features.len(), 1);
    assert_eq!(count(&mut t, "Make a rule"), 1);
}

#[test]
fn letters_that_join_are_typed_plainly_and_get_their_forms() {
    let mut t = started();
    for (name, code) in [("beh-ar", Some("0628")), ("alef-ar", Some("0627")), ("beh-ar.init", None), ("alef-ar.fina", None), ("beh_alef-ar", None)] {
        add_letter(&mut t.app.session, name, code);
    }
    for (tag, code) in [("rlig", ""), ("init", "sub beh-ar by beh-ar.init;"), ("fina", "sub alef-ar by alef-ar.fina;")] {
        run(&mut t, "font.features.addFeature", json!({"tag": tag, "code": code}));
    }
    go(&mut t, json!({"place": "features"}));
    // The preview font is there when the line knows what the feature changes.
    assert!(comes(&mut t, "With Required Ligatures: nothing changes"));
    press(&mut t, "Make a rule");
    press(&mut t, "Several letters become one");
    set(&mut t, "Letters", "با");
    press(&mut t, "Become: beh_alef-ar");
    press(&mut t, "Keep the rule");
    assert!(code(&t).contains("sub beh-ar.init alef-ar.fina by beh_alef-ar;"), "{}", code(&t));
}

#[test]
fn a_set_gets_the_name_apps_show() {
    let mut t = feature("ss01", "sub n by o;");
    enter(&mut t, "The name apps show", "Round n");
    assert_eq!(t.app.session.font().unwrap().features.features[0].labels[0].value, "Round n");
}

/// Features over a font whose code is one line that includes `caps.fea`, which holds `code`, in a folder of its own.
fn including(name: &str, code: &str) -> (TestApp, PathBuf) {
    let folder = std::env::temp_dir().join(format!("glyphcraft-included-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("caps.fea"), code).unwrap();
    let mut s = font();
    add_letter(&mut s, "n.sc", None);
    s.edit("an included file", |font| {
        std::sync::Arc::make_mut(&mut font.features).prefixes.push(Snippet { code: "include(caps.fea);".into(), ..Snippet::default() });
        Ok(())
    })
    .unwrap();
    let with_file = s.font().unwrap().clone();
    let mut t = started();
    t.app.session = Session::new();
    t.app.session.add_document(with_file, Some(folder.join("Test.glyphcraft"))).unwrap();
    t.frames(2);
    go(&mut t, json!({"place": "features", "glyph": "n"}));
    assert!(comes(&mut t, "Small Capitals smcp, from a file"));
    (t, folder)
}

/// The code of many UFOs is a list of files.
#[test]
fn features_of_included_files_are_listed_as_such_and_not_offered_again() {
    let (mut t, folder) = including("listed", "feature smcp { sub n by n.sc; } smcp;");
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    assert!(all["elements"].as_array().unwrap().iter().all(|e| e["label"] != "Small Capitals"), "it is not offered as well");
    assert_eq!(count(&mut t, "Included files"), 1, "the shared code without a name has one to read");
    set(&mut t, TEXT, "noh");
    press(&mut t, "Small Capitals smcp, from a file");
    assert!(comes(&mut t, "With Small Capitals: one letter changes"));
    let _ = std::fs::remove_dir_all(&folder);
}

/// Faults 4, 5 and 7 of the first hour with a font whose code is ten files.
#[test]
fn the_text_of_an_included_file_is_changed_seen_at_work_and_written_when_the_answer_says_so() {
    let was = "# By hand\r\nfeature smcp { sub n by n.sc; } smcp;\r\n";
    let (mut t, folder) = including("changed", was);
    let file = folder.join("caps.fea");
    let on_disk = || std::fs::read_to_string(&file).unwrap();
    set(&mut t, TEXT, "noh");
    press(&mut t, "Small Capitals smcp, from a file");
    press(&mut t, "Show that code");
    let field = element(&mut t, "Feature Code");
    t.ok("ui.set", json!({"element": field, "value": "# By hand\nfeature smcp { sub [n o] by [n.sc n.sc]; } smcp;\n"}));
    t.frames(3);
    assert_eq!((t.app.session.active().unwrap().modified(), on_disk()), (true, was.to_string()));
    element(&mut t, "caps.fea, not written");
    press(&mut t, "Small Capitals smcp, from a file");
    assert!(comes(&mut t, "With Small Capitals: 2 letters change"), "the letters follow the text before it is written");

    for (answer, changed) in [("Font Only", true), ("Write", false)] {
        t.app.sent.push(Msg::run("file.save", json!({})));
        t.frames(4);
        assert_eq!(on_disk(), was, "nothing is written before the answer");
        let button = exact(&mut t, answer);
        t.ok("ui.click", json!({"element": button}));
        t.frames(4);
        assert_eq!(t.app.session.active().unwrap().modified(), changed, "{answer}");
    }
    assert_eq!(on_disk(), "# By hand\r\nfeature smcp { sub [n o] by [n.sc n.sc]; } smcp;\r\n");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Types `words` into the text of `caps.fea` and stays in the field, so only the window has them.
fn type_in_file(t: &mut TestApp, words: &str) {
    press(t, "Small Capitals smcp, from a file");
    press(t, "Show that code");
    let field = element(t, "Feature Code");
    t.ok("ui.click", json!({"element": field}));
    t.frames(4);
    t.ok("ui.text", json!({"text": words}));
    t.frames(4);
    assert!(!t.app.view.typed_files.is_empty());
    assert!(t.app.session.documents().iter().all(|doc| !doc.modified()), "the document has no word of it yet");
}

/// Cmd+S while one types: the question comes, and Write writes what stands in the field.
#[test]
fn a_save_while_one_types_in_an_included_file_has_what_is_typed() {
    let was = "# By hand\nfeature smcp { sub n by n.sc; } smcp;\n";
    let (mut t, folder) = including("typing", was);
    let on_disk = || std::fs::read_to_string(folder.join("caps.fea")).unwrap();
    type_in_file(&mut t, "# typed");
    t.app.sent.push(Msg::run("file.save", json!({})));
    t.frames(4);
    assert_eq!(on_disk(), was, "nothing is written before the answer");
    let button = exact(&mut t, "Write");
    t.ok("ui.click", json!({"element": button}));
    t.frames(4);
    assert!(on_disk().contains("# typed"), "{}", on_disk());
    assert!(!t.app.session.active().unwrap().modified());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn what_is_typed_in_an_included_file_goes_to_its_own_document_when_another_one_shows() {
    let (mut t, folder) = including("typing-new", "# By hand\nfeature smcp { sub n by n.sc; } smcp;\n");
    let first = t.app.session.active().unwrap().id;
    type_in_file(&mut t, "# typed");
    t.app.sent.push(Msg::run("file.new", json!({})));
    t.frames(4);
    go(&mut t, json!({"place": "features"}));
    assert_ne!(t.app.session.active().unwrap().id, first);
    for doc in t.app.session.documents() {
        let typed = doc.changed_includes().iter().any(|(_, text)| text.contains("# typed"));
        assert_eq!(typed, doc.id == first, "{}", doc.title);
    }
    assert!(t.app.view.typed_files.is_empty());
    let _ = std::fs::remove_dir_all(&folder);
}

/// The question that is open, as `ui.inspect` reports it.
fn question(t: &TestApp) -> Value {
    crate::app::file_questions::state(&t.app)
}

fn answer(t: &mut TestApp, answer: &str) {
    t.app.run_now(Msg::Shell(CommandRef::with_params("window.fileQuestion", json!({"answer": answer}))), false).unwrap();
    t.frames(4);
}

/// Runs `command` as a person does, without waiting for a frame.
fn fire(t: &mut TestApp, command: &str, params: Value) {
    t.app.sent.push(Msg::run(command, params));
    t.app.drain();
}

#[test]
fn a_text_its_file_refuses_stops_save_close_and_quit_until_one_goes_on_without_it() {
    let (mut t, folder) = including("refused", "# By hand\nfeature smcp { sub n by n.sc; } smcp;\n");
    let id = t.app.session.active().unwrap().id;
    type_in_file(&mut t, "# typed");
    std::fs::remove_file(folder.join("caps.fea")).unwrap();
    let saved = folder.join("Test.glyphcraft");
    for command in ["file.save", "file.close", "app.quit"] {
        match command {
            "file.save" => fire(&mut t, command, json!({})),
            "file.close" => assert!(crate::app::close::fired(&mut t.app, &CommandRef::with_params(command, json!({})))),
            _ => assert!(matches!(crate::app::close::close_requested(&mut t.app), CloseDecision::Hold)),
        }
        let asked = question(&t);
        assert_eq!((&asked["kind"], &asked["command"], &asked["texts"][0]["name"]), (&json!("typed"), &json!(command), &json!("caps.fea")));
        assert!(asked["texts"][0]["why"].as_str().is_some_and(|why| !why.is_empty()), "{asked}");
        answer(&mut t, "cancel");
        assert!(t.app.view.typed_files.holds(id, "caps.fea"), "{command}");
        assert!(!saved.exists() && t.app.session.documents().len() == 1, "{command}");
    }
    fire(&mut t, "file.save", json!({}));
    answer(&mut t, "proceed");
    assert!(t.app.view.typed_files.is_empty() && saved.exists());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_refused_text_is_taken_once_its_file_can_be_changed_again() {
    let was = "# By hand\nfeature smcp { sub n by n.sc; } smcp;\n";
    let (mut t, folder) = including("taken", was);
    type_in_file(&mut t, "# typed");
    std::fs::remove_file(folder.join("caps.fea")).unwrap();
    fire(&mut t, "file.save", json!({}));
    answer(&mut t, "cancel");
    std::fs::write(folder.join("caps.fea"), was).unwrap();
    fire(&mut t, "file.save", json!({}));
    assert_eq!(question(&t)["kind"], "includes", "the document has it, and asks before it is written");
    assert!(t.app.view.typed_files.is_empty());
    answer(&mut t, "proceed");
    assert!(std::fs::read_to_string(folder.join("caps.fea")).unwrap().contains("# typed"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_text_whose_file_the_code_stops_including_shows_until_it_is_discarded() {
    let (mut t, folder) = including("gone", "feature smcp { sub n by n.sc; } smcp;\n");
    let id = t.app.session.active().unwrap().id;
    type_in_file(&mut t, "# typed");
    run(&mut t, "font.features.setCode", json!({"kind": "prefix", "name": "", "index": 0, "code": "# none"}));
    assert!(comes(&mut t, "caps.fea, not kept"));
    assert!(t.app.view.typed_files.holds(id, "caps.fea"));
    let discard = exact(&mut t, "Discard");
    t.ok("ui.click", json!({"element": discard}));
    t.frames(4);
    assert!(t.app.view.typed_files.is_empty());
    assert_eq!(count(&mut t, "caps.fea"), 0);
    let _ = std::fs::remove_dir_all(&folder);
}

/// Types `words` into the code of the chosen entry and stays in the field, so only the window has them.
fn type_in_code(t: &mut TestApp, words: &str) {
    let button = exact(t, "Code");
    t.ok("ui.click", json!({"element": button}));
    t.frames(3);
    let field = element(t, "Feature Code");
    t.ok("ui.click", json!({"element": field}));
    t.frames(4);
    t.ok("ui.text", json!({"text": words}));
    t.frames(4);
    assert!(t.app.view.font_info.features.draft.is_some());
    assert!(!code(t).contains(words), "the font has no word of it yet");
}

/// Where a test saves a font.
fn saved_as(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("glyphcraft-{name}-{}.glyphcraft", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

/// Also over code that came from elsewhere while one typed, which undo brings back.
#[test]
fn a_save_while_one_types_in_an_entry_has_what_is_typed() {
    let mut t = feature("ss01", "sub n by o;");
    type_in_code(&mut t, "# typed");
    t.app.session.execute("font.features.setCode", &json!({"kind": "feature", "name": "ss01", "code": "sub h by o;"})).unwrap();
    let path = saved_as("typed-entry");
    fire(&mut t, "file.saveAs", json!({"path": path}));
    assert_eq!(question(&t)["open"], false);
    let mut saved = Session::new();
    saved.execute("file.open", &json!({"path": path})).unwrap();
    assert!(saved.font().unwrap().features.features[0].code.contains("# typed"));
    assert!(t.app.view.font_info.features.draft.is_none());
    run(&mut t, "edit.undo", json!({}));
    assert_eq!(code(&t), "sub h by o;");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn what_is_typed_in_an_entry_goes_to_its_own_document_and_not_to_the_same_entry_of_another() {
    let mut t = feature("ss01", "sub n by o;");
    type_in_code(&mut t, "# typed");
    t.app.sent.push(Msg::run("file.new", json!({})));
    t.frames(4);
    run(&mut t, "font.features.addFeature", json!({"tag": "ss01", "code": "sub h by o;"}));
    go(&mut t, json!({"place": "features"}));
    t.frames(4);
    let codes: Vec<String> = t.app.session.documents().iter().map(|doc| doc.font.features.features[0].code.to_string()).collect();
    assert!(codes[0].contains("# typed"), "{codes:?}");
    assert_eq!(codes[1], "sub h by o;");
    assert!(t.app.view.font_info.features.draft.is_none());
}

#[test]
fn what_is_typed_in_an_entry_that_went_away_is_asked_about_before_a_save() {
    let mut t = feature("ss01", "sub n by o;");
    type_in_code(&mut t, "# typed");
    t.app.session.execute("font.features.remove", &json!({"entries": [{"kind": "feature", "name": "ss01"}]})).unwrap();
    let path = saved_as("typed-gone");
    for go_on in ["cancel", "proceed"] {
        fire(&mut t, "file.saveAs", json!({"path": path}));
        let asked = question(&t);
        assert_eq!((&asked["kind"], &asked["texts"][0]["name"]), (&json!("typed"), &json!("ss01")), "{asked}");
        assert!(!path.exists());
        answer(&mut t, go_on);
    }
    assert!(path.exists());
    let features = &t.app.view.font_info.features;
    assert!(features.draft.is_none() && features.left.is_empty());
    let _ = std::fs::remove_file(&path);
}

/// Save in the close question, then Font Only: the font is saved, and the message says what still keeps it open.
#[test]
fn a_font_whose_included_files_were_not_written_stays_open_and_the_message_names_them() {
    let (mut t, folder) = including("close", "feature smcp { sub n by n.sc; } smcp;\n");
    run(&mut t, "font.features.setIncluded", json!({"include": "caps.fea", "code": "feature smcp { sub o by n.sc; } smcp;\n"}));
    let app = &mut t.app;
    assert!(crate::app::close::fired(app, &CommandRef::with_params("file.close", json!({}))));
    app.closing.from_window = true;
    app.sent.push(Msg::Shell(CommandRef::with_params("window.closePrompt", json!({"answer": "save"}))));
    app.drain();
    app.run_now(Msg::Shell(CommandRef::with_params("window.fileQuestion", json!({"answer": "fontOnly"}))), false).unwrap();
    assert!(app.status.starts_with("changes in the files that `"), "{}", app.status);
    assert!(!app.closing.is_open() && app.session.active().unwrap().modified());
    let _ = std::fs::remove_dir_all(&folder);
}

fn names(t: &TestApp, kind: &str) -> Vec<String> {
    let features = &t.app.session.font().unwrap().features;
    let group = if kind == "class" { &features.classes } else { &features.features };
    group.iter().map(|e| e.name.clone()).collect()
}

/// Types over what the field with the keyboard holds, and enters it.
fn type_name(t: &mut TestApp, name: &str) {
    t.frames(6);
    element(t, "New name");
    t.ok("ui.text", json!({"text": name}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
}

#[test]
fn a_list_of_letters_is_made_with_the_plus_and_renamed_in_its_row_with_the_code_that_uses_it() {
    let mut t = feature("ss01", "sub @Low by H;");
    press(&mut t, "Add a list");
    type_name(&mut t, "Low");
    assert_eq!(names(&t, "class"), ["Low"]);
    let before = steps(&t);
    let row = element(&mut t, "Low Low");
    t.ok("ui.click", json!({"element": row, "count": 2}));
    t.frames(8);
    type_name(&mut t, "Small");
    assert_eq!((names(&t, "class"), code(&t)), (vec!["Small".to_string()], "sub @Small by H;".to_string()));
    assert_eq!(steps(&t), before + 1);
    assert_eq!(count(&mut t, "New name"), 0, "the field is gone");
}

#[test]
fn features_are_put_in_order_by_dragging_and_by_a_key() {
    let mut t = started();
    for tag in ["ss01", "ss02", "ss03"] {
        run(&mut t, "font.features.addFeature", json!({"tag": tag, "code": "sub n by o;"}));
    }
    go(&mut t, json!({"place": "features"}));
    let before = steps(&t);
    let (from, to) = (rect(&mut t, "Stylistic Set 1 ss01"), rect(&mut t, "Stylistic Set 3 ss03"));
    drag(&mut t, PointerButton::Primary, from.left_center() + vec2(20.0, 0.0), to.left_bottom() + vec2(20.0, -2.0));
    assert_eq!(names(&t, "feature"), ["ss02", "ss03", "ss01"]);
    key(&mut t, "ArrowUp", json!({"alt": true}));
    assert_eq!(names(&t, "feature"), ["ss02", "ss01", "ss03"], "the dragged one is chosen");
    assert_eq!(steps(&t), before + 2);
}

#[test]
fn what_new_letters_put_out_of_date_is_updated_with_one_press() {
    let mut t = started();
    add_letter(&mut t.app.session, "n.sc", None);
    run(&mut t, "font.features.update", json!({}));
    add_letter(&mut t.app.session, "o.sc", None);
    go(&mut t, json!({"place": "features"}));
    assert!(comes(&mut t, "Update all"));
    let before = steps(&t);
    press(&mut t, "Update all");
    let font = t.app.session.font().unwrap();
    assert!(font.features.features.iter().any(|f| f.name == "smcp" && f.code.contains("o.sc")));
    assert_eq!(steps(&t), before + 1);
}

#[test]
fn a_right_click_turns_several_off_at_once_and_the_search_finds_by_any_name() {
    let mut t = started();
    for tag in ["ss01", "smcp"] {
        run(&mut t, "font.features.addFeature", json!({"tag": tag, "code": "sub n by o;"}));
    }
    run(&mut t, "font.features.addClass", json!({"name": "Low", "code": "n o"}));
    go(&mut t, json!({"place": "features"}));
    press(&mut t, "Stylistic Set 1 ss01");
    let before = steps(&t);
    let other = element(&mut t, "Small Capitals smcp");
    t.ok("ui.click", json!({"element": other, "mods": ["cmd"]}));
    t.frames(6);
    t.ok("ui.click", json!({"element": other, "button": "right"}));
    t.frames(6);
    press(&mut t, "Turn off");
    assert!(t.app.session.font().unwrap().features.features.iter().all(|f| f.disabled));
    assert_eq!(steps(&t), before + 1);
    for (text, found) in [("small cap", "Small Capitals smcp"), ("SS01", "Stylistic Set 1 ss01"), ("@low", "Low Low")] {
        set(&mut t, "Find a feature", text);
        let rows = ["Small Capitals smcp", "Stylistic Set 1 ss01", "Low Low"].map(|row| (row, count(&mut t, row)));
        assert_eq!(rows.into_iter().filter(|(_, n)| *n > 0).map(|(row, _)| row).collect::<Vec<_>>(), [found], "{text}");
    }
}

/// The window in Features with letters that join and an empty Standard Ligatures.
fn ligatures() -> TestApp {
    let mut t = started();
    for (name, code) in [("f", Some("0066")), ("i", Some("0069")), ("underscore", Some("005F")), ("f_i", None)] {
        add_letter(&mut t.app.session, name, code);
    }
    run(&mut t, "font.features.addFeature", json!({"tag": "liga", "code": ""}));
    go(&mut t, json!({"place": "features"}));
    t
}

#[test]
fn a_feature_typed_by_its_tag_is_the_one_that_is_added() {
    let mut t = started();
    go(&mut t, json!({"place": "features"}));
    press(&mut t, "Add a feature");
    enter(&mut t, "Search features", "liga");
    t.frames(3);
    let names: Vec<String> = t.app.session.font().unwrap().features.features.iter().map(|f| f.name.clone()).collect();
    assert_eq!(names, ["liga"]);
}

/// The kind of rule gives its first field the keyboard, and a letter is typed there by its name.
#[test]
fn a_ligature_is_made_by_typing_its_letters_and_its_name() {
    let mut t = ligatures();
    press(&mut t, "Make a rule");
    press(&mut t, "Several letters become one");
    t.ok("ui.text", json!({"text": "fi"}));
    t.frames(3);
    set(&mut t, TO, "f_i");
    press(&mut t, "Keep the rule");
    assert!(code(&t).contains("sub f i by f_i;"), "{}", code(&t));
}

#[test]
fn a_joined_letter_gets_the_name_standard_ligatures_go_by_in_one_step() {
    let mut t = ligatures();
    let before = steps(&t);
    press(&mut t, "Rename to fi");
    let font = t.app.session.font().unwrap();
    assert!(font.glyph("fi").is_some() && font.glyph("f_i").is_none());
    let liga = &font.features.features[0];
    assert!(liga.automatic && liga.code.contains("sub f i by fi;"), "{}", liga.code);
    assert_eq!((steps(&t), count(&mut t, "Rename to")), (before + 1, 0));
}

#[test]
fn escape_with_nothing_open_stays_in_features() {
    let mut t = feature("ss01", "sub n by o;");
    key(&mut t, "Escape", json!({}));
    assert!(comes(&mut t, "Make a rule"));
}
