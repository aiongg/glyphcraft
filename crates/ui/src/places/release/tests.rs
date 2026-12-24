//! Export and the pages of Font Info that this folder has, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::file_access::AutomationRoots;
use serde_json::json;

use crate::app::{APP, Msg};
use crate::places::testing::{drag, element, enter, found, go, key, rect, started, steps};
use crate::shell::dock::PanelId;
use crate::testing::TestApp;

/// The window with a font called Harbor.
fn harbor() -> TestApp {
    let mut t = started();
    t.app
        .session
        .edit("a name", |font| {
            font.family_name = "Harbor".into();
            Ok(())
        })
        .unwrap();
    t
}

fn export(t: &mut TestApp, folder: &Path) {
    go(t, json!({"place": "release", "page": "files", "folder": folder}));
}

/// Opens a page of Font Info.
fn page(t: &mut TestApp, name: &str) {
    t.ok("engine.execute", json!({"command": "font.info", "params": {"page": name}}));
    t.frames(5);
}

fn click(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
}

/// Whether the name of a control or a text for a screen reader starts with `name`.
fn there(t: &mut TestApp, name: &str) -> bool {
    found(t, name).is_some()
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
    let mut t = harbor();
    go(&mut t, json!({"place": "release"}));
    enter(&mut t, "Folder", dir.to_str().unwrap());
    // A file for the style and the variable font as TTF, and the style for the web.
    wait(&mut t, "Export 3 Files");
    click(&mut t, "OpenType (OTF)");
    wait(&mut t, "Export 4 Files");
    let before = steps(&t);
    click(&mut t, "Export 4 Files");
    // A new font has the alphabet, most of it not drawn yet.
    click(&mut t, "Export Anyway");
    wait(&mut t, "Files exported: 4");
    assert_eq!(files(&dir), ["Harbor-Medium.otf", "Harbor-Medium.ttf", "Harbor-Medium.woff2", "HarborVF.ttf"]);
    assert_eq!(steps(&t), before, "writing files changes nothing in the font");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The folder is asked for after the button, and another font comes to the front meanwhile: the files are still those of
/// the font whose button was pressed, and its page shows.
#[test]
fn a_folder_is_for_the_font_whose_button_was_pressed() {
    let dir = folder("whose");
    let mut t = harbor();
    let chooser = Arc::new(ScriptedFiles::held());
    t.app.host = Arc::new(Host::builder(APP).files(chooser.clone()).build());
    go(&mut t, json!({"place": "release"}));
    wait(&mut t, "Export 3 Files");
    click(&mut t, "Export 3 Files");
    click(&mut t, "Export Anyway");
    assert_eq!(chooser.open(), 1);
    let asked = t.app.session.active().unwrap().id;
    t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
    t.frames(3);
    assert_ne!(t.app.session.active().unwrap().id, asked);
    chooser.answer(Picked::Paths(vec![dir.clone()])).unwrap();
    t.frames(4);
    assert_eq!(t.app.session.active().unwrap().id, asked);
    if there(&mut t, "Export Anyway") {
        click(&mut t, "Export Anyway");
    }
    wait(&mut t, "Files exported: 3");
    assert_eq!(files(&dir), ["Harbor-Medium.ttf", "Harbor-Medium.woff2", "HarborVF.ttf"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A format chosen while the question about empty letters stands starts another check: the answer given before that is
/// through writes the files afterwards.
#[test]
fn an_answer_during_a_check_writes_the_files_after_it() {
    let dir = folder("during");
    let mut t = harbor();
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    click(&mut t, "Export 3 Files");
    click(&mut t, "OpenType (OTF)");
    click(&mut t, "Export Anyway");
    wait(&mut t, "Files exported: 4");
    assert_eq!(files(&dir).len(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A request that presses the button writes only inside the automation roots, though the person chose the folder and the
/// export runs on a thread of its own. The person's own press is not confined.
#[test]
fn a_pressed_button_writes_inside_the_automation_roots() {
    let (dir, root) = (folder("beyond"), folder("root"));
    let mut t = harbor();
    t.by_person();
    let to_files = CommandRef::with_params("places.go", json!({"place": "release", "page": "files", "folder": dir}));
    t.app.run_now(Msg::Shell(to_files), false).unwrap();
    t.frames(3);
    t.app.control.roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    wait(&mut t, "Export 3 Files");
    click(&mut t, "Export 3 Files");
    click(&mut t, "Export Anyway");
    wait(&mut t, "Files exported: 0");
    assert_eq!(files(&dir), [""; 0]);
    // The page says it, and why, once.
    assert_eq!((told(&mut t, "Files exported: 0"), told(&mut t, "outside the write root")), (1, 1));
    for button in ["Export 3 Files", "Export Anyway"] {
        let at = rect(&mut t, button).center();
        drag(&mut t, egui::PointerButton::Primary, at, at);
    }
    wait(&mut t, "Files exported: 3");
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
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    t.by_person();
    let write = CommandRef::with_params("places.go", json!({"place": "release", "page": "files", "folder": dir, "write": true}));
    t.app.run_now(Msg::Shell(write), false).unwrap();
    t.app.control.roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    t.ok("ui.move", json!({"x": 5, "y": 5}));
    wait(&mut t, "Files exported: 3");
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
    wait(&mut t, "Export 3 Files");
    t.app.control.roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["n"], "value": 600}}));
    wait(&mut t, "Problems");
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

/// The repair is one step in the history.
#[test]
fn letters_in_another_order_are_repaired_by_one_button() {
    let dir = folder("turned");
    let mut t = turned();
    let drawn = t.app.session.font().unwrap().glyph("o").unwrap().layers.clone();
    export(&mut t, &dir);
    wait(&mut t, "Problems");
    assert!(!there(&mut t, "o: "), "nobody has to draw it");
    let before = steps(&t);
    click(&mut t, "Fix 1");
    wait(&mut t, "Export 3 Files");
    assert_eq!(steps(&t), before + 1);
    let o = t.app.session.font().unwrap().glyph("o").unwrap().clone();
    assert_eq!(o.layers.len(), drawn.len(), "no copy is kept");
    assert_eq!(o.layers[0], drawn[0]);
    let turned: Vec<_> = drawn[1].shapes.iter().rev().cloned().collect();
    assert_eq!(o.layers[1].shapes, turned);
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

/// The bar over the panel counts what the checks find, the files among it, and its button leads to them.
#[test]
fn errors_are_counted_and_lead_to_the_checks() {
    let mut t = unmatched();
    go(&mut t, json!({"place": "release"}));
    wait(&mut t, "Show Errors");
    assert!(t.frames.texts().iter().any(|run| run.text.starts_with("Errors: ")));
    click(&mut t, "Show Errors");
    let places = t.app.places.as_ref().unwrap();
    assert_eq!(places.first.place, "edit");
    assert!(places.dock.is_open(PanelId::Own("edit.checks")));
}

#[test]
fn letters_that_do_not_match_are_named_with_what_is_wrong_and_lead_to_the_repair() {
    let dir = folder("stops");
    let mut t = unmatched();
    export(&mut t, &dir);
    wait(&mut t, "Problems");
    let why = "o: Bold has other nodes than Regular";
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

/// A page of Font Info opens over the place from `places.go` too.
#[test]
fn names_and_credits_are_typed_and_emptied() {
    let mut t = started();
    go(&mut t, json!({"place": "release", "page": "names"}));
    t.frames(3);
    enter(&mut t, "Family name", "Harbor");
    enter(&mut t, "Name of Medium", "Book");
    let font = t.app.session.font().unwrap();
    assert_eq!((font.family_name.as_str(), font.instances[0].name.as_str()), ("Harbor", "Book"));
    page(&mut t, "credits");
    enter(&mut t, "Version", "1.25");
    enter(&mut t, "Designer", "Ada Example");
    enter(&mut t, "Copyright", "Copyright 2026 Ada Example");
    click(&mut t, "Use the SIL Open Font License");
    let value = |t: &TestApp, key: &str| t.app.session.font().unwrap().info.properties.value(key).unwrap_or_default().to_string();
    let font = t.app.session.font().unwrap();
    assert_eq!((font.version_major, font.version_minor), (1, 250));
    assert_eq!(value(&t, "designers"), "Ada Example");
    assert!(value(&t, "licenseURL").starts_with("https://"));
    click(&mut t, "Next version");
    assert_eq!(t.app.session.font().unwrap().version_minor, 251);
    let id = element(&mut t, "Designer");
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.key", json!({"key": "Backspace"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(3);
    assert_eq!(value(&t, "designers"), "");
}

#[test]
fn a_font_without_styles_gets_one_for_each_drawing() {
    let mut t = started();
    t.app
        .session
        .edit("no styles", |font| {
            Arc::make_mut(&mut font.instances).clear();
            Ok(())
        })
        .unwrap();
    page(&mut t, "names");
    click(&mut t, "Add a style for each drawn weight");
    assert_eq!(t.app.session.font().unwrap().instances.len(), 2);
}

#[test]
fn typed_lines_go_to_every_weight_and_every_kind_of_program_as_one_step() {
    let mut t = started();
    page(&mut t, "lines");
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
    page(&mut t, "lines");
    wait(&mut t, "Make room for every glyph");
    click(&mut t, "Make room for every glyph");
    let font = t.app.session.font().unwrap();
    assert!(font.masters.iter().all(|m| format!("{:?}", m.params.get("winAscent")).contains("1900")));
}

/// The check at a style leaves its files out and brings them back; the variable font stays.
#[test]
fn the_check_at_a_style_leaves_it_out_of_the_files() {
    let mut t = started();
    go(&mut t, json!({"place": "release"}));
    wait(&mut t, "Export 3 Files");
    let before = steps(&t);
    click(&mut t, "Medium");
    assert!(!t.app.session.font().unwrap().instances[0].exports);
    assert_eq!(steps(&t), before + 1);
    wait(&mut t, "Export 1 File");
    click(&mut t, "Medium");
    assert!(t.app.session.font().unwrap().instances[0].exports);
}

/// The options reach the compiler: a hinted TTF has a font program.
#[test]
fn a_font_is_hinted_when_one_asks_for_it() {
    let dir = folder("hinted");
    let mut t = harbor();
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    click(&mut t, "Remove overlaps");
    click(&mut t, "Hint automatically");
    click(&mut t, "Export 3 Files");
    click(&mut t, "Export Anyway");
    wait(&mut t, "Files exported: 3");
    let ttf = std::fs::read(dir.join("Harbor-Medium.ttf")).unwrap();
    assert!(ttf[..ttf.len().min(512)].windows(4).any(|tag| tag == b"fpgm"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The panel is 360 wide however wide the panes of the other places are.
#[test]
fn the_panel_has_its_own_least_width() {
    let mut t = started();
    go(&mut t, json!({"place": "release"}));
    let head = rect(&mut t, "Formats");
    assert!(head.width() > 340.0, "{head:?}");
    assert!(rect(&mut t, "Install Test Font").top() > head.bottom());
}

/// Hand-written code that names an empty letter would not compile without it: that letter stays, the others can go.
#[test]
fn an_empty_letter_that_feature_code_names_stays_in_the_files() {
    let dir = folder("code");
    let mut t = started();
    let name = |t: &TestApp, code: u32| t.app.session.font().unwrap().glyphs.iter().find(|g| g.unicodes.contains(&code)).unwrap().name.clone();
    let q = name(&t, 0x71);
    t.app.session.execute("font.features.addFeature", &json!({"tag": "ss01", "code": format!("sub n by {q};")})).unwrap();
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    click(&mut t, "Export 3 Files");
    assert!(!there(&mut t, "Leave Out"));
    click(&mut t, "Leave Others Out");
    wait(&mut t, "Files exported: 3");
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
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    let before = steps(&t);
    key(&mut t, "Return", json!({}));
    assert!(t.frames.texts().iter().any(|run| run.text.starts_with("Empty glyphs: ")));
    assert!(files(&dir).is_empty(), "nothing is written before the answer");
    click(&mut t, "Leave Out");
    wait(&mut t, "Files exported: 3");
    let ttf = files(&dir).into_iter().find(|name| name.ends_with("Medium.ttf")).unwrap();
    let mut written = glyphcraft_engine::Session::default();
    written.execute("file.open", &json!({"path": dir.join(ttf)})).unwrap();
    let font = written.font().unwrap();
    assert!(font.glyphs.iter().any(|g| g.unicodes.contains(&0x6E)) && !font.glyphs.iter().any(|g| g.unicodes.contains(&0x70)));
    assert!(t.app.session.font().unwrap().glyph("p").unwrap().export);
    assert_eq!(steps(&t), before);
    let _ = std::fs::remove_dir_all(&dir);
}
