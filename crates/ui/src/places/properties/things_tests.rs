//! Components, anchors, guides, hints and the values of a master, changed in Properties the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::kurbo::Point;
use egui::{PointerButton, vec2};
use glyphcraft_engine::components::expressions::anchor_expressions;
use glyphcraft_model::{Alignment, Component, Layer, Shape, metric};
use glyphcraft_tools::selection::{GuideRef, GuideScope};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use crate::canvas::camera::Camera;
use crate::places::testing::{drag, found, go, key, masters, parts, press, reveal, started, started_with, steps, two_axes};
use crate::testing::TestApp;

/// Edit at `glyph`, in a window high enough for the whole of Properties.
fn edit(glyph: &str) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": glyph}));
    t.frames.screen(vec2(1440.0, 2400.0));
    t.frames(6);
    t
}

fn run(t: &mut TestApp, id: &str, params: Value) {
    t.ok("engine.execute", json!({"command": id, "params": params}));
    t.frames(4);
}

/// Runs a command on n in both masters.
fn both(t: &mut TestApp, id: &str, params: &Value) {
    for master in masters(&t.app.session) {
        let mut params = params.clone();
        params["glyph"] = json!("n");
        params["layer"] = json!(master);
        run(t, id, params);
    }
}

fn layer<'t>(t: &'t TestApp, glyph: &str, master: usize) -> &'t Layer {
    let font = t.app.session.font().unwrap();
    font.glyph(glyph).unwrap().layer(&font.masters[master].id).unwrap()
}

fn hold(t: &mut TestApp, items: impl IntoIterator<Item = Item>) {
    t.app.select(Selection::from_items(items));
    t.frames(4);
}

/// The highest control named `name` in the panels at the right, scrolled to where it shows; `role` asks for one kind.
fn control(t: &mut TestApp, name: &str, role: Option<&str>) -> Value {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let at = |e: &Value, side: usize| e["rect"][side].as_f64().unwrap_or(f64::MIN);
    let kind = |e: &Value| match role {
        Some(role) => e["role"] == role,
        None => !["spinButton", "slider", "label", "textInput"].iter().any(|role| e["role"] == *role),
    };
    let fits = |e: &&Value| e["label"] == name && at(e, 0) > 1100.0 && kind(e);
    let found = all["elements"].as_array().unwrap().iter().filter(fits).min_by(|a, b| at(a, 1).total_cmp(&at(b, 1)));
    let id = found.unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone();
    reveal(t, &id);
    id
}

fn tap(t: &mut TestApp, name: &str) {
    let id = control(t, name, None);
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
}

fn type_in(t: &mut TestApp, name: &str, role: &str, text: &str) {
    let id = control(t, name, Some(role));
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
    if role == "textInput" {
        t.ok("ui.key", json!({"key": "a", "cmd": true}));
    }
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(6);
}

fn enter(t: &mut TestApp, name: &str, text: &str) {
    type_in(t, name, "spinButton", text);
}

fn every_master(t: &mut TestApp, on: bool) {
    run(t, "edit.toggleMatchWhenEditing", json!({"on": on}));
}

fn component<'t>(t: &'t TestApp, glyph: &str, master: usize, shape: usize) -> &'t Component {
    let Shape::Component(c) = &layer(t, glyph, master).shapes[shape] else { panic!("no component") };
    c
}

/// Width and height of a component, in percent.
fn scales(t: &TestApp, master: usize) -> (f64, f64) {
    let k = component(t, "n", master, 1).affine().as_coeffs();
    ((k[0] * 100.0).round(), (k[3] * 100.0).round())
}

/// n with a component o in both masters, which is selected.
fn with_component() -> TestApp {
    let mut t = edit("n");
    run(&mut t, "glyph.addComponent", json!({"glyph": "n", "component": "o", "allMasters": true}));
    hold(&mut t, [Item::Shape(1)]);
    t
}

