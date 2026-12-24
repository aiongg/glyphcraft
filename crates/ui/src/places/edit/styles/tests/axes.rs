//! The page Axes.

use egui::{PointerButton, vec2};
use glyphcraft_model::Font;
use serde_json::json;

use super::panel;
use crate::places::testing::{drag, enter, press, rect, scroll_to, steps};
use crate::testing::TestApp;

fn font(t: &TestApp) -> &Font {
    t.app.session.font().unwrap()
}

/// Where the weight one holds lies on the axes.
fn held(t: &TestApp) -> Vec<f64> {
    let places = t.app.places.as_ref().unwrap();
    places.doc.as_ref().unwrap().weights[places.first.focus.weight].location.clone()
}

#[test]
fn a_dot_pressed_on_the_map_holds_that_place() {
    let mut t = panel("axes");
    let before = steps(&t);
    press(&mut t, "Narrow Bold on map");
    assert_eq!(held(&t), [900.0, 75.0]);
    press(&mut t, "Medium on map");
    assert_eq!(held(&t), [500.0, 100.0]);
    assert_eq!(steps(&t), before, "looking at a place changes nothing");
}

/// The first weight is held, so the drag also has to hold the style it takes before its change begins.
#[test]
fn a_dragged_style_moves_in_one_step_and_nothing_else_does() {
    let mut t = panel("axes");
    let drawings = |t: &TestApp| font(t).masters.iter().map(|m| m.location.clone()).collect::<Vec<_>>();
    let (before, drawn) = (steps(&t), drawings(&t));
    let from = rect(&mut t, "Medium on map").center();
    drag(&mut t, PointerButton::Primary, from, from + vec2(24.0, 0.0));
    t.frames(3);
    let at = font(&t).instances[0].location.clone();
    assert!(at[0] > 500.0 && at[0] < 900.0 && at[0].fract() == 0.0 && at[1] == 100.0, "{at:?}");
    assert_eq!((steps(&t), drawings(&t)), (before + 1, drawn));
    assert_eq!(held(&t), at, "what one moved is held");
    t.ok("engine.execute", json!({"command": "edit.undo", "params": {}}));
    t.frames(3);
    assert_eq!(font(&t).instances[0].location, [500.0, 100.0]);
}

#[test]
fn an_axis_is_hidden_and_goes_to_another_place_and_keeps_its_tag_from_the_others() {
    let mut t = panel("axes");
    scroll_to(&mut t, "Visibility Breadth", "Styles");
    press(&mut t, "Visibility Breadth");
    assert_eq!(font(&t).axes.iter().map(|a| a.hidden).collect::<Vec<_>>(), [false, true]);

    let before = steps(&t);
    enter(&mut t, "Tag Weight", "wdth");
    enter(&mut t, "Tag Weight", "wg");
    assert_eq!((font(&t).axes[0].tag.as_str(), steps(&t)), ("wght", before), "a tag in use, and one too short");

    let (first, second) = (rect(&mut t, "Visibility Weight"), rect(&mut t, "Visibility Breadth"));
    let across = vec2(24.0, 0.0);
    drag(&mut t, PointerButton::Primary, second.right_center() + across, first.right_top() + across + vec2(0.0, 2.0));
    t.frames(3);
    assert_eq!(font(&t).axes.iter().map(|a| a.tag.as_str()).collect::<Vec<_>>(), ["wdth", "wght"]);
    assert_eq!(font(&t).instances[0].location, [100.0, 500.0]);
    assert_eq!(steps(&t), before + 1);
}

/// The drawings there are stand at the text size of the new axis, not at 0.
#[test]
fn a_new_axis_begins_at_its_usual_place() {
    let mut t = panel("axes");
    let before = steps(&t);
    scroll_to(&mut t, "Add axis", "Styles");
    press(&mut t, "Add axis");
    press(&mut t, "Optical size");
    assert_eq!(font(&t).axes[2].tag, "opsz");
    assert!(font(&t).masters.iter().map(|m| &m.location).chain(font(&t).instances.iter().map(|i| &i.location)).all(|at| at[2] == 12.0));
    assert_eq!(steps(&t), before + 1);
}
