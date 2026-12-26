//! The panel Layers, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;

use craft::host::{Host, Picked, ScriptedFiles};
use egui::epaint::ColorMode;
use egui::{Color32, Event, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::{drawing_group, is_drawing_layer};
use glyphcraft_engine::color::layers::{ColorLayerKind, kind};
use glyphcraft_engine::imagery::{self, Rgba8};
use glyphcraft_engine::interp::instance::{InterpOptions, instance_font};
use glyphcraft_engine::interp::sources::is_inactive;
use glyphcraft_model::{AxisRule, Color, Dimension, GradientKind, Layer, LayerAttrs, PaletteEntry, PerAxis, Shape, ShapeAttrs, SmartPole};
use serde_json::{Value, json};

use super::special::version_name;
use super::tree::locked;
use super::{Layers, is_version, name_of, own_color};
use crate::app::APP;
use crate::places::testing::{chord, drag, every_row_works, font, found, go, key, press, said, started, steps, two_axes};
use crate::places::tokens::LIGHT as LOOK;
use crate::testing::TestApp;

fn at_n() -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t
}

/// Edit at n and a weight of the row, in a window high enough for the whole of Properties: Light at 100, Medium at 500,
/// which is calculated, and Bold at 900.
fn at(weight: u64) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": weight}));
    tall(&mut t);
    t
}

fn tall(t: &mut TestApp) {
    t.frames.screen(vec2(1440.0, 2400.0));
    t.frames(6);
}

const LIGHT: u64 = 0;
const MEDIUM: u64 = 1;
const BOLD: u64 = 2;

fn layers(t: &TestApp) -> Vec<Layer> {
    t.app.session.font().unwrap().glyph("n").unwrap().layers.clone()
}

/// From and to of each range drawing of n on the first axis, in design units.
fn ranges(t: &TestApp) -> Vec<(Option<f64>, Option<f64>)> {
    layers(t).iter().filter_map(|l| l.info.attrs.axis_rules.values().next()).map(|r| (r.min, r.max)).collect()
}

/// The highest element called `name` in the panels at the right; `field` asks for a number.
fn control(t: &mut TestApp, name: &str, field: bool) -> Value {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let side = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap_or(f64::MIN);
    let kind = |e: &Value| if field { e["role"] == "spinButton" } else { !["spinButton", "slider", "label"].iter().any(|role| e["role"] == *role) };
    let fits = |e: &&Value| e["label"] == name && side(e, 0) > 1100.0 && kind(e);
    let found = all["elements"].as_array().unwrap().iter().filter(fits).min_by(|a, b| side(a, 1).total_cmp(&side(b, 1)));
    found.unwrap_or_else(|| panic!("no `{name}` in {all}")).clone()
}

fn tap(t: &mut TestApp, name: &str) {
    let id = control(t, name, false)["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
}

/// A press on a row that is no drawing takes the selection off the nodes, so that Delete is not for them.
#[test]
fn a_press_on_the_row_of_the_background_leaves_no_nodes_selected() {
    let mut t = at(LIGHT);
    // The row shows once something stands behind.
    put_style_behind(&mut t, "Bold");
    t.app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Point(0, 0)]));
    t.frames(2);
    tap(&mut t, "Background");
    assert!(t.app.view.selected().selection.is_empty());
}

/// Types a number into a field of Properties.
fn set(t: &mut TestApp, name: &str, text: &str) {
    let id = control(t, name, true)["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(6);
}

/// Picks `what` in the menu of the panel Layers.
fn pick(t: &mut TestApp, what: &str) {
    let id = menu_with(t, what);
    t.ok("ui.click", json!({"element": id}));
    t.frames(8);
}

/// Opens the menu of the panel that has the row `what`, behind the three dots at its head, and gives the id of the row.
fn menu_with(t: &mut TestApp, what: &str) -> Value {
    let dots: Vec<Value> = elements(t).into_iter().filter(|e| e["label"] == "Panel Menu").map(|e| e["id"].clone()).collect();
    for id in dots {
        t.ok("ui.click", json!({"element": id}));
        t.frames(4);
        if let Some(row) = elements(t).iter().find(|e| e["label"] == what && e["role"].as_str().is_some_and(|r| r.starts_with("menuItem"))) {
            return row["id"].clone();
        }
        key(t, "Escape", json!({}));
        t.frames(2);
    }
    panic!("no panel has `{what}` in its menu");
}

fn drawings(t: &TestApp) -> usize {
    t.app.session.font().unwrap().glyph("n").unwrap().layers.len()
}

#[test]
fn a_new_version_is_kept_in_every_master_and_new_layer_adds_one_to_draw_on() {
    let mut t = at_n();
    let (before, done) = (drawings(&t), steps(&t));
    press(&mut t, "New Version");
    assert_eq!((drawings(&t), steps(&t)), (before + 2, done + 1));
    let versions: Vec<String> =
        t.app.session.font().unwrap().glyph("n").unwrap().layers.iter().filter(|l| is_version(l)).map(|l| name_of(l).to_string()).collect();
    let kept = versions.last().unwrap();
    assert_eq!(versions.iter().filter(|name| *name == kept).count(), 2, "one name in both masters: {versions:?}");
    assert!(kept.starts_with("Version ") && found(&mut t, kept).is_some(), "{kept} is listed under the drawing");
    press(&mut t, "New Layer");
    t.frames(6);
    let font = t.app.session.font().unwrap();
    let layer = font.glyph("n").unwrap().layers.iter().find(|l| is_drawing_layer(l)).unwrap();
    assert!(layer.shapes.is_empty());
    assert!(found(&mut t, "Layer 1").is_some() && found(&mut t, "Background").is_some());
    press(&mut t, "Delete Layer");
    chord(&mut t, "z");
    chord(&mut t, "z");
    chord(&mut t, "z");
    assert_eq!(drawings(&t), before);
}

/// A new version can get the id of one that Undo took back, and is not shown for that. What Undo or Redo brings back is as it was.
#[test]
fn what_is_kept_about_a_layer_is_not_about_the_next_one_with_its_id() {
    let add = ("layers.addBackupLayer", json!({"glyphs": ["n"], "name": "old"}));
    let ids = |s: &Session| s.font().unwrap().glyph("n").unwrap().layers.iter().map(|l| l.id.clone()).collect::<Vec<_>>();
    let nothing = json!({});
    for (then, stays) in [(["undo", "add"], false), (["undo", "redo"], true), (["delete", "undo"], true)] {
        let mut s = font();
        let before = ids(&s);
        s.execute(add.0, &add.1).unwrap();
        let id = ids(&s).into_iter().find(|id| !before.contains(id)).unwrap();
        let mut layers = Layers { held: "n".into(), ..Layers::default() };
        layers.behind.compare(&id, true);
        layers.color.hide(id.clone(), true);
        layers.hidden.insert(id.clone());
        s.report_font_changes();
        for step in then {
            match step {
                "undo" => s.execute("edit.undo", &nothing),
                "redo" => s.execute("edit.redo", &nothing),
                "delete" => s.execute("layers.delete", &json!({"glyphs": ["n"], "layers": [id]})),
                _ => s.execute(add.0, &add.1),
            }
            .unwrap();
        }
        s.take_font_changes().iter().for_each(|change| layers.carry(change));
        assert!(ids(&s).contains(&id), "{then:?}: the id is there again");
        assert_eq!([layers.behind.compares(&id), layers.color.hides(&id), layers.hidden.contains(&id)], [stays; 3], "{then:?}");
    }
}

#[test]
fn what_stands_behind_is_read_back_only_as_far_as_it_makes_sense() {
    let mut layers = Layers::default();
    let list = json!([{"letter": "o"}, {"from": {"file": 3}}, {"from": {"style": "Bold"}, "edge": "up"}]);
    layers.restore(&json!({"behind": {"/a.glyphs": list, "/b.glyphs": 3}}));
    let bold = json!([{"from": {"style": "Bold"}, "letter": null, "on": true, "tint": 0, "edge": "left", "offset": 0.0, "fill": false, "opacity": 60.0, "group": null}]);
    let kept = json!({"behind": {"/a.glyphs": bold}});
    assert_eq!(layers.save(), kept);
}

#[test]
fn versions_kept_in_one_minute_are_told_apart() {
    let mut names: Vec<String> = Vec::new();
    for when in [Some("22 Dec 14:05"), Some("22 Dec 14:05"), Some("22 Dec 14:05"), Some("22 Dec 14:06"), None, None] {
        let name = version_name("Version {when}", when, |name| names.iter().any(|n| n == name));
        names.push(name);
    }
    let told = ["Version 22 Dec 14:05", "Version 22 Dec 14:05 (2)", "Version 22 Dec 14:05 (3)", "Version 22 Dec 14:06", "Version 1", "Version 2"];
    assert_eq!(names, told);
}

#[test]
fn the_sign_of_a_component_row_lists_the_glyphs_that_use_the_base() {
    let mut t = at(LIGHT);
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "component": "o"}}));
    t.frames(4);
    // The sign shows on the row that is selected.
    choose(&mut t, "o");
    let named = |t: &mut TestApp| elements(t).iter().filter(|e| e["label"] == "n").count();
    let before = named(&mut t);
    sign(&mut t, "o", "Show Glyphs Using o");
    assert!(named(&mut t) > before, "n is listed under the tree");
}

/// The meshes of one color that a frame paints: where each stands.
fn painted_in(t: &mut TestApp, color: Color32) -> Vec<Rect> {
    let paint = paint(t);
    let of = |s: &egui::Shape| matches!(s, egui::Shape::Mesh(m) if m.vertices.iter().any(|v| v.color == color));
    paint.into_iter().filter(of).map(|s| s.visual_bounding_rect()).collect()
}

/// What a frame paints.
fn paint(t: &mut TestApp) -> Vec<egui::Shape> {
    t.frames.record_paint();
    t.frame();
    let mut paint = t.frames.take_paint().unwrap();
    // Nobody draws this frame; egui wants to be told that its textures are not needed.
    paint.textures_delta.clear();
    paint.shapes.into_iter().map(|s| s.shape).collect()
}

