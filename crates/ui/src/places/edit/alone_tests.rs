//! One glyph alone: how one gets in and out, goes along the line, and what the lines keep meanwhile.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::kurbo::Point;
use egui::{Event, Modifiers, PointerButton, Pos2, pos2, vec2};
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::texts::RECORD;
use crate::canvas::camera::Camera;
use crate::places::testing::{chord, enter, font, font_of, found, go, hover, key, pinch, press, rect, sides, steps};
use crate::testing::TestApp;

const ALT: fn() -> Value = || json!({"alt": true});

fn noted(mut s: Session, text: &str, size: f32) -> Session {
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": text, "size": size}]}})).unwrap();
    s
}

/// Edit over a font that keeps the line `text`, with its first `glyph` held.
fn lines_of(session: Session, text: &str, glyph: &str) -> TestApp {
    let mut t = TestApp::with(noted(session, text, 100.0));
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": glyph, "fit": false}));
    t.frames(4);
    t
}

fn lines(text: &str, glyph: &str) -> TestApp {
    lines_of(font(), text, glyph)
}

/// [`lines`] with the held glyph alone.
fn alone(text: &str, glyph: &str) -> TestApp {
    let mut t = lines(text, glyph);
    switch(&mut t);
    assert!(is_alone(&t));
    t
}

fn switch(t: &mut TestApp) {
    t.ok("ui.menu.invoke", json!({"command": "view.oneGlyph"}));
    t.frames(4);
}

fn is_alone(t: &TestApp) -> bool {
    t.app.places.as_ref().unwrap().one_glyph().unwrap()
}

fn held(t: &TestApp) -> String {
    t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false).to_string()
}

fn written(t: &TestApp) -> String {
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    let texts = state["texts"]["texts"].as_array().unwrap().clone();
    texts.iter().map(|text| text["text"].as_str().unwrap()).collect::<Vec<_>>().join("|")
}

/// Where a point of the held letter stands on the screen.
fn on_screen(t: &TestApp, x: f64, y: f64) -> Pos2 {
    let top = t.app.models.canvas.glyph.as_ref().unwrap().ascender;
    Camera::new(t.app.view.canvas, top).to_screen(Point::new(x, y))
}

fn zoom(t: &TestApp) -> f64 {
    t.app.view.canvas.zoom
}

fn click(t: &mut TestApp, at: Pos2, count: u32) {
    t.ok("ui.click", json!({"x": at.x, "y": at.y, "count": count}));
    t.frames(4);
}

/// On the paper, beside the field of any letter that shows alone and off the row at the top.
fn beside(t: &TestApp) -> Pos2 {
    let paper = t.app.view.canvas.rect;
    pos2(paper.left() + 60.0, paper.center().y)
}

/// Presses a glyph in the panel Glyphs. The row over the canvas has the same names.
pub(super) fn pick(t: &mut TestApp, name: &str) {
    let paper = t.app.view.canvas.rect;
    let all = t.ok("ui.elements", json!({"prefix": name}));
    let side = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap_or(f64::NAN) as f32;
    let at = |e: &Value| pos2((side(e, 0) + side(e, 2)) / 2.0, (side(e, 1) + side(e, 3)) / 2.0);
    let outside = |e: &&Value| e["label"] == name && at(e).x.is_finite() && !paper.contains(at(e));
    let id = all["elements"].as_array().unwrap().iter().find(outside).unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Where the held letter stands and how large, to compare two moments.
fn stands(t: &TestApp) -> (Pos2, f64) {
    (on_screen(t, 0.0, 0.0), zoom(t))
}

fn same(a: (Pos2, f64), b: (Pos2, f64)) -> bool {
    a.0.distance(b.0) < 1.5 && (a.1 / b.1 - 1.0).abs() < 0.001
}

#[test]
fn a_double_click_opens_a_glyph_and_one_beside_it_leads_back() {
    let mut t = lines("no", "n");
    let before = stands(&t);
    // The black of o, in the room behind n (480 wide).
    let at = on_screen(&t, 700.0, 250.0);
    click(&mut t, at, 2);
    assert!(is_alone(&t));
    assert_eq!((held(&t).as_str(), written(&t).as_str()), ("o", "no"));
    assert!(zoom(&t) > 2.0 * before.1, "it is fitted: {} from {}", zoom(&t), before.1);
    let font_steps = steps(&t);

    let out = beside(&t);
    click(&mut t, out, 1);
    assert!(is_alone(&t), "one click only lets go");
    t.frames(40);
    click(&mut t, out, 2);
    assert!(!is_alone(&t));
    assert_eq!((held(&t).as_str(), written(&t).as_str(), steps(&t)), ("o", "no", font_steps));
    assert!((zoom(&t) / before.1 - 1.0).abs() < 0.001, "the lines have their zoom again");
}

/// A slow pass can hold both clicks: then the glyph that wasn't selected opens all the same.
#[test]
fn both_clicks_in_one_pass_open_another_glyph() {
    let mut t = lines("no", "n");
    let pos = on_screen(&t, 700.0, 250.0);
    let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(pos)]);
    t.frame_with(vec![button(true), button(false), button(true), button(false)]);
    t.frames(6);
    assert_eq!((held(&t).as_str(), is_alone(&t), written(&t).as_str()), ("o", true, "no"));
}

