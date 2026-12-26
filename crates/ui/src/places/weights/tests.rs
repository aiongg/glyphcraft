//! Masters, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use egui::{CursorIcon, PointerButton, Rect, ViewportId, pos2, vec2};
use glyphcraft_engine::interp::{Designspace, GlyphSources};
use glyphcraft_model::{AlignmentZone, Component, Font, Instance, MetricValue, Node, NodeKind, Path, PerAxis, Shape};
use glyphcraft_window::tabs::TabAct;
use serde_json::json;

use super::pick::tests::{pass, put};
use super::{Mode, Weights};
use crate::places::Place as _;
use crate::places::follow::Then;
use crate::places::frame::arrange::Beside;
use crate::places::shared::pan::{Move, Off};
use crate::places::testing::{
    chord, drag, drag_with_space, element, enter, font_at, go, hover, key, masters, numbers, open_beside, pinch, rect, said, sides, started, steps,
    swipe, two_axes,
};
use crate::testing::TestApp;

/// The window at the view of n, in a weight of the row: 0 is Regular, 1 Medium (calculated), 2 Bold.
fn weights(weight: usize) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "weights", "glyph": "n", "weight": weight}));
    t
}

fn click(t: &mut TestApp, name: &str) {
    let id = element(t, name);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Where the row called `name` stands in the list at the left; on the map and in the middle it has longer names.
fn row(t: &mut TestApp, name: &str) -> Rect {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == name).unwrap_or_else(|| panic!("no row {name}")).clone();
    let side = |i: usize| found["rect"][i].as_f64().unwrap() as f32;
    Rect::from_min_max(pos2(side(0), side(1)), pos2(side(2), side(3)))
}

fn shows(t: &mut TestApp, name: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["label"].as_str().is_some_and(|n| n.starts_with(name)))
}

/// Whether the panel Compatibility says that nothing is wrong, once it has looked at every glyph.
fn no_problems(t: &mut TestApp) -> bool {
    (0..60).any(|_| {
        t.frames(1);
        t.frames.texts().iter().any(|run| run.text == "No problems")
    })
}

/// How many controls are called `name`, and nothing more.
fn named(t: &mut TestApp, name: &str) -> usize {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name).count()
}

/// Presses the repair of the row that is selected; Fix All begins like it.
fn fix(t: &mut TestApp) {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Fix").unwrap_or_else(|| panic!("no Fix in {all}")).clone();
    t.ok("ui.click", json!({"element": found["id"]}));
    t.frames(4);
}

fn held(t: &mut TestApp) -> String {
    t.ok("ui.inspect", json!({}))["places"]["first"]["glyph"].as_str().unwrap().to_string()
}

fn layers(t: &TestApp, glyph: &str) -> usize {
    t.app.session.font().unwrap().glyph(glyph).unwrap().layers.len()
}

#[test]
fn a_number_under_a_drawing_changes_that_drawing_alone() {
    let mut t = weights(0);
    let (light, bold) = (sides(&t, "n", 0), sides(&t, "n", 1));
    let before = steps(&t);
    enter(&mut t, "Width Bold", "600");
    assert_eq!((sides(&t, "n", 0), sides(&t, "n", 1)), (light, (bold.0, 600.0)));
    enter(&mut t, "Left Regular", "70");
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "n", 1).0), (70.0, bold.0));
    assert_eq!(sides(&t, "h", 0).0, 70.0, "h follows n");
    assert_eq!(steps(&t), before + 2);
}

/// Tab writes the number and goes to the next one of the same drawing, with Shift to the one before, from the last to the
/// first; Escape alone drops what was typed. The box of n is too wide for a stem.
#[test]
fn tab_writes_a_number_of_a_drawing_and_goes_to_the_next() {
    let mut t = weights(0);
    let bold = sides(&t, "n", 1);
    let before = steps(&t);
    click(&mut t, "Left Regular");
    for (text, end, shift, then) in [
        ("70", "Tab", false, (70.0, 500.0)),
        ("600", "Tab", false, (70.0, 600.0)),
        ("44", "Tab", false, (70.0, 514.0)),
        ("60", "Tab", true, (60.0, 504.0)),
        ("54", "Tab", true, (60.0, 514.0)),
        ("99", "Escape", false, (60.0, 514.0)),
    ] {
        t.ok("ui.text", json!({"text": text}));
        key(&mut t, end, json!({"shift": shift}));
        t.frames(4);
        assert_eq!(sides(&t, "n", 0), then, "{text} {end}");
    }
    assert_eq!((sides(&t, "n", 1), steps(&t)), (bold, before + 5));
}

#[test]
fn a_change_can_go_to_every_drawing() {
    let mut t = weights(0);
    let (light, bold) = (sides(&t, "n", 0), sides(&t, "n", 1));
    let before = steps(&t);
    key(&mut t, "A", json!({}));
    enter(&mut t, "Left Regular", &format!("{}", light.0 + 12.0));
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "n", 1).0), (light.0 + 12.0, bold.0 + 12.0));
    assert_eq!(steps(&t), before + 1);
}

#[test]
fn one_letter_gets_a_drawing_between_the_weights_and_loses_it_again() {
    let mut t = weights(1);
    let before = layers(&t, "n");
    click(&mut t, "Draw Here");
    assert_eq!((layers(&t, "n"), layers(&t, "o")), (before + 1, before));
    // Its numbers can be changed now.
    enter(&mut t, "Width Medium", "555");
    let font = t.app.session.font().unwrap();
    let widths: Vec<f64> = font.glyph("n").unwrap().layers.iter().map(|l| l.width).collect();
    assert!(widths.contains(&555.0), "{widths:?}");
    click(&mut t, "Calculate Again in Medium");
    assert_eq!(layers(&t, "n"), before);
}

/// It blends, so nothing says that it is not compatible; it stands in the list, is shown halfway between the two drawings,
/// and is repaired.
#[test]
fn a_path_that_begins_elsewhere_is_found_and_repaired() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    let good = t.app.session.font().unwrap().glyph("o").unwrap().clone();
    t.app.session.execute("path.makeNodeFirst", &json!({"glyph": "o", "layer": bold, "point": [0, 2]})).unwrap();
    let before = steps(&t);
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
    click(&mut t, "Different start node");
    assert_eq!((held(&mut t).as_str(), named(&mut t, "o in Bold")), ("o", 1));
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "letter"}));
    click(&mut t, "Different start node");
    assert!(held(&mut t) == "o" && shows(&mut t, "Position between the masters"));
    fix(&mut t);
    assert_eq!(t.app.session.font().unwrap().glyph("o").unwrap().layers, good.layers);
    assert_eq!(steps(&t), before + 1);
    assert!(no_problems(&mut t));
}

/// Bold has the triangle beside the box first, in o and in h, and a shape more in n: that one has to be drawn. o is
/// repaired by its row and h with all the others.
#[test]
fn glyphs_in_another_order_are_repaired_one_by_one_or_all_at_once() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    let corners = [(0.0, -200.0), (90.0, -200.0), (40.0, -120.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
    t.app
        .session
        .edit("triangles", |font| {
            for name in ["h", "o"] {
                for (i, layer) in font.glyph_mut(name)?.layers.iter_mut().enumerate() {
                    let at = if i == 0 { layer.shapes.len() } else { 0 };
                    layer.shapes.insert(at, Shape::Path(Path::new(true, corners.to_vec())));
                }
            }
            Ok(())
        })
        .unwrap();
    t.app.session.execute("path.addRectangle", &json!({"glyph": "n", "layer": bold, "x": 0, "y": 0, "width": 20, "height": 20})).unwrap();
    let before = steps(&t);
    let drawn = |t: &TestApp, name: &str| t.app.session.font().unwrap().glyph(name).unwrap().layers.clone();
    let was = drawn(&t, "o");
    go(&mut t, json!({"place": "weights", "glyph": "o", "view": "masters"}));
    assert_eq!((named(&mut t, "Different path order"), named(&mut t, "Different path counts")), (2, 1));
    fix(&mut t);
    assert_eq!(steps(&t), before + 1);
    let now = drawn(&t, "o");
    let turned: Vec<_> = was[1].shapes.iter().rev().cloned().collect();
    assert_eq!((now.len(), &now[0], &now[1].shapes), (was.len(), &was[0], &turned));
    click(&mut t, "Fix All");
    t.frames(20);
    assert_eq!(steps(&t), before + 2);
    assert_eq!((named(&mut t, "Different path order"), named(&mut t, "Different path counts")), (0, 1));
}

/// Tab goes from one row to the next and from the last to the first; a glyph that stops the files comes before one that
/// somebody may look at.
#[test]
fn tab_holds_the_next_problem_and_the_grid_shows_them_all() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    t.app.session.execute("path.makeNodeFirst", &json!({"glyph": "h", "layer": bold, "point": [0, 2]})).unwrap();
    t.app.session.execute("path.addRectangle", &json!({"glyph": "o", "layer": bold, "x": 0, "y": 0, "width": 20, "height": 20})).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
    let mut next = || {
        key(&mut t, "Tab", json!({}));
        held(&mut t)
    };
    assert_eq!([next(), next(), next()], ["o", "h", "o"]);
    click(&mut t, "Show in Grid");
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["place"], json!("glyphs"));
}

/// Whether a text with `part` in it shows once the pointer rests on `at`.
fn tells(t: &mut TestApp, at: egui::Pos2, part: &str) -> bool {
    hover(t, at);
    t.frames.advance(2.0);
    t.frames(3);
    t.frames.texts().iter().any(|run| run.text.contains(part))
}

/// Narrow Medium stands beside the row, which is at the full breadth. Its name in Export is set with the kerning and, for a
/// letter that does not blend, the drawings of the narrow masters.
#[test]
fn a_style_beside_the_row_knows_the_masters_it_blends() {
    let mut s = two_axes();
    s.edit("a narrow style", |font| {
        let narrow = Instance { name: "Narrow Medium".into(), location: PerAxis::as_read(vec![500.0, 75.0]), ..Instance::default() };
        std::sync::Arc::make_mut(&mut font.instances).push(narrow);
        Ok(())
    })
    .unwrap();
    let doc = crate::places::shared::doc::Doc::read(&mut s, None).unwrap();
    let family = super::family::Family::read(&doc);
    let sources = |name: &str| {
        let style = family.styles.iter().find(|style| style.weight.name == name).unwrap();
        (style.row.is_some(), style.weight.sources().map(str::to_string).collect::<Vec<_>>())
    };
    let [regular, bold, narrow, narrow_bold] = masters(&s).try_into().unwrap();
    assert_eq!(sources("Medium"), (true, vec![regular, bold]));
    assert_eq!(sources("Narrow Medium"), (false, vec![narrow, narrow_bold]));
}

/// The box of o turns by half on the way to Bold, so nothing is left of it in Medium.
#[test]
fn a_start_that_distorts_a_style_names_the_part_the_master_and_the_style() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    t.app.session.execute("path.makeNodeFirst", &json!({"glyph": "o", "layer": bold, "point": [0, 2]})).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
    let row = rect(&mut t, "Different start node").center();
    assert!(tells(&mut t, row, "The outer shape (path 1) begins at another node in "));
    assert!(tells(&mut t, row, "Medium is distorted"));
}

