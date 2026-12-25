//! Export, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use craft_ext::platform::open::Opener;
use glyphcraft_engine::cmd::export_setup::DesignFontFolder;
use glyphcraft_engine::file_access::AutomationRoots;
use serde_json::json;

use crate::app::{APP, Msg};
use crate::places::testing::{drag, element, enter, found, go, key, pick_row, rect, said, started, steps};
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

/// As [`wait`], until the button can be pressed too: after another folder was chosen its name is there before the check is through.
fn wait_ready(t: &mut TestApp, name: &str) {
    let ready = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"role": "button", "prefix": name}));
        all["elements"].as_array().unwrap().iter().any(|e| e["enabled"] == true)
    };
    for _ in 0..600 {
        if ready(t) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
        t.frames(2);
    }
    panic!("`{name}` stays off");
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

/// The page in the browser opened last.
static OPENED: Mutex<Option<PathBuf>> = Mutex::new(None);

fn opened(page: &Path) -> Result<(), String> {
    *OPENED.lock().unwrap() = Some(page.to_path_buf());
    Ok(())
}

/// The switch is off at first. The button and the list count the page like the font files, which it links.
#[test]
fn a_test_page_goes_beside_the_files_and_opens_in_the_browser() {
    let dir = folder("page");
    let mut t = harbor();
    t.app.opener = Opener::new(None, None).with_page(opened);
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    click(&mut t, "Test page for the web");
    wait(&mut t, "Export 4 Files");
    assert!(there(&mut t, "Harbor-Test.html"));
    click(&mut t, "Export 4 Files");
    click(&mut t, "Export Anyway");
    wait(&mut t, "Files exported: 4");
    assert_eq!(files(&dir), ["Harbor-Medium.ttf", "Harbor-Medium.woff2", "Harbor-Test.html", "HarborVF.ttf"]);
    let page = std::fs::read_to_string(dir.join("Harbor-Test.html")).unwrap();
    assert!(page.contains("url(\"Harbor-Medium.woff2\")") && page.contains("url(\"HarborVF.ttf\")"), "{page}");
    assert!(!page.contains("Harbor-Medium.ttf"), "one entry for the style");
    click(&mut t, "Open Test Page");
    assert_eq!(OPENED.lock().unwrap().take(), Some(dir.join("Harbor-Test.html")));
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
    t.confine(AutomationRoots::new(Some(&root), Some(&root)).unwrap());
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
    t.confine(AutomationRoots::new(Some(&root), Some(&root)).unwrap());
    t.ok("ui.move", json!({"x": 5, "y": 5}));
    wait(&mut t, "Files exported: 3");
    assert_eq!(files(&dir).len(), 3);
    for dir in [dir, root] {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What the page says of the files is the person's: it reads what their export reads, also after a request.
#[test]
fn the_plan_reads_what_the_person_may_read() {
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
    t.confine(AutomationRoots::new(Some(&root), Some(&root)).unwrap());
    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["n"], "value": 600}}));
    t.frames(40);
    wait(&mut t, "Export 3 Files");
    assert_eq!(told(&mut t, "Stops the Export"), 0);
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
    wait(&mut t, "Masters don’t match: Regular, Bold");
    let before = steps(&t);
    click(&mut t, "Fix 1 Glyph");
    wait(&mut t, "Export 3 Files");
    assert!(!there(&mut t, "Stops the Export"), "the row goes with its cause");
    assert_eq!(steps(&t), before + 1);
    let o = t.app.session.font().unwrap().glyph("o").unwrap().clone();
    assert_eq!(o.layers.len(), drawn.len(), "no copy is kept");
    assert_eq!(o.layers[0], drawn[0]);
    let turned: Vec<_> = drawn[1].shapes.iter().rev().cloned().collect();
    assert_eq!(o.layers[1].shapes, turned);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The space is there, the no-break space is not. That is a fault of the files, which stands under Files.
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
    wait(&mut t, "Files");
    click(&mut t, "Files");
    wait(&mut t, "Missing no-break space");
    assert!(!there(&mut t, "Missing space"));
}