/// The glyph that the first click selects is not open in the next pass, wherever the passes part the two clicks, in its black and
/// in its white.
#[test]
fn two_clicks_open_another_glyph_however_the_passes_part_them() {
    for (text, name, x) in [("no", "o", 700.0), ("nH", "H", 480.0 + 45.0)] {
        for parts in 0..8_u8 {
            let mut t = lines(text, "n");
            let pos = on_screen(&t, x, 250.0);
            t.frame_with(vec![Event::PointerMoved(pos)]);
            let mut pass = Vec::new();
            for nth in 0..4_u8 {
                pass.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: nth % 2 == 0, modifiers: Modifiers::NONE });
                if nth == 3 || parts & (1 << nth) != 0 {
                    t.frame_with(std::mem::take(&mut pass));
                }
            }
            t.frames(6);
            assert_eq!((held(&t).as_str(), is_alone(&t), written(&t).as_str()), (name, true, text), "parted {parts:03b}");
        }
    }
}

/// The second click opens the glyph that the first one selected, whatever node lies there, and changes none.
#[test]
fn a_double_click_on_a_node_of_another_glyph_opens_it_and_leaves_the_node() {
    let mut t = lines("no", "n");
    let shapes = |t: &TestApp| t.app.session.font().unwrap().glyph("o").unwrap().layers[0].shapes.clone();
    let (was, count) = (shapes(&t), steps(&t));
    let at = on_screen(&t, 480.0 + 40.0, 0.0);
    click(&mut t, at, 2);
    assert_eq!((is_alone(&t), held(&t).as_str()), (true, "o"));
    assert_eq!((shapes(&t) == was, steps(&t)), (true, count));
}

#[test]
fn the_lines_come_back_as_they_stood() {
    let mut t = lines("nonoh", "o");
    let before = stands(&t);
    switch(&mut t);
    let fitted = zoom(&t);
    let middle = t.app.view.canvas.rect.center();
    pinch(&mut t, middle, 1.3);
    assert!(zoom(&t) > fitted);
    switch(&mut t);
    assert!(!is_alone(&t) && same(before, stands(&t)), "{before:?} {:?}", stands(&t));
}

/// Escape lets go of the nodes, puts the tool down, goes back to the lines, and only then to anything before that.
#[test]
fn escape_goes_from_the_nodes_over_the_tool_to_the_lines() {
    let mut t = alone("no", "n");
    chord(&mut t, "a");
    assert!(!t.app.view.selected().selection.is_empty());
    key(&mut t, "Escape", json!({}));
    assert!(t.app.view.selected().selection.is_empty() && is_alone(&t), "the nodes first");
    key(&mut t, "p", json!({}));
    key(&mut t, "Escape", json!({}));
    assert_eq!((t.app.view.tool, is_alone(&t)), ("select", true), "then the tool");
    key(&mut t, "Escape", json!({}));
    t.frames(3);
    assert_eq!((is_alone(&t), held(&t).as_str()), (false, "n"), "then the lines, with the glyph still selected");
}

