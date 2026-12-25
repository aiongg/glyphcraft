//! What a person is asked before a file command (`file.questions`), what a document opened with
//! (`document.openReport`), the files changed on disk (`file.changedOnDisk`) and what the
//! glyph-set chooser opens with.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::Path as FsPath;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{AutomationRoots, confine};
use glyphcraft_engine::model::{Axis, Color, Component, Glyph, Layer, PaletteEntry, Path, Shape, Snippet};
use glyphcraft_engine::settings::Reserved;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn ask(s: &mut Session, command: &str, params: Value) -> Vec<Value> {
    let r = run(s, "file.questions", json!({"command": command, "params": params}));
    r["questions"].as_array().unwrap().clone()
}

fn ids(question: &Value) -> Vec<&str> {
    question["answers"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect()
}

fn params_of(question: &Value, id: &str) -> Value {
    question["answers"].as_array().unwrap().iter().find(|a| a["id"] == id).unwrap()["params"].clone()
}

/// A glyph with a colour layer that uses a palette row.
fn palette_font() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "colorPalette.addColor", json!({"color": "#FF0000"}));
    s.edit("fixture", |f| {
        let master = f.masters[0].id.clone();
        let mut heart = Glyph::new("heart");
        heart.layers.push(Layer::new(master.as_str(), 500.0));
        let mut colour = Layer::new(master.as_str(), 500.0);
        colour.id = "c0".into();
        colour.info.attrs.color_palette = Some(PaletteEntry::Index(0));
        let mut path = Path::new(true, Vec::new());
        path.info.attrs.fill_color = Some(Color::Palette { index: 0, alpha: 1.0 });
        colour.shapes.push(Shape::Path(path));
        heart.layers.push(colour);
        f.glyphs.push(heart);
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn a_save_that_leaves_data_out_is_asked_about_once() {
    let dir = glyphcraft_testkit::temp_dir("questions-losses");
    let mut s = palette_font();
    assert!(ask(&mut s, "file.save", json!({})).is_empty(), "a never-saved document has nothing to write yet");
    let target = dir.join("Palette.ufo");
    let asked = json!({"path": target, "version": 2});
    assert!(ask(&mut s, "file.saveAs", json!({"path": target, "version": 2, "strict": true})).is_empty());
    let questions = ask(&mut s, "file.saveAs", asked);
    assert_eq!(questions.len(), 1, "{questions:?}");
    assert_eq!(questions[0]["kind"], "losses");
    assert_eq!(questions[0]["format"], "ufo");
    assert_eq!(ids(&questions[0]), ["proceed", "cancel"]);
    assert_eq!(params_of(&questions[0], "cancel"), Value::Null);
    assert!(!target.exists(), "asking writes nothing");
    let proceed = params_of(&questions[0], "proceed");
    assert!(ask(&mut s, "file.saveAs", proceed.clone()).is_empty(), "the answer is not asked again");
    run(&mut s, "file.saveAs", proceed);
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["heart"], "value": 610}));
    assert!(ask(&mut s, "file.save", json!({})).is_empty(), "the file already leaves it out");

    let e = s.execute("file.questions", &json!({"command": "file.close"})).unwrap_err().to_string();
    assert!(e.contains("file.saveAs"), "{e}");
    assert!(s.execute("file.questions", &json!({"command": "file.save", "params": [1]})).is_err());
    assert!(s.execute("file.questions", &json!({"command": "file.save", "params": {"document": 999_999}})).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What no answer can change is no question: a family doesn't fit one UFO, and the command says so.
#[test]
fn a_family_into_one_ufo_is_refused_and_asks_nothing() {
    let dir = glyphcraft_testkit::temp_dir("questions-family");
    let mut s = smart_font();
    s.edit("a second weight", |f| {
        f.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let mut bold = f.default_master()?.clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        bold.location = PerAxis::as_read(vec![900.0]);
        let masters = Arc::make_mut(&mut f.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        masters.push(bold);
        Ok(())
    })
    .unwrap();
    let ufo = json!({"path": dir.join("Family.ufo")});
    for params in [ufo.clone(), json!({"path": dir.join("Family.ufoz")}), json!({"path": dir.join("Family"), "format": "ufo"})] {
        assert!(ask(&mut s, "file.saveAs", params.clone()).is_empty(), "{params}");
        let e = s.execute("file.saveAs", &params).unwrap_err().to_string();
        assert!(e.contains("this font has 2") && e.contains("designspace"), "{e}");
    }
    let mut strict = ufo;
    strict["strict"] = json!(true);
    let e = s.execute("file.saveAs", &strict).unwrap_err().to_string();
    assert!(e.contains("designspace"), "this is said before what would be left out: {e}");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    // An export writes a UFO for each master, and asks as before.
    let export = ask(&mut s, "file.exportUfo", json!({"destination": dir.join("out"), "decomposeSmartStuff": false}));
    assert_eq!(export.iter().map(|q| &q["kind"]).collect::<Vec<_>>(), ["losses"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `_part.bar` with a Width property, placed in `A` with a value of its own.
fn smart_font() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        let master = f.masters[0].id.clone();
        let mut part = Glyph::new("_part.bar");
        for (id, name, width) in [(master.as_str(), None, 200.0), ("wide", Some("Wide"), 600.0)] {
            let mut l = Layer::new(master.as_str(), 600.0);
            l.id = id.into();
            l.info.name = name.map(Into::into);
            l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, width, 100.0)));
            part.layers.push(l);
        }
        f.glyphs.push(part);
        f.glyph_mut("A")?.layer_mut(&master).unwrap().shapes.push(Shape::Component(Component::new("_part.bar", 10.0, 0.0)));
        Ok(())
    })
    .unwrap();
    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Width", "min": 200, "max": 600}));
    let master = s.font().unwrap().masters[0].id.clone();
    run(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": master, "property": "Width", "pole": "min"}));
    run(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "Wide", "property": "Width", "pole": "max"}));
    run(&mut s, "smartComponent.setValue", json!({"glyph": "A", "component": 0, "property": "Width", "value": 400}));
    s
}