#[test]
fn a_component_keeps_its_proportions_until_the_chain_is_open() {
    let mut t = with_component();
    let before = steps(&t);
    enter(&mut t, "Horizontal scale", "50");
    assert_eq!((scales(&t, 0), scales(&t, 1), steps(&t)), ((50.0, 50.0), (100.0, 100.0), before + 1));
    tap(&mut t, "Keep proportions");
    enter(&mut t, "Vertical scale", "80");
    assert_eq!(scales(&t, 0), (50.0, 80.0));

    tap(&mut t, "Panel Menu");
    press(&mut t, "Reset Scale and Rotation");
    assert_eq!((scales(&t, 0), steps(&t)), ((100.0, 100.0), before + 3));

    let step = |t: &TestApp| t.app.session.active().unwrap().history.undo.last().unwrap().label.to_string();
    hold(&mut t, [Item::Shape(1)]);
    tap(&mut t, "Panel Menu");
    press(&mut t, "Lock Component");
    assert_eq!((component(&t, "n", 0, 1).info.locked, step(&t)), (true, "Lock Component".to_string()));
    hold(&mut t, [Item::Shape(1)]);
    assert!(t.app.view.selected().selection.is_empty(), "the canvas selects nothing that is locked");
    let layer = masters(&t.app.session).remove(0);
    run(&mut t, "component.unlock", json!({"glyph": "n", "layer": layer, "components": [1]}));
    assert_eq!((component(&t, "n", 0, 1).info.locked, step(&t)), (false, "Unlock Component".to_string()));

    every_master(&mut t, true);
    hold(&mut t, [Item::Shape(1)]);
    enter(&mut t, "Horizontal scale", "50");
    assert_eq!([scales(&t, 0).0, scales(&t, 1).0], [50.0, 50.0]);
}

/// The menu of the panel leads to the picker, whose This Glyph replaces the component in both masters of this glyph.
#[test]
fn the_menu_replaces_a_component_in_this_glyph() {
    let mut t = with_component();
    tap(&mut t, "Panel Menu");
    press(&mut t, "Replace Component\u{2026}");
    t.frames(4);
    assert_eq!(t.app.view.components.picker.as_ref().and_then(|p| p.from.as_deref()), Some("o"));
    run(&mut t, crate::dialogs::glyph_picker::COMMAND, json!({"select": "H"}));
    let before = steps(&t);
    press(&mut t, "This Glyph");
    t.frames(4);
    assert_eq!([0, 1].map(|master| component(&t, "n", master, 1).glyph.to_string()), ["H", "H"]);
    assert_eq!(steps(&t), before + 1);
}

/// A node is in another form with Edit All Masters on, and the shape that hangs on it can be replaced there as well.
#[test]
fn the_menu_of_a_node_replaces_its_shape_in_every_form() {
    let mut t = edit("n");
    hold(&mut t, [Item::Point(0, 0)]);
    tap(&mut t, "Add Corner Shape");
    tap(&mut t, "Slab serif");
    for every in [false, true] {
        every_master(&mut t, every);
        hold(&mut t, [Item::Point(0, 0)]);
        tap(&mut t, "Panel Menu");
        press(&mut t, "Replace Corner Shape\u{2026}");
        t.frames(4);
        let from = t.app.view.components.picker.as_ref().and_then(|p| p.from.clone());
        assert_eq!(from.as_deref(), Some("_corner.slabSerif"), "{every}");
        run(&mut t, crate::dialogs::glyph_picker::COMMAND, json!({"open": false}));
        t.frames(4);
    }
}

/// The letter pair, n beside o in both masters, with its o held. `off` says where that o is placed by hand, in Regular and
/// in Bold, and Bold has an h besides unless it `matches`; `every` is Edit All Masters.
fn pair_held(matches: bool, off: [bool; 2], every: bool) -> TestApp {
    let mut t = edit("n");
    run(&mut t, "glyph.newGlyph", json!({"name": "pair"}));
    for part in ["n", "o"] {
        run(&mut t, "glyph.addComponent", json!({"glyph": "pair", "component": part, "allMasters": true}));
    }
    let ids = masters(&t.app.session);
    if !matches {
        run(&mut t, "glyph.addComponent", json!({"glyph": "pair", "component": "h", "layer": ids[1]}));
    }
    for (master, off) in ids.iter().zip(off) {
        if off {
            run(&mut t, "component.disableAutomaticAlignment", json!({"glyph": "pair", "layer": master, "components": [1]}));
        }
    }
    go(&mut t, json!({"place": "edit", "glyph": "pair"}));
    t.frames(6);
    every_master(&mut t, every);
    hold(&mut t, [Item::Shape(1)]);
    t
}