/// Each press goes one glyph on, over a space, at one zoom, and stops at the end of the line.
#[test]
fn arrows_go_along_the_line_and_stop_at_its_end() {
    for mods in [json!({}), ALT()] {
        let mut t = alone("no hn", "n");
        let was = zoom(&t);
        let mut seen = vec![held(&t)];
        for _ in 0..4 {
            key(&mut t, "ArrowRight", mods.clone());
            t.frames(3);
            seen.push(held(&t));
        }
        assert_eq!(seen, ["n", "o", "h", "n", "n"], "{mods}");
        assert!((zoom(&t) / was - 1.0).abs() < 0.001, "{mods}");
        key(&mut t, "ArrowLeft", mods.clone());
        t.frames(3);
        assert_eq!((held(&t).as_str(), written(&t).as_str(), is_alone(&t)), ("h", "no hn", true), "{mods}");
    }
}

/// With nodes selected an arrow moves them, and Alt with it still goes along the line.
#[test]
fn an_arrow_moves_selected_nodes_and_with_alt_goes_along() {
    let mut t = alone("no", "n");
    let before = [sides(&t, "n", 0).0, sides(&t, "o", 0).0];
    chord(&mut t, "a");
    key(&mut t, "ArrowRight", json!({}));
    assert_eq!((held(&t).as_str(), sides(&t, "n", 0).0), ("n", before[0] + 1.0));
    key(&mut t, "ArrowRight", ALT());
    t.frames(3);
    assert_eq!((held(&t).as_str(), sides(&t, "n", 0).0, sides(&t, "o", 0).0), ("o", before[0] + 1.0, before[1]));
}

/// The arrows go where they point, also in a line read from right to left, whose next glyph is at the left.
#[test]
fn arrows_go_where_they_point_in_a_line_from_right_to_left() {
    let mut t = lines_of(font_of(&[0x5D0, 0x5D1, 0x5D2], &[]), "אבג", "uni05D0");
    switch(&mut t);
    let first = held(&t);
    key(&mut t, "ArrowRight", json!({}));
    assert_eq!(held(&t), first, "nothing stands at the right of the first");
    key(&mut t, "ArrowLeft", json!({}));
    t.frames(3);
    let second = held(&t);
    assert_ne!(second, first);
    t.ok("engine.execute", json!({"command": "view.previousGlyphInLine"}));
    t.frames(4);
    assert_eq!(held(&t), first);
    t.ok("engine.execute", json!({"command": "view.nextGlyphInLine"}));
    t.frames(4);
    assert_eq!(held(&t), second);
}

/// Home, End and Backspace would change the line, which one doesn't see.
#[test]
fn keys_that_change_the_line_do_nothing() {
    for name in ["Home", "End", "Backspace"] {
        let mut t = alone("non", "o");
        let before = steps(&t);
        key(&mut t, name, json!({}));
        t.frames(3);
        assert_eq!((held(&t).as_str(), written(&t).as_str(), is_alone(&t), steps(&t)), ("o", "non", true, before), "{name}");
    }
}

/// Glyphs goes to a glyph the line has, the next one before the first, and puts another one behind the held one in one step.
#[test]
fn a_glyph_pressed_in_glyphs_is_gone_to_or_added_and_replaces_none() {
    let mut t = alone("nonho", "h");
    pick(&mut t, "o");
    key(&mut t, "ArrowLeft", json!({}));
    t.frames(3);
    assert_eq!((held(&t).as_str(), written(&t).as_str()), ("h", "nonho"), "the o after the h was held");
    pick(&mut t, "H");
    assert_eq!((held(&t).as_str(), written(&t).as_str(), is_alone(&t)), ("H", "nonhHo", true));
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!((held(&t).as_str(), written(&t).as_str(), is_alone(&t)), ("h", "nonho", true), "one step, and the glyph before it");
}

