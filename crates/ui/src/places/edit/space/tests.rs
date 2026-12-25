//! Space on the canvas, as a person uses it, and what decides what a side can do.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use egui::{CursorIcon, Modifiers, PointerButton, Pos2, Rangef, Rect, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::interp::instance::{interpolate_layer, master_weights};
use glyphcraft_engine::interp::sources::{GlyphSources, set_inactive};
use glyphcraft_engine::interp::{Designspace, InterpOptions, Location};
use glyphcraft_model::{Anchor, Axis, AxisRule, Component, Font, Instance, PerAxis, Shape};
use glyphcraft_spacing::keys::Scope;
use glyphcraft_spacing::{Field, effective_key, glyph_metric};
use serde_json::{Value, json};

use super::agree;
use super::both_sides;
use super::compare::Compare;
use super::paint::{places, shares};
use super::sides::{self as rules, Kind};
use crate::places::edit::lay::Gap;
use crate::places::edit::space::links;
use crate::places::edit::texts::RECORD;
use crate::places::shared::doc::Doc;
use crate::places::shared::line::Side;
use crate::places::shared::weights::Weight;
use crate::places::testing::*;
use crate::testing::TestApp;

fn opened(glyph: &str) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": glyph}));
    t
}

/// Ends a run of arrow presses, leaving the held side as it was.
fn run_over(t: &mut TestApp) {
    key(t, "ArrowDown", json!({}));
    key(t, "ArrowDown", json!({}));
}

fn weight(master: &str) -> Weight {
    Weight { name: "Light".into(), location: vec![100.0], drawn: Some(master.into()), along: 0.0, blend: vec![(master.into(), 1.0)] }
}

/// Right gives the held side more room, the letters that follow go along, a run is one step.
#[test]
fn arrows_move_the_held_side_and_its_followers() {
    let mut t = opened("n");
    let before = steps(&t);
    let (n, h) = (sides(&t, "n", 0), sides(&t, "h", 0));
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "ArrowRight", json!({}));
    run_over(&mut t);
    assert_eq!(sides(&t, "n", 0), (n.0 + 2.0, n.1 + 2.0));
    assert_eq!(sides(&t, "h", 0).0, h.0 + 2.0);
    assert_eq!(steps(&t), before + 1);
    key(&mut t, "ArrowDown", json!({}));
    key(&mut t, "ArrowRight", json!({}));
    chord(&mut t, "z");
    chord(&mut t, "z");
    assert_eq!((sides(&t, "n", 0), sides(&t, "h", 0)), (n, h));
}

/// Between masters the sides are rarely whole; the numbers under the letters of the list are, so that those of two cells
/// stay apart.
#[test]
fn the_numbers_under_the_letters_have_no_decimals_between_masters() {
    let mut t = opened("n");
    go(&mut t, json!({"place": "edit", "axes": {"wght": 333}}));
    let view = t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap();
    let n = view.get("n");
    assert!(n.left().fract() != 0.0 || n.right().fract() != 0.0, "{} {}", n.left(), n.right());
    let said = both_sides(&view, "n");
    assert!(!said.contains('.'), "{said}");
}

/// Up and Down go from one side to the other, Shift takes ten units, and Tab goes on to the next letter, with Shift back.
#[test]
fn the_keys_reach_both_sides_of_every_letter() {
    let mut t = opened("h");
    // Chosen after another letter it stands between those one compares with: n n o n.
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    let o = sides(&t, "o", 0);
    key(&mut t, "ArrowRight", json!({"shift": true}));
    key(&mut t, "ArrowDown", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "ArrowLeft", json!({}));
    run_over(&mut t);
    assert_eq!(sides(&t, "o", 0), (o.0 + 9.0, o.1 + 8.0));
    key(&mut t, "Tab", json!({}));
    assert!(found(&mut t, "Left of n").is_some());
    key(&mut t, "Tab", json!({"shift": true}));
    assert!(found(&mut t, "Left of o").is_some());
}

/// In a line that is read from right to left the drawing goes left when its side gets more room, so Left does that.
#[test]
fn a_letter_read_from_right_to_left_gets_more_room_with_left() {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = font_of(&[0x5D0, 0x5D1], &[]);
    t.frames(2);
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "uni05D0"}));
    let left = sides(&t, "uni05D0", 0).0;
    key(&mut t, "ArrowLeft", json!({}));
    run_over(&mut t);
    assert_eq!(sides(&t, "uni05D0", 0).0, left + 1.0);
}

/// Held is a letter that follows: the two change together.
#[test]
fn a_letter_that_follows_moves_with_the_one_it_follows() {
    let mut t = opened("h");
    let (n, h) = (sides(&t, "n", 0), sides(&t, "h", 0));
    key(&mut t, "ArrowRight", json!({}));
    run_over(&mut t);
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "h", 0).0), (n.0 + 1.0, h.0 + 1.0));
}

/// An h that is an n with a stem of its own stays whole when n gets more room, and gets as much room itself.
#[test]
fn a_letter_built_on_the_held_one_keeps_its_drawing() {
    let mut s = font();
    s.edit("an h made of n", |font| {
        for layer in &mut font.glyph_mut("h")?.layers {
            layer.shapes.push(Shape::Component(Component::new("n", 0.0, 0.0)));
        }
        Ok(())
    })
    .unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = s;
    t.frames(2);
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "n"}));
    // Where the stem of h begins, and how far the n in it stands from its own place.
    let drawing = |t: &TestApp| {
        let layer = &t.app.session.font().unwrap().glyph("h").unwrap().layers[0];
        let part = layer.shapes.iter().find_map(|s| if let Shape::Component(c) = s { Some(c.affine().as_coeffs()[4]) } else { None });
        let stem = layer.shapes.iter().find_map(|s| if let Shape::Path(p) = s { p.nodes.iter().map(|n| n.x).reduce(f64::min) } else { None });
        (stem.unwrap(), part.unwrap())
    };
    let (n, h, (stem, part)) = (sides(&t, "n", 0), sides(&t, "h", 0), drawing(&t));
    enter(&mut t, "Left of ", &(n.0 + 40.0).to_string());
    assert_eq!(sides(&t, "h", 0), (h.0 + 40.0, h.1 + 40.0));
    assert_eq!(drawing(&t), (stem + 40.0, part), "the n in it went along with n and h, once");
}

#[test]
fn a_typed_number_moves_the_side() {
    let mut t = opened("o");
    let field = numbers(&mut t, "Left sidebearing").remove(0);
    type_into(&mut t, &field, "70");
    assert_eq!(sides(&t, "o", 0).0, 70.0);
    enter(&mut t, "Advance width", "600");
    assert_eq!(sides(&t, "o", 0), (70.0, 600.0));
}

/// A drag of a side is one step, also when it ends outside the window.
#[test]
fn a_dragged_side_is_one_step() {
    let mut t = opened("n");
    let from = close_up(&mut t, "Left of n");
    let (before, n) = (steps(&t), sides(&t, "n", 0));
    drag(&mut t, PointerButton::Primary, from, pos2(from.x + 40.0, from.y));
    let wider = sides(&t, "n", 0);
    assert!(wider.0 > n.0 && wider.1 - n.1 == wider.0 - n.0, "{n:?} {wider:?}");
    assert_eq!(steps(&t), before + 1);
    let from = pos2(rect(&mut t, "Left of n").left(), from.y);
    drag(&mut t, PointerButton::Primary, from, pos2(from.x + 40.0, -500.0));
    assert!(sides(&t, "n", 0).0 > wider.0);
    assert_eq!(steps(&t), before + 2);
    chord(&mut t, "z");
    assert_eq!(sides(&t, "n", 0), wider);
}

/// The same letter twice in the offered line: a pick from the list stands between the compare letters.
#[test]
fn a_letter_picked_elsewhere_stands_between_the_letters_one_compares_with() {
    let mut t = opened("n");
    go(&mut t, json!({"place": "edit", "glyph": "h"}));
    assert!(found(&mut t, "Left of h").is_some());
}

#[test]
fn the_compare_letters_are_kept_for_each_script_and_case() {
    let codes: Vec<u32> = "HOXnoxаНОно".chars().map(u32::from).collect();
    let doc = Doc::read(&mut font_of(&codes, &[]), None).unwrap();
    let name = |c: char| Arc::clone(doc.letter(c).unwrap());
    let mut compare = Compare::default();
    assert_eq!(compare.of(&doc, &name('x')), [name('n'), name('o')]);
    assert_eq!(compare.of(&doc, &name('а')), [name('н'), name('о')]);
    compare.set(&doc, &name('x'), 1, &name('x'));
    let mut again = Compare::default();
    again.restore(Some(&compare.save()));
    assert_eq!(again.of(&doc, &name('n')), [name('n'), name('x')]);
    assert_eq!(again.of(&doc, &name('X')), [name('H'), name('O')]);
    assert_eq!(again.of(&doc, &name('а')), [name('н'), name('о')]);
    again.restore(Some(&json!({"Latin.lower": [1, 2], "x": Value::Null})));
    assert_eq!(again.of(&doc, &name('n')), [name('n'), name('x')]);
}