/// Both drawings of o have the same nodes, and the foot of its Bold crosses the stem.
#[test]
fn a_drawing_that_matches_and_is_torn_is_no_drawing_without_problems() {
    let mut t = started();
    t.app
        .session
        .edit("torn", |font| {
            for (layer, foot) in font.glyph_mut("o")?.layers.iter_mut().zip([180.0, -150.0]) {
                let nodes = [(0.0, 0.0), (foot, 0.0), (200.0, 350.0), (100.0, 500.0), (0.0, 500.0)];
                layer.shapes = vec![Shape::Path(Path::new(true, nodes.map(|(x, y)| Node::new(x, y, NodeKind::Line)).to_vec()))];
            }
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
    assert!(!no_problems(&mut t));
    let row = rect(&mut t, "Path crosses itself").center();
    assert!(tells(&mut t, row, "A path crosses itself in Bold, and not in Regular."));
    click(&mut t, "Path crosses itself");
    assert!(held(&mut t) == "o" && named(&mut t, "Fix") == 1, "it can be drawn again");
}

/// Another place asks for one of two glyphs with a fault, and for the drawing to look at.
#[test]
fn a_place_can_ask_for_the_problems_of_some_glyphs() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    for glyph in ["h", "o"] {
        t.app.session.execute("path.makeNodeFirst", &json!({"glyph": glyph, "layer": bold, "point": [0, 2]})).unwrap();
    }
    go(&mut t, json!({"place": "weights", "view": "masters", "glyph": "o", "problems": ["o"], "master": bold}));
    t.frames(20);
    assert_eq!((held(&mut t).as_str(), named(&mut t, "Different start node")), ("o", 1));
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["weight"], json!(2), "Bold is held");
    click(&mut t, "Show All");
    assert_eq!((named(&mut t, "Different start node"), named(&mut t, "Show All")), (2, 0));
    // Once the glyphs that were asked for are repaired, the others are back.
    go(&mut t, json!({"place": "weights", "view": "masters", "glyph": "o", "problems": ["o"], "master": bold}));
    fix(&mut t);
    t.frames(20);
    assert_eq!((named(&mut t, "Different start node"), named(&mut t, "Show All")), (1, 0));
}

/// The problems asked for are of one font. Another one shows all of its own, also when Masters was behind another place as
/// that font came to the front.
#[test]
fn another_font_shows_all_its_problems() {
    for behind in [false, true] {
        let mut t = started();
        let bold = masters(&t.app.session)[1].clone();
        for glyph in ["h", "o"] {
            t.app.session.execute("path.makeNodeFirst", &json!({"glyph": glyph, "layer": bold, "point": [0, 2]})).unwrap();
        }
        open_beside(&mut t);
        go(&mut t, json!({"place": "weights", "view": "masters", "glyph": "o", "problems": ["o"], "master": bold}));
        t.frames(20);
        assert_eq!(named(&mut t, "Different start node"), 1);
        if behind {
            go(&mut t, json!({"place": "edit"}));
        }
        t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 1}}));
        // Without a glyph: one that is asked for would bring the other rows back by itself.
        go(&mut t, json!({"place": "weights", "view": "masters"}));
        t.frames(20);
        assert_eq!((named(&mut t, "Different start node"), named(&mut t, "Show All")), (2, 0), "behind: {behind}");
    }
}

#[test]
fn glyphs_without_room_are_found_in_the_replies_of_commands_within_commands() {
    let one = |glyph: &str, share: f64| json!({"glyph": glyph, "layer": "m02", "share": share});
    let within = json!({"master": {}, "results": [{"glyphs": ["a", "g"], "limited": [one("a", 0.5), one("g", 0.0)]}, {"limited": [one("a", 0.5)]}]});
    assert_eq!(super::limited(&json!({"results": [{}, within, null]})), [("a".to_string(), false), ("g".to_string(), true)]);
    assert!(super::limited(&json!({"results": [{"glyphs": ["a"]}]})).is_empty());
}

/// The letters to repair are those Checks counts, and what it keeps as a detail is only looked at.
#[test]
fn letters_to_repair_and_to_look_at_are_parted_as_in_checks() {
    use super::faults::{Rule, What};
    let mut t = started();
    let mut places = t.app.places.take().unwrap();
    let rule = places.with(&mut t.app, false, |_, cx| Rule::read(cx)).unwrap();
    let kink = super::faults::Kink { shape: 0, node: 0, angle: 9.0, location: vec![500.0], between: ("m01".into(), "m02".into()) };
    for what in [What::Undrawn, What::Points, What::Types, What::Shapes(1, 2), What::Parts, What::Anchors(None), What::Said("why".into())] {
        assert!(!rule.blends(&what), "{what:?}");
    }
    for what in [What::Order, What::Direction, What::Start, What::Kink(kink)] {
        assert!(rule.blends(&what), "{what:?}");
    }
}

/// The window in Weights at o, whose Bold has a shape more than its Regular.
fn with_another_shape(mut t: TestApp) -> TestApp {
    let bold = masters(&t.app.session)[1].clone();
    t.app.session.execute("path.addRectangle", &json!({"glyph": "o", "layer": bold, "x": 0, "y": 0, "width": 20, "height": 20})).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "o"}));
    t
}

/// How wide the only box of a letter is in each drawing, with its sides.
fn boxes(t: &TestApp, glyph: &str) -> Vec<(f64, f64, f64)> {
    let font = t.app.session.font().unwrap();
    let one = |l: &glyphcraft_model::Layer| {
        let [Shape::Path(path)] = l.shapes.as_slice() else { panic!("not one box: {:?}", l.shapes) };
        let xs = || path.nodes.iter().map(|n| n.x);
        let (left, right) = (xs().fold(f64::MAX, f64::min), xs().fold(f64::MIN, f64::max));
        (right - left, left, l.width - right)
    };
    font.glyph(glyph).unwrap().layers.iter().map(one).collect()
}

/// The boxes of the font are too wide for strokes, so nothing says how its Bold differs: the menu says what comes instead.
#[test]
fn a_drawing_that_would_begin_again_as_a_copy_says_so_first() {
    let mut t = with_another_shape(started());
    let before = steps(&t);
    fix(&mut t);
    assert_eq!(steps(&t), before);
    click(&mut t, "Replace with Copy of Regular");
    assert_eq!(steps(&t), before + 1);
    let [light, bold] = boxes(&t, "o")[..] else { panic!("two drawings") };
    assert_eq!(light, bold);
}

/// The window in Weights at o, a letter that is drawn in the weights `drawn` of Regular, Bold and Black alone.
fn drawn_in(drawn: &[usize], weight: usize) -> TestApp {
    let mut t = started();
    t.app
        .session
        .edit("a third weight", |font| {
            let mut black = font.masters[1].clone();
            (black.id, black.name, black.location) = ("m03".into(), "Black".into(), PerAxis::as_read(vec![1000.0]));
            std::sync::Arc::make_mut(&mut font.masters).push(black);
            // A weight that no style is made of need not blend.
            let style = Instance { name: "Heavy".into(), location: PerAxis::as_read(vec![950.0]), ..Instance::default() };
            std::sync::Arc::make_mut(&mut font.instances).push(style);
            let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
            for name in names {
                let mut glyph = font.glyph_mut(&name)?;
                let mut layer = glyph.layers[1].clone();
                (layer.id, layer.master) = ("m03".into(), "m03".into());
                glyph.layers.push(layer);
                if name == "o" {
                    for (i, layer) in glyph.layers.iter_mut().enumerate().filter(|(i, _)| !drawn.contains(i)) {
                        layer.shapes.clear();
                        layer.width = 300.0 + i as f64;
                    }
                }
            }
            Ok(())
        })
        .unwrap();
    t.frames(3);
    let id = masters(&t.app.session)[weight].clone();
    go(&mut t, json!({"place": "weights", "glyph": "o"}));
    let row = t.app.places.as_ref().unwrap().doc.as_ref().unwrap().weights.iter().position(|w| w.drawn.as_ref() == Some(&id)).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "o", "weight": row}));
    t
}

/// The font starts from Regular. Whichever weight is drawn, the one that is held begins as a copy of it, at once: nothing
/// is lost.
#[test]
fn a_letter_drawn_in_one_weight_is_copied_to_the_held_one() {
    let shapes = |t: &TestApp| t.app.session.font().unwrap().glyph("o").unwrap().layers.iter().map(|l| l.shapes.clone()).collect::<Vec<_>>();
    for (drawn, held, words) in [
        (0, 2, "Copied from Regular: make it bolder now."),
        (0, 1, "Copied from Regular: make it bolder now."),
        (1, 0, "Copied from Bold: make it lighter now."),
        (2, 1, "Copied from Black: make it lighter now."),
    ] {
        let mut t = drawn_in(&[drawn], held);
        let (before, was) = (steps(&t), shapes(&t));
        click(&mut t, "Redraw from Other Masters");
        let mut then = was.clone();
        then[held] = was[drawn].clone();
        assert_eq!((shapes(&t), steps(&t)), (then, before + 1), "{words}");
        assert!(said(&mut t).to_string().contains(words), "{words}: {}", said(&mut t));
    }
}

/// Who holds the only drawing sees another weight change, so the window names it.
#[test]
fn a_weight_that_is_filled_from_the_held_one_is_named() {
    let mut t = drawn_in(&[0], 0);
    click(&mut t, "Redraw from Other Masters");
    let words = said(&mut t).to_string();
    assert!(words.contains("Copied from Regular: draw Bold now."), "{words}");
    click(&mut t, "Redraw from Other Masters");
    let words = said(&mut t).to_string();
    assert!(words.contains("Black is made from the other masters now."), "{words}");
}

/// Drawn in Regular and Black, Bold is blended from both.
#[test]
fn a_letter_drawn_in_two_weights_is_blended_in_the_third() {
    let mut t = drawn_in(&[0, 2], 1);
    let before = steps(&t);
    click(&mut t, "Redraw from Other Masters");
    assert_eq!(boxes(&t, "o").len(), 3);
    assert_eq!(steps(&t), before + 1);
    assert!(said(&mut t).to_string().contains("Bold is made from the other masters now."), "{}", said(&mut t));
}

/// Nothing in any weight is no fault, as with a space.
#[test]
fn a_letter_that_is_drawn_nowhere_has_nothing_to_begin_from() {
    let mut t = drawn_in(&[], 1);
    assert!(!shows(&mut t, "Redraw from Other Masters"));
}

/// Regular and Black have other numbers of shapes, so Bold has nothing to begin from: the button does nothing.
#[test]
fn a_drawing_does_not_begin_again_from_drawings_that_do_not_blend() {
    let mut t = drawn_in(&[0, 2], 1);
    t.app.session.execute("path.addRectangle", &json!({"glyph": "o", "layer": "m03", "x": 0, "y": 0, "width": 20, "height": 20})).unwrap();
    t.frames(4);
    let before = steps(&t);
    let button = element(&mut t, "Other masters don’t match");
    t.call("ui.click", json!({"element": button}));
    t.frames(4);
    assert_eq!(steps(&t), before);
}

/// With the held glyph one of several that are selected, the button brings up Batch Edit for those glyphs, also where Edit's
/// line holds another one, and nothing changes before its own button is pressed.
#[test]
fn several_selected_glyphs_are_redrawn_in_batch_edit() {
    let mut t = drawn_in(&[0, 2], 1);
    t.frames.screen(vec2(1440.0, 1600.0));
    go(&mut t, json!({"place": "edit", "glyph": "H"}));
    go(&mut t, json!({"place": "weights", "glyph": "o"}));
    t.app.tab(TabAct::Cells { selected: vec!["n".into(), "o".into()], anchor: None });
    t.frames(4);
    let before = steps(&t);
    click(&mut t, "Redraw from Other Masters\u{2026}");
    t.frames(30);
    assert!(shows(&mut t, "Change 2 Glyphs"));
    assert_eq!((t.app.view.tabs().selected().len(), steps(&t)), (2, before));
}

