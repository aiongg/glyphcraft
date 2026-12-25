//! Features, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::path::PathBuf;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::shell::embed::CloseDecision;
use egui::{PointerButton, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::Snippet;
use serde_json::{Value, json};

use crate::app::{GlyphCraftApp, Msg, ViewMsg};
use crate::places::testing::{drag, element, enter, font, go, key, masters, press, rect, started, steps, typed_at_the_start};
use crate::shell::font_info_tabs::{EntryKey, EntryKind, FeatureDraft, show_code};
use crate::testing::TestApp;

/// The field of the line, and those of a rule.
const TEXT: &str = "Sample text";
const FROM: &str = "Glyphs";
const TO: &str = "Result";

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

/// The element that is called just `name`, and not one whose name only begins so.
fn exact(t: &mut TestApp, name: &str) -> String {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == name);
    found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].as_str().unwrap().to_string()
}

/// How many elements have a name that begins with `name`.
fn count(t: &mut TestApp, name: &str) -> usize {
    t.ok("ui.elements", json!({"prefix": name, "limit": 1000}))["elements"].as_array().unwrap().len()
}

/// Draws the letter `name`, for the character `code`, as a low box at every weight; the font gets it if it lacks it.
fn add_letter(s: &mut Session, name: &str, code: Option<&str>) {
    let codes: Vec<&str> = code.into_iter().collect();
    if s.font().unwrap().glyph(name).is_none() {
        s.execute("glyph.newGlyph", &json!({"name": name, "unicodes": codes})).unwrap();
    }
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

/// The field called just `name`, or what is no field and has that name: a list, a button.
fn control(t: &mut TestApp, name: &str, field: bool) -> String {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let is = |e: &&Value| e["label"] == name && e["role"].as_str().is_some_and(|role| role.ends_with("Input")) == field;
    let found = all["elements"].as_array().unwrap().iter().find(is);
    found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].as_str().unwrap().to_string()
}

/// Types `text` into the field called `field`.
fn set(t: &mut TestApp, field: &str, text: &str) {
    let field = control(t, field, true);
    t.ok("ui.set", json!({"element": field, "value": text}));
    t.frames(3);
}

/// Presses what is called just `name`.
fn click(t: &mut TestApp, name: &str) {
    let id = exact(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Selects the rule called `name` by its row: a press on its glyphs edits the rule.
fn select(t: &mut TestApp, name: &str) {
    let row = rect(t, name);
    t.ok("ui.click", json!({"x": row.left() + 20.0, "y": row.center().y}));
    t.frames(4);
}

fn make(t: &mut TestApp, kind: &str) {
    press(t, "Add Rule");
    press(t, "Kind of rule");
    press(t, kind);
}

/// An exception before a plain rule does nothing by itself: the window says so and mends it with one press.
#[test]
fn an_exception_without_effect_is_said_and_mended_with_one_press() {
    let mut t = feature("calt", "ignore sub n' o;\nsub n by h;\n");
    set(&mut t, TEXT, "nonh");
    assert!(comes(&mut t, "On: h o h h"));
    assert_eq!(count(&mut t, "Apply to These Rules"), 0, "the row alone only marks it");
    select(&mut t, "(n) o =");
    assert!(comes(&mut t, "No effect: other rules still replace these glyphs"));
    let before = steps(&t);
    press(&mut t, "Apply to These Rules");
    assert_eq!((code(&t), steps(&t)), ("ignore sub n' o;\nsub n' by h;\n".to_string(), before + 1));
    assert!(comes(&mut t, "On: n o h h"));
    assert_eq!(count(&mut t, "Apply to These Rules"), 0);

    // The same two rules made here need no repair.
    let mut t = feature("calt", "");
    set(&mut t, TEXT, "nonh");
    make(&mut t, "Keep in Context");
    set(&mut t, "Unchanged", "n");
    set(&mut t, "After", "o");
    press(&mut t, "Add Rule");
    make(&mut t, "Replace Glyph");
    set(&mut t, FROM, "n");
    set(&mut t, TO, "h");
    press(&mut t, "Add Rule");
    assert!(comes(&mut t, "On: n o h h"), "{}", code(&t));
}

/// Job 96: the shapes are drawn, one press makes the feature, another switches it off.
#[test]
fn a_set_the_font_has_shapes_for_is_added_and_switched_with_one_press_each() {
    let mut t = started();
    add_letter(&mut t.app.session, "n.sc", None);
    go(&mut t, json!({"place": "features"}));
    // With N in the font "Small Capitals From Capitals" is ready too.
    click(&mut t, "Small Capitals");
    let of = |t: &TestApp| t.app.session.font().unwrap().features.features.iter().map(|f| (f.name.clone(), f.disabled)).collect::<Vec<_>>();
    assert_eq!(of(&t), [("smcp".to_string(), false)]);
    click(&mut t, "Exported");
    assert_eq!(of(&t), [("smcp".to_string(), true)]);
}

/// Jobs 104 and 106: rules as code, and what they do to a text.
#[test]
fn code_one_writes_shows_what_it_changes_in_the_line() {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "font.features.addFeature", "params": {"tag": "ss01", "code": ""}}));
    go(&mut t, json!({"place": "features"}));
    set(&mut t, TEXT, "noh");
    click(&mut t, "Code");
    let field = element(&mut t, "Feature Code");
    t.ok("ui.set", json!({"element": field, "value": "sub n by o;"}));
    t.frames(3);
    assert_eq!(t.app.session.font().unwrap().features.features[0].code, "sub n by o;");
    assert!(comes(&mut t, "Off: n o h"));
    assert!(comes(&mut t, "On: o o h"));
}

#[test]
fn a_feature_that_is_not_exported_shows_what_it_would_do() {
    let mut t = feature("ss01", "sub n by o;");
    run(&mut t, "font.features.setDisabled", json!({"entries": [{"kind": "feature", "name": "ss01"}], "disabled": true}));
    set(&mut t, TEXT, "noh");
    assert!(comes(&mut t, "On: o o h"));
}

/// T gives the keyboard to the sample text, and the line follows the typing before anything is entered.
#[test]
fn the_line_follows_the_sample_text_as_it_is_typed() {
    let mut t = feature("ss01", "sub n by o;");
    key(&mut t, "T", json!({}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "noh"}));
    t.frames(3);
    assert!(comes(&mut t, "On: o o h"));
}

/// The first press in the code puts the caret where it is, not after the last line.
#[test]
fn the_first_press_in_the_code_puts_the_caret_there() {
    let mut t = feature("ss01", "sub n by o;\nsub h by o;");
    click(&mut t, "Code");
    assert_eq!(typed_at_the_start(&mut t, "Feature Code"), "~sub n by o;\nsub h by o;");
}

/// What the code field shows while one types.
fn typed(t: &mut TestApp, text: &str) -> String {
    t.ok("ui.text", json!({"text": text}));
    t.frames(6);
    code_field(t)
}

fn code_field(t: &mut TestApp) -> String {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let field = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Feature Code");
    field.unwrap_or_else(|| panic!("no code in {all}"))["value"].as_str().unwrap().to_string()
}

/// The row of the completion list that offers `name`: its left and right end and its middle.
fn offered(t: &mut TestApp, name: &str) -> Option<[f64; 3]> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let is = |e: &&Value| e["label"] == name && e["role"].as_str().is_some_and(|role| role.to_lowercase().contains("option"));
    let rect = all["elements"].as_array().unwrap().iter().find(is)?["rect"].clone();
    let side = |i: usize| rect[i].as_f64().unwrap();
    Some([side(0), side(2), (side(1) + side(3)) / 2.0])
}

/// Return behind a whole name begins a new line, although other names begin like it.
#[test]
fn return_after_a_whole_name_begins_a_new_line() {
    let mut t = feature("ss01", "");
    add_letter(&mut t.app.session, "o.alt", None);
    click(&mut t, "Code");
    let field = element(&mut t, "Feature Code");
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    assert_eq!(typed(&mut t, "sub n by o"), "sub n by o");
    assert!(offered(&mut t, "o.alt").is_none(), "the name is there");
    key(&mut t, "Return", json!({}));
    assert_eq!(typed(&mut t, "x"), "sub n by o\nx");
}