#[test]
fn under_a_layer_to_draw_on_the_glyph_stays_as_a_pale_shape_and_the_layer_has_a_color_of_its_own() {
    let mut t = at(LIGHT);
    // Left of the panels at the right: the small pictures of Layers are pale, too.
    let pale = |t: &mut TestApp| painted_in(t, LOOK.pale).iter().filter(|at| at.right() < 1100.0).count();
    let before = pale(&mut t);
    press(&mut t, "New Layer");
    t.frames(6);
    assert_eq!(pale(&mut t), before + 1, "the glyph, under a layer with nothing in it yet");

    let layer = layers(&t).into_iter().find(is_drawing_layer).unwrap().id;
    let params = json!({"glyph": "n", "layer": layer, "x": 0, "y": 0, "width": 50, "height": 50});
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": params}));
    t.frames(4);
    let own = ColorMode::Solid(own_color(&LOOK));
    let lines = |t: &mut TestApp| paint(t).iter().filter(|s| matches!(s, egui::Shape::Path(p) if p.stroke.color == own)).count();
    assert!(pale(&mut t) == before + 1 && lines(&mut t) > 0);

    choose(&mut t, "n");
    assert_eq!(pale(&mut t), before, "the drawing itself is on the canvas again");
}

#[test]
fn the_picture_of_a_path_shows_it_in_the_whole_glyph() {
    let mut t = at(LIGHT);
    let params = json!({"glyph": "n", "x": 50, "y": 550, "width": 200, "height": 200});
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": params}));
    t.frames(4);
    let line = row(&mut t, "Path 2");
    let [whole, path] = [LOOK.pale, LOOK.ink].map(|color| {
        let found = painted_in(&mut t, color).into_iter().find(|at| line.contains_rect(*at));
        found.unwrap_or_else(|| panic!("nothing in {color:?}"))
    });
    assert!(whole.height() > 2.0 * path.height() && whole.contains(path.center()), "{path:?} in {whole:?}");
}

#[test]
fn the_field_that_finds_a_glyph_is_as_wide_as_its_popover() {
    let mut t = at(LIGHT);
    let fields =
        |t: &mut TestApp| -> Vec<Rect> { elements(t).iter().filter(|e| e["label"] == "Find glyph" && e["role"] != "label").map(place).collect() };
    let before = fields(&mut t);
    tap(&mut t, "Add Glyph to Background");
    let new: Vec<Rect> = fields(&mut t).into_iter().filter(|at| !before.contains(at)).collect();
    assert!(new.len() == 1 && new[0].width() > 250.0, "{new:?}");
}

#[test]
fn without_a_drawing_every_button_of_the_bottom_row_is_off() {
    let mut t = at(LIGHT);
    press(&mut t, "New Layer");
    t.frames(6);
    choose(&mut t, "Layer 1");
    let names = [
        "Add Glyph to Background",
        "Add Instance to Background",
        "Add Picture to Background",
        "Add Color Layer",
        "New Version",
        "New Group",
        "New Layer",
        "Delete Layer",
    ];
    let works = |t: &mut TestApp| names.map(|name| control(t, name, false)["enabled"] == true);
    assert_eq!(works(&mut t), [true; 8]);
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": MEDIUM}));
    assert_eq!(works(&mut t), [false; 8]);
}

#[test]
fn a_range_is_made_in_every_master_and_changed_in_properties_and_deleted() {
    let mut t = at(BOLD);
    let done = steps(&t);
    pick(&mut t, "Add Range Layer\u{2026}");
    assert_eq!((ranges(&t), steps(&t)), (vec![(Some(900.0), None); 2], done + 1));
    // The new row is selected, so Properties has its values.
    set(&mut t, "From: Weight", "600");
    set(&mut t, "To: Weight", "800");
    assert_eq!((ranges(&t), steps(&t)), (vec![(Some(600.0), Some(800.0)); 2], done + 3));
    set(&mut t, "To: Weight", "wide");
    assert_eq!(steps(&t), done + 3, "what is no number changes nothing");
    set(&mut t, "From: Weight", "850");
    assert_eq!(ranges(&t), [(Some(800.0), Some(800.0)); 2], "From goes no further than To");
    set(&mut t, "To: Weight", "900");
    assert_eq!(ranges(&t), [(Some(800.0), None); 2], "a side at the end of the axis is open");
    chord(&mut t, "z");
    chord(&mut t, "z");
    assert_eq!(ranges(&t), [(Some(600.0), Some(800.0)); 2]);
    press(&mut t, "Delete Layer");
    assert!(ranges(&t).is_empty(), "it goes in every master");
    assert!(found(&mut t, "From: Weight").is_none(), "Properties shows the glyph again");
}

#[test]
fn an_undo_that_takes_the_drawing_away_leads_properties_back_to_the_glyph() {
    let mut t = at(BOLD);
    pick(&mut t, "Add Range Layer\u{2026}");
    assert!(found(&mut t, "From: Weight").is_some());
    chord(&mut t, "z");
    t.frames(4);
    assert!(ranges(&t).is_empty() && found(&mut t, "From: Weight").is_none());
}

/// While From is dragged over the place of another range, both have the same one for a moment.
#[test]
fn a_dragged_range_leaves_the_one_it_passes_alone() {
    let mut t = at(BOLD);
    for from in [700, 600] {
        let params = json!({"glyph": "n", "allMasters": true, "ranges": {"wght": {"min": from}}});
        t.ok("engine.execute", json!({"command": "layers.setAlternate", "params": params}));
    }
    t.frames(4);
    tap(&mut t, "Range");
    let done = steps(&t);
    let from = place(&control(&mut t, "From: Weight", true)).center();
    drag(&mut t, PointerButton::Primary, from, from - vec2(160.0, 0.0));
    let mut all = ranges(&t);
    all.sort_by(|a, b| a.0.unwrap().total_cmp(&b.0.unwrap()));
    assert_eq!((all, steps(&t)), (vec![(Some(540.0), None), (Some(540.0), None), (Some(600.0), None), (Some(600.0), None)], done + 1));
}

#[test]
fn an_intermediate_drawing_made_between_two_masters_has_its_place_in_properties() {
    let mut t = at(MEDIUM);
    press(&mut t, "Add Intermediate Layer");
    t.frames(8);
    let place = |t: &TestApp| layers(t).iter().find_map(|l| l.info.attrs.coordinates.values().next().copied().flatten());
    assert_eq!(place(&t), Some(500.0));
    set(&mut t, "Position: Weight", "400");
    assert_eq!(place(&t), Some(400.0));
}

/// The weight an intermediate drawing belongs to is one press away from it; Properties goes there with the canvas.
#[test]
fn properties_leave_an_intermediate_drawing_with_the_canvas() {
    let mut t = at(MEDIUM);
    press(&mut t, "Add Intermediate Layer");
    t.frames(8);
    assert!(found(&mut t, "Position: Weight").is_some());
    let on = t.app.view.tab().layers.get("n").cloned();
    let master = layers(&t).into_iter().find(|l| Some(&l.id) == on.as_ref()).unwrap().master;
    t.ok("engine.execute", json!({"command": "layers.select", "params": {"glyphs": ["n"], "layer": master}}));
    t.frames(4);
    assert!(found(&mut t, "Position: Weight").is_none());
}

/// Where an intermediate drawing stands, Layers has it by its name and shows it, and offers no second one.
#[test]
fn an_intermediate_drawing_that_stands_at_a_weight_is_shown_there_and_not_added_again() {
    let mut t = at(MEDIUM);
    press(&mut t, "Add Intermediate Layer");
    t.frames(8);
    let (count, done) = (drawings(&t), steps(&t));
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": MEDIUM}));
    t.frames(4);
    assert!(!elements(&mut t).iter().any(|e| e["label"] == "Add Intermediate Layer"));
    press(&mut t, "Intermediate: Weight 500");
    t.frames(8);
    let on = t.app.view.tab().layers.get("n").cloned();
    let shown = layers(&t).into_iter().find(|l| Some(&l.id) == on.as_ref()).unwrap();
    assert!(!shown.info.attrs.coordinates.is_empty());
    assert_eq!((drawings(&t), steps(&t)), (count, done));
}

/// The row of an intermediate drawing is not pale while one draws on it, though its eye is off.
#[test]
fn the_row_of_the_drawing_on_the_canvas_is_not_pale() {
    let mut t = at(MEDIUM);
    press(&mut t, "Add Intermediate Layer");
    t.frames(8);
    let pale = |t: &mut TestApp| {
        let at = row(t, "Intermediate");
        let color = LOOK.text.gamma_multiply(crate::places::tokens::part::HIDDEN);
        let here = |s: &egui::Shape| matches!(s, egui::Shape::Text(text) if text.fallback_color == color && at.contains(text.visual_bounding_rect().center()));
        paint(t).iter().any(here)
    };
    assert!(!layers(&t).iter().any(|l| !l.info.attrs.coordinates.is_empty() && l.info.visible));
    assert!(!pale(&mut t));
    choose(&mut t, "n");
    assert!(pale(&mut t), "its eye is off");
}

