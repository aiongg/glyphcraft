//! The page Heights.

use glyphcraft_model::metric;

use super::panel;
use crate::places::testing::{enter, found, press, steps};
use crate::testing::TestApp;

/// The x-height of every drawing: Light and Bold, then the narrow ones, which stand outside the row.
fn x_heights(t: &TestApp) -> Vec<f64> {
    let font = t.app.session.font().unwrap();
    font.masters.iter().map(|m| font.metric(m, metric::X_HEIGHT).unwrap().pos).collect()
}

#[test]
fn a_height_goes_to_one_drawing_or_to_every_one_of_the_row() {
    let mut t = panel("heights");
    let (before, first) = (x_heights(&t), steps(&t));
    enter(&mut t, "Height: x-height", "480");
    assert_eq!(x_heights(&t), [480.0, before[1], before[2], before[3]]);
    press(&mut t, "Every weight");
    let mixed = format!("480–{}", before[1]);
    assert!(found(&mut t, &mixed).is_some(), "drawings that differ show their range");
    enter(&mut t, "Height: x-height", "510");
    assert_eq!(x_heights(&t), [510.0, 510.0, before[2], before[3]]);
    assert_eq!(steps(&t), first + 2, "one step for one drawing and one for all");
}

#[test]
fn the_name_on_the_canvas_opens_the_field_of_its_height() {
    let mut t = panel("list");
    assert!(found(&mut t, "Height: x-height").is_none());
    press(&mut t, "x-height");
    t.frames(4);
    t.ok("ui.text", serde_json::json!({"text": "490"}));
    t.ok("ui.key", serde_json::json!({"key": "Return"}));
    t.frames(3);
    assert_eq!(x_heights(&t)[0], 490.0, "the field had the keyboard and its number was chosen");
}
