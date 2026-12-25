//! Batch Edit, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use craft::behavior::kurbo::Shape as _;
use craft::host::{Host, Picked, ScriptedFiles};
use egui::{Rect, pos2, vec2};
use glyphcraft_window::tabs::TabAct;
use serde_json::{Value, json};

use crate::app::APP;
use crate::places::change::plan::uses;
use crate::places::change::recipe::{Make, Recipe};
use crate::places::change::steps::{Kind, Step};
use crate::places::testing::{chord, go, key, masters, parts, pick_row, sides, started, started_with, steps};
use crate::testing::TestApp;

/// What is said when something would change the glyph under the view.
const WHY: &str = "Close the view of Batch Edit first";

/// Selects the glyphs `names` in Font View.
fn select_cells(t: &mut TestApp, names: &[&str]) {
    let anchor = t.app.view.tabs().anchor().map(str::to_string);
    let selected = names.iter().map(|name| (*name).to_string()).collect();
    t.app.tab(TabAct::Cells { selected, anchor });
}

/// Edit at n with n and o selected, and the panel open.
fn panel() -> TestApp {
    let mut t = started();
    t.frames.screen(vec2(1440.0, 1600.0));
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    select_cells(&mut t, &["n", "o"]);
    shows_panel(&mut t, true);
    t
}