fn by_hand(t: &TestApp) -> [bool; 2] {
    [0, 1].map(|master| component(t, "pair", master, 1).info.alignment == Alignment::Disabled)
}

/// Moving a component that alignment places frees it first. With Edit All Masters neither goes to a drawing that is left out
/// between the masters, by a drag or by an arrow key.
#[test]
fn moving_an_aligned_component_leaves_alone_a_drawing_that_is_left_out() {
    for by_key in [false, true] {
        let mut t = pair_held(true, [false; 2], true);
        run(&mut t, "glyph.setSourceActive", json!({"glyph": "pair", "source": "m02", "active": false}));
        let places = |t: &TestApp| [0, 1].map(|master| component(t, "pair", master, 1).affine().as_coeffs());
        let was = places(&t);
        if by_key {
            t.ok("ui.key", json!({"key": "ArrowRight"}));
            t.frames(4);
        } else {
            let top = t.app.models.canvas.glyph.as_ref().unwrap().ascender;
            // Inside the o, which stands behind the n of 480 units.
            let at = Camera::new(t.app.view.canvas, top).to_screen(Point::new(480.0 + 250.0, 250.0));
            drag(&mut t, PointerButton::Primary, at, at + vec2(40.0, 0.0));
        }
        let now = places(&t);
        assert!(now[0][4] > was[0][4], "by key {by_key}: {:?} to {:?}", was[0], now[0]);
        assert_eq!((now[1], by_hand(&t)), (was[1], [true, false]), "by key {by_key}");
    }
}

/// The switch reaches the held master, and with Edit All Masters the masters built as it is; one that is not is named.
/// Beside it stands where alignment is off while it is on elsewhere.
#[test]
fn automatic_alignment_is_a_switch_that_reaches_the_masters_it_is_to() {
    for (every, matches) in [(false, true), (true, true), (false, false), (true, false)] {
        for off in [[false, false], [true, false], [false, true], [true, true]] {
            let case = format!("every {every}, matches {matches}, off {off:?}");
            let mut t = pair_held(matches, off, every);
            for (master, name) in ["Regular", "Bold"].into_iter().enumerate() {
                let noted = off[master] && !off[1 - master];
                assert_eq!(found(&mut t, &format!("Off in {name}")).is_some(), noted, "{case}");
            }
            let reaches = every && matches;
            let before = steps(&t);
            tap(&mut t, "Automatic alignment");
            // Where it is off in a master the switch reaches, it is aligned there; else all it reaches are placed by hand.
            let now = !(off[0] || (reaches && off[1]));
            assert_eq!((by_hand(&t), steps(&t)), ([now, if reaches { now } else { off[1] }], before + 1), "{case}");
            let step = &t.app.session.active().unwrap().history.undo.last().unwrap().label;
            assert!(step.starts_with(if now { "Disable Automatic Alignment" } else { "Enable Automatic Alignment" }), "{case}: {step}");
            assert_eq!(t.app.status.starts_with("Not changed: Bold"), every && !matches, "{case}: {}", t.app.status);
        }
    }
}

/// Aligning again gives each master what is off there: a part aligned horizontally only stays so, and a locked one stays
/// off, in a master that is named.
#[test]
fn aligning_again_keeps_what_each_master_has() {
    let mut t = pair_held(true, [true, false], true);
    t.app
        .session
        .edit("horizontally only", |font| {
            let mut glyph = font.glyph_mut("pair")?;
            if let Some(Shape::Component(part)) = glyph.layers.get_mut(1).and_then(|layer| layer.shapes.get_mut(1)) {
                part.info.alignment = Alignment::Horizontal;
            }
            Ok(())
        })
        .unwrap();
    t.frames(4);
    tap(&mut t, "Automatic alignment");
    assert_eq!(by_hand(&t), [false, false]);
    assert_eq!(component(&t, "pair", 1, 1).info.alignment, Alignment::Horizontal);

    let mut t = pair_held(true, [true, true], true);
    let bold = masters(&t.app.session)[1].clone();
    run(&mut t, "component.lock", json!({"glyph": "pair", "layer": bold, "components": [1]}));
    hold(&mut t, [Item::Shape(1)]);
    tap(&mut t, "Automatic alignment");
    assert_eq!(by_hand(&t), [false, true]);
    assert!(t.app.status.starts_with("Not changed: Bold"), "{}", t.app.status);
}