#[test]
fn a_joined_side_is_known_by_its_form_and_its_anchors() {
    let mut s = font_of(&[0x628, 0x61], &[]);
    s.edit("forms", |font| {
        for name in ["uni0628.init", "uni0628.medi", "uni0628.fina", "a.fina"] {
            font.add_glyph(name, vec![], 500.0)?;
        }
        font.glyph_mut("uni0061")?.layers[0].anchors.push(Anchor::new("exit", 400.0, 0.0));
        Ok(())
    })
    .unwrap();
    let font = s.font().unwrap();
    let weight = weight(&masters(&s)[0]);
    let joined = |name: &str, to_left| [Side::Left, Side::Right].map(|side| rules::joined(font, &weight, name, to_left, side));
    assert_eq!(joined("uni0628.init", true), [true, false]);
    assert_eq!(joined("uni0628.medi", true), [true, true]);
    assert_eq!(joined("uni0628.fina", true), [false, true]);
    assert_eq!(joined("uni0628", true), [false, false]);
    assert_eq!(joined("a.fina", false), [false, false], "a swash is no joined form");
    assert_eq!(joined("uni0061", false), [false, true]);
}

#[test]
fn what_cannot_be_spaced_says_why() {
    let mut s = font_of(&[0x61], &[0x20]);
    let weight = weight(&masters(&s)[0]);
    let data = s.glyph_data().unwrap();
    let kind = |font: &glyphcraft_model::Font, name: &str, stands, mono| rules::kind(font, Some(&*data), &weight, name, stands, mono);
    let font = s.font().unwrap();
    assert_eq!(kind(font, "uni0061", true, false), Kind::Free);
    assert_eq!(kind(font, "uni0061", false, false), Kind::Mark);
    assert_eq!(kind(font, "uni0061", true, true), Kind::Mono);
    assert_eq!(kind(font, "uni0020", true, false), Kind::Empty);
    assert_eq!(kind(font, "nothing", true, false), Kind::Missing);
    s.execute("glyph.newGlyph", &json!({"name": "a.alt"})).unwrap();
    s.execute("glyph.addComponent", &json!({"glyph": "a.alt", "component": "uni0061"})).unwrap();
    assert_eq!(kind(s.font().unwrap(), "a.alt", true, false), Kind::Aligned(vec!["uni0061".into()]));
}

/// The window over the test font with `nmod`, a letter made of the n alone, in every weight.
fn with_parts() -> TestApp {
    let mut s = font();
    s.execute("glyph.newGlyph", &json!({"name": "nmod"})).unwrap();
    s.execute("glyph.addComponentAllMasters", &json!({"glyph": "nmod", "component": "n"})).unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = s;
    t.frames(2);
    t
}

/// A letter made of parts takes every number that is typed, in the weight it is typed for, and goes on with its base; the
/// arrows leave it alone and say whose room it has.
#[test]
fn a_letter_made_of_parts_takes_a_typed_number_and_goes_on_with_its_base() {
    let mut t = with_parts();
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "nmod"}));
    let bold = sides(&t, "nmod", 1);
    assert_eq!(sides(&t, "nmod", 0), (50.0, 480.0));
    let typed = [
        ("Left of ", "55", (55.0, 485.0)),
        ("Right of ", "40", (55.0, 495.0)),
        ("Advance width", "500", (55.0, 500.0)),
        ("Left sidebearing", "= n + 10", (60.0, 505.0)),
        ("Left of ", "= n", (50.0, 495.0)),
        ("Left of ", "=+18", (68.0, 513.0)),
        ("Left sidebearing", "=-12", (38.0, 483.0)),
        ("Left of ", "60", (60.0, 505.0)),
    ];
    for (after, (field, text, then)) in (steps(&t) + 1..).zip(typed) {
        enter(&mut t, field, text);
        assert_eq!(sides(&t, "nmod", 0), then, "{field}: {text}");
        assert_eq!(steps(&t), after, "{field}: {text}");
    }
    assert_eq!(sides(&t, "nmod", 1), bold);
    let light = masters(&t.app.session)[0].clone();
    t.ok("engine.execute", json!({"command": "spacing.increaseLeftSidebearing", "params": {"glyphs": ["n"], "layer": light, "amount": 5}}));
    t.frames(3);
    assert_eq!(sides(&t, "nmod", 0).0, 65.0, "10 more than the n still");
    let before = steps(&t);
    key(&mut t, "ArrowLeft", json!({}));
    run_over(&mut t);
    assert_eq!((said(&mut t), steps(&t)), (json!("Space comes from n"), before));
}

/// Between the drawings a change goes to those beside the weight, which the window says.
#[test]
fn a_change_between_the_drawings_names_them() {
    let mut t = opened("o");
    key(&mut t, "ArrowRight", json!({}));
    assert!(!said(&mut t).to_string().contains("Changed in"), "at a drawn weight");
    run_over(&mut t);
    go(&mut t, json!({"place": "edit", "weight": 1}));
    for how in ["arrow", "typed"] {
        let before = [0, 1].map(|master| sides(&t, "o", master).0);
        if how == "arrow" {
            key(&mut t, "ArrowRight", json!({}));
        } else {
            enter(&mut t, "Left of ", "80");
        }
        assert_eq!(said(&mut t), "Changed in Regular, Bold", "{how}");
        run_over(&mut t);
        assert!([0, 1].iter().all(|master| sides(&t, "o", *master).0 > before[*master]), "{how}");
    }
}

/// a to z of one width, drawn at Light and Bold with Medium between them.
fn mono() -> TestApp {
    let codes: Vec<u32> = (0x61..=0x7A).collect();
    let mut s = font_of(&codes, &[]);
    s.edit("a second weight", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        Arc::make_mut(&mut font.instances).push(Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() });
        let mut bold = font.default_master()?.clone();
        (bold.id, bold.name, bold.location) = ("m02".into(), "Bold".into(), PerAxis::as_read(vec![900.0]));
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        masters.push(bold);
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for name in names {
            let mut g = font.glyph_mut(&name)?;
            let mut layer = g.layers[0].clone();
            (layer.id, layer.master) = ("m02".into(), "m02".into());
            g.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = s;
    t.frames(2);
    t
}

/// Where every letter has one width, a side moves the drawing inside it, at every weight.
#[test]
fn a_monospaced_letter_keeps_its_width() {
    let mut t = mono();
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "uni0061"}));
    for (weight, moved) in [(0, [1.0, 0.0]), (1, [1.0, 1.0]), (2, [0.0, 1.0])] {
        go(&mut t, json!({"place": "edit", "weight": weight}));
        let before = [0, 1].map(|master| sides(&t, "uni0061", master));
        key(&mut t, "ArrowRight", json!({}));
        run_over(&mut t);
        for master in [0, 1] {
            let (left, width) = before[master];
            assert_eq!(sides(&t, "uni0061", master), (left + moved[master], width), "weight {weight}, drawing {master}");
        }
    }
    enter(&mut t, "Advance width", "600");
    assert_eq!([0, 1].map(|master| sides(&t, "uni0061", master).1), [500.0, 500.0]);
}

/// Where the held letter `name` stands with the text large: its left side, over its number.
fn close_up(t: &mut TestApp, name: &str) -> Pos2 {
    let at = rect(t, name).center();
    pinch(t, at, 4.0);
    let number = rect(t, name);
    pos2(number.left(), number.top() - 40.0)
}

/// The point at `part` of the width of the held letter, over its numbers, and how wide it stands there.
fn inside(t: &mut TestApp, letter: &str, part: f32) -> (Pos2, f32) {
    let [left, right] = ["Left", "Right"].map(|side| rect(t, &format!("{side} of {letter}")));
    let wide = right.right() - left.left();
    (pos2(left.left() + part * wide, left.top() - 40.0), wide)
}

/// The outer thirds of a letter move its sides, and what is under the pointer goes along; the middle moves the drawing.
#[test]
fn a_drag_takes_the_side_it_begins_at() {
    let mut t = opened("o");
    close_up(&mut t, "Left of o");
    let (o, before) = (sides(&t, "o", 0), steps(&t));
    for (part, left, width) in [(0.25, true, true), (0.5, true, false), (0.75, false, true)] {
        let (from, _) = inside(&mut t, "o", part);
        drag(&mut t, PointerButton::Primary, from, pos2(from.x + 30.0, from.y));
        let now = sides(&t, "o", 0);
        assert_eq!((now.0 > o.0, now.1 > o.1, steps(&t)), (left, width, before + 1), "at {part}: {o:?} {now:?}");
        chord(&mut t, "z");
        t.frames(3);
        assert_eq!(sides(&t, "o", 0), o);
    }
}