#[test]
fn a_ufo_save_offers_smart_components_as_outlines() {
    let dir = glyphcraft_testkit::temp_dir("questions-smart");
    let mut s = smart_font();
    let path = dir.join("Smart.ufo");
    let q = ask(&mut s, "file.saveAs", json!({"path": path}));
    assert_eq!(ids(&q[0]), ["proceed", "outlines", "cancel"], "{q:?}");
    assert_eq!(q[0]["smartComponents"], 1);
    let outlines = params_of(&q[0], "outlines");
    assert_eq!(outlines["smartComponents"], "outlines");
    let again = ask(&mut s, "file.saveAs", json!({"path": path, "smartComponents": "outlines"}));
    assert!(again.first().is_none_or(|q| ids(q).contains(&"components")), "{again:?}");
    // An export has no such choice.
    let export = ask(&mut s, "file.exportUfo", json!({"destination": dir.join("out"), "decomposeSmartStuff": false}));
    assert_eq!(ids(&export[0]), ["proceed", "cancel"], "{export:?}");
    assert_eq!(export[0]["answers"][0]["label"], "Export Anyway");
    let saved = run(&mut s, "file.saveAs", outlines);
    assert!(saved["losses"].to_string().contains("written as outlines"), "{saved}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_changed_on_disk_is_listed_and_asked_about_before_it_is_replaced() {
    let dir = glyphcraft_testkit::temp_dir("questions-changed");
    let path = dir.join("Test.glyphspackage");
    let mut s = Session::with_document();
    run(&mut s, "file.saveAs", json!({"path": path}));
    assert_eq!(run(&mut s, "file.changedOnDisk", json!({}))["documents"], json!([]));
    assert!(ask(&mut s, "file.save", json!({})).is_empty());

    let mut other = Session::new();
    run(&mut other, "file.open", json!({"path": path}));
    run(&mut other, "glyph.newGlyph", json!({"name": "A.alt"}));
    run(&mut other, "file.save", json!({}));

    let listed = run(&mut s, "file.changedOnDisk", json!({}));
    assert_eq!(listed["documents"][0]["path"], json!(path.to_string_lossy()), "{listed}");
    assert_eq!(listed["documents"][0]["modified"], false);
    let q = ask(&mut s, "file.save", json!({}));
    assert_eq!((q.len(), q[0]["kind"].as_str()), (1, Some("changedOnDisk")), "{q:?}");
    assert_eq!(ids(&q[0]), ["replace", "cancel"]);
    let same = ask(&mut s, "file.saveAs", json!({"path": path}));
    assert_eq!(same[0]["kind"], "changedOnDisk", "Save As to the document's own file asks too");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let another_name = dir.join("sub").join("..").join("Test.glyphspackage");
    for command in ["file.save", "file.saveAs"] {
        let q = ask(&mut s, command, json!({"path": another_name}));
        assert_eq!(q.first().map(|q| &q["kind"]), Some(&json!("changedOnDisk")), "{command} by another name of the file: {q:?}");
    }
    assert!(ask(&mut s, "file.saveAs", json!({"path": dir.join("Other.glyphspackage")})).is_empty());
    let replace = params_of(&q[0], "replace");
    assert!(ask(&mut s, "file.save", replace.clone()).is_empty());
    run(&mut s, "file.save", replace);
    assert_eq!(run(&mut s, "file.changedOnDisk", json!({}))["documents"], json!([]));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_document_from_a_newer_file_is_asked_about_the_keys_a_save_leaves_out() {
    let dir = glyphcraft_testkit::temp_dir("questions-newer");
    let (path, other) = (dir.join("Newer.glyphcraft"), dir.join("Older.glyphcraft"));
    run(&mut Session::with_document(), "file.saveAs", json!({"path": path}));
    let text = std::fs::read_to_string(&path).unwrap();
    let newer = text.replacen("\"version\": 3", "\"version\": 99", 1).replacen("\"font\": {", "\"font\": {\n    \"fromTheFuture\": [1],", 1);
    assert_ne!(newer, text);
    std::fs::write(&path, newer).unwrap();

    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    let report = run(&mut s, "file.lossReport", json!({"format": "glyphcraft"}));
    assert!(report["losses"].as_array().unwrap().iter().any(|l| l["family"] == "native" && l["entries"] == 1), "{report}");
    let q = ask(&mut s, "file.saveAs", json!({"path": other, "strict": false}));
    assert_eq!((q.len(), &q[0]["kind"], &q[0]["version"], &q[0]["keys"]), (1, &json!("newerVersion"), &json!(99), &json!(1)), "{q:?}");
    assert_eq!(ids(&q[0]), ["dropNewer", "cancel"]);
    let answer = params_of(&q[0], "dropNewer");
    assert!(ask(&mut s, "file.saveAs", answer.clone()).is_empty());
    run(&mut s, "file.saveAs", answer);
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "value": 611}));
    assert!(ask(&mut s, "file.save", json!({})).is_empty(), "accepted once for the document");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A collection of two fonts with different families.