/// A typed position moves the part by the same distance in the masters it reaches where it is placed by hand, and `reset`
/// in the head of Position aligns it again in those.
#[test]
fn a_typed_position_and_reset_reach_the_same_masters() {
    for (every, matches) in [(false, true), (true, true), (true, false)] {
        for bold_off in [false, true] {
            let case = format!("every {every}, matches {matches}, Bold off {bold_off}");
            let mut t = pair_held(matches, [true, bold_off], every);
            let x = |t: &TestApp| [0, 1].map(|master| component(t, "pair", master, 1).affine().as_coeffs()[4]);
            let was = x(&t);
            enter(&mut t, "Horizontal position", "37");
            let reaches = every && matches;
            let moved = if reaches && bold_off { 37.0 - was[0] } else { 0.0 };
            assert_eq!(x(&t), [37.0, was[1] + moved], "{case}");
            tap(&mut t, "Reset");
            assert_eq!(by_hand(&t), [false, bold_off && !reaches], "{case}");
        }
    }
}

/// The note names one or two masters, and counts more.
#[test]
fn the_note_beside_the_switch_names_two_masters_and_counts_more() {
    let mut t = started();
    t.app.session = two_axes();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.frames.screen(vec2(1440.0, 2400.0));
    t.frames(6);
    run(&mut t, "glyph.newGlyph", json!({"name": "pair"}));
    for part in ["n", "o"] {
        run(&mut t, "glyph.addComponent", json!({"glyph": "pair", "component": part, "allMasters": true}));
    }
    go(&mut t, json!({"place": "edit", "glyph": "pair"}));
    t.frames(6);
    hold(&mut t, [Item::Shape(1)]);
    let ids = masters(&t.app.session);
    let names: Vec<String> = t.app.session.font().unwrap().masters.iter().map(|m| m.name.clone()).collect();
    let off = |t: &mut TestApp, master: usize| {
        run(t, "component.disableAutomaticAlignment", json!({"glyph": "pair", "layer": ids[master], "components": [1]}));
    };
    off(&mut t, 1);
    off(&mut t, 2);
    assert!(found(&mut t, &format!("Off in {}, {}", names[1], names[2])).is_some());
    off(&mut t, 3);
    assert!(found(&mut t, "Off in 3 masters").is_some());
    off(&mut t, 0);
    assert!(found(&mut t, "Off in").is_none());
}

#[test]
fn a_component_leads_to_its_glyph_to_all_that_use_it_and_to_its_outline() {
    let mut t = with_component();
    tap(&mut t, "Decompose Component");
    assert!(layer(&t, "n", 0).shapes.iter().all(|shape| matches!(shape, Shape::Path(_))));

    let mut t = with_component();
    tap(&mut t, "Edit Base Glyph");
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["glyph"], json!("o"));

    let mut t = with_component();
    tap(&mut t, "Show Glyphs Using o");
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["place"], json!("glyphs"));
    assert!(found(&mut t, "Glyphs using o").is_some());
}

/// The anchor gets another name in every master, whatever Edit All Masters says; it stays selected.
#[test]
fn an_anchor_is_renamed_and_follows_a_formula_until_a_number_is_typed() {
    let names = |t: &TestApp| [0, 1].map(|master| layer(t, "n", master).anchors[0].name.clone());
    for every in [false, true] {
        let mut t = edit("n");
        both(&mut t, "anchor.add", &json!({"name": "top", "x": 200, "y": 500}));
        every_master(&mut t, every);
        hold(&mut t, [Item::Anchor("top".into())]);
        type_in(&mut t, "Anchor name", "textInput", "ogonek");
        assert_eq!(names(&t), ["ogonek", "ogonek"]);
        assert_eq!(t.app.view.selected().selection, Selection::from_items([Item::Anchor("ogonek".into())]));
    }

    let mut t = edit("n");
    both(&mut t, "anchor.add", &json!({"name": "top", "x": 200, "y": 500}));
    every_master(&mut t, false);
    hold(&mut t, [Item::Anchor("top".into())]);
    enter(&mut t, "Horizontal position", "= width/2");
    let anchor = layer(&t, "n", 0).anchors[0].clone();
    assert!(anchor_expressions(&anchor).is_some() && (anchor.x - layer(&t, "n", 0).width / 2.0).abs() <= 0.5, "{anchor:?}");
    let before = steps(&t);
    enter(&mut t, "Horizontal position", "120");
    let anchor = layer(&t, "n", 0).anchors[0].clone();
    assert_eq!((anchor.x, steps(&t)), (120.0, before + 1));
    assert!(anchor_expressions(&anchor).is_none_or(|e| e.x.is_none()), "a number ends the formula");
    assert_eq!(layer(&t, "n", 1).anchors[0].x, 200.0);
}