/// Gives l strokes as thick as `l` says in every weight, in an advance of 400 and 50 from its left, and o strokes as thick
/// as `o` says, 90 from its left, or nothing where that is 0.
fn with_strokes(t: &mut TestApp, l: &[i32], o: &[i32]) {
    let ids = masters(&t.app.session);
    let s = &mut t.app.session;
    for (i, layer) in ids.iter().enumerate() {
        s.execute("path.addRectangle", &json!({"glyph": "l", "layer": layer, "x": 50, "y": 0, "width": l[i], "height": 700})).unwrap();
        s.execute("spacing.setWidth", &json!({"glyphs": ["l"], "layer": layer, "value": 400})).unwrap();
        if !s.font().unwrap().glyph("o").unwrap().layers[i].shapes.is_empty() {
            s.execute("edit.delete", &json!({"glyph": "o", "layer": layer, "shapes": [0]})).unwrap();
        }
        if o[i] > 0 {
            s.execute("path.addRectangle", &json!({"glyph": "o", "layer": layer, "x": 90, "y": 0, "width": o[i], "height": 500})).unwrap();
            s.execute("spacing.setWidth", &json!({"glyphs": ["o"], "layer": layer, "value": 400})).unwrap();
        }
    }
    s.execute("glyph.setUnicodes", &json!({"glyphs": ["l"], "unicodes": ["006C"]})).unwrap();
    t.frames(4);
}

/// [`boxes`] to the unit.
fn rounded(t: &TestApp, glyph: &str) -> Vec<(f64, f64, f64)> {
    boxes(t, glyph).into_iter().map(|(wide, left, right)| (wide.round(), left.round(), right.round())).collect()
}

/// l is 40 units thick in Regular and 200 in Bold, with the same room at its left and 160 less at its right. A Bold o
/// that begins again from a Regular one of 60 units changes as l does.
#[test]
fn a_bold_that_begins_again_is_as_bold_as_the_letters_that_blend() {
    let mut t = started();
    with_strokes(&mut t, &[40, 200], &[60, 60]);
    let mut t = with_another_shape(t);
    let before = steps(&t);
    fix(&mut t);
    click(&mut t, "Redraw from Other Masters");
    assert_eq!(steps(&t), before + 1);
    assert_eq!(boxes(&t, "o"), [(60.0, 90.0, 250.0), (220.0, 90.0, 90.0)]);
}

/// Black is the last weight. It is made from Bold, the nearest, and changes as l does from there: 40 units more, all of them
/// from its right side. The line from Regular through Bold would give it 80 more.
#[test]
fn a_last_weight_that_begins_again_goes_on_from_the_nearest_as_the_letters_that_blend_do() {
    let mut t = drawn_in(&[0, 1], 2);
    with_strokes(&mut t, &[40, 200, 240], &[60, 140, 0]);
    let before = steps(&t);
    click(&mut t, "Redraw from Other Masters");
    assert_eq!(steps(&t), before + 1);
    assert_eq!(rounded(&t, "o")[2], (180.0, 90.0, 130.0));
}

/// An o that is left in Regular alone gets its Bold as l has it, and its Black from that Bold: each bolder than the one before.
#[test]
fn a_letter_left_in_one_weight_gets_the_others_in_their_order() {
    let mut t = drawn_in(&[0], 0);
    with_strokes(&mut t, &[40, 200, 240], &[60, 0, 0]);
    click(&mut t, "Redraw from Other Masters");
    click(&mut t, "Redraw from Other Masters");
    assert_eq!(rounded(&t, "o"), [(60.0, 90.0, 250.0), (220.0, 90.0, 90.0), (260.0, 90.0, 50.0)]);
}

/// A Bold as thin as the Regular was not drawn for its weight, and an l that is thinner in Black says that o would be too. Either
/// way the two weights are named, and nothing is made.
#[test]
fn a_drawing_that_would_not_stand_in_the_order_of_the_weights_is_not_made() {
    for (l, o, why) in
        [([40, 200, 240], [140, 140, 0], "Bold is no bolder than Regular"), ([40, 200, 180], [60, 140, 0], "Black would be no bolder than Bold")]
    {
        let mut t = drawn_in(&[0, 1], 2);
        with_strokes(&mut t, &l, &o);
        let before = steps(&t);
        let button = element(&mut t, why);
        t.call("ui.click", json!({"element": button}));
        t.frames(4);
        assert_eq!((steps(&t), boxes_or_none(&t, "o", 2)), (before, None), "{why}");
    }
}

/// No other letter is there to say how the font changes, so Black would be carried on from Regular and Bold, which are as thick
/// as each other.
#[test]
fn a_drawing_is_not_carried_on_from_two_that_are_as_bold_as_each_other() {
    let mut t = drawn_in(&[0, 1], 2);
    with_strokes(&mut t, &[40, 200, 240], &[140, 140, 0]);
    let rest: Vec<String> = t.app.session.font().unwrap().glyphs.iter().map(|g| g.name.to_string()).filter(|name| name != "o").collect();
    t.app.session.execute("glyph.removeGlyph", &json!({"glyphs": rest, "components": "decompose", "metricsKeys": "dissolve"})).unwrap();
    t.frames(4);
    let before = steps(&t);
    let button = element(&mut t, "Bold is no bolder than Regular");
    t.call("ui.click", json!({"element": button}));
    t.frames(4);
    assert_eq!((steps(&t), boxes_or_none(&t, "o", 2)), (before, None));
}

/// With a second axis too, a Narrow Bold goes on from the Narrow Light as l does. The Bold of o at the usual width is as thin as
/// its Light, and says nothing of it.
#[test]
fn a_last_weight_of_another_width_goes_on_from_the_drawing_of_its_width() {
    let mut t = started();
    t.app.session = two_axes();
    t.frames(3);
    with_strokes(&mut t, &[40, 200, 40, 200], &[60, 60, 60, 0]);
    let row = {
        go(&mut t, json!({"place": "weights", "glyph": "o", "axes": {"wdth": 75}}));
        // The row where the window stands, not the one where the font starts from.
        let view = t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap();
        view.doc.weights.iter().position(|w| w.drawn.as_deref() == Some("m04")).unwrap()
    };
    go(&mut t, json!({"place": "weights", "glyph": "o", "axes": {"wdth": 75}, "weight": row}));
    let before = steps(&t);
    click(&mut t, "Redraw from Other Masters");
    assert_eq!((steps(&t), rounded(&t, "o")[3]), (before + 1, (220.0, 90.0, 90.0)));
}

/// The box of a letter in one drawing, `None` for an empty one.
fn boxes_or_none(t: &TestApp, glyph: &str, layer: usize) -> Option<usize> {
    let font = t.app.session.font().unwrap();
    Some(font.glyph(glyph).unwrap().layers[layer].shapes.len()).filter(|n| *n > 0)
}

/// A number would take the place of the link, in every weight of the letter.
#[test]
fn a_side_that_follows_another_letter_still_does_once_the_drawing_begins_again() {
    use glyphcraft_spacing::{Field, effective_key};
    let mut t = drawn_in(&[0, 1], 2);
    with_strokes(&mut t, &[40, 200, 240], &[60, 140, 0]);
    let black = masters(&t.app.session)[2].clone();
    let s = &mut t.app.session;
    s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["l"], "layer": black, "value": 30})).unwrap();
    s.edit("a link", |font| {
        font.glyph_mut("o")?.info.metrics_keys.left = Some("=l".into());
        Ok(())
    })
    .unwrap();
    t.frames(4);
    click(&mut t, "Redraw from Other Masters");
    assert_eq!(rounded(&t, "o")[2].1, 30.0);
    let font = t.app.session.font().unwrap();
    let o = font.glyph("o").unwrap();
    assert!(o.layers.iter().all(|layer| effective_key(o, layer, Field::Left).is_some()));
}

/// An o that is a bar across an l, 400 wide in Regular and Bold and not drawn in Black. l has strokes as thick as `l` says and is
/// 480 wide in Black.
fn a_bar_across_l(l: &[i32]) -> TestApp {
    let mut t = drawn_in(&[0, 1], 2);
    with_strokes(&mut t, l, &[0, 0, 0]);
    let ids = masters(&t.app.session);
    let s = &mut t.app.session;
    s.execute("spacing.setWidth", &json!({"glyphs": ["l"], "layer": ids[2], "value": 480})).unwrap();
    for layer in &ids[..2] {
        s.execute("path.addRectangle", &json!({"glyph": "o", "layer": layer, "x": 300, "y": 200, "width": 60, "height": 60})).unwrap();
        s.execute("spacing.setWidth", &json!({"glyphs": ["o"], "layer": layer, "value": 400})).unwrap();
    }
    s.edit("an l in it", |font| {
        for layer in font.glyph_mut("o")?.layers.iter_mut().take(2) {
            layer.shapes.push(Shape::Component(Component::new("l", 0.0, 0.0)));
        }
        Ok(())
    })
    .unwrap();
    t.frames(4);
    t
}

/// A glyph `name` with a path in every weight and the parts `parts`.
fn drawn_as(t: &mut TestApp, name: &str, parts: &[&str]) {
    let s = &mut t.app.session;
    s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
    for layer in masters(s) {
        s.execute("path.addRectangle", &json!({"glyph": name, "layer": layer, "x": 50, "y": 250, "width": 100, "height": 40})).unwrap();
    }
    s.edit("its parts", |font| {
        for layer in &mut font.glyph_mut(name)?.layers {
            layer.shapes.extend(parts.iter().map(|part| Shape::Component(Component::new(*part, 0.0, 0.0))));
        }
        Ok(())
    })
    .unwrap();
}

/// The l in it is as bold as l is and stays where it is; the bar across it goes along with the room, which is that of l. So it
/// is with a hyphen before the l, which is as thick in every weight and says nothing of a letter.
#[test]
fn a_letter_of_another_one_and_a_path_takes_its_room_from_that_one() {
    for hyphen in [false, true] {
        let mut t = a_bar_across_l(&[40, 200, 240]);
        if hyphen {
            drawn_as(&mut t, "hyphen", &[]);
            t.app
                .session
                .edit("a hyphen before the l", |font| {
                    for layer in font.glyph_mut("o")?.layers.iter_mut().take(2) {
                        layer.shapes.insert(0, Shape::Component(Component::new("hyphen", 0.0, 0.0)));
                    }
                    Ok(())
                })
                .unwrap();
            t.frames(4);
        }
        click(&mut t, "Redraw from Other Masters");
        let font = t.app.session.font().unwrap();
        let black = &font.glyph("o").unwrap().layers[2];
        let shapes = black.shapes.get(usize::from(hyphen)..).unwrap();
        let [Shape::Path(bar), Shape::Component(l)] = shapes else { panic!("{:?}", black.shapes) };
        let middle = bar.nodes.iter().map(|n| n.x).sum::<f64>() / bar.nodes.len() as f64;
        assert_eq!((black.width, l.affine().as_coeffs()[4]), (480.0, 0.0), "{hyphen}");
        assert!((middle - 396.0).abs() <= 2.0, "330 of 400 is 396 of 480, not {middle}");
    }
}

/// An l that is not drawn in Black yet, or no bolder there than in Bold, says nothing of the bar and the room. That it is not
/// drawn counts as well where it stands in a part that has a path of its own.
#[test]
fn a_letter_of_another_one_waits_until_that_one_is_drawn_for_the_weight() {
    let undrawn = "l is not drawn in Black";
    for (drawn, within, why) in [(false, false, undrawn), (false, true, undrawn), (true, false, "In l, Black is no bolder than Bold")] {
        let mut t = a_bar_across_l(&[40, 200, 200]);
        if within {
            drawn_as(&mut t, "lbar", &["l"]);
            t.app
                .session
                .edit("the l within a part", |font| {
                    for layer in font.glyph_mut("o")?.layers.iter_mut().take(2) {
                        layer.shapes.pop();
                        layer.shapes.push(Shape::Component(Component::new("lbar", 0.0, 0.0)));
                    }
                    Ok(())
                })
                .unwrap();
        }
        if !drawn {
            let black = masters(&t.app.session)[2].clone();
            t.app.session.execute("edit.delete", &json!({"glyph": "l", "layer": black, "shapes": [0]})).unwrap();
            t.frames(4);
        }
        let before = steps(&t);
        let button = element(&mut t, why);
        t.call("ui.click", json!({"element": button}));
        t.frames(4);
        assert_eq!((steps(&t), boxes_or_none(&t, "o", 2)), (before, None), "{why}, {within}");
    }
}