/// An open path draws nothing in the files, and they are made all the same: it is counted beside what stops the export, and
/// the button of that row leads to the checks.
#[test]
fn an_open_path_is_another_finding_and_leads_to_the_checks() {
    let dir = folder("open");
    let mut t = started();
    t.app
        .session
        .edit("open paths", |font| {
            for layer in &mut font.glyph_mut("o")?.layers {
                if let Some(glyphcraft_model::Shape::Path(path)) = layer.shapes.first_mut() {
                    path.closed = false;
                }
            }
            Ok(())
        })
        .unwrap();
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    wait(&mut t, "Show Checks");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!there(&mut t, "Stops the Export"));
    assert!(t.frames.texts().iter().any(|run| run.text.contains("other problem")));
    click(&mut t, "Show Checks");
    let places = t.app.places.as_ref().unwrap();
    assert_eq!(places.first.place, "edit");
    assert!(places.dock.is_open(PanelId::Own("edit.checks")));
}

/// The row of the other findings is there before they are counted: what stands under it stays where it is.
#[test]
fn the_panel_does_not_move_when_the_findings_are_counted() {
    let mut t = harbor();
    go(&mut t, json!({"place": "release"}));
    let before = rect(&mut t, "Formats");
    wait(&mut t, "Show Checks");
    assert_eq!(rect(&mut t, "Formats"), before);
}

/// What cannot be written stays among the files with the reason.
#[test]
fn a_file_that_is_not_written_stays_with_the_reason() {
    let mut t = unmatched();
    t.app
        .session
        .edit("a name", |font| {
            font.family_name = "Harbor".into();
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "release"}));
    wait(&mut t, "Harbor-Medium.ttf");
    assert!(there(&mut t, "Harbor-Medium.woff2") && there(&mut t, "HarborVF.ttf"));
    // Of two masters nobody can say which one is at fault.
    let why = "Unavailable: o doesn’t match";
    assert_eq!(t.frames.texts().iter().filter(|run| run.text.starts_with(why)).count(), 3, "one for each file");
    let button = element(&mut t, "Export Files");
    let all = t.ok("ui.elements", json!({"prefix": "Export Files"}));
    assert_eq!((&all["elements"][0]["id"], &all["elements"][0]["enabled"]), (&json!(button), &json!(false)));
}