/// The drawing of the held letter moves inside its width; a press that only takes a letter moves nothing.
#[test]
fn a_drag_on_the_held_letter_moves_its_drawing_inside_the_width() {
    let mut t = opened("o");
    close_up(&mut t, "Left of o");
    let (before, n, o) = (steps(&t), sides(&t, "n", 0), sides(&t, "o", 0));
    let (from, wide) = inside(&mut t, "o", 0.5);
    drag(&mut t, PointerButton::Primary, from, pos2(from.x + 40.0, from.y));
    let moved = sides(&t, "o", 0);
    assert!(moved.0 > o.0 && moved.1 == o.1, "{o:?} {moved:?}");
    assert_eq!(steps(&t), before + 1);
    chord(&mut t, "z");
    assert_eq!(sides(&t, "o", 0), o);
    // The middle of the letter before it, as far as that stands on the paper.
    let from = pos2(from.x - 0.88 * wide, from.y);
    assert!(rect(&mut t, "Paper").shrink(20.0).contains(from), "{from:?}");
    drag(&mut t, PointerButton::Primary, from, pos2(from.x + 40.0, from.y));
    assert_eq!((sides(&t, "n", 0), sides(&t, "o", 0)), (n, o));
    assert!(found(&mut t, "Left of o").is_none(), "the press held the letter before it");
}

#[test]
fn a_drag_with_alt_goes_to_every_weight() {
    let mut t = opened("o");
    let from = close_up(&mut t, "Left of o");
    let before = [0, 1].map(|master| sides(&t, "o", master));
    let done = steps(&t);
    t.frames.hold(Modifiers::ALT);
    drag(&mut t, PointerButton::Primary, from, pos2(from.x + 40.0, from.y));
    t.frames.hold(Modifiers::NONE);
    t.frames(2);
    let by = [0, 1].map(|master| sides(&t, "o", master).0 - before[master].0);
    assert!(by[0] > 0.0 && by[0] == by[1], "{by:?}");
    assert_eq!(steps(&t), done + 1);
}

/// A sum of letters sets the number it comes to and follows none of them.
#[test]
fn a_typed_sum_counts_with_the_sides_and_widths_of_letters() {
    let mut t = opened("o");
    enter(&mut t, "Left of ", "= (n + o) / 2");
    assert_eq!(sides(&t, "o", 0).0, 45.0);
    assert_eq!(said(&mut t), "Not linked, set to 45");
    let s = font();
    let font = s.font().unwrap();
    let between = between_masters(&s, &[500.0]);
    let sum = |text: &str| rules::sum(font, &between, Field::Width, text, |n| font.glyph(n).map(|g| g.name.as_str().into()));
    assert_eq!(sum("n * 2"), Some(1020.0), "480 and 540");
    for wrong in ["n + none", "n / 0", "(n", ""] {
        assert_eq!(sum(wrong), None, "{wrong}");
    }
}

/// Where a key can hold what is typed it is a link: it goes on with the letter it names until a number takes its place.
#[test]
fn a_width_and_a_multiple_of_a_side_follow_a_letter_until_a_number_is_typed() {
    let mut t = opened("o");
    let hold = |t: &mut TestApp, glyph: &str| go(t, json!({"place": "edit", "tool": "space", "glyph": glyph}));
    let widths = |t: &TestApp, glyph: &str| [0, 1].map(|master| sides(t, glyph, master).1);
    let before = steps(&t);
    enter(&mut t, "Advance width", "=n");
    assert_eq!((widths(&t, "o"), steps(&t)), (widths(&t, "n"), before + 1), "in every master");
    hold(&mut t, "n");
    enter(&mut t, "Right of ", "45");
    assert_eq!(widths(&t, "n")[0], 495.0);
    assert_eq!(widths(&t, "o"), widths(&t, "n"), "it goes along");
    enter(&mut t, "Advance width", "=o");
    assert_eq!(said(&mut t), "Already follows this glyph");
    hold(&mut t, "o");
    enter(&mut t, "Advance width", "496");
    hold(&mut t, "n");
    enter(&mut t, "Right of ", "30");
    assert_eq!((widths(&t, "n")[0], widths(&t, "o")[0]), (480.0, 496.0), "a number lets it go");

    hold(&mut t, "o");
    enter(&mut t, "Left of ", "=n*1.2");
    assert_eq!(sides(&t, "o", 0).0, 60.0);
    hold(&mut t, "n");
    enter(&mut t, "Left of ", "60");
    assert_eq!(sides(&t, "o", 0).0, 72.0);
    hold(&mut t, "o");
    enter(&mut t, "Left of ", "80");
    hold(&mut t, "n");
    enter(&mut t, "Left of ", "50");
    assert_eq!((sides(&t, "n", 0).0, sides(&t, "o", 0).0), (50.0, 80.0));

    hold(&mut t, "o");
    enter(&mut t, "Left of ", "=n*1.2");
    enter(&mut t, "Left of ", "60");
    let links = links::Links::read(t.app.session.font().unwrap(), None);
    assert!(links.of("o", Side::Left).is_none(), "the number it came to lets it go as well");
}

/// [`font`] with keys in every weight, each a command, a letter and its key.
fn keyed(keys: &[(&str, &str, &str)]) -> glyphcraft_engine::Session {
    let mut s = font();
    for id in masters(&s) {
        for (command, glyph, key) in keys {
            s.execute(command, &json!({"glyphs": [glyph], "layer": id, "value": key})).unwrap();
        }
    }
    s
}

const LEFT: &str = "spacing.setLeftSidebearing";
const RIGHT: &str = "spacing.setRightSidebearing";
const WIDTH: &str = "spacing.setWidth";

/// A key that one step takes away is not brought in line by a later step of the same change, nor is that of a locked
/// letter: the engine would refuse the whole change.
#[test]
fn letters_whose_links_cross_change_in_one_step() {
    let edge = |name: &str, side| (Arc::<str>::from(name), side);
    let names = |all: [&str; 2]| all.map(Arc::<str>::from);
    let base = |s: &glyphcraft_engine::Session| {
        let font = s.font().unwrap().clone();
        rules::Base { links: std::rc::Rc::new(links::Links::read(&font, None)), font: Arc::new(font), data: s.glyph_data().ok() }
    };

    let mut s = keyed(&[(LEFT, "h", "=o"), (RIGHT, "h", "=n"), (WIDTH, "o", "=n")]);
    let (from, light) = (base(&s), weight(&masters(&s)[0]));
    let slide = rules::slide(&from, &Kind::Free, &light, "h", 7.0, "Space of h");
    s.execute(&slide.id, &slide.params).unwrap();
    assert!(base(&s).links.width("o").is_none(), "its left side moved, so it has a width of its own");

    let mut s = keyed(&[(WIDTH, "o", "=H")]);
    let from = base(&s);
    let sides = links::hold(&from.font, &from.links, &light, &[edge("o", Side::Right), edge("H", Side::Right)], "=n", "Space");
    s.execute(&sides.id, &sides.params).unwrap();
    let now = base(&s).links;
    assert!(["o", "H"].iter().all(|name| now.of(name, Side::Right).is_some() && now.width(name).is_none()));

    let mut s = keyed(&[(RIGHT, "o", "=H")]);
    let from = base(&s);
    let widths = links::hold_width(&from.font, &from.links, &light, &names(["o", "H"]), "=n", "Space");
    s.execute(&widths.id, &widths.params).unwrap();
    let now = base(&s).links;
    assert!(["o", "H"].iter().all(|name| now.width(name).is_some() && now.of(name, Side::Right).is_none()));

    let mut s = font();
    s.edit("lock h", |font| {
        font.glyph_mut("h")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    let (from, light) = (base(&s), weight(&masters(&s)[0]));
    let shift = rules::shift(&from, &Kind::Free, &light, "n", Side::Left, 5.0, "Space of n");
    s.execute(&shift.id, &shift.params).unwrap();
}

/// A right side has what a width that follows leaves it, so the two cannot follow each other round.
#[test]
fn a_side_and_a_width_cannot_follow_each_other() {
    let loops = |keys: &[(&str, &str, &str)], name: &str, side: Option<Side>, to: (&str, Side)| {
        links::Links::read(keyed(keys).font().unwrap(), None).loops(name, side, &(to.0.into(), to.1))
    };
    let wide = [(WIDTH, "o", "=n")];
    assert!(loops(&wide, "n", Some(Side::Right), ("o", Side::Right)));
    assert!(loops(&wide, "n", None, ("o", Side::Right)));
    assert!(!loops(&wide, "n", Some(Side::Left), ("o", Side::Left)));
    assert!(!loops(&wide, "H", Some(Side::Right), ("o", Side::Right)));
    assert!(loops(&[(RIGHT, "n", "=o")], "o", None, ("n", Side::Right)));
    assert!(!loops(&[(LEFT, "n", "=o")], "o", None, ("n", Side::Right)));

    // A font may come with such links. A side that is let go is no follower any more, so its number can be set.
    let mut s = keyed(&[(LEFT, "n", "=o")]);
    s.edit("a loop", |font| {
        font.glyph_mut("o")?.info.metrics_keys.left = Some("=n".into());
        Ok(())
    })
    .unwrap();
    let links = links::Links::read(s.font().unwrap(), None);
    let following = |links: &links::Links| links.following("o", Side::Left).iter().any(|(name, _)| &**name == "n");
    assert!(following(&links) && !following(&links.without("n", Side::Left)));
}

/// What is typed for a side is asked as well.
#[test]
fn a_side_that_would_follow_itself_does_not() {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = keyed(&[(WIDTH, "o", "=n")]);
    t.frames(2);
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "n", "side": "right"}));
    let before = steps(&t);
    enter(&mut t, "Right of ", "=o");
    assert_eq!((said(&mut t), steps(&t)), (json!("Already follows this glyph"), before));
}