#[test]
fn a_word_stands_in_every_weight_and_the_arrows_go_through_it() {
    let mut t = weights(0);
    click(&mut t, "A word");
    // Nobody typed a word, and no word has only the letters that are drawn: they stand there themselves, h, n and o.
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "ArrowDown", json!({}));
    let first = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
    assert_eq!((&first["glyph"], &first["weight"]), (&json!("o"), &json!(1)));
}

#[test]
fn a_letter_that_is_not_in_the_word_leaves_it_as_it_is() {
    let mut t = weights(0);
    click(&mut t, "A word");
    go(&mut t, json!({"place": "weights", "glyph": "H", "weight": 0}));
    let held = |arrow: &str| {
        key(&mut t, arrow, json!({}));
        t.ok("ui.inspect", json!({}))["places"]["first"]["glyph"].clone()
    };
    // The word is h, n and o. One was at n, and H took no place in it.
    assert_eq!(["ArrowRight", "ArrowRight", "ArrowLeft", "ArrowLeft"].map(held), [json!("n"), json!("o"), json!("n"), json!("h")]);
}

/// The window at one of the lists, at a weight of the row.
fn list(view: &str, weight: usize) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "weights", "glyph": "n", "weight": weight, "view": view}));
    t
}

/// Opens the menu of the button `button` and picks the row `row`.
fn pick(t: &mut TestApp, button: &str, row: &str) {
    click(t, button);
    click(t, row);
}

fn drawings(t: &TestApp) -> Vec<(String, Vec<f64>)> {
    t.app
        .session
        .font()
        .unwrap()
        .masters
        .iter()
        .map(|m| (m.name.clone(), m.location.in_order(&t.app.session.font().unwrap().axes).into_owned()))
        .collect()
}

/// Where one looks, and what is drawn there.
fn looks_at(t: &TestApp) -> (Vec<f64>, Option<String>) {
    let places = t.app.places.as_ref().unwrap();
    let view = places.view_of(&t.app.view.state, false).unwrap();
    let weight = view.weight().unwrap();
    (weight.location.clone(), weight.drawn.clone())
}

#[test]
fn a_calculated_style_becomes_a_master_and_is_calculated_again() {
    let mut t = list("masters", 1);
    let before = steps(&t);
    pick(&mut t, "Add Master", "Here: Medium");
    assert_eq!(drawings(&t).last().unwrap(), &("Medium".to_string(), vec![500.0]));
    click(&mut t, "Delete Master");
    assert_eq!(drawings(&t).len(), 2);
    assert_eq!(t.app.session.font().unwrap().instances.len(), 1, "the style stays");
    assert_eq!(steps(&t), before + 2);
    let goes = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Delete Master").unwrap()["enabled"] == true
    };
    click(&mut t, "Master Bold");
    assert!(goes(&mut t));
    click(&mut t, "Master Regular");
    assert!(!goes(&mut t), "the font starts from it");
}

/// Bold is drawn at 900, and people see 700: the lists say 700, and Location has both.
#[test]
fn a_place_has_the_value_everywhere_and_the_source_value_beside_it() {
    let mut t = list("styles", 1);
    let set = |points: serde_json::Value| json!({"scope": "font", "name": "Axis Mappings", "value": {"wght": points}, "addMissing": true});
    t.app.session.execute("font.customParameters.set", &set(json!({"100": 100, "700": 900}))).unwrap();
    t.frames(4);
    let place = |t: &TestApp| t.app.session.font().unwrap().instances[0].location.in_order(&t.app.session.font().unwrap().axes)[0];
    assert!(t.frames.texts().iter().any(|run| run.text == "400"), "Medium, drawn at 500");
    enter(&mut t, "Weight", "550");
    assert_eq!(place(&t), 700.0, "along the map");
    enter(&mut t, "Weight: source", "300");
    assert_eq!(place(&t), 300.0);
}

/// The variable font has nothing to go on to past the last master, and a style there is extrapolated.
#[test]
fn a_style_past_the_last_master_is_not_exported_until_a_master_reaches_it_again() {
    let mut t = list("masters", 0);
    let exported = |t: &TestApp| t.app.session.font().unwrap().instances.iter().filter(|i| i.exports).count();
    let before = steps(&t);
    click(&mut t, "Master Bold");
    click(&mut t, "Delete Master");
    let words = said(&mut t).to_string();
    assert!(words.contains("Bold deleted.") && words.contains("Off for export: Medium."), "{words}");
    assert_eq!((exported(&t), steps(&t)), (0, before + 1));
    let past = |t: &TestApp| t.frames.texts().iter().any(|run| run.text == "Beyond the last master");
    assert!(!past(&t));

    let active = |on: bool| json!({"command": "font.instance.setActive", "params": {"instances": [{"index": 0}], "active": on}});
    t.ok("engine.execute", active(true));
    t.frames(4);
    assert!(past(&t));
    t.ok("engine.execute", active(false));
    t.frames(4);
    t.ok("engine.execute", json!({"command": "font.master.add", "params": {"name": "Heavy", "axes": {"wght": 900}}}));
    t.frames(4);
    let words = said(&mut t).to_string();
    assert!(words.contains("Within the masters again, but off for export: Medium."), "{words}");
    click(&mut t, "Export Them");
    assert_eq!(exported(&t), 1);
}

/// The new master is what the two beside it blend to, and is the one that is selected.
#[test]
fn a_master_is_made_between_two_others() {
    let mut t = list("masters", 0);
    let before = steps(&t);
    pick(&mut t, "Add Master", "In between: ");
    let (place, id) = looks_at(&t);
    assert!(place[0] > 100.0 && place[0] < 500.0, "{place:?}");
    assert_eq!((drawings(&t).len(), &drawings(&t)[2].1, id.as_ref()), (3, &place, masters(&t.app.session).last()));
    let widths = [0, 1, 2].map(|master| sides(&t, "n", master).1);
    assert!(widths[2] > widths[0] && widths[2] < widths[1], "{widths:?}");
    assert_eq!(steps(&t), before + 1);
}

/// Once along the whole axis and back to where one looked, and nothing of the font changes. A key ends it on the way.
#[test]
fn an_axis_is_animated_and_ends_where_it_was() {
    let mut t = weights(0);
    let (before, was) = (steps(&t), looks_at(&t));
    click(&mut t, "Animate Axes");
    let mut most = 0.0_f64;
    for _ in 0..30 {
        t.frames(10);
        most = most.max(looks_at(&t).0[0]);
    }
    assert!(most > 850.0, "{most}");
    assert_eq!((looks_at(&t), steps(&t)), (was, before));
    click(&mut t, "Animate Axes");
    t.frames(60);
    key(&mut t, "Escape", json!({}));
    let there = looks_at(&t);
    t.frames(30);
    assert!(there.0[0] > 100.0 && there == looks_at(&t), "{there:?}");
}

/// An animation ends with the strip it runs in: coming back, the weight stays where it was left.
#[test]
fn an_animation_ends_with_its_strip() {
    let mut t = weights(0);
    click(&mut t, "Animate Axes");
    t.frames(20);
    go(&mut t, json!({"place": "features"}));
    t.frames(10);
    let there = looks_at(&t);
    go(&mut t, json!({"place": "weights"}));
    t.frames(30);
    assert_eq!(looks_at(&t), there);
}

/// The row moves the weight and the canvas is drawn after it, with letters that were made meanwhile.
#[test]
fn an_animated_axis_runs_its_frames_once() {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    click(&mut t, "Animate Axes");
    let ctx = t.app.window.clone().unwrap();
    let again = || ctx.cumulative_pass_nr_for(ViewportId::ROOT) - ctx.cumulative_frame_nr_for(ViewportId::ROOT);
    let (before, mut at, mut moves) = (again(), looks_at(&t).0, 0);
    for _ in 0..90 {
        t.frames(1);
        let now = looks_at(&t).0;
        moves += u64::from(now != at);
        at = now;
    }
    let twice = again() - before;
    assert!(moves > 20, "{moves}");
    // Where the axis leaves a drawing, its letters are asked for the first time.
    assert!(twice * 4 < moves, "{twice} of {moves}");
}

/// Two masters at one place would leave nothing between them, so the copy stands a step beside its master.
#[test]
fn a_copy_of_a_master_has_a_place_of_its_own() {
    let mut t = list("masters", 2);
    let before = steps(&t);
    click(&mut t, "Duplicate Master");
    assert_eq!(drawings(&t).last().unwrap(), &("Bold Copy".to_string(), vec![899.0]));
    assert_eq!((steps(&t), looks_at(&t).0), (before + 1, vec![899.0]));
    assert_eq!(boxes(&t, "n")[1], boxes(&t, "n")[2]);
}

/// The letter is drawn at 500 and at 899 too: the copy goes one step further, and has no second drawing for 500.
#[test]
fn a_copy_of_a_master_leaves_a_letter_its_drawings_between() {
    let mut t = list("masters", 2);
    t.app
        .session
        .edit("between", |font| {
            let mut n = font.glyph_mut("n")?;
            let bold = n.layer("m02").unwrap().clone();
            for at in [500.0, 899.0] {
                let mut between = bold.clone();
                between.id = format!("between {at}");
                between.info.attrs.coordinates = PerAxis::as_read(vec![Some(at)]);
                n.layers.push(between);
            }
            Ok(())
        })
        .unwrap();
    t.frames(3);
    click(&mut t, "Duplicate Master");
    assert_eq!(drawings(&t).last().unwrap(), &("Bold Copy".to_string(), vec![898.0]));
    let font = t.app.session.font().unwrap();
    let sources = GlyphSources::of(font, &Designspace::new(font).unwrap(), "n").unwrap();
    assert_eq!((sources.main.len(), layers(&t, "n")), (5, 5));
}

#[test]
fn a_master_gets_another_name_in_its_row() {
    let mut t = list("masters", 2);
    let before = steps(&t);
    pick(&mut t, "Panel Menu", "Rename Master");
    t.frames(4);
    // The field has the keyboard.
    chord(&mut t, "a");
    t.ok("ui.text", json!({"text": "Heavy"}));
    key(&mut t, "Return", json!({}));
    t.frames(3);
    assert_eq!((drawings(&t)[1].0.as_str(), steps(&t)), ("Heavy", before + 1));
    assert!(!shows(&mut t, "Rename Master"), "the row is back");
}

#[test]
fn a_style_gets_a_name_a_class_and_a_place() {
    let mut t = list("styles", 1);
    let before = steps(&t);
    enter(&mut t, "Name", "Middle");
    enter(&mut t, "Weight class", "550");
    enter(&mut t, "Weight", "600");
    let style = t.app.session.font().unwrap().instances[0].clone();
    assert_eq!((style.name.as_str(), &style.location), ("Middle", &PerAxis::as_read(vec![600.0])));
    assert_eq!(glyphcraft_model::axes::instance_class_value(&style, "wght"), 550.0);
    assert_eq!((steps(&t), looks_at(&t).0), (before + 3, vec![600.0]));
    // It lies between the masters.
    enter(&mut t, "Weight", "950");
    assert_eq!(*t.app.session.font().unwrap().instances[0].location.in_order(&t.app.session.font().unwrap().axes), [900.0]);
}

#[test]
fn a_style_stays_out_of_the_files_and_goes_to_another_place_in_the_list() {
    let mut t = list("styles", 1);
    t.app.session.execute("font.instance.add", &json!({"styleName": "Strong", "axes": {"wght": 700}, "weightClass": 700})).unwrap();
    t.frames(3);
    let before = steps(&t);
    click(&mut t, "Exported");
    let styles = |t: &TestApp| t.app.session.font().unwrap().instances.iter().map(|i| (i.name.clone(), i.exports)).collect::<Vec<_>>();
    assert_eq!(styles(&t), [("Medium".to_string(), false), ("Strong".to_string(), true)]);
    let (first, second) = (row(&mut t, "Medium"), row(&mut t, "Strong"));
    drag(&mut t, PointerButton::Primary, second.center(), first.center_top() + vec2(0.0, 2.0));
    t.frames(3);
    assert_eq!(styles(&t), [("Strong".to_string(), true), ("Medium".to_string(), false)]);
    assert_eq!(steps(&t), before + 2);
    click(&mut t, "Delete Instance");
    assert_eq!(styles(&t), [("Medium".to_string(), false)]);
}

