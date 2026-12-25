//! Compare, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use egui::{Rect, pos2, vec2};
use glyphcraft_engine::file_access::AutomationRoots;
use serde_json::{Value, json};

use crate::app::{APP, Msg};
use crate::places::testing::{go, key, masters, sides, started, steps};
use crate::testing::TestApp;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-compare-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn save(t: &mut TestApp, path: &Path) {
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": path}}));
    t.frames(2);
}

/// The window over the small font, saved as `Mine` in `dir`.
fn saved(dir: &Path) -> TestApp {
    let mut t = started();
    t.frames.screen(vec2(1440.0, 1600.0));
    save(&mut t, &dir.join("Mine.glyphcraft"));
    t
}

/// Opens the panel by the name of the place it was.
fn compare(t: &mut TestApp, mut params: Value) {
    params["place"] = json!("compare");
    go(t, params);
    t.frames(4);
}

/// The elements called exactly `name`, with where they stand.
fn called(t: &mut TestApp, name: &str) -> Vec<(String, Rect)> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let all = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name);
    let place = |e: &Value| {
        let [x0, y0, x1, y1]: [f32; 4] = serde_json::from_value(e["rect"].clone()).ok()?;
        Some((e["id"].as_str()?.to_string(), Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))))
    };
    all.filter_map(place).collect()
}