/// Undo and Redo go to the glyph they change.
#[test]
fn undo_goes_to_the_glyph_it_changes() {
    let mut t = alone("no", "n");
    chord(&mut t, "a");
    key(&mut t, "ArrowRight", json!({}));
    let moved = sides(&t, "n", 0).0;
    key(&mut t, "ArrowRight", ALT());
    t.frames(3);
    assert_eq!(held(&t), "o");
    chord(&mut t, "z");
    t.frames(6);
    assert_eq!((held(&t).as_str(), sides(&t, "n", 0).0, is_alone(&t)), ("n", moved - 1.0, true));
    assert_eq!(t.app.view.selected().selection.points.len(), 4, "the nodes it had chosen");
    assert_eq!(written(&t), "no");
}

/// Edit Base Glyph puts the base behind the glyph that has it; Previous leads back.
#[test]
fn a_base_glyph_comes_behind_the_glyph_made_of_it() {
    let mut s = font();
    s.execute("glyph.newGlyph", &json!({"name": "ntilde"})).unwrap();
    s.execute("glyph.setUnicodes", &json!({"glyphs": ["ntilde"], "unicodes": ["00F1"]})).unwrap();
    s.execute("glyph.addComponent", &json!({"glyph": "ntilde", "component": "n"})).unwrap();
    let mut t = lines_of(s, "oñh", "ntilde");
    switch(&mut t);
    t.ok("engine.execute", json!({"command": "component.editBaseGlyph", "params": {"glyph": "n"}}));
    t.frames(6);
    assert_eq!((held(&t).as_str(), written(&t).as_str(), is_alone(&t)), ("n", "oñnh", true));
    key(&mut t, "ArrowLeft", json!({}));
    t.frames(3);
    assert_eq!(held(&t), "ntilde");
}

/// Text, Spacing and Kerning need the neighbors.
#[test]
fn the_tools_for_neighbors_lead_back_to_the_lines() {
    for name in ["t", "s", "k"] {
        let mut t = alone("no", "n");
        key(&mut t, name, json!({}));
        t.frames(3);
        assert_eq!((is_alone(&t), written(&t).as_str()), (false, "no"), "{name}");
    }
}

/// Without a held glyph the switch takes the first one of the line.
#[test]
fn the_switch_takes_the_first_glyph_of_the_line() {
    let mut t = lines("ho", "o");
    key(&mut t, "Escape", json!({}));
    t.frames(3);
    switch(&mut t);
    assert_eq!((is_alone(&t), held(&t).as_str()), (true, "h"));
}

/// The view stays on when one goes to another screen and back.
#[test]
fn the_view_stays_on_over_a_visit_elsewhere() {
    let mut t = alone("no", "o");
    go(&mut t, json!({"place": "weights"}));
    go(&mut t, json!({"place": "edit"}));
    t.frames(4);
    assert_eq!((is_alone(&t), held(&t).as_str()), (true, "o"));
}

/// The row at the top has every glyph of the line but spaces, and goes to the one pressed.
#[test]
fn the_row_at_the_top_goes_along_the_line() {
    let mut t = alone("no h", "n");
    assert!(found(&mut t, "Previous Glyph in Line").is_some());
    press(&mut t, "Next Glyph in Line");
    t.frames(4);
    assert_eq!(held(&t), "o");
    let next = rect(&mut t, "Next Glyph in Line");
    click(&mut t, next.left_center() - vec2(14.0, 0.0), 1);
    assert_eq!(held(&t), "h", "the last cell is that of h");
    press(&mut t, "Lines");
    t.frames(4);
    assert!(!is_alone(&t) && found(&mut t, "Next Glyph in Line").is_none());
}

/// F hides the panels and shows them again, as the backslash does. Neither the lines nor one glyph alone move on the screen.
#[test]
fn hiding_the_panels_moves_nothing_on_the_paper() {
    for single in [false, true] {
        let mut t = lines("no", "n");
        if single {
            switch(&mut t);
        }
        let (before, paper) = (stands(&t), t.app.view.canvas.rect);
        key(&mut t, "f", json!({}));
        t.frames(4);
        assert!(t.app.view.canvas.rect.area() > paper.area(), "the paper is larger");
        assert!(same(before, stands(&t)), "alone {single}: {before:?} {:?}", stands(&t));
        assert!(found(&mut t, "Next Glyph in Line").is_none());
        press(&mut t, "Show Panels");
        t.frames(4);
        assert_eq!(t.app.view.canvas.rect, paper);
        assert!(same(before, stands(&t)), "alone {single}: {before:?} {:?}", stands(&t));
    }
}

