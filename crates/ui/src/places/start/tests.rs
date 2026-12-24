#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use serde_json::{Value, json};

use crate::places::testing::{element, go, key, rect, started};
use crate::testing::TestApp;

/// The window as it opens without a font.
fn empty() -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.frames(3);
    t
}

fn place(t: &mut TestApp) -> Value {
    t.ok("ui.inspect", json!({}))["places"]["first"]["place"].clone()
}

fn fonts(t: &TestApp) -> usize {
    t.app.session.documents().len()
}

fn click(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

#[test]
fn the_window_opens_at_start_and_a_new_font_leads_to_its_letters() {
    for way in ["New Font…", "N"] {
        let mut t = empty();
        assert_eq!((place(&mut t), fonts(&t)), (json!("start"), 0));
        assert!(!t.app.view.start.open, "no Start Window over it");
        if way == "N" {
            key(&mut t, "n", json!({}))
        } else {
            click(&mut t, way)
        }
        t.frames(4);
        assert_eq!((place(&mut t), fonts(&t)), (json!("glyphs"), 1), "{way}");
    }
}

#[test]
fn closing_the_last_font_returns_to_start_and_the_next_one_opens_in_edit() {
    let mut t = started();
    assert_eq!(place(&mut t), json!("weights"));
    t.ok("engine.execute", json!({"command": "file.close", "params": {"discard": true}}));
    t.frames(3);
    assert_eq!((place(&mut t), fonts(&t)), (json!("start"), 0));
    t.app.session = crate::places::testing::font();
    t.frames(3);
    assert_eq!(place(&mut t), json!("edit"));
}

/// A font opens in Edit the first time, and then where its file was looked at last, also after a restart. Going from one
/// open font to the other leaves the place.
#[test]
fn a_font_opens_in_edit_or_in_its_last_place() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-places-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let run = |t: &mut TestApp, id: &str, params: Value| {
        t.ok("engine.execute", json!({"command": id, "params": params}));
        t.frames(3);
    };
    let (one, two) = (dir.join("One.glyphcraft"), dir.join("Two.glyphcraft"));
    let mut t = started();
    run(&mut t, "file.saveAs", json!({"path": one}));
    std::fs::copy(&one, &two).unwrap();
    go(&mut t, json!({"place": "marks"}));
    run(&mut t, "file.open", json!({"path": two}));
    assert_eq!((place(&mut t), fonts(&t)), (json!("edit"), 2), "it is new here");
    go(&mut t, json!({"place": "features"}));
    run(&mut t, "file.close", json!({}));
    assert_eq!((place(&mut t), fonts(&t)), (json!("features"), 1), "the other font was open all the time");
    go(&mut t, json!({"place": "marks"}));
    let kept = t.app.places.as_ref().unwrap().stored_value();

    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.places = Some(crate::places::frame::Places::of(Default::default(), crate::places::frame::arrange::Setups::read(&kept)));
    for (file, last) in [(&two, "features"), (&one, "marks")] {
        run(&mut t, "file.open", json!({"path": file}));
        assert_eq!(place(&mut t), json!(last));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_open_font_and_a_recent_file_are_listed_and_open() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-start-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = started();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Mine.glyphcraft")}}));
    t.ok("engine.execute", json!({"command": "file.close", "params": {}}));
    t.frames(3);
    click(&mut t, "Mine");
    assert_eq!((place(&mut t), fonts(&t)), (json!("edit"), 1));
    go(&mut t, json!({"place": "start"}));
    assert_eq!(place(&mut t), json!("start"), "one can look at Start with a font open");
    key(&mut t, "Enter", json!({}));
    assert_eq!((place(&mut t), fonts(&t)), (json!("edit"), 1), "the open font is the first of the list");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every way to a place, and every control of the bar, without a font.
#[test]
fn nothing_needs_a_font_that_is_not_there() {
    let mut t = empty();
    for d in crate::places::PLACES {
        let reply = t.call("engine.execute", json!({"command": "places.go", "params": {"place": d.id}}));
        assert_eq!(reply["ok"], d.id == "start", "{}: {reply}", d.id);
        t.frames(2);
        assert_eq!(place(&mut t), json!("start"));
    }
    for name in ["g", "d", "s", "k", "1", "Escape", "Backslash", "ArrowDown", "Enter", "Tab"] {
        key(&mut t, name, json!({}));
        assert_eq!((place(&mut t), fonts(&t)), (json!("start"), 0), "{name}");
    }
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"window": {"first": {"place": "marks"}, "second": {"place": "edit"}}}}));
    t.frames(3);
    assert_eq!(place(&mut t), json!("start"));
    t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
    t.frames(3);
    assert_eq!(place(&mut t), json!("glyphs"), "a font without a drawn letter begins with its letters");
}

#[test]
fn the_start_window_command_goes_to_start() {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "window.startWindow", "params": {}}));
    t.frames(3);
    assert_eq!(place(&mut t), json!("start"));
    assert!(!t.app.view.start.open);
}