fn click(t: &mut TestApp, id: &str) {
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// The rows of the list called `name`, from top to bottom.
fn rows(t: &mut TestApp, name: &str) -> Vec<String> {
    let Some((_, area)) = called(t, "Changes").pop() else { return Vec::new() };
    let mut rows: Vec<(String, Rect)> = called(t, name).into_iter().filter(|(_, at)| area.contains(at.center())).collect();
    rows.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
    rows.into_iter().map(|(id, _)| id).collect()
}

/// Runs frames until `done` holds; the work is done on another thread.
fn until(t: &mut TestApp, what: &str, mut done: impl FnMut(&mut TestApp) -> bool) {
    for _ in 0..600 {
        if done(t) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
        t.frames(2);
    }
    panic!("it never came to: {what}");
}

/// Waits until the list has `count` rows called `name`.
fn wait(t: &mut TestApp, name: &str, count: usize) {
    until(t, name, |t| rows(t, name).len() == count);
}

/// Presses the button in the bottom row.
fn take(t: &mut TestApp) {
    let all = called(t, "Use Other Version");
    let button = all.into_iter().max_by(|a, b| a.1.top().total_cmp(&b.1.top())).expect("the bottom row is there").0;
    click(t, &button);
}

/// Picks a row of the panel's menu that begins with `name`.
fn menu(t: &mut TestApp, name: &str) {
    let (_, list) = called(t, "Changes").pop().expect("the list is there");
    let over = |at: &Rect| (list.left()..list.right() + 40.0).contains(&at.center().x) && at.bottom() < list.top();
    // The panels drawn before it can lie behind it.
    let dots = called(t, "Panel Menu").into_iter().rfind(|(_, at)| over(at));
    click(t, &dots.expect("the panel has a menu").0);
    crate::places::testing::press(t, name);
}

/// Makes `glyph` wider in both masters.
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

fn remove(t: &mut TestApp, glyph: &str) {
    t.app
        .session
        .edit("one less", |font| {
            font.glyphs.remove(glyph);
            Ok(())
        })
        .unwrap();
}

fn width(t: &TestApp, glyph: &str, master: usize) -> f64 {
    sides(t, glyph, master).1
}

#[test]
fn the_selected_change_goes_back_in_every_master_as_one_step_or_in_the_held_one_alone() {
    let dir = folder("saved");
    let mut t = saved(&dir);
    let (n, bold) = (width(&t, "n", 0), width(&t, "n", 1));
    widen(&mut t, "n", 40.0);
    widen(&mut t, "o", 25.0);
    let before = steps(&t);
    compare(&mut t, json!({"glyph": "n"}));
    // h follows the left side of n, which stayed.
    wait(&mut t, "Spacing", 2);
    assert_eq!((width(&t, "n", 0), steps(&t)), (n + 40.0, before), "looking changes nothing");
    take(&mut t);
    until(&mut t, "n as it was", |t| width(t, "n", 0) == n);
    assert_eq!((width(&t, "n", 1), steps(&t)), (bold, before + 1));
    wait(&mut t, "Spacing", 1);

    let o = (width(&t, "o", 0), width(&t, "o", 1));
    let row = rows(&mut t, "Spacing").pop().unwrap();
    t.ok("ui.click", json!({"element": row, "button": "right"}));
    t.frames(4);
    crate::places::testing::press(&mut t, "Use Other Version in ");
    until(&mut t, "o as it was in one master", |t| (width(t, "o", 0), width(t, "o", 1)) != o);
    let now = (width(&t, "o", 0), width(&t, "o", 1));
    assert!(now == (o.0 - 25.0, o.1) || now == (o.0, o.1 - 25.0), "{now:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_glyph_comes_from_another_file_which_stays_as_it_is() {
    let dir = folder("file");
    let mut t = saved(&dir);
    let file = dir.join("Other.glyphcraft");
    std::fs::copy(dir.join("Mine.glyphcraft"), &file).unwrap();
    let kept = std::fs::read(&file).unwrap();
    remove(&mut t, "H");
    compare(&mut t, json!({"path": file}));
    wait(&mut t, "Missing", 1);
    let row = rows(&mut t, "Missing").pop().unwrap();
    click(&mut t, &row);
    take(&mut t);
    until(&mut t, "H is there", |t| t.app.session.font().unwrap().glyph("H").is_some());
    let font = t.app.session.font().unwrap();
    assert!(masters(&t.app.session).iter().all(|m| font.glyph("H").unwrap().layer(m).is_some()));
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
    remove(&mut t, "H");
    t.by_person();
    let chosen = CommandRef::with_params("places.go", json!({"place": "compare", "path": file}));
    t.app.run_now(Msg::Shell(chosen), false).unwrap();
    t.app.control.roots = AutomationRoots::new(Some(&root), Some(&root)).unwrap();
    t.ok("ui.move", json!({"x": 5, "y": 5}));
    wait(&mut t, "Missing", 1);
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
    let list = called(&mut t, "With").pop().expect("the panel is open").0;
    click(&mut t, &list);
    let row = called(&mut t, "Open Font…").pop().unwrap().0;
    click(&mut t, &row);
    assert_eq!(chooser.open(), 1);
    t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
    t.frames(3);
    assert_ne!(t.app.session.active().unwrap().id, asked);
    chooser.answer(Picked::Paths(vec![file])).unwrap();
    t.frames(4);
    assert_eq!(t.app.session.active().unwrap().id, asked);
    let places = t.ok("ui.inspect", json!({}))["places"].clone();
    assert_eq!(places["first"]["place"], "edit");
    assert!(places["window"].to_string().contains("Other.glyphcraft"), "{places}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Of all that is selected, a pair of a glyph this font lacks does not keep the others from coming.
#[test]
fn pairs_go_back_by_the_key_and_all_at_once_but_those_of_a_missing_glyph() {
    let dir = folder("pairs");
    let mut t = saved(&dir);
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
    let value = |t: &TestApp, first: &str, second: &str| t.app.session.font().unwrap().kerning.ltr.get(&master, first, second);
    kern(&mut t, true);
    let file = dir.join("Other.glyphcraft");
    for path in [&file, &dir.join("Mine.glyphcraft")] {
        save(&mut t, path);
    }
    kern(&mut t, false);
    compare(&mut t, json!({"with": "saved"}));
    wait(&mut t, "Kerning", 3);
    // The largest difference comes first.
    let first = rows(&mut t, "Kerning").remove(0);
    let before = steps(&t);
    click(&mut t, &first);
    key(&mut t, "T", json!({}));
    until(&mut t, "the pair of H as it was", |t| value(t, "n", "H") == Some(-90.0));
    assert_eq!((value(&t, "n", "o"), steps(&t)), (Some(5.0), before + 1));

    t.app
        .session
        .edit("one less", |font| {
            font.glyphs.remove("H");
            Arc::make_mut(&mut font.kerning).ltr.remove(&master, "n", "H");
            Ok(())
        })
        .unwrap();
    compare(&mut t, json!({"path": file}));
    wait(&mut t, "Missing", 1);
    wait(&mut t, "Kerning", 3);
    let all = rows(&mut t, "Kerning");
    t.ok("ui.click", json!({"element": all[0], "button": "right"}));
    t.frames(4);
    crate::places::testing::press(&mut t, "Select Same Change");
    let before = steps(&t);
    take(&mut t);
    until(&mut t, "the other pairs as they were", |t| value(t, "n", "o") == Some(-20.0));
    assert_eq!((value(&t, "o", "n"), value(&t, "n", "H"), steps(&t)), (Some(-30.0), None, before + 1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unchanged_font_is_compared_with_the_version_before_it_and_goes_back_to_it() {
    let dir = folder("versions");
    let mut t = started();
    t.frames.screen(vec2(1440.0, 1600.0));
    t.app.session.set_versions_dir(Some(dir.join("Versions")));
    t.app.session.settings_mut().set(super::VERSIONS, json!(true)).unwrap();
    save(&mut t, &dir.join("Mine.glyphcraft"));
    let n = width(&t, "n", 0);
    widen(&mut t, "n", 40.0);
    t.ok("engine.execute", json!({"command": "file.save", "params": {}}));
    t.frames(2);
    compare(&mut t, json!({}));
    wait(&mut t, "Spacing", 1);
    menu(&mut t, "Revert Font: ");
    until(&mut t, "n as it was", |t| width(t, "n", 0) == n);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A press on a row goes to the master the row names, where the glyph differs.
#[test]
fn a_row_shows_the_master_in_which_the_glyph_differs() {
    let dir = folder("master");
    let mut t = saved(&dir);
    compare(&mut t, json!({"glyph": "o", "weight": 0, "with": "saved"}));
    let bold = masters(&t.app.session)[1].clone();
    t.app
        .session
        .edit("wider in Bold", |font| {
            for layer in font.glyph_mut("n")?.layers.iter_mut().filter(|layer| layer.id == bold) {
                layer.width += 40.0;
            }
            Ok(())
        })
        .unwrap();
    wait(&mut t, "Spacing", 1);
    let row = rows(&mut t, "Spacing").pop().unwrap();
    click(&mut t, &row);
    let places = t.app.places.as_ref().unwrap();
    let view = places.view_of(&t.app.view.state, false).unwrap();
    let held = view.weight().unwrap();
    assert_eq!((&*places.glyph_of(&t.app.view.state, false), held.drawn.as_deref()), ("n", Some(bold.as_str())));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every kind of change shows, over the canvas too, while the font changes and the glyph one holds goes.
#[test]
fn the_list_and_the_overlay_follow_the_font() {
    let dir = folder("follow");
    let mut t = saved(&dir);
    compare(&mut t, json!({"glyph": "n", "with": "saved"}));
    until(&mut t, "no changes", |t| t.frames.texts().iter().any(|run| run.text == "No Changes"));
    let overlay = called(&mut t, "Overlay Glyphs").pop().unwrap().0;
    click(&mut t, &overlay);
    let master = masters(&t.app.session)[0].clone();
    t.app
        .session
        .edit("a name, a pair and a glyph", |font| {
            font.family_name = "Harbor".into();
            Arc::make_mut(&mut font.kerning).ltr.set(&master, "n", "o", -40.0);
            font.add_glyph("germandbls.new", vec![0x1E9E], 500.0)?;
            Ok(())
        })
        .unwrap();
    widen(&mut t, "n", 40.0);
    for name in ["Spacing", "New", "Kerning"] {
        wait(&mut t, name, 1);
    }
    let row = rows(&mut t, "Spacing").pop().unwrap();
    click(&mut t, &row);
    for name in ["ArrowDown", "ArrowDown", "ArrowDown", "ArrowUp", "Escape"] {
        key(&mut t, name, json!({}));
    }
    menu(&mut t, "Show Other Version Only");
    t.frames(4);
    remove(&mut t, "n");
    wait(&mut t, "Missing", 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_that_cannot_be_read_says_so() {
    let dir = folder("bad");
    let file = dir.join("Bad.otf");
    std::fs::write(&file, b"no font").unwrap();
    let mut t = started();
    compare(&mut t, json!({"path": file}));
    until(&mut t, "why there is no list", |t| !called(t, "Compare Again").is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_files_are_kept_with_the_work_and_odd_ones_left_out() {
    use crate::places::Place as _;

    let mut place = crate::places::edit::Edit::default();
    place.take_work(super::WORK, &json!(["relative.otf", 7, "/a/b.otf"]));
    let kept = place.work().into_iter().find(|(part, _)| *part == super::WORK).unwrap().1;
    if cfg!(unix) {
        assert_eq!(kept, json!(["/a/b.otf"]));
    }
}