/// Edit on both sides at n: the lines on the first, one glyph alone on the second.
fn beside_the_lines() -> TestApp {
    let mut t = lines("no", "n");
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false, "second": true}));
    t.frames(6);
    uses(&mut t, true);
    switch(&mut t);
    assert!(is_alone(&t));
    t
}

fn uses(t: &mut TestApp, second: bool) {
    t.app.places.as_mut().unwrap().on_second = second;
    t.frames(6);
}

/// The keys are those of the side one works in, though both draw the same glyph.
#[test]
fn an_arrow_on_one_side_leaves_the_glyph_alone_on_the_other() {
    let mut t = beside_the_lines();
    uses(&mut t, false);
    assert!(!is_alone(&t));
    key(&mut t, "ArrowRight", json!({}));
    t.frames(4);
    let (places, state) = (t.app.places.as_ref().unwrap(), &t.app.view.state);
    assert_eq!((places.glyph_of(state, false).to_string(), places.glyph_of(state, true).to_string()), ("n".to_string(), "n".to_string()));
}

/// The second side is hidden with the panels, and the keys go to what still shows.
#[test]
fn hiding_the_panels_gives_the_keys_to_the_side_that_stays() {
    let mut t = beside_the_lines();
    key(&mut t, "f", json!({}));
    t.frames(4);
    assert!(!t.app.places.as_ref().unwrap().on_second);
    assert!(!is_alone(&t), "the first side has the lines");
}

/// A glyph the font would join with its neighbor gets a space on both sides, so that it is the one that shows, in one step.
#[test]
fn a_glyph_that_would_become_a_ligature_is_set_apart() {
    let mut s = font();
    s.execute("glyph.newGlyph", &json!({"name": "n_H"})).unwrap();
    s.execute("path.addRectangle", &json!({"glyph": "n_H", "x": 0, "y": 0, "width": 700, "height": 500})).unwrap();
    s.execute("font.features.addFeature", &json!({"tag": "ccmp", "automatic": false, "code": "sub n H by n_H;"})).unwrap();
    let mut t = lines_of(s, "no", "n");
    switch(&mut t);
    pick(&mut t, "H");
    t.frames(6);
    assert_eq!((held(&t).as_str(), written(&t).as_str()), ("H", "n H o"));
    pick(&mut t, "H");
    t.frames(4);
    assert_eq!(written(&t), "n H o", "it is there already");
    chord(&mut t, "z");
    t.frames(6);
    assert_eq!((held(&t).as_str(), written(&t).as_str()), ("n", "no"));
    key(&mut t, "z", json!({"cmd": true, "shift": true}));
    t.frames(6);
    assert_eq!((held(&t).as_str(), written(&t).as_str()), ("H", "n H o"), "Redo goes to the glyph, not to the space before it");
}

/// In a line without a glyph the switch does nothing, and the tool one types with stays.
#[test]
fn an_empty_line_keeps_the_tool() {
    let mut t = lines("no", "n");
    key(&mut t, "t", json!({}));
    key(&mut t, "End", json!({}));
    key(&mut t, "Enter", json!({}));
    t.frames(3);
    let before = (t.app.view.tool, written(&t));
    let answer = t.call("engine.execute", json!({"command": "view.oneGlyph", "params": {"on": true}}));
    t.frames(4);
    assert!(answer["ok"] != true && !is_alone(&t), "{answer}");
    assert_eq!((t.app.view.tool, written(&t)), before);
}

/// A second place takes room from the canvas: the glyph comes back into the part that is left.
#[test]
fn a_glyph_stays_in_sight_beside_a_second_place() {
    let mut t = alone("no", "n");
    t.ok("ui.menu.invoke", json!({"command": "view.splitWindow"}));
    t.frames(8);
    let paper = t.app.view.canvas.rect;
    let middle = on_screen(&t, 240.0, 250.0);
    assert!(is_alone(&t) && paper.contains(middle), "{middle:?} in {paper:?}");
}