#[test]
fn a_name_another_anchor_has_is_refused_and_the_selection_stays() {
    let mut t = edit("n");
    both(&mut t, "anchor.add", &json!({"name": "top", "x": 200, "y": 500}));
    both(&mut t, "anchor.add", &json!({"name": "above", "x": 200, "y": 600}));
    hold(&mut t, [Item::Anchor("top".into())]);
    type_in(&mut t, "Anchor name", "textInput", "above");
    assert_eq!(t.app.view.selected().selection, Selection::from_items([Item::Anchor("top".into())]));
}

/// A field for text with usual names behind its chevron, set by an agent twice by the same id.
#[test]
fn an_agent_sets_the_name_of_an_anchor_again() {
    let mut t = edit("n");
    both(&mut t, "anchor.add", &json!({"name": "top", "x": 200, "y": 500}));
    hold(&mut t, [Item::Anchor("top".into())]);
    let id = control(&mut t, "Anchor name", Some("textInput"));
    for name in ["ogonek", "cedilla"] {
        t.ok("ui.set", json!({"element": id, "value": name}));
        t.frames(6);
        assert_eq!(layer(&t, "n", 0).anchors[0].name, name);
    }
}

/// The trash can and the key Delete take an anchor away in every master, whatever Edit All Masters says.
#[test]
fn an_anchor_is_deleted_from_properties_and_with_the_key() {
    let count = |t: &TestApp| [0, 1].map(|master| layer(t, "n", master).anchors.len());
    for every in [false, true] {
        let mut t = edit("n");
        both(&mut t, "anchor.add", &json!({"name": "top", "x": 200, "y": 500}));
        every_master(&mut t, every);
        hold(&mut t, [Item::Anchor("top".into())]);
        let before = steps(&t);
        tap(&mut t, "Delete Anchor");
        assert_eq!((count(&t), steps(&t)), ([0, 0], before + 1));
        assert!(t.app.view.selected().selection.is_empty());
    }
    let mut t = edit("n");
    both(&mut t, "anchor.add", &json!({"name": "top", "x": 200, "y": 500}));
    every_master(&mut t, false);
    hold(&mut t, [Item::Anchor("top".into())]);
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert_eq!(count(&t), [0, 0]);
}

/// A press on a mark shows that one at the anchor, a second press the usual one again.
#[test]
fn a_mark_is_chosen_to_show_at_the_anchor() {
    let mut t = edit("n");
    both(&mut t, "anchor.add", &json!({"name": "top", "x": 200, "y": 500}));
    let master = masters(&t.app.session)[0].clone();
    for name in ["gravecomb", "acutecomb"] {
        run(&mut t, "glyph.newGlyph", json!({"name": name}));
        run(&mut t, "path.addRectangle", json!({"glyph": name, "layer": master, "x": 150, "y": 520, "width": 100, "height": 80}));
        run(&mut t, "anchor.add", json!({"glyph": name, "layer": master, "name": "_top", "x": 200, "y": 520}));
    }
    hold(&mut t, [Item::Anchor("top".into())]);
    tap(&mut t, "acutecomb");
    assert_eq!(t.app.tools.cloud.chosen.as_deref(), Some("acutecomb"));
    assert_eq!(t.app.tools.view.cloud.parts.len(), 1);
    tap(&mut t, "acutecomb");
    assert_eq!(t.app.tools.cloud.chosen, None);
    tap(&mut t, "Show all marks");
    assert!(t.app.session.view_switches().mark_cloud);
}

