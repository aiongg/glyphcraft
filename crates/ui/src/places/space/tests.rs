//! Space, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use serde_json::json;

use crate::places::testing::{chord, element, enter, go, keep, kept, key, press, sides, started, steps, window};
use crate::testing::TestApp;

#[test]
fn a_run_of_arrows_moves_the_side_and_its_followers_as_one_step() {
    let mut t = window();
    let (n, h, before) = (sides(&t, "n", 0), sides(&t, "h", 0), steps(&t));
    let bold = sides(&t, "n", 1);
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowLeft", json!({"shift": true}));
    key(&mut t, "Tab", json!({}));
    // One unit, then five: the left side moves out, so the room and the width grow by six.
    assert_eq!(sides(&t, "n", 0), (n.0 + 6.0, n.1 + 6.0));
    assert_eq!(sides(&t, "h", 0), (h.0 + 6.0, h.1 + 6.0), "h follows n");
    assert_eq!(sides(&t, "n", 1), bold, "the other weight stays");
    assert_eq!(steps(&t), before + 1);
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert_eq!((sides(&t, "n", 0), sides(&t, "h", 0)), (n, h));
}

#[test]
fn a_side_that_follows_another_moves_as_far_as_the_presses_say() {
    let mut t = window();
    let (n, h) = (sides(&t, "n", 0), sides(&t, "h", 0));
    go(&mut t, json!({"place": "space", "glyph": "h"}));
    for shift in [false, true, false] {
        key(&mut t, "ArrowLeft", json!({"shift": shift}));
    }
    assert_eq!((sides(&t, "h", 0).0, sides(&t, "n", 0)), (h.0 + 7.0, n));
}

/// The letter held in a place is the choice of a macro being recorded, though the window behind shows another one.
#[test]
fn a_side_moved_while_a_macro_is_recorded_is_the_side_of_the_chosen_letter() {
    let mut t = window();
    t.ok("ui.menu.invoke", json!({"command": "script.recordMacro"}));
    go(&mut t, json!({"place": "space", "glyph": "o"}));
    enter(&mut t, "Left side 40", "70");
    let recording = t.app.session.extensions().recording.clone().unwrap();
    let steps = recording.steps[0].params["steps"].as_array().unwrap();
    assert!(!steps.is_empty() && steps.iter().all(|step| step["params"]["glyphs"] == json!({"$chosen": "glyphs"})), "{:?}", recording.steps);
}

#[test]
fn undo_during_a_run_of_arrows_takes_that_run_back() {
    let mut t = window();
    let (n, before) = (sides(&t, "n", 0), steps(&t));
    key(&mut t, "ArrowLeft", json!({}));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    assert_eq!((sides(&t, "n", 0), steps(&t)), (n, before));
}

#[test]
fn a_weight_between_the_drawings_moves_every_drawing_it_is_made_of() {
    let mut t = window();
    let (light, bold) = (sides(&t, "n", 0), sides(&t, "n", 1));
    go(&mut t, json!({"place": "space", "glyph": "n", "weight": 1}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Tab", json!({}));
    assert_eq!(sides(&t, "n", 0).0, light.0 + 1.0);
    assert_eq!(sides(&t, "n", 1).0, bold.0 + 1.0);
}

#[test]
fn a_typed_number_sets_the_side_and_a_typed_letter_is_followed() {
    let mut t = window();
    enter(&mut t, "Left side 50", "70");
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "h", 0).0), (70.0, 70.0));
    enter(&mut t, "Left side 70", "= o + 5");
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "h", 0).0), (45.0, 45.0), "n follows o, and h goes on following n");
}

#[test]
fn the_undo_key_takes_back_a_run_of_arrows_open_or_done() {
    let mut t = started();
    let (n, before) = (sides(&t, "n", 0), steps(&t));
    key(&mut t, "ArrowLeft", json!({}));
    assert_eq!(sides(&t, "n", 0).0, n.0 + 1.0);
    chord(&mut t, "z");
    assert_eq!((sides(&t, "n", 0), steps(&t)), (n, before), "while the run is open");
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "Tab", json!({}));
    assert_eq!(steps(&t), before + 1);
    chord(&mut t, "z");
    assert_eq!((sides(&t, "n", 0), steps(&t)), (n, before), "after it");
}

