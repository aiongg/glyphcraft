//! The user settings commands.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use glyphcraft_engine::settings::Reserved;
use glyphcraft_engine::{EngineError, Session};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

#[test]
fn settings_commands() {
    let mut s = Session::new();
    assert_eq!(run(&mut s, "settings.get", json!({"id": "appearance.displayUnicodeValue"}))["value"], json!(false));
    run(&mut s, "settings.set", json!({"id": "appearance.displayUnicodeValue", "value": true}));
    assert_eq!(run(&mut s, "settings.get", json!({}))["settings"]["appearance.displayUnicodeValue"], json!(true));
    run(&mut s, "settings.set", json!({"id": "appearance.displayUnicodeValue", "value": null}));
    assert_eq!(s.settings().get_bool("appearance.displayUnicodeValue"), Some(false));

    for (params, needle) in [
        (json!({"id": "no.such", "value": 1}), "no.such"),
        (json!({"id": "start.showAtLaunch", "value": "no"}), "start.showAtLaunch"),
        (json!({"id": "fontView.filters", "value": []}), "fontView.filters"),
        (json!({"id": "start.showAtLaunch"}), "value"),
    ] {
        match s.execute("settings.set", &params) {
            Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{message}"),
            other => panic!("{params}: {other:?}"),
        }
    }
    // A command that fails after changing the settings leaves them as they were.
    let steps = json!({"steps": [
        {"command": "settings.set", "params": {"id": "start.showAtLaunch", "value": false}},
        {"command": "settings.set", "params": {"id": "no.such", "value": false}},
    ]});
    let mut s = Session::with_document();
    let e = s.execute("command.batch", &steps).unwrap_err().to_string();
    assert!(e.contains("no.such"), "{e}");
    assert_eq!(s.settings().get_bool("start.showAtLaunch"), Some(true));
    // Reserved ids are read through settings.get and written by their own commands.
    s.settings_mut().set_reserved(Reserved::RecentDocuments, &["/fonts/a.glyphs"]).unwrap();
    assert_eq!(run(&mut s, "settings.get", json!({"id": "file.recentDocuments"}))["value"], json!(["/fonts/a.glyphs"]));
}

