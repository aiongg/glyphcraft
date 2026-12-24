//! Compare, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::file_access::AutomationRoots;
use glyphcraft_model::{Component, Glyph, Layer, Shape};
use serde_json::{Value, json};

use crate::app::{APP, Msg};
use crate::places::testing::{element, enter, go, key, masters, press, sides, started, steps};
use crate::testing::TestApp;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-compare-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The window over the small font, saved as `Mine` in `dir`.
fn saved(dir: &std::path::Path) -> TestApp {
    let mut t = started();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Mine.glyphcraft")}}));
    t.frames(2);
    t
}

fn there(t: &mut TestApp, name: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["label"].as_str().is_some_and(|n| n.starts_with(name)))
}

/// Runs frames until an element called `name` is there; the work is done on another thread.
fn wait(t: &mut TestApp, name: &str) {
    for _ in 0..600 {
        if there(t, name) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
        t.frames(2);
    }
    element(t, name);
}

/// Runs frames until `done` holds.
fn until(t: &mut TestApp, done: impl Fn(&TestApp) -> bool) {
    for _ in 0..600 {
        if done(t) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
        t.frames(2);
    }
    assert!(done(t), "it never happened");
}

/// Makes `glyph` wider at both weights.
fn widen(t: &mut TestApp, glyph: &str, by: f64) {
    t.app
        .session
        .edit("wider", |font| {
            for layer in &mut font.glyph_mut(glyph)?.layers {
                layer.width += by;
            }
            Ok(())
        })
        .unwrap();
}

fn compare(t: &mut TestApp, mut params: Value) {
    params["place"] = json!("compare");
    go(t, params);
}

fn width(t: &TestApp, glyph: &str, master: usize) -> f64 {
    sides(t, glyph, master).1
}

