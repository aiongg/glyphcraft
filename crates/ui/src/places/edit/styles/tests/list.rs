//! The page Styles.

use super::panel;
use crate::places::testing::{enter, press, rect, scroll_to, steps, wheel};
use crate::testing::TestApp;

/// Where the held weight lies on the axes, and what is drawn there.
fn held(t: &TestApp) -> (Vec<f64>, Option<String>) {
    let places = t.app.places.as_ref().unwrap();
    let weight = &places.doc.as_ref().unwrap().weights[places.first.focus.weight];
    (weight.location.clone(), weight.drawn.clone())
}

#[test]
fn a_style_of_another_width_is_held_and_the_row_of_weights_goes_there() {
    let mut t = panel("list");
    let before = steps(&t);
    press(&mut t, "Style Narrow Bold");
    assert_eq!(held(&t), (vec![900.0, 75.0], Some("m04".into())));
    press(&mut t, "Style Narrow Regular");
    assert_eq!(held(&t).0, [100.0, 75.0], "the list knows where the row stands");
    press(&mut t, "Style Medium");
    assert_eq!(held(&t), (vec![500.0, 100.0], None));
    assert_eq!(steps(&t), before);
}

#[test]
fn the_held_style_gets_a_name_a_width_class_and_another_place() {
    let mut t = panel("list");
    press(&mut t, "Style Medium");
    let before = steps(&t);
    enter(&mut t, "Name of the style", "Book");
    scroll_to(&mut t, "Width class", "Styles");
    enter(&mut t, "Width class", "3");
    let style = t.app.session.font().unwrap().instances[0].clone();
    assert_eq!(style.name, "Book");
    assert!(style.width_class.is_some());
    assert_eq!(steps(&t), before + 2);
    enter(&mut t, "Width class", "12");
    assert_eq!(steps(&t), before + 2, "there are nine");
    // The rows above are not there while they are out of sight.
    let below = rect(&mut t, "Add a style").center();
    wheel(&mut t, below, 40.0, egui::Modifiers::NONE);
    press(&mut t, "Style Book");
    assert_eq!(held(&t).0, [500.0, 100.0]);
}

#[test]
fn a_heavier_style_and_one_for_a_drawing_are_added_and_held() {
    let mut t = panel("list");
    let before = steps(&t);
    press(&mut t, "Add a style");
    press(&mut t, "Heavier");
    let font = t.app.session.font().unwrap();
    assert_eq!((font.masters.len(), font.instances.len()), (5, 2));
    let (at, drawn) = held(&t);
    assert!(at[0] > 900.0 && at[1] == 100.0 && drawn.is_some(), "{at:?}");
    assert_eq!(steps(&t), before + 1);

    press(&mut t, "Style Narrow Bold");
    press(&mut t, "Add a style");
    press(&mut t, "Here: Narrow Bold");
    let added = t.app.session.font().unwrap().instances.last().unwrap().clone();
    assert_eq!((added.name.as_str(), added.location.as_slice()), ("Narrow Bold", [900.0, 75.0].as_slice()));
    assert_eq!(held(&t).0, [900.0, 75.0]);
    assert_eq!(steps(&t), before + 2);
}