/// Moving the drawing inside a width that follows another one leaves the width as it is.
#[test]
fn a_drawing_moves_inside_a_width_that_follows() {
    let mut s = font();
    let ids = masters(&s);
    for id in &ids {
        s.execute("spacing.setWidth", &json!({"glyphs": ["o"], "layer": id, "value": "=n"})).unwrap();
    }
    let font = s.font().unwrap().clone();
    let base = rules::Base { links: std::rc::Rc::new(links::Links::read(&font, None)), font: Arc::new(font), data: s.glyph_data().ok() };
    let command = rules::slide(&base, &Kind::Free, &weight(&ids[0]), "o", 7.0, "Space of o");
    s.execute(&command.id, &command.params).unwrap();
    let font = s.font().unwrap();
    let o = font.glyph("o").unwrap();
    let layer = o.layer(&ids[0]).unwrap();
    let left = glyphcraft_spacing::glyph_metric(font, o, layer, Field::Left).unwrap();
    assert_eq!((left, layer.width), (Some(47.0), 480.0));
    assert!(links::Links::read(font, None).width("o").is_some());
}

/// At a weight of its own, only that drawing changes.
#[test]
fn a_change_goes_to_the_weight_of_the_line() {
    let mut t = opened("o");
    let (light, bold) = (sides(&t, "o", 0), sides(&t, "o", 1));
    chord(&mut t, "2");
    key(&mut t, "ArrowRight", json!({}));
    run_over(&mut t);
    assert_eq!((sides(&t, "o", 0), sides(&t, "o", 1).0), (light, bold.0 + 1.0));
}

/// The pointer offers to move a side where a drag does, and not at a letter whose sides belong to its part.
#[test]
fn the_pointer_shows_which_side_moves() {
    let mut t = opened("n");
    let edge = close_up(&mut t, "Left of n");
    assert_eq!(hover(&mut t, edge), CursorIcon::ResizeHorizontal);
    let (middle, wide) = inside(&mut t, "n", 0.5);
    let at = |part: f32| pos2(middle.x + part * wide, middle.y);
    assert_eq!(hover(&mut t, at(0.0)), CursorIcon::Move, "the drawing of the held letter");
    assert_eq!(hover(&mut t, at(-1.0)), CursorIcon::Default, "the middle of another letter");
    for part in [-0.75, -0.25, 0.25] {
        assert_eq!(hover(&mut t, at(part)), CursorIcon::ResizeHorizontal, "the outer part of a letter, at {part}");
    }
    let mut s = font_of(&[0x61, 0x6E, 0x6F], &[]);
    s.execute("glyph.newGlyph", &json!({"name": "a.alt"})).unwrap();
    s.execute("glyph.addComponent", &json!({"glyph": "a.alt", "component": "uni0061"})).unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = s;
    t.frames(2);
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "a.alt"}));
    let edge = close_up(&mut t, "Left of a.alt");
    assert_eq!(hover(&mut t, pos2(edge.x + 4.0, edge.y)), CursorIcon::Default, "its space comes from a");
    assert_eq!(hover(&mut t, pos2(edge.x - 4.0, edge.y)), CursorIcon::ResizeHorizontal, "the letter before it");
}

/// The h follows the n: once the n has changed by itself the h says what it should have, and a press sets it.
#[test]
fn a_side_that_no_longer_follows_is_set_at_its_sign() {
    let mut t = opened("h");
    assert!(found(&mut t, "Set to").is_none());
    let light = masters(&t.app.session)[0].clone();
    t.ok("engine.execute", json!({"command": "spacing.setLeftSidebearing", "params": {"glyphs": ["n"], "layer": light, "value": 60}}));
    t.frames(3);
    let (before, bold) = (steps(&t), sides(&t, "h", 1));
    assert_eq!(sides(&t, "h", 0).0, 50.0);
    press(&mut t, "Set to 60");
    assert_eq!((sides(&t, "h", 0).0, sides(&t, "h", 1)), (60.0, bold));
    assert_eq!(steps(&t), before + 1);
    assert!(found(&mut t, "Set to").is_none());
}

/// An o with a wide foot has less room there than at its middle. A number on the line moves the side by the difference.
#[test]
fn the_line_measures_the_room_at_its_height() {
    let mut s = font();
    s.execute("path.addRectangle", &json!({"glyph": "o", "x": 20, "y": 0, "width": 460, "height": 100})).unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = s;
    t.frames(2);
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "o"}));
    press(&mut t, "Measure at Height");
    enter(&mut t, "Height", "300");
    assert!(found(&mut t, "At 300, left of o 40").is_some());
    assert!(found(&mut t, "At 300, right of o 30").is_some());
    enter(&mut t, "At 300, left of o", "45");
    assert_eq!(sides(&t, "o", 0), (25.0, 495.0));
    enter(&mut t, "Height", "50");
    assert!(found(&mut t, "At 50, left of o 25").is_some());
    let done = steps(&t);
    let number = rect(&mut t, "Left of o");
    let mut places = (1..100u8).map(|i| pos2(number.center().x, number.top() - 3.0 * f32::from(i)));
    let line = places.find(|at| hover(&mut t, *at) == CursorIcon::ResizeVertical).unwrap();
    drag(&mut t, PointerButton::Primary, line, pos2(line.x, line.y - 30.0));
    assert!(found(&mut t, "At 50, left of o").is_none(), "the line went up");
    assert_eq!((steps(&t), sides(&t, "o", 0)), (done, (25.0, 495.0)));
}

/// Only the drawings that have a key of their own are brought in line.
#[test]
fn a_drawing_without_a_key_is_left_alone() {
    let mut s = font();
    let ids = masters(&s);
    s.edit("no key", |font| {
        font.glyph_mut("h")?.info.metrics_keys = Default::default();
        Ok(())
    })
    .unwrap();
    // Two signs: a key of this drawing only.
    s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["h"], "layer": ids[0], "value": "==n"})).unwrap();
    s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["n"], "value": 80})).unwrap();
    let font = s.font().unwrap();
    assert_eq!(links::keyed(font, "h", Side::Left), [ids[0].as_str()]);
    let bold = weight(&ids[1]);
    assert_eq!((agree::asked(font, None, &weight(&ids[0]), "h", Side::Left), agree::asked(font, None, &bold, "h", Side::Left)), (Some(80.0), None));
}

/// A key of one drawing links that drawing alone.
#[test]
fn a_key_of_one_drawing_is_no_link_of_another() {
    let mut s = font();
    let ids = masters(&s);
    s.edit("no key", |font| {
        font.glyph_mut("h")?.info.metrics_keys = Default::default();
        Ok(())
    })
    .unwrap();
    s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["h"], "layer": ids[0], "value": "==n"})).unwrap();
    let font = s.font().unwrap();
    let followed = |master: &str| links::Links::read_at(font, None, Some(master)).root("h", Side::Left).0;
    assert_eq!((&*followed(&ids[0]), &*followed(&ids[1])), ("n", "h"));
}

