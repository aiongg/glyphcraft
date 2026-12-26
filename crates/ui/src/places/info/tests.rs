//! Font Info, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use craft::ui::runtime::env::WordSet as _;
use glyphcraft_engine::fontinfo::Scope;
use glyphcraft_model::Instance;
use glyphcraft_model::PerAxis;
use serde_json::{Value, json};

use super::{OWN, Page, Where, asked};
use crate::panels::font_info::font_lists::{FontList, FontListWords};
use crate::places::testing::{chord, element, enter, font_at, found, go, key, press, started, started_with, steps};
use crate::testing::TestApp;

fn open(params: Value) -> TestApp {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "font.info", "params": params}));
    t.frames(5);
    t
}

/// Types into what has the keyboard, in place of what is there.
fn write(t: &mut TestApp, text: &str) {
    chord(t, "a");
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
}

/// The last control called `name` whose role begins with `role`: the window stands over what else has the name.
fn control(t: &mut TestApp, role: &str, name: &str) -> Value {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let is = |e: &&Value| e["label"] == name && e["role"].as_str().is_some_and(|r| r.starts_with(role));
    all["elements"].as_array().unwrap().iter().rfind(is).unwrap_or_else(|| panic!("no {role} `{name}` in {all}")).clone()
}

fn click(t: &mut TestApp, role: &str, name: &str) {
    let id = control(t, role, name)["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// The field `name` for a number is open for typing: what one pressed leads the keyboard there.
fn has_keyboard(t: &mut TestApp, name: &str) -> bool {
    control(t, "textInput", name)["focused"] == true
}

/// Picks `row` in the list `name`.
fn pick(t: &mut TestApp, name: &str, row: &str) {
    click(t, "comboBox", name);
    click(t, "menuItem", row);
}

fn property(t: &TestApp, key: &str) -> String {
    t.app.session.font().unwrap().info.properties.value(key).unwrap_or_default().to_string()
}

fn shows(t: &TestApp) -> bool {
    t.app.places.as_ref().unwrap().info.open
}

#[test]
fn a_field_stands_on_one_page_and_parameters_keep_their_names() {
    for (at, (_, key, ..)) in OWN.iter().enumerate() {
        assert!(OWN.iter().skip(at + 1).all(|(_, other, ..)| other != key), "{key}");
    }
    assert!(glyphcraft_engine::fontinfo::catalog::lookup("fsType").is_some_and(|spec| !spec.summary.is_empty()));
}

/// What stands with the drawings is found from Font Info too, first and by the words of other apps; the window closes for it.
#[test]
fn what_font_info_does_not_hold_is_found_from_its_search() {
    for (typed, row) in [("x-height", "Master Regular"), ("cap height", "Master Regular"), ("axis", "Instance Medium")] {
        let mut t = open(json!({}));
        enter(&mut t, "Find field", typed);
        t.frames(3);
        assert!(!shows(&t), "{typed}");
        assert_eq!(t.app.places.as_ref().unwrap().first.place, "weights");
        assert!(found(&mut t, row).is_some(), "{typed}");
    }
    let mut t = open(json!({}));
    enter(&mut t, "Find field", "master");
    t.frames(3);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "weights");
}

/// Tabs without a page stay with the older panel; the name a check gives a field leads to that field.
#[test]
fn the_command_leads_to_a_page_or_to_the_older_panel() {
    let at = |params: Value| asked(&params).unwrap();
    assert_eq!(at(json!({})), Some(Where::default()));
    for tab in ["masters", "exports", "features"] {
        assert_eq!(at(json!({ "tab": tab })), None, "{tab}");
    }
    assert_eq!(at(json!({"tab": "other"})).unwrap().page, Some(Page::Font));
    assert_eq!(at(json!({"key": "openTypeOS2VendorID"})).unwrap().page, Some(Page::Credits));
    let checked = at(json!({"tab": "masters", "field": "master.customParameters.vheaVertAscender"})).unwrap();
    assert_eq!((checked.page, checked.scope, checked.key.as_str()), (Some(Page::More), Some(Scope::Master), "vheaVertAscender"));
    assert_eq!(at(json!({"tab": "font", "field": "font.axes"})).unwrap().page, Some(Page::Names));
    for wrong in [json!({"page": "x"}), json!({"tab": "x"}), json!({"scope": "x"}), json!({"key": "no such field"})] {
        assert!(asked(&wrong).is_err(), "{wrong}");
    }
}

#[test]
fn a_name_typed_in_the_window_is_one_step() {
    let mut t = open(json!({"page": "names"}));
    let (before, name) = (steps(&t), t.app.session.font().unwrap().family_name.clone());
    enter(&mut t, "Family name", "Harbor");
    assert_eq!((t.app.session.font().unwrap().family_name.as_str(), steps(&t)), ("Harbor", before + 1));
    chord(&mut t, "z");
    assert_eq!(t.app.session.font().unwrap().family_name, name);
    assert!(shows(&t));
}

/// Whatever has the keyboard in the window, Undo takes back what was entered there and Redo brings it again: after Tab the
/// list of languages, further on a field, where a letter that is typed and not entered goes first.
#[test]
fn undo_in_the_window_is_the_fonts_after_tab() {
    let mut t = open(json!({"page": "names"}));
    let family = |t: &TestApp| t.app.session.font().unwrap().family_name.clone();
    let name = family(&t);
    click(&mut t, "textInput", "Family name");
    chord(&mut t, "a");
    t.ok("ui.text", json!({"text": "Harbor"}));
    key(&mut t, "Tab", json!({}));
    t.frames(4);
    assert_eq!(family(&t), "Harbor");
    assert_eq!(control(&mut t, "comboBox", "Language")["focused"], true);
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!(family(&t), name);
    key(&mut t, "z", json!({"cmd": true, "shift": true}));
    t.frames(4);
    assert_eq!((family(&t).as_str(), shows(&t)), ("Harbor", true));

    for _ in 0..2 {
        key(&mut t, "Tab", json!({}));
    }
    assert!(has_keyboard(&mut t, "Name of Medium"));
    t.ok("ui.text", json!({"text": "x"}));
    t.frames(2);
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!(family(&t), "Harbor", "the letter goes first");
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!((family(&t), shows(&t)), (name, true));
}

/// What cannot be taken is said at its field, and changes nothing.
#[test]
fn a_wrong_number_is_said_at_its_field() {
    let mut t = open(json!({"page": "font"}));
    let before = steps(&t);
    enter(&mut t, "Subdivision", "x");
    let field = found(&mut t, "Subdivision").unwrap();
    let why = t.frames.texts().iter().find(|x| x.text == "A number").map(|x| x.rect).unwrap();
    assert!(why.top() >= field.top() && why.top() < field.bottom() + 24.0, "{field:?} {why:?}");
    assert_eq!(steps(&t), before);
    enter(&mut t, "Units per em", "2000");
    assert_eq!(t.app.session.font().unwrap().units_per_em, 2000);
}

/// The way to a field that lies far down brings it into view.
#[test]
fn embedding_is_chosen_by_its_name() {
    let mut t = open(json!({"key": "fsType"}));
    pick(&mut t, "Embedding", "Not Allowed");
    let value = format!("{:?}", t.app.session.font().unwrap().info.params.get("fsType"));
    assert!(value.contains('1'), "{value}");
}

/// Another app's word finds the field, Return goes there, and it has the keyboard.
#[test]
fn the_search_goes_to_a_field() {
    let mut t = open(json!({}));
    enter(&mut t, "Find field", "vendor url");
    t.frames(3);
    write(&mut t, "https://example.org");
    assert_eq!(property(&t, "manufacturerURL"), "https://example.org");
}

#[test]
fn search_opens_the_window_at_a_field() {
    let mut t = started();
    chord(&mut t, "k");
    t.ok("ui.text", json!({"text": "fstype"}));
    t.frames(3);
    key(&mut t, "Return", json!({}));
    t.frames(4);
    assert!(shows(&t));
    element(&mut t, "Embedding");
}

/// Every section under the parameters is found by its name and by another word for it, and shows in the window.
#[test]
fn the_sections_of_all_parameters_are_found() {
    let words = FontListWords::english();
    for list in FontList::ALL {
        let title = list.title(&words).as_str();
        // The plus of the section shows there alone, not among the answers.
        let plus = match list {
            FontList::AxisNames => words.add_axis_name.as_str(),
            FontList::Sequences => words.add_sequence.as_str(),
        };
        let other = list.other_words().split(", ").next().unwrap();
        for typed in [title, other] {
            let mut t = open(json!({}));
            enter(&mut t, "Find field", typed);
            t.frames(3);
            assert!(found(&mut t, plus).is_some(), "{typed}");
        }
    }
}

#[test]
fn a_font_without_axes_says_why_it_has_no_names_for_their_values() {
    let mut t = started_with(font_at(&[], &[&[]]));
    t.ok("engine.execute", json!({"command": "font.info", "params": {}}));
    t.frames(5);
    enter(&mut t, "Find field", "stat");
    t.frames(3);
    assert!(t.frames.texts().iter().any(|run| run.text == "The font has no axes."));
}

/// A parameter is found by the name another format gives it, added to the style, and its value typed in its row.
#[test]
fn a_parameter_is_added_to_a_style_by_name() {
    let mut t = open(json!({"page": "more", "scope": "instance"}));
    press(&mut t, "Add Parameter…");
    t.ok("ui.text", json!({"text": "openTypeOS2TypoAscender"}));
    t.frames(4);
    press(&mut t, "typoAscender");
    let value = |t: &TestApp| format!("{:?}", t.app.session.font().unwrap().instances[0].params.get("typoAscender"));
    assert_ne!(value(&t), "None");
    assert!(has_keyboard(&mut t, "typoAscender"));
    write(&mut t, "812");
    assert!(value(&t).contains("812"), "{}", value(&t));
    assert!(t.app.session.font().unwrap().info.params.get("typoAscender").is_none());
    press(&mut t, "Delete Parameter");
    assert_eq!(value(&t), "None");
}

/// The way to a parameter the font lacks leads to a button that adds it.
#[test]
fn a_parameter_one_is_led_to_can_be_added() {
    let mut t = open(json!({"key": "typoAscender"}));
    press(&mut t, "Add typoAscender");
    assert!(t.app.session.font().unwrap().info.params.get("typoAscender").is_some());
    assert!(has_keyboard(&mut t, "typoAscender"));
}

#[test]
fn a_name_in_a_file_is_typed_and_taken_away() {
    let mut t = open(json!({"page": "files"}));
    let own = |t: &TestApp| t.app.session.font().unwrap().instances[0].properties.value("postscriptFontName").map(str::to_string);
    enter(&mut t, "PostScript name", "Harbor-Mid");
    assert_eq!(own(&t).as_deref(), Some("Harbor-Mid"));
    click(&mut t, "textInput", "PostScript name");
    t.ok("ui.key", json!({"key": "Backspace"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
    assert_eq!(own(&t), None);
}

#[test]
fn units_are_scaled_in_a_popover() {
    let mut t = open(json!({"page": "font"}));
    let before = steps(&t);
    press(&mut t, "Scale Font…");
    assert!(has_keyboard(&mut t, "New units per em"));
    chord(&mut t, "a");
    t.ok("ui.text", json!({"text": "2000"}));
    t.frames(2);
    click(&mut t, "button", "Scale");
    let font = t.app.session.font().unwrap();
    let width = font.glyph("n").unwrap().layers[0].width;
    assert_eq!((font.units_per_em, width, steps(&t)), (2000, 960.0, before + 1));
}

/// A page opens over the place from `places.go` too.
#[test]
fn names_and_credits_are_typed_and_emptied() {
    let mut t = started();
    go(&mut t, json!({"place": "release", "page": "names"}));
    t.frames(3);
    enter(&mut t, "Family name", "Harbor");
    enter(&mut t, "Name of Medium", "Book");
    let font = t.app.session.font().unwrap();
    assert_eq!((font.family_name.as_str(), font.instances[0].name.as_str()), ("Harbor", "Book"));
    t.ok("engine.execute", json!({"command": "font.info", "params": {"page": "credits"}}));
    t.frames(5);
    enter(&mut t, "Version", "1.25");
    enter(&mut t, "Designer", "Ada Example");
    pick(&mut t, "License", "SIL Open Font License");
    let font = t.app.session.font().unwrap();
    assert_eq!((font.version_major, font.version_minor), (1, 250));
    assert_eq!(property(&t, "designers"), "Ada Example");
    assert!(property(&t, "licenseURL").starts_with("https://"));
    click(&mut t, "textInput", "Designer");
    t.ok("ui.key", json!({"key": "Backspace"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
    assert_eq!(property(&t, "designers"), "");
}

/// Commercial writes a text of its own and takes the page of the Open Font License away, in one step.
#[test]
fn a_commercial_license_replaces_the_open_one_in_one_step() {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "font.info", "params": {"page": "credits"}}));
    t.frames(5);
    pick(&mut t, "License", "SIL Open Font License");
    // Many fonts give an older address of the license than the one the choice writes.
    let old = "http://scripts.sil.org/OFL";
    t.ok("engine.execute", json!({"command": "font.info.set", "params": {"values": {"licenseURL": old}}}));
    t.frames(3);
    pick(&mut t, "License", "Commercial");
    assert!(property(&t, "licenses").starts_with("This is a commercial font."));
    assert_eq!(property(&t, "licenseURL"), "");
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert!(property(&t, "licenses").contains("SIL Open Font License"));
    assert_eq!(property(&t, "licenseURL"), old);
}

#[test]
fn a_style_becomes_the_bold_one_of_another() {
    let mut t = started();
    t.app
        .session
        .edit("a second style", |font| {
            Arc::make_mut(&mut font.instances).push(Instance { name: "Book".into(), location: PerAxis::as_read(vec![400.0]), ..Instance::default() });
            Ok(())
        })
        .unwrap();
    t.ok("engine.execute", json!({"command": "font.info", "params": {"page": "names"}}));
    t.frames(5);
    let link = |t: &TestApp| {
        let style = &t.app.session.font().unwrap().instances[0];
        (style.is_bold, style.link_style.clone().unwrap_or_default())
    };
    pick(&mut t, "Medium: Bold of", "Book");
    assert_eq!(link(&t), (true, "Book".to_string()));
    pick(&mut t, "Medium: Bold of", "None");
    assert_eq!(link(&t), (false, String::new()));
}

#[test]
fn a_font_without_styles_gets_one_for_each_master() {
    let mut t = started();
    t.app
        .session
        .edit("no styles", |font| {
            Arc::make_mut(&mut font.instances).clear();
            Ok(())
        })
        .unwrap();
    t.ok("engine.execute", json!({"command": "font.info", "params": {"page": "names"}}));
    t.frames(5);
    press(&mut t, "Add Instances from Masters");
    assert_eq!(t.app.session.font().unwrap().instances.len(), 2);
}

#[test]
fn typed_lines_go_to_every_master_and_every_kind_of_program_as_one_step() {
    let mut t = open(json!({"page": "lines"}));
    let before = steps(&t);
    click(&mut t, "spinButton", "Ascender");
    write(&mut t, "930");
    let font = t.app.session.font().unwrap();
    let texts: Vec<String> = font.masters.iter().map(|m| format!("{:?} {:?}", m.params.get("typoAscender"), m.params.get("hheaAscender"))).collect();
    assert!(texts.iter().all(|t| t.matches("930").count() == 2), "{texts:?}");
    assert_eq!((font.masters.len(), steps(&t)), (2, before + 1));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert!(t.app.session.font().unwrap().masters.iter().all(|m| m.params.get("hheaAscender").is_none()));
}

/// The line gap typed for masters that differ leaves the rest of each as it is.
#[test]
fn what_differs_from_master_to_master_stays() {
    let mut t = started();
    let params = json!({"scope": "master", "targets": ["m02"], "name": "winAscent", "value": 910, "addMissing": true});
    t.app.session.execute("font.customParameters.set", &params).unwrap();
    t.ok("engine.execute", json!({"command": "font.info", "params": {"page": "lines"}}));
    t.frames(5);
    click(&mut t, "spinButton", "Line gap");
    write(&mut t, "50");
    let font = t.app.session.font().unwrap();
    let of = |name: &str| -> Vec<String> { font.masters.iter().map(|m| format!("{:?}", m.params.get(name))).collect() };
    assert!(of("hheaLineGap").iter().all(|value| value.contains("50")), "{:?}", of("hheaLineGap"));
    let tops = of("winAscent");
    assert!(!tops[0].contains("910") && tops[1].contains("910"), "{tops:?}");
}

#[test]
fn clipping_is_fitted_to_the_glyphs() {
    let mut t = started();
    t.app.session.execute("path.addRectangle", &json!({"glyph": "H", "x": 80, "y": 0, "width": 100, "height": 1900})).unwrap();
    t.ok("engine.execute", json!({"command": "font.info", "params": {"page": "lines"}}));
    t.frames(5);
    // The glyphs are measured on another thread.
    for _ in 0..600 {
        if control(&mut t, "button", "Fit to Glyphs")["enabled"] == true {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        t.frames(2);
    }
    press(&mut t, "Fit to Glyphs");
    let font = t.app.session.font().unwrap();
    assert!(font.masters.iter().all(|m| format!("{:?}", m.params.get("winAscent")).contains("1900")));
}

/// While the window is in front, plain keys are not the place's behind it, and Escape closes the window alone.
#[test]
fn escape_closes_the_window_and_leaves_the_place() {
    let mut t = open(json!({}));
    let place = |t: &TestApp| t.app.places.as_ref().unwrap().first.place;
    let before = place(&t);
    key(&mut t, "K", json!({}));
    assert_eq!((place(&t), shows(&t)), (before, true));
    key(&mut t, "Escape", json!({}));
    assert_eq!((place(&t), shows(&t)), (before, false));
}