/// The list is as wide as the field. A press beside its names is one that wants it gone.
#[test]
fn a_press_beside_the_names_of_the_list_leaves_the_code_alone() {
    let mut t = feature("ss01", "");
    add_letter(&mut t.app.session, "o.alt", None);
    click(&mut t, "Code");
    let field = element(&mut t, "Feature Code");
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    typed(&mut t, "sub n by o.");
    let [_, right, y] = offered(&mut t, "o.alt").expect("the list");
    t.ok("ui.click", json!({"x": right - 12.0, "y": y}));
    t.frames(4);
    assert_eq!(code_field(&mut t), "sub n by o.");
    assert!(offered(&mut t, "o.alt").is_none(), "the list is closed");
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
    press(&mut t, "Add Rule");
    set(&mut t, FROM, "n");
    set(&mut t, TO, "o");
    assert!(comes(&mut t, "On: o o h"), "the line shows the rule before it is kept");
    assert_eq!((code(&t), steps(&t)), (String::new(), before));
    press(&mut t, "Add Rule");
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
    press(&mut t, "Add Rule");
    press(&mut t, "All glyphs with ending");
    press(&mut t, ".swsh");
    press(&mut t, "Add Rule");
    assert!(code(&t).contains("sub [n o] by [n.swsh o.swsh];"), "{}", code(&t));
}

#[test]
fn making_changing_and_taking_out_a_rule_leaves_every_other_byte_of_the_code() {
    let mut t = feature("calt", HAND);
    press(&mut t, "Add Rule");
    set(&mut t, FROM, "h");
    set(&mut t, TO, "n");
    press(&mut t, "Add Rule");
    let made = code(&t);
    assert!(made.contains("sub h by n;"), "{made}");
    // What was there stands in the same order, with the new lines between.
    let mut lines = made.lines();
    assert!(HAND.lines().all(|old| lines.any(|new| new == old)), "{made}");
    select(&mut t, "h → n");
    key(&mut t, "Delete", json!({}));
    t.frames(3);
    assert_eq!(code(&t), HAND);

    press(&mut t, "Edit Rule: o → H");
    set(&mut t, TO, "n");
    press(&mut t, "Change Rule");
    let changed = HAND.replace("by  H ;", "by  n ;");
    assert_eq!(code(&t), changed);

    select(&mut t, "(@Low) n → H");
    key(&mut t, "Delete", json!({}));
    t.frames(3);
    assert_eq!(code(&t), changed.replace("  sub @Low' n by H;\n", ""));
}

#[test]
fn a_rule_runs_before_another_and_goes_by_a_key() {
    let mut t = feature("calt", "sub h' n by H;\nsub h' o by n;\n");
    select(&mut t, "(h) o → n");
    key(&mut t, "ArrowUp", json!({"alt": true}));
    t.frames(3);
    assert_eq!(code(&t), "sub h' o by n;\nsub h' n by H;\n");
    key(&mut t, "Escape", json!({}));
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "Delete", json!({}));
    t.frames(3);
    assert_eq!(code(&t), "sub h' n by H;\n");
}

/// The rule one moves stays the chosen one, so the same key moves it further.
#[test]
fn a_rule_that_moved_is_moved_on_by_the_same_key() {
    let mut t = feature("calt", "sub h' n by H;\nsub h' o by n;\nsub h' h by o;\n");
    select(&mut t, "(h) n → H");
    for _ in 0..2 {
        key(&mut t, "ArrowDown", json!({"alt": true}));
        t.frames(3);
    }
    assert_eq!(code(&t), "sub h' o by n;\nsub h' h by o;\nsub h' n by H;\n");
}

#[test]
fn a_rule_the_app_wrote_is_taken_over_when_a_change_of_it_is_kept() {
    let mut t = started();
    add_letter(&mut t.app.session, "n.sc", None);
    run(&mut t, "font.features.addFeature", json!({"tag": "smcp", "automatic": true}));
    go(&mut t, json!({"place": "features"}));
    let (was, before) = (code(&t), steps(&t));
    assert_eq!((count(&mut t, "Turn Off Automatic Update"), count(&mut t, "Delete Rule")), (1, 0));
    let row = element(&mut t, "n → n.sc");
    t.ok("ui.click", json!({"element": row, "count": 2}));
    t.frames(4);
    set(&mut t, TO, "o");
    press(&mut t, "Change Rule");
    let entry = &t.app.session.font().unwrap().features.features[0];
    assert!(!entry.automatic);
    assert_eq!((entry.code.clone(), steps(&t)), (was.replace("n.sc", "o"), before + 1));
}

#[test]
fn a_place_in_the_code_chooses_its_rule() {
    let mut t = feature("calt", "sub h' n by H;\nsub h' o by n;");
    click(&mut t, "Code");
    // The middle of the field lies under the last line, so the caret goes to the end.
    let field = element(&mut t, "Feature Code");
    t.ok("ui.click", json!({"element": field}));
    t.frames(4);
    click(&mut t, "Rules");
    key(&mut t, "Delete", json!({}));
    t.frames(3);
    assert_eq!(code(&t).trim_end(), "sub h' n by H;");
}

#[test]
fn a_rule_can_be_for_one_language_the_font_names() {
    let mut t = started();
    run(&mut t, "font.features.addPrefix", json!({"name": "Languages", "code": "languagesystem DFLT dflt;\nlanguagesystem latn TRK;"}));
    run(&mut t, "font.features.addFeature", json!({"tag": "locl", "code": ""}));
    go(&mut t, json!({"place": "features"}));
    press(&mut t, "Add Rule");
    set(&mut t, FROM, "n");
    set(&mut t, TO, "o");
    let list = control(&mut t, "Language", false);
    t.ok("ui.click", json!({"element": list}));
    t.frames(4);
    press(&mut t, "Turkish");
    press(&mut t, "Add Rule");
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
    press(&mut t, "Contextual Alternates");
    press(&mut t, "Delete Feature");
    assert_eq!(t.app.session.font().unwrap().features.features.len(), 1);
    assert_eq!(count(&mut t, "Add Rule"), 1);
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
    assert!(comes(&mut t, "On: "));
    make(&mut t, "Join Glyphs");
    set(&mut t, FROM, "با");
    press(&mut t, "Result: beh_alef-ar");
    press(&mut t, "Add Rule");
    assert!(code(&t).contains("sub beh-ar.init alef-ar.fina by beh_alef-ar;"), "{}", code(&t));
}

#[test]
fn a_set_gets_the_name_apps_show() {
    let mut t = feature("ss01", "sub n by o;");
    let field = control(&mut t, "Name", true);
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "Round n"}));
    key(&mut t, "Return", json!({}));
    assert_eq!(t.app.session.font().unwrap().features.features[0].labels[0].value, "Round n");
}

#[test]
fn a_variant_and_its_forms_get_the_names_apps_show() {
    let mut t = feature("cv01", "sub n from [o h];");
    for (field, text) in [("Name", "Round n"), ("Form 2", "Open")] {
        let field = control(&mut t, field, true);
        t.ok("ui.click", json!({"element": field}));
        t.frames(3);
        t.ok("ui.text", json!({"text": text}));
        key(&mut t, "Return", json!({}));
        t.frames(3);
    }
    let names = glyphcraft_engine::features::variant_names::read(&code(&t));
    assert_eq!(names.name[0].text, "Round n");
    assert_eq!(names.forms[1][0].text, "Open");
    assert!(names.forms[0].is_empty(), "the first form has none: {}", code(&t));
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
    assert!(comes(&mut t, "Small Capitals"));
    (t, folder)
}