/// The check in the menu of a drawing leaves it out between the masters, for this glyph and this drawing alone: its row is
/// pale, on the canvas too. The default master stays, and a version has no such row.
#[test]
fn a_drawing_is_left_out_between_masters_and_used_again() {
    let out = |t: &TestApp| -> Vec<String> { layers(t).iter().filter(|l| is_inactive(l)).map(|l| l.id.clone()).collect() };
    let width = |t: &TestApp| {
        let font = t.app.session.font().unwrap();
        let medium = font.instances.iter().position(|i| i.name == "Medium").unwrap();
        instance_font(font, medium, &InterpOptions::default()).unwrap().glyph("n").unwrap().layers[0].width
    };
    let pale = |t: &mut TestApp, name: &str| {
        let at = row(t, name);
        let color = LOOK.text.gamma_multiply(crate::places::tokens::part::HIDDEN);
        let here = |s: &egui::Shape| matches!(s, egui::Shape::Text(text) if text.fallback_color == color && at.contains(text.visual_bounding_rect().center()));
        paint(t).iter().any(here)
    };
    let check = |t: &mut TestApp, name: &str| {
        menu_of(t, name);
        let check = elements(t).into_iter().find(|e| e["label"] == "Use Between Masters");
        key(t, "Escape", json!({}));
        t.frames(2);
        check.map(|check| check["enabled"] == true)
    };
    let mut t = at(MEDIUM);
    let between = width(&t);
    press(&mut t, "Add Intermediate Layer");
    t.frames(8);
    t.app
        .session
        .edit("wider", |font| {
            let mut n = font.glyph_mut("n")?;
            n.layers.iter_mut().filter(|l| !l.info.attrs.coordinates.is_empty()).for_each(|l| l.width = 700.0);
            Ok(())
        })
        .unwrap();
    t.frames(4);
    let (drawn, before) = (width(&t), steps(&t));
    assert_ne!(drawn, between);
    pick_in(&mut t, "Intermediate", "Use Between Masters");
    assert_eq!((out(&t).len(), width(&t), steps(&t)), (1, between, before + 1));
    assert!(pale(&mut t, "Intermediate"));
    pick_in(&mut t, "Intermediate", "Use Between Masters");
    assert_eq!((out(&t).len(), width(&t)), (0, drawn));
    assert!(!pale(&mut t, "Intermediate"));

    let mut t = at(LIGHT);
    assert_eq!(check(&mut t, "n"), Some(false), "the default master");
    let mut t = at(BOLD);
    pick(&mut t, "New Version");
    let version = layers(&t).iter().rev().find(|l| is_version(l)).map(|l| name_of(l).to_string()).unwrap();
    assert_eq!(check(&mut t, &version), None);
    pick_in(&mut t, "n", "Use Between Masters");
    assert_eq!(out(&t), ["m02"]);
    assert!(pale(&mut t, "n"));
}

#[test]
fn a_range_on_one_axis_keeps_that_on_the_other() {
    let mut t = started();
    t.app.session = two_axes();
    t.frames(2);
    let params = json!({"glyph": "n", "allMasters": true, "ranges": {"wght": {"min": 600}}});
    t.ok("engine.execute", json!({"command": "layers.setAlternate", "params": params}));
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": LIGHT}));
    tall(&mut t);
    tap(&mut t, "Range");
    set(&mut t, "To: Breadth", "80");
    let rules: Vec<_> =
        layers(&t).iter().map(|l| l.info.attrs.axis_rules.values().copied().collect::<Vec<_>>()).filter(|rules| !rules.is_empty()).collect();
    assert_eq!(rules.len(), 4, "in every master");
    for rules in rules {
        assert_eq!([(rules[0].min, rules[0].max), (rules[1].min, rules[1].max)], [(Some(600.0), None), (None, Some(80.0))]);
    }
}

/// The attributes of the first path of the full-color layer in each master.
fn painted(t: &TestApp) -> Vec<ShapeAttrs> {
    let full = layers(t).into_iter().filter(|l| kind(l) == Some(ColorLayerKind::FullColor));
    full.map(|l| if let Shape::Path(path) = &l.shapes[0] { path.info.attrs.clone() } else { panic!("no path") }).collect()
}

fn alpha(color: &Color) -> f64 {
    match color {
        Color::Rgba([_, _, _, a]) => *a,
        Color::Palette { alpha, .. } => *alpha,
    }
}

#[test]
fn a_full_color_layer_gets_gradients_their_angle_and_its_opacity_in_every_master() {
    let mut t = at(LIGHT);
    pick(&mut t, "Add Full-Color Layer");
    tap(&mut t, "Full color");
    let done = steps(&t);
    tap(&mut t, "Linear");
    set(&mut t, "Angle", "90");
    set(&mut t, "Opacity", "50");
    assert_eq!((painted(&t).len(), steps(&t)), (2, done + 3));
    for attrs in painted(&t) {
        let gradient = attrs.gradient.unwrap();
        let GradientKind::Linear { start, end } = gradient.kind else { panic!("{:?}", gradient.kind) };
        let ends = [start.x, start.y, end.x, end.y];
        assert!(ends.iter().zip([0.5, 0.0, 0.5, 1.0]).all(|(is, to)| (is - to).abs() < 1e-6), "from the bottom to the top: {ends:?}");
        assert!(gradient.stops.iter().all(|s| (alpha(&s.color) - 0.5).abs() < 0.01), "{:?}", gradient.stops);
    }
    tap(&mut t, "Radial");
    assert!(painted(&t).iter().all(|a| a.gradient.as_ref().is_some_and(|g| matches!(g.kind, GradientKind::Radial { .. }))));
    tap(&mut t, "Solid");
    assert!(painted(&t).iter().all(|a| a.gradient.is_none() && (alpha(&a.fill_color.unwrap()) - 0.5).abs() < 0.01));
    chord(&mut t, "z");
    assert!(painted(&t).iter().all(|a| a.gradient.is_some()), "one step");
}

/// A layer whose colors differ in opacity goes to 0 and to 1 % and comes back as it was, each time as a step of its own.
#[test]
fn a_layer_that_was_faded_out_comes_back_with_its_proportions() {
    let mut t = at(LIGHT);
    pick(&mut t, "Add Full-Color Layer");
    let id = layers(&t).into_iter().find(|l| kind(l) == Some(ColorLayerKind::FullColor)).unwrap().id;
    let stops = json!([{"offset": 0.0, "color": "#FF0000FF"}, {"offset": 1.0, "color": "#0000FF80"}]);
    let params = json!({"glyph": "n", "layer": id, "shapes": [0], "type": "linear", "stops": stops});
    t.ok("engine.execute", json!({"command": "attributes.addGradient", "params": params}));
    t.frames(4);
    tap(&mut t, "Full color");
    let shares = |t: &TestApp| -> Vec<f64> {
        let layer = layers(t).into_iter().find(|l| l.id == id).unwrap();
        let Shape::Path(path) = &layer.shapes[0] else { panic!("no path") };
        path.info.attrs.gradient.as_ref().unwrap().stops.iter().map(|s| (alpha(&s.color) * 100.0).round()).collect()
    };
    assert_eq!(shares(&t), [100.0, 50.0]);
    for low in ["0", "1"] {
        set(&mut t, "Opacity", low);
        assert!(shares(&t)[0] <= 1.0);
        set(&mut t, "Opacity", "100");
        assert_eq!(shares(&t), [100.0, 50.0], "from {low} %");
    }
}

#[test]
fn a_layer_in_one_color_has_gradients_and_opacity_off() {
    let mut t = at(LIGHT);
    let master = t.app.session.font().unwrap().masters[0].id.clone();
    let params = json!({"glyph": "n", "layer": master, "index": "*", "add": true});
    t.ok("engine.execute", json!({"command": "layer.convertToColorPalette", "params": params}));
    t.frames(4);
    tap(&mut t, "Text color");
    for (name, field) in [("Linear", false), ("Radial", false), ("Opacity", true)] {
        assert_eq!(control(&mut t, name, field)["enabled"], false, "{name}");
    }
}

#[test]
fn an_svg_layer_gets_another_file_in_every_master() {
    let mut t = at(LIGHT);
    let files = ["/glyphcraft-test/n.svg", "/glyphcraft-test/other.svg"];
    let answers = files.map(|file| Picked::Paths(vec![PathBuf::from(file)])).to_vec();
    t.app.host = Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::answering(answers))).build());
    let shown = |t: &TestApp| -> Vec<String> {
        let svg = layers(t).into_iter().filter(|l| kind(l) == Some(ColorLayerKind::Svg));
        svg.filter_map(|l| l.info.image.as_ref()?.path.as_deref().map(str::to_string)).collect()
    };
    pick(&mut t, "Add SVG Layer\u{2026}");
    assert_eq!(shown(&t), [files[0]; 2]);
    let done = steps(&t);
    tap(&mut t, "SVG");
    tap(&mut t, "n.svg");
    assert_eq!((shown(&t), steps(&t)), (vec![files[1].to_string(); 2], done + 1));
}

fn elements(t: &mut TestApp) -> Vec<Value> {
    t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().unwrap().clone()
}

fn place(e: &Value) -> Rect {
    let side = |i: usize| e["rect"][i].as_f64().unwrap_or(f64::MIN) as f32;
    Rect::from_min_max(pos2(side(0), side(1)), pos2(side(2), side(3)))
}

/// The rows called `name`, from the top: rows with an eye or a lock. The drawing and a version name their paths alike.
fn lines(t: &mut TestApp, name: &str) -> Vec<Rect> {
    let all = elements(t);
    let is_sign = |e: &&Value| ["Hide Layer", "Show Layer", "Lock Layer", "Unlock Layer"].iter().any(|sign| e["label"] == *sign);
    let signs: Vec<Rect> = all.iter().filter(is_sign).map(place).collect();
    let named = all.iter().filter(|e| e["label"] == name).map(place);
    let mut rows: Vec<Rect> = named.filter(|r| signs.iter().any(|sign| r.y_range().contains(sign.center().y))).collect();
    // A row and its fold have one name: the widest of a line is the row.
    rows.sort_by(|a, b| a.center().y.total_cmp(&b.center().y).then(b.width().total_cmp(&a.width())));
    rows.dedup_by(|a, b| (a.center().y - b.center().y).abs() < 2.0);
    rows
}

/// The row `name` of the tree.
fn row(t: &mut TestApp, name: &str) -> Rect {
    let found = lines(t, name).into_iter().max_by(|a, b| a.width().total_cmp(&b.width()));
    found.unwrap_or_else(|| panic!("no row `{name}`"))
}

/// Presses the row `name` of the tree.
fn choose(t: &mut TestApp, name: &str) {
    let at = row(t, name).center();
    t.ok("ui.click", json!({"x": at.x, "y": at.y}));
    t.frames(6);
}