#[test]
fn opening_and_saving_record_recent_documents() {
    use glyphcraft_engine::settings::MAX_RECENT_DOCUMENTS;
    let dir = std::env::temp_dir().join(format!("glyphcraft-engine-recent-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let recent = |s: &Session| s.settings().recent_documents();

    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({"path": path("a.glyphcraft")}));
    assert_eq!(recent(&s), [path("a.glyphcraft")]);
    run(&mut s, "file.saveAs", json!({"path": path("b.glyphcraft")}));
    run(&mut s, "file.save", json!({"path": path("c.glyphcraft")}));
    assert_eq!(recent(&s), [path("c.glyphcraft"), path("b.glyphcraft"), path("a.glyphcraft")]);
    // Opening puts a document first, once.
    run(&mut s, "file.open", json!({"path": path("a.glyphcraft")}));
    assert_eq!(recent(&s), [path("a.glyphcraft"), path("c.glyphcraft"), path("b.glyphcraft")]);
    run(&mut s, "file.close", json!({}));
    run(&mut s, "file.open", json!({"path": path("b.glyphcraft")}));
    assert_eq!(recent(&s)[0], path("b.glyphcraft"));
    // A failed open records nothing; a file that is gone is left out when the list is read.
    assert!(s.execute("file.open", &json!({"path": path("missing.glyphcraft")})).is_err());
    std::fs::remove_file(path("c.glyphcraft")).unwrap();
    assert_eq!(recent(&s), [path("b.glyphcraft"), path("a.glyphcraft")]);
    assert_eq!(s.settings().stored_recent_documents().len(), 3, "the stored list keeps it");

    // At most ten, newest first.
    for i in 0..12 {
        run(&mut s, "file.saveAs", json!({"path": path(&format!("n{i}.glyphcraft"))}));
    }
    let list = recent(&s);
    assert_eq!(list.len(), MAX_RECENT_DOCUMENTS);
    assert_eq!(list[0], path("n11.glyphcraft"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn open_recent_lists_opens_and_clears() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-engine-open-recent-{}", std::process::id()));
    for sub in ["one", "two"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let mut s = Session::with_document();
    for name in ["one/A.glyphcraft", "two/A.glyphcraft", "B.glyphcraft"] {
        run(&mut s, "file.saveAs", json!({"path": path(name)}));
    }
    std::fs::remove_file(path("two/A.glyphcraft")).unwrap();

    // Newest first; the repeated name carries its folder; the missing file is flagged and has no index.
    let listed = run(&mut s, "file.recentDocuments", json!({}));
    let rows: Vec<(String, bool, Value)> = listed["documents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["label"].as_str().unwrap().to_string(), d["exists"].as_bool().unwrap(), d["index"].clone()))
        .collect();
    assert_eq!(
        rows,
        [
            ("B.glyphcraft".to_string(), true, json!(0)),
            ("A.glyphcraft — two".to_string(), false, Value::Null),
            ("A.glyphcraft — one".to_string(), true, json!(1)),
        ]
    );

    // Open by index (counting only files that exist) and by path.
    run(&mut s, "file.close", json!({}));
    let opened = run(&mut s, "file.openRecent", json!({"index": 1}));
    assert_eq!(opened["path"], json!(path("one/A.glyphcraft")));
    assert_eq!(s.settings().stored_recent_documents()[0], path("one/A.glyphcraft"));
    let again = run(&mut s, "file.openRecent", json!({"path": path("B.glyphcraft")}));
    assert_eq!(again["path"], json!(path("B.glyphcraft")));

    for (params, needle) in [
        (json!({"path": path("two/A.glyphcraft")}), "no longer exists"),
        (json!({"path": path("never.glyphcraft")}), "not a recent document"),
        (json!({"index": 2}), "below 2"),
        (json!({}), "give `index`, `path` or `clear`"),
        (json!({"index": 0, "path": path("B.glyphcraft")}), "not both"),
        (json!({"clear": true, "index": 0}), "alone"),
    ] {
        match s.execute("file.openRecent", &params) {
            Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{params}: {message}"),
            other => panic!("{params}: {other:?}"),
        }
    }

    assert_eq!(run(&mut s, "file.openRecent", json!({"clear": true}))["cleared"], json!(3));
    assert_eq!(run(&mut s, "file.recentDocuments", json!({}))["documents"], json!([]));
    let e = s.execute("file.openRecent", &json!({"index": 0})).unwrap_err().to_string();
    assert!(e.contains("no recent documents"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reset_colors_returns_every_colour_to_its_default_and_leaves_other_settings() {
    let mut s = Session::new();
    let light = s.settings().get("appearance.color.canvas.light").unwrap();
    let dark = s.settings().get("appearance.color.canvas.dark").unwrap();
    run(&mut s, "settings.set", json!({"id": "appearance.color.canvas.light", "value": "#ff0000"}));
    run(&mut s, "settings.set", json!({"id": "appearance.color.canvas.dark", "value": "#000000"}));
    run(&mut s, "settings.set", json!({"id": "appearance.displayUnicodeValue", "value": true}));
    let r = run(&mut s, "settings.resetColors", json!({}));
    let reset: Vec<&str> = r["reset"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(reset.contains(&"appearance.color.canvas.light") && reset.contains(&"appearance.color.canvas.dark"), "{r}");
    assert!(reset.iter().all(|id| id.starts_with("appearance.color.")), "only colours: {r}");
    assert_eq!(reset.iter().filter(|id| id.ends_with(".light")).count(), reset.iter().filter(|id| id.ends_with(".dark")).count(), "both sets");
    assert_eq!(s.settings().get("appearance.color.canvas.light").unwrap(), light);
    assert_eq!(s.settings().get("appearance.color.canvas.dark").unwrap(), dark);
    assert_eq!(s.settings().get_bool("appearance.displayUnicodeValue"), Some(true), "a setting that is no colour stays");
    // Resetting colours already at their defaults changes nothing and lists the same ids.
    assert_eq!(run(&mut s, "settings.resetColors", json!({}))["reset"], r["reset"]);
}

#[test]
fn settings_schema_describes_every_preference_and_reserved_id() {
    let mut s = Session::new();
    let schema = run(&mut s, "settings.schema", json!({}));
    let listed = schema["settings"].as_array().unwrap();
    let all = run(&mut s, "settings.get", json!({}));
    let ids: Vec<&str> = all["settings"].as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(listed.len(), ids.len(), "one entry for each preference");
    for id in &ids {
        assert_eq!(listed.iter().filter(|e| e["id"] == json!(id)).count(), 1, "{id}");
    }
    let entry = |id: &str| listed.iter().find(|e| e["id"] == json!(id)).unwrap().clone();

    let handle = entry("appearance.handleSize");
    assert_eq!(handle["kind"], "choice");
    assert_eq!(handle["choices"], json!(["small", "regular", "large"]));
    assert_eq!(handle["section"], "appearance");
    assert_eq!(handle["default"], "regular");
    assert_eq!(handle["isSet"], false);
    assert_eq!(entry("editing.leverRatio")["min"], json!(1.0));
    assert_eq!(entry("editing.leverRatio")["max"], json!(100.0));
    assert_eq!(entry("addons.alternatePluginRepos")["section"], "addons");

    // A default that follows another preference names it and resolves to its value.
    run(&mut s, "settings.set", json!({"id": "appearance.guideOpacity", "value": 40}));
    let zones = run(&mut s, "settings.schema", json!({}))["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "appearance.guideOpacity.zones")
        .unwrap()
        .clone();
    assert_eq!(zones["defaultFrom"], "appearance.guideOpacity");
    assert_eq!(zones["value"], json!(40));
    assert_eq!(zones["isSet"], false);

    run(&mut s, "settings.set", json!({"id": "appearance.color.canvas.dark", "value": "#102030"}));
    let schema = run(&mut s, "settings.schema", json!({}));
    let canvas = schema["settings"].as_array().unwrap().iter().find(|e| e["id"] == "appearance.color.canvas.dark").unwrap();
    assert_eq!(canvas["kind"], "color");
    assert_eq!(canvas["isSet"], true);
    assert_eq!(canvas["value"], "#102030");
    assert_eq!(canvas["default"], "#1e1e1e");

    let reserved = schema["reserved"].as_array().unwrap();
    assert_eq!(reserved.len(), Reserved::ALL.len());
    let recent = reserved.iter().find(|r| r["id"] == "file.recentDocuments").unwrap();
    assert!(recent["writtenBy"].as_array().unwrap().contains(&json!("file.open")));
}

#[test]
fn font_settings_schema_has_the_nine_keys_with_their_bounds() {
    let mut s = Session::with_document();
    let schema = run(&mut s, "font.settings.schema", json!({}));
    let list = schema["settings"].as_array().unwrap();
    let keys: Vec<&str> = list.iter().map(|e| e["key"].as_str().unwrap()).collect();
    let got = run(&mut s, "font.settings.get", json!({}));
    let mut expected: Vec<&str> = got.as_object().unwrap().keys().map(String::as_str).collect();
    expected.sort_unstable();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, expected);
    assert_eq!(keys.len(), 9);
    let entry = |key: &str| list.iter().find(|e| e["key"] == json!(key)).unwrap();
    assert_eq!(entry("gridSpacing")["kind"], "number");
    assert_eq!(entry("gridSpacing")["max"], json!(10_000.0));
    assert_eq!(entry("gridSubdivision")["integer"], true);
    assert_eq!(entry("keyboardIncrementShift")["minExclusive"], true);
    assert_eq!(entry("fontType")["choices"], json!(["default", "variable"]));
    // The bounds are the ones font.settings.set enforces, and the value is the open font's.
    run(&mut s, "font.settings.set", json!({"gridSpacing": 5}));
    assert_eq!(run(&mut s, "font.settings.schema", json!({}))["settings"][0]["value"], json!(5.0));
    assert!(s.execute("font.settings.set", &json!({"gridSpacing": 10_001})).is_err());
    assert!(s.execute("font.settings.set", &json!({"keyboardIncrementShift": 0})).is_err());
    assert!(Session::new().execute("font.settings.schema", &json!({})).is_err());
}
