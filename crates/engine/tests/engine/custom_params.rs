//! The custom-parameter commands: `font.customParameters.list`, `.describe`, `.add`, `.set`,
//! `.remove`, the catalogue checks behind them, and precedence at export.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::model::{Font, Instance};
use glyphcraft_engine::{EngineError, Session};
use serde_json::{Value, json};
use skrifa::raw::TableProvider;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The refusal message of a command that must fail, after checking the font did not change.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.font().unwrap().clone();
    let e = match s.execute(id, &p) {
        Err(e) => e,
        Ok(v) => panic!("{id} {p} succeeded: {v}"),
    };
    let after = s.font().unwrap();
    let same =
        Arc::ptr_eq(&before.info, &after.info) && Arc::ptr_eq(&before.masters, &after.masters) && Arc::ptr_eq(&before.instances, &after.instances);
    assert!(same, "{id} {p} changed the font");
    match e {
        EngineError::BadParams { message, .. } => message,
        other => other.to_string(),
    }
}

fn font_params(s: &mut Session) -> Vec<Value> {
    run(s, "font.customParameters.list", json!({"scope": "font"}))["parameters"].as_array().unwrap().clone()
}

/// A font with one master and one export at the master, so every scope has one target.
fn session_with_instance() -> Session {
    let mut font = Font::new("Precedence Sans");
    Arc::make_mut(&mut font.instances).push(Instance { name: "Regular".into(), ..Instance::default() });
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

#[test]
fn add_checks_each_kind_and_refuses_bad_values() {
    let mut s = Session::with_document();
    let add = |name: &str, value: Value| json!({"scope": "font", "name": name, "value": value});
    // Numbers, also in text, are stored as numbers.
    assert_eq!(run(&mut s, "font.customParameters.add", add("typoAscender", json!("800")))["value"], json!(800));
    assert_eq!(run(&mut s, "font.customParameters.add", add("Use Typo Metrics", json!(1)))["value"], json!(true));
    assert_eq!(run(&mut s, "font.customParameters.add", add("glyphOrder", json!("A\nB")))["value"], json!(["A", "B"]));
    assert_eq!(run(&mut s, "font.customParameters.add", add("gasp Table", json!({"8": 10, "65535": 15})))["value"]["8"], json!(10));
    assert_eq!(run(&mut s, "font.customParameters.add", add("Name Table Entry", json!("25; Prefix")))["value"], json!("25; Prefix"));
    // Without a value, the kind's empty value.
    assert_eq!(run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Write lastChange"}))["value"], json!(false));
    assert_eq!(font_params(&mut s).len(), 6);

    for (name, value, needle) in [
        ("typoAscender", json!("tall"), "a number"),
        ("Use Typo Metrics", json!(["on"]), "a boolean"),
        ("glyphOrder", json!({"A": 1}), "a list"),
        ("gasp Table", json!(8), "a dictionary"),
        ("Name Table Entry", json!("1; Family"), "name ID 1"),
        ("versionString", json!("1.0"), "Version"),
        ("Scale to UPM", json!(8), "16"),
        ("Mystery Parameter", Value::Null, "value"),
    ] {
        let message = refused(&mut s, "font.customParameters.add", add(name, value));
        assert!(message.contains(needle), "{name}: {message}");
    }
    assert_eq!(font_params(&mut s).len(), 6);
}

#[test]
fn name_properties_scopes_aliases_and_unknown_names() {
    let mut s = session_with_instance();
    // A name property lands in the properties, not in the parameter list.
    let out = run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "designers", "value": "Ann"}));
    assert_eq!(out["property"], json!(true));
    assert_eq!(s.font().unwrap().info.properties.value("designers"), Some("Ann"));
    assert!(font_params(&mut s).is_empty());
    assert!(refused(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "designer", "value": "Bo"})).contains("already"));
    assert!(refused(&mut s, "font.customParameters.add", json!({"scope": "master", "name": "styleNames", "value": "Bo"})).contains("masters"));
    // A master takes the General fields it is offered.
    run(&mut s, "font.customParameters.add", json!({"scope": "master", "name": "designers", "value": "Bo"}));
    run(&mut s, "font.customParameters.set", json!({"scope": "master", "name": "vendorID", "value": "FCFT", "addMissing": true}));
    let master = &s.font().unwrap().masters[0];
    assert_eq!((master.properties.value("designers"), master.properties.value("vendorID")), (Some("Bo"), Some("FCFT")));
    assert!(master.params.is_empty());
    run(&mut s, "font.customParameters.set", json!({"scope": "font", "name": "designers", "value": {"dflt": "Ann", "DEU": "Anna"}}));
    run(&mut s, "font.customParameters.remove", json!({"scope": "font", "name": "designers"}));
    assert!(s.font().unwrap().info.properties.get("designers").is_none());

    // A parameter whose entry names its scopes is refused elsewhere.
    let message = refused(&mut s, "font.customParameters.add", json!({"scope": "master", "name": "glyphOrder", "value": ["A"]}));
    assert!(message.contains("master"), "{message}");

    // The long spelling is stored under the short one, and both find the row.
    let out = run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "openTypeOS2TypoAscender", "value": 790}));
    assert_eq!(out["name"], json!("typoAscender"));
    run(&mut s, "font.customParameters.set", json!({"scope": "font", "name": "openTypeOS2TypoAscender", "value": 795}));
    assert_eq!(font_params(&mut s)[0]["value"], json!(795));
    // `description` and `openTypeNameDescription` are one entry of the catalogue.
    for query in ["description", "openTypeNameDescription"] {
        let found = run(&mut s, "font.customParameters.describe", json!({"query": query}));
        let names: Vec<&str> =
            found["parameters"].as_array().unwrap().iter().filter_map(|p| p["name"].as_str()).filter(|n| n.contains("escription")).collect();
        assert_eq!(names, ["descriptions"], "{query}");
    }
    let master_only = run(&mut s, "font.customParameters.describe", json!({"scope": "master"}));
    assert!(master_only["parameters"].as_array().unwrap().iter().all(|p| p["scopes"].as_array().unwrap().contains(&json!("master"))));

    // An unknown name is kept with its value, marked, and survives saving and opening.
    run(&mut s, "font.customParameters.add", json!({"scope": "instance", "name": "Master Name", "value": "Display"}));
    let rows = run(&mut s, "font.customParameters.list", json!({"scope": "instance"}));
    assert_eq!(rows["parameters"][0]["known"], json!(false));
    let dir = std::env::temp_dir().join(format!("glyphcraft-custom-params-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("unknown.glyphcraft").to_string_lossy().into_owned();
    run(&mut s, "file.saveAs", json!({"path": path}));
    let mut other = Session::new();
    run(&mut other, "file.open", json!({"path": path}));
    let rows = run(&mut other, "font.customParameters.list", json!({"scope": "instance"}));
    assert_eq!(rows["parameters"][0]["name"], json!("Master Name"));
    assert_eq!(rows["parameters"][0]["value"], json!("Display"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn duplicates_index_checkbox_and_undo() {
    let mut s = Session::with_document();
    let add = |name: &str, value: Value| json!({"scope": "font", "name": name, "value": value});
    run(&mut s, "font.customParameters.add", add("typoAscender", json!(800)));
    run(&mut s, "font.customParameters.add", add("typoAscender", json!(810)));
    let rows = font_params(&mut s);
    assert_eq!((rows[0]["duplicate"].clone(), rows[1]["duplicate"].clone()), (json!(false), json!(true)));
    assert_eq!(rows[1]["index"], json!(1));
    // Two rows of one name: set and remove need `index`.
    assert!(refused(&mut s, "font.customParameters.set", json!({"scope": "font", "name": "typoAscender", "value": 1})).contains("index"));
    run(&mut s, "font.customParameters.set", json!({"scope": "font", "name": "typoAscender", "index": 1, "enabled": false}));
    let rows = font_params(&mut s);
    assert_eq!(rows[1]["enabled"], json!(false));
    assert!(rows[1].get("duplicate").is_none(), "a disabled row is not counted");
    run(&mut s, "font.customParameters.remove", json!({"scope": "font", "name": "typoAscender", "index": 0}));
    assert_eq!(font_params(&mut s)[0]["value"], json!(810));

    // Each command is one undo step.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font_params(&mut s).len(), 2);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert!(font_params(&mut s).is_empty());
}

#[test]
fn several_targets_change_in_one_step() {
    let mut font = Font::new("Two Exports");
    for name in ["Regular", "Bold"] {
        Arc::make_mut(&mut font.instances).push(Instance { name: name.into(), ..Instance::default() });
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    // With two exports the target must be named.
    assert!(refused(&mut s, "font.customParameters.add", json!({"scope": "instance", "name": "typoAscender", "value": 800})).contains("targets"));
    run(
        &mut s,
        "font.customParameters.add",
        json!({"scope": "instance", "targets": ["Regular", {"index": 1}], "name": "typoAscender", "value": 800}),
    );
    assert!(s.font().unwrap().instances.iter().all(|m| m.params.get("typoAscender").is_some()));
    let bold = run(&mut s, "font.customParameters.list", json!({"scope": "instance", "target": "Bold"}));
    assert_eq!(bold["target"]["index"], json!(1));
    assert_eq!(bold["parameters"][0]["value"], json!(800));
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().instances.iter().all(|m| m.params.is_empty()));
}

#[test]
fn hostile_values_are_refused() {
    let mut s = Session::with_document();
    let huge = "x".repeat(5 << 20);
    assert!(refused(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "note", "value": huge})).contains("more than"));
    let many: Vec<Value> = (0..100_000).map(|i| json!(format!("g{i}"))).collect();
    assert!(refused(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "glyphOrder", "value": many})).contains("more than"));
    assert!(refused(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Mystery", "value": [1, null]})).contains("null"));
}

/// sTypoAscender of the one font `file.exportStatic` builds.
fn typo_ascender(s: &mut Session) -> i16 {
    let out = run(s, "file.exportStatic", json!({"timestamp": 1_700_000_000}));
    let bytes = base64::engine::general_purpose::STANDARD.decode(out["dataBase64"].as_str().unwrap()).unwrap();
    skrifa::FontRef::new(&bytes).unwrap().os2().unwrap().s_typo_ascender()
}

#[test]
fn precedence_export_over_master_over_font_and_the_checkbox() {
    let mut s = session_with_instance();
    for (scope, value) in [("font", 700), ("master", 750), ("instance", 790)] {
        run(&mut s, "font.customParameters.add", json!({"scope": scope, "name": "typoAscender", "value": value}));
    }
    assert_eq!(typo_ascender(&mut s), 790);
    // A disabled row is kept but not used: the master's value counts.
    run(&mut s, "font.customParameters.set", json!({"scope": "instance", "name": "typoAscender", "enabled": false}));
    assert_eq!(typo_ascender(&mut s), 750);
    run(&mut s, "font.customParameters.remove", json!({"scope": "master", "name": "typoAscender"}));
    assert_eq!(typo_ascender(&mut s), 700);
}

#[test]
fn value_lists_syntaxes_and_missing_master_warnings() {
    let mut s = Session::with_document();
    let add = |name: &str, value: Value| json!({"scope": "font", "name": name, "value": value});
    // A value list: describe reports it, a choice is stored as the list spells it, others are refused.
    let found = run(&mut s, "font.customParameters.describe", json!({"query": "Post Table Type"}));
    let entry = found["parameters"].as_array().unwrap().iter().find(|p| p["name"] == json!("Post Table Type")).unwrap().clone();
    assert_eq!((entry["choices"].clone(), entry["checked"].clone()), (json!(["2", "3"]), json!(true)));
    assert_eq!(run(&mut s, "font.customParameters.add", add("Post Table Type", json!("3")))["value"], json!(3));
    let message = refused(&mut s, "font.customParameters.set", json!({"scope": "font", "name": "Post Table Type", "value": 4}));
    assert!(message.contains("2, 3"), "{message}");
    assert_eq!(font_params(&mut s)[0]["value"], json!(3));

    // Syntaxes and ranges from the handbook: a refused set changes nothing.
    run(&mut s, "font.customParameters.add", add("panose", json!([2, 0, 5, 3, 0, 0, 0, 2, 0, 4])));
    let message = refused(&mut s, "font.customParameters.set", json!({"scope": "font", "name": "panose", "value": [2, 0, 5]}));
    assert!(message.contains("ten"), "{message}");
    assert!(refused(&mut s, "font.customParameters.add", add("vendorID", json!("ABCDE"))).contains("vendor id"));
    assert!(refused(&mut s, "font.customParameters.add", add("gasp Table", json!({"8": 99}))).contains("flags"));

    // A value naming a master the font lacks is kept, with a warning; a known master gives none.
    let out = run(&mut s, "font.customParameters.add", add("Get Hints From Master", json!("Nowhere")));
    assert!(out["warnings"][0].as_str().unwrap().contains("Nowhere"), "{out}");
    assert_eq!(s.font().unwrap().info.params.get("Get Hints From Master").and_then(|v| v.as_str()), Some("Nowhere"));
    let master = s.font().unwrap().masters[0].name.clone();
    let out = run(&mut s, "font.customParameters.set", json!({"scope": "font", "name": "Get Hints From Master", "value": master}));
    assert!(out.get("warnings").is_none(), "{out}");
}

/// Checking the box of a name property nobody set would otherwise report a change that did not happen.
#[test]
fn enabling_a_name_property_the_font_lacks_is_refused() {
    let mut s = Session::with_document();
    let e = refused(&mut s, "font.customParameters.set", json!({"scope": "font", "name": "designers", "enabled": true}));
    assert!(e.contains("has no `designers`"), "{e}");
}

/// The list a UFO saved from the open document has for `name`.
fn saved_list(s: &Session, name: &str) -> String {
    let files = glyphcraft_io_ufo::ufo::write(s.font().unwrap()).unwrap();
    let text: String = String::from_utf8(files["fontinfo.plist"].clone()).unwrap().split_whitespace().collect();
    let list = text.split_once(&format!("<key>{name}</key><array>")).unwrap().1.split_once("</array>").unwrap().0;
    list.replace("<integer>", "").replace("</integer>", " ").trim().to_string()
}

/// A list a master did not have is the user's too, however it is given, also where one was deleted.
#[test]
fn a_list_given_to_a_master_without_one_is_saved_in_a_ufo() {
    let name = "postscriptBlueValues";
    let value = json!([-20, 0, 480, 495]);
    let mut donor = Session::with_document();
    run(&mut donor, "font.customParameters.add", json!({"scope": "master", "name": name, "value": value}));
    let text = run(&mut donor, "font.info.copyRows", json!({"scope": "master", "target": "m01", "keys": [name]}))["text"].clone();
    let mut s = Session::new();
    s.add_document(Font::new("Lists"), None).unwrap();
    let zones = saved_list(&s, name);
    assert_ne!(zones, "-20 0 480 495");
    for (id, params) in [
        ("font.customParameters.add", json!({"scope": "master", "name": name, "value": value})),
        ("font.customParameters.set", json!({"scope": "master", "name": name, "value": value, "addMissing": true})),
        ("font.info.pasteRows", json!({"scope": "master", "targets": "m01", "text": text})),
    ] {
        run(&mut s, id, params);
        assert_eq!(saved_list(&s, name), "-20 0 480 495", "{id}");
        run(&mut s, "font.customParameters.remove", json!({"scope": "master", "name": name}));
        assert_eq!(saved_list(&s, name), zones, "{id}");
    }
}

/// Zones set since replace a list a UFO's reader kept, until the user sets or pastes a value; the native
/// file keeps that, and undo takes it back.
#[test]
fn a_list_kept_from_a_ufo_is_the_users_once_set_or_pasted() {
    use glyphcraft_engine::model::AlignmentZone;
    use glyphcraft_io_ufo::ufo;
    let name = "postscriptBlueValues";
    let mut files = ufo::write(&Font::new("Lists")).unwrap();
    let info = String::from_utf8(files["fontinfo.plist"].clone()).unwrap();
    // A pair the reader cannot make a zone of, so both lists are kept.
    let odd = info.replace("<integer>-216</integer>\n      <integer>-200</integer>", "<integer>-200</integer>\n      <integer>-216</integer>");
    assert_ne!(odd, info);
    files.insert("fontinfo.plist".into(), odd.into_bytes());
    let mut font = ufo::read(&files).unwrap();
    Arc::make_mut(&mut font.masters)[0].zones.push(AlignmentZone { pos: 650.0, size: 12.0 });
    let saved = |s: &Session| saved_list(s, name);

    let mut donor = Session::with_document();
    run(&mut donor, "font.customParameters.add", json!({"scope": "master", "name": name, "value": [-20, 0, 480, 495]}));
    let text = run(&mut donor, "font.info.copyRows", json!({"scope": "master", "target": "m01", "keys": [name]}))["text"].clone();
    let ways = [
        ("font.customParameters.set", json!({"scope": "master", "name": name, "value": [-20, 0, 480, 495]})),
        ("font.info.pasteRows", json!({"scope": "master", "targets": "m01", "text": text})),
    ];
    let dir = std::env::temp_dir().join(format!("glyphcraft-kept-lists-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (id, params) in ways {
        let mut s = Session::new();
        s.add_document(font.clone(), None).unwrap();
        assert_eq!(saved(&s), "650 662", "{id}");
        // The checkbox gives the list no value.
        for on in [false, true] {
            run(&mut s, "font.customParameters.set", json!({"scope": "master", "name": name, "enabled": on}));
        }
        assert_eq!(saved(&s), "650 662", "{id}");
        run(&mut s, id, params);
        assert_eq!(saved(&s), "-20 0 480 495", "{id}");
        let path = dir.join("kept.glyphcraft").to_string_lossy().into_owned();
        let mut copy = Session::new();
        copy.add_document(s.font().unwrap().clone(), None).unwrap();
        run(&mut copy, "file.saveAs", json!({"path": path}));
        let mut other = Session::new();
        run(&mut other, "file.open", json!({"path": path}));
        assert_eq!(saved(&other), "-20 0 480 495", "{id}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(saved(&s), "650 662", "{id}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