#[test]
fn a_guide_is_moved_turned_named_and_shown_in_all_glyphs() {
    let mut t = edit("n");
    let master = masters(&t.app.session)[0].clone();
    run(&mut t, "guide.add", json!({"glyph": "n", "layer": master, "x": 0, "y": 200}));
    hold(&mut t, [Item::Guide(GuideRef { scope: GuideScope::Local, index: 0 })]);
    let before = steps(&t);
    enter(&mut t, "Vertical position", "426");
    tap(&mut t, "Rotate 90°");
    type_in(&mut t, "Name", "textInput", "middle");
    let guide = layer(&t, "n", 0).info.guides[0].clone();
    assert_eq!((guide.y, guide.angle.rem_euclid(180.0), guide.name.as_deref()), (426.0, 90.0, Some("middle")));
    assert_eq!(steps(&t), before + 3);
    tap(&mut t, "All glyphs");
    assert_eq!((layer(&t, "n", 0).info.guides.len(), t.app.session.font().unwrap().masters[0].guides.len()), (0, 1));
    hold(&mut t, [Item::Guide(GuideRef { scope: GuideScope::Global, index: 0 })]);
    tap(&mut t, "Delete Guide");
    assert!(t.app.session.font().unwrap().masters[0].guides.is_empty());
}

/// A stem hint takes a width, becomes a ghost hint and comes back.
#[test]
fn a_hint_takes_its_values_and_becomes_a_ghost() {
    let mut t = edit("n");
    let master = masters(&t.app.session)[0].clone();
    run(&mut t, "view.showHints", json!({"on": true}));
    run(&mut t, "hint.ps.addHorizontalHint", json!({"glyph": "n", "layer": master, "origin": 0, "size": 40}));
    hold(&mut t, [Item::Hint(0)]);
    let shown = |t: &TestApp| t.app.models.palette.info_box.ps_hint.clone().unwrap();
    enter(&mut t, "Stem", "62");
    assert_eq!((shown(&t).origin, shown(&t).size), (Some(0.0), Some(62.0)));
    tap(&mut t, "Ghost hint");
    assert_eq!(shown(&t).size, None);
    tap(&mut t, "Horizontal stem");
    assert!(shown(&t).size.is_some());
    tap(&mut t, "Delete Hint");
    assert!(layer(&t, "n", 0).info.hints.is_empty());
}

/// With nothing selected: a height and its overshoot are those of the master in use, and a drag is one step.
#[test]
fn the_values_of_the_master_in_use() {
    let mut t = edit("n");
    for _ in 0..2 {
        key(&mut t, "Escape", json!({}));
    }
    t.frames(4);
    let height = |t: &TestApp, master: usize| {
        let font = t.app.session.font().unwrap();
        let at = font.metrics.iter().position(|def| def.is_plain(metric::X_HEIGHT)).unwrap();
        let value = font.masters[master].metric_values.on(font.metrics[at].id).unwrap();
        (value.pos, value.over)
    };
    let (other, before) = (height(&t, 1), steps(&t));
    enter(&mut t, "x-height", "480");
    enter(&mut t, "x-height: overshoot", "12");
    assert_eq!((height(&t, 0), height(&t, 1), steps(&t)), ((480.0, 12.0), other, before + 2));
    let id = control(&mut t, "x-height", Some("spinButton"));
    let at = crate::control::shown_at(&t.app, &id).unwrap();
    drag(&mut t, egui::PointerButton::Primary, at, at + vec2(15.0, 0.0));
    assert!(height(&t, 0).0 > 480.0);
    assert_eq!(steps(&t), before + 3);
}

/// The menu of Properties stores what is selected under a name, selects it again and deletes it.
#[test]
fn a_selection_is_stored_recalled_and_deleted_in_the_menu() {
    let mut t = edit("n");
    let corners = Selection::from_items([Item::Point(0, 0), Item::Point(0, 2)]);
    hold(&mut t, [Item::Point(0, 0), Item::Point(0, 2)]);
    tap(&mut t, "Panel Menu");
    press(&mut t, "Store Selection");
    t.ok("ui.dialog.confirm", json!({}));
    t.frames(4);
    hold(&mut t, []);

    // The first row with the name selects, the last one deletes.
    let row = |t: &mut TestApp, last: bool| {
        tap(t, "Panel Menu");
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let mut rows = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Selection 1");
        let found = if last { rows.next_back() } else { rows.next() };
        let id = found.unwrap_or_else(|| panic!("no stored selection in {all}"))["id"].clone();
        t.ok("ui.click", json!({"element": id}));
        t.frames(4);
    };
    row(&mut t, false);
    assert_eq!(t.app.view.selected().selection.points, corners.points);
    let before = steps(&t);
    row(&mut t, true);
    let stored = t.app.session.query("edit.getStoredSelections", &json!({"glyph": "n"})).unwrap();
    assert_eq!((stored["selections"].as_array().map(Vec::len), steps(&t)), (Some(0), before + 1));
}