/// The font calls its second axis Breadth.
#[test]
fn a_registered_axis_has_its_usual_name_in_the_location_of_a_master() {
    let mut t = list("masters", 0);
    t.app.session = two_axes();
    t.frames(3);
    assert_eq!((numbers(&mut t, "Weight").len(), numbers(&mut t, "Width").len()), (1, 1));
}

/// A press on the map selects, a drag only looks: neither changes the font.
#[test]
fn the_map_selects_masters_and_styles_and_leads_to_any_place() {
    let mut t = list("masters", 0);
    t.app.session = two_axes();
    t.frames(3);
    let before = steps(&t);
    let at = |t: &mut TestApp, name: &str| rect(t, &format!("{name} on map")).center();
    let click_at = |t: &mut TestApp, name: &str| {
        let p = at(t, name);
        t.ok("ui.click", json!({"x": p.x, "y": p.y}));
        t.frames(4);
    };
    click_at(&mut t, "Narrow Bold");
    assert_eq!(looks_at(&t), (vec![900.0, 75.0], Some("m04".into())));
    click_at(&mut t, "Medium");
    assert_eq!(looks_at(&t), (vec![500.0, 100.0], None));
    assert!(shows(&mut t, "Delete Instance"), "its list is in front");
    let (from, to) = (at(&mut t, "Medium"), at(&mut t, "Bold"));
    drag(&mut t, PointerButton::Primary, from, from + (to - from) * 0.5);
    t.frames(3);
    let (place, drawn) = looks_at(&t);
    assert!((place[0] - 700.0).abs() < 20.0 && place[1] == 100.0 && drawn.is_none(), "{place:?}");
    assert_eq!(steps(&t), before);
}

#[test]
fn an_axis_gets_a_name_a_range_and_a_map() {
    let mut t = list("axes", 0);
    t.app.session = two_axes();
    t.frames(3);
    click(&mut t, "Weight");
    let before = steps(&t);
    let axis = |t: &TestApp| t.app.session.font().unwrap().axes[0].clone();
    enter(&mut t, "Tag", "wdth");
    enter(&mut t, "Tag", "wg");
    assert_eq!((axis(&t).tag.as_str(), steps(&t)), ("wght", before), "a tag in use, and one too short");
    enter(&mut t, "Name", "Heaviness");
    click(&mut t, "Show in apps");
    assert_eq!((axis(&t).name.as_str(), axis(&t).hidden, steps(&t)), ("Heaviness", true, before + 2));

    let range = |t: &TestApp| glyphcraft_model::axes::range(t.app.session.font().unwrap(), 0);
    enter(&mut t, "Maximum", "800");
    assert_eq!(range(&t).maximum, 800.0);
    assert_eq!(drawings(&t)[1].1[0], 900.0, "the masters stay where they are");
    let points = |t: &TestApp| glyphcraft_model::axes::mapping_parameter(t.app.session.font().unwrap(), "wght").map_or(0, |p| p.len());
    let own = points(&t);
    click(&mut t, "Add Point");
    assert_eq!((points(&t), steps(&t)), (own + 1, before + 4));
    click(&mut t, "Delete Point");
    assert_eq!(points(&t), own);
    click(&mut t, "Reset");
    assert_eq!((points(&t), steps(&t)), (0, before + 6));
}

/// What is typed in Properties, and the trash can, are for the axis that is marked, wherever it stands among the axes by then. Once
/// it is gone none is marked, and the trash can does nothing.
#[test]
fn what_is_typed_and_deleted_is_of_the_marked_axis() {
    let mut t = list("axes", 0);
    t.app.session = two_axes();
    t.frames(3);
    let names = |t: &TestApp| t.app.session.font().unwrap().axes.iter().map(|axis| axis.name.clone()).collect::<Vec<_>>();
    let least = |t: &TestApp, axis: usize| glyphcraft_model::axes::range(t.app.session.font().unwrap(), axis).minimum;
    click(&mut t, "Breadth");
    t.ok("engine.execute", json!({"command": "font.axes.reorder", "params": {"order": [1, 0]}}));
    t.frames(3);
    enter(&mut t, "Name", "Reach");
    enter(&mut t, "Minimum", "80");
    assert_eq!((names(&t), least(&t, 0), least(&t, 1)), (vec!["Reach".to_string(), "Weight".to_string()], 80.0, 100.0));
    for _ in 0..3 {
        t.ok("engine.execute", json!({"command": "edit.undo", "params": {}}));
        t.frames(3);
    }
    assert_eq!(names(&t), ["Weight", "Breadth"]);
    enter(&mut t, "Name", "Reach");
    assert_eq!(names(&t), ["Weight", "Reach"]);
    click(&mut t, "Delete Axis");
    assert_eq!(names(&t), ["Weight"]);
    let id = element(&mut t, "Delete Axis");
    t.call("ui.click", json!({"element": id}));
    t.frames(4);
    assert_eq!(names(&t), ["Weight"]);
}

/// The masters the font has stand at the text size of the new axis, not at 0.
#[test]
fn a_new_axis_begins_at_its_usual_place() {
    let mut t = list("axes", 0);
    let before = steps(&t);
    pick(&mut t, "Add Axis", "Optical size");
    let font = t.app.session.font().unwrap();
    assert_eq!(font.axes[1].tag, "opsz");
    assert!(
        font.masters.iter().map(|m| &m.location).chain(font.instances.iter().map(|i| &i.location)).all(|at| at.on(font.axes[1].id) == Some(&12.0))
    );
    assert_eq!(steps(&t), before + 1);
}

/// The list of styles at Medium, with an l whose stem is 40 units wide in Regular and 200 in Bold.
fn styles_of_l() -> TestApp {
    let mut t = started();
    let ids = masters(&t.app.session);
    for (layer, width) in ids.iter().zip([40, 200]) {
        t.app.session.execute("path.addRectangle", &json!({"glyph": "l", "layer": layer, "x": 50, "y": 0, "width": width, "height": 700})).unwrap();
    }
    t.app.session.execute("glyph.setUnicodes", &json!({"glyphs": ["l"], "unicodes": ["006C"]})).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "l", "weight": 1, "view": "styles"}));
    t
}

fn medium(t: &TestApp) -> f64 {
    t.app.session.font().unwrap().instances[0].location.in_order(&t.app.session.font().unwrap().axes)[0]
}

#[test]
fn a_style_goes_where_the_stem_is_as_thick_as_one_wants() {
    let mut t = styles_of_l();
    let before = steps(&t);
    enter(&mut t, "Stem of l", "80");
    assert_eq!((medium(&t), steps(&t)), (500.0, before), "it is only shown");
    click(&mut t, "Use These Positions");
    assert!((medium(&t) - 300.0).abs() <= 1.0, "{}", medium(&t));
    assert_eq!(steps(&t), before + 1);
    enter(&mut t, "Stem of l", "250");
    assert!(said(&mut t).to_string().contains("stem of 250 units"));
}

/// Places that are only shown are what Undo takes back first, with its key and its button; the work before them stays.
#[test]
fn undo_takes_back_proposed_places_before_anything_else() {
    let mut t = styles_of_l();
    enter(&mut t, "Name", "Middle");
    let done = steps(&t);
    let name = |t: &TestApp| t.app.session.font().unwrap().instances[0].name.clone();
    for button in [false, true] {
        enter(&mut t, "Stem of l", "80");
        assert!(shows(&mut t, "Use These Positions"));
        if button {
            click(&mut t, "Undo");
        } else {
            chord(&mut t, "z");
        }
        assert!(!shows(&mut t, "Use These Positions"));
        assert_eq!((steps(&t), name(&t).as_str(), medium(&t)), (done, "Middle", 500.0));
    }
    chord(&mut t, "z");
    assert_eq!(name(&t), "Medium");
}

#[test]
fn styles_take_even_steps_when_one_agrees() {
    let mut t = styles_of_l();
    click(&mut t, "Same units");
    assert!(said(&mut t).to_string().contains("already even"));
    click(&mut t, "Same ratio");
    click(&mut t, "Keep Current Positions");
    assert!(!shows(&mut t, "Use These Positions"));
    assert_eq!(medium(&t), 500.0);
    click(&mut t, "Same ratio");
    click(&mut t, "Use These Positions");
    // 40, 89, 200: each 2.24 times the one before.
    assert!((medium(&t) - 347.0).abs() <= 1.0, "{}", medium(&t));
}

#[test]
fn one_press_spreads_the_styles_between_the_masters() {
    let mut t = started();
    // The stem of n is 40 units wide in Regular and 200 in Bold, and Medium lies too near to Bold.
    t.app
        .session
        .edit("stems", |font| {
            for (layer, right) in font.glyph_mut("n")?.layers.iter_mut().zip([90.0, 250.0]) {
                let nodes = [(50.0, 0.0), (right, 0.0), (right, 500.0), (50.0, 500.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
                layer.shapes = vec![Shape::Path(Path::new(true, nodes.to_vec()))];
            }
            Ok(())
        })
        .unwrap();
    t.app.session.execute("font.instance.set", &json!({"instances": [{"index": 0}], "axes": {"wght": 700}})).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "n", "weight": 1, "view": "styles"}));
    let before = steps(&t);
    click(&mut t, "Distribute Weights Evenly");
    assert!((medium(&t) - 500.0).abs() <= 1.0, "{}", medium(&t));
    assert_eq!(steps(&t), before + 1);
}

#[test]
fn a_point_that_breaks_between_the_drawings_is_found_and_smoothed() {
    use NodeKind::{Curve, Line, OffCurve};
    let mut t = started();
    let light = [(0, 100), (0, 220), (130, 300), (200, 300), (250, 300), (400, 220), (400, 100), (200, 0)];
    let bold = [(100, 100), (110, 200), (162, 268), (200, 300), (253, 345), (340, 380), (420, 250), (200, 0)];
    let kinds = [Line, OffCurve, OffCurve, Curve, OffCurve, OffCurve, Curve, Line];
    t.app
        .session
        .edit("bows", |font| {
            for (layer, points) in font.glyph_mut("o")?.layers.iter_mut().zip([light, bold]) {
                let nodes = points.iter().zip(kinds).map(|((x, y), kind)| Node::new(f64::from(*x), f64::from(*y), kind)).collect();
                layer.shapes = vec![Shape::Path(Path::new(true, nodes))];
            }
            Ok(())
        })
        .unwrap();
    let before = steps(&t);
    go(&mut t, json!({"place": "weights", "glyph": "n"}));
    click(&mut t, "Kink between masters");
    assert!(held(&mut t) == "o" && shows(&mut t, "Position between the masters"));
    let all = element(&mut t, "Fix All");
    t.call("ui.click", json!({"element": all}));
    t.frames(20);
    assert_eq!(steps(&t), before, "somebody has to look at it");
    fix(&mut t);
    assert_eq!(steps(&t), before + 1);
    assert!(no_problems(&mut t));
}