#[test]
fn a_changed_letter_goes_back_to_the_saved_one_at_every_weight_as_one_step() {
    let dir = folder("saved");
    let mut t = saved(&dir);
    let (n, bold) = (width(&t, "n", 0), width(&t, "n", 1));
    widen(&mut t, "n", 40.0);
    widen(&mut t, "o", 25.0);
    let before = steps(&t);
    compare(&mut t, json!({"glyph": "n"}));
    wait(&mut t, "Letters 2");
    wait(&mut t, "Go back to this");
    assert_eq!((width(&t, "n", 0), steps(&t)), (n + 40.0, before), "looking changes nothing");
    key(&mut t, "t", json!({}));
    until(&mut t, |t| width(t, "n", 0) == n);
    assert_eq!((width(&t, "n", 1), steps(&t)), (bold, before + 1));
    wait(&mut t, "Letters 1");
    // The next one is held already, and goes back at one weight alone.
    let o = (width(&t, "o", 0), width(&t, "o", 1));
    press(&mut t, "Only at ");
    until(&mut t, |t| (width(t, "o", 0), width(t, "o", 1)) != o);
    let now = (width(&t, "o", 0), width(&t, "o", 1));
    assert!(now == (o.0 - 25.0, o.1) || now == (o.0, o.1 - 25.0), "{now:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Compare changes the font with a command, so what is built from a letter follows it back.
#[test]
fn a_letter_that_goes_back_takes_the_letters_built_from_it_along() {
    let dir = folder("built");
    let mut t = started();
    t.app
        .session
        .edit("a letter of parts", |font| {
            let widths: Vec<(String, f64)> = font.glyph("o").unwrap().layers.iter().map(|l| (l.id.clone(), l.width)).collect();
            let mut glyph = Glyph::new("oo");
            let part = || Shape::Component(Component::new("o", 0.0, 0.0));
            glyph.layers = widths.iter().map(|(id, width)| Layer { shapes: vec![part()], ..Layer::new(id.as_str(), *width) }).collect();
            font.glyphs.push(glyph);
            Ok(())
        })
        .unwrap();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Mine.glyphcraft")}}));
    t.frames(2);
    let was = (width(&t, "o", 0), width(&t, "oo", 0));
    t.app.session.execute("spacing.setWidth", &json!({"glyphs": ["o"], "value": was.0 + 200.0})).unwrap();
    assert_eq!((width(&t, "o", 0), width(&t, "oo", 0)), (was.0 + 200.0, was.1 + 200.0));
    let before = steps(&t);
    compare(&mut t, json!({"glyph": "o"}));
    wait(&mut t, "Go back to this");
    key(&mut t, "t", json!({}));
    until(&mut t, |t| width(t, "o", 0) == was.0);
    assert_eq!((width(&t, "oo", 0), steps(&t)), (was.1, before + 1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_changed_letter_opens_in_edit_and_escape_comes_back() {
    let dir = folder("opened");
    let mut t = saved(&dir);
    widen(&mut t, "n", 40.0);
    compare(&mut t, json!({"glyph": "n"}));
    wait(&mut t, "Open in Edit");
    press(&mut t, "Open in Edit");
    t.frames(3);
    let now = |t: &TestApp| {
        let first = &t.app.places.as_ref().unwrap().first;
        (first.place, first.focus.glyph.to_string())
    };
    assert_eq!(now(&t), ("edit", "n".to_string()));
    key(&mut t, "Escape", json!({}));
    assert_eq!(now(&t).0, "compare");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_letter_that_is_gone_comes_back_from_another_file_which_stays_as_it_is() {
    let dir = folder("file");
    let mut t = saved(&dir);
    let file = dir.join("Other.glyphcraft");
    std::fs::copy(dir.join("Mine.glyphcraft"), &file).unwrap();
    let kept = std::fs::read(&file).unwrap();
    t.app
        .session
        .edit("one less", |font| {
            font.glyphs.remove("H");
            Ok(())
        })
        .unwrap();
    compare(&mut t, json!({"path": file}));
    wait(&mut t, "Take this letter");
    press(&mut t, "Take this letter");
    until(&mut t, |t| t.app.session.font().unwrap().glyph("H").is_some());
    wait(&mut t, "Letters");
    assert!(masters(&t.app.session).iter().all(|m| t.app.session.font().unwrap().glyph("H").unwrap().layer(m).is_some()));
    assert_eq!(std::fs::read(&file).unwrap(), kept);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A request moves the pointer in the pass that begins to read the file: the file is the person's all the same.
#[test]
fn a_file_the_person_chose_is_read_while_a_request_is_carried() {
    let dir = folder("person");
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let mut t = saved(&dir);
    let file = dir.join("Other.glyphcraft");
    std::fs::copy(dir.join("Mine.glyphcraft"), &file).unwrap();
    t.app
        .session
        .edit("one less", |font| {
            font.glyphs.remove("H");
            Ok(())
        })
        .unwrap();
    t.by_person();
    let chosen = CommandRef::with_params("places.go", json!({"place": "compare", "path": file}));
    t.app.run_now(Msg::Shell(chosen), false).unwrap();
    t.app.control.roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    t.ok("ui.move", json!({"x": 5, "y": 5}));
    wait(&mut t, "Take this letter");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The file chosen while another font is in front is compared with the font one asked about.
#[test]
fn a_chosen_file_is_for_the_font_that_asked() {
    let dir = folder("whose");
    let mut t = saved(&dir);
    let file = dir.join("Other.glyphcraft");
    std::fs::copy(dir.join("Mine.glyphcraft"), &file).unwrap();
    let chooser = Arc::new(ScriptedFiles::held());
    t.app.host = Arc::new(Host::builder(APP).files(chooser.clone()).build());
    let asked = t.app.session.active().unwrap().id;
    compare(&mut t, json!({}));
    press(&mut t, "Choose a file");
    assert_eq!(chooser.open(), 1);
    t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
    t.frames(3);
    assert_ne!(t.app.session.active().unwrap().id, asked);
    chooser.answer(Picked::Paths(vec![file])).unwrap();
    t.frames(4);
    assert_eq!(t.app.session.active().unwrap().id, asked);
    let places = t.ok("ui.inspect", json!({}))["places"].clone();
    assert_eq!(places["first"]["place"], "compare");
    assert!(places["window"].to_string().contains("Other.glyphcraft"), "{places}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_pair_goes_back_to_its_kerning() {
    let dir = folder("pairs");
    let mut t = started();
    let ids = masters(&t.app.session);
    let set = |t: &mut TestApp, value: f64| {
        t.app
            .session
            .edit("kern", |font| {
                for id in &ids {
                    Arc::make_mut(&mut font.kerning).ltr.set(id, "n", "o", value);
                }
                Ok(())
            })
            .unwrap();
    };
    set(&mut t, -20.0);
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Mine.glyphcraft")}}));
    set(&mut t, -55.0);
    let before = steps(&t);
    compare(&mut t, json!({"page": "kerning"}));
    wait(&mut t, "Kerning 1");
    key(&mut t, "t", json!({}));
    let value = |t: &TestApp, id: &str| t.app.session.font().unwrap().kerning.ltr.get(id, "n", "o");
    until(&mut t, |t| value(t, &ids[0]) == Some(-20.0));
    assert_eq!((value(&t, &ids[1]), steps(&t)), (Some(-20.0), before + 1));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A pair of a letter this font lacks does not keep the others from coming.
#[test]
fn all_pairs_come_but_those_of_a_letter_the_font_lacks() {
    let dir = folder("lacking");
    let mut t = started();
    let master = masters(&t.app.session)[0].clone();
    let told = [("n", "o", -20.0), ("o", "n", -30.0), ("n", "H", -90.0)];
    let kern = |t: &mut TestApp, there: bool| {
        t.app
            .session
            .edit("kern", |font| {
                for (first, second, value) in told {
                    Arc::make_mut(&mut font.kerning).ltr.set(&master, first, second, if there { value } else { 5.0 });
                }
                Ok(())
            })
            .unwrap();
    };
    kern(&mut t, true);
    let file = dir.join("Other.glyphcraft");
    for path in [&file, &dir.join("Mine.glyphcraft")] {
        t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": path}}));
    }
    kern(&mut t, false);
    t.app
        .session
        .edit("one less", |font| {
            font.glyphs.remove("H");
            Arc::make_mut(&mut font.kerning).ltr.remove(&master, "n", "H");
            Ok(())
        })
        .unwrap();
    let before = steps(&t);
    compare(&mut t, json!({"path": file, "page": "kerning"}));
    wait(&mut t, "Take all 2");
    press(&mut t, "Take all 2");
    let value = |t: &TestApp, first: &str, second: &str| t.app.session.font().unwrap().kerning.ltr.get(&master, first, second);
    until(&mut t, |t| value(t, "n", "o") == Some(-20.0));
    assert_eq!((value(&t, "o", "n"), value(&t, "n", "H"), steps(&t)), (Some(-30.0), None, before + 1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unchanged_font_is_compared_with_the_version_before_it() {
    let dir = folder("versions");
    let mut t = started();
    t.app.session.set_versions_dir(Some(dir.join("Versions")));
    t.app.session.settings_mut().set(super::VERSIONS, json!(true)).unwrap();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Mine.glyphcraft")}}));
    let n = width(&t, "n", 0);
    widen(&mut t, "n", 40.0);
    t.ok("engine.execute", json!({"command": "file.save", "params": {}}));
    t.frames(2);
    compare(&mut t, json!({}));
    wait(&mut t, "Letters 1");
    press(&mut t, "Go back to all of it");
    until(&mut t, |t| width(t, "n", 0) == n);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_page_shows_with_and_without_differences_and_while_the_font_changes() {
    let dir = folder("pages");
    let mut t = saved(&dir);
    for changed in [false, true] {
        if changed {
            widen(&mut t, "n", 40.0);
            t.app
                .session
                .edit("a name", |font| {
                    font.family_name = "Harbor".into();
                    Ok(())
                })
                .unwrap();
        }
        for page in ["letters", "text", "kerning", "more"] {
            compare(&mut t, json!({"page": page, "with": "saved"}));
            wait(&mut t, if changed { "Letters 1" } else { "Letters" });
            for name in ["ArrowDown", "Tab", "ArrowUp", "ArrowRight", "Tab"] {
                key(&mut t, name, json!({}));
            }
            t.frames(4);
        }
    }
    compare(&mut t, json!({"page": "text"}));
    enter(&mut t, "Type a text", "no on");
    t.frames(6);
    // The held letter goes while it is compared.
    compare(&mut t, json!({"page": "letters", "glyph": "n"}));
    t.app
        .session
        .edit("one less", |font| {
            font.glyphs.remove("n");
            Ok(())
        })
        .unwrap();
    t.frames(4);
    wait(&mut t, "Bring it back");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_cannot_be_read_says_so() {
    let dir = folder("bad");
    let file = dir.join("Bad.otf");
    std::fs::write(&file, b"no font").unwrap();
    let mut t = started();
    compare(&mut t, json!({"path": file}));
    wait(&mut t, "Compare again");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_is_kept_comes_back_and_odd_values_are_left_alone() {
    let mut place = super::Compare::default();
    let state = json!({"page": "kerning", "way": "beside", "size": 1e9, "words": "de"});
    crate::places::Place::restore(&mut place, &state);
    crate::places::Place::restore(&mut place, &json!({"page": "no such", "way": 3, "size": "large"}));
    crate::places::Place::take_work(&mut place, "compare.files", &json!(["relative.otf", 7, "/a/b.otf"]));
    let kept = crate::places::frame::work::whole("compare", &place);
    assert_eq!((&kept["page"], &kept["way"], &kept["size"]), (&json!("kerning"), &json!("beside"), &json!(240.0)));
    if cfg!(unix) {
        assert_eq!(kept["files"], json!(["/a/b.otf"]));
    }
}