/// Presses the sign `sign` in the row `name`: its eye, its lock or an icon.
fn sign(t: &mut TestApp, name: &str, sign: &str) {
    let line = row(t, name).y_range();
    let found = elements(t).into_iter().find(|e| e["label"] == sign && line.contains(place(e).center().y));
    let id = found.unwrap_or_else(|| panic!("no `{sign}` in the row `{name}`"))["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
}

/// Opens the menu of the row `name`.
fn menu_of(t: &mut TestApp, name: &str) {
    let at = row(t, name).center();
    t.ok("ui.click", json!({"x": at.x, "y": at.y, "button": "right"}));
    t.frames(4);
}

/// Picks `what` in the menu of the row `name`.
fn pick_in(t: &mut TestApp, name: &str, what: &str) {
    menu_of(t, name);
    let all = elements(t);
    let found = all.iter().find(|e| e["label"] == what && e["role"].as_str().is_some_and(|r| r.starts_with("menuItem")));
    let id = found.unwrap_or_else(|| panic!("no `{what}` in the menu of `{name}`: {all:?}"))["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
}

/// Enters `name` in the field for another name, which has the keyboard.
fn rename(t: &mut TestApp, name: &str) {
    chord(t, "a");
    t.ok("ui.text", json!({"text": name}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(6);
}

/// What stands behind in the font that shows, as the window keeps it by the font's file: see [`filed`].
fn behind(t: &TestApp) -> Vec<Value> {
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    let file = t.app.session.active().unwrap().path.as_ref().expect("a font with a file").to_string_lossy().into_owned();
    state["layers"]["behind"][file].as_array().cloned().unwrap_or_default()
}

/// Saves the font as `Own.glyphcraft` in a folder for the test `name`, which removes it at its end.
fn filed(t: &mut TestApp, name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-layers-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Own.glyphcraft")}}));
    t.frames(4);
    dir
}

#[test]
fn a_group_of_layers_hides_and_locks_takes_a_row_in_and_is_taken_apart() {
    let mut t = at(LIGHT);
    for _ in 0..2 {
        press(&mut t, "New Layer");
        t.frames(6);
    }
    let drawn = |t: &TestApp| -> Vec<Layer> { layers(t).into_iter().filter(is_drawing_layer).collect() };
    for layer in drawn(&t) {
        let params = json!({"glyph": "n", "layer": layer.id, "x": 0, "y": 0, "width": 50, "height": 50});
        t.ok("engine.execute", json!({"command": "path.addRectangle", "params": params}));
    }
    t.frames(4);
    let groups = |t: &TestApp| -> Vec<Option<String>> { drawn(t).iter().map(|l| drawing_group(l).map(str::to_string)).collect() };
    let locks = |t: &TestApp| -> Vec<Option<bool>> { drawn(t).iter().map(locked).collect() };
    let stems = || Some("Stems".to_string());

    let done = steps(&t);
    choose(&mut t, "Layer 1");
    press(&mut t, "New Group");
    rename(&mut t, "Stems");
    assert_eq!((groups(&t), steps(&t)), (vec![stems(), None], done + 2));
    let (from, to) = (row(&mut t, "Layer 2").center(), row(&mut t, "Stems").center());
    drag(&mut t, PointerButton::Primary, from, to);
    t.frames(4);
    assert_eq!((groups(&t), steps(&t)), (vec![stems(); 2], done + 3));

    sign(&mut t, "Stems", "Hide Layer");
    let hidden = |t: &mut TestApp| elements(t).iter().filter(|e| e["label"] == "Show Layer").count();
    assert_eq!((hidden(&mut t), steps(&t)), (3, done + 3), "the group and both layers, and nothing of the font");
    sign(&mut t, "Stems", "Show Layer");
    assert_eq!(hidden(&mut t), 0);

    sign(&mut t, "Stems", "Lock Layer");
    let last = |t: &TestApp| t.app.session.active().unwrap().history.undo.last().unwrap().label.to_string();
    assert_eq!((locks(&t), steps(&t), last(&t)), (vec![Some(true); 2], done + 4, "Lock Layer".to_string()));
    sign(&mut t, "Stems", "Unlock Layer");
    assert_eq!((locks(&t), last(&t)), (vec![Some(false); 2], "Unlock Layer".to_string()));
    chord(&mut t, "z");
    assert_eq!(locks(&t), [Some(true); 2]);
    chord(&mut t, "z");
    assert_eq!(locks(&t), [Some(false); 2]);

    pick_in(&mut t, "Stems", "Ungroup Layers");
    assert_eq!(groups(&t), [None, None]);
    chord(&mut t, "z");
    assert_eq!(groups(&t), [stems(), stems()], "one step");
}

/// The row of a locked shape shows as selected, the canvas selects nothing, and neither Delete nor the trash can takes it.
#[test]
fn a_locked_shape_is_lit_in_its_row_and_stays() {
    let mut t = at(LIGHT);
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "component": "o"}}));
    t.frames(4);
    let shapes = |t: &TestApp| layers(t)[0].shapes.len();
    let count = shapes(&t);
    let trash = |t: &mut TestApp| control(t, "Delete Layer", false)["enabled"] == true;
    choose(&mut t, "o");
    assert!(trash(&mut t));
    sign(&mut t, "o", "Lock Layer");
    choose(&mut t, "o");
    assert!(t.app.view.selected().selection.is_empty());
    assert!(!trash(&mut t));
    key(&mut t, "Delete", json!({}));
    assert_eq!(shapes(&t), count);
    sign(&mut t, "o", "Unlock Layer");
    choose(&mut t, "o");
    key(&mut t, "Delete", json!({}));
    assert_eq!(shapes(&t), count - 1);
}

/// A message can light the row of a shape in another master: it waits until that one shows, and the canvas selects nothing.
#[test]
fn a_row_is_lit_from_outside_once_its_master_shows() {
    let mut t = at(LIGHT);
    let bold = layers(&t)[1].id.clone();
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "layer": bold, "component": "o"}}));
    t.frames(4);
    let trash = |t: &mut TestApp| control(t, "Delete Layer", false)["enabled"] == true;
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false, "rows": {"layer": bold, "shapes": [1]}}));
    assert!(!trash(&mut t), "Light shows, whose drawing has no such row");
    t.ok("engine.execute", json!({"command": "view.selectMaster", "params": {"master": bold}}));
    t.frames(6);
    assert!(trash(&mut t) && t.app.view.selected().selection.is_empty());

    // What is selected on the canvas afterwards is what the trash can is for.
    t.app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Shape(0)]));
    t.frames(4);
    tap(&mut t, "Delete Layer");
    let font = t.app.session.font().unwrap();
    let left = &font.glyph("n").unwrap().layer(&bold).unwrap().shapes;
    assert!(left.iter().any(|shape| matches!(shape, glyphcraft_model::Shape::Component(_))), "the row that was lit is not deleted");

    // With the master in the same call both come at once.
    let mut t = at(LIGHT);
    let bold = layers(&t)[1].id.clone();
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "layer": bold, "component": "o"}}));
    t.frames(4);
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false, "master": bold, "rows": {"layer": bold, "shapes": [1]}}));
    t.frames(6);
    assert!(control(&mut t, "Delete Layer", false)["enabled"] == true, "{}", t.app.status);
}

#[test]
fn a_range_turns_into_a_version_that_is_renamed_and_deleted_in_every_master() {
    let mut t = at(BOLD);
    let before = layers(&t).len();
    pick(&mut t, "Add Range Layer\u{2026}");
    pick_in(&mut t, "Range", "Turn into Version");
    assert!(ranges(&t).is_empty());
    let name = layers(&t).iter().find(|l| is_version(l)).map(|l| name_of(l).to_string()).unwrap();
    pick_in(&mut t, &name, "Rename");
    rename(&mut t, "Short bar");
    assert_eq!(layers(&t).iter().filter(|l| is_version(l) && name_of(l) == "Short bar").count(), 2);
    pick_in(&mut t, "Short bar", "Delete Layer");
    assert_eq!(layers(&t).len(), before);
}

/// The row of a component names it, whatever is selected on the canvas.
#[test]
fn the_row_of_a_component_replaces_it() {
    let mut t = at(LIGHT);
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "component": "o", "allMasters": true}}));
    t.frames(6);
    pick_in(&mut t, "o", "Replace Component\u{2026}");
    let picker = t.app.view.components.picker.clone().unwrap();
    assert_eq!((picker.from.as_deref(), picker.targets.get("components")), (Some("o"), Some(&json!([1]))));
}

/// The base glyph of a row opens as from the canvas: an accent over the letter, and the letter stays the one in the line.
#[test]
fn the_row_of_an_accent_opens_it_over_the_letter() {
    let mut t = at(LIGHT);
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "acutecomb", "unicodes": ["0301"]}}));
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": {"glyph": "acutecomb", "x": 0, "y": 0, "width": 200, "height": 100}}));
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "component": "acutecomb", "allMasters": true}}));
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.frames(6);
    pick_in(&mut t, "acutecomb", "Edit Base Glyph");
    let edit = t.edit(false);
    assert_eq!((edit.letter().map(|name| &**name), edit.glyph().map(|name| &**name)), (Some("n"), Some("acutecomb")));
}

#[test]
fn every_row_of_the_menus_of_layers_does_something() {
    let version = || {
        let mut t = at(BOLD);
        press(&mut t, "New Version");
        for layer in layers(&t).iter().filter(|l| is_version(l)) {
            let params = json!({"glyph": "n", "layer": layer.id, "name": "Saved in"});
            t.ok("engine.execute", json!({"command": "layers.rename", "params": params}));
        }
        t.frames(4);
        t
    };
    every_row_works(version, |t| menu_of(t, "Saved in"));
    every_row_works(version, |t| {
        menu_with(t, "Compare Versions\u{2026}");
    });
    let range = || {
        let mut t = at(BOLD);
        pick(&mut t, "Add Range Layer\u{2026}");
        t
    };
    every_row_works(range, |t| menu_of(t, "Range"));
    let layer = || {
        let mut t = at(BOLD);
        press(&mut t, "New Layer");
        t.frames(6);
        t
    };
    every_row_works(layer, |t| menu_of(t, "Layer 1"));
}

#[test]
fn a_key_and_the_eye_of_its_row_are_one_state() {
    let mut t = at(LIGHT);
    let dir = filed(&mut t, "saved");
    let eyes = |t: &TestApp| -> Vec<bool> { behind(t).iter().map(|e| e["on"] == true).collect() };
    key(&mut t, "u", json!({}));
    assert!(behind(&t).is_empty() && said(&mut t).to_string().contains("Same as saved"), "{}", said(&mut t));

    let done = steps(&t);
    key(&mut t, "b", json!({}));
    assert_eq!((&behind(&t)[0]["letter"], eyes(&t)), (&json!("h"), vec![true]));
    key(&mut t, "b", json!({}));
    assert_eq!(eyes(&t), [false], "the row stays");
    sign(&mut t, "h", "Show Layer");
    key(&mut t, "b", json!({}));
    assert_eq!(eyes(&t), [false], "the key hides what the eye showed");

    put_style_behind(&mut t, "Bold");
    key(&mut t, "w", json!({}));
    assert_eq!(eyes(&t), [false, false]);
    sign(&mut t, "Bold", "Show Layer");
    key(&mut t, "w", json!({}));
    assert_eq!((eyes(&t), steps(&t)), (vec![false; 2], done), "nothing of it is in the font");

    let params = json!({"glyph": "n", "x": 0, "y": 600, "width": 50, "height": 50});
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": params}));
    t.frames(4);
    key(&mut t, "u", json!({}));
    assert_eq!((&behind(&t)[2]["from"], eyes(&t)[2]), (&json!("saved"), true));
    pick(&mut t, "Show Last Saved");
    assert!(!eyes(&t)[2], "the row of the menu hides what the key showed");
    let _ = std::fs::remove_dir_all(dir);
}