/// The window commits the drag for a command; the button still held must not move the side again.
#[test]
fn a_command_during_a_drag_keeps_what_was_dragged_and_the_drag_ends() {
    let mut t = started();
    let (n, before) = (sides(&t, "n", 0).0, steps(&t));
    let id = element(&mut t, "Left side 50");
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let rect = all["elements"].as_array().unwrap().iter().find(|e| e["id"] == json!(id)).unwrap()["rect"].clone();
    let (x, y) = (rect[0].as_f64().unwrap() as f32, rect[1].as_f64().unwrap() as f32 - 60.0);
    let at = |dx: f32| egui::pos2(x + dx, y);
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    t.frame_with(vec![egui::Event::PointerMoved(at(0.0))]);
    t.frame_with(vec![button(at(0.0), true)]);
    for dx in [-8.0, -16.0, -24.0] {
        t.frame_with(vec![egui::Event::PointerMoved(at(dx))]);
    }
    t.frames(2);
    let dragged = sides(&t, "n", 0).0;
    assert!(dragged > n, "the drag shows: {n} {dragged}");
    t.ok("engine.execute", json!({"command": "glyph.setColorLabel", "params": {"glyphs": ["o"], "color": 1}}));
    assert_eq!(steps(&t), before + 2, "the drag and the command");
    for dx in [-32.0, -40.0] {
        t.frame_with(vec![egui::Event::PointerMoved(at(dx))]);
    }
    t.frame_with(vec![button(at(-40.0), false)]);
    t.frames(2);
    assert_eq!((sides(&t, "n", 0).0, steps(&t)), (dragged, before + 2));
}

#[test]
fn the_choice_of_the_words_opens_the_lists_and_is_kept() {
    let mut t = started();
    let picker = element(&mut t, "Words");
    t.ok("ui.click", json!({"element": picker}));
    t.frames(3);
    let edit = element(&mut t, "Edit Lists");
    t.ok("ui.click", json!({"element": edit}));
    t.frames(3);
    assert!(t.app.view.settings.open);
    assert_eq!(t.app.view.settings.section, "wordLists");

    let mut space = super::Space::default();
    crate::places::Place::restore(&mut space, &json!({"words": "pl"}));
    assert_eq!(crate::places::Place::save(&space)["words"], "pl");
    crate::places::Place::restore(&mut space, &json!({"words": 7}));
    assert_eq!(crate::places::Place::save(&space)["words"], "pl", "what cannot be read is left alone");
}

#[test]
fn my_text_is_mine_only_once_it_is_typed() {
    use crate::places::Place;
    let own_of = |space: &super::Space| space.work().into_iter().find(|(part, _)| *part == "space.own").unwrap().1;
    let mut space = super::Space::default();
    assert_eq!(own_of(&space), json!(null), "a word of the font is not saved as typed");
    for (saved, own) in [
        (json!("noh"), json!("noh")),
        (json!(7), json!("noh")),
        (json!("hamburgefonstiv"), json!(null)),
        (json!(""), json!("")),
        (json!(null), json!(null)),
    ] {
        space.take_work("space.own", &saved);
        assert_eq!(own_of(&space), own, "{saved}");
    }
}

#[test]
fn a_first_text_that_goes_into_the_font_and_out_again_is_still_not_typed() {
    let mut t = started();
    press(&mut t, "My text");
    keep(&mut t, "Kept in this font");
    assert_eq!(kept(&t, "space.texts"), json!({"own": "hno"}), "the drawn letters");
    keep(&mut t, "Kept on this computer");
    // It still follows the font: n is empty now.
    t.app
        .session
        .edit("empty n", |font| {
            for layer in &mut font.glyph_mut("n")?.layers {
                layer.shapes.clear();
            }
            Ok(())
        })
        .unwrap();
    t.frames(3);
    keep(&mut t, "Kept in this font");
    assert_eq!(kept(&t, "space.texts"), json!({"own": "ho"}));
}

/// Types `text` over my text and leaves the field.
fn write(t: &mut TestApp, text: &str) {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let field = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Text").unwrap()["id"].clone();
    t.ok("ui.set", json!({"element": field, "value": text}));
    t.frames(4);
}

#[test]
fn my_text_goes_into_the_font_where_typing_is_one_step_and_out_again() {
    let mut t = started();
    press(&mut t, "My text");
    let before = steps(&t);
    write(&mut t, "noh");
    assert_eq!((kept(&t, "space.texts"), steps(&t)), (json!(null), before), "on this computer it is no edit");
    keep(&mut t, "Kept in this font");
    assert_eq!((kept(&t, "space.texts"), steps(&t)), (json!({"own": "noh"}), before + 1));
    write(&mut t, "hoon");
    assert_eq!((kept(&t, "space.texts"), steps(&t)), (json!({"own": "hoon"}), before + 2));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(2);
    assert_eq!(kept(&t, "space.texts"), json!({"own": "noh"}));
    keep(&mut t, "Kept on this computer");
    assert_eq!((kept(&t, "space.texts"), steps(&t)), (json!(null), before + 2), "the last text takes the record with it");
}