#[test]
fn the_bold_button_leads_to_the_style_that_is_the_bold_of_another() {
    let mut t = started();
    let s = &mut t.app.session;
    s.execute("font.instance.add", &json!({"styleName": "Strong", "axes": {"wght": 900}, "weightClass": 800})).unwrap();
    let font = s.font().unwrap().clone();
    assert_eq!(super::family::bold_of(&font, 0), None);
    assert_eq!(super::family::lighter(&font, 1), [0]);
    let link = super::family::set_base(&font, 1, Some(0), "link").unwrap();
    s.execute(&link.id, &link.params).unwrap();
    let font = s.font().unwrap().clone();
    assert_eq!(super::family::bold_of(&font, 0), Some(1));
    assert_eq!((font.instances[1].is_bold, font.instances[1].link_style.as_deref()), (true, Some("Medium")));
    // The link follows a new name, and goes again.
    go(&mut t, json!({"place": "weights", "glyph": "n", "weight": 1, "view": "styles"}));
    enter(&mut t, "Name", "Middle");
    let font = t.app.session.font().unwrap().clone();
    assert_eq!((super::family::bold_of(&font, 0), super::family::base_of(&font, 1)), (Some(1), Some(0)));
    let none = super::family::set_base(&font, 1, None, "unlink").unwrap();
    t.app.session.execute(&none.id, &none.params).unwrap();
    assert_eq!(super::family::bold_of(t.app.session.font().unwrap(), 0), None);
}

/// The empty Link Style of a designspace is the family alone, so its Regular; elsewhere it is none.
#[test]
fn the_bold_of_regular_can_have_an_empty_link() {
    let mut font = glyphcraft_model::Font::new("Test Sans");
    let style = |name: &str, is_bold: bool| Instance { name: name.into(), is_bold, link_style: is_bold.then(String::new), ..Instance::default() };
    font.instances = std::sync::Arc::new(vec![style("Regular", false), style("Heavy", true)]);
    assert_eq!(super::family::bold_of(&font, 0), None);
    font.source.format = glyphcraft_model::SourceFormat::Designspace;
    assert_eq!(super::family::bold_of(&font, 0), Some(1));
}

/// The masters of a font with one drawing, without axes and styles.
fn one_drawing() -> TestApp {
    let mut t = started();
    for (command, params) in [
        ("font.instance.remove", json!({"instances": [0]})),
        ("font.master.remove", json!({"masters": [1]})),
        ("font.axes.remove", json!({"axis": "wght"})),
    ] {
        t.app.session.execute(command, &params).unwrap();
    }
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
    t
}

#[test]
fn a_second_weight_keeps_the_side_spaces() {
    for (row, wider) in [("Heavier: Bold", true), ("Lighter: Light", false)] {
        let mut t = one_drawing();
        pick(&mut t, "Add Master", row);
        let [old, new] = boxes(&t, "n")[..] else { panic!("two drawings") };
        assert!((new.0 > old.0) == wider && new.0 != old.0, "{row}: {old:?} {new:?}");
        assert_eq!((new.1, new.2), (old.1, old.2), "{row}");
    }
}

/// Figures of one width stay so, a mark and a space keep their width, what is built of a letter follows it, and a letter that is
/// narrower than the change keeps its width.
#[test]
fn every_letter_gets_as_much_wider_as_the_others() {
    for row in ["Heavier: Bold", "Lighter: Light"] {
        let mut t = one_drawing();
        let s = &mut t.app.session;
        for (name, x, width, advance) in [("one", 200, 60, 500), ("eight", 40, 420, 500), ("mark", -30, 60, 0), ("hair", 0, 4, 4)] {
            s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
            s.execute("path.addRectangle", &json!({"glyph": name, "x": x, "y": 0, "width": width, "height": 500})).unwrap();
            s.execute("spacing.setWidth", &json!({"glyphs": [name], "value": advance})).unwrap();
        }
        s.execute("spacing.setWidth", &json!({"glyphs": ["space"], "value": 250})).unwrap();
        s.edit("a part", |font| {
            let width = font.glyph("n").unwrap().layers[0].width;
            let mut glyph = font.glyph_mut("y")?;
            glyph.layers[0].shapes.push(Shape::Component(Component::new("n", 0.0, 0.0)));
            glyph.layers[0].width = width;
            Ok(())
        })
        .unwrap();
        t.frames(3);
        pick(&mut t, "Add Master", row);
        let font = t.app.session.font().unwrap();
        let more = |name: &str| {
            let layers = &font.glyph(name).unwrap().layers;
            layers[1].width - layers[0].width
        };
        let by = more("n");
        assert_eq!(by > 0.0, row.starts_with("Heavier"), "{row}: {by}");
        assert_eq!([more("one"), more("eight"), more("y")], [by; 3], "{row}");
        assert_eq!([more("mark"), more("space")], [0.0; 2], "{row}");
        assert!(font.glyphs.iter().all(|g| g.layers.iter().all(|l| l.width >= 0.0)), "{row}");
        let reach = |i: usize| craft::behavior::kurbo::Shape::bounding_box(&font.outline_of(font.glyph("y").unwrap(), &font.masters[i].id).unwrap());
        assert_eq!(reach(0).x0, reach(1).x0, "{row}: what is built of n stands where it stood");
    }
}

/// A font with one width for every letter is offered no weight that breaks it.
#[test]
fn a_second_weight_of_a_font_with_one_width_keeps_it() {
    let mut t = one_drawing();
    t.app.session.execute("font.customParameters.set", &json!({"scope": "font", "name": "isFixedPitch", "value": true, "addMissing": true})).unwrap();
    t.frames(3);
    click(&mut t, "Add Master");
    let all = t.ok("ui.elements", json!({"prefix": "Heavier", "limit": 100}));
    let rows: Vec<&str> = all["elements"].as_array().unwrap().iter().filter_map(|e| e["label"].as_str()).collect();
    assert_eq!(rows, ["Heavier: Bold, every letter as wide as before"]);
}

/// The map ends before the drawings do: the new one goes past the last drawing, and not between the two.
#[test]
fn a_weight_beyond_the_drawings_is_beyond_them_whatever_the_map_says() {
    for (drawn, row, at) in [([80.0, 190.0], "Heavier", 204.0), ([40.0, 150.0], "Lighter", 26.0)] {
        let mut t = started();
        t.app.session.execute("font.instance.remove", &json!({"instances": [0]})).unwrap();
        for (index, place) in drawn.into_iter().enumerate() {
            t.app.session.execute("font.master.set", &json!({"masters": [{"index": index}], "axes": {"wght": place}})).unwrap();
        }
        let map = json!({"scope": "font", "name": "Axis Mappings", "value": {"wght": {"400": 80, "700": 150}}, "addMissing": true});
        t.app.session.execute("font.customParameters.set", &map).unwrap();
        go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
        pick(&mut t, "Add Master", row);
        let font = t.app.session.font().unwrap();
        assert_eq!(font.masters[2].location.design(&font.axes, 0), at, "{row}");
        assert!(glyphcraft_engine::interp::designspace::axis_faults(font).is_empty(), "{row}");
    }
}

/// The axis says 700 where the font has 710, as in Oswald, and goes on beyond its ends at the same pace.
#[test]
fn a_second_weight_stands_at_the_number_one_picked() {
    for (drawn, row, at, user) in
        [(400.0, "Heavier: Bold", 710.0, 700.0), (400.0, "Lighter: Light", 275.0, 300.0), (710.0, "Heavier: ExtraBold", 819.0, 800.0)]
    {
        let mut t = started();
        for (command, params) in [
            ("font.instance.remove", json!({"instances": [0]})),
            ("font.master.remove", json!({"masters": [1]})),
            ("font.master.set", json!({"masters": [{"index": 0}], "axes": {"wght": drawn}})),
        ] {
            t.app.session.execute(command, &params).unwrap();
        }
        let map = json!({"wght": {"300": 275, "400": 400, "700": 710}});
        let map = json!({"scope": "font", "name": "Axis Mappings", "value": map, "addMissing": true});
        t.app.session.execute("font.customParameters.set", &map).unwrap();
        go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
        pick(&mut t, "Add Master", row);
        let font = t.app.session.font().unwrap();
        let new = font.masters[1].location.design(&font.axes, 0);
        assert_eq!((new, glyphcraft_model::axes::mapping(font, 0).to_user(new)), (at, user), "{row}");
        assert!(glyphcraft_engine::interp::designspace::axis_faults(font).is_empty(), "{row}");
    }
}

/// Also a letter with two stems, one that is built of it, and h, whose left side follows n.
#[test]
fn a_second_weight_keeps_every_width_where_one_asks_for_it() {
    for (button, thicker) in [("Heavier: Bold, every letter", true), ("Lighter: Light, every letter", false)] {
        let mut t = one_drawing();
        let s = &mut t.app.session;
        for x in [50, 300] {
            s.execute("path.addRectangle", &json!({"glyph": "u", "x": x, "y": 0, "width": 60, "height": 500})).unwrap();
        }
        s.execute("spacing.setWidth", &json!({"glyphs": ["u"], "value": 410})).unwrap();
        s.edit("a part", |font| {
            let mut glyph = font.glyph_mut("y")?;
            glyph.layers[0].shapes.push(Shape::Component(Component::new("u", 0.0, 0.0)));
            glyph.layers[0].width = 410.0;
            Ok(())
        })
        .unwrap();
        t.frames(3);
        pick(&mut t, "Add Master", button);
        let font = t.app.session.font().unwrap().clone();
        let widths = |i: usize| font.glyphs.iter().map(|g| (g.name.clone(), g.layer(&font.masters[i].id).unwrap().width)).collect::<Vec<_>>();
        assert_eq!(widths(0), widths(1), "{button}");
        // From the left of the first stem to the right of the second.
        let reach =
            |i: usize| craft::behavior::kurbo::Shape::bounding_box(&font.outline_of(font.glyph("u").unwrap(), &font.masters[i].id).unwrap()).width();
        assert_eq!(reach(1) > reach(0), thicker, "{button}: its strokes changed");
    }
}

/// The check of the finished font wants the weights of a family to rise in its list of styles.
#[test]
fn styles_stand_in_order_of_weight_however_they_are_added() {
    let from_list = |button: &str, kind: &str| {
        let mut t = list(if button == "Add Instance" { "styles" } else { "masters" }, 0);
        pick(&mut t, button, kind);
        t
    };
    let from_one = |kind: &str| {
        let mut t = one_drawing();
        pick(&mut t, "Add Master", kind);
        t
    };
    let any_place = || {
        let mut t = weights(0);
        click(&mut t, "Any position");
        enter(&mut t, "Position on the axis", "300");
        click(&mut t, "Make Instance");
        t
    };
    for (way, t) in [
        ("heavier than the only one", from_one("Heavier: ")),
        ("lighter than the only one", from_one("Lighter: ")),
        ("beyond the heaviest", from_list("Add Master", "Heavier")),
        ("beyond the lightest", from_list("Add Master", "Lighter")),
        ("in between", from_list("Add Instance", "In between")),
        ("of a drawing", from_list("Add Instance", "Here: Regular")),
        ("at any place", any_place()),
    ] {
        let places: Vec<f64> =
            t.app.session.font().unwrap().instances.iter().map(|i| i.location.in_order(&t.app.session.font().unwrap().axes)[0]).collect();
        assert!(places.len() == 2 && places[0] < places[1], "{way}: {places:?}");
    }
}

