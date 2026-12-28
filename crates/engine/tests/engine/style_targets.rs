//! Which fonts a style goes into (`inStatic`, `inVariable` of `font.instance.set`) and the building blocks of style names
//! (`font.nameParticles.*`): what the exports write and what a saved file keeps.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use glyphcraft_engine::Session;
use serde_json::{Value, json};
use skrifa::MetadataProvider;

use crate::export::TWO_MASTERS;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// The test family (Regular 400, Medium 550, Bold 700, and Hidden at 700, which is switched off) in a folder of its own.
fn family(name: &str) -> (Session, PathBuf) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-style-targets-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("TestSans.glyphs");
    std::fs::write(&path, TWO_MASTERS).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    (s, dir)
}

/// The static files and the named instances of the variable font that `s` exports.
fn exported(s: &mut Session, dir: &std::path::Path) -> (Vec<String>, Vec<String>) {
    let made = run(s, "file.exportStatic", json!({ "destination": dir.join("static"), "timestamp": 0 }));
    let statics = made["fonts"].as_array().unwrap().iter().map(|f| f["instance"].as_str().unwrap().to_string()).collect();
    let made = run(s, "file.exportVariable", json!({ "destination": dir.join("variable"), "timestamp": 0 }));
    let data = std::fs::read(made["fonts"][0]["files"][0]["path"].as_str().unwrap()).unwrap();
    let font = skrifa::FontRef::new(&data).unwrap();
    let name = |id| font.localized_strings(id).english_or_first().unwrap().to_string();
    (statics, font.named_instances().iter().map(|i| name(i.subfamily_name_id())).collect())
}