/// The fonts show with their names in their own letters, or with what one types, at the size one sets. Both are there after
/// a restart.
#[test]
fn a_sample_text_and_its_size_show_in_the_recent_fonts_and_are_kept() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-sample-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = started();
    t.app
        .session
        .edit("a name", |font| {
            font.family_name = "Hoho".into();
            Ok(())
        })
        .unwrap();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Mine.glyphcraft")}}));
    t.ok("engine.execute", json!({"command": "file.close", "params": {}}));
    t.frames(3);
    // Words in the letters of a font are no text of the window.
    let written = |t: &TestApp, text: &str| t.frames.texts().iter().filter(|run| run.text == text).count();
    for _ in 0..600 {
        if written(&t, "Mine") == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        t.frames(2);
    }
    assert_eq!((written(&t, "Mine"), written(&t, "Hoho"), written(&t, "Mine.glyphcraft")), (0, 0, 1));

    let sample = |t: &mut TestApp, text: &str| {
        let field = element(t, "Sample text");
        t.ok("ui.set", json!({"element": field, "value": text}));
        t.frames(3);
    };
    sample(&mut t, "xyz");
    let lacking = written(&t, "xyz");
    sample(&mut t, "hon");
    assert_eq!(lacking, written(&t, "hon") + 1, "the window writes only what the font has no letters for");
    assert_eq!(written(&t, "Hoho · Mine.glyphcraft"), 1);

    let usual = rect(&mut t, "Mine.glyphcraft").height();
    let sliders = t.ok("ui.elements", json!({"role": "slider"}));
    let size = sliders["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Size").unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": size}));
    t.frames(3);
    assert!(rect(&mut t, "Mine.glyphcraft").height() > usual, "the middle of the slider is larger");

    let state = |t: &mut TestApp| t.ok("ui.inspect", json!({}))["places"]["window"]["first"]["states"]["start"].clone();
    let left = state(&mut t);
    assert_eq!(left["text"], json!("hon"));
    let stored = t.app.places.as_ref().unwrap().stored_value();
    let mut again = empty();
    again.app.kept_places = Some(stored);
    again.app.places = Some(crate::places::frame::Places::stored(&again.app));
    again.frames(3);
    assert_eq!(state(&mut again), left);

    click(&mut t, "Reset");
    assert_eq!(rect(&mut t, "Mine.glyphcraft").height(), usual);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Types into the field of the page of sets and languages, and takes what it finds first.
fn take(t: &mut TestApp, name: &str) {
    t.ok("ui.text", json!({"text": name}));
    t.frames(3);
    key(t, "Return", json!({}));
    t.frames(3);
}

#[test]
fn a_font_begins_with_sets_and_languages_and_the_button_counts_each_letter_once() {
    let mut t = empty();
    click(&mut t, "Sets and Languages…");
    for name in ["Čeština", "Deutsch", "Greek Core"] {
        take(&mut t, name);
    }
    // One picked and taken out again leaves nothing.
    take(&mut t, "Thai");
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let rows = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Thai");
    let at = rows.max_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap())).unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": at}));
    t.frames(3);
    let label = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let mut labels = all["elements"].as_array().unwrap().iter().filter_map(|e| e["label"].as_str());
        labels.find_map(|l| l.strip_prefix("New Font  ")?.parse::<usize>().ok()).unwrap()
    };
    let count = label(&mut t);
    click(&mut t, "New Font");
    t.frames(4);
    assert_eq!((place(&mut t), fonts(&t)), (json!("glyphs"), 1));
    let font = t.app.session.font().unwrap();
    assert_eq!(font.glyphs.iter().filter(|g| !g.name.starts_with('.')).count(), count, "as many as the button said");
    for (c, times) in [('a', 1), ('ř', 1), ('ß', 1), ('Ω', 1), ('1', 1), (' ', 1), ('ก', 0)] {
        assert_eq!(font.glyphs.iter().filter(|g| g.unicodes.contains(&u32::from(c))).count(), times, "{c:?}");
    }
    let chosen = t.app.places.as_ref().unwrap().languages.now().map(<[String]>::to_vec);
    assert_eq!(chosen, Some(vec!["latin/cs".to_string(), "latin/de".to_string()]), "Glyphs follows the languages it was made for");
}

#[test]
fn escape_leaves_the_page_of_sets_and_languages_and_makes_nothing() {
    let mut t = empty();
    click(&mut t, "Sets and Languages…");
    take(&mut t, "Thai");
    // The first one leaves the field.
    key(&mut t, "Escape", json!({}));
    key(&mut t, "Escape", json!({}));
    t.frames(3);
    element(&mut t, "Open…");
    assert_eq!((place(&mut t), fonts(&t)), (json!("start"), 0));
    click(&mut t, "New Font…");
    t.frames(4);
    let font = t.app.session.font().unwrap();
    assert!(font.glyphs.iter().all(|g| !g.unicodes.contains(&0xE01)), "what was picked is forgotten");
}