/// Light is a style at 700, so the one at 300 has no name until the person types it. The field has the keyboard, and Return does
/// nothing while it is empty or says a name of the font.
#[test]
fn a_style_whose_usual_name_is_taken_waits_for_its_name() {
    let light = |font: &Font| font.instances.iter().filter(|i| i.location.design(&font.axes, 0) == 300.0).map(|i| i.name.clone()).collect::<Vec<_>>();
    let from_list = |t: &mut TestApp| pick(t, "Add Instance", "In between: Light\u{2026}");
    let any_place = |t: &mut TestApp| {
        go(t, json!({"place": "weights", "glyph": "n", "view": "letter"}));
        click(t, "Any position");
        enter(t, "Position on the axis", "300");
        click(t, "Make Instance");
    };
    let in_strip = |t: &mut TestApp| {
        go(t, json!({"place": "weights", "glyph": "n", "view": "letter", "axes": {"wght": 300}}));
        click(t, "Add Instance");
    };
    for (way, ask) in [("in the list", &from_list as &dyn Fn(&mut TestApp)), ("at any place", &any_place), ("in the strip", &in_strip)] {
        let mut t = started();
        t.app.session.execute("font.instance.add", &json!({"styleName": "Light", "axes": {"wght": 700}})).unwrap();
        go(&mut t, json!({"place": "weights", "glyph": "n", "weight": 0, "view": "styles"}));
        let before = steps(&t);
        ask(&mut t);
        assert!(shows(&mut t, "Name of the New Instance"), "{way}");
        key(&mut t, "Return", json!({}));
        t.ok("ui.text", json!({"text": "light"}));
        key(&mut t, "Return", json!({}));
        assert!(shows(&mut t, "Name of the New Instance"), "{way}: a name of the font is refused");
        assert_eq!(steps(&t), before, "{way}");
        key(&mut t, "Escape", json!({}));
        assert_eq!((shows(&mut t, "Name of the New Instance"), steps(&t)), (false, before), "{way}: Cancel adds nothing");
        ask(&mut t);
        t.ok("ui.text", json!({"text": "Book"}));
        key(&mut t, "Return", json!({}));
        t.frames(3);
        assert!(!shows(&mut t, "Name of the New Instance"), "{way}");
        assert_eq!((light(t.app.session.font().unwrap()), steps(&t)), (vec!["Book".to_string()], before + 1), "{way}");
        let class = t.app.session.execute("font.instance.list", &json!({})).unwrap();
        let class = class["instances"].as_array().unwrap().iter().find(|i| i["name"] == "Book").unwrap()["weightClass"].clone();
        assert_eq!(class.as_f64(), Some(300.0), "{way}");
    }
}

/// Regular is a drawing without a style, and Medium has one: the button in the strip takes the name of the drawing and asks nothing.
/// The strip is there beside a letter; the screen with the lists has the axes on its map.
#[test]
fn a_drawing_becomes_a_style_under_its_own_name() {
    let mut t = list("letter", 0);
    let before = steps(&t);
    click(&mut t, "Add Instance");
    let font = t.app.session.font().unwrap();
    let styles: Vec<_> = font.instances.iter().map(|i| (i.name.clone(), i.location.design(&font.axes, 0))).collect();
    assert_eq!(styles, [("Regular".to_string(), 100.0), ("Medium".to_string(), 500.0)]);
    assert_eq!(steps(&t), before + 1);
    let last = t.app.session.active().unwrap().history.undo.last().unwrap().label.clone();
    assert_eq!(&*last, "Add Regular");
}

/// A style that is called Regular already lies at another place: the name of the drawing is left open, and nothing is added
/// until the person has typed one.
#[test]
fn a_drawing_whose_name_a_style_has_waits_for_a_name() {
    let mut t = started();
    t.app.session.execute("font.instance.add", &json!({"styleName": "Regular", "axes": {"wght": 700}})).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "n", "weight": 0, "view": "letter"}));
    let before = steps(&t);
    click(&mut t, "Add Instance");
    assert_eq!((shows(&mut t, "Name of the New Instance"), steps(&t)), (true, before));
    t.ok("ui.text", json!({"text": "Book"}));
    key(&mut t, "Return", json!({}));
    t.frames(3);
    let styles: Vec<_> =
        t.app.session.font().unwrap().instances.iter().map(|i| (i.name.clone(), i.location.design(&t.app.session.font().unwrap().axes, 0))).collect();
    assert!(styles.contains(&("Book".to_string(), 100.0)), "{styles:?}");
}

/// Light is a style at 700, and Regular, Medium and Bold are there: the other usual weights between the masters get a style.
#[test]
fn styles_from_the_axes_never_share_a_name() {
    let mut t = started();
    t.app.session.execute("font.instance.add", &json!({"styleName": "Light", "axes": {"wght": 700}})).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "n", "weight": 0, "view": "styles"}));
    pick(&mut t, "Panel Menu", "Create Instances from Axes");
    let mut names: Vec<String> = t.app.session.font().unwrap().instances.iter().map(|i| i.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["Bold", "ExtraBold", "ExtraLight", "Light", "Medium", "Regular", "SemiBold"]);
}

/// Until its first style a font writes every drawing, and after it only styles.
#[test]
fn the_first_style_of_a_font_brings_one_for_every_drawing() {
    let mut t = started();
    t.app.session.execute("font.instance.remove", &json!({"instances": [0]})).unwrap();
    go(&mut t, json!({"place": "weights", "glyph": "n", "weight": 0, "view": "styles"}));
    let before = steps(&t);
    pick(&mut t, "Add Instance", "In between");
    let styles: Vec<_> = t
        .app
        .session
        .font()
        .unwrap()
        .instances
        .iter()
        .map(|i| (i.name.clone(), i.location.in_order(&t.app.session.font().unwrap().axes)[0]))
        .collect();
    assert_eq!(styles, [("Regular".to_string(), 100.0), ("Medium".to_string(), 500.0), ("Bold".to_string(), 900.0)]);
    assert_eq!(steps(&t), before + 1);
}

/// Narrow has one drawing: the Bold calculated there becomes a style, and so does a drawing that has none.
#[test]
fn a_place_without_a_style_is_made_one() {
    let mut t = started();
    t.app.session = two_axes();
    t.app.session.execute("font.master.remove", &json!({"masters": [{"id": "m04"}]})).unwrap();
    t.frames(3);
    go(&mut t, json!({"place": "weights", "glyph": "n", "axes": {"wdth": 75}, "weight": 2}));
    click(&mut t, "Make Instance");
    go(&mut t, json!({"place": "weights", "view": "masters"}));
    click(&mut t, "Master Narrow Regular");
    go(&mut t, json!({"place": "weights", "view": "styles"}));
    pick(&mut t, "Add Instance", "Here: Narrow Regular");
    let styles: Vec<_> = t
        .app
        .session
        .font()
        .unwrap()
        .instances
        .iter()
        .skip(1)
        .map(|i| (i.name.clone(), i.location.in_order(&t.app.session.font().unwrap().axes).into_owned()))
        .collect();
    assert_eq!(styles, [("Narrow Regular".to_string(), vec![100.0, 75.0]), ("Narrow Bold".to_string(), vec![900.0, 75.0])]);
}

#[test]
fn a_font_with_one_weight_gets_a_second_one() {
    let mut t = one_drawing();
    let before = steps(&t);
    pick(&mut t, "Add Master", "Heavier: Bold");
    let font = t.app.session.font().unwrap().clone();
    assert_eq!(font.axes.iter().map(|a| a.tag.as_str()).collect::<Vec<_>>(), ["wght"]);
    assert_eq!((font.masters.len(), font.instances.len()), (2, 2));
    assert_eq!(font.masters[1].name, "Bold");
    assert!(font.masters[1].location.in_order(&font.axes)[0] > font.masters[0].location.in_order(&font.axes)[0]);
    assert_ne!(sides(&t, "n", 0), sides(&t, "n", 1), "its strokes are thicker");
    assert_eq!(steps(&t), before + 1);
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["weight"], json!(1), "the new weight is held");
}

/// The styles of a font by name and place.
fn styles_at(t: &TestApp) -> Vec<(String, f64)> {
    t.app.session.font().unwrap().instances.iter().map(|i| (i.name.clone(), i.location.design(&t.app.session.font().unwrap().axes, 0))).collect()
}

/// The only drawing lies at 90, and a style says that Bold is 700 at 170: the new drawing is that Bold, and no second one comes.
#[test]
fn a_heavier_weight_is_the_style_that_stands_there() {
    let mut t = started();
    for (command, params) in [
        ("font.instance.remove", json!({"instances": [0]})),
        ("font.master.remove", json!({"masters": [1]})),
        ("font.master.set", json!({"masters": [{"index": 0}], "axes": {"wght": 90}})),
        ("font.instance.add", json!({"styleName": "Regular", "axes": {"wght": 90}, "weightClass": 400})),
        ("font.instance.add", json!({"styleName": "Fat", "axes": {"wght": 170}, "weightClass": 700})),
    ] {
        t.app.session.execute(command, &params).unwrap();
    }
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
    let (before, styles) = (steps(&t), styles_at(&t));
    pick(&mut t, "Add Master", "Heavier: Fat");
    let font = t.app.session.font().unwrap().clone();
    assert_eq!((font.masters.len(), font.masters[1].name.as_str(), font.masters[1].location.design(&font.axes, 0)), (2, "Fat", 170.0));
    assert_eq!((styles_at(&t), steps(&t)), (styles, before + 1));
    assert_ne!(sides(&t, "n", 0), sides(&t, "n", 1), "its strokes are thicker");
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["weight"], json!(1), "the new weight is held");
    assert!(said(&mut t).to_string().contains("Fat was a calculated instance. It has its own master now."), "{}", said(&mut t));
}

/// Beyond several drawings too; a style of another width is another one.
#[test]
fn a_weight_beyond_the_drawings_is_the_style_that_stands_there() {
    let mut t = started();
    t.app.session = two_axes();
    t.app.session.execute("font.instance.remove", &json!({"instances": [0]})).unwrap();
    for (name, wdth) in [("Narrow Extra", 75), ("Extra", 100)] {
        let params = json!({"styleName": name, "axes": {"wght": 1000, "wdth": wdth}, "weightClass": 1000});
        t.app.session.execute("font.instance.add", &params).unwrap();
    }
    t.frames(3);
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
    let styles = styles_at(&t);
    pick(&mut t, "Add Master", "Heavier: Extra");
    let font = t.app.session.font().unwrap().clone();
    let new = font.masters.last().unwrap();
    assert_eq!((font.masters.len(), new.name.as_str(), new.location.in_order(&font.axes).into_owned()), (5, "Extra", vec![1000.0, 100.0]));
    assert_eq!(styles_at(&t), styles);
}

/// The font's own map ends at its last drawing: 400 lies at 80 and 700 at 150. A style past it keeps the number it states, and
/// the map gets that one; one that states another number is another weight, wherever the map would take it.
#[test]
fn a_style_past_the_end_of_the_map_has_the_number_it_states() {
    use glyphcraft_model::axes::mapping_parameter;
    for (style, class, at, offered, styles) in [("Fat", 800, 173.0, "Heavier: Fat", 1), ("Black", 900, 250.0, "Heavier: ExtraBold", 2)] {
        let mut t = started();
        for (command, params) in [
            ("font.instance.remove", json!({"instances": [0]})),
            ("font.master.set", json!({"masters": [{"index": 0}], "axes": {"wght": 80}})),
            ("font.master.set", json!({"masters": [{"index": 1}], "axes": {"wght": 150}})),
            (
                "font.customParameters.set",
                json!({"scope": "font", "name": "Axis Mappings", "value": {"wght": {"400": 80, "700": 150}}, "addMissing": true}),
            ),
            ("font.instance.add", json!({"styleName": style, "axes": {"wght": at}, "weightClass": class})),
        ] {
            t.app.session.execute(command, &params).unwrap();
        }
        assert_eq!(mapping_parameter(t.app.session.font().unwrap(), "wght").unwrap(), [(400.0, 80.0), (700.0, 150.0)]);
        go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
        pick(&mut t, "Add Master", offered);
        let font = t.app.session.font().unwrap().clone();
        assert_eq!(mapping_parameter(&font, "wght").unwrap(), [(400.0, 80.0), (700.0, 150.0), (800.0, 173.0)], "{style}");
        assert_eq!((font.masters.len(), font.masters[2].location.design(&font.axes, 0), font.instances.len()), (3, 173.0, styles), "{style}");
    }
}