fn collection(dir: &FsPath) -> std::path::PathBuf {
    let mut s = Session::with_document();
    let (one, two, ttc) = (dir.join("One.ttf"), dir.join("Two.ttf"), dir.join("Both.ttc"));
    for (path, family) in [(&one, "First"), (&two, "Second")] {
        s.edit("family", |f| {
            f.family_name = family.into();
            Ok(())
        })
        .unwrap();
        run(&mut s, "file.exportStatic", json!({"destination": path, "timestamp": 0}));
    }
    run(&mut s, "collection.pack", json!({"fonts": [one, two], "output": ttc}));
    ttc
}

#[test]
fn opening_a_collection_asks_which_member_unless_face_is_given() {
    let dir = glyphcraft_testkit::temp_dir("questions-collection");
    let ttc = collection(&dir);
    let mut s = Session::new();
    let q = ask(&mut s, "file.open", json!({"path": ttc}));
    assert_eq!((q.len(), q[0]["kind"].as_str()), (1, Some("collection")), "{q:?}");
    assert_eq!(ids(&q[0]), ["face:0", "face:1", "cancel"]);
    assert_eq!((q[0]["members"][0]["family"].as_str(), q[0]["members"][1]["family"].as_str()), (Some("First"), Some("Second")));
    let second = params_of(&q[0], "face:1");
    assert!(ask(&mut s, "file.open", second.clone()).is_empty());
    assert!(ask(&mut s, "file.open", json!({"path": ttc, "faces": [0, 1]})).is_empty());
    assert_eq!(s.documents().len(), 0, "asking opens nothing");
    run(&mut s, "file.open", second);
    assert_eq!(s.doc().unwrap().font.family_name, "Second");
    // A single font and a missing file ask nothing: file.open says what is wrong with the latter.
    assert!(ask(&mut s, "file.open", json!({"path": dir.join("One.ttf")})).is_empty());
    assert!(ask(&mut s, "file.open", json!({"path": dir.join("Missing.ttc")})).is_empty());

    // The path inside `params` is held to the automation roots.
    std::fs::create_dir_all(dir.join("in")).unwrap();
    let roots = AutomationRoots::new(Some(&dir.join("in")), None).unwrap().unwrap();
    confine(Some(&roots), || {
        let e = s.execute("file.questions", &json!({"command": "file.open", "params": {"path": ttc}})).unwrap_err().to_string();
        assert!(e.contains("outside the read root"), "{e}");
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_document_keeps_what_it_opened_with_until_a_save_makes_it_obsolete() {
    let dir = glyphcraft_testkit::temp_dir("questions-report");
    let mut source = Session::with_document();
    source
        .edit("fixture", |f| {
            // A glyph that feature code names keeps its name on import, with a warning.
            let mut g = Glyph::new("uni0411");
            g.unicodes.push(0x411);
            g.layers.push(Layer::new(&f.masters[0].id, 600.0));
            f.glyphs.push(g);
            let code = "sub space by uni0411;".to_string();
            Arc::make_mut(&mut f.features).features.push(Snippet { name: "ss01".into(), code, ..Default::default() });
            Ok(())
        })
        .unwrap();
    let ufo = dir.join("Warned.ufo");
    run(&mut source, "file.saveAs", json!({"path": ufo}));

    let mut s = Session::new();
    assert!(s.execute("document.openReport", &json!({})).is_err(), "no document is open");
    let opened = run(&mut s, "file.open", json!({"path": ufo, "keepGlyphNames": false}));
    let id = s.doc().unwrap().id;
    run(&mut s, "file.new", json!({}));
    assert_eq!(run(&mut s, "document.openReport", json!({}))["warnings"], json!([]));
    let report = run(&mut s, "document.openReport", json!({"document": id}));
    assert!(report["warnings"].to_string().contains("uni0411"), "{report}");
    assert_eq!(report["warnings"], opened["warnings"]);
    assert_eq!((&report["viewOnly"], &report["obsolete"]), (&json!(false), &json!(false)));
    assert!(s.execute("document.openReport", &json!({"document": 999_999})).is_err());

    run(&mut s, "document.showPrevious", json!({}));
    run(&mut s, "file.save", json!({}));
    let report = run(&mut s, "document.openReport", json!({"document": id}));
    assert_eq!(report["obsolete"], true, "{report}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_chooser_opens_with_the_last_picks_that_still_exist() {
    let mut s = Session::new();
    let picks = run(&mut s, "glyphData.glyphSets", json!({}))["picks"].clone();
    assert_eq!(picks.as_array().unwrap().len(), 1);
    assert_eq!(picks[0]["script"], "latin");
    assert!(picks[0]["glyphSets"].as_array().unwrap().contains(&json!("latin-core")), "{picks}");

    let stored = json!([
        {"script": "latin", "glyphSets": ["latin-kernel", "latin-removed"]},
        {"script": "cyrillic", "glyphSets": ["cyrillic-removed"]},
        {"script": "klingon"}
    ]);
    s.settings_mut().set_reserved(Reserved::ChooserPicks, &stored).unwrap();
    let r = run(&mut s, "glyphData.glyphSets", json!({"script": "greek"}));
    assert_eq!(r["picks"], json!([{"script": "latin", "glyphSets": ["latin-kernel"]}]), "{r}");
    assert_eq!(run(&mut s, "file.newFromGlyphSets", json!({}))["sets"], json!(["latin-kernel"]));

    // A script picked twice opens with the sets of both picks.
    let twice = json!([{"script": "latin", "glyphSets": ["latin-core"]}, {"script": "latin", "glyphSets": ["latin-kernel"]}]);
    run(&mut s, "file.newFromGlyphSets", json!({"scripts": twice}));
    let r = run(&mut s, "glyphData.glyphSets", json!({}));
    let sets = r["picks"][0]["glyphSets"].as_array().unwrap();
    assert!(sets.len() == 2 && sets.contains(&json!("latin-core")) && sets.contains(&json!("latin-kernel")), "{}", r["picks"]);

    // Nothing stored still exists: the chooser starts as on a fresh install.
    s.settings_mut().set_reserved(Reserved::ChooserPicks, &json!([{"script": "klingon"}])).unwrap();
    assert_eq!(run(&mut s, "glyphData.glyphSets", json!({}))["picks"], picks);
}