fn shows_panel(t: &mut TestApp, on: bool) {
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.batch", "show": on}}));
    t.frames(6);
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

/// The control of the panel called `name`: other panels have some of the same names, and stand beside this one or, drawn
/// before it, behind.
fn control(t: &mut TestApp, name: &str) -> Option<String> {
    let add = called(t, "Add Step").first().expect("the panel is open").1;
    let inside = |at: &Rect| (add.left() - 16.0..add.right() + 24.0).contains(&at.center().x);
    called(t, name).into_iter().rfind(|(_, at)| inside(at)).map(|(id, _)| id)
}

fn press(t: &mut TestApp, name: &str) {
    let id = control(t, name).unwrap_or_else(|| panic!("no `{name}` in the panel"));
    click(t, &id);
}

/// Opens the menu at the three dots of the panel.
fn open_menu(t: &mut TestApp) {
    let add = called(t, "Add Step")[0].1;
    let over = |at: &Rect| (add.left()..add.right() + 40.0).contains(&at.center().x) && at.bottom() < add.top();
    let dots = called(t, "Panel Menu").into_iter().rfind(|(_, at)| over(at)).unwrap().0;
    click(t, &dots);
}

/// Adds the step called `name`.
fn add(t: &mut TestApp, name: &str) {
    press(t, "Add Step");
    let row = called(t, name).pop().unwrap_or_else(|| panic!("no step `{name}`")).0;
    click(t, &row);
}

fn enter(t: &mut TestApp, field: &str, text: &str) {
    press(t, field);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
}

/// Presses the main button called `name` and waits for the undo step; the run is on another thread.
fn run(t: &mut TestApp, name: &str) {
    let before = steps(t);
    press(t, name);
    for _ in 0..600 {
        if steps(t) > before {
            t.frames(3);
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
        t.frames(2);
    }
    panic!("`{name}` changed nothing: {}", crate::places::testing::said(t));
}

fn width(t: &TestApp, glyph: &str, master: usize) -> f64 {
    sides(t, glyph, master).1
}

#[test]
fn the_selected_glyphs_change_in_every_master_as_one_step_and_not_before_the_button() {
    let mut t = panel();
    let (n, bold, h, before) = (width(&t, "n", 0), width(&t, "n", 1), width(&t, "H", 0), steps(&t));
    add(&mut t, "Change Spacing");
    enter(&mut t, "Left", "10");
    enter(&mut t, "Right", "30");
    assert_eq!((width(&t, "n", 0), steps(&t)), (n, before), "the steps alone change nothing");
    run(&mut t, "Change 2 Glyphs");
    assert_eq!((width(&t, "n", 0), width(&t, "n", 1), width(&t, "H", 0)), (n + 40.0, bold + 40.0, h));
    assert_eq!(steps(&t), before + 1);
    chord(&mut t, "z");
    assert_eq!((width(&t, "n", 0), width(&t, "n", 1)), (n, bold));
}

/// With one master chosen the others stay as they are, also for a step that changes how a glyph is built.
#[test]
fn a_step_that_builds_stays_with_the_one_master_that_was_chosen() {
    let mut t = panel();
    let layers = |t: &TestApp| t.app.session.font().unwrap().glyph("n").unwrap().layers.clone();
    for master in masters(&t.app.session) {
        let half = json!({"glyph": "n", "layer": master, "x": 100, "y": -40, "width": 300, "height": 90});
        t.app.session.execute("path.addRectangle", &half).unwrap();
    }
    t.frames(4);
    let before = layers(&t);
    let id = t.app.session.font().unwrap().masters[0].clone();
    let name = t.app.session.font().unwrap().master_name(&id).to_string();
    press(&mut t, "Masters");
    let row = called(&mut t, &name).pop().unwrap_or_else(|| panic!("no choice `{name}`")).0;
    click(&mut t, &row);
    add(&mut t, "Remove Overlap");
    run(&mut t, "Change 2 Glyphs");
    let after = layers(&t);
    let changed: Vec<bool> = before.iter().zip(&after).map(|(old, new)| old != new).collect();
    assert_eq!(changed, [true, false]);
}

/// A run for all masters is sent so that those that match stay alike, and says nothing of masters in the words of other commands.
#[test]
fn a_run_for_all_masters_says_so_to_the_engine() {
    let mut t = panel();
    for master in masters(&t.app.session) {
        let half = json!({"glyph": "n", "layer": master, "x": 100, "y": -40, "width": 300, "height": 90});
        t.app.session.execute("path.addRectangle", &half).unwrap();
    }
    t.frames(4);
    add(&mut t, "Remove Overlap");
    run(&mut t, "Change 2 Glyphs");
    let (id, params) = t.app.session.journal().iter().rfind(|(id, _)| id == "command.batch").unwrap();
    assert_eq!(params["everyMaster"], "listed", "{id}");
    let layers = &t.app.session.font().unwrap().glyph("n").unwrap().layers;
    assert!(layers.iter().all(|layer| layer.shapes.len() == 1));
    let words = crate::places::testing::said(&mut t).to_string();
    assert!(!words.contains("masters"), "{words}");
}

/// The panel says how many glyphs changed and which ones did not, with the reason; a press on one holds it. Undone, it says
/// nothing of the run.
#[test]
fn the_skipped_glyphs_stand_in_a_list_with_the_reason() {
    let mut t = panel();
    t.app
        .session
        .edit("lock", |font| {
            font.glyph_mut("o")?.info.locked = true;
            Ok(())
        })
        .unwrap();
    t.app.view_changed();
    t.frames(4);
    add(&mut t, "Change Spacing");
    enter(&mut t, "Left", "10");
    assert!(control(&mut t, "Last Run").is_none());
    run(&mut t, "Change 1 Glyph");
    assert_eq!(crate::places::testing::said(&mut t), json!("Glyphs changed: 1, skipped: 1"));
    assert!(control(&mut t, "Last Run").is_some());
    let row = control(&mut t, "o").expect("the glyph that was skipped");
    let at = called(&mut t, "o").into_iter().find(|(id, _)| *id == row).unwrap().1;
    assert!(crate::places::testing::written(&t, at).contains(&"Locked".to_string()));
    click(&mut t, &row);
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["glyph"], json!("o"));
    chord(&mut t, "z");
    t.frames(3);
    assert!(control(&mut t, "Last Run").is_none());
}

/// A step that was deleted does nothing, and a held glyph that is not selected is changed alone.
#[test]
fn a_deleted_step_is_gone_and_the_held_glyph_goes_alone() {
    let mut t = panel();
    select_cells(&mut t, &["o", "h"]);
    let (n, o) = (width(&t, "n", 0), width(&t, "o", 0));
    add(&mut t, "Set Width");
    press(&mut t, "Delete Step");
    assert!(control(&mut t, "Delete Step").is_none());
    add(&mut t, "Change Spacing");
    enter(&mut t, "Right", "5");
    run(&mut t, "Change 1 Glyph");
    assert_eq!((width(&t, "n", 0), width(&t, "o", 0)), (n + 5.0, o));
}

#[test]
fn copies_get_the_suffix_and_one_that_is_there_stays() {
    let mut t = panel();
    let (n, before) = (width(&t, "n", 0), steps(&t));
    press(&mut t, "New glyphs");
    // The arrow of the list beside the field has the same name.
    let all = t.ok("ui.elements", json!({"role": "textInput", "prefix": "Suffix"}));
    click(&mut t, all["elements"][0]["id"].as_str().unwrap());
    t.ok("ui.text", json!({"text": "ss01"}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
    run(&mut t, "Add 2 Glyphs");
    let font = t.app.session.font().unwrap().clone();
    assert!(font.glyph("n.ss01").is_some() && font.glyph("o.ss01").is_some());
    assert_eq!((width(&t, "n", 0), steps(&t)), (n, before + 1));
    select_cells(&mut t, &["n", "h"]);
    shows_panel(&mut t, true);
    assert!(control(&mut t, "Add 1 Glyph").is_some());
}

#[test]
fn superscripts_and_subscripts_are_made_in_every_master() {
    let mut t = panel();
    select_cells(&mut t, &["n"]);
    press(&mut t, "New glyphs");
    press(&mut t, "Kind");
    let row = called(&mut t, "Subscripts / Superscripts").pop().unwrap().0;
    click(&mut t, &row);
    run(&mut t, "Add 2 Glyphs");
    let font = t.app.session.font().unwrap();
    for name in ["n.sups", "n.subs"] {
        let glyph = font.glyph(name).unwrap();
        assert!(masters(&t.app.session).iter().all(|m| glyph.layer(m).is_some()), "{name}");
    }
}

#[test]
fn numerators_of_the_panel_stand_at_the_top_of_the_figures() {
    let mut t = panel();
    t.app.session.execute("glyph.newGlyph", &json!({"name": "one", "unicodes": ["0031"]})).unwrap();
    for master in masters(&t.app.session) {
        let low = json!({"glyph": "one", "layer": master, "x": 40, "y": 0, "width": 300, "height": 500});
        t.app.session.execute("path.addRectangle", &low).unwrap();
    }
    t.frames(3);
    // A held glyph that is not selected goes alone.
    go(&mut t, json!({"place": "edit", "glyph": "one"}));
    select_cells(&mut t, &["one"]);
    shows_panel(&mut t, true);
    press(&mut t, "New glyphs");
    press(&mut t, "Kind");
    let row = called(&mut t, "Subscripts / Superscripts").pop().unwrap().0;
    click(&mut t, &row);
    press(&mut t, "numr");
    run(&mut t, "Add 3 Glyphs");
    let font = t.app.session.font().unwrap();
    for master in masters(&t.app.session) {
        let top = font.outline("one.numr", &master).unwrap().bounding_box().y1;
        assert!((top - 500.0).abs() <= 3.0, "{top}");
    }
}

/// The recipe goes into a file and comes back from one; a file that is something else leaves it as it was.
#[test]
fn a_recipe_is_saved_and_opened_by_the_menu_of_the_panel() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-batch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = panel();
    let chooser = Arc::new(ScriptedFiles::held());
    t.app.host = Arc::new(Host::builder(APP).files(chooser.clone()).build());
    let choose = |t: &mut TestApp, row: &str, answer: Picked| {
        open_menu(t);
        let row = called(t, row).pop().unwrap().0;
        click(t, &row);
        assert_eq!(chooser.open(), 1);
        chooser.answer(answer).unwrap();
        t.frames(6);
    };
    let saved = dir.join("Slanted.json");
    add(&mut t, "Slant");
    choose(&mut t, "Save Recipe…", Picked::Saved { path: saved.clone(), file_type: None });
    assert_eq!(Recipe::read(&std::fs::read(&saved).unwrap()).unwrap().steps, [Step::neutral(Kind::Slant, 0.0)]);

    let other = Recipe { make: Make::copies(), steps: vec![Step::new(Kind::Sides, 5.0)], ..Recipe::default() };
    std::fs::write(&saved, other.written()).unwrap();
    choose(&mut t, "Open Recipe…", Picked::Paths(vec![saved.clone()]));
    assert!(control(&mut t, "Add 2 Glyphs").is_some() && control(&mut t, "Left").is_some());

    std::fs::write(&saved, "{}").unwrap();
    choose(&mut t, "Open Recipe…", Picked::Paths(vec![saved]));
    assert_eq!(crate::places::testing::said(&mut t), json!("Not a recipe: Slanted.json"));
    assert!(control(&mut t, "Add 2 Glyphs").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// What this computer keeps comes back in another window, and what cannot be read changes nothing.
#[test]
fn the_recipe_is_kept_with_the_work() {
    use crate::places::Place as _;

    let mut place = crate::places::edit::Edit::default();
    let kept = |place: &crate::places::edit::Edit| place.work().into_iter().find(|(part, _)| *part == super::WORK).unwrap().1;
    assert_eq!(kept(&place), Value::Null, "nobody made one");
    place.take_work(super::WORK, &json!({"steps": [{"kind": "slant", "a": 1e9}]}));
    assert_eq!(kept(&place)["steps"][0]["a"], json!(60.0));
    place.take_work(super::WORK, &json!({"steps": [{"kind": "melt", "a": 1}]}));
    assert_eq!(kept(&place)["steps"][0]["kind"], json!("slant"));
}

/// The menu of a glyph in Glyphs leads here with what is selected there, and to the view once there is a step, also when the
/// panel was open before.
#[test]
fn glyphs_opens_the_panel_for_its_selection() {
    let mut t = started();
    t.frames.screen(vec2(1440.0, 1600.0));
    let come = |t: &mut TestApp| {
        go(t, json!({"place": "glyphs", "glyph": "n"}));
        select_cells(t, &["n", "o"]);
        t.app.view_changed();
        t.frames(6);
        let cell = called(t, "n").pop().expect("n stands in the grid").0;
        t.ok("ui.click", json!({"element": cell, "button": "right"}));
        t.frames(4);
        crate::places::testing::press(t, "Batch Edit…");
        t.frames(6);
        assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["place"], json!("edit"));
        assert!(control(t, "Change 2 Glyphs").is_some());
    };
    come(&mut t);
    assert!(!view_shows(&mut t));
    add(&mut t, "Slant");
    go(&mut t, json!({"place": "edit", "glyph": "n", "tool": "kern"}));
    assert!(!view_shows(&mut t) && control(&mut t, "Add Step").is_some());
    come(&mut t);
    assert!(view_shows(&mut t));
}

/// What this computer would keep of the recipe.
fn kept(t: &mut TestApp) -> Value {
    let mut places = t.app.places.take().unwrap();
    let work = places.with(&mut t.app, false, |place, _| place.work()).unwrap();
    t.app.places = Some(places);
    work.into_iter().find(|(part, _)| *part == super::WORK).unwrap().1
}

/// A step a command brings stands alone, for all glyphs, and lands as one step that one undo takes back, the letters it made
/// too. One's own recipe is what is kept meanwhile and is back once the panel closed. A step that is refused changes nothing.
#[test]
fn a_step_from_a_command_leaves_the_recipe_as_it_was() {
    let mut t = started_with(parts());
    t.frames.screen(vec2(1440.0, 1600.0));
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    select_cells(&mut t, &["n", "h"]);
    shows_panel(&mut t, true);
    add(&mut t, "Slant");
    shows_panel(&mut t, false);
    let own = kept(&mut t);
    assert_eq!(own["steps"][0]["kind"], json!("slant"));

    for bad in [
        json!({"kind": "melt", "part": "acutecomb"}),
        json!({"kind": "accent"}),
        json!({"kind": "accent", "part": "gravecomb.gone"}),
        json!({"kind": "shape", "part": "acutecomb"}),
        json!({"kind": "replace", "from": "acutecomb", "part": "acutecomb"}),
        json!({"kind": "replace", "from": "acutecomb", "part": "_corner.foot"}),
        json!({"kind": "space", "like": ["h", "n.gone"]}),
    ] {
        let reply = t.call("engine.execute", json!({"command": "places.go", "params": {"place": "change", "step": bad}}));
        assert_eq!(reply["ok"], json!(false), "{reply}");
        t.frames(6);
        assert!(!view_shows(&mut t) && called(&mut t, "Add Step").is_empty());
        assert_eq!(kept(&mut t), own);
    }
    // The new part of a replacement may still be open: there is nothing to do yet.
    go(&mut t, json!({"place": "change", "step": {"kind": "replace", "from": "acutecomb"}}));
    t.frames(6);
    assert!(view_shows(&mut t) && control(&mut t, "Change 0 Glyphs").is_some());

    let found = t.app.session.execute("glyph.markPlaces", &json!({"mark": "acutecomb"})).unwrap();
    let on = found["letters"].as_array().unwrap().iter().filter(|l| l["group"] == "lacks" || l["group"] == "missing").count();
    go(&mut t, json!({"place": "change", "step": {"kind": "accent", "part": "acutecomb"}}));
    t.frames(6);
    assert_eq!(kept(&mut t), own);
    let button = format!("Change {on} Glyphs");
    for _ in 0..600 {
        if control(&mut t, &button).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        t.frames(2);
    }
    let (font, before) = (t.app.session.font().unwrap().clone(), steps(&t));
    run(&mut t, &button);
    t.frames(6);
    let after = t.app.session.font().unwrap().clone();
    assert!(after.glyph("aacute").is_some() && after.glyph("nacute") == font.glyph("nacute"));
    assert_eq!(steps(&t), before + 1);
    assert!(!view_shows(&mut t) && called(&mut t, "Add Step").is_empty());
    chord(&mut t, "z");
    assert!(*t.app.session.font().unwrap() == font);

    // Transform is for one's own recipe and glyphs, also while a step from a command is there.
    go(&mut t, json!({"place": "change", "step": {"kind": "accent", "part": "acutecomb"}}));
    go(&mut t, json!({"place": "edit", "transform": "batch"}));
    t.frames(6);
    assert!(control(&mut t, "Change 2 Glyphs").is_some());
    shows_panel(&mut t, false);

    shows_panel(&mut t, true);
    assert!(control(&mut t, "Change 2 Glyphs").is_some(), "the glyphs that were chosen are back too");
    assert_eq!(kept(&mut t), own);
}

/// Whether the view lies over the canvas.
fn view_shows(t: &mut TestApp) -> bool {
    !called(t, "Show Changes").is_empty()
}

/// The glyph, or the control of the bar, called `name` in the view: its element, where it stands, and whether it is on.
fn in_view(t: &mut TestApp, name: &str) -> (String, Rect, bool) {
    let paper = t.app.view.canvas.rect;
    let (id, at) = called(t, name).into_iter().find(|(_, at)| paper.contains(at.center())).unwrap_or_else(|| panic!("no `{name}` in the view"));
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let one = all["elements"].as_array().unwrap().iter().find(|e| e["id"] == id.as_str()).unwrap().clone();
    (id, at, one["toggled"] == json!(true))
}

/// Whether the panel is open beside its icon, and whether the icon is there.
fn panel_stands(t: &TestApp) -> (bool, bool) {
    let layout = t.app.view.workspace.layout();
    (t.app.places.as_ref().unwrap().dock.is_open(super::DEF.panel()), layout.opens_in_flyout(&super::DEF.panel()))
}

/// Presses it.
fn turn(t: &mut TestApp, name: &str) {
    let id = in_view(t, name).0;
    click(t, &id);
}

/// The view opens with the first step and closes without a change: by Escape with the panel, whose icon stays, by a tool alone.
#[test]
fn the_view_opens_with_a_step_and_escape_or_a_tool_closes_it() {
    let mut t = panel();
    let (font, before) = (t.app.session.font().unwrap().clone(), steps(&t));
    assert!(!view_shows(&mut t), "without a step there is nothing to see");
    add(&mut t, "Slant");
    assert!(view_shows(&mut t));
    turn(&mut t, "o");
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert!(!view_shows(&mut t) && called(&mut t, "Add Step").is_empty());
    assert_eq!(panel_stands(&t), (false, true));

    shows_panel(&mut t, true);
    assert!(view_shows(&mut t), "the step is still there");
    assert!(control(&mut t, "Change 2 Glyphs").is_some(), "a glyph that was left out takes part again");
    go(&mut t, json!({"place": "edit", "glyph": "n", "tool": "kern"}));
    t.frames(4);
    assert!(!view_shows(&mut t) && control(&mut t, "Add Step").is_some());
    // Another place and back is not opening the panel.
    go(&mut t, json!({"place": "proof"}));
    go(&mut t, json!({"place": "edit"}));
    t.frames(6);
    assert!(!view_shows(&mut t) && control(&mut t, "Add Step").is_some());
    // Choosing it there is, also when it stood open as one left.
    go(&mut t, json!({"place": "proof"}));
    shows_panel(&mut t, true);
    assert!(view_shows(&mut t));
    go(&mut t, json!({"place": "proof"}));
    go(&mut t, json!({"place": "change"}));
    t.frames(6);
    assert!(view_shows(&mut t));

    // The Text tool comes by a command of the older window.
    shows_panel(&mut t, false);
    shows_panel(&mut t, true);
    assert!(view_shows(&mut t));
    t.app.view.tool = crate::canvas::text::TEXT_TOOL;
    t.frames(4);
    assert!(!view_shows(&mut t) && control(&mut t, "Add Step").is_some());
    assert!(*t.app.session.font().unwrap() == font && steps(&t) == before);
}

/// Drops an image on the canvas and gives what came of it: how many commands, and what was said.
fn drop_image(t: &mut TestApp) -> (usize, String) {
    t.app.sent.clear();
    t.app.status.clear();
    crate::canvas::images::drop::place(&mut t.app, &[std::env::temp_dir().join("n.png")]);
    (std::mem::take(&mut t.app.sent).len(), t.app.status.clone())
}

/// From Glyphs, Window > Batch Edit and Auto Space… of the menu are about what is selected there, whatever letter Edit was left at.
#[test]
fn every_way_from_glyphs_is_for_what_is_selected_there() {
    let mut t = started();
    t.frames.screen(vec2(1440.0, 1600.0));
    let from_glyphs = |t: &mut TestApp| {
        go(t, json!({"place": "edit", "glyph": "H"}));
        go(t, json!({"place": "glyphs", "glyph": "n"}));
        // Several letters that are chosen are no pick that Edit opens by itself.
        key(t, "ArrowRight", json!({"shift": true}));
        t.frames(4);
        assert_eq!(t.app.view.tabs().selected(), ["n", "o"]);
    };
    from_glyphs(&mut t);
    shows_panel(&mut t, true);
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["place"], json!("edit"));
    assert!(control(&mut t, "Change 2 Glyphs").is_some());
    shows_panel(&mut t, false);

    from_glyphs(&mut t);
    t.ok("ui.menu.invoke", json!({"command": "spacing.autoSpace"}));
    t.frames(6);
    settles(&mut t, "Change 2 Glyphs");
}

/// A dropped image goes into the glyph of Edit also while Glyphs beside it has the keys, so the view keeps it out then too.
#[test]
fn a_dropped_image_waits_also_when_the_place_beside_has_the_keys() {
    let mut t = panel();
    go(&mut t, json!({"place": "glyphs", "second": true}));
    let drop = |t: &mut TestApp| {
        t.app.places.as_mut().unwrap().on_second = true;
        t.frames(4);
        drop_image(t)
    };
    assert_eq!(drop(&mut t).0, 1, "without the view it goes into the glyph");
    add(&mut t, "Slant");
    assert!(view_shows(&mut t));
    assert_eq!(drop(&mut t), (0, WHY.to_string()));
}

/// With Edit on both sides the panel is the first one's, and so is the view: a recipe of the second side covers nothing. A
/// dropped image waits whichever side has the keys: a tool that doesn't draw leaves the covered glyph the one it goes into.
#[test]
fn only_the_side_with_the_panel_has_the_view() {
    let mut t = panel();
    go(&mut t, json!({"place": "edit", "glyph": "o", "fit": false, "tool": "kern", "second": true}));
    shows_panel(&mut t, false);
    let kept = json!({"steps": [{"kind": "slant", "a": 10}]});
    let mut places = t.app.places.take().unwrap();
    for second in [false, true] {
        places.with(&mut t.app, second, |place, _| place.take_work(super::WORK, &kept)).unwrap();
    }
    t.app.places = Some(places);
    t.frames(4);
    shows_panel(&mut t, true);
    assert_eq!(called(&mut t, "Show Changes").len(), 1);
    for second in [false, true] {
        t.app.places.as_mut().unwrap().on_second = second;
        t.frames(4);
        assert_eq!(drop_image(&mut t), (0, WHY.to_string()), "second: {second}");
    }
}

/// The canvas is out of sight: what is selected there can be neither deleted nor cut, moved or replaced, and no key takes
/// another tool. Search and a dropped image don't reach it either, and say why.
#[test]
fn no_key_reaches_the_canvas_under_the_view() {
    let mut t = panel();
    // Something is selected on the canvas, and it is what was used last.
    shows_panel(&mut t, false);
    chord(&mut t, "a");
    assert!(!t.app.view.selected().selection.is_empty());
    shows_panel(&mut t, true);
    add(&mut t, "Slant");
    turn(&mut t, "o");
    turn(&mut t, "o");
    let (font, before) = (t.app.session.font().unwrap().clone(), steps(&t));
    let selected = t.app.view.selected().selection.clone();
    for name in ["Delete", "Backspace", "ArrowRight", "k", "t"] {
        key(&mut t, name, json!({}));
        assert!(view_shows(&mut t), "{name}");
    }
    for name in ["x", "c", "v", "d", "Backspace"] {
        chord(&mut t, name);
    }
    t.frames(4);
    assert!(*t.app.session.font().unwrap() == font && steps(&t) == before);
    assert!(t.app.view.selected().selection == selected && view_shows(&mut t));

    chord(&mut t, "k");
    t.ok("ui.text", json!({"text": "Invert Selection"}));
    t.frames(3);
    key(&mut t, "Return", json!({}));
    assert_eq!(crate::places::testing::said(&mut t), json!(WHY));
    assert!(t.app.view.selected().selection == selected && view_shows(&mut t));

    assert_eq!(drop_image(&mut t), (0, WHY.to_string()));
}

/// A glyph that was left out stays as it is and the button counts the others. The run that was shown is the one that lands:
/// as one step, after which view and panel close over the same glyph with the same selection.
#[test]
fn what_the_view_shows_is_what_lands() {
    let mut t = panel();
    shows_panel(&mut t, false);
    chord(&mut t, "a");
    let selected = t.app.view.selected().selection.clone();
    shows_panel(&mut t, true);
    let (n, o, before) = (width(&t, "n", 0), width(&t, "o", 0), steps(&t));
    add(&mut t, "Set Width");
    enter(&mut t, "Width", "700");
    // This step changes the spacing, so the view began with the line in use, where o need not stand.
    turn(&mut t, "Grid");
    turn(&mut t, "o");
    assert!(!in_view(&mut t, "o").2 && in_view(&mut t, "n").2);
    turn(&mut t, "Text");
    let mut shown = 0.0;
    for _ in 0..600 {
        shown = f64::from(in_view(&mut t, "n").1.width()) * 1000.0 / 72.0;
        if (shown - 700.0).abs() < 1.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
        t.frames(2);
    }
    assert!((shown - 700.0).abs() < 1.0, "n is {shown} wide in the view, {n} in the font");
    assert_eq!((width(&t, "n", 0), steps(&t)), (n, before), "the view changes nothing");

    run(&mut t, "Change 1 Glyph");
    t.frames(4);
    assert_eq!((width(&t, "n", 0), width(&t, "o", 0), steps(&t)), (700.0, o, before + 1));
    assert!(!view_shows(&mut t) && called(&mut t, "Add Step").is_empty());
    assert_eq!(panel_stands(&t), (false, true));
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["glyph"], json!("n"));
    assert!(t.app.view.selected().selection == selected);
    chord(&mut t, "z");
    assert_eq!(width(&t, "n", 0), n);
}

/// Undo under the view takes back the font's step, not one of a text.
#[test]
fn undo_with_the_view_open_is_the_font_s() {
    let mut t = panel();
    let n = width(&t, "n", 0);
    t.app.session.execute("spacing.setWidth", &json!({"glyphs": ["n"], "value": 555})).unwrap();
    t.app.view_changed();
    add(&mut t, "Slant");
    turn(&mut t, "o");
    chord(&mut t, "z");
    t.frames(4);
    assert!(view_shows(&mut t));
    assert_eq!(width(&t, "n", 0), n);
}

/// A recipe that was kept does not cover the canvas by itself: neither when it is read nor in the passes after, only once
/// somebody changes it or opens the panel.
#[test]
fn a_kept_recipe_waits_for_somebody_to_look_at_it() {
    let mut t = panel();
    keeps(&mut t, &json!({"steps": [{"kind": "slant", "a": 10}]}));
    assert!(control(&mut t, "Change 2 Glyphs").is_some());
    assert!(!view_shows(&mut t));
    shows_panel(&mut t, false);
    shows_panel(&mut t, true);
    assert!(view_shows(&mut t));
}

/// Edit at the first of `selected` in the font of [`parts`], with those glyphs selected and the panel open.
fn panel_with_parts(selected: &[&str]) -> TestApp {
    let mut t = started_with(parts());
    t.frames.screen(vec2(1440.0, 1600.0));
    go(&mut t, json!({"place": "edit", "glyph": selected[0]}));
    select_cells(&mut t, selected);
    shows_panel(&mut t, true);
    t
}

/// Opens the list `field` of the panel and takes `value`.
fn pick(t: &mut TestApp, field: &str, value: &str) {
    press(t, field);
    let row = called(t, value).pop().unwrap_or_else(|| panic!("no `{value}` in `{field}`")).0;
    click(t, &row);
}

/// As [`pick`], for a list with more rows than one sees at once: types the name into its search first.
fn find_and_pick(t: &mut TestApp, field: &str, value: &str) {
    press(t, field);
    t.ok("ui.text", json!({"text": value}));
    t.frames(3);
    let row = called(t, value).pop().unwrap_or_else(|| panic!("no `{value}` in `{field}`")).0;
    click(t, &row);
}

/// What `ui.elements` tells of the control of the panel called `name`.
fn state(t: &mut TestApp, name: &str) -> Value {
    let id = control(t, name).unwrap_or_else(|| panic!("no `{name}` in the panel"));
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().find(|e| e["id"] == id.as_str()).unwrap().clone()
}

/// Whether a list called `name` stands in the panel; the bar of the window has some of the same names.
fn has_list(t: &mut TestApp, name: &str) -> bool {
    control(t, name).is_some() && state(t, name)["role"] == "comboBox"
}

/// Waits until the glyphs of the steps are known and the main button is called `name`.
fn settles(t: &mut TestApp, name: &str) {
    for _ in 0..600 {
        if control(t, name).is_some() && state(t, name)["enabled"] == true {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
        t.frames(2);
    }
    panic!("the button is not `{name}`");
}

/// An accent is chosen in the panel. The letters with another form of it are off until the check over them is pressed, and
/// the number in the button follows. They change with the others in one step; a drawn accent stays.
#[test]
fn the_check_of_a_group_takes_its_glyphs_in() {
    let mut t = panel_with_parts(&["cacute", "Eacute", "nacute"]);
    assert!(has_list(&mut t, "Masters"));
    add(&mut t, "Add Accent");
    assert_eq!(state(&mut t, "Change 0 Glyphs")["enabled"], json!(false), "the font has two accents, and none is chosen");
    assert!(!has_list(&mut t, "Masters"), "an accent goes into every master");
    assert_eq!(state(&mut t, "New glyphs")["enabled"], json!(false));

    pick(&mut t, "Accent", "acutecomb");
    settles(&mut t, "Change 1 Glyph");
    assert!(in_view(&mut t, "cacute").2 && !in_view(&mut t, "Eacute").2 && !in_view(&mut t, "Other Accent").2);
    turn(&mut t, "Other Accent");
    assert!(in_view(&mut t, "Eacute").2 && in_view(&mut t, "Other Accent").2);
    let (font, before) = (t.app.session.font().unwrap().clone(), steps(&t));
    run(&mut t, "Change 2 Glyphs");
    let after = t.app.session.font().unwrap().clone();
    let has = |name: &str, part: &str| uses(after.glyph(name).unwrap(), part);
    assert!(has("cacute", "acutecomb") && has("Eacute", "acutecomb") && !has("Eacute", "acutecomb.001"));
    assert_eq!(after.glyph("nacute"), font.glyph("nacute"));
    assert_eq!(steps(&t), before + 1);
    chord(&mut t, "z");
    assert!(*t.app.session.font().unwrap() == font);
}

/// The letter the font lacks stands in the view for the selected glyph its accent goes onto, can be left out, and lands as one
/// step that one undo takes back. The letter of another selected glyph is in the font but not selected, so it stays.
#[test]
fn a_selected_glyph_brings_the_letter_the_font_lacks() {
    let mut t = panel_with_parts(&["a", "c"]);
    add(&mut t, "Add Accent");
    pick(&mut t, "Accent", "acutecomb");
    settles(&mut t, "Change 1 Glyph");
    assert!(in_view(&mut t, "aacute").2);
    turn(&mut t, "aacute");
    assert!(!in_view(&mut t, "aacute").2 && control(&mut t, "Change 0 Glyphs").is_some());
    turn(&mut t, "aacute");
    settles(&mut t, "Change 1 Glyph");

    let (font, before) = (t.app.session.font().unwrap().clone(), steps(&t));
    assert!(font.glyph("aacute").is_none());
    run(&mut t, "Change 1 Glyph");
    let after = t.app.session.font().unwrap().clone();
    let aacute = after.glyph("aacute").unwrap();
    assert!(uses(aacute, "a") && uses(aacute, "acutecomb"));
    for name in ["a", "c", "cacute"] {
        assert_eq!(after.glyph(name), font.glyph(name), "{name}");
    }
    assert_eq!(steps(&t), before + 1);
    chord(&mut t, "z");
    assert!(*t.app.session.font().unwrap() == font);
}

/// The side goes with the height until somebody chooses one, and is there only for a corner shape. Another shape gives way
/// once its group is switched on.
#[test]
fn a_shape_is_added_with_its_height_and_side() {
    let mut t = panel_with_parts(&["n", "h", "H"]);
    add(&mut t, "Add Shape");
    assert!(has_list(&mut t, "Masters") && control(&mut t, "Both").is_none());
    pick(&mut t, "Shape", "_corner.foot");
    assert_eq!(state(&mut t, "Both")["toggled"], json!(true));
    pick(&mut t, "Height", "x-height");
    assert_eq!(state(&mut t, "Left")["toggled"], json!(true));
    pick(&mut t, "Height", "Baseline");
    assert_eq!(state(&mut t, "Both")["toggled"], json!(true));
    press(&mut t, "Right");
    pick(&mut t, "Height", "x-height");
    assert_eq!(state(&mut t, "Right")["toggled"], json!(true), "somebody chose it");
    press(&mut t, "Both");
    pick(&mut t, "Height", "Baseline");

    settles(&mut t, "Change 2 Glyphs");
    turn(&mut t, "Other Shape");
    let (font, before) = (t.app.session.font().unwrap().clone(), steps(&t));
    run(&mut t, "Change 3 Glyphs");
    let after = t.app.session.font().unwrap().clone();
    for name in ["n", "h", "H"] {
        let glyph = after.glyph(name).unwrap();
        assert!(uses(glyph, "_corner.foot") && !uses(glyph, "_corner.slab"), "{name}");
    }
    assert_eq!(steps(&t), before + 1);
    chord(&mut t, "z");
    assert!(*t.app.session.font().unwrap() == font);
}

/// A part takes only the place of one of its sort: another From clears a To that does not fit. The step works in every
/// master, also where one alone was chosen before.
#[test]
fn another_part_to_replace_clears_the_new_one_of_another_sort() {
    let mut t = panel_with_parts(&["h", "Eacute"]);
    let id = t.app.session.font().unwrap().masters[0].clone();
    let master = t.app.session.font().unwrap().master_name(&id).to_string();
    pick(&mut t, "Masters", &master);
    assert_eq!(kept(&mut t)["one_weight"], json!(true));
    add(&mut t, "Replace Component");
    assert!(!has_list(&mut t, "Masters"));
    assert_eq!(state(&mut t, "To")["enabled"], json!(false), "nothing is chosen to replace");
    pick(&mut t, "From", "acutecomb.001");
    // Every glyph of the font could take its place.
    find_and_pick(&mut t, "To", "acutecomb");
    assert_eq!(kept(&mut t)["steps"][0]["part"], json!("acutecomb"));
    settles(&mut t, "Change 1 Glyph");

    pick(&mut t, "From", "_corner.slab");
    let step = kept(&mut t)["steps"][0].clone();
    assert_eq!((&step["from"], &step["part"]), (&json!("_corner.slab"), &Value::Null));
    assert!(control(&mut t, "Replace Shape").is_some() && control(&mut t, "Change 0 Glyphs").is_some());
    // The panel Glyphs has all of them too.
    let stand = |t: &mut TestApp| ["_corner.foot", "_corner.slab", "acutecomb"].map(|name| called(t, name).len());
    let [foot, slab, acute] = stand(&mut t);
    press(&mut t, "To");
    assert_eq!(stand(&mut t), [foot + 1, slab, acute], "only what fits is offered");
    let row = called(&mut t, "_corner.foot").pop().unwrap().0;
    click(&mut t, &row);
    settles(&mut t, "Change 1 Glyph");
    let before = steps(&t);
    run(&mut t, "Change 1 Glyph");
    let after = t.app.session.font().unwrap().clone();
    let h = after.glyph("h").unwrap();
    assert!(uses(h, "_corner.foot") && !uses(h, "_corner.slab"), "no master has the old one");
    assert_eq!(steps(&t), before + 1);
}

/// Escape in an open list closes the list alone, in as many presses as its search needs.
#[test]
fn escape_in_a_list_leaves_the_view_open() {
    let mut t = panel_with_parts(&["n", "h"]);
    add(&mut t, "Add Shape");
    press(&mut t, "Shape");
    assert!(view_shows(&mut t) && !called(&mut t, "Find Shape").is_empty());
    for _ in 0..3 {
        if called(&mut t, "Find Shape").is_empty() {
            break;
        }
        key(&mut t, "Escape", json!({}));
        t.frames(4);
        assert!(view_shows(&mut t) && control(&mut t, "Add Step").is_some());
    }
    assert!(called(&mut t, "Find Shape").is_empty(), "the list is still open");
}

/// Gives the panel `recipe` as this computer kept it.
fn keeps(t: &mut TestApp, recipe: &Value) {
    let mut places = t.app.places.take().unwrap();
    places.with(&mut t.app, false, |place, _| place.take_work(super::WORK, recipe)).unwrap();
    t.app.places = Some(places);
    t.frames(6);
}

/// A recipe can name a glyph this font lacks: the panel says which, and the button does nothing. So it is with a glyph of
/// another sort, also where every glyph gets a copy. Copies can't be given an accent.
#[test]
fn a_step_that_does_not_fit_the_font_or_the_result_does_nothing() {
    let mut t = panel_with_parts(&["n"]);
    keeps(&mut t, &json!({"steps": [{"kind": "shape", "a": 0, "part": "acutecomb"}]}));
    assert_eq!(state(&mut t, "Change 0 Glyphs")["enabled"], json!(false));
    press(&mut t, "New glyphs");
    assert_eq!(state(&mut t, "Add 1 Glyph")["enabled"], json!(false));

    keeps(&mut t, &json!({"steps": [{"kind": "shape", "a": 0, "part": "_corner.gone"}]}));
    assert!(t.frames.texts().iter().any(|run| run.text == "Not in the font: _corner.gone"));
    assert_eq!(state(&mut t, "Change 0 Glyphs")["enabled"], json!(false));

    press(&mut t, "New glyphs");
    press(&mut t, "Add Step");
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let rows: Vec<&Value> = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Add Accent").collect();
    assert!(!rows.is_empty() && rows.iter().all(|row| row["enabled"] == false));
}

/// The row Auto Space of the menu changes nothing by itself: it leads to the view, which begins with a text. The button spaces
/// the master in use alone, as one step that one undo takes back, and the own recipe is as it was.
#[test]
fn auto_space_in_the_menu_shows_what_comes_of_it_first() {
    let mut t = started();
    t.frames.screen(vec2(1440.0, 1600.0));
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    select_cells(&mut t, &["n"]);
    let (own, font, before) = (kept(&mut t), t.app.session.font().unwrap().clone(), steps(&t));
    t.ok("ui.menu.invoke", json!({"command": "spacing.autoSpace"}));
    t.frames(6);
    assert!(view_shows(&mut t) && in_view(&mut t, "Text").2);
    settles(&mut t, "Change 4 Glyphs");
    assert!(t.frames.texts().iter().any(|run| run.text == "Distance"), "the slider has its name over it");
    enter(&mut t, "Distance", "10");
    settles(&mut t, "Change 4 Glyphs");
    assert_eq!((steps(&t), kept(&mut t)), (before, own.clone()));
    assert!(*t.app.session.font().unwrap() == font);

    run(&mut t, "Change 4 Glyphs");
    // The letters the others follow move along with the distance.
    assert_eq!((sides(&t, "n", 0), sides(&t, "H", 0)), ((60.0, 500.0), (90.0, 630.0)));
    // The left side of h is linked to that of n.
    assert_eq!(sides(&t, "h", 0), (60.0, 490.0));
    for glyph in ["n", "o", "h", "H"] {
        assert_eq!(sides(&t, glyph, 1), crate::places::testing::sides_of(&font, glyph, 1), "{glyph}");
    }
    assert_eq!((steps(&t), kept(&mut t)), (before + 1, own));
    chord(&mut t, "z");
    assert!(*t.app.session.font().unwrap() == font);
}

/// Several glyphs that are selected in Glyphs are the ones the row is for, and a script that names glyphs runs at once.
#[test]
fn auto_space_is_for_the_selected_glyphs_and_runs_at_once_for_a_script() {
    let mut t = started();
    t.frames.screen(vec2(1440.0, 1600.0));
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    select_cells(&mut t, &["n", "h"]);
    t.ok("ui.menu.invoke", json!({"command": "spacing.autoSpace"}));
    t.frames(6);
    settles(&mut t, "Change 2 Glyphs");
    shows_panel(&mut t, false);
    let before = steps(&t);
    t.ok("engine.execute", json!({"command": "spacing.autoSpace", "params": {"glyphs": ["o"], "method": "tight"}}));
    t.frames(6);
    assert_eq!((steps(&t), sides(&t, "o", 0)), (before + 1, (0.0, 420.0)));
    assert!(!view_shows(&mut t));
}

/// In a master where none of the letters to follow is drawn the panel says so, and the distance is the white itself.
#[test]
fn auto_space_takes_the_white_where_nothing_is_drawn_to_follow() {
    let mut t = started();
    t.frames.screen(vec2(1440.0, 1600.0));
    let id = masters(&t.app.session)[0].clone();
    t.app.session.execute("path.addRectangle", &json!({"glyph": "x", "layer": id, "x": 70, "y": 0, "width": 100, "height": 500})).unwrap();
    let undraw = |font: &mut glyphcraft_model::Font| -> glyphcraft_engine::Result<()> {
        for name in ["n", "o", "h", "H"] {
            font.glyph_mut(name)?.layer_mut(&id).unwrap().shapes.clear();
        }
        Ok(())
    };
    t.app.session.edit("undraw", undraw).unwrap();
    t.app.view_changed();
    go(&mut t, json!({"place": "edit", "glyph": "x"}));
    select_cells(&mut t, &["x"]);
    t.ok("ui.menu.invoke", json!({"command": "spacing.autoSpace"}));
    t.frames(6);
    assert!(t.frames.texts().iter().any(|run| run.text == "Not drawn: n, o, v, H, O, V"));
    assert_eq!(state(&mut t, "Change 0 Glyphs")["enabled"], json!(false));
    enter(&mut t, "Distance", "40");
    settles(&mut t, "Change 1 Glyph");
    run(&mut t, "Change 1 Glyph");
    assert_eq!(sides(&t, "x", 0), (40.0, 180.0));
}

/// Add Accent and Replace Component work on every master, so they can't join Auto Space while it is for one: a master that is
/// spaced already would be spaced again.
#[test]
fn a_step_for_every_master_does_not_join_auto_space_for_one() {
    let offered = |one: bool| {
        let mut t = panel();
        keeps(&mut t, &json!({"steps": [{"kind": "space", "a": 0}], "one_weight": one}));
        press(&mut t, "Add Step");
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let all = all["elements"].as_array().unwrap();
        ["Add Accent", "Replace Component", "Change Spacing"].map(|name| {
            let mut rows = all.iter().filter(|e| e["label"] == name).peekable();
            assert!(rows.peek().is_some(), "{name}");
            rows.all(|row| row["enabled"] != false)
        })
    };
    assert_eq!(offered(true), [false, false, true]);
    assert_eq!(offered(false), [true, true, true]);
}

/// The glyphs the others follow stand in the panel. One can be added by its name, and a press on one leads to it with the tool
/// Spacing; the step stays.
#[test]
fn a_glyph_the_others_follow_is_added_and_opened_to_be_spaced() {
    let mut t = panel();
    add(&mut t, "Auto Space");
    settles(&mut t, "Change 2 Glyphs");
    assert_eq!(kept(&mut t)["one_weight"], json!(true), "the master in use");
    press(&mut t, "Add Glyph");
    assert!(!called(&mut t, "Find Glyph").is_empty());
    t.ok("ui.text", json!({"text": "h"}));
    t.frames(2);
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
    assert_eq!(kept(&mut t)["steps"][0]["like"], json!(["h"]));

    assert!(view_shows(&mut t));
    press(&mut t, "H");
    t.frames(6);
    assert!(!view_shows(&mut t));
    let shown = t.ok("ui.inspect", json!({}));
    assert_eq!(shown["places"]["first"]["glyph"], json!("H"));
    let mut places = t.app.places.take().unwrap();
    let edit = places.with(&mut t.app, false, |place, _| place.save()).unwrap();
    t.app.places = Some(places);
    assert_eq!(edit["tool"], json!("space"));
    assert_eq!(kept(&mut t)["steps"][0]["like"], json!(["h"]));
}

/// "Add to Export" keeps the steps as filters of the instance that is picked beside it, for the chosen glyphs alone, and
/// changes no glyph.
#[test]
fn the_steps_are_added_to_the_export_of_an_instance() {
    let mut t = panel();
    add(&mut t, "Change Spacing");
    enter(&mut t, "Left", "10");
    let (n, before) = (width(&t, "n", 0), steps(&t));
    open_menu(&mut t);
    pick_row(&mut t, "Add to Export");
    pick_row(&mut t, "Medium");
    t.frames(4);
    let params = &t.app.session.font().unwrap().instances[0].params.0;
    let filters: Vec<String> = params.iter().filter(|p| p.name == "Filter").filter_map(|p| p.value.as_str().map(str::to_string)).collect();
    let [filter] = filters.as_slice() else { panic!("{filters:?}: {}", crate::places::testing::said(&mut t)) };
    assert!(filter.starts_with("Transformations;LSB:+10;") && filter.ends_with("include:n,o;"), "{filter}");
    assert_eq!((width(&t, "n", 0), steps(&t)), (n, before + 1));
}

#[test]
fn the_current_glyph_set_is_a_choice_of_glyphs() {
    let mut t = started();
    t.frames.screen(vec2(1440.0, 1600.0));
    go(&mut t, json!({"place": "glyphs", "glyph": "n"}));
    let row = called(&mut t, "Lowercase").first().expect("the set stands in Glyph Sets").0.clone();
    click(&mut t, &row);
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    shows_panel(&mut t, true);
    press(&mut t, "Glyphs");
    pick_row(&mut t, "Current set");
    assert!(control(&mut t, "Change 26 Glyphs").is_some());
}