/// The stems of n are 100 units thick, 100 apart and 50 from either side. Bold would be 73 units thicker, and only 27 would be
/// left of the counter.
#[test]
fn a_bold_leaves_the_counter_of_a_narrow_letter_open() {
    let mut t = one_drawing();
    let corners = [(50, 0), (150, 0), (150, 400), (250, 400), (250, 0), (350, 0), (350, 500), (50, 500)];
    t.app
        .session
        .edit("stems", |font| {
            let layer = &mut font.glyph_mut("n")?.layers[0];
            let nodes = corners.map(|(x, y)| Node::new(f64::from(x), f64::from(y), NodeKind::Line));
            layer.shapes = vec![Shape::Path(Path::new(true, nodes.to_vec()))];
            layer.width = 400.0;
            Ok(())
        })
        .unwrap();
    t.frames(3);
    pick(&mut t, "Add Master", "Heavier: Bold");
    let font = t.app.session.font().unwrap().clone();
    let layer = &font.glyph("n").unwrap().layers[1];
    let [Shape::Path(path)] = layer.shapes.as_slice() else { panic!("{:?}", layer.shapes) };
    let mut edges: Vec<f64> = path.nodes.iter().map(|n| n.x).collect();
    edges.sort_by(f64::total_cmp);
    edges.dedup();
    assert_eq!((edges, layer.width), (vec![50.0, 190.0, 250.0, 390.0], 440.0));
}

#[test]
fn a_weight_beyond_the_drawings_blends_with_them() {
    let mut t = list("masters", 0);
    let before = steps(&t);
    pick(&mut t, "Add Master", "Heavier");
    let font = t.app.session.font().unwrap().clone();
    assert_eq!((font.masters.len(), font.instances.len(), steps(&t)), (3, 2, before + 1));
    assert!(font.masters[2].location.in_order(&font.axes)[0] > 900.0);
    let shapes = |glyph: &str| font.glyph(glyph).unwrap().layers.iter().map(|l| l.shapes.len()).collect::<Vec<_>>();
    assert_eq!(shapes("n"), [1, 1, 1]);
}

/// The row shows 40 weights of the 60 here, and the new style is not among them.
#[test]
fn a_style_that_the_row_leaves_out_is_gone_to_once_it_is_added() {
    let at: Vec<[f64; 1]> = (0..60).map(|i| [100.0 + 10.0 * f64::from(i)]).collect();
    let at: Vec<&[f64]> = at.iter().map(|at| at.as_slice()).collect();
    let mut t = started();
    t.app.session = font_at(&["wght"], &at);
    t.frames(2);
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
    let mut places = t.app.places.take().unwrap();
    places.with(&mut t.app, false, |_, cx| {
        assert!(cx.view.doc.weights.iter().all(|w| w.location[0] < 655.0));
        let command = CommandRef::with_params("font.instance.add", json!({"styleName": "Between", "axes": {"wght": 655}}));
        cx.run_then("", command, Then::Hold(0));
    });
    t.app.places = Some(places);
    t.frames(4);
    let mut places = t.app.places.take().unwrap();
    let stand = places.with(&mut t.app, false, |_, cx| cx.stand()).unwrap();
    assert_eq!(stand.values(), [655.0]);
}

/// A zoom is done when the command returns, once, and is not kept for a glyph or a view that comes later.
#[test]
fn a_zoom_is_for_the_glyph_that_shows_and_for_no_other() {
    let mut t = started();
    t.beside(Some(("weights", Beside::Right)));
    t.frames(3);
    let view = put(&mut t, Weights { mode: Mode::Letter, ..Weights::default() });
    let ask = |t: &mut TestApp, what: Move| {
        assert!(pass(t, |cx| view.borrow_mut().view(what, cx).is_ok()), "{what:?}");
        let zoom = view.borrow().zoom;
        t.frames(2);
        assert_eq!(view.borrow().zoom, zoom, "{what:?} is done once");
        zoom
    };
    let one = Move::In.factor().unwrap();
    assert_eq!((ask(&mut t, Move::In), ask(&mut t, Move::Back)), (one, 1.0));
    ask(&mut t, Move::In);
    view.borrow_mut().mode = Mode::Word;
    assert_eq!(ask(&mut t, Move::In), one, "another view begins at the usual size");
    ask(&mut t, Move::Back);
    t.app
        .session
        .edit("no glyphs", |font| {
            font.glyphs = Default::default();
            Ok(())
        })
        .unwrap();
    t.frames(2);
    assert_eq!(pass(&mut t, |cx| view.borrow_mut().view(Move::In, cx)), Err(Off::NoLetter));
    assert_eq!(view.borrow().zoom, 1.0);
    t.ok("engine.execute", json!({"command": "edit.undo", "params": {}}));
    t.frames(3);
    assert_eq!(view.borrow().zoom, 1.0);
}

#[test]
fn the_weight_axis_goes_with_its_styles() {
    let mut t = list("axes", 1);
    let before = steps(&t);
    click(&mut t, "Weight");
    click(&mut t, "Delete Axis");
    let font = t.app.session.font().unwrap();
    assert_eq!((font.axes.len(), font.masters.len(), font.instances.len()), (0, 1, 0));
    // n, o, h, H and the box of `.notdef` were drawn in Bold.
    assert!(said(&mut t).to_string().contains("5 drawings of Bold deleted. Press Undo to restore."));
    assert_eq!(steps(&t), before + 1);
}

#[test]
fn the_columns_move_and_zoom_together_and_a_side_is_taken_where_it_is_now() {
    let mut t = weights(0);
    let (before, left) = (steps(&t), sides(&t, "n", 0).0);
    let paper = rect(&mut t, "Paper");
    // The left side of the first column, by the pointer that says one can take it; seven points around it do.
    let mut side = pos2(paper.left() + 12.0, paper.center().y);
    while hover(&mut t, side) != CursorIcon::ResizeHorizontal {
        side.x += 3.0;
        assert!(side.x < paper.center().x, "no side on {paper:?}");
    }
    side.x += 6.0;

    let by = vec2(30.0, 20.0);
    swipe(&mut t, side, by);
    assert_eq!((hover(&mut t, side), hover(&mut t, side + by)), (CursorIcon::Default, CursorIcon::ResizeHorizontal));
    pinch(&mut t, side + by, 1.5);
    assert_eq!(hover(&mut t, side + by), CursorIcon::ResizeHorizontal, "the point under the pointer stays");
    drag_with_space(&mut t, side + by, side + by + vec2(40.0, 0.0));
    assert_eq!(hover(&mut t, side + by + vec2(40.0, 0.0)), CursorIcon::ResizeHorizontal);
    chord(&mut t, "0");
    assert_eq!(hover(&mut t, side), CursorIcon::ResizeHorizontal, "back at the usual view");
    assert_eq!((steps(&t), sides(&t, "n", 0).0), (before, left));

    swipe(&mut t, side, by);
    drag(&mut t, PointerButton::Primary, side + by, side + by - vec2(20.0, 0.0));
    assert!(sides(&t, "n", 0).0 > left, "{} {left}", sides(&t, "n", 0).0);
    assert_eq!(steps(&t), before + 1);
}

#[test]
fn a_click_in_a_word_that_was_moved_takes_the_letter_under_the_pointer() {
    let mut t = weights(0);
    click(&mut t, "A word");
    let paper = rect(&mut t, "Paper");
    let held = |t: &mut TestApp, x: f32| {
        t.ok("ui.click", json!({"x": x, "y": paper.top() + 60.0}));
        // Two quick clicks at one place open the letter in Edit.
        t.frames(30);
        t.ok("ui.inspect", json!({}))["places"]["first"]["glyph"].as_str().unwrap().to_string()
    };
    // The word is h, n and o, behind the name of the weight.
    let mut x = paper.left() + 155.0;
    assert_eq!(held(&mut t, x), "h");
    while held(&mut t, x) == "h" {
        x += 6.0;
    }
    let before = steps(&t);
    x += 6.0;
    swipe(&mut t, pos2(x, paper.top() + 60.0), vec2(40.0, 0.0));
    assert_eq!((held(&mut t, x), held(&mut t, x + 40.0)), ("h".to_string(), "n".to_string()));
    chord(&mut t, "0");
    assert_eq!((held(&mut t, x), steps(&t)), ("n".to_string(), before));
}

/// A master of another width is held, and the next place opens it.
#[test]
fn a_master_of_another_width_is_the_drawing_that_opens_from_its_row() {
    let mut t = started();
    t.app.session = two_axes();
    t.frames(3);
    go(&mut t, json!({"place": "weights", "glyph": "n", "weight": 0, "view": "masters"}));
    let held = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        (places.first.place, places.view_of(&t.app.view.state, false).unwrap().weight().unwrap().drawn.clone())
    };
    click(&mut t, "Master Narrow Regular");
    assert_eq!(held(&t), ("weights", Some("m03".into())));
    key(&mut t, "D", json!({}));
    t.frames(3);
    assert_eq!(held(&t), ("edit", Some("m03".into())));
}

/// The text of the screen follows the typing, before it is entered.
#[test]
fn the_sample_text_follows_the_typing() {
    let mut t = started();
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "masters"}));
    click(&mut t, "Sample text");
    t.ok("ui.text", json!({"text": "hon"}));
    t.frames(3);
    let kept = t.app.places.as_ref().unwrap().stored_value()["work"]["weights.text"].to_string();
    assert!(kept.contains("hon"), "{kept}");
}

/// A master gets another place in its list by dragging and by ⌥↑ ⌥↓. It is found by its id, each move is one step in Undo,
/// and it stays selected.
#[test]
fn masters_are_put_in_another_order() {
    let mut t = started();
    go(&mut t, json!({"place": "weights", "view": "masters"}));
    let (first, second) = ("m01".to_string(), "m02".to_string());
    let before = (masters(&t.app.session), steps(&t));
    assert_eq!(before.0, [first.clone(), second.clone()]);
    let (from, to) = (row(&mut t, "Bold"), row(&mut t, "Regular"));
    drag(&mut t, PointerButton::Primary, from.center(), pos2(to.center().x, to.top() + 2.0));
    t.frames(4);
    assert_eq!((masters(&t.app.session), steps(&t)), (vec![second.clone(), first.clone()], before.1 + 1));
    // The dragged one is selected: the key moves it back.
    key(&mut t, "ArrowDown", json!({"alt": true}));
    t.frames(4);
    assert_eq!((masters(&t.app.session), steps(&t)), (before.0.clone(), before.1 + 2));
    // At the end of the list it stays.
    key(&mut t, "ArrowDown", json!({"alt": true}));
    assert_eq!((masters(&t.app.session), steps(&t)), (before.0.clone(), before.1 + 2));
    key(&mut t, "ArrowUp", json!({"alt": true}));
    assert_eq!(masters(&t.app.session), [second, first]);
    t.app.session.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(masters(&t.app.session), before.0);
}

/// The dialog offers what is different between the two masters, and copies what stays switched on in one step.
#[test]
fn the_selected_master_gets_the_values_of_another_one() {
    let mut t = list("masters", 2);
    t.app
        .session
        .edit("values", |font| {
            let height = font.metrics.first().unwrap().id;
            let masters = Arc::make_mut(&mut font.masters);
            for (master, at) in masters.iter_mut().zip([700.0, 730.0]) {
                master.metric_values.put(&font.metrics, height, MetricValue { pos: at, over: 0.0 });
            }
            masters[0].zones = vec![AlignmentZone { pos: 300.0, size: 12.0 }];
            Ok(())
        })
        .unwrap();
    t.frames(2);
    let before = steps(&t);
    pick(&mut t, "Panel Menu", "Copy Values from Master…");
    assert!(shows(&mut t, "Heights and overshoots") && !shows(&mut t, "Italic angle"));
    click(&mut t, "Other zones");
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let copy = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Copy").unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": copy}));
    t.frames(4);
    let font = t.app.session.font().unwrap();
    assert_eq!(font.masters[1].metric_values, font.masters[0].metric_values);
    assert!(font.masters[1].zones.is_empty());
    assert_eq!(steps(&t), before + 1);
}