/// What `field` of o has at a master: its number and its key.
fn field_of_o(s: &Session, master: &str, field: Field) -> (f64, Option<String>) {
    let font = s.font().unwrap();
    let glyph = font.glyph("o").unwrap();
    let layer = links::layer(glyph, master).unwrap();
    let key = effective_key(glyph, layer, field).map(|(_, text)| text.to_string());
    (glyph_metric(font, glyph, layer, field).unwrap().unwrap(), key)
}

/// Two signs typed for a side or the width link the held weight alone, as one step; the field shows both of them.
#[test]
fn two_signs_link_the_weight_one_holds() {
    let mut t = opened("o");
    let light = masters(&t.app.session)[0].clone();
    let bold = masters(&t.app.session)[1].clone();
    enter(&mut t, "Left of o", "=H");
    enter(&mut t, "Advance width", "=H");
    chord(&mut t, "2");
    let fields = |t: &TestApp, master: &str| [Field::Left, Field::Width].map(|field| field_of_o(&t.app.session, master, field));
    let (at_light, at_bold, before) = (fields(&t, &light), fields(&t, &bold), steps(&t));
    let followed = |key: &str| Some(key.to_string());
    assert_eq!((at_light[0].clone(), at_bold[0].clone()), ((80.0, followed("=H")), (80.0, followed("=H"))));

    enter(&mut t, "Left of o", "==n");
    assert_eq!((fields(&t, &light), steps(&t)), (at_light.clone(), before + 1));
    assert_eq!(fields(&t, &bold)[0], (50.0, followed("=n")));
    assert!(found(&mut t, "Left of o == n").is_some(), "one sign would link every weight when it is typed again");
    enter(&mut t, "Advance width", "==n");
    assert_eq!((fields(&t, &light), steps(&t)), (at_light.clone(), before + 2));
    assert_eq!(fields(&t, &bold)[1], (540.0, followed("=n")));

    chord(&mut t, "z");
    chord(&mut t, "z");
    assert_eq!((fields(&t, &light), fields(&t, &bold)), (at_light, at_bold));
}

/// A width gives way to a right side that follows, and the other way round, at the linked weight alone: the other one keeps
/// the letter's key and its number, also where the two are out of step. Letting the link go again leaves it alone as well.
#[test]
fn a_link_of_one_weight_leaves_the_other_weight_as_it_is() {
    let one = [Arc::<str>::from("o")];
    let base = |s: &Session, master: &str| {
        let font = s.font().unwrap().clone();
        let links = links::Links::read_at(&font, None, Some(master));
        (font, links)
    };
    for (command, gives, takes) in [(WIDTH, Field::Width, Field::Right), (RIGHT, Field::Right, Field::Width)] {
        let mut s = keyed(&[(command, "o", "=H")]);
        let ids = masters(&s);
        s.execute(RIGHT, &json!({"glyphs": ["H"], "layer": ids[0], "value": 47})).unwrap();
        let bold = weight(&ids[1]);
        let light = |s: &Session| [Field::Left, Field::Right, Field::Width].map(|field| field_of_o(s, &ids[0], field));
        let before = light(&s);

        let (font, links) = base(&s, &ids[1]);
        let link = if takes == Field::Width {
            links::hold_width(&font, &links, &bold, &one, "==n", "Space")
        } else {
            links::hold(&font, &links, &bold, &[(one[0].clone(), Side::Right)], "==n", "Space")
        };
        s.execute(&link.id, &link.params).unwrap();
        assert_eq!(light(&s), before, "{takes:?}");
        let n = glyph_metric(&font, font.glyph("n").unwrap(), links::layer(font.glyph("n").unwrap(), &ids[1]).unwrap(), takes).unwrap().unwrap();
        assert_eq!(field_of_o(&s, &ids[1], takes), (n, Some("=n".to_string())), "{takes:?}");
        assert_eq!(field_of_o(&s, &ids[1], gives).1, None, "{takes:?}");
    }

    let mut s = keyed(&[(LEFT, "o", "=H")]);
    let ids = masters(&s);
    s.execute(LEFT, &json!({"glyphs": ["o"], "layer": ids[1], "value": "==n"})).unwrap();
    let (font, links) = base(&s, &ids[1]);
    let free = links::release(&font, &links, &weight(&ids[1]), &[(one[0].clone(), Side::Left)], |_, _, _| None, "Space");
    s.execute(&free.id, &free.params).unwrap();
    let left = [0, 1].map(|master: usize| field_of_o(&s, &ids[master], Field::Left));
    assert_eq!(left, [(80.0, Some("=H".to_string())), (50.0, None)]);
}

/// What a key of the left side says, as far as the tests of a drag tell keys apart.
fn left_key(font: &Font, master: &str) -> Option<(Scope, &'static str)> {
    let glyph = font.glyph("h").unwrap();
    let (scope, text) = effective_key(glyph, links::layer(glyph, master).unwrap(), links::field(Side::Left))?;
    let what = if text.contains('*') {
        "times"
    } else if text.ends_with("+10") {
        "more"
    } else {
        "same"
    };
    Some((scope, what))
}

fn left(s: &Session, master: &str) -> f64 {
    let font = s.font().unwrap();
    let glyph = font.glyph("h").unwrap();
    glyph_metric(font, glyph, links::layer(glyph, master).unwrap(), links::field(Side::Left)).unwrap().unwrap()
}

/// An h with the key `letters` for its left side and the keys `drawings` on its two masters.
fn keys_of_h(letters: Option<&str>, drawings: [Option<&str>; 2]) -> Session {
    let mut s = font();
    let ids = masters(&s);
    s.edit("no key", |font| {
        let mut h = font.glyph_mut("h")?;
        h.info.metrics_keys = Default::default();
        h.layers.iter_mut().for_each(|layer| layer.info.metrics_keys = Default::default());
        Ok(())
    })
    .unwrap();
    let mut set = |master: &str, key: String| {
        s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["h"], "layer": master, "value": key})).unwrap();
    };
    if let Some(key) = letters {
        ids.iter().for_each(|id| set(id, format!("={key}")));
    }
    for (id, key) in ids.iter().zip(drawings) {
        if let Some(key) = key {
            set(id, format!("=={key}"));
        }
    }
    s
}

/// Each drawing changes by the key it goes by, whatever the other one goes by and at whatever weight.
#[test]
fn a_drag_changes_each_drawing_by_its_own_key() {
    let keys = [None, Some("n"), Some("n*2")];
    for letters in keys {
        for drawings in keys.into_iter().flat_map(|a| keys.map(|b| [a, b])) {
            for at in ["first", "second", "between", "every"] {
                let mut s = keys_of_h(letters, drawings);
                let ids = masters(&s);
                let weight = match at {
                    "first" => weight(&ids[0]),
                    "second" => weight(&ids[1]),
                    "between" => between_masters(&s, &[500.0]),
                    _ => rules::every(s.font().unwrap(), &weight(&ids[0])),
                };
                let reached = [at != "second", at != "first"];
                let takes = |i: usize| drawings[i].is_none() && letters.is_some();
                let taken = (0..2).any(|i| reached[i] && takes(i));
                let (moves, released) = (letters == Some("n") && taken, letters == Some("n*2") && taken);
                let gives_way = letters.is_some() && !released;
                let before = [left(&s, &ids[0]), left(&s, &ids[1])];

                let font = s.font().unwrap();
                let found = links::Links::read_at(font, None, weight.nearest());
                let change = links::shift(font, &found, &weight, "h", Side::Left, 10.0, "drag");
                s.execute("command.batch", &change.params).unwrap();

                for i in 0..2 {
                    let say = format!("letter {letters:?}, drawings {drawings:?}, at {at}, drawing {i}");
                    let more = if reached[i] || moves && takes(i) { 10.0 } else { 0.0 };
                    assert_eq!(left(&s, &ids[i]), before[i] + more, "{say}");
                    let key = match drawings[i] {
                        Some("n") => Some((Scope::Local, if reached[i] { "more" } else { "same" })),
                        Some(_) => (!reached[i] || gives_way).then_some((Scope::Local, "times")),
                        None => match letters {
                            Some("n") => Some((Scope::Glyph, if moves { "more" } else { "same" })),
                            Some(_) => (!released).then_some((Scope::Glyph, "times")),
                            None => None,
                        },
                    };
                    assert_eq!(left_key(s.font().unwrap(), &ids[i]), key, "{say}");
                }
            }
        }
    }
}

/// A side that is let stand alone is only moved, whatever key it still has.
#[test]
fn a_side_that_stands_alone_is_only_moved() {
    let mut s = keys_of_h(None, [Some("n"), None]);
    let first = masters(&s)[0].clone();
    let before = left(&s, &first);
    let font = s.font().unwrap();
    let found = links::Links::read_at(font, None, Some(&first)).without("h", Side::Left);
    let change = links::shift(font, &found, &weight(&first), "h", Side::Left, 10.0, "drag");
    s.execute("command.batch", &change.params).unwrap();
    assert_eq!((left(&s, &first), left_key(s.font().unwrap(), &first)), (before + 10.0, Some((Scope::Local, "same"))));
}