/// The code of many UFOs is a list of files.
#[test]
fn features_of_included_files_are_listed_as_such_and_not_offered_again() {
    let (mut t, folder) = including("listed", "feature smcp { sub n by n.sc; } smcp;");
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Small Capitals").count();
    assert_eq!(named, 1, "it is not offered as well");
    assert_eq!(count(&mut t, "Included files"), 1, "the shared code without a name has one to read");
    // The first feature is chosen when the screen opens, and Properties has the glyphs it makes.
    assert!(comes(&mut t, "Show File"));
    assert!(comes(&mut t, "n.sc"));
    set(&mut t, TEXT, "noh");
    assert!(comes(&mut t, "On: n.sc o h"));
    // Its rules and its code are there to read, not to change.
    select(&mut t, "n → n.sc");
    assert!(comes(&mut t, "Editable only in its file"));
    assert_eq!((count(&mut t, "Delete Rule"), count(&mut t, "Edit Rule"), count(&mut t, "Add Rule")), (0, 0, 0));
    let before = steps(&t);
    key(&mut t, "Delete", json!({}));
    click(&mut t, "Code");
    assert!(comes(&mut t, "feature smcp { sub n by n.sc; } smcp;"));
    assert_eq!(steps(&t), before);
    assert_eq!(std::fs::read_to_string(folder.join("caps.fea")).unwrap(), "feature smcp { sub n by n.sc; } smcp;");
    // The whole file, at the place of the feature.
    press(&mut t, "Show File");
    assert_eq!(in_field(&mut t), "feature smcp { sub n by n.sc; } smcp;");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Faults 4, 5 and 7 of the first hour with a font whose code is ten files.
#[test]
fn the_text_of_an_included_file_is_changed_seen_at_work_and_written_when_the_answer_says_so() {
    let was = "# By hand\r\nfeature smcp { sub n by n.sc; } smcp;\r\n";
    let (mut t, folder) = including("changed", was);
    let file = folder.join("caps.fea");
    let on_disk = || std::fs::read_to_string(&file).unwrap();
    t.app.view.typed_files.edits = true;
    set(&mut t, TEXT, "noh");
    press(&mut t, "Small Capitals");
    press(&mut t, "Show File");
    let field = element(&mut t, "Feature Code");
    t.ok("ui.set", json!({"element": field, "value": "# By hand\nfeature smcp { sub [n o] by [n.sc n.sc]; } smcp;\n"}));
    t.frames(3);
    assert_eq!((t.app.session.active().unwrap().modified(), on_disk()), (true, was.to_string()));
    element(&mut t, "caps.fea, not written");
    press(&mut t, "Small Capitals");
    assert!(comes(&mut t, "On: n.sc n.sc h"), "the letters follow the text before it is written");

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

/// Types `words` into the text of `caps.fea` and stays in the field, so only the window has them. The window takes typing
/// in files from then on (`included::EDITS_FILES`).
fn type_in_file(t: &mut TestApp, words: &str) {
    t.app.view.typed_files.edits = true;
    press(t, "Small Capitals");
    press(t, "Show File");
    let field = element(t, "Feature Code");
    t.ok("ui.click", json!({"element": field}));
    t.frames(4);
    t.ok("ui.text", json!({"text": words}));
    t.frames(4);
    assert!(!t.app.view.typed_files.is_empty());
    assert!(t.app.session.documents().iter().all(|doc| !doc.modified()), "the document has no word of it yet");
}

/// What the code field shows.
fn in_field(t: &mut TestApp) -> String {
    let field = element(t, "Feature Code");
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let shown = all["elements"].as_array().unwrap().iter().find(|e| e["id"] == json!(field));
    shown.unwrap()["value"].as_str().unwrap_or_default().to_string()
}

#[test]
fn the_rules_of_a_feature_in_a_file_follow_the_text_of_the_file() {
    let (mut t, folder) = including("rules", "feature smcp { sub n by n.sc; } smcp;");
    press(&mut t, "Small Capitals");
    assert!(comes(&mut t, "n → n.sc"));
    run(&mut t, "font.features.setIncluded", json!({"include": "caps.fea", "code": "feature smcp { sub o by n.sc; } smcp;"}));
    assert!(comes(&mut t, "o → n.sc"));
    run(&mut t, "edit.undo", json!({}));
    assert!(comes(&mut t, "n → n.sc"));
    let _ = std::fs::remove_dir_all(&folder);
}

/// `included::EDITS_FILES` is off: one reads a file here and changes it in another program.
#[test]
fn an_included_file_takes_no_typing_and_shows_what_another_program_wrote() {
    let was = "# By hand\nfeature smcp { sub n by n.sc; } smcp;\n";
    let (mut t, folder) = including("read-only", was);
    press(&mut t, "Small Capitals");
    press(&mut t, "Show File");
    let field = element(&mut t, "Feature Code");
    t.ok("ui.click", json!({"element": field}));
    t.frames(4);
    t.ok("ui.text", json!({"text": "# typed"}));
    t.frame_with(vec![egui::Event::Paste("# pasted".into())]);
    t.frames(4);
    assert_eq!(in_field(&mut t), was);
    assert!(t.app.view.typed_files.is_empty() && !t.app.session.active().unwrap().modified());
    assert_eq!(std::fs::read_to_string(folder.join("caps.fea")).unwrap(), was);

    let now = "# From elsewhere\nfeature smcp { sub n by n.sc; } smcp;\n";
    std::fs::write(folder.join("caps.fea"), now).unwrap();
    t.frame_with(vec![egui::Event::WindowFocused(false)]);
    t.frame_with(vec![egui::Event::WindowFocused(true)]);
    t.frames(4);
    assert_eq!(in_field(&mut t), now);
    let _ = std::fs::remove_dir_all(&folder);
}

/// The window is the person's: the text of a file outside the automation roots goes on showing, whoever acted last.
#[test]
fn an_included_file_outside_the_roots_shows_whoever_acted_last() {
    use glyphcraft_engine::file_access::{AutomationRoots, current};
    let (mut t, folder) = including("told", "# Private words\nfeature smcp { sub n by n.sc; } smcp;\n");
    press(&mut t, "Small Capitals");
    press(&mut t, "Show File");
    let shown = |t: &mut TestApp| t.ok("ui.elements", json!({"limit": 2000})).to_string().contains("Private words");
    assert!(shown(&mut t));
    let root = folder.join("root");
    std::fs::create_dir_all(&root).unwrap();
    t.app.control.roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    t.by_person();
    t.frames(4);
    assert!(crate::control::act(&mut t.app, |_| current().is_none()), "the person acted last");
    // The files are read again when one comes back to the window.
    t.frame_with(vec![egui::Event::WindowFocused(false)]);
    t.frame_with(vec![egui::Event::WindowFocused(true)]);
    t.frames(4);
    assert!(shown(&mut t));
    t.ok("ui.move", json!({"x": 5, "y": 5}));
    t.frame_with(vec![egui::Event::WindowFocused(false)]);
    t.frame_with(vec![egui::Event::WindowFocused(true)]);
    t.frames(4);
    assert!(shown(&mut t), "a request acted last");
    let _ = std::fs::remove_dir_all(&folder);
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
    assert!(!t.app.view.font_info.features.drafts.is_empty());
    assert!(!code(t).contains(words), "the font has no word of it yet");
}

/// Where a test saves a font.
fn saved_as(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("glyphcraft-{name}-{}.glyphcraft", std::process::id()));
    let _ = std::fs::remove_file(&path);
    path
}

/// Changes the code of the feature `tag` as a script does while one types.
fn from_elsewhere(t: &mut TestApp, tag: &str, code: &str) {
    t.app.session.execute("font.features.setCode", &json!({"kind": "feature", "name": tag, "code": code})).unwrap();
    t.frames(4);
}

/// Over code that came from elsewhere while one typed it asks; Use Mine puts the typed code there, and undo brings the
/// other back.
#[test]
fn a_save_while_one_types_in_an_entry_has_what_is_typed() {
    let mut t = feature("ss01", "sub n by o;");
    // Without a name the font takes that of its file at the first save, which is a step to undo of its own.
    run(&mut t, "font.info.set", json!({"values": {"familyName": "Harbor"}}));
    type_in_code(&mut t, "# typed");
    from_elsewhere(&mut t, "ss01", "sub h by o;");
    let path = saved_as("typed-entry");
    fire(&mut t, "file.saveAs", json!({"path": path}));
    let asked = question(&t);
    assert_eq!((&asked["kind"], &asked["texts"][0]["name"]), (&json!("typed"), &json!("ss01")), "{asked}");
    answer(&mut t, "cancel");
    assert!(!path.exists());
    assert_eq!((code(&t), in_field(&mut t)), ("sub h by o;".to_string(), "sub n by o;# typed".to_string()));
    press(&mut t, "Use Mine");
    assert_eq!(code(&t), "sub n by o;# typed");
    assert!(t.app.view.font_info.features.drafts.is_empty());
    fire(&mut t, "file.saveAs", json!({"path": path}));
    assert_eq!(question(&t)["open"], false);
    let mut saved = Session::new();
    saved.execute("file.open", &json!({"path": path})).unwrap();
    assert!(saved.font().unwrap().features.features[0].code.contains("# typed"));
    run(&mut t, "edit.undo", json!({}));
    assert_eq!(code(&t), "sub h by o;");
    t.frames(4);
    assert_eq!((code(&t), in_field(&mut t)), ("sub h by o;".to_string(), "sub h by o;".to_string()), "the field gives nothing back");
    assert!(t.app.view.font_info.features.drafts.is_empty());
    let _ = std::fs::remove_file(&path);
}

/// A request that quits and discards is not asked about a font it discards because somebody types in it, with other
/// unsaved changes and with none: a saved font is changed only by what is typed.
#[test]
fn quitting_with_discard_closes_the_window_while_one_types() {
    for saved in [false, true] {
        let mut t = feature("ss01", "sub n by o;");
        let path = saved_as("quit-discard");
        if saved {
            t.app.session.execute("file.saveAs", &json!({"path": path})).unwrap();
        }
        assert_eq!(t.app.session.active().unwrap().modified(), !saved);
        type_in_code(&mut t, "# typed");
        assert_eq!(t.app.session.active().unwrap().modified(), !saved, "the text is in the field only");
        t.app.run_now(Msg::Shell(CommandRef::with_params("app.quit", json!({"discard": true}))), false).unwrap();
        assert!(matches!(crate::app::close::close_requested(&mut t.app), CloseDecision::Close), "saved: {saved}, {}", t.app.status);
        let _ = std::fs::remove_file(&path);
    }
}

/// The window doesn't close under Settings, so a request that quits then is refused and gives nothing up.
#[test]
fn a_request_can_not_quit_under_settings() {
    let mut t = feature("ss01", "sub n by o;");
    type_in_code(&mut t, "# typed");
    let ask = |command: &str, params: Value| Msg::Shell(CommandRef::with_params(command, params));
    t.app.run_now(ask("app.settings", json!({})), false).unwrap();
    let before = held(&t).len();
    let error = t.app.run_request(ask("app.quit", json!({"discard": true}))).unwrap_err();
    assert!(error.contains("Settings are open"), "{error}");
    assert!(t.error("ui.menu.invoke", json!({"command": "app.quit", "params": {"discard": true}})).contains("Settings are open"));
    assert_eq!((held(&t).len(), t.app.closing.quitting()), (before, false));
    t.app.run_now(ask("app.settings", json!({"open": false})), false).unwrap();
    t.frames(4);
    t.app.run_request(ask("app.quit", json!({"discard": true}))).unwrap();
    assert!(t.app.closing.quitting());
}

/// Typed code its entry refuses is asked about also with `discard`, and the reply says so; the answer quits.
#[test]
fn quitting_with_discard_says_that_a_refused_text_is_asked_about() {
    for go_on in ["cancel", "proceed"] {
        let mut t = feature("ss01", "sub n by o;");
        type_in_code(&mut t, "# typed");
        from_elsewhere(&mut t, "ss01", "sub h by o;");
        let quit = Msg::Shell(CommandRef::with_params("app.quit", json!({"discard": true})));
        let error = t.app.run_now(quit, false).unwrap_err();
        assert!(error.contains("ss01") && error.contains("window.fileQuestion"), "{error}");
        assert!(!t.app.closing.quitting());
        assert_eq!((&question(&t)["kind"], held(&t).len()), (&json!("typed"), 1), "nothing is lost before the answer");
        answer(&mut t, go_on);
        assert_eq!((t.app.closing.quitting(), held(&t).len()), if go_on == "proceed" { (true, 0) } else { (false, 1) });
        if go_on == "proceed" {
            assert!(matches!(crate::app::close::close_requested(&mut t.app), CloseDecision::Close), "{}", t.app.status);
        }
    }
}

/// With as many questions open as the window keeps, quitting doesn't promise one more.
#[test]
fn quitting_with_too_many_questions_open_says_that_they_come_first() {
    let mut t = feature("ss01", "sub n by o;");
    type_in_code(&mut t, "# typed");
    from_elsewhere(&mut t, "ss01", "sub h by o;");
    let doc = t.app.session.active().unwrap().id;
    for _ in 0..crate::app::file_questions::MAX_WAITING {
        t.app.view.file_questions.ask_for_test(false, doc);
    }
    let error = t.app.run_now(Msg::Shell(CommandRef::with_params("app.quit", json!({"discard": true}))), false).unwrap_err();
    assert!(error.contains("ss01") && error.contains("Too many questions"), "{error}");
    assert_eq!((t.app.closing.quitting(), held(&t).len()), (false, 1));
}

/// For a request, a text that is only typed is unsaved work: Close and Quit are refused with its name, or name what they threw
/// away. A save leaves it in the field and says so.
#[test]
fn a_request_never_loses_what_is_only_typed_without_saying_so() {
    let cases = [("file.save", false), ("file.close", false), ("file.close", true), ("app.quit", false), ("app.quit", true)];
    for (command, discard) in cases {
        for (typed, changed) in [(false, false), (false, true), (true, false), (true, true)] {
            let case = format!("{command}, discard: {discard}, typed: {typed}, changed: {changed}");
            let mut t = feature("ss01", "sub n by o;");
            let path = saved_as("request");
            t.app.session.execute("file.saveAs", &json!({"path": path})).unwrap();
            if typed {
                type_in_code(&mut t, "# typed");
            }
            if changed {
                t.app.session.execute("font.info.set", &json!({"values": {"familyName": "Harbor"}})).unwrap();
            }
            assert_eq!(t.app.session.active().unwrap().modified(), changed, "{case}");
            let params = if discard { json!({"discard": true}) } else { json!({}) };
            let reply = t.app.run_request(GlyphCraftApp::route(CommandRef::with_params(command, params)));
            let names = if typed { json!(["ss01"]) } else { Value::Null };
            let there = !t.app.session.documents().is_empty();
            let gone = if command == "app.quit" { t.app.closing.quitting() } else { !there };
            if command == "file.save" {
                assert_eq!((&reply.unwrap()["stillTyped"], held(&t).len(), gone), (&names, usize::from(typed), false), "{case}");
                let mut saved = Session::new();
                saved.execute("file.open", &json!({"path": path})).unwrap();
                assert!(!saved.font().unwrap().features.features[0].code.contains("# typed"), "{case}");
            } else if discard || !typed && !changed {
                assert_eq!((&reply.unwrap()["discardedTyped"], held(&t).len(), gone), (&names, 0, true), "{case}");
            } else {
                let error = reply.unwrap_err();
                assert_eq!((error.contains("ss01"), error.contains("unsaved changes")), (typed, changed), "{case}: {error}");
                assert_eq!((held(&t).len(), gone), (usize::from(typed), false), "{case}");
            }
            if there {
                assert!(!code(&t).contains("# typed"), "{case}: a request gives the font no text");
            }
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// A request that answers the question about typed text is told what its answer threw away, and throws away nothing that the
/// question does not name.
#[test]
fn a_request_that_goes_on_without_a_text_is_told_its_name() {
    let mut t = feature("ss01", "sub n by o;");
    type_in_code(&mut t, "# typed");
    from_elsewhere(&mut t, "ss01", "sub h by o;");
    let quit = Msg::Shell(CommandRef::with_params("app.quit", json!({"discard": true})));
    t.app.run_now(quit, false).unwrap_err();
    let go_on = || Msg::Shell(CommandRef::with_params("window.fileQuestion", json!({"answer": "proceed"})));

    let mut more = t.app.view.font_info.features.drafts[0].clone();
    more.id += 1;
    more.key.name = "ss02".into();
    t.app.view.font_info.features.drafts.push(more);
    let error = t.app.run_request(go_on()).unwrap_err();
    assert!(error.contains("ss02") && !t.app.closing.quitting() && held(&t).len() == 2, "{error}");

    t.app.view.font_info.features.drafts.pop();
    let reply = t.app.run_request(go_on()).unwrap();
    assert_eq!((&reply["discardedTyped"], held(&t).len(), t.app.closing.quitting()), (&json!(["ss01"]), 0, true));
}

/// Quitting asks about scripts that can't be kept. A request's quit names the typed text beside them, and the font gets none.
#[test]
fn a_request_that_quits_over_scripts_names_the_typed_text_too() {
    let mut t = feature("ss01", "sub n by o;");
    let path = saved_as("quit-scripts");
    t.app.session.execute("file.saveAs", &json!({"path": path})).unwrap();
    type_in_code(&mut t, "# typed");
    let console = &mut t.app.view.commands.console;
    console.editor = "a".repeat(200 * 1024);
    console.open_text("b".repeat(200 * 1024), Default::default()).unwrap();
    console.editor.push('b');
    let ask = |command: &str, params: Value| Msg::Shell(CommandRef::with_params(command, params));
    let error = t.app.run_request(ask("app.quit", json!({"discard": true}))).unwrap_err();
    assert!(error.contains("ss01") && error.contains("Untitled Script") && error.contains("window.fileQuestion"), "{error}");
    assert_eq!((held(&t).len(), t.app.closing.quitting(), code(&t).contains("# typed")), (1, false, false));
    let reply = t.app.run_request(ask("window.fileQuestion", json!({"answer": "proceed"}))).unwrap();
    assert_eq!((&reply["discardedTyped"], held(&t).len(), t.app.closing.quitting()), (&json!(["ss01"]), 0, true));
    let _ = std::fs::remove_file(&path);
}

/// A script may have given the font the very text.
#[test]
fn a_typed_text_that_the_font_has_already_is_not_told_as_missing() {
    let mut t = feature("ss01", "sub n by o;");
    type_in_code(&mut t, "# typed");
    let same = t.app.view.font_info.features.drafts[0].code.clone();
    t.app.session.execute("font.features.setCode", &json!({"kind": "feature", "name": "ss01", "code": same})).unwrap();
    let path = saved_as("request-same");
    let reply = t.app.run_request(Msg::run("file.saveAs", json!({"path": path}))).unwrap();
    assert!(reply.get("stillTyped").is_none(), "{reply}");
    let _ = std::fs::remove_file(&path);
}

/// Without `discard` the typed text of a saved font is asked about.
#[test]
fn quitting_without_discard_asks_about_what_is_only_typed() {
    let mut t = feature("ss01", "sub n by o;");
    let path = saved_as("quit-typed");
    t.app.session.execute("file.saveAs", &json!({"path": path})).unwrap();
    type_in_code(&mut t, "# typed");
    t.app.run_now(Msg::Shell(CommandRef::new("app.quit")), false).unwrap();
    assert!(matches!(crate::app::close::close_requested(&mut t.app), CloseDecision::Hold));
    assert!(t.app.closing.is_open());
    assert!(t.app.session.active().unwrap().font.features.features[0].code.contains("# typed"));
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
    assert!(t.app.view.font_info.features.drafts.is_empty());
}

/// What the slot `name` of the open rule holds; `None` while no rule is open.
fn slot(t: &mut TestApp, name: &str) -> Option<String> {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let is = |e: &&Value| e["label"] == name && e["role"].as_str().is_some_and(|role| role.ends_with("Input"));
    all["elements"].as_array().unwrap().iter().find(is).map(|e| e["value"].as_str().unwrap_or_default().to_string())
}

/// A rule that is made and one that is changed wait for their own font, and are not in the other one.
#[test]
fn an_open_rule_is_there_again_when_its_font_comes_back() {
    for opens in ["Add Rule", "Edit Rule: n → o"] {
        let mut t = feature("ss01", "sub n by o;");
        press(&mut t, opens);
        set(&mut t, FROM, "h");
        t.app.sent.push(Msg::run("file.new", json!({})));
        t.frames(4);
        run(&mut t, "font.features.addFeature", json!({"tag": "ss01", "code": "sub n by o;"}));
        go(&mut t, json!({"place": "features"}));
        t.frames(4);
        assert_eq!(slot(&mut t, FROM), None, "{opens}: in the other font");
        run(&mut t, "document.activate", json!({"index": 0}));
        t.frames(6);
        assert_eq!(slot(&mut t, FROM).as_deref(), Some("h"), "{opens}: back in its own");
    }
}

/// What is chosen in the other font, a class, is nothing in this one: the feature of the rule is shown, not the first one.
#[test]
fn an_open_rule_comes_back_with_its_feature_after_a_choice_its_font_has_not() {
    let mut t = feature("ss01", "sub n by o;");
    run(&mut t, "font.features.addFeature", json!({"tag": "ss02", "code": "sub n by o;"}));
    let key = |kind: EntryKind, name: &str, index: usize| EntryKey { kind, name: name.into(), index };
    t.app.view.font_info.features.selected = vec![key(EntryKind::Feature, "ss02", 1)];
    t.frames(4);
    press(&mut t, "Edit Rule: n → o");
    set(&mut t, FROM, "h");
    t.app.sent.push(Msg::run("file.new", json!({})));
    t.frames(4);
    run(&mut t, "font.features.addClass", json!({"name": "Low", "code": "n o"}));
    go(&mut t, json!({"place": "features"}));
    t.app.view.font_info.features.selected = vec![key(EntryKind::Class, "Low", 0)];
    t.frames(4);
    assert_eq!(slot(&mut t, FROM), None, "in the other font");
    run(&mut t, "document.activate", json!({"index": 0}));
    t.frames(6);
    assert_eq!(t.app.view.font_info.features.selected, [key(EntryKind::Feature, "ss02", 1)]);
    assert_eq!(slot(&mut t, FROM).as_deref(), Some("h"), "back in its own");
}

/// A row of another place that leads to an entry, without a place in its code.
#[test]
fn an_open_rule_waits_while_one_goes_to_another_feature_of_its_font() {
    let mut t = feature("ss01", "sub n by o;");
    run(&mut t, "font.features.addFeature", json!({"tag": "ss02", "code": "sub n by o;"}));
    let key = |name: &str, index: usize| EntryKey { kind: EntryKind::Feature, name: name.into(), index };
    press(&mut t, "Edit Rule: n → o");
    set(&mut t, FROM, "h");
    t.app.sent.push(Msg::run("file.new", json!({})));
    t.frames(4);
    go(&mut t, json!({"place": "glyphs"}));
    run(&mut t, "document.activate", json!({"index": 0}));
    t.frames(4);
    show_code(&mut t.app, key("ss02", 1), None);
    go(&mut t, json!({"place": "features"}));
    t.frames(4);
    assert_eq!(t.app.view.font_info.features.selected, [key("ss02", 1)]);
    assert_eq!(slot(&mut t, FROM), None, "it is not over the feature one went to");
    t.app.view.font_info.features.selected = vec![key("ss01", 0)];
    t.frames(4);
    assert_eq!(slot(&mut t, FROM).as_deref(), Some("h"), "with its own feature");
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
    assert!(t.app.view.font_info.features.drafts.is_empty());
    let _ = std::fs::remove_file(&path);
}

/// The codes the window holds, each with the place of its entry and whether the font refused it.
fn held(t: &TestApp) -> Vec<(String, usize, bool)> {
    t.app.view.font_info.features.drafts.iter().map(|d| (d.code.clone(), d.key.index, d.refused.is_some())).collect()
}

#[test]
fn a_text_whose_entry_went_away_is_listed_until_it_is_discarded() {
    let mut t = feature("ss01", "sub n by o;");
    run(&mut t, "font.features.addFeature", json!({"tag": "calt", "code": "sub n by o;"}));
    press(&mut t, "Stylistic Set 1");
    type_in_code(&mut t, "# typed");
    t.app.session.execute("font.features.remove", &json!({"entries": [{"kind": "feature", "name": "ss01"}]})).unwrap();
    t.frames(4);
    assert_eq!(held(&t), [("sub n by o;# typed".to_string(), 0, true)]);
    assert_eq!((code(&t).as_str(), count(&mut t, "Discard"), count(&mut t, "Use Mine")), ("sub n by o;", 1, 0));
    press(&mut t, "Discard");
    assert_eq!((held(&t).len(), count(&mut t, "Discard")), (0, 0));
}

#[test]
fn a_refused_text_follows_its_entry_to_another_place() {
    let mut t = feature("ss01", "sub n by o;");
    run(&mut t, "font.features.addFeature", json!({"tag": "calt", "code": "sub o by n;"}));
    press(&mut t, "Stylistic Set 1");
    type_in_code(&mut t, "# typed");
    from_elsewhere(&mut t, "ss01", "sub h by o;");
    let line = exact(&mut t, TEXT);
    t.ok("ui.click", json!({"element": line}));
    t.frames(4);
    run(&mut t, "font.features.reorder", json!({"kind": "feature", "order": [1, 0]}));
    t.frames(4);
    assert_eq!(held(&t), [("sub n by o;# typed".to_string(), 1, true)]);
    press(&mut t, "Stylistic Set 1");
    assert_eq!(in_field(&mut t), "sub n by o;# typed");
    press(&mut t, "Use Mine");
    let codes: Vec<String> = t.app.session.font().unwrap().features.features.iter().map(|f| f.code.clone()).collect();
    assert_eq!((codes, held(&t).len()), (vec!["sub o by n;".to_string(), "sub n by o;# typed".to_string()], 0));
}

/// Escape leaves the field, and the font gets what was typed; over code from elsewhere the text stays, all of it.
#[test]
fn escape_gives_what_was_typed_and_keeps_a_refused_text() {
    let mut t = feature("ss01", "sub n by o;");
    type_in_code(&mut t, "# typed;");
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert_eq!((held(&t).len(), code(&t)), (0, "sub n by o;# typed;".to_string()));

    for (nth, word) in ["# first;", "# second;"].into_iter().enumerate() {
        let field = element(&mut t, "Feature Code");
        t.ok("ui.click", json!({"element": field}));
        t.frames(4);
        t.ok("ui.text", json!({"text": word}));
        t.frames(4);
        if nth == 0 {
            from_elsewhere(&mut t, "ss01", "sub h by o;");
        }
        key(&mut t, "Escape", json!({}));
        t.frames(4);
        let held = held(&t);
        assert!(held.len() == 1 && held[0].2 && held[0].0.contains("# first;") && held[0].0.contains(word), "{held:?}");
        assert_eq!((code(&t), in_field(&mut t)), ("sub h by o;".to_string(), held[0].0.clone()));
    }
}

/// While a save waits, what the field reports waits behind it and still names the code from before. It goes on from the
/// text the save gave: only code that came from elsewhere is one.
#[test]
fn what_is_typed_behind_a_save_goes_on_from_the_text_the_save_gave() {
    let (was, saved) = ("sub n by o;", "sub n by o;# typed;");
    let more = ["sub n by o;# typed; on", "sub n by o;# typed; on and on"];
    // The texts reported behind the save, whether the field was left then, and code that came from elsewhere before them.
    let cases: [(&[&str], bool, Option<&str>); 7] = [
        (&more[..1], true, None),
        (&more, true, None),
        (&more[..1], false, None),
        (&[saved], false, None),
        (&[saved, more[0]], true, None),
        (&[was], false, None),
        (&more[..1], true, Some("sub h by o;")),
    ];
    for (texts, leaves, elsewhere) in cases {
        let mut t = feature("ss01", was);
        type_in_code(&mut t, "# typed;");
        let draft = t.app.view.font_info.features.drafts[0].clone();
        let path = saved_as("typed-behind");
        let app = &mut t.app;
        let report =
            |code: &str| FeatureDraft { document: draft.document, key: draft.key.clone(), code: code.into(), was: was.into(), ..Default::default() };
        app.sent.push(Msg::run("file.saveAs", json!({"path": path})));
        if let Some(code) = elsewhere {
            app.sent.push(Msg::run("font.features.setCode", json!({"kind": "feature", "name": "ss01", "code": code})));
        }
        app.sent.extend(texts.iter().map(|text| Msg::View(ViewMsg::FeatureDraft(report(text)))));
        let last = *texts.last().unwrap();
        if leaves {
            app.sent.push(Msg::View(ViewMsg::FeatureLeft(report(last))));
        }
        app.drain();
        // Nothing is asked by the save, and one that is left as it was is given in the next pass.
        app.drain();
        let refused: Vec<bool> = app.view.font_info.features.drafts.iter().map(|d| d.refused.is_some()).collect();
        assert_eq!(question(&t)["open"], false, "{texts:?}");
        let mut first = Session::new();
        first.execute("file.open", &json!({"path": path})).unwrap();
        assert_eq!(first.font().unwrap().features.features[0].code, saved, "{texts:?}");
        match elsewhere {
            Some(elsewhere) => assert_eq!((code(&t).as_str(), refused), (elsewhere, vec![true])),
            None if leaves || last != more[0] => assert_eq!((code(&t).as_str(), refused), (last, vec![]), "{}", t.app.status),
            None => assert_eq!((code(&t).as_str(), refused), (saved, vec![false]), "{}", t.app.status),
        }
        let _ = std::fs::remove_file(&path);
    }
}

/// The field may speak of the code from before the save once more in the pass after it, and the entry may have moved.
#[test]
fn what_is_typed_behind_a_save_finds_its_entry_a_pass_later_and_at_another_place() {
    let was = "sub n by o;";
    for moves in [false, true] {
        let mut t = feature("ss01", was);
        run(&mut t, "font.features.addFeature", json!({"tag": "calt", "code": "sub o by n;"}));
        press(&mut t, "Stylistic Set 1");
        type_in_code(&mut t, "# typed;");
        let draft = t.app.view.font_info.features.drafts[0].clone();
        let path = saved_as("typed-later");
        let app = &mut t.app;
        app.sent.push(Msg::run("file.saveAs", json!({"path": path})));
        if moves {
            app.sent.push(Msg::run("font.features.reorder", json!({"kind": "feature", "order": [1, 0]})));
        }
        app.drain();
        let typed = "sub n by o;# typed; on";
        let left = FeatureDraft { document: draft.document, key: draft.key, code: typed.into(), was: was.into(), ..Default::default() };
        app.sent.push(Msg::View(ViewMsg::FeatureLeft(left)));
        app.drain();
        let codes: Vec<&str> = app.session.font().unwrap().features.features.iter().map(|f| f.code.as_str()).collect();
        assert_eq!(codes, if moves { ["sub o by n;", typed] } else { [typed, "sub o by n;"] }, "{}", app.status);
        assert!(app.view.font_info.features.drafts.is_empty());
        let _ = std::fs::remove_file(&path);
    }
}

/// What can happen after one typed in an entry.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Type,
    /// Another code comes into the entry, as from a script.
    Elsewhere,
    Undo,
    /// Another code comes, and a save finds the typed text refused.
    Refused,
    Blur,
    Save,
    Close,
    Quit,
    OtherDocument,
    OtherEntry,
    /// The app writes the entry, and it is by hand again.
    Automatic,
    ByHand,
}

/// Those the table runs through; an entry whose code no rule writes can't be automatic.
const STEPS: [Step; 10] =
    [Step::Type, Step::Elsewhere, Step::Undo, Step::Refused, Step::Blur, Step::Save, Step::Close, Step::Quit, Step::OtherDocument, Step::OtherEntry];

/// Two documents of one name with the same entries, and what was typed in the entry `tag` of the first.
struct Bench {
    t: TestApp,
    first: u64,
    second: u64,
    tag: &'static str,
    /// The words typed, and whether the document has had each: from then on its undo and other commands may take it out.
    typed: Vec<(String, bool)>,
    /// The code that came from elsewhere last, which nothing writes over.
    stored: Option<String>,
    count: usize,
    folder: PathBuf,
}

impl Bench {
    fn new(tag: &'static str) -> Bench {
        static LAST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("glyphcraft-typed-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut s = font();
        add_letter(&mut s, "n.sc", None);
        for tag in ["ss01", "smcp", "calt"] {
            s.execute("font.features.addFeature", &json!({"tag": tag, "code": "sub n by o;"})).unwrap();
        }
        let of = s.font().unwrap().clone();
        let mut t = started();
        t.app.session = Session::new();
        for _ in 0..2 {
            // Without steps to undo.
            t.app.session.add_document(of.clone(), None).unwrap();
        }
        let ids: Vec<u64> = t.app.session.documents().iter().map(|doc| doc.id).collect();
        let mut bench = Bench { t, first: ids[0], second: ids[1], tag, typed: Vec::new(), stored: None, count: 0, folder };
        bench.activate(bench.first);
        bench
    }

    fn active(&self) -> u64 {
        self.t.app.session.active().unwrap().id
    }

    fn activate(&mut self, document: u64) {
        let index = self.t.app.session.documents().iter().position(|doc| doc.id == document).unwrap();
        run(&mut self.t, "document.activate", json!({"index": index}));
        self.t.frames(2);
        go(&mut self.t, json!({"place": "features"}));
    }

    /// Whether the code of the entry one types in shows.
    fn shows(&mut self) -> bool {
        let chosen = self.t.app.view.font_info.features.selected.last().is_some_and(|key| key.name == self.tag);
        chosen && self.active() == self.first && count(&mut self.t, "Feature Code") == 1
    }

    fn show(&mut self) {
        if self.active() != self.first {
            self.activate(self.first);
        }
        if !self.shows() {
            press(&mut self.t, if self.tag == "smcp" { "Small Capitals" } else { "Stylistic Set 1" });
        }
        if !self.shows() {
            let button = exact(&mut self.t, "Code");
            self.t.ok("ui.click", json!({"element": button}));
            self.t.frames(3);
        }
    }

    /// Runs a command on the entry, as a script does. `setCode` finds its document also when the other one shows.
    fn script(&mut self, command: &str, name: &str, value: Value) {
        let mut params = json!({"kind": "feature", "name": self.tag});
        if command == "font.features.setCode" {
            params["document"] = json!(self.first);
        }
        params[name] = value;
        self.t.app.session.execute(command, &params).unwrap();
    }

    /// Looks at the question that came, if one did, and does nothing.
    fn cancel(&mut self) {
        self.t.frames(2);
        if question(&self.t)["open"] == true {
            answer(&mut self.t, "cancel");
        }
        if self.t.app.closing.is_open() {
            let cancel = CommandRef::with_params("window.closePrompt", json!({"answer": "cancel"}));
            self.t.app.run_now(Msg::Shell(cancel), false).unwrap();
        }
    }

    fn step(&mut self, step: Step) {
        self.count += 1;
        match step {
            Step::Type => {
                self.show();
                let field = element(&mut self.t, "Feature Code");
                self.t.ok("ui.click", json!({"element": field}));
                self.t.frames(3);
                let word = format!("# typed {};", self.count);
                self.t.ok("ui.text", json!({"text": word}));
                self.typed.push((word, false));
            }
            Step::Elsewhere => {
                let code = format!("sub h by o; # elsewhere {};", self.count);
                self.script("font.features.setCode", "code", json!(code));
                self.stored = Some(code);
            }
            Step::Undo => {
                // It may have nothing to undo.
                let _ = self.t.app.session.execute("edit.undo", &json!({}));
                self.stored = None;
            }
            Step::Refused => {
                self.step(Step::Elsewhere);
                self.t.frames(3);
                self.step(Step::Save);
            }
            Step::Blur => {
                let line = exact(&mut self.t, TEXT);
                self.t.ok("ui.click", json!({"element": line}));
            }
            Step::Save => {
                let path = self.folder.join(format!("{}.glyphcraft", self.active()));
                fire(&mut self.t, "file.saveAs", json!({"path": path}));
                self.cancel();
            }
            Step::Close => {
                crate::app::close::fired(&mut self.t.app, &CommandRef::with_params("file.close", json!({})));
                self.cancel();
            }
            Step::Quit => {
                let _ = crate::app::close::close_requested(&mut self.t.app);
                self.cancel();
            }
            Step::OtherDocument => self.activate(self.second),
            Step::OtherEntry => press(&mut self.t, "Contextual Alternates"),
            Step::Automatic | Step::ByHand => {
                self.script("font.features.setAutomatic", "automatic", json!(step == Step::Automatic));
                self.stored = None;
            }
        }
        self.t.frames(4);
    }

    /// The rule of `app/typed.rs`: a typed text is in its field, in the list or in its own document, and nowhere else.
    fn check(&mut self, after: &[Step]) {
        for doc in self.t.app.session.documents() {
            for entry in &doc.font.features.features {
                let own = doc.id == self.first && entry.name == self.tag;
                for (word, had) in self.typed.iter_mut().filter(|(word, _)| entry.code.contains(word.as_str())) {
                    assert!(own, "{word} is in {} of document {} after {after:?}", entry.name, doc.id);
                    *had = true;
                }
                if let Some(code) = self.stored.as_ref().filter(|_| own) {
                    assert!(entry.code.contains(code), "`{code}` was written over with `{}` after {after:?}", entry.code);
                }
            }
        }
        let drafts = self.t.app.view.font_info.features.drafts.clone();
        assert!(drafts.len() <= 1, "{drafts:?} after {after:?}");
        assert!(drafts.iter().all(|d| d.document == self.first && d.key.name == self.tag), "{drafts:?} after {after:?}");
        for (word, had) in &self.typed {
            assert!(*had || drafts.iter().any(|d| d.code.contains(word.as_str())), "{word} is lost after {after:?}");
        }
        let Some(draft) = drafts.first() else { return };
        if self.shows() {
            assert_eq!(in_field(&mut self.t), draft.code, "after {after:?}");
        } else {
            assert!(draft.refused.is_some(), "no field has {draft:?} after {after:?}");
        }
        if draft.refused.is_some() && self.active() == self.first {
            assert_eq!(count(&mut self.t, "Discard"), 1, "{draft:?} after {after:?}");
        }
    }

    /// Types in the entry `tag` and goes through `steps`.
    fn through(tag: &'static str, steps: &[Step]) {
        let mut bench = Bench::new(tag);
        bench.step(Step::Type);
        assert!(!bench.t.app.view.font_info.features.drafts.is_empty(), "the window alone has the text");
        bench.check(&[]);
        for (at, step) in steps.iter().enumerate() {
            bench.step(*step);
            bench.check(&steps[..=at]);
        }
        let _ = std::fs::remove_dir_all(&bench.folder);
    }
}

/// Every sequence of `length` steps after `first`.
fn sequences(first: Step, length: usize) -> Vec<Vec<Step>> {
    let mut all = vec![vec![first]];
    for _ in 0..length {
        all = all.iter().flat_map(|done: &Vec<Step>| STEPS.map(|step| [done.as_slice(), &[step]].concat())).collect();
    }
    all
}

/// What is typed in an entry is never lost, whatever happens after it: a test for each first step, so that they run beside
/// each other. Each sequence is checked after every step, so the shorter ones are among them.
macro_rules! never_lost_after {
    ($($name:ident: $first:ident,)+) => {$(
        mod $name {
            use super::{Bench, Step, sequences};

            #[test]
            fn and_one_more_step_no_typed_text_is_lost() {
                sequences(Step::$first, 1).iter().for_each(|steps| Bench::through("ss01", steps));
            }

            #[test]
            #[ignore = "a hundred windows: run it when the rule in app/typed.rs or the code field changes"]
            fn and_two_more_steps_no_typed_text_is_lost() {
                sequences(Step::$first, 2).iter().for_each(|steps| Bench::through("ss01", steps));
            }
        }
    )+};
}

never_lost_after! {
    after_more_typing: Type,
    after_a_change_from_elsewhere: Elsewhere,
    after_undo: Undo,
    after_a_refusal: Refused,
    after_leaving_the_field: Blur,
    after_save: Save,
    after_close: Close,
    after_quit: Quit,
    after_another_document: OtherDocument,
    after_another_entry: OtherEntry,
}

/// The sequences of three that a review found a text lost in, or that lean on one text being refused twice.
#[test]
fn what_is_typed_in_an_entry_is_never_lost_in_the_sequences_that_lost_it() {
    use Step::{Blur, Close, Elsewhere, OtherDocument, OtherEntry, Quit, Refused, Save, Type, Undo};
    for steps in [
        [Elsewhere, Blur, Type],
        [Elsewhere, Undo, Blur],
        [Elsewhere, OtherDocument, Type],
        [Refused, Type, Blur],
        [Refused, Type, Save],
        [Refused, OtherEntry, Type],
        [Refused, OtherDocument, Quit],
        [Refused, Undo, Save],
        [Refused, Refused, Close],
        [Save, Undo, Type],
    ] {
        Bench::through("ss01", &steps);
    }
}

#[test]
fn what_is_typed_in_an_entry_is_never_lost_when_the_app_writes_it_and_stops() {
    use Step::{Automatic, Blur, ByHand, OtherEntry, Save, Type};
    for steps in [[Automatic, ByHand, Blur], [Automatic, Blur, ByHand], [Automatic, Save, Type], [Automatic, OtherEntry, ByHand]] {
        Bench::through("smcp", &steps);
    }
}

/// A text that is refused in one entry stays when another one is refused in the next.
#[test]
fn each_entry_keeps_its_own_refused_text() {
    let mut bench = Bench::new("ss01");
    for tag in ["ss01", "smcp"] {
        bench.tag = tag;
        bench.step(Step::Type);
        bench.step(Step::Refused);
    }
    let held = held(&bench.t);
    assert_eq!(held.len(), 2, "{held:?}");
    for ((code, _, refused), (word, _)) in held.iter().zip(&bench.typed) {
        assert!(*refused && code.contains(word.as_str()), "{held:?}");
    }
    let _ = std::fs::remove_dir_all(&bench.folder);
}

/// Save in the close question, then Font Only: the font is saved, and the message says what still keeps it open.
#[test]
fn a_font_whose_included_files_were_not_written_stays_open_and_the_message_names_them() {
    let (mut t, folder) = including("close", "feature smcp { sub n by n.sc; } smcp;\n");
    run(&mut t, "font.features.setIncluded", json!({"include": "caps.fea", "code": "feature smcp { sub o by n.sc; } smcp;\n"}));
    let app = &mut t.app;
    assert!(crate::app::close::fired(app, &CommandRef::with_params("file.close", json!({}))));
    app.closing.from_window = Some(glyphcraft_engine::file_access::Scope::PERSON);
    app.sent.push(Msg::Shell(CommandRef::with_params("window.closePrompt", json!({"answer": "save"}))));
    app.drain();
    app.run_now(Msg::Shell(CommandRef::with_params("window.fileQuestion", json!({"answer": "fontOnly"}))), false).unwrap();
    assert!(app.status.starts_with("changes in the files that `"), "{}", app.status);
    assert!(!app.closing.is_open() && app.session.active().unwrap().modified());
    let _ = std::fs::remove_dir_all(&folder);
}

/// Two features of a file change one letter: the one that is off leaves the lines of the other alone.
#[test]
fn a_feature_of_a_file_is_switched_off_in_the_lines() {
    let folder = std::env::temp_dir().join(format!("glyphcraft-preview-off-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("all.fea"), "feature liga { sub n by h; } liga;\nfeature ss01 { sub o by h; } ss01;").unwrap();
    let mut s = font();
    s.edit("an included file", |font| {
        std::sync::Arc::make_mut(&mut font.features).prefixes.push(Snippet { code: "include(all.fea);".into(), ..Snippet::default() });
        Ok(())
    })
    .unwrap();
    let with_file = s.font().unwrap().clone();
    let mut t = started();
    t.app.session = Session::new();
    t.app.session.add_document(with_file, Some(folder.join("Test.glyphcraft"))).unwrap();
    t.frames(2);
    go(&mut t, json!({"place": "features"}));
    set(&mut t, TEXT, "no");
    assert!(comes(&mut t, "Standard Ligatures"));
    press(&mut t, "Stylistic Set 1");
    assert!(comes(&mut t, "On: h h"));
    press(&mut t, "Standard Ligatures");
    press(&mut t, "Preview");
    press(&mut t, "Stylistic Set 1");
    assert!(comes(&mut t, "On: n h"));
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
    press(&mut t, "Add Glyph List");
    type_name(&mut t, "Low");
    assert_eq!(names(&t, "class"), ["Low"]);
    let before = steps(&t);
    let row = element(&mut t, "@Low");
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
    let (from, to) = (rect(&mut t, "Stylistic Set 1"), rect(&mut t, "Stylistic Set 3"));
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
    let before = steps(&t);
    press(&mut t, "Update All Features");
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
    press(&mut t, "Stylistic Set 1");
    let before = steps(&t);
    let other = element(&mut t, "Small Capitals");
    t.ok("ui.click", json!({"element": other, "mods": ["cmd"]}));
    t.frames(6);
    t.ok("ui.click", json!({"element": other, "button": "right"}));
    t.frames(6);
    press(&mut t, "Exclude from Export");
    assert!(t.app.session.font().unwrap().features.features.iter().all(|f| f.disabled));
    assert_eq!(steps(&t), before + 1);
    press(&mut t, "Panel Menu");
    press(&mut t, "Find Feature");
    for (text, found) in [("small cap", "Small Capitals"), ("SS01", "Stylistic Set 1"), ("@low", "@Low")] {
        set(&mut t, "Find Feature", text);
        let rows = ["Small Capitals", "Stylistic Set 1", "@Low"].map(|row| (row, count(&mut t, row)));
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
    press(&mut t, "Add Feature…");
    enter(&mut t, "Search features", "liga");
    t.frames(3);
    assert_eq!(names(&t, "feature"), ["liga"]);
}

fn chosen(t: &TestApp) -> Vec<String> {
    t.app.view.font_info.features.selected.iter().map(|key| key.name.clone()).collect()
}

/// The picker hands what follows to the command that adds the feature.
#[test]
fn the_feature_one_adds_is_chosen_and_begins_its_first_rule() {
    let mut t = feature("ss01", "sub n by o;");
    press(&mut t, "Add Feature…");
    enter(&mut t, "Search features", "calt");
    t.frames(4);
    assert_eq!((names(&t, "feature"), chosen(&t)), (vec!["ss01".to_string(), "calt".into()], vec!["calt".to_string()]));
    assert_eq!(count(&mut t, "Kind of rule"), 1);
}

/// One feature more than before is not always one that somebody added here.
#[test]
fn a_feature_that_comes_back_or_comes_from_elsewhere_leaves_what_is_chosen() {
    let mut t = feature("ss01", "sub n by o;");
    run(&mut t, "font.features.addFeature", json!({"tag": "calt", "code": ""}));
    t.frames(4);
    assert_eq!(chosen(&t), ["ss01"], "added by a script");
    run(&mut t, "font.features.remove", json!({"entries": [{"kind": "feature", "name": "calt"}]}));
    t.frames(4);
    run(&mut t, "edit.undo", json!({}));
    t.frames(4);
    assert_eq!((names(&t, "feature").len(), chosen(&t)), (2, vec!["ss01".to_string()]), "Undo brought it back");
    assert_eq!(count(&mut t, "Kind of rule"), 0);
}

/// The kind of rule gives its first field the keyboard, and a letter is typed there by its name.
#[test]
fn a_ligature_is_made_by_typing_its_letters_and_its_name() {
    let mut t = ligatures();
    make(&mut t, "Join Glyphs");
    t.ok("ui.text", json!({"text": "fi"}));
    t.frames(3);
    set(&mut t, TO, "f_i");
    press(&mut t, "Add Rule");
    assert!(code(&t).contains("sub f i by f_i;"), "{}", code(&t));
}

#[test]
fn a_joined_letter_gets_the_name_standard_ligatures_go_by_in_one_step() {
    let mut t = ligatures();
    let before = steps(&t);
    press(&mut t, "Rename f_i to fi");
    let font = t.app.session.font().unwrap();
    assert!(font.glyph("fi").is_some() && font.glyph("f_i").is_none());
    let liga = &font.features.features[0];
    assert!(liga.automatic && liga.code.contains("sub f i by fi;"), "{}", liga.code);
    assert_eq!((steps(&t), count(&mut t, "Rename f_i")), (before + 1, 0));
}

#[test]
fn escape_with_nothing_open_stays_in_features() {
    let mut t = feature("ss01", "sub n by o;");
    key(&mut t, "Escape", json!({}));
    assert!(comes(&mut t, "Add Rule"));
}

/// Properties: a feature is for a language as long as it has rules for it.
#[test]
fn a_language_goes_with_its_rules() {
    let mut t = feature("locl", "sub h by n;\nscript latn;\nlanguage TRK;\nsub n by o;\n");
    let before = steps(&t);
    press(&mut t, "Remove Language: Turkish");
    let code = code(&t);
    assert!(code.contains("sub h by n;") && !code.contains("sub n by o;"), "{code}");
    assert_eq!((steps(&t), count(&mut t, "Remove Language: Turkish")), (before + 1, 0));
}

#[test]
fn fractions_that_lack_small_figures_offer_to_make_them_from_the_figures() {
    let mut t = started();
    for (name, code) in [("one", "0031"), ("two", "0032"), ("onehalf", "00BD"), ("fraction", "2044")] {
        add_letter(&mut t.app.session, name, Some(code));
    }
    // A numerator somebody drew stays as it is; an empty one is lacking like one that is not there.
    add_letter(&mut t.app.session, "two.numr", None);
    run(&mut t, "glyph.newGlyph", json!({"name": "one.numr"}));
    run(&mut t, "font.features.addFeature", json!({"tag": "frac", "code": ""}));
    run(&mut t, "font.features.setAutomatic", json!({"kind": "feature", "name": "frac", "automatic": true}));
    go(&mut t, json!({"place": "features"}));
    let shapes = |t: &TestApp, name: &str| t.app.session.font().unwrap().glyph(name).map(|g| g.layers[0].shapes.clone()).unwrap_or_default();
    let (drawn, before) = (shapes(&t, "two.numr"), steps(&t));

    press(&mut t, "Make Them from the Figures");
    for name in ["one.numr", "one.dnom", "two.dnom"] {
        assert!(!shapes(&t, name).is_empty(), "{name}");
    }
    assert_eq!(shapes(&t, "two.numr"), drawn);
    assert!(code(&t).contains("lookup frac_numr"), "{}", code(&t));
    assert_eq!(steps(&t), before + 1);
    assert_eq!(count(&mut t, "Make Them from the Figures"), 0);
}

#[test]
fn a_small_figure_empty_in_one_master_is_made_there_alone_and_a_locked_one_is_named() {
    let mut t = started();
    for (name, code) in [("one", "0031"), ("two", "0032"), ("fraction", "2044")] {
        add_letter(&mut t.app.session, name, Some(code));
    }
    add_letter(&mut t.app.session, "one.dnom", None);
    add_letter(&mut t.app.session, "two.dnom", None);
    let masters = masters(&t.app.session);
    let last = t.app.session.font().unwrap().masters.last().unwrap().name.clone();
    run(&mut t, "glyph.newGlyph", json!({"name": "one.numr"}));
    run(&mut t, "path.addRectangle", json!({"glyph": "one.numr", "layer": masters[0], "x": 0, "y": 0, "width": 100, "height": 100}));
    run(&mut t, "glyph.newGlyph", json!({"name": "two.numr"}));
    run(&mut t, "glyph.toggleLocked", json!({"glyph": "two.numr", "locked": true}));
    run(&mut t, "font.features.addFeature", json!({"tag": "frac", "code": ""}));
    run(&mut t, "font.features.setAutomatic", json!({"kind": "feature", "name": "frac", "automatic": true}));
    go(&mut t, json!({"place": "features"}));
    let shapes = |t: &TestApp, master: &str| t.app.session.font().unwrap().glyph("one.numr").unwrap().layer(master).unwrap().shapes.clone();
    let drawn = shapes(&t, &masters[0]);
    for line in ["No numerators for 1 in ", "Locked, so not made: two.numr"] {
        assert!(t.frames.texts().iter().any(|run| run.text.starts_with(line)), "{line}");
    }
    assert!(t.frames.texts().iter().any(|run| run.text.contains(&last)));

    press(&mut t, "Make Them from the Figures");
    assert_eq!(shapes(&t, &masters[0]), drawn);
    assert!(!shapes(&t, masters.last().unwrap()).is_empty());
}

/// Undo of a deleted feature adds none: no rule is begun for the one that is chosen.
#[test]
fn undo_of_a_deleted_feature_begins_no_rule() {
    let mut t = started();
    run(&mut t, "font.features.addFeature", json!({"tag": "liga", "code": "sub n by o;"}));
    run(&mut t, "font.features.addFeature", json!({"tag": "dlig"}));
    go(&mut t, json!({"place": "features"}));
    t.frames(4);
    run(&mut t, "font.features.remove", json!({"entries": [{"kind": "feature", "name": "liga"}]}));
    t.frames(4);
    let before = count(&mut t, FROM);
    run(&mut t, "edit.undo", json!({}));
    t.frames(4);
    assert_eq!(count(&mut t, FROM), before);
    // Nor is one that a step done again brings, the last step there is to do again.
    go(&mut t, json!({"place": "proof"}));
    run(&mut t, "font.features.addFeature", json!({"tag": "salt"}));
    run(&mut t, "edit.undo", json!({}));
    go(&mut t, json!({"place": "features"}));
    t.frames(4);
    let before = count(&mut t, FROM);
    run(&mut t, "edit.redo", json!({}));
    t.frames(4);
    assert_eq!(count(&mut t, FROM), before);
}