/// The check box of the style `name` in the list of Add Style to Background, while that is open.
fn style_box(t: &mut TestApp, name: &str) -> Option<Value> {
    let is = |e: &Value| e["label"] == name && place(e).left() > 1100.0 && place(e).width() < 40.0;
    elements(t).into_iter().find(is).map(|e| e["id"].clone())
}

fn held_letter(t: &TestApp) -> std::sync::Arc<str> {
    let places = t.app.places.as_ref().unwrap();
    places.glyph_of(&t.app.view.state, places.active_side())
}

/// Puts a first style behind the glyph, in the list that W opens.
fn put_style_behind(t: &mut TestApp, name: &str) {
    key(t, "w", json!({}));
    t.frames(6);
    press_style(t, name);
}

/// Puts one more style behind the glyph or takes it away, with the button of the panel: W hides those that are there.
fn switch_style(t: &mut TestApp, name: &str) {
    tap(t, "Add Instance to Background");
    press_style(t, name);
}

/// Presses `name` in the list of styles, which is open, and closes the list.
fn press_style(t: &mut TestApp, name: &str) {
    let id = style_box(t, name).unwrap_or_else(|| panic!("no list with `{name}` is open"));
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
    let held = held_letter(t);
    key(t, "Escape", json!({}));
    t.frames(4);
    assert!(style_box(t, name).is_none(), "Escape closes the list");
    assert_eq!(held_letter(t), held);
    assert!(found(t, "Path 1").is_some(), "the glyph stays open: Layers still shows it");
}

#[test]
fn w_opens_the_list_of_styles_and_later_hides_and_shows_the_ones_one_added() {
    let mut t = at(LIGHT);
    let dir = filed(&mut t, "styles");
    let styles = |t: &TestApp| -> Vec<(Value, bool)> { behind(t).iter().map(|e| (e["from"]["style"].clone(), e["on"] == true)).collect() };
    let bold = |on: bool| vec![(json!("Bold"), on)];
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.layers", "show": false}}));
    key(&mut t, "w", json!({}));
    t.frames(6);
    assert!(style_box(&mut t, "Medium").is_some(), "the list opens, and the panel with it");
    assert!(behind(&t).is_empty(), "no style comes by itself");
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert!(style_box(&mut t, "Medium").is_none());

    put_style_behind(&mut t, "Bold");
    assert_eq!(styles(&t), bold(true));
    key(&mut t, "w", json!({}));
    assert_eq!(styles(&t), bold(false));
    pick(&mut t, "Show Instances in Background");
    assert_eq!(styles(&t), bold(true));
    t.ok("engine.execute", json!({"command": "places.showStyles", "params": {}}));
    t.frames(4);
    assert_eq!((styles(&t), style_box(&mut t, "Medium")), (bold(false), None), "the list opens only while there is none");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_menu_and_search_have_what_stands_behind_with_its_state() {
    let mut t = at(LIGHT);
    key(&mut t, "b", json!({}));
    menu_with(&mut t, "Show Similar Glyph");
    let all = elements(&mut t);
    let row = |name: &str| all.iter().find(|e| e["label"] == name && e["role"].as_str().is_some_and(|r| r.starts_with("menuItem"))).unwrap();
    let state = |name: &str| (row(name)["toggled"] == true, row(name)["enabled"] == true);
    let states = ["Show Similar Glyph", "Show Instances in Background", "Show Last Saved"].map(state);
    assert_eq!(states, [(true, true), (false, true), (false, false)]);
    key(&mut t, "Escape", json!({}));
    t.frames(2);

    let found = |t: &mut TestApp, name: &str| {
        key(t, "K", json!({"cmd": true}));
        t.ok("ui.text", json!({"text": name}));
        t.frames(3);
        let label = elements(t).iter().filter_map(|e| e["label"].as_str()).find(|l| l.starts_with(name)).map(str::to_string);
        key(t, "Escape", json!({}));
        t.frames(3);
        label.unwrap_or_else(|| panic!("Search has no `{name}`"))
    };
    assert_eq!(found(&mut t, "Show Similar Glyph"), "Show Similar Glyph");
    assert_eq!(found(&mut t, "Show Last Saved"), "Show Last Saved: Save the font first");
    go(&mut t, json!({"place": "weights"}));
    assert_eq!(found(&mut t, "Show Instances in Background"), "Show Instances in Background: Go to Edit first");
    assert!(t.error("engine.execute", json!({"command": "places.showStyles", "params": {}})).contains("Edit does not show"));
}

#[test]
fn a_picture_is_moved_scaled_turned_and_locked_in_properties() {
    let mut t = at(LIGHT);
    let file = picture_in_n(&mut t, "place");
    choose(&mut t, "Picture");
    let done = steps(&t);
    set(&mut t, "Horizontal position", "40");
    set(&mut t, "Scale", "200");
    set(&mut t, "Rotation", "90");
    let image = |t: &mut TestApp| t.app.session.execute("image.getInfo", &json!({"glyph": "n"})).unwrap()["image"].clone();
    let now = image(&mut t);
    let numbers = ["x", "y", "width", "height", "rotation"].map(|name| now[name].as_f64().unwrap());
    assert!(numbers.iter().zip([40.0, 0.0, 200.0, 100.0, 90.0]).all(|(is, to)| (is - to).abs() < 1e-6), "{now}");
    assert_eq!(steps(&t), done + 3);
    tap(&mut t, "Lock Picture");
    assert_eq!((&image(&mut t)["locked"], &control(&mut t, "Scale", true)["enabled"]), (&json!(true), &json!(false)));
    tap(&mut t, "Unlock Picture");
    assert_eq!(image(&mut t)["locked"], false);
    let _ = std::fs::remove_file(file);
}

/// The eye of the picture and that of the whole background hide it, also in a glyph with nothing else in it.
#[test]
fn both_eyes_over_a_picture_hide_it_on_the_canvas() {
    let mut t = at(LIGHT);
    let file = picture_in_n(&mut t, "eyes");
    let there = |t: &TestApp| t.app.tools.view.images.placed.len();
    assert_eq!(there(&t), 1);
    for name in ["Picture", "Background"] {
        choose(&mut t, "Picture");
        assert!(t.app.view.selected().image);
        sign(&mut t, name, "Hide Layer");
        assert_eq!((there(&t), t.app.view.selected().image), (0, false), "{name}: hidden, and no longer to be dragged");
        sign(&mut t, name, "Show Layer");
        assert_eq!(there(&t), 1, "{name}");
    }
    let shapes = (0..layers(&t)[0].shapes.len()).collect::<Vec<_>>();
    t.ok("engine.execute", json!({"command": "edit.delete", "params": {"glyph": "n", "side": "foreground", "shapes": shapes}}));
    t.frames(4);
    sign(&mut t, "Picture", "Hide Layer");
    assert_eq!(there(&t), 0, "nothing else in the glyph");
    let _ = std::fs::remove_file(file);
}

#[test]
fn a_picture_gets_its_opacity_in_properties_also_while_it_is_locked() {
    let mut t = at(LIGHT);
    let file = picture_in_n(&mut t, "opacity");
    choose(&mut t, "Picture");
    let shown = control(&mut t, "Opacity", true)["value"].to_string();
    assert!(shown.contains("50"), "{shown}");
    tap(&mut t, "Lock Picture");
    let done = steps(&t);
    set(&mut t, "Opacity", "20");
    assert_eq!((layers(&t)[0].info.image.as_ref().unwrap().alpha, steps(&t)), (Some(20.0), done + 1));
    assert!((t.app.tools.view.images.placed[0].alpha - 0.2).abs() < 1e-6);
    // Properties shows no picture that is gone.
    for _ in 0..3 {
        chord(&mut t, "z");
    }
    t.frames(4);
    assert!(layers(&t)[0].info.image.is_none() && !elements(&mut t).iter().any(|e| e["label"] == "Trace"));
    let _ = std::fs::remove_file(file);
}

/// The section Trace shows the outline without a step of the font, by the settings, and its button adds it in one step.
#[test]
fn a_picture_is_looked_at_as_an_outline_before_it_is_traced() {
    let mut t = at(LIGHT);
    let file = picture_in_n(&mut t, "trace");
    choose(&mut t, "Picture");
    let shapes = layers(&t)[0].shapes.len();
    let done = steps(&t);
    let hold = ColorMode::Solid(LOOK.hold);
    // The frame of the chosen picture has the same line, as a closed shape.
    let line = |s: &egui::Shape| matches!(s, egui::Shape::Path(p) if !p.closed && p.stroke.color == hold && p.stroke.width == super::trace::LINE);
    let traced = |t: &mut TestApp, wanted: bool| {
        for _ in 0..200 {
            t.frames(2);
            if paint(t).iter().any(line) == wanted {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    };
    let folded = |t: &mut TestApp| !elements(t).iter().any(|e| e["label"] == "Trace Image");
    assert!(folded(&mut t) && traced(&mut t, false), "the section begins folded");
    tap(&mut t, "Trace");
    assert!(traced(&mut t, true), "the outline shows");
    for name in ["Threshold", "Smoothness"] {
        assert!(t.frames.texts().iter().any(|run| run.text == name), "{name} stands over its slider");
    }
    // The picture is of one color, of a darkness of about two thirds.
    set(&mut t, "Threshold", "0.95");
    assert!(traced(&mut t, false), "nothing is that dark");
    let says = |t: &mut TestApp, wanted: bool| {
        (0..200).any(|_| {
            t.frames(2);
            std::thread::sleep(std::time::Duration::from_millis(20));
            elements(t).iter().any(|e| e["label"] == "Trace Picture" && e["enabled"] == json!(!wanted))
        })
    };
    assert!(says(&mut t, true), "the button is off while there is nothing to add");
    set(&mut t, "Threshold", "0.3");
    assert!(traced(&mut t, true));
    assert_eq!((layers(&t)[0].shapes.len(), steps(&t)), (shapes, done), "only looked at");
    tap(&mut t, "Trace Picture");
    assert_eq!((layers(&t)[0].shapes.len(), steps(&t)), (shapes + 1, done + 1));
    assert!(layers(&t)[0].info.image.is_some(), "the picture stays");
    tap(&mut t, "Trace");
    assert!(traced(&mut t, false), "folding takes the outline away");
    t.app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Point(0, 0)]));
    t.frames(2);
    pick_in(&mut t, "Picture", "Trace Picture\u{2026}");
    assert!(t.app.view.selected().selection.is_empty() && traced(&mut t, true), "the menu opens the section, whatever was selected");
    let _ = std::fs::remove_file(file);
}