/// Tab ends one number and goes to the next, over the end of the letter to the one after it; Shift with Tab goes back.
#[test]
fn tab_goes_from_number_to_number_through_the_word() {
    let mut t = opened("h");
    // Chosen after another letter it stands between those one compares with: n n o n.
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    let write = |t: &mut TestApp, text: &str, end: &str, shift: bool| {
        t.frames(4);
        t.ok("ui.text", json!({"text": text}));
        key(t, end, json!({"shift": shift}));
        t.frames(4);
    };
    key(&mut t, "=", json!({}));
    write(&mut t, "60", "Tab", false);
    write(&mut t, "50", "Tab", false);
    write(&mut t, "70", "Return", false);
    assert_eq!(sides(&t, "o", 0), (60.0, 530.0));
    assert_eq!(sides(&t, "n", 0).0, 70.0, "the letter after the o in its line");
    key(&mut t, "=", json!({}));
    t.frames(4);
    key(&mut t, "Tab", json!({"shift": true}));
    write(&mut t, "40", "Return", false);
    assert_eq!((sides(&t, "o", 0), sides(&t, "n", 0).0), ((60.0, 520.0), 70.0));
}

/// A number that is hidden while it is typed into takes its field with it: Tab goes on, and it comes back closed.
#[test]
fn a_hidden_number_is_not_typed_into() {
    let mut t = opened("o");
    press(&mut t, "Right of o");
    // A script takes the drawing away, and with it the numbers of the sides.
    t.app
        .session
        .edit("nothing drawn", |font| {
            for layer in &mut font.glyph_mut("o")?.layers {
                layer.shapes.clear();
            }
            Ok(())
        })
        .unwrap();
    t.frames(4);
    let n = sides(&t, "n", 0);
    key(&mut t, "Tab", json!({}));
    key(&mut t, "ArrowRight", json!({}));
    run_over(&mut t);
    assert_ne!(sides(&t, "n", 0), n, "Tab went on to the next letter, which is the one the arrow changes");
}

/// Up and Down move the number in a field at once, by 1, 10 and 100; a run of them is one step, also after typing.
#[test]
fn up_and_down_move_the_number_in_a_field() {
    let mut t = opened("o");
    let into = |t: &mut TestApp, field: &str| {
        let id = element(t, field);
        t.ok("ui.click", json!({"element": id}));
        t.frames(3);
    };
    let before = steps(&t);
    into(&mut t, "Left of ");
    key(&mut t, "ArrowUp", json!({}));
    assert_eq!(sides(&t, "o", 0), (41.0, 491.0));
    key(&mut t, "ArrowUp", json!({"shift": true}));
    key(&mut t, "ArrowDown", json!({"cmd": true}));
    assert_eq!(sides(&t, "o", 0), (-49.0, 401.0));
    key(&mut t, "Return", json!({}));
    run_over(&mut t);
    assert_eq!(steps(&t), before + 1);
    into(&mut t, "Advance width");
    t.ok("ui.text", json!({"text": "500"}));
    t.frames(2);
    key(&mut t, "ArrowUp", json!({}));
    assert_eq!(sides(&t, "o", 0).1, 501.0, "one more than what was typed");
    let mut t = opened("h");
    let h = sides(&t, "h", 0);
    into(&mut t, "Left of ");
    key(&mut t, "ArrowUp", json!({}));
    assert_eq!(sides(&t, "h", 0), h, "a letter to follow is no number");
}

/// Space over a text "oho" of the font's own, at its h. Space would put a letter it is asked for in a line of its own, so
/// Select goes to it first.
fn at_the_h_of_oho(size: u32) -> TestApp {
    at_the_h(json!([{"text": "oho", "size": size}]))
}

fn at_the_h(texts: Value) -> TestApp {
    let mut s = font();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": texts}})).unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = s;
    t.frames(2);
    go(&mut t, json!({"place": "edit", "tool": "select", "glyph": "h"}));
    go(&mut t, json!({"place": "edit", "tool": "space"}));
    assert!(found(&mut t, "Left of h").is_some());
    t
}

/// The keys Search shows with "Increase Left Sidebearing" and its kin: 1 unit and 10, of the side they are named for, whichever
/// one is held; a run of them is one step. Off the Mac the right side has Home and End.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_keys_of_the_spacing_commands_work_on_the_held_letter() {
    let mut t = opened("o");
    let (o, before) = (sides(&t, "o", 0), steps(&t));
    key(&mut t, "ArrowDown", json!({}));
    key(&mut t, "ArrowLeft", json!({"cmd": true}));
    key(&mut t, "ArrowLeft", json!({"cmd": true, "shift": true}));
    key(&mut t, "ArrowRight", json!({"cmd": true}));
    assert_eq!(sides(&t, "o", 0), (o.0 + 10.0, o.1 + 10.0), "the left side");
    key(&mut t, "End", json!({"cmd": true, "shift": true}));
    key(&mut t, "Home", json!({"cmd": true}));
    assert_eq!(sides(&t, "o", 0), (o.0 + 10.0, o.1 + 19.0), "the right side");
    key(&mut t, "End", json!({"alt": true}));
    assert_eq!(sides(&t, "o", 0), (o.0 + 11.0, o.1 + 19.0), "the drawing inside its width");
    run_over(&mut t);
    assert_eq!(steps(&t), before + 3);
}

/// The letters between the letters of a text take room on its lines and are no part of it: nothing holds them, Tab
/// passes over them, and the text stays as it was typed.
#[test]
fn letters_stand_between_those_of_a_text_and_are_none_of_it() {
    let mut t = at_the_h_of_oho(100);
    t.frames(4);
    let held = |t: &TestApp| t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false).to_string();
    let text = |t: &mut TestApp| t.ok("ui.inspect", json!({}))["places"]["window"]["first"]["states"]["edit"]["texts"].clone();
    let middle = |t: &mut TestApp, letter: &str| {
        let [left, right] = ["Left", "Right"].map(|side| rect(t, &format!("{side} of {letter}")));
        (left.left() + right.right()) / 2.0
    };
    // From the first o to the h. The o comes into view when it is held, which moves the h as well.
    let apart = |t: &mut TestApp| {
        key(t, "Tab", json!({"shift": true}));
        assert_eq!(held(t), "o", "{}", text(t));
        let o = middle(t, "o");
        key(t, "Tab", json!({}));
        middle(t, "h") - o
    };
    let (near, typed) = (apart(&mut t), text(&mut t));
    enter(&mut t, "Glyph before", "n");
    enter(&mut t, "Glyph after", "n");
    // The o is 490 units wide and the h 470: 480 from middle to middle, and one n of 480 more.
    let far = apart(&mut t);
    assert!(near > 10.0 && (far - 2.0 * near).abs() < 1.0, "{near} {far}");
    let n = pos2(middle(&mut t, "h") - near, rect(&mut t, "Left of h").top() - 30.0);
    drag(&mut t, PointerButton::Primary, n, pos2(n.x + 1.0, n.y));
    assert_eq!(held(&t), "h", "a press on the n holds nothing");
    key(&mut t, "Tab", json!({}));
    assert_eq!(held(&t), "o");
    assert_eq!(text(&mut t), typed);
    key(&mut t, "Tab", json!({"shift": true}));
    let after = element(&mut t, "Glyph after");
    t.ok("ui.click", json!({"element": after}));
    t.frames(3);
    key(&mut t, "Backspace", json!({}));
    key(&mut t, "Return", json!({}));
    t.frames(4);
    assert!((apart(&mut t) - near).abs() < 1.0);
}

/// Every letter of the line in use has the rooms at its sides under it, each at its side, and a line that is not in use has
/// none. No width stands with them.
#[test]
fn both_rooms_stand_under_every_letter_of_the_line_in_use() {
    let mut t = at_the_h(json!([{"text": "oho", "size": 200}, {"text": "oho", "size": 200}]));
    let (left, right) = (rect(&mut t, "Left of h"), rect(&mut t, "Right of h"));
    let wide = 1.1 * (right.right() - left.left());
    let row = Rect::from_x_y_ranges(left.left() - wide..=right.right() + wide, left.y_range());
    let mut runs: Vec<(f32, String)> =
        t.frames.texts().iter().filter(|run| row.contains(run.rect.center())).map(|run| (run.rect.left(), run.text.clone())).collect();
    runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let shown: Vec<&str> = runs.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(shown, ["40", "30", "50", "30", "40", "30"], "{runs:?}");
    let under = t.frames.texts().iter().filter(|run| run.text == "50" && (run.rect.center().x - left.center().x).abs() < 3.0).count();
    assert_eq!(under, 1, "the other line has no numbers");
    assert!(found(&mut t, "Width of h").is_none());
}

