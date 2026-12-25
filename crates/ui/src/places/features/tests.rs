//! Features, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::{PointerButton, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::Snippet;
use serde_json::{Value, json};

use crate::places::testing::{drag, element, enter, font, go, key, masters, press, rect, started, steps, typed_at_the_start};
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

/// The code of many UFOs is a list of files.
#[test]
fn features_of_included_files_are_listed_as_such_and_not_offered_again() {
    let folder = std::env::temp_dir().join(format!("glyphcraft-included-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("caps.fea"), "feature smcp { sub n by n.sc; } smcp;").unwrap();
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
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Small Capitals").count();
    assert_eq!(named, 1, "it is not offered as well");
    assert_eq!(count(&mut t, "Included files"), 1, "the shared code without a name has one to read");
    // The first feature is chosen when the screen opens, and Properties has the glyphs it makes.
    assert!(comes(&mut t, "Show Shared Code"));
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
    press(&mut t, "Show Shared Code");
    element(&mut t, "Feature Code");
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
    let names: Vec<String> = t.app.session.font().unwrap().features.features.iter().map(|f| f.name.clone()).collect();
    assert_eq!(names, ["liga"]);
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