/// Picks Font File… in the list of Add Glyph to Background: the host answers with a file.
fn choose_font_file(t: &mut TestApp) {
    tap(t, "Add Glyph to Background");
    let row = elements(t).into_iter().find(|e| e["label"] == "Font File\u{2026}").unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": row}));
    t.frames(8);
}

#[test]
fn a_font_file_is_chosen_in_the_list_of_glyphs_and_stands_behind() {
    let mut t = at(LIGHT);
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-layers-font-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (font, broken) = (dir.join("Other.glyphcraft"), dir.join("Broken.ttf"));
    std::fs::write(&broken, "no font").unwrap();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": font}}));
    let answers = [&broken, &font].map(|file| Picked::Paths(vec![file.clone()])).to_vec();
    t.app.host = Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::answering(answers))).build());
    choose_font_file(&mut t);
    assert!(behind(&t).is_empty() && said(&mut t).to_string().contains("Broken.ttf cannot be read"), "{}", said(&mut t));
    choose_font_file(&mut t);
    assert_eq!(behind(&t)[0]["from"]["file"], json!(font));
    assert!(row(&mut t, "Other.glyphcraft").is_positive());
    let _ = std::fs::remove_dir_all(dir);
}

/// Every pass asks for the files of all that stands behind.
#[test]
fn a_font_file_behind_is_read_once_until_the_window_comes_back() {
    let mut t = at_n();
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-layers-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |i: usize| dir.join(format!("{i}.glyphcraft")).to_string_lossy().into_owned();
    let mut kept = super::behind::Behind::default();
    // As many as can stand behind, none of them there.
    let files: Vec<Arc<str>> = (0..16).map(|i| path(i).into()).collect();
    assert!(files.iter().all(|file| kept.file(file).is_none()));
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": path(0)}}));
    assert!(kept.file(&files[0]).is_none(), "read again");
    kept.reread();
    assert!(kept.file(&files[0]).is_some());
    std::fs::rename(path(0), path(16)).unwrap();
    assert!(files[1..].iter().all(|file| kept.file(file).is_none()) && kept.file(&files[0]).is_some(), "each keeps its place");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_font_file_behind_is_read_anew_once_it_changed_on_disk() {
    let mut t = at_n();
    let path = std::env::temp_dir().join(format!("glyphcraft-ui-layers-changed-{}.glyphcraft", std::process::id()));
    let file: Arc<str> = path.to_string_lossy().into_owned().into();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": path}}));
    let mut kept = super::behind::Behind::default();
    let read = |kept: &mut super::behind::Behind, t: &TestApp| {
        kept.look(t.app.session.files_seen());
        kept.file(&file).unwrap()
    };
    let first = read(&mut kept, &t);
    assert!(Arc::ptr_eq(&first, &read(&mut kept, &t)));
    t.app
        .session
        .edit("another family", |font| {
            font.family_name = "Another family name".into();
            Ok(())
        })
        .unwrap();
    t.ok("engine.execute", json!({"command": "file.save", "params": {}}));
    t.app.session.look_again();
    assert_eq!(read(&mut kept, &t).family_name, "Another family name");
    let _ = std::fs::remove_file(path);
}

/// A PNG file as the picture of n.
fn picture_in_n(t: &mut TestApp, name: &str) -> PathBuf {
    let file = std::env::temp_dir().join(format!("glyphcraft-ui-layers-{name}-{}.png", std::process::id()));
    let pixels = [0x30u8, 0x60, 0x90, 0xff].repeat(100 * 50);
    std::fs::write(&file, imagery::to_png(&Rgba8 { width: 100, height: 50, pixels }).unwrap()).unwrap();
    t.ok("engine.execute", json!({"command": "glyph.addImage", "params": {"files": [file], "glyphs": ["n"]}}));
    t.frames(4);
    file
}

#[test]
fn a_style_behind_gets_its_look_in_properties_without_a_step_of_the_font() {
    let mut t = at(LIGHT);
    let dir = filed(&mut t, "look");
    put_style_behind(&mut t, "Bold");
    choose(&mut t, "Bold");
    let done = steps(&t);
    set(&mut t, "Offset", "30");
    tap(&mut t, "Align right sides");
    tap(&mut t, "Fill");
    tap(&mut t, "Red");
    set(&mut t, "Opacity", "40");
    let all = behind(&t);
    let bold = all.iter().find(|e| e["from"]["style"] == "Bold").unwrap();
    let look = ["offset", "edge", "fill", "tint", "opacity"].map(|name| bold[name].clone());
    assert_eq!(look, [json!(30.0), json!("right"), json!(true), json!(3), json!(40.0)]);
    assert_eq!(steps(&t), done);
    let _ = std::fs::remove_dir_all(dir);
}

/// Properties stays with the style that is selected when one before it in the list goes.
#[test]
fn a_selected_style_behind_stays_selected_when_one_before_it_goes() {
    let mut t = at(LIGHT);
    let dir = filed(&mut t, "before");
    put_style_behind(&mut t, "Medium");
    switch_style(&mut t, "Bold");
    choose(&mut t, "Bold");
    switch_style(&mut t, "Medium");
    set(&mut t, "Offset", "30");
    let all = behind(&t);
    assert_eq!(all.len(), 1, "a second press takes it away: {all:?}");
    assert_eq!((&all[0]["from"]["style"], &all[0]["offset"]), (&json!("Bold"), &json!(30.0)));
    let _ = std::fs::remove_dir_all(dir);
}

/// What one puts behind in a font shows in no other one, also for a glyph of the same name, and is there again with its font.
#[test]
fn what_stands_behind_stays_with_its_font() {
    let mut t = at(LIGHT);
    let dir = filed(&mut t, "fonts");
    let other = dir.join("Other.glyphcraft");
    std::fs::copy(dir.join("Own.glyphcraft"), &other).unwrap();
    put_style_behind(&mut t, "Bold");
    let listed = |t: &mut TestApp| elements(t).iter().any(|e| e["label"] == "Background" && place(e).left() > 1100.0);
    let n = || json!({"place": "edit", "glyph": "n", "weight": LIGHT});
    assert!(listed(&mut t) && behind(&t).len() == 1);

    t.ok("engine.execute", json!({"command": "file.open", "params": {"path": other}}));
    go(&mut t, n());
    t.frames(4);
    assert!(!listed(&mut t) && behind(&t).is_empty());

    t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 0}}));
    go(&mut t, n());
    t.frames(4);
    assert!(listed(&mut t) && behind(&t)[0]["from"]["style"] == "Bold");
    let _ = std::fs::remove_dir_all(dir);
}

/// The picture in the row `name` of the panel, whose shape has the color `color`.
fn thumb(t: &mut TestApp, name: &str, color: Color32) -> Option<Rect> {
    let line = row(t, name);
    painted_in(t, color).into_iter().find(|at| line.contains_rect(*at))
}

/// A glyph of a font with 2000 units to the em, drawn as high in units as that of this font with 1000, is half as high.
#[test]
fn the_picture_of_a_glyph_of_another_font_is_scaled_to_the_em() {
    let mut t = at(LIGHT);
    let em = |t: &mut TestApp, units: u16| {
        let set = |font: &mut glyphcraft_model::Font| {
            font.units_per_em = units;
            Ok(())
        };
        t.app.session.edit("em", set).unwrap();
    };
    let own = t.app.session.font().unwrap().units_per_em;
    em(&mut t, own * 2);
    let dir = filed(&mut t, "em");
    let font = dir.join("Other.glyphcraft");
    std::fs::copy(dir.join("Own.glyphcraft"), &font).unwrap();
    em(&mut t, own);
    t.frames(4);
    t.app.host = Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::answering(vec![Picked::Paths(vec![font])]))).build());
    choose_font_file(&mut t);
    let high = thumb(&mut t, "n", LOOK.ink).expect("the glyph").height();
    let behind = thumb(&mut t, "Other.glyphcraft", LOOK.side).expect("the glyph of the file").height();
    assert!((0.35..0.65).contains(&(behind / high)), "{behind} beside {high}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_row_of_the_outline_in_the_background_has_its_picture() {
    let mut t = at(LIGHT);
    t.ok("engine.execute", json!({"command": "path.assignBackground", "params": {"glyphs": ["n"]}}));
    t.frames(4);
    let glyph = thumb(&mut t, "n", LOOK.ink).expect("the glyph");
    let outline = thumb(&mut t, "Outline", LOOK.ink).expect("its outline in the background");
    assert!((outline.height() - glyph.height()).abs() < 1.0, "{outline} beside {glyph}");
}

/// The names of the rows of Layers that are pale.
fn pale_rows(t: &mut TestApp) -> Vec<String> {
    let color = LOOK.text.gamma_multiply(crate::places::tokens::part::HIDDEN);
    let name = |s: egui::Shape| match s {
        egui::Shape::Text(text) if text.fallback_color == color && text.pos.x > 1100.0 => Some(text.galley.text().to_string()),
        _ => None,
    };
    paint(t).into_iter().filter_map(name).collect()
}