/// A click on the number of another letter takes that letter and types into the number; so does a double click.
#[test]
fn a_small_number_is_typed_into_at_a_click() {
    // They show from the start.
    let mut t = at_the_h_of_oho(300);
    key(&mut t, "Tab", json!({"shift": true}));
    let number = rect(&mut t, "Left of o");
    // It stands there too while another letter is held.
    let place = pos2(number.left() + 6.0, number.bottom() - 6.0);
    for (count, value) in [(1, 70.0), (2, 55.0)] {
        key(&mut t, "Tab", json!({}));
        assert!(found(&mut t, "Left of h").is_some());
        assert_eq!(hover(&mut t, place), CursorIcon::Text);
        t.ok("ui.click", json!({"x": place.x, "y": place.y, "count": count}));
        t.frames(4);
        t.ok("ui.text", json!({"text": value.to_string()}));
        t.ok("ui.key", json!({"key": "Return"}));
        t.frames(4);
        assert_eq!(sides(&t, "o", 0).0, value, "{count} clicks");
        assert_eq!(sides(&t, "h", 0).0, 50.0);
    }
}

/// The numbers of kerned letters have rooms that do not overlap, and in a narrow letter they stand over each other.
#[test]
fn numbers_keep_out_of_each_others_way() {
    let gap = |left, from, to| Gap { left, right: left + 1, from, to, kern: to - from };
    let ends = [(0.0, 500.0), (420.0, 900.0), (930.0, 1400.0)];
    let rooms = shares(ends.into_iter(), &[gap(0, 500.0, 420.0), gap(1, 900.0, 930.0)]);
    assert_eq!(rooms, [(0.0, 460.0), (460.0, 900.0), (930.0, 1400.0)]);
    let sizes = [vec2(14.0, 12.0), vec2(20.0, 12.0)];
    for (wide, rows) in [(100.0, 1.0), (47.0, 1.0), (46.0, 2.0), (14.0, 2.0)] {
        let across = Rangef::new(200.0, 200.0 + wide);
        let ([left, right], needed) = places(sizes, across, 50.0);
        assert_eq!(needed, rows, "{wide}");
        let apart = if rows == 1.0 {
            across.min < left.left() && left.right() < right.left() && right.right() < across.max
        } else {
            left.bottom() <= right.top()
        };
        assert!(apart, "{wide}: {left:?} {right:?}");
    }
}

/// The letter held in a place is the choice of a macro being recorded, though the window behind shows another one.
#[test]
fn a_side_moved_while_a_macro_is_recorded_is_the_side_of_the_chosen_letter() {
    let mut t = opened("n");
    t.ok("ui.menu.invoke", json!({"command": "script.recordMacro"}));
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "o"}));
    enter(&mut t, "Left of ", "70");
    let recording = t.app.session.extensions().recording.clone().unwrap();
    let steps = recording.steps[0].params["steps"].as_array().unwrap();
    assert!(!steps.is_empty() && steps.iter().all(|step| step["params"]["glyphs"] == json!({"$chosen": "glyphs"})), "{:?}", recording.steps);
}

#[test]
fn undo_during_a_run_of_arrows_takes_that_run_back() {
    let mut t = opened("n");
    let (n, before) = (sides(&t, "n", 0), steps(&t));
    for by_menu in [true, false] {
        key(&mut t, "ArrowRight", json!({}));
        assert_eq!(sides(&t, "n", 0).0, n.0 + 1.0);
        if by_menu {
            t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
        } else {
            chord(&mut t, "z");
        }
        assert_eq!((sides(&t, "n", 0), steps(&t)), (n, before), "by the menu: {by_menu}");
    }
}

/// The window commits the drag for a command; the button still held must not move the side again.
#[test]
fn a_command_during_a_drag_keeps_what_was_dragged_and_the_drag_ends() {
    let mut t = opened("n");
    let from = close_up(&mut t, "Left of n");
    let (n, before) = (sides(&t, "n", 0).0, steps(&t));
    let at = |dx: f32| pos2(from.x + dx, from.y);
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![egui::Event::PointerMoved(at(0.0))]);
    t.frame_with(vec![button(at(0.0), true)]);
    for dx in [8.0, 16.0, 24.0] {
        t.frame_with(vec![egui::Event::PointerMoved(at(dx))]);
    }
    t.frames(2);
    let dragged = sides(&t, "n", 0).0;
    assert!(dragged > n, "the drag shows: {n} {dragged}");
    t.ok("engine.execute", json!({"command": "glyph.setColorLabel", "params": {"glyphs": ["o"], "color": 1}}));
    assert_eq!(steps(&t), before + 2, "the drag and the command");
    for dx in [32.0, 40.0] {
        t.frame_with(vec![egui::Event::PointerMoved(at(dx))]);
    }
    t.frame_with(vec![button(at(40.0), false)]);
    t.frames(2);
    assert_eq!((sides(&t, "n", 0).0, steps(&t)), (dragged, before + 2));
}

/// A drag on a number of the options bar is one undo step, and moves the side by as much as the pointer went.
#[test]
fn a_number_of_the_bar_is_dragged_as_one_step() {
    let mut t = opened("o");
    let (left, before) = (sides(&t, "o", 0).0, steps(&t));
    let at = rect(&mut t, "Left sidebearing").center();
    drag(&mut t, PointerButton::Primary, at, pos2(at.x + 20.0, at.y));
    t.frames(4);
    assert!(sides(&t, "o", 0).0 > left, "{left}");
    assert_eq!(steps(&t), before + 1);
}

fn based(s: &Session) -> rules::Base {
    let font = s.font().unwrap().clone();
    rules::Base { links: std::rc::Rc::new(links::Links::read(&font, None)), font: Arc::new(font), data: s.glyph_data().ok() }
}

/// The drawing of `name` that the export calculates at `location`, and its left side, right side and width.
fn calculated(s: &Session, name: &str, location: &[f64]) -> [f64; 3] {
    let font = s.font().unwrap();
    let (space, _) = Designspace::for_static(font, location).unwrap();
    let sources = GlyphSources::of(font, &space, name).unwrap();
    let layer = interpolate_layer(font, &sources, &Location(location.to_vec()), &InterpOptions::default()).unwrap();
    let glyph = font.glyph(name).unwrap();
    let side = |side| glyph_metric(font, glyph, &layer, links::field(side)).unwrap().unwrap();
    [side(Side::Left), side(Side::Right), layer.width]
}

/// A weight at `location` as the row makes it: its blend is that of the masters alone.
fn between_masters(s: &Session, location: &[f64]) -> Weight {
    let space = Designspace::new(s.font().unwrap()).unwrap();
    let blend = master_weights(&space, &Location(location.to_vec()), &InterpOptions::default()).unwrap();
    Weight { name: "Between".into(), location: location.to_vec(), drawn: None, along: 0.0, blend }
}