/// A picture that is selected on the canvas shows its place, which a number changes.
#[test]
fn a_picture_selected_on_the_canvas_has_its_form() {
    use glyphcraft_engine::imagery::{Rgba8, to_png};
    let file = std::env::temp_dir().join(format!("glyphcraft-properties-{}.png", std::process::id()));
    std::fs::write(&file, to_png(&Rgba8 { width: 20, height: 10, pixels: vec![0x80; 800] }).unwrap()).unwrap();
    let mut t = edit("n");
    let master = masters(&t.app.session)[0].clone();
    run(&mut t, "glyph.addImage", json!({"files": [file.to_string_lossy()], "glyphs": ["n"], "layer": master}));
    t.app.view.display.image = true;
    hold(&mut t, []);
    t.app.select_image(true);
    t.frames(4);
    enter(&mut t, "Horizontal position", "70");
    let at = t.app.session.query("image.getInfo", &json!({"glyph": "n", "layer": master})).unwrap()["image"]["x"].clone();
    let _ = std::fs::remove_file(&file);
    assert_eq!(at.as_f64(), Some(70.0));
}

/// Properties of a corner shape adds a smart property.
#[test]
fn a_corner_shape_gets_a_smart_property_from_properties() {
    let mut t = started_with(parts());
    go(&mut t, json!({"place": "edit", "glyph": "_corner.foot"}));
    t.frames.screen(vec2(1440.0, 2400.0));
    t.frames(6);
    tap(&mut t, "Add Smart Property");
    let font = t.app.session.font().unwrap();
    assert_eq!(font.glyph("_corner.foot").unwrap().info.parts.len(), 1, "{}", t.app.status);
}

/// Crop Picture puts a frame with knobs on the picture: Enter keeps it as one undo step, Escape leaves the picture as it was.
#[test]
fn crop_picture_keeps_the_frame_on_enter_and_drops_it_on_escape() {
    use glyphcraft_engine::imagery::{Rgba8, to_png};
    let file = std::env::temp_dir().join(format!("glyphcraft-crop-{}.png", std::process::id()));
    std::fs::write(&file, to_png(&Rgba8 { width: 400, height: 300, pixels: vec![0x80; 480_000] }).unwrap()).unwrap();
    let mut t = edit("n");
    let master = masters(&t.app.session)[0].clone();
    run(&mut t, "glyph.addImage", json!({"files": [file.to_string_lossy()], "glyphs": ["n"], "layer": master}));
    t.app.view.display.image = true;
    hold(&mut t, []);
    t.app.select_image(true);
    for _ in 0..200 {
        t.frames(1);
        if crate::canvas::images::current(&t.app).is_some_and(|(_, picture, _)| picture.size.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let crop = |t: &mut TestApp| t.app.session.query("image.getInfo", &json!({"glyph": "n", "layer": master})).unwrap()["image"]["crop"].clone();
    // The picture lies at the origin, one pixel to a unit: its top right knob is at (400, 300).
    let knob = |t: &mut TestApp, from: (f64, f64), to: (f64, f64)| {
        let camera = crate::canvas::tools::apply::camera(&t.app);
        let at = |(x, y): (f64, f64)| camera.to_screen(glyphcraft_geom::Point::new(x, y));
        drag(t, egui::PointerButton::Primary, at(from), at(to));
    };

    let before = steps(&t);
    tap(&mut t, "Crop Picture");
    knob(&mut t, (400.0, 300.0), (200.0, 150.0));
    assert_eq!((crop(&mut t), steps(&t)), (Value::Null, before), "only the frame moved so far");
    key(&mut t, "Return", json!({}));
    t.frames(4);
    assert_eq!((crop(&mut t), steps(&t)), (json!([0.0, 0.0, 200.0, 150.0]), before + 1));

    tap(&mut t, "Crop Picture");
    knob(&mut t, (200.0, 150.0), (100.0, 100.0));
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert_eq!((crop(&mut t), steps(&t)), (json!([0.0, 0.0, 200.0, 150.0]), before + 1));
    let _ = std::fs::remove_file(&file);
}