/// Every row under one whose eye is off is as hidden as that one, and the eye of a row brings back what it stands in.
#[test]
fn rows_under_a_hidden_one_look_hidden() {
    const ROWS: [&str; 4] = ["Stems", "Layer 1", "Bold", "Picture"];
    let mut t = at(LIGHT);
    let file = picture_in_n(&mut t, "under");
    put_style_behind(&mut t, "Bold");
    press(&mut t, "New Layer");
    t.frames(6);
    choose(&mut t, "Layer 1");
    press(&mut t, "New Group");
    rename(&mut t, "Stems");
    choose(&mut t, "n");
    let hidden = |t: &mut TestApp| {
        let (pale, all) = (pale_rows(t), elements(t));
        let mut shut = |name: &str| {
            let line = row(t, name).y_range();
            all.iter().any(|e| e["label"] == "Show Layer" && line.contains(place(e).center().y))
        };
        ROWS.map(|name| (pale.iter().any(|p| p == name), shut(name)))
    };
    assert_eq!(hidden(&mut t), [(false, false); 4]);
    sign(&mut t, "Background", "Hide Layer");
    assert_eq!(hidden(&mut t), [(true, true); 4], "{ROWS:?}");
    sign(&mut t, "Picture", "Show Layer");
    assert_eq!(hidden(&mut t), [(false, false); 4], "{ROWS:?}");
    assert_eq!(t.app.tools.view.images.placed.len(), 1, "what the eye shows is on the canvas");

    // A path of a version that does not show has no eye, and is pale with its version.
    t.ok("engine.execute", json!({"command": "layers.addBackupLayer", "params": {"glyphs": ["n"], "name": "old"}}));
    t.frames(4);
    let line = row(&mut t, "old").y_range();
    let fold = elements(&mut t).into_iter().filter(|e| e["label"] == "old" && line.contains(place(e).center().y));
    let fold = fold.min_by(|a, b| place(a).width().total_cmp(&place(b).width())).unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": fold}));
    t.frames(6);
    let pale = pale_rows(&mut t);
    assert_eq!(["old", "Path 1"].map(|name| pale.iter().filter(|p| *p == name).count()), [1, 1], "{pale:?}");
    let _ = std::fs::remove_file(file);
}

#[test]
fn a_full_color_layer_gets_a_stroke_and_stays_filled() {
    let mut t = at(LIGHT);
    pick(&mut t, "Add Full-Color Layer");
    tap(&mut t, "Full color");
    // The section is folded at first.
    tap(&mut t, "Stroke");
    let done = steps(&t);
    set(&mut t, "Thickness", "20");
    let width = |a: &ShapeAttrs| if let Some(Dimension::Number(width)) = a.stroke_width { width } else { 0.0 };
    let all = painted(&t);
    assert_eq!((all.iter().map(width).collect::<Vec<_>>(), steps(&t)), (vec![20.0; 2], done + 1));
    assert!(all.iter().all(|a| a.fill_color.is_some_and(|c| alpha(&c) > 0.0) && a.stroke_color.is_some()), "{all:?}");
    let from = place(&control(&mut t, "Thickness", true)).center();
    drag(&mut t, PointerButton::Primary, from, from + vec2(30.0, 0.0));
    let all: Vec<f64> = painted(&t).iter().map(width).collect();
    assert!(all.len() == 2 && all[0] > 20.0 && all[0] == all[1], "{all:?}");
    assert_eq!(steps(&t), done + 2, "a drag is one step");
    chord(&mut t, "z");
    assert!(painted(&t).iter().all(|a| width(a) == 20.0));
}

#[test]
fn an_svg_file_is_fitted_to_the_letters_and_has_its_place_and_size_in_properties() {
    let mut t = at(LIGHT);
    let file = std::env::temp_dir().join(format!("glyphcraft-ui-layers-{}.svg", std::process::id()));
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 20"><rect width="10" height="20" fill="#f00"/></svg>"##;
    std::fs::write(&file, svg).unwrap();
    let answers = vec![Picked::Paths(vec![file.clone()])];
    t.app.host = Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::answering(answers))).build());
    pick(&mut t, "Add SVG Layer\u{2026}");
    t.frames(4);
    // The scale across and up, and the lower left corner, in each master.
    let placed = |t: &TestApp| -> Vec<[f64; 4]> {
        let svg = layers(t).into_iter().filter(|l| kind(l) == Some(ColorLayerKind::Svg));
        let by = |l: Layer| l.info.image.as_ref().unwrap().transform.affine().as_coeffs();
        svg.map(by).map(|by| [by[0], by[3], by[4], by[5]].map(|v| (v * 1000.0).round() / 1000.0)).collect()
    };
    let font = t.app.session.font().unwrap();
    let fitted = |m: usize| (font.metric_pos(&font.masters[m], "ascender", 800.0) / 20.0 * 1000.0).round() / 1000.0;
    assert_eq!(placed(&t), [0, 1].map(|m| [fitted(m), fitted(m), 0.0, 0.0]));
    tap(&mut t, "SVG");
    let done = steps(&t);
    set(&mut t, "Vertical position", "-50");
    set(&mut t, "Height", "400");
    assert_eq!((placed(&t), steps(&t)), (vec![[20.0, 20.0, 0.0, -50.0]; 2], done + 2));
    let from = place(&control(&mut t, "Width", true)).center();
    drag(&mut t, PointerButton::Primary, from, from + vec2(40.0, 0.0));
    let now = placed(&t);
    assert!(now.len() == 2 && now[0] == now[1] && now[0][0] > 20.0 && now[0][0] == now[0][1], "in proportion: {now:?}");
    assert_eq!(steps(&t), done + 3, "a drag is one step");
    let _ = std::fs::remove_file(file);
}

#[test]
fn the_row_of_the_colors_adds_what_a_master_lacks() {
    let mut t = at(LIGHT);
    let master = t.app.session.font().unwrap().masters[0].id.clone();
    let params = json!({"glyph": "n", "layer": master, "index": "*", "add": true});
    t.ok("engine.execute", json!({"command": "layer.convertToColorPalette", "params": params}));
    t.frames(4);
    let colors = |t: &TestApp| layers(t).iter().filter(|l| kind(l).is_some()).count();
    assert_eq!(colors(&t), 1);
    // The sign shows on the row that is selected.
    choose(&mut t, "Color");
    sign(&mut t, "Color", "Add Missing Color Layers");
    assert_eq!(colors(&t), 2);
}

/// The panel's menu is about the layer the canvas shows, and only the drawing of a master replaces that of another one.
#[test]
fn the_menu_of_the_panel_leaves_drawings_that_do_not_show_alone() {
    let mut t = at(LIGHT);
    let drawings = |t: &TestApp| -> Vec<Vec<Shape>> {
        let ids = crate::places::testing::masters(&t.app.session);
        ids.iter().map(|id| layers(t).into_iter().find(|l| l.id == *id).unwrap().shapes).collect()
    };
    press(&mut t, "New Layer");
    t.frames(6);
    let before = drawings(&t);
    pick(&mut t, "Copy to Other Masters");
    assert_eq!(drawings(&t), before, "a layer to draw on goes to no other master");
    pick(&mut t, "Swap with Background");
    assert_eq!(drawings(&t), before, "the drawing is not on the canvas");
}

/// A path that is dragged to Background is copied in the master one sees, so it is taken away only there.
#[test]
fn a_path_moved_to_the_background_stays_in_the_other_masters() {
    let t = at(LIGHT);
    let glyph = t.app.session.font().unwrap().glyph("n").unwrap().clone();
    let steps = super::act::across(&glyph, &glyph.layers[0].id, false, &[0]);
    assert_eq!(steps[1]["command"], "edit.delete");
    assert_eq!(steps[1]["params"]["matchLayers"], false, "Edit All Masters leaves this step as it is");
}

/// Opens or closes the row `name`, which has its name on its fold too.
fn unfold(t: &mut TestApp, name: &str) {
    let line = row(t, name).y_range();
    let named = elements(t).into_iter().filter(|e| e["label"] == name && line.contains(place(e).center().y));
    let fold = named.min_by(|a, b| place(a).width().total_cmp(&place(b).width())).unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": fold}));
    t.frames(6);
}

/// n in Light with two paths, and the closed version `old`, of both weights, with the first of them.
fn with_a_version() -> TestApp {
    let mut t = at(LIGHT);
    let [master, bold] = [0, 1].map(|i| layers(&t)[i].id.clone());
    for weight in [&master, &bold] {
        let params = json!({"glyphs": ["n"], "master": weight, "name": "old"});
        t.ok("engine.execute", json!({"command": "layers.addBackupLayer", "params": params}));
    }
    let params = json!({"glyph": "n", "layer": master, "x": 0, "y": 600, "width": 50, "height": 50});
    t.ok("engine.execute", json!({"command": "path.addRectangle", "params": params}));
    t.frames(4);
    t
}

/// The version of the Light drawing.
fn version(t: &TestApp) -> Layer {
    let all = layers(t);
    let master = all[0].id.clone();
    all.into_iter().find(|l| is_version(l) && l.master == master).unwrap()
}

/// How many paths the Light drawing and its version have.
fn paths(t: &TestApp) -> (usize, usize) {
    (layers(t)[0].shapes.len(), version(t).shapes.len())
}

fn drop_at(t: &mut TestApp, from: Pos2, to: Pos2) {
    drag(t, PointerButton::Primary, from, to);
    t.frames(4);
}

fn alt_drop(t: &mut TestApp, from: Pos2, to: Pos2) {
    t.frames.hold(Modifiers::ALT);
    drop_at(t, from, to);
    t.frames.hold(Modifiers::NONE);
    // The next press is no double click.
    t.frames(30);
}

#[test]
fn a_path_dragged_to_another_version_moves_there() {
    let mut t = with_a_version();
    unfold(&mut t, "old");
    let new = layers(&t)[0].shapes[1].clone();
    let done = steps(&t);
    // Onto the upper part of the version's path: before it.
    let from = row(&mut t, "Path 2").center();
    let onto = lines(&mut t, "Path 1")[1];
    drop_at(&mut t, from, onto.center() - vec2(0.0, onto.height() * 0.3));
    assert_eq!((paths(&t), steps(&t)), ((1, 2), done + 1));
    assert_eq!(version(&t).shapes[0], new);
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!(paths(&t), (2, 1));
    // Onto the version's own row: at its end.
    let (from, onto) = (row(&mut t, "Path 2").center(), row(&mut t, "old").center());
    drop_at(&mut t, from, onto);
    assert_eq!((paths(&t), steps(&t)), ((1, 2), done + 1));
    assert_eq!(version(&t).shapes[1], new);
}