/// Gives n, h and o an intermediate layer at `location`, spaced otherwise than the masters.
fn intermediate(s: &mut Session, id: &str, location: &[f64], counts: bool, names: &[&str]) {
    s.edit("an intermediate layer", |font| {
        for name in names {
            let master = font.default_master()?.id.clone();
            let axes = font.axes.clone();
            let mut glyph = font.glyph_mut(name)?;
            let mut layer = glyph.layer(&master).unwrap().clone();
            layer.id = format!("{name}-{id}");
            layer.info.attrs.coordinates = axes.at(location.iter().map(|v| Some(*v)));
            set_inactive(&mut layer, !counts);
            glyph.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    for name in names {
        let layer = format!("{name}-{id}");
        s.execute("spacing.increaseLeftSidebearing", &json!({"glyphs": [name], "layer": layer, "amount": 17})).unwrap();
        s.execute("spacing.increaseRightSidebearing", &json!({"glyphs": [name], "layer": layer, "amount": 9})).unwrap();
    }
}

/// What is typed is what shows at the place where it is typed, whatever drawings the place is calculated from.
#[test]
fn a_side_typed_between_drawings_is_the_one_that_shows() {
    // The fonts, their intermediate layers (place, whether it counts) and the places typed at.
    type Case = (fn() -> Session, &'static [(&'static [f64], bool)], &'static [&'static [f64]]);
    let cases: [Case; 5] = [
        (font, &[], &[&[500.0]]),
        (font, &[(&[600.0], true)], &[&[500.0], &[600.0], &[750.0], &[950.0]]),
        (font, &[(&[400.0], true), (&[600.0], true)], &[&[300.0], &[500.0], &[700.0]]),
        (font, &[(&[400.0], false), (&[600.0], true)], &[&[500.0]]),
        (two_axes, &[(&[600.0, 100.0], true)], &[&[500.0, 100.0], &[500.0, 90.0]]),
    ];
    for (make, layers, places) in cases {
        for location in places {
            // Left, right and width typed for a letter on its own; a letter others follow; a letter that follows; the
            // drawing moved inside its width, as a drag of the Spacing tool does.
            for what in ["left", "right", "width", "followed", "follows", "slide"] {
                let mut s = make();
                for (i, (at, counts)) in layers.iter().enumerate() {
                    intermediate(&mut s, &format!("i{i}"), at, *counts, &["n", "h", "o"]);
                }
                let (from, weight) = (based(&s), between_masters(&s, location));
                let name = match what {
                    "followed" => "n",
                    "follows" => "h",
                    _ => "o",
                };
                let [left, right, width] = calculated(&s, name, location);
                let command = match what {
                    "right" => rules::shift(&from, &Kind::Free, &weight, name, Side::Right, 42.0 - right, "Space"),
                    "width" => links::set_width(&from.font, &from.links, &weight, name, 642.0 - width, "Space"),
                    "slide" => rules::slide(&from, &Kind::Free, &weight, name, 42.0 - left, "Space"),
                    _ => rules::shift(&from, &Kind::Free, &weight, name, Side::Left, 42.0 - left, "Space"),
                };
                s.execute(&command.id, &command.params).unwrap();
                let now = calculated(&s, name, location);
                let (at, want) = match what {
                    "right" => (1, 42.0),
                    "width" => (2, 642.0),
                    _ => (0, 42.0),
                };
                let say = format!("{what} at {location:?} with {layers:?}");
                assert_eq!(now[at].round(), want, "{say}");
                if what == "followed" {
                    assert_eq!(calculated(&s, "h", location)[0].round(), 42.0, "{say}: the follower");
                }
                s.execute("edit.undo", &json!({})).unwrap();
                assert_eq!(calculated(&s, name, location), [left, right, width], "{say}: one undo step");
            }
        }
    }
}

/// Letters that follow each other need not have the same intermediate layers.
#[test]
fn a_linked_side_between_drawings_with_layers_of_its_own() {
    // Only the n, which the h follows, has a layer: typing at the h moves the masters of the n, and the h shows the number.
    let mut s = font();
    intermediate(&mut s, "i", &[600.0], true, &["n"]);
    let (from, weight) = (based(&s), between_masters(&s, &[500.0]));
    let now = calculated(&s, "h", &[500.0])[0];
    assert_eq!(rules::stopped(&from, &Kind::Free, &weight, "h", &[Side::Left]), None);
    let command = rules::shift(&from, &Kind::Free, &weight, "h", Side::Left, 42.0 - now, "Space");
    s.execute(&command.id, &command.params).unwrap();
    assert_eq!(calculated(&s, "h", &[500.0])[0].round(), 42.0);

    // Only the h has one: the n has no drawing that could give the h its number there.
    let mut s = font();
    intermediate(&mut s, "i", &[600.0], true, &["h"]);
    let (from, weight) = (based(&s), between_masters(&s, &[500.0]));
    assert_eq!(rules::stopped(&from, &Kind::Free, &weight, "h", &[Side::Left]), Some(rules::Stop::Lacks("n".into())));

    // Every weight reaches the layers each letter has, whichever letter has them.
    for held in ["n", "h"] {
        let mut s = font();
        intermediate(&mut s, "i", &[600.0], true, &["n"]);
        intermediate(&mut s, "j", &[600.0], true, &["h"]);
        let from = based(&s);
        let all = rules::every(&from.font, &between_masters(&s, &[500.0]));
        let places: [&[f64]; 3] = [&[100.0], &[600.0], &[900.0]];
        let before = places.map(|at| calculated(&s, held, at)[0]);
        let command = rules::shift(&from, &Kind::Free, &all, held, Side::Left, 5.0, "Space");
        s.execute(&command.id, &command.params).unwrap();
        assert_eq!(places.map(|at| calculated(&s, held, at)[0]), before.map(|v| v + 5.0), "{held}");
    }
}

/// A key on an intermediate layer is in step when it has what the other letter has at that place.
#[test]
fn a_followed_side_at_an_intermediate_layer_is_not_out_of_step() {
    let mut s = font();
    intermediate(&mut s, "i", &[600.0], true, &["n", "h"]);
    for place in [500.0, 600.0] {
        let weight = between_masters(&s, &[place]);
        assert_eq!(agree::asked(s.font().unwrap(), None, &weight, "h", Side::Left), None, "{place}");
    }
}

/// A key on a plain alternate layer reads the other letter's master, so that is the drawing that moves.
#[test]
fn a_follower_in_an_alternate_range_gets_the_typed_number() {
    let mut s = font();
    s.edit("alternate layers from 400 on", |font| {
        for name in ["n", "h"] {
            let master = font.default_master()?.id.clone();
            let mut glyph = font.glyph_mut(name)?;
            let mut layer = glyph.layer(&master).unwrap().clone();
            layer.id = format!("{name}-alt");
            layer.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(400.0), max: None }]);
            glyph.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    s.execute("spacing.increaseLeftSidebearing", &json!({"glyphs": ["n"], "layer": "n-alt", "amount": 17})).unwrap();
    let (from, weight) = (based(&s), between_masters(&s, &[500.0]));
    let now = calculated(&s, "h", &[500.0])[0];
    assert_eq!(rules::stopped(&from, &Kind::Free, &weight, "h", &[Side::Left]), None);
    let command = rules::shift(&from, &Kind::Free, &weight, "h", Side::Left, 42.0 - now, "Space");
    s.execute(&command.id, &command.params).unwrap();
    assert_eq!(calculated(&s, "h", &[500.0])[0].round(), 42.0);
}

/// Intermediate layers stand at the same place whatever master each names.
#[test]
fn a_leader_layer_of_another_master_at_the_same_place_moves() {
    let mut s = font();
    intermediate(&mut s, "i", &[600.0], true, &["n", "h"]);
    s.edit("the layer of n names Bold", |font| {
        for layer in &mut font.glyph_mut("n")?.layers {
            if layer.id == "n-i" {
                layer.master = "m02".into();
            }
        }
        Ok(())
    })
    .unwrap();
    let (from, weight) = (based(&s), between_masters(&s, &[500.0]));
    assert_eq!(rules::stopped(&from, &Kind::Free, &weight, "h", &[Side::Left]), None);
    let now = calculated(&s, "h", &[500.0])[0];
    let command = rules::shift(&from, &Kind::Free, &weight, "h", Side::Left, 42.0 - now, "Space");
    s.execute(&command.id, &command.params).unwrap();
    assert_eq!(calculated(&s, "h", &[500.0])[0].round(), 42.0);
}

/// An intermediate layer whose key has no value keeps its room, and does not keep the masters from changing.
#[test]
fn a_layer_whose_key_has_no_value_stops_nothing() {
    let mut s = font();
    intermediate(&mut s, "i", &[600.0], true, &["h"]);
    // The masters of n no longer match, so n cannot be calculated at the layer of h.
    s.edit("n does not interpolate", |font| {
        let mut glyph = font.glyph_mut("n")?;
        for layer in &mut glyph.layers {
            if layer.id == "m02" {
                let more = layer.shapes[0].clone();
                layer.shapes.push(more);
            }
        }
        Ok(())
    })
    .unwrap();
    let left = |s: &Session, name: &str, id: &str| {
        let font = s.font().unwrap();
        let glyph = font.glyph(name).unwrap();
        glyph_metric(font, glyph, links::layer(glyph, id).unwrap(), Field::Left).unwrap().unwrap()
    };
    let light = masters(&s)[0].clone();
    let (from, at) = (based(&s), between_masters(&s, &[500.0]));
    let layer = left(&s, "h", "h-i");
    let before = left(&s, "h", &light);
    let all = rules::every(&from.font, &at);
    let command = rules::shift(&from, &Kind::Free, &all, "n", Side::Left, 5.0, "Space");
    s.execute(&command.id, &command.params).unwrap();
    assert_eq!((left(&s, "h", &light), left(&s, "h", "h-i")), (before + 5.0, layer));

    let from = based(&s);
    let follow = links::follow(&from.font, &from.links, &[(("h".into(), Side::Left), 3.0)], &("n".into(), Side::Left), "Space");
    s.execute(&follow.id, &follow.params).unwrap();
    assert_eq!(left(&s, "h", &light), left(&s, "n", &light) + 3.0);
}