/// Each font keeps its own view: one glyph alone, or the lines.
#[test]
fn a_glyph_stays_alone_while_another_font_shows() {
    let show = |t: &mut TestApp, index: usize| {
        t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": index}}));
        t.frames(6);
    };
    let mut t = lines("nono", "n");
    let lines = stands(&t);
    switch(&mut t);
    t.ok("ui.menu.invoke", json!({"command": "view.nextGlyphInLine"}));
    t.frames(4);
    let first = stands(&t);
    assert_eq!(held(&t), "o");

    let other = glyphcraft_model::Font::clone(noted(font(), "on", 100.0).font().unwrap());
    t.app.session.add_document(other, None).unwrap();
    t.frames(4);
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false}));
    t.frames(4);
    assert!(!is_alone(&t), "the other font shows its lines");
    show(&mut t, 0);
    assert!(is_alone(&t) && held(&t) == "o" && same(stands(&t), first), "{:?}, not {first:?}", stands(&t));

    show(&mut t, 1);
    assert!(!is_alone(&t), "the other font still shows its lines");
    switch(&mut t);
    let second = stands(&t);
    show(&mut t, 0);
    assert!(is_alone(&t) && held(&t) == "o" && same(stands(&t), first), "both alone: the first");
    show(&mut t, 1);
    assert!(is_alone(&t) && held(&t) == "n" && same(stands(&t), second), "both alone: the second");

    // The way back to the lines is kept too.
    show(&mut t, 0);
    t.ok("ui.menu.invoke", json!({"command": "view.previousGlyphInLine"}));
    t.frames(4);
    switch(&mut t);
    assert!(!is_alone(&t) && same(stands(&t), lines), "{:?}, not {lines:?}", stands(&t));
}

/// Undo takes another line spacing back while a glyph shows alone: the lines come back with that glyph where it stood.
#[test]
fn the_lines_come_back_by_the_glyph_after_they_moved() {
    let mut t = lines("nono\nnono\nohoh", "h");
    enter(&mut t, "Line spacing", "200");
    t.frames(6);
    assert_eq!(held(&t), "h");
    let (before, spaced) = (stands(&t), kept(&t, "lead"));
    switch(&mut t);
    chord(&mut t, "z");
    t.frames(6);
    assert!(is_alone(&t) && kept(&t, "lead") != spaced, "the line spacing is taken back");
    switch(&mut t);
    assert!(!is_alone(&t) && same(before, stands(&t)), "{before:?} {:?}", stands(&t));
}

/// Where the held glyph reaches into the label of its line, a press is on the glyph and not on the field there.
#[test]
fn a_glyph_that_reaches_into_the_label_has_the_press() {
    for reaches in [true, false] {
        for (name, key) in [("Size", "size"), ("Line spacing", "lead")] {
            let mut s = font();
            if reaches {
                s.execute("path.addRectangle", &json!({"glyph": "H", "x": -2000, "y": 600, "width": 6000, "height": 900})).unwrap();
            }
            let mut t = lines_of(s, "H", "H");
            let field = on_paper(&mut t, name);
            let before = kept(&t, key);
            hover(&mut t, field);
            click(&mut t, field, 1);
            t.ok("ui.text", json!({"text": "150"}));
            t.ok("ui.key", json!({"key": "Return"}));
            t.frames(4);
            assert_eq!(kept(&t, key) == before, reaches, "{name}, under the glyph: {reaches}");
        }
    }
}

/// What the first line has as `key` in what is written of the texts.
fn kept(t: &TestApp, key: &str) -> Value {
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    state["texts"]["texts"][0][key].clone()
}

/// The middle of the field `name` in the label of a line.
fn on_paper(t: &mut TestApp, name: &str) -> Pos2 {
    let paper = t.app.view.canvas.rect;
    let all = t.ok("ui.elements", json!({"role": "spinButton", "prefix": name}));
    let side = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap_or(f64::NAN) as f32;
    let at = |e: &Value| pos2((side(e, 0) + side(e, 2)) / 2.0, (side(e, 1) + side(e, 3)) / 2.0);
    let on = all["elements"].as_array().unwrap().iter().map(at).find(|at| paper.contains(*at));
    on.unwrap_or_else(|| panic!("no `{name}` on the paper in {all}"))
}