/// A style for the variable fonts only gets no file, one for the static fonts only no name in the variable font, and
/// every format keeps both choices.
#[test]
fn a_style_goes_into_the_fonts_chosen_for_it() {
    let (mut s, dir) = family("targets");
    run(&mut s, "font.instance.set", json!({ "instances": ["Medium"], "inStatic": false }));
    run(&mut s, "font.instance.set", json!({ "instances": ["Bold"], "inVariable": false }));
    let wanted = (vec!["Regular".to_string(), "Bold".to_string()], vec!["Regular".to_string(), "Medium".to_string()]);
    assert_eq!(exported(&mut s, &dir), wanted);
    for file in ["Kept.glyphs", "Kept.glyphcraft", "Kept.designspace"] {
        let path = dir.join(file);
        run(&mut s, "file.saveAs", json!({ "path": path }));
        let mut opened = Session::new();
        run(&mut opened, "file.open", json!({ "path": path }));
        assert_eq!(exported(&mut opened, &dir), wanted, "{file}");
    }
    run(&mut s, "font.instance.set", json!({ "instances": ["Medium", "Bold"], "inStatic": true, "inVariable": true }));
    let all = ["Regular", "Medium", "Bold"].map(String::from).to_vec();
    assert_eq!(exported(&mut s, &dir), (all.clone(), all));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The building blocks name the styles that are there and add the missing ones at their places, and every format
/// keeps the blocks.
#[test]
fn composed_styles_are_named_after_their_places() {
    let (mut s, dir) = family("particles");
    let german = json!({ "DEU": "Fett" });
    let weights = json!([{ "name": "Regular", "place": 400 }, { "name": "Solid", "place": 650 }, { "name": "Heavy", "place": 700, "names": german }]);
    let set = run(&mut s, "font.nameParticles.set", json!({ "axes": { "wght": weights } }));
    let made = run(&mut s, "font.nameParticles.apply", json!({}));
    assert_eq!(
        (&made["added"][0]["name"], &made["renamed"][0]["name"], &made["renamed"][0]["was"]),
        (&json!("Solid"), &json!("Heavy"), &json!("Bold")),
        "{made}"
    );
    let listed = run(&mut s, "font.instance.list", json!({}));
    let styles: Vec<(&str, f64)> =
        listed["instances"].as_array().unwrap().iter().map(|i| (i["name"].as_str().unwrap(), i["axes"]["wght"].as_f64().unwrap())).collect();
    assert!(styles.contains(&("Solid", 650.0)) && styles.contains(&("Heavy", 700.0)) && styles.contains(&("Regular", 400.0)), "{styles:?}");
    let states = run(&mut s, "font.nameParticles.styles", json!({}));
    assert!(states["styles"].as_array().unwrap().iter().all(|style| style["state"] == "same"), "{states}");
    for file in ["Kept.glyphs", "Kept.glyphcraft", "Kept.designspace"] {
        let path = dir.join(file);
        run(&mut s, "file.saveAs", json!({ "path": path }));
        let mut opened = Session::new();
        run(&mut opened, "file.open", json!({ "path": path }));
        assert_eq!(run(&mut opened, "font.nameParticles.list", json!({})), set, "{file}");
        assert_eq!(run(&mut opened, "font.nameParticles.styles", json!({})), states, "{file}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Add Name Particles on two axes: each added style is at its place on both, also after saving and opening.
#[test]
fn styles_composed_on_two_axes_keep_their_places() {
    let (_, dir) = family("particles-two");
    // The family with a Width axis as well: Regular at width 100, Bold at 75.
    let mut two = TWO_MASTERS.replacen("tag = wght;\n}", "tag = wght;\n},\n{\nname = Width;\ntag = wdth;\n}", 1);
    for (weight, width) in [(400, 100), (550, 100), (700, 75)] {
        two = two.replace(&format!("axesValues = (\n{weight}\n);"), &format!("axesValues = (\n{weight},\n{width}\n);"));
    }
    let path = dir.join("Two.glyphs");
    std::fs::write(&path, two).unwrap();
    let mut s = Session::new();
    run(&mut s, "file.open", json!({ "path": path }));
    let weights = json!([{ "name": "Regular", "place": 400 }, { "name": "Heavy", "place": 650 }]);
    let widths = json!([{ "name": "Regular", "place": 100, "elidable": true }, { "name": "Narrow", "place": 80 }]);
    run(&mut s, "font.nameParticles.set", json!({ "axes": { "wght": weights, "wdth": widths } }));
    run(&mut s, "font.nameParticles.apply", json!({ "rename": false }));
    let places = |s: &mut Session| {
        let listed = run(s, "font.instance.list", json!({}));
        let place = |i: &Value| (i["axes"]["wght"].as_f64().unwrap(), i["axes"]["wdth"].as_f64().unwrap());
        listed["instances"].as_array().unwrap().iter().map(place).collect::<Vec<_>>()
    };
    let made = places(&mut s);
    for at in [(400.0, 80.0), (650.0, 80.0), (650.0, 100.0)] {
        assert!(made.contains(&at), "{at:?} is missing: {made:?}");
    }
    for file in ["Kept.glyphs", "Kept.glyphcraft", "Kept.designspace"] {
        let path = dir.join(file);
        run(&mut s, "file.saveAs", json!({ "path": path }));
        let mut opened = Session::new();
        run(&mut opened, "file.open", json!({ "path": path }));
        assert_eq!(places(&mut opened), made, "{file}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The default master of the variable font and a master it leaves out, together with a style that only the variable
/// font has, are still there in a saved and opened file.
#[test]
fn the_default_and_a_left_out_master_are_kept() {
    let (mut s, dir) = family("masters");
    run(&mut s, "font.customParameters.set", json!({ "scope": "font", "name": "Variable Font Origin", "value": "m02", "addMissing": true }));
    run(&mut s, "font.instance.editVariableFontSetting", json!({ "setting": 0, "masters": ["m02"] }));
    run(&mut s, "font.instance.set", json!({ "instances": ["Medium"], "inStatic": false }));
    let kept = |s: &mut Session| {
        let params = run(s, "font.customParameters.list", json!({ "scope": "font" }));
        let origin = params["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Variable Font Origin").map(|p| p["value"].clone());
        let settings = run(s, "font.instance.variableFontSettings", json!({}));
        let masters = settings["settings"][0]["masters"].as_array().unwrap().iter().map(|m| m["on"].clone()).collect::<Vec<_>>();
        let styles = run(s, "font.instance.list", json!({}));
        let medium =
            styles["instances"].as_array().unwrap().iter().find(|i| i["name"] == "Medium").map(|i| (i["inStatic"].clone(), i["inVariable"].clone()));
        (origin, masters, medium)
    };
    let wanted = (Some(json!("m02")), vec![json!(false), json!(true)], Some((json!(false), json!(true))));
    assert_eq!(kept(&mut s), wanted);
    for file in ["Kept.glyphs", "Kept.glyphcraft"] {
        let path = dir.join(file);
        run(&mut s, "file.saveAs", json!({ "path": path }));
        let mut opened = Session::new();
        run(&mut opened, "file.open", json!({ "path": path }));
        assert_eq!(kept(&mut opened), wanted, "{file}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
