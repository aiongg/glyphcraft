//! The panel Layers, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;

use craft::host::{Host, Picked, ScriptedFiles};
use egui::{PointerButton, Rect, pos2, vec2};
use glyphcraft_engine::cmd::is_drawing_layer;
use glyphcraft_engine::color::layers::{ColorLayerKind, kind};
use glyphcraft_model::{Color, GradientKind, Layer, Shape, ShapeAttrs};
use serde_json::{Value, json};

use super::special::version_name;
use super::{Layers, is_version, name_of};
use crate::app::APP;
use crate::places::testing::{chord, drag, found, go, key, press, started, steps, two_axes};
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
    layers(t).iter().filter_map(|l| l.info.attrs.axis_rules.first()).map(|r| (r.min, r.max)).collect()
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

/// Types a number into a field of Properties.
fn set(t: &mut TestApp, name: &str, text: &str) {
    let id = control(t, name, true)["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(6);
}

/// Picks `what` in the menu of the panel Layers, behind the three dots at its head.
fn pick(t: &mut TestApp, what: &str) {
    let list = |t: &mut TestApp| t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().unwrap().clone();
    let dots: Vec<Value> = list(t).into_iter().filter(|e| e["label"] == "Panel Menu").map(|e| e["id"].clone()).collect();
    for id in dots {
        t.ok("ui.click", json!({"element": id}));
        t.frames(4);
        if let Some(row) = list(t).iter().find(|e| e["label"] == what && e["role"].as_str().is_some_and(|r| r.starts_with("menuItem"))) {
            t.ok("ui.click", json!({"element": row["id"]}));
            t.frames(8);
            return;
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

#[test]
fn what_stands_behind_is_read_back_only_as_far_as_it_makes_sense() {
    let mut layers = Layers::default();
    layers.restore(&json!({"behind": [{"letter": "o"}, {"from": {"file": 3}}, {"from": {"style": "Bold"}, "edge": "up"}]}));
    let kept = json!({"behind": [{"from": {"style": "Bold"}, "letter": null, "on": true, "tint": 0, "edge": "left", "offset": 0.0, "fill": false, "opacity": 60.0, "group": null}]});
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
    let mut t = at_n();
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "n", "component": "o"}}));
    t.frames(4);
    let named = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "n").count()
    };
    let before = named(&mut t);
    press(&mut t, "Show Glyphs Using o");
    t.frames(4);
    assert!(named(&mut t) > before, "n is listed under the tree");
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
    let side = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap() as f32;
    let field = control(&mut t, "From: Weight", true);
    let from = Rect::from_min_max(pos2(side(&field, 0), side(&field, 1)), pos2(side(&field, 2), side(&field, 3))).center();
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
    let place = |t: &TestApp| layers(t).iter().find_map(|l| l.info.attrs.coordinates.first().copied().flatten());
    assert_eq!(place(&t), Some(500.0));
    set(&mut t, "Place: Weight", "400");
    assert_eq!(place(&t), Some(400.0));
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
    let rules: Vec<_> = layers(&t).iter().map(|l| l.info.attrs.axis_rules.clone()).filter(|rules| !rules.is_empty()).collect();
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