/// The files go beside the font, also once it is saved for the first time, until somebody chooses another folder.
#[test]
fn the_folder_begins_beside_the_font() {
    let (dir, other) = (folder("beside"), folder("beside-other"));
    std::fs::create_dir_all(dir.join("again")).unwrap();
    let mut t = harbor();
    let shown = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"prefix": "Folder"}));
        all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Folder").unwrap()["value"].as_str().unwrap_or_default().to_string()
    };
    go(&mut t, json!({"place": "release"}));
    assert_eq!(shown(&mut t), "");
    let save = |t: &mut TestApp, dir: &Path| {
        t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Harbor.glyphcraft")}}));
        t.frames(4);
    };
    save(&mut t, &dir);
    assert_eq!(shown(&mut t), dir.to_str().unwrap());
    enter(&mut t, "Folder", other.to_str().unwrap());
    save(&mut t, &dir.join("again"));
    assert_eq!(shown(&mut t), other.to_str().unwrap(), "a folder somebody chose stays");
    for dir in [dir, other] {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The row names the masters, a glyph leads to its drawing, and "Show" to Masters with the first glyph held.
#[test]
fn letters_that_do_not_match_lead_to_their_drawing_and_to_masters() {
    let dir = folder("stops");
    let mut t = unmatched();
    export(&mut t, &dir);
    let cause = "Masters don’t match: Regular, Bold";
    wait(&mut t, cause);
    assert!(!there(&mut t, "Fix"), "no order makes them match");
    click(&mut t, "o");
    let shown = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
    assert_eq!((&shown["place"], &shown["glyph"]), (&json!("edit"), &json!("o")));
    key(&mut t, "Escape", json!({}));
    // Escape leads back to the page.
    wait(&mut t, cause);
    let show =
        t.ok("ui.elements", json!({"limit": 1000}))["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Show").unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": show}));
    t.frames(3);
    let shown = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
    assert_eq!((&shown["place"], &shown["glyph"]), (&json!("weights"), &json!("o")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The check at a style leaves its files out of this export: the variable font stays, and the font does not change. The check
/// is as one left it after another place showed, until "All" brings back the switch of the font.
#[test]
fn the_check_at_a_style_counts_for_the_export_only() {
    let dir = folder("checks");
    let mut t = harbor();
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    let before = (t.app.session.active().unwrap().revision, steps(&t));
    click(&mut t, "Medium");
    wait(&mut t, "Export 1 File");
    click(&mut t, "Export 1 File");
    click(&mut t, "Export Anyway");
    wait(&mut t, "Files exported: 1");
    assert_eq!(files(&dir), ["HarborVF.ttf"]);
    go(&mut t, json!({"place": "weights"}));
    go(&mut t, json!({"place": "release"}));
    wait(&mut t, "Export 1 File");
    assert!(t.app.session.font().unwrap().instances[0].exports, "the switch in Masters stays");
    assert_eq!((t.app.session.active().unwrap().revision, steps(&t)), before);
    click(&mut t, "All");
    wait(&mut t, "Export 3 Files");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A style that the font's own switch leaves out begins without a check, and can be checked for this export.
#[test]
fn a_style_that_is_off_in_the_font_can_be_checked_for_the_export() {
    let mut t = harbor();
    t.app.session.execute("font.instance.set", &json!({"instances": [0], "active": false})).unwrap();
    go(&mut t, json!({"place": "release"}));
    wait(&mut t, "Export 1 File");
    click(&mut t, "Medium");
    wait(&mut t, "Export 3 Files");
    assert!(!t.app.session.font().unwrap().instances[0].exports);
}

/// Bold is the odd one of three masters. The style drawn in another of them can be made, and the button counts it.
#[test]
fn a_file_that_can_be_made_is_made_beside_one_that_can_not() {
    let mut t = unmatched();
    t.app
        .session
        .edit("a third weight", |font| {
            font.family_name = "Harbor".into();
            let mut black = font.masters[1].clone();
            black.id = "m03".into();
            black.name = "Black".into();
            black.location = PerAxis::as_read(vec![1000.0]);
            Arc::make_mut(&mut font.masters).push(black);
            let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
            for name in names {
                let mut glyph = font.glyph_mut(&name)?;
                let mut layer = glyph.layers[0].clone();
                layer.id = "m03".into();
                layer.master = "m03".into();
                glyph.layers.push(layer);
            }
            let mut regular = font.instances[0].clone();
            regular.name = "Text".into();
            regular.id = None;
            regular.location = PerAxis::as_read(vec![100.0]);
            Arc::make_mut(&mut font.instances).push(regular);
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "release"}));
    wait(&mut t, "Masters don’t match: Bold");
    // Text and Medium, each as TTF and for the web, and the variable font.
    wait(&mut t, "Export 2 of 5 Files");
}

/// Without a folder the section says so, and its button asks for one. The files can be made: the main button asks too.
#[test]
fn a_missing_folder_is_a_row_with_the_button_that_chooses_one() {
    let dir = folder("missing");
    let mut t = harbor();
    let chooser = Arc::new(ScriptedFiles::held());
    t.app.host = Arc::new(Host::builder(APP).files(chooser.clone()).build());
    go(&mut t, json!({"place": "release"}));
    assert!(there(&mut t, "No folder"));
    click(&mut t, "Choose Folder…");
    assert_eq!(chooser.open(), 1);
    chooser.answer(Picked::Paths(vec![dir.clone()])).unwrap();
    t.frames(4);
    assert!(!there(&mut t, "No folder") && !there(&mut t, "Stops the Export"));
    let _ = std::fs::remove_dir_all(&dir);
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

/// The rules of hand-written code that need an empty letter go with it, and are told after the export; the code stays.
#[test]
fn an_empty_letter_that_feature_code_names_goes_with_its_rules() {
    let dir = folder("code");
    let mut t = started();
    let name = |t: &TestApp, code: u32| t.app.session.font().unwrap().glyphs.iter().find(|g| g.unicodes.contains(&code)).unwrap().name.clone();
    let q = name(&t, 0x71);
    t.app.session.execute("font.features.addFeature", &json!({"tag": "ss01", "code": format!("sub n by {q};")})).unwrap();
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    click(&mut t, "Export 3 Files");
    click(&mut t, "Leave Out");
    wait(&mut t, "Files exported: 3");
    assert!(there(&mut t, "1 rule left out: it needs glyphs that aren't exported"));
    let ttf = files(&dir).into_iter().find(|name| name.ends_with("Medium.ttf")).unwrap();
    let mut written = glyphcraft_engine::Session::default();
    written.execute("file.open", &json!({"path": dir.join(ttf)})).unwrap();
    let has = |code: u32| written.font().unwrap().glyphs.iter().any(|g| g.unicodes.contains(&code));
    assert_eq!((has(0x6E), has(0x71)), (true, false));
    assert!(t.app.session.font().unwrap().features.features.iter().any(|f| f.code == format!("sub n by {q};")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the files lose of the feature code with a letter that isn't exported stands there before the export.
#[test]
fn rules_that_go_with_a_letter_are_told_before_the_export() {
    let dir = folder("rules");
    let mut t = started();
    let n = t.app.session.font().unwrap().glyphs.iter().find(|g| g.unicodes.contains(&0x6E)).unwrap().name.clone();
    for (command, params) in [
        ("glyph.newGlyph", json!({"name": "part.hidden"})),
        ("glyph.setExport", json!({"glyphs": ["part.hidden"], "export": false})),
        ("font.features.addFeature", json!({"tag": "ss01", "code": format!("sub {n} by part.hidden;")})),
    ] {
        t.app.session.execute(command, &params).unwrap();
    }
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    assert!(there(&mut t, "1 rule left out: it needs glyphs that aren't exported"));
    assert!(t.frames.texts().iter().any(|run| run.text.contains("feature ss01, line 1") && run.text.contains("part.hidden")));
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

/// The axis goes on past the last master, and a style stands there: the variable font stays with the reason, and the files of
/// the style have a warning, both before anything is written.
#[test]
fn an_axis_that_turns_back_stops_the_variable_font_and_a_style_there_is_warned_of() {
    let dir = folder("turns-back");
    let mut t = harbor();
    let end =
        t.app.session.font().unwrap().masters.iter().map(|m| m.location.in_order(&t.app.session.font().unwrap().axes)[0]).fold(f64::MIN, f64::max);
    t.app.session.execute("axisMappings.addPoint", &json!({"axis": "wght", "internal": end + 100.0, "external": end + 100.0})).unwrap();
    t.app
        .session
        .edit("a style there", |font| {
            let mut far = font.instances[0].clone();
            (far.name, far.id, far.location) = ("Far".into(), None, PerAxis::as_read(vec![end + 50.0]));
            Arc::make_mut(&mut font.instances).push(far);
            Ok(())
        })
        .unwrap();
    export(&mut t, &dir);
    wait(&mut t, "Export 4 of 5 Files");
    assert!(there(&mut t, "Stops the Export") && there(&mut t, "HarborVF.ttf"));
    assert!(there(&mut t, "The last master on the Weight axis stands at"));
    assert!(there(&mut t, "Far: beyond the masters on Weight"));
    click(&mut t, "Export 4 of 5 Files");
    click(&mut t, "Export Anyway");
    wait(&mut t, "Files exported: 4");
    assert!(!files(&dir).contains(&"HarborVF.ttf".to_string()));
    assert!(there(&mut t, "Instance “Far” lies outside the masters"), "a warning a screen reader finds");
    let _ = std::fs::remove_dir_all(&dir);
}

/// One code on two letters: the row names both and the code, each letter leads to its drawing, and the files are there with the
/// reason.
#[test]
fn a_code_on_two_letters_leads_to_each_of_them() {
    let dir = folder("one-code");
    let mut t = harbor();
    t.app
        .session
        .edit("one code twice", |font| {
            let code = font.glyph("n").and_then(|n| n.unicodes.first().copied()).unwrap();
            font.glyph_mut("o")?.unicodes.push(code);
            Ok(())
        })
        .unwrap();
    export(&mut t, &dir);
    let cause = "U+006E is mapped to both “n” and “o”";
    wait(&mut t, cause);
    assert!(there(&mut t, "Stops the Export") && there(&mut t, "HarborVF.ttf") && there(&mut t, "Harbor-Medium.ttf"));
    for letter in ["o", "n"] {
        click(&mut t, letter);
        let shown = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
        assert_eq!((&shown["place"], &shown["glyph"]), (&json!("edit"), &json!(letter)));
        key(&mut t, "Escape", json!({}));
        wait(&mut t, cause);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_old_result_says_it_is_checked_again_and_a_press_waits_for_the_new_one() {
    let dir = folder("stale");
    let mut t = harbor();
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["n"], "value": 600}}));
    t.frames(1);
    assert!(t.frames.texts().iter().any(|run| run.text.starts_with("Checking again")));
    click(&mut t, "Export After Checking");
    assert!(files(&dir).is_empty() && !there(&mut t, "Export Anyway"), "nothing is asked or written before the check is through");
    // The new result asks about the letters without a drawing, then the files are written.
    wait(&mut t, "Export Anyway");
    click(&mut t, "Export Anyway");
    wait(&mut t, "Files exported: 3");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The element called exactly `name` with the role `role` that stands lowest: the panel has a format and a row of one name,
/// and a field and its chevron.
fn lowest(t: &mut TestApp, name: &str, role: &str) -> (String, egui::Pos2) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let of = |e: &serde_json::Value| {
        let [x0, y0, x1, y1]: [f32; 4] = serde_json::from_value(e["rect"].clone()).ok()?;
        Some((e["id"].as_str()?.to_string(), egui::pos2((x0 + x1) / 2.0, (y0 + y1) / 2.0)))
    };
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name && e["role"] == role);
    let lowest = named.filter_map(of).max_by(|a, b| a.1.y.total_cmp(&b.1.y));
    lowest.unwrap_or_else(|| panic!("no {role} `{name}` in {all}"))
}

/// The gear shows while the pointer is on the row of the variable font.
fn press_gear(t: &mut TestApp) {
    let row = lowest(t, "Variable font", "button").1;
    t.ok("ui.move", json!({"x": row.x, "y": row.y}));
    t.frames(3);
    click(t, "Variable Font Settings");
}

#[test]
fn the_gear_unfolds_the_settings_of_the_variable_font_and_they_reach_its_file() {
    let dir = folder("settings");
    let mut t = harbor();
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    assert!(!there(&mut t, "File name"));
    press_gear(&mut t);
    let before = steps(&t);
    enter(&mut t, "File name", "Harbor-Var");
    click(&mut t, "CFF2");
    assert_eq!(steps(&t), before + 1, "the name is kept in the font, the outlines are of the export");
    press_gear(&mut t);
    assert!(!there(&mut t, "File name"));
    wait(&mut t, "Export 3 Files");
    click(&mut t, "Export 3 Files");
    click(&mut t, "Export Anyway");
    wait(&mut t, "Files exported: 3");
    assert_eq!(files(&dir), ["Harbor-Medium.ttf", "Harbor-Medium.woff2", "Harbor-Var.otf"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn with_several_variable_fonts_the_outlines_stand_once_below_their_rows() {
    let dir = folder("several");
    let mut t = harbor();
    export(&mut t, &dir);
    wait(&mut t, "Export 3 Files");
    assert!(!there(&mut t, "CFF2"), "folded away with the one setting");
    for name in ["Upright", "Slanted"] {
        t.ok("engine.execute", json!({"command": "font.instance.addVariableFontSetting", "params": {"name": name}}));
    }
    t.frames(6);
    assert!(there(&mut t, "CFF2") && !there(&mut t, "File name"), "once, with no gear pressed");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_font_folder_of_design_apps_is_offered_and_never_made() {
    let dir = folder("design");
    let fonts = dir.join("Fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    let mut t = harbor();
    t.app.session.slot_mut::<DesignFontFolder>().0 = Some(fonts.clone());
    go(&mut t, json!({"place": "release"}));
    let chevron = lowest(&mut t, "Folder", "button").0;
    t.ok("ui.click", json!({"element": chevron}));
    t.frames(4);
    pick_row(&mut t, fonts.to_str().unwrap());
    wait_ready(&mut t, "Export 3 Files");
    std::fs::remove_dir(&fonts).unwrap();
    click(&mut t, "Export 3 Files");
    assert_eq!((said(&mut t), fonts.exists()), (json!("No folder"), false));
    // A folder in it would make it too.
    enter(&mut t, "Folder", fonts.join("Harbor").to_str().unwrap());
    wait_ready(&mut t, "Export 3 Files");
    click(&mut t, "Export 3 Files");
    assert_eq!((said(&mut t), fonts.exists()), (json!("No folder"), false));
    assert!(!there(&mut t, "Export Anyway"), "refused before anything is asked");
    let _ = std::fs::remove_dir_all(&dir);
}
