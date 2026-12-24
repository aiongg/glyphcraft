//! Release, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::file_access::AutomationRoots;
use serde_json::json;

use crate::app::{APP, Msg};
use crate::places::testing::{drag, element, enter, go, key, rect, started, steps};
use crate::testing::TestApp;

fn page(name: &str) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "release", "page": name}));
    t
}

fn click(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
}

/// Whether an element's name starts with `name`.
fn there(t: &mut TestApp, name: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["label"].as_str().is_some_and(|n| n.starts_with(name)))
}

/// How many texts for a screen reader have `words` in them.
fn told(t: &mut TestApp, words: &str) -> usize {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let has = |e: &&serde_json::Value| e["role"] == "label" && e["value"].as_str().is_some_and(|text| text.contains(words));
    all["elements"].as_array().unwrap().iter().filter(has).count()
}

/// Runs frames until an element called `name` is there; the work is done on other threads.
fn wait(t: &mut TestApp, name: &str) {
    for _ in 0..600 {
        if there(t, name) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
        t.frames(2);
    }
    element(t, name);
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-release-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn files(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    out.sort();
    out
}

#[test]
fn one_button_writes_every_format_into_the_folder() {
    let dir = folder("all");
    let mut t = page("names");
    enter(&mut t, "Family name", "Harbor");
    go(&mut t, json!({"place": "release", "page": "files", "folder": dir}));
    // A file for the style and one for all weights as .ttf, and the style for the web.
    wait(&mut t, "Write 3 files");
    click(&mut t, "For print shops");
    wait(&mut t, "Write 4 files");
    let before = steps(&t);
    click(&mut t, "Write 4 files");
    // A new font has the alphabet, most of it not drawn yet.
    click(&mut t, "Write anyway");
    wait(&mut t, "Files: Files written: 4");
    assert_eq!(files(&dir), ["Harbor-Medium.otf", "Harbor-Medium.ttf", "Harbor-Medium.woff2", "HarborVF.ttf"]);
    assert_eq!(steps(&t), before, "writing files changes nothing in the font");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The folder is asked for after the button, and another font comes to the front meanwhile: the files are still those of
/// the font whose button was pressed, and its page shows.
#[test]
fn a_folder_is_for_the_font_whose_button_was_pressed() {
    let dir = folder("whose");
    let mut t = page("names");
    let chooser = Arc::new(ScriptedFiles::held());
    t.app.host = Arc::new(Host::builder(APP).files(chooser.clone()).build());
    enter(&mut t, "Family name", "Harbor");
    go(&mut t, json!({"place": "release", "page": "files"}));
    wait(&mut t, "Write 3 files");
    click(&mut t, "Write 3 files");
    click(&mut t, "Write anyway");
    assert_eq!(chooser.open(), 1);
    let asked = t.app.session.active().unwrap().id;
    t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
    t.frames(3);
    assert_ne!(t.app.session.active().unwrap().id, asked);
    chooser.answer(Picked::Paths(vec![dir.clone()])).unwrap();
    t.frames(4);
    assert_eq!(t.app.session.active().unwrap().id, asked);
    if there(&mut t, "Write anyway") {
        click(&mut t, "Write anyway");
    }
    wait(&mut t, "Files: Files written: 3");
    assert_eq!(files(&dir), ["Harbor-Medium.ttf", "Harbor-Medium.woff2", "HarborVF.ttf"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A format chosen while the question about empty letters stands starts another check: the answer given before that is
/// through writes the files afterwards.
#[test]
fn an_answer_during_a_check_writes_the_files_after_it() {
    let dir = folder("during");
    let mut t = page("names");
    enter(&mut t, "Family name", "Harbor");
    go(&mut t, json!({"place": "release", "page": "files", "folder": dir}));
    wait(&mut t, "Write 3 files");
    click(&mut t, "Write 3 files");
    click(&mut t, "For print shops");
    click(&mut t, "Write anyway");
    wait(&mut t, "Files: Files written: 4");
    assert_eq!(files(&dir).len(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A request that presses the button writes only inside the automation roots, though the person chose the folder and the
/// export runs on a thread of its own. The person's own press is not confined.
#[test]
fn a_pressed_button_writes_inside_the_automation_roots() {
    let (dir, root) = (folder("beyond"), folder("root"));
    let mut t = page("names");
    enter(&mut t, "Family name", "Harbor");
    t.by_person();
    let to_files = CommandRef::with_params("places.go", json!({"place": "release", "page": "files", "folder": dir}));
    t.app.run_now(Msg::Shell(to_files), false).unwrap();
    t.frames(3);
    t.app.control.roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    wait(&mut t, "Write 3 files");
    click(&mut t, "Write 3 files");
    click(&mut t, "Write anyway");
    wait(&mut t, "Files: Nothing was written");
    assert_eq!(files(&dir), [""; 0]);
    // The page says it, and why, once.
    assert_eq!((told(&mut t, "Nothing was written"), told(&mut t, "outside the write root")), (1, 1));
    for button in ["Write 3 files", "Write anyway"] {
        let at = rect(&mut t, button).center();
        drag(&mut t, egui::PointerButton::Primary, at, at);
    }
    wait(&mut t, "Files: Files written: 3");
    assert_eq!(files(&dir).len(), 3);
    for dir in [dir, root] {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The person chose where the files go, and a request moves the pointer in the pass that begins to write them.
#[test]
fn files_the_person_asked_for_are_written_while_a_request_is_carried() {
    let (dir, root) = (folder("person"), folder("person-root"));
    let mut t = started();
    t.app
        .session
        .edit("only what is drawn", |font| {
            font.glyphs.retain(|g| g.layers.iter().any(|l| !l.shapes.is_empty()));
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "release", "page": "files", "folder": dir}));
    wait(&mut t, "Write 3 files");
    t.by_person();
    let write = CommandRef::with_params("places.go", json!({"place": "release", "page": "files", "folder": dir, "write": true}));
    t.app.run_now(Msg::Shell(write), false).unwrap();
    t.app.control.roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    t.ok("ui.move", json!({"x": 5, "y": 5}));
    wait(&mut t, "Files: Files written: 3");
    assert_eq!(files(&dir).len(), 3);
    for dir in [dir, root] {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What the page says of the files is worked out inside the automation roots: a request can read it.
#[test]
fn the_plan_reads_inside_the_automation_roots() {
    let dir = folder("plan");
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(dir.join("outside.fea"), "sub a by b;\n").unwrap();
    let mut t = started();
    for (command, params) in [
        ("file.saveAs", json!({"path": root.join("Mine.glyphcraft")})),
        ("font.features.addFeature", json!({"tag": "liga", "code": "include(../outside.fea);"})),
    ] {
        t.ok("engine.execute", json!({"command": command, "params": params}));
    }
    go(&mut t, json!({"place": "release", "page": "files"}));
    wait(&mut t, "Write 3 files");
    t.app.control.roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["n"], "value": 600}}));
    wait(&mut t, "Files: To settle first");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The window with a font whose o does not blend: Bold's lacks a corner that Light's has.
fn unmatched() -> TestApp {
    let mut t = started();
    t.app
        .session
        .edit("a corner less", |font| {
            let mut o = font.glyph_mut("o")?;
            if let Some(glyphcraft_model::Shape::Path(path)) = o.layers.get_mut(1).and_then(|l| l.shapes.first_mut()) {
                path.nodes.pop();
            }
            Ok(())
        })
        .unwrap();
    t
}

/// The window with a font whose o has a triangle beside its box, which Bold has first.
fn turned() -> TestApp {
    use glyphcraft_model::{Node, NodeKind, Path, Shape};
    let mut t = started();
    let corners = [(0.0, -200.0), (90.0, -200.0), (40.0, -120.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
    t.app
        .session
        .edit("a triangle", |font| {
            let mut o = font.glyph_mut("o")?;
            for (i, layer) in o.layers.iter_mut().enumerate() {
                let at = if i == 0 { layer.shapes.len() } else { 0 };
                layer.shapes.insert(at, Shape::Path(Path::new(true, corners.to_vec())));
            }
            Ok(())
        })
        .unwrap();
    t
}

/// The same button with the same number in Checks and in Files. It is one step in the history.
#[test]
fn letters_in_another_order_are_repaired_by_one_button_in_checks_and_files() {
    let dir = folder("turned");
    let mut t = turned();
    let drawn = t.app.session.font().unwrap().glyph("o").unwrap().layers.clone();
    go(&mut t, json!({"place": "release", "page": "checks"}));
    wait(&mut t, "Fix 1, Not the same points in every weight");
    go(&mut t, json!({"place": "release", "page": "files", "folder": dir}));
    wait(&mut t, "Files: To settle first: 1");
    assert!(!there(&mut t, "o: "), "nobody has to draw it");
    let before = steps(&t);
    click(&mut t, "Fix 1");
    wait(&mut t, "Write 3 files");
    assert_eq!(steps(&t), before + 1);
    let o = t.app.session.font().unwrap().glyph("o").unwrap().clone();
    assert_eq!(o.layers.len(), drawn.len(), "no copy is kept");
    assert_eq!(o.layers[0], drawn[0]);
    let turned: Vec<_> = drawn[1].shapes.iter().rev().cloned().collect();
    assert_eq!(o.layers[1].shapes, turned);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A path of o runs the other way round in Bold: the drawings join, and what lies between them turns inside out. Files
/// names the letter and repairs it with the same button; Checks counts it among what keeps files from being written.
#[test]
fn a_letter_that_runs_the_other_way_round_stops_the_files_until_it_is_repaired() {
    let dir = folder("opposite");
    let mut t = started();
    let bold = t.app.session.font().unwrap().masters[1].id.clone();
    let good = t.app.session.font().unwrap().glyph("o").unwrap().layers.clone();
    t.app.session.execute("path.reverseContours", &json!({"glyph": "o", "layer": bold, "shapes": [0]})).unwrap();
    go(&mut t, json!({"place": "release", "page": "files", "folder": dir}));
    wait(&mut t, "Files: To settle first: 1");
    let before = steps(&t);
    click(&mut t, "Fix 1");
    wait(&mut t, "Write 3 files");
    assert_eq!(steps(&t), before + 1);
    assert_eq!(t.app.session.font().unwrap().glyph("o").unwrap().layers, good);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The space is there, the no-break space is not.
#[test]
fn the_space_that_is_missing_is_named() {
    let mut t = started();
    t.app
        .session
        .edit("no such space", |font| {
            let names: Vec<String> = font.glyphs.iter().filter(|g| g.unicodes.contains(&0xA0)).map(|g| g.name.clone()).collect();
            for name in names {
                font.glyph_mut(&name)?.unicodes.clear();
            }
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "release", "page": "checks"}));
    wait(&mut t, "No no-break space");
    assert!(!there(&mut t, "No space"));
}

/// The number is of the font as it is now, files and all; what stopped when one left begins again.
#[test]
fn the_row_of_checks_has_a_number_once_everything_was_looked_at() {
    let mut t = unmatched();
    for place in ["release", "edit", "release"] {
        go(&mut t, json!({"place": place}));
    }
    wait(&mut t, "Checks: Faults: ");
    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["n"], "value": 777}}));
    t.frames(2);
    assert!(there(&mut t, "Checks: Checking…"));
    assert!(!there(&mut t, "Checks: Faults: "));
    wait(&mut t, "Checks: Faults: ");
}

/// Checks says that not every file could be looked at and leads to Files, which has the repair and the way back.
#[test]
fn checks_and_files_lead_to_each_other() {
    let mut t = unmatched();
    go(&mut t, json!({"place": "release", "page": "checks"}));
    wait(&mut t, "Files not checked");
    assert!(!there(&mut t, "No faults"));
    click(&mut t, "Files not checked");
    wait(&mut t, "o: Bold has other points than Regular");
    click(&mut t, "All checks");
    wait(&mut t, "Files not checked");
}

/// The audit report takes the room of the list: one stays in Release, also when a run ends in it.
#[test]
fn the_audit_report_opens_over_the_page_one_is_on() {
    let mut t = page("checks");
    wait(&mut t, "Details");
    click(&mut t, "List of checks");
    click(&mut t, "Audit report");
    wait(&mut t, "Back");
    t.ok("engine.execute", json!({"command": "audit.start", "params": {"scope": ["source"]}}));
    t.frames(10);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "release");
    assert!(!there(&mut t, "List of checks"));
    click(&mut t, "Back");
    wait(&mut t, "List of checks");
}

#[test]
fn letters_that_do_not_match_are_named_with_what_is_wrong_and_lead_to_the_repair() {
    let dir = folder("stops");
    let mut t = unmatched();
    go(&mut t, json!({"place": "release", "page": "files", "folder": dir}));
    wait(&mut t, "Files: To settle first: 1");
    let why = "o: Bold has other points than Regular";
    assert!(there(&mut t, why) && !there(&mut t, "Fix"), "no order makes them match");
    // The letter leads to its drawing.
    click(&mut t, "o");
    let shown = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
    assert_eq!((&shown["place"], &shown["glyph"]), (&json!("edit"), &json!("o")));
    key(&mut t, "Escape", json!({}));
    // Escape leads back to the page.
    wait(&mut t, why);
    click(&mut t, why);
    let shown = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
    assert_eq!((&shown["place"], &shown["glyph"]), (&json!("weights"), &json!("o")));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn names_and_credits_are_typed_and_emptied() {
    let mut t = page("names");
    enter(&mut t, "Family name", "Harbor");
    enter(&mut t, "Name of Medium", "Book");
    let font = t.app.session.font().unwrap();
    assert_eq!((font.family_name.as_str(), font.instances[0].name.as_str()), ("Harbor", "Book"));
    go(&mut t, json!({"place": "release", "page": "credits"}));
    enter(&mut t, "Version", "1.25");
    enter(&mut t, "Designer", "Ada Example");
    enter(&mut t, "Copyright", "Copyright 2026 Ada Example");
    click(&mut t, "Use the SIL Open Font License");
    let value = |t: &TestApp, key: &str| t.app.session.font().unwrap().info.properties.value(key).unwrap_or_default().to_string();
    let font = t.app.session.font().unwrap();
    assert_eq!((font.version_major, font.version_minor), (1, 250));
    assert_eq!(value(&t, "designers"), "Ada Example");
    assert!(value(&t, "licenseURL").starts_with("https://"));
    assert!(there(&mut t, "Credits and rights: Version 1.250"));
    click(&mut t, "Next version");
    assert_eq!(t.app.session.font().unwrap().version_minor, 251);
    let id = element(&mut t, "Designer");
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.key", json!({"key": "Backspace"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
    assert_eq!(value(&t, "designers"), "");
    assert!(there(&mut t, "Credits and rights: Missing: Designer"));
}

#[test]
fn a_font_without_styles_gets_one_for_each_drawing() {
    let mut t = page("files");
    t.app
        .session
        .edit("no styles", |font| {
            std::sync::Arc::make_mut(&mut font.instances).clear();
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "release", "page": "names"}));
    click(&mut t, "Add a style for each drawn weight");
    assert_eq!(t.app.session.font().unwrap().instances.len(), 2);
}

#[test]
fn the_parts_are_reached_by_key_and_the_checks_show() {
    let mut t = page("files");
    for _ in 0..4 {
        key(&mut t, "ArrowUp", json!({}));
    }
    wait(&mut t, "Details");
    assert!(there(&mut t, "Font for"));
    key(&mut t, "ArrowDown", json!({}));
    assert!(there(&mut t, "Above"));
}

#[test]
fn typed_lines_go_to_every_weight_and_every_kind_of_program_as_one_step() {
    let mut t = page("lines");
    let before = steps(&t);
    enter(&mut t, "Above", "930");
    let font = t.app.session.font().unwrap();
    let texts: Vec<String> = font.masters.iter().map(|m| format!("{:?} {:?}", m.params.get("typoAscender"), m.params.get("hheaAscender"))).collect();
    assert!(texts.iter().all(|t| t.matches("930").count() == 2), "{texts:?}");
    assert_eq!((font.masters.len(), steps(&t)), (2, before + 1));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert!(t.app.session.font().unwrap().masters.iter().all(|m| m.params.get("hheaAscender").is_none()));
}

#[test]
fn letters_that_windows_cuts_off_get_room() {
    let mut t = started();
    t.app.session.execute("path.addRectangle", &json!({"glyph": "H", "x": 80, "y": 0, "width": 100, "height": 1900})).unwrap();
    go(&mut t, json!({"place": "release", "page": "lines"}));
    wait(&mut t, "Line spacing: Letters cut off: 1");
    click(&mut t, "Make room for every letter");
    wait(&mut t, "Line spacing: ");
    assert!(!there(&mut t, "Make room for every letter"));
    let font = t.app.session.font().unwrap();
    assert!(font.masters.iter().all(|m| format!("{:?}", m.params.get("winAscent")).contains("1900")));
}

#[test]
fn letters_without_a_drawing_are_named() {
    let mut t = started();
    t.app.session.execute("glyph.addGlyphs", &json!({"text": "p"})).unwrap();
    go(&mut t, json!({"place": "release", "page": "letters"}));
    wait(&mut t, "Letters: Still empty: ");
}

/// The languages that are nearly there and those the font writes each have a row for the others.
#[test]
fn both_lists_of_languages_open_by_themselves() {
    let mut t = page("letters");
    wait(&mut t, "More languages");
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let more = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "More languages");
    let ids: std::collections::BTreeSet<&str> = more.map(|e| e["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 2, "each has an id of its own");
}

/// The check at a style leaves its files out, and Undo brings them back.
#[test]
fn the_check_at_a_style_leaves_it_out_of_the_files() {
    let mut t = page("files");
    wait(&mut t, "Becomes a file: Medium");
    let before = steps(&t);
    click(&mut t, "Becomes a file: Medium");
    assert!(!t.app.session.font().unwrap().instances[0].exports);
    assert_eq!(steps(&t), before + 1);
    click(&mut t, "Becomes a file: Medium");
    assert!(t.app.session.font().unwrap().instances[0].exports);
}

/// Hand-written code that names an empty letter would not compile without it: that letter stays, the others can go.
#[test]
fn an_empty_letter_that_feature_code_names_stays_in_the_files() {
    let dir = folder("code");
    let mut t = started();
    let name = |t: &TestApp, code: u32| t.app.session.font().unwrap().glyphs.iter().find(|g| g.unicodes.contains(&code)).unwrap().name.clone();
    let q = name(&t, 0x71);
    t.app.session.execute("font.features.addFeature", &json!({"tag": "ss01", "code": format!("sub n by {q};")})).unwrap();
    go(&mut t, json!({"place": "release", "page": "files", "folder": dir}));
    wait(&mut t, "Write 3 files");
    click(&mut t, "Write 3 files");
    assert!(!there(&mut t, "Leave them out"));
    click(&mut t, "Leave the others out");
    wait(&mut t, "Files: Files written: 3");
    let ttf = files(&dir).into_iter().find(|name| name.ends_with("Medium.ttf")).unwrap();
    let mut written = glyphcraft_engine::Session::default();
    written.execute("file.open", &json!({"path": dir.join(ttf)})).unwrap();
    let has = |code: u32| written.font().unwrap().glyphs.iter().any(|g| g.unicodes.contains(&code));
    assert_eq!((has(0x71), has(0x70)), (true, false), "q is named, p is not");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A letter without a drawing is named before the files are written; leaving it out changes the files and not the font.
#[test]
fn empty_letters_are_asked_about_and_can_be_left_out() {
    let dir = folder("empty");
    let mut t = started();
    t.app.session.execute("glyph.addGlyphs", &json!({"text": "p"})).unwrap();
    go(&mut t, json!({"place": "release", "page": "files", "folder": dir}));
    wait(&mut t, "Write 3 files");
    let before = steps(&t);
    click(&mut t, "Write 3 files");
    assert!(t.frames.texts().iter().any(|run| run.text.starts_with("Empty letters: ")));
    assert!(files(&dir).is_empty(), "nothing is written before the answer");
    click(&mut t, "Leave them out");
    wait(&mut t, "Files: Files written: 3");
    let ttf = files(&dir).into_iter().find(|name| name.ends_with("Medium.ttf")).unwrap();
    let mut written = glyphcraft_engine::Session::default();
    written.execute("file.open", &json!({"path": dir.join(ttf)})).unwrap();
    let font = written.font().unwrap();
    assert!(font.glyphs.iter().any(|g| g.unicodes.contains(&0x6E)) && !font.glyphs.iter().any(|g| g.unicodes.contains(&0x70)));
    assert!(t.app.session.font().unwrap().glyph("p").unwrap().export);
    assert_eq!(steps(&t), before);
    let _ = std::fs::remove_dir_all(&dir);
}