#[test]
fn a_path_dragged_to_a_layer_to_draw_on_moves_there() {
    let mut t = with_a_version();
    press(&mut t, "New Layer");
    t.frames(6);
    let drawn = |t: &TestApp| layers(t).into_iter().find(is_drawing_layer).unwrap().shapes;
    let new = layers(&t)[0].shapes[1].clone();
    let done = steps(&t);
    let (from, onto) = (row(&mut t, "Path 2").center(), row(&mut t, "Layer 1").center());
    drop_at(&mut t, from, onto);
    assert_eq!((layers(&t)[0].shapes.len(), drawn(&t), steps(&t)), (1, vec![new], done + 1));
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!((layers(&t)[0].shapes.len(), drawn(&t).len()), (2, 0));
}

#[test]
fn ctrl_and_shift_on_path_rows_select_on_the_canvas() {
    let mut t = with_a_version();
    let picked = |t: &TestApp| {
        let mut shapes: Vec<usize> = t.app.view.selected().selection.shapes.iter().copied().collect();
        shapes.sort_unstable();
        shapes
    };
    let with = |t: &mut TestApp, keys: Modifiers, name: &str| {
        let at = row(t, name).center();
        t.frames.hold(keys);
        drop_at(t, at, at);
        t.frames.hold(Modifiers::NONE);
        t.frames(30);
    };
    choose(&mut t, "Path 1");
    with(&mut t, Modifiers::SHIFT, "Path 2");
    assert_eq!(picked(&t), [0, 1]);
    with(&mut t, Modifiers::COMMAND, "Path 1");
    assert_eq!(picked(&t), [1]);
    with(&mut t, Modifiers::COMMAND, "Path 1");
    assert_eq!(picked(&t), [0, 1]);
    // The key takes all that is lit.
    key(&mut t, "Delete", json!({}));
    t.frames(6);
    assert_eq!(layers(&t)[0].shapes.len(), 0);
    chord(&mut t, "z");
    t.frames(30);
    // No row stays lit once the canvas selects something else.
    choose(&mut t, "Path 1");
    with(&mut t, Modifiers::COMMAND, "Path 2");
    t.app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Shape(0)]));
    t.frames(4);
    tap(&mut t, "Delete Layer");
    assert_eq!(layers(&t)[0].shapes.len(), 1);
    // Nor does the row of a version: the trash can takes the path that is selected in it.
    choose(&mut t, "old");
    t.app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Shape(0)]));
    t.frames(4);
    tap(&mut t, "Delete Layer");
    assert_eq!(paths(&t), (1, 0));
}

#[test]
fn the_first_press_on_a_path_of_another_drawing_selects_it() {
    let mut t = with_a_version();
    unfold(&mut t, "old");
    let at = lines(&mut t, "Path 1")[1].center();
    t.ok("ui.click", json!({"x": at.x, "y": at.y}));
    t.frames(6);
    assert!(t.app.view.selected().selection.shapes.contains(&0));
    // So the trash can takes the path, not the version.
    tap(&mut t, "Delete Layer");
    assert_eq!(paths(&t), (2, 0));
}

#[test]
fn with_alt_a_drag_copies() {
    let mut t = with_a_version();
    let done = steps(&t);
    let (from, onto) = (row(&mut t, "Path 2").center(), row(&mut t, "old").center());
    alt_drop(&mut t, from, onto);
    assert_eq!((paths(&t), steps(&t)), ((2, 2), done + 1));
    // A version onto the lower part of the drawing's row: a second one, in every weight.
    let versions = |t: &TestApp| layers(t).iter().filter(|l| is_version(l)).count();
    assert_eq!(versions(&t), 2);
    let (from, drawing) = (row(&mut t, "old").center(), row(&mut t, "n"));
    alt_drop(&mut t, from, drawing.center() + vec2(0.0, drawing.height() * 0.3));
    assert_eq!((versions(&t), steps(&t)), (4, done + 2));
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!(versions(&t), 2);
}

#[test]
fn alt_on_an_eye_shows_that_row_alone_and_again_brings_the_others_back() {
    let mut t = at(LIGHT);
    for _ in 0..2 {
        press(&mut t, "New Layer");
        t.frames(6);
    }
    let shut = |t: &mut TestApp| {
        ["Layer 1", "Layer 2"].map(|name| {
            let line = row(t, name).y_range();
            elements(t).iter().any(|e| e["label"] == "Show Layer" && line.contains(place(e).center().y))
        })
    };
    let alt = |t: &mut TestApp, name: &str, sign: &str| {
        let line = row(t, name).y_range();
        let at = elements(t).iter().find(|e| e["label"] == sign && line.contains(place(e).center().y)).map(|e| place(e).center()).unwrap();
        alt_drop(t, at, at);
    };
    sign(&mut t, "Layer 2", "Hide Layer");
    assert_eq!(shut(&mut t), [false, true]);
    let done = steps(&t);
    alt(&mut t, "Layer 2", "Show Layer");
    assert_eq!(shut(&mut t), [true, false]);
    alt(&mut t, "Layer 2", "Hide Layer");
    assert_eq!((shut(&mut t), steps(&t)), ([false, true], done), "what was on before, and nothing of the font");
}

#[test]
fn a_closed_row_opens_under_a_drag_that_stays_over_it() {
    let mut t = with_a_version();
    let (from, over) = (row(&mut t, "Path 2").center(), row(&mut t, "old").center());
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(from)]);
    t.frame_with(vec![button(from, true)]);
    t.frame_with(vec![Event::PointerMoved(over)]);
    t.frames(12);
    assert_eq!(lines(&mut t, "Path 1").len(), 1, "not at once");
    t.frames(40);
    assert_eq!(lines(&mut t, "Path 1").len(), 2);
    // What one was after is there to drop on.
    let onto = lines(&mut t, "Path 1")[1].center();
    t.frame_with(vec![Event::PointerMoved(onto)]);
    t.frame_with(vec![button(onto, false)]);
    t.frames(4);
    assert_eq!(paths(&t), (1, 2));
}

#[test]
fn the_drawing_of_a_color_glyph_says_that_it_is_the_fallback() {
    let mut t = at(LIGHT);
    let said = |t: &mut TestApp| paint(t).iter().any(|s| matches!(s, egui::Shape::Text(text) if text.galley.text() == "Fallback"));
    assert!(!said(&mut t));
    let master = layers(&t)[0].id.clone();
    let params = json!({"glyph": "n", "layer": master, "index": "*", "add": true});
    t.ok("engine.execute", json!({"command": "layer.convertToColorPalette", "params": params}));
    t.frames(4);
    assert!(said(&mut t));
}

#[test]
fn every_kind_of_layer_has_a_row_and_a_press_on_it_opens_that_drawing() {
    // Its name, how many rows it has, its attributes.
    type Kind = (&'static str, usize, fn(&mut LayerAttrs));
    fn between(a: &mut LayerAttrs) {
        a.coordinates = PerAxis::as_read(vec![Some(300.0)]);
    }
    let kinds: [Kind; 10] = [
        ("version", 1, |_| {}),
        ("in between", 1, between),
        ("range", 1, |a| a.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }])),
        ("palette", 1, |a| a.color_palette = Some(PaletteEntry::Index(0))),
        ("full color", 1, |a| a.full_color = true),
        ("svg", 1, |a| a.svg = true),
        ("bitmap", 1, |a| a.sbix_size = Some(128)),
        ("smart end", 1, |a| a.smart_poles = vec![SmartPole { property: "Width".into(), top: true }]),
        ("color smart end", 1, |a| {
            a.full_color = true;
            a.smart_poles = vec![SmartPole { property: "Width".into(), top: false }];
        }),
        // Its colors in the one row, its place in the other.
        ("color in between", 2, |a| {
            a.color_palette = Some(PaletteEntry::Index(1));
            between(a);
        }),
    ];
    let mut t = at(LIGHT);
    // And one to draw on, which is no matter of attributes.
    press(&mut t, "New Layer");
    t.frames(6);
    t.app
        .session
        .edit("every kind of layer", |font| {
            let mut g = font.glyph_mut("n")?;
            let own = g.layers.first().cloned().unwrap();
            for (name, _, set) in kinds {
                let mut layer = own.clone();
                layer.id = name.into();
                layer.info.name = Some(name.into());
                set(&mut layer.info.attrs);
                g.layers.push(layer);
            }
            Ok(())
        })
        .unwrap();
    t.frames(8);
    assert!(paint(&mut t).iter().any(|s| matches!(s, egui::Shape::Text(text) if text.galley.text() == "Width max")));

    let drawing = row(&mut t, "n");
    let mut opened = Vec::new();
    for i in 0.. {
        // Back to the drawing, so that a row that opens nothing counts for no layer.
        choose(&mut t, "n");
        t.frames(30);
        let signs = elements(&mut t)
            .into_iter()
            .filter(|e| ["Hide Layer", "Show Layer", "Lock Layer", "Unlock Layer"].iter().any(|sign| e["label"] == *sign));
        let mut lines: Vec<f32> = signs.map(|e| place(&e).center()).filter(|at| drawing.x_range().contains(at.x)).map(|at| at.y).collect();
        lines.sort_by(f32::total_cmp);
        lines.dedup_by(|a, b| (*a - *b).abs() < 2.0);
        let Some(y) = lines.get(i) else { break };
        t.ok("ui.click", json!({"x": drawing.center().x, "y": y}));
        t.frames(6);
        let font = t.app.session.font().unwrap();
        let shown = crate::shell::masters::shown_layer(font, t.app.view.tab(), font.glyph("n").unwrap());
        opened.push(shown.unwrap().id.clone());
    }
    let master = layers(&t)[0].id.clone();
    for layer in layers(&t).iter().filter(|l| l.master == master && !l.is_master_layer()) {
        let rows = kinds.iter().find(|(name, ..)| *name == layer.id).map_or(1, |(_, rows, _)| *rows);
        assert_eq!(opened.iter().filter(|id| **id == layer.id).count(), rows, "{}: {opened:?}", layer.id);
    }
}
