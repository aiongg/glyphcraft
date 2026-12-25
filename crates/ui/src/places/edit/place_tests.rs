//! The places of the lines of Edit over whole ways through the window: one table over fonts with other axes, and the cases in
//! which two things happen at once.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2};
use glyphcraft_model::PerAxis;
use glyphcraft_window::Action;
use glyphcraft_window::edit::EditAct;
use serde_json::{Value, json};

use super::asked::Wish;
use super::axes_tests::{PLACES, at_labels, canvas, fields, first, go_on, here, lines, of, opened, pass, rows, three, window};
use super::texts::{Spot, TextId, spell};
use super::{Canvas, Edit, Hit, Phase, Place, PlaceCx, Pointer, word_at};
use crate::places::frame::arrange::Beside;
use crate::places::shared::stand::Stand;
use crate::places::testing::{font_at, found, go, n_at, optical, rect, sides, type_into};
use crate::testing::TestApp;

/// The axes of a font, and where its masters stand. It starts from the first one.
type Made = (&'static [&'static str], &'static [&'static [f64]]);

const ONE: Made = (&["wght"], &[&[100.0], &[900.0]]);
const TWO: Made = (&["wght", "opsz"], &[&[100.0, 18.0], &[900.0, 18.0], &[100.0, 72.0], &[900.0, 72.0]]);
const OWN_AXIS: Made = (
    &["wght", "opsz", "wdth", "GRAD"],
    &[&[100.0, 18.0, 100.0, 0.0], &[900.0, 18.0, 100.0, 0.0], &[100.0, 72.0, 100.0, 0.0], &[100.0, 18.0, 75.0, 0.0], &[100.0, 18.0, 100.0, 150.0]],
);
const NO_WEIGHT: Made = (&["opsz", "SOFT"], &[&[18.0, 0.0], &[72.0, 0.0], &[18.0, 100.0]]);
const NO_AXIS: Made = (&[], &[&[]]);
/// Nothing is drawn at 900 and 75.
const NO_CORNER: Made = (&["wght", "wdth"], &[&[100.0, 100.0], &[900.0, 100.0], &[100.0, 75.0]]);
const SIX: Made = (
    &["wght", "opsz", "wdth", "slnt", "GRAD", "SOFT"],
    &[
        &[100.0, 18.0, 100.0, 0.0, 0.0, 0.0],
        &[900.0, 18.0, 100.0, 0.0, 0.0, 0.0],
        &[100.0, 72.0, 100.0, 0.0, 0.0, 0.0],
        &[100.0, 18.0, 75.0, 0.0, 0.0, 0.0],
        &[100.0, 18.0, 100.0, -10.0, 0.0, 0.0],
        &[100.0, 18.0, 100.0, 0.0, 150.0, 0.0],
        &[100.0, 18.0, 100.0, 0.0, 0.0, 100.0],
    ],
);

fn on_side<R>(t: &mut TestApp, second: bool, f: impl FnOnce(&mut dyn Place, &mut PlaceCx<'_>) -> R) -> R {
    let mut places = t.app.places.take().unwrap();
    let out = places.with(&mut t.app, second, f).unwrap();
    t.app.places = Some(places);
    out
}

fn line(text: &str, at: &[f64]) -> Value {
    json!({"text": text, "size": 30.0, "weight": {"name": "", "at": at, "axes": true}})
}

/// Every line stands at its place of `expected`, the window at `stands`, and the width everything reads is that of the master there.
fn check(t: &TestApp, masters: &[&[f64]], expected: &[Vec<f64>], stands: &[f64], what: &str) {
    assert_eq!((lines(t).as_slice(), window(t).as_slice()), (expected, stands), "{what}");
    if let Some(master) = masters.iter().position(|at| *at == stands) {
        let view = t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap();
        assert_eq!(view.get("n").width, n_at(master).1, "{what}: the width at M{master}");
    }
}

/// Two lines in a font with these axes: led along every axis, opened at a place, left and come back to, written at, and beside
/// another screen. After each step one line has moved, or none.
fn walk((axes, masters): Made) {
    let (start, end) = (masters[0], masters[masters.len() - 1]);
    let texts = json!({"texts": [line("n", start), line("nn", end)]});
    let mut t = opened(font_at(axes, masters), &texts, json!({"glyph": "n"}));
    let mut now = vec![start.to_vec(), end.to_vec()];
    check(&t, masters, &now, start, "as it opens");

    for (axis, tag) in axes.iter().enumerate() {
        let far = masters.iter().map(|at| at[axis]).find(|v| *v != start[axis]).unwrap();
        for v in [far, (far + start[axis]) / 2.0, start[axis]] {
            go(&mut t, json!({"place": "edit", "fit": false, "axes": {*tag: v}}));
            t.frames(4);
            now[0][axis] = v;
            let there = now[0].clone();
            check(&t, masters, &now, &there, &format!("{tag} at {v}"));
        }
    }

    let named = |at: &[f64]| axes.iter().zip(at).map(|(tag, v)| ((*tag).to_string(), json!(v))).collect::<serde_json::Map<_, _>>();
    // Where a line stands, and where none does.
    for at in masters.iter().rev() {
        go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false, "axes": named(at)}));
        t.frames(6);
        check(&t, masters, &now, at, &format!("n opened at {at:?}"));
    }
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false, "axes": named(end)}));
    t.frames(4);
    for place in ["glyphs", "edit"] {
        go(&mut t, json!({"place": place}));
        t.frames(4);
        check(&t, masters, &now, end, place);
    }

    // What is written goes to the master of the line in use, and Undo takes it from there.
    let left = |t: &TestApp| (0..masters.len()).map(|master| sides(t, "n", master).0).collect::<Vec<_>>();
    let before = left(&t);
    let field = fields(&mut t, "Left sidebearing").last().unwrap().0.clone();
    type_into(&mut t, &field, "77");
    let mut written = before.clone();
    written[masters.len() - 1] = 77.0;
    assert_eq!(left(&t), written, "written at {end:?}");
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(4);
    assert_eq!(left(&t), before, "after Undo");
    check(&t, masters, &now, end, "after Undo");

    // A screen beside Edit leads the line in use while it is linked, and only itself when it is not.
    t.beside(Some(("glyphs", Beside::Right)));
    t.frames(4);
    for linked in [true, false] {
        t.link(linked);
        t.frames(3);
        let to = if linked { start } else { end };
        on_side(&mut t, true, |_, cx| cx.move_to(Stand::new(to.to_vec(), None)));
        t.frames(4);
        now[1] = start.to_vec();
        check(&t, masters, &now, start, &format!("linked: {linked}"));
        let beside = t.app.places.as_ref().unwrap().view_of(&t.app.view.state, true).unwrap().weight().unwrap().location.clone();
        assert_eq!(beside, to, "linked: {linked}");
    }
}

#[test]
fn lines_on_one_axis() {
    walk(ONE);
}

#[test]
fn lines_on_weight_and_optical_size() {
    walk(TWO);
}

#[test]
fn lines_on_four_axes_with_one_of_the_fonts_own() {
    walk(OWN_AXIS);
}

#[test]
fn lines_on_axes_without_a_weight() {
    walk(NO_WEIGHT);
}

#[test]
fn lines_in_a_font_without_axes() {
    walk(NO_AXIS);
}

#[test]
fn lines_where_a_corner_has_no_master() {
    walk(NO_CORNER);
}

#[test]
fn lines_on_six_axes() {
    walk(SIX);
}

/// The track of an axis in the strip.
fn track(t: &mut TestApp, name: &str) -> Rect {
    let all = t.ok("ui.elements", json!({"role": "slider", "prefix": name, "limit": 2000}));
    let one = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == name && e["rect"].is_array());
    let at = |i: usize| one.unwrap_or_else(|| panic!("no track {name} in {all}"))["rect"][i].as_f64().unwrap() as f32;
    Rect::from_min_max(pos2(at(0), at(1)), pos2(at(2), at(3)))
}

fn button(t: &mut TestApp, pos: Pos2, pressed: bool) {
    t.frame_with(vec![Event::PointerMoved(pos)]);
    t.frame_with(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
}

/// While an axis is dragged the window shows the place, a save writes the one before, and Escape goes back to that. The letter stays
/// held, and the button that comes up later moves nothing.
#[test]
fn escape_gives_a_drag_on_the_strip_up() {
    let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
    let room = track(&mut t, "Optical size");
    let end = pos2(room.right() - 8.0, room.center().y);
    button(&mut t, room.center(), true);
    t.frame_with(vec![Event::PointerMoved(end)]);
    t.frames(2);
    assert_eq!((window(&t), lines(&t)), (vec![100.0, 72.0], PLACES.map(|at| at.to_vec()).to_vec()), "in the drag");
    let escape = |pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    t.frame_with(vec![escape(true)]);
    t.frame_with(vec![escape(false)]);
    t.frames(2);
    assert_eq!(window(&t), PLACES[0], "after Escape");
    button(&mut t, end, false);
    t.frames(4);
    assert_eq!((window(&t), lines(&t)), (PLACES[0].to_vec(), PLACES.map(|at| at.to_vec()).to_vec()));
    assert_eq!(&*t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false), "n");
    assert!(found(&mut t, "Delete Line").is_some(), "the line is still in use");
}

/// A drag along the weight from the first row of a line over the second to the third: the rows stay, and the third is held.
#[test]
fn a_drag_on_the_strip_passes_over_the_other_rows_of_the_line() {
    let own = |v: f64| json!({"weight": {"name": "", "at": [v, 18.0], "axes": true}});
    let mut text = line("n\nn\nn", &PLACES[0]);
    text["lines"] = json!({"0": own(100.0), "1": own(500.0), "2": own(900.0)});
    let mut t = opened(optical(), &json!({"texts": [text]}), json!({"glyph": "n"}));
    let room = track(&mut t, "Weight");
    let (from, end) = (pos2(room.left() + 8.0, room.center().y), pos2(room.right() - 8.0, room.center().y));
    let stored = |t: &TestApp| crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref())["texts"].clone();
    let before = stored(&t);
    button(&mut t, from, true);
    for part in 1..=8u8 {
        t.frame_with(vec![Event::PointerMoved(from + (end - from) * (f32::from(part) / 8.0))]);
    }
    assert_eq!(window(&t), [900.0, 18.0]);
    button(&mut t, end, false);
    t.frames(4);
    assert_eq!((window(&t), stored(&t)), (vec![900.0, 18.0], before));
}

/// A drag on two axes at once, as on the map in Masters: a row whose place it rests on is left alone, and when it ends all rows go
/// along on the axis on which they agree.
#[test]
fn a_drag_on_two_axes_leaves_the_row_it_rests_on() {
    let own = |v: f64| json!({"weight": {"name": "", "at": [v, 18.0], "axes": true}});
    let mut text = line("n\nn", &PLACES[0]);
    text["lines"] = json!({"0": own(100.0), "1": own(900.0)});
    let (mut t, mut canvas, ids) = canvas(&json!({"texts": [text]}));
    pass(&mut t, |cx| {
        canvas.hold(first(ids[0]), cx);
        let row = canvas.line_in_use().unwrap();
        for (to, shown) in [([900.0, 18.0], [900.0, 18.0]), ([500.0, 72.0], [900.0, 72.0])] {
            canvas.move_to(row, Stand::new(to.to_vec(), None), true, None, cx);
            for _ in 0..3 {
                canvas.pass_over(true, cx);
                assert_eq!((rows(&canvas, ids[0]), here(cx).0), (vec![to.to_vec(), shown.to_vec()], to.to_vec()), "on the way");
                assert_eq!(canvas.line_in_use(), Some(row));
            }
        }
        canvas.pass_over(false, cx);
        assert_eq!(rows(&canvas, ids[0]), [[500.0, 72.0], [900.0, 72.0]]);
        assert_eq!((canvas.line_in_use(), here(cx).0), (Some(row), vec![500.0, 72.0]));
    });
}

/// A drag on the map in Masters, linked beside Edit: it rests where the second row stands and goes on. The held row alone has
/// moved at the end, and none has after Escape.
#[test]
fn a_drag_on_the_map_in_masters_moves_the_held_row_at_its_end() {
    let own = |v: f64| json!({"weight": {"name": "", "at": [v, 18.0], "axes": true}});
    // Where the rows stand, as a save writes it: a row without a place of its own is at that of the text.
    let stored = |t: &TestApp| -> Vec<Vec<f64>> {
        let edit = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
        let text = &edit["texts"]["texts"][0];
        let at = |weight: &Value| Some(weight["at"].as_array()?.iter().map(|v| v.as_f64().unwrap()).collect::<Vec<f64>>());
        ["0", "1", "2"].iter().map(|row| at(&text["lines"][*row]["weight"]).or_else(|| at(&text["weight"])).unwrap()).collect()
    };
    for escapes in [false, true] {
        let mut text = line("n\nn\nn", &PLACES[0]);
        text["lines"] = json!({"0": own(100.0), "1": own(500.0), "2": own(900.0)});
        let mut t = opened(optical(), &json!({"texts": [text]}), json!({"glyph": "n"}));
        t.beside(Some(("weights", Beside::Right)));
        t.link(true);
        t.frames(3);
        go(&mut t, json!({"place": "weights", "second": true, "view": "masters"}));
        t.frames(3);
        let before = stored(&t);
        assert_eq!((window(&t), before.as_slice()), (vec![100.0, 18.0], &[vec![100.0, 18.0], vec![500.0, 18.0], vec![900.0, 18.0]][..]));

        let [from, near, far] = ["Regular", "Medium", "Bold"].map(|name| rect(&mut t, &format!("{name} on map")).center());
        let end = near + (far - near) * 0.5;
        button(&mut t, from, true);
        for at in [from + (near - from) * 0.5, near] {
            t.frame_with(vec![Event::PointerMoved(at)]);
        }
        t.frames(3);
        assert_eq!((window(&t), stored(&t)), (vec![500.0, 18.0], before.clone()), "it rests at the second row");
        t.frame_with(vec![Event::PointerMoved(end)]);
        t.frames(3);
        let there = window(&t);
        assert!(there[0] > 560.0 && there[0] < 840.0 && there[1] == 18.0, "{there:?}");
        assert_eq!(stored(&t), before, "on the way");
        let mut after = before.clone();
        if escapes {
            let escape = |pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            t.frame_with(vec![escape(true)]);
            t.frame_with(vec![escape(false)]);
            t.frames(2);
        } else {
            after[0] = there;
        }
        button(&mut t, end, false);
        t.frames(4);
        assert_eq!((window(&t), stored(&t)), (after[0].clone(), after), "Escape: {escapes}");
    }
}

/// What was dragged is there no more, so nobody says that the drag goes on: the line has the last value.
#[test]
fn a_drag_nobody_goes_on_with_ends_at_its_last_value() {
    let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
    on_side(&mut t, false, |_, cx| cx.drag_to(Stand::new(vec![300.0, 40.0], None)));
    assert_eq!((window(&t), lines(&t)[0].as_slice()), (vec![300.0, 40.0], PLACES[0].as_slice()));
    t.frames(3);
    assert_eq!(lines(&t), [[300.0, 40.0], PLACES[1], PLACES[2]]);
}

/// Another font comes to the front, and a command and a panel ask before the window has shown it: what they ask is of the lines of
/// that font, and one that is meant for a line of the font before moves none.
#[test]
fn a_place_asked_for_as_another_font_comes_moves_no_line_of_the_first() {
    let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
    let before = t.edit(false).line_in_use();
    assert!(before.is_some());
    let other = glyphcraft_model::Font::clone(optical().font().unwrap());
    t.app.session.add_document(other, None).unwrap();
    go(&mut t, json!({"place": "edit", "fit": false, "axes": {"wght": 900, "opsz": 72}}));
    t.frames(4);
    assert_eq!(window(&t), [900.0, 72.0]);
    let there = lines(&t);
    let wish = Wish::Move { line: before, to: Stand::new(vec![100.0, 6.0], None), drag: false, visit: 0 };
    on_side(&mut t, false, |made, cx| made.lead(wish, cx));
    t.frames(3);
    assert_eq!((window(&t), lines(&t)), (vec![900.0, 72.0], there));
    t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 0}}));
    t.frames(4);
    assert_eq!((window(&t), lines(&t)), (PLACES[0].to_vec(), PLACES.map(|at| at.to_vec()).to_vec()), "the first font");
}

/// The word n o h is opened at its h, at `at` or wherever it stands. It waits until the lines are shaped.
fn open_word(canvas: &mut Canvas, at: Option<Stand>, cx: &mut PlaceCx<'_>) {
    let word = word_at(&json!({"glyph": "h", "word": "noh", "item": 2}), &Arc::from("h"), at).unwrap();
    canvas.act(cx, EditAct::Wait(word));
}

/// The window over [`optical`] in Edit with the lines `texts` and Glyphs linked beside it, for [`picked_beside`].
fn with_glyphs(texts: &Value) -> TestApp {
    let mut t = opened(optical(), texts, json!({"glyph": "n"}));
    t.beside(Some(("glyphs", Beside::Right)));
    t.link(true);
    t.frames(4);
    t
}

/// The letter `name` is picked in the screen that is linked beside.
fn picked_beside(canvas: &mut Canvas, name: &str, cx: &mut PlaceCx<'_>) {
    let doc = cx.view.doc.id;
    cx.app.act(&Action::Glyph { doc, second: true, glyph: Arc::from(name), one: true, passes: true });
    canvas.see(&cx.app.view.state, cx.second);
}

/// A word is opened while the lines are still being shaped, and before it is there somebody presses another line: that line is in
/// use then, and nothing leads away from it. Without a press the word comes.
#[test]
fn a_press_on_a_line_ends_the_wait_for_a_word() {
    for presses in [true, false] {
        let texts = json!({"texts": PLACES.map(|at| line("n", &at))});
        let mut t = opened(optical(), &texts, json!({"glyph": "n"}));
        let mut edit = Edit::default();
        pass(&mut t, |cx| edit.begin(cx));
        let second = edit.canvas.texts().mine()[1].id;
        // Not yet shaped.
        edit.canvas.whole = false;
        pass(&mut t, |cx| {
            open_word(&mut edit.canvas, Some(Stand::new(vec![900.0, 72.0], None)), cx);
            edit.arrive(cx);
        });
        assert!(edit.canvas.mine().waits().is_some(), "it waits");
        if presses {
            pass(&mut t, |cx| {
                let at = pos2(0.0, 0.0);
                let hit = Hit::of(&edit.canvas.laid, &edit.canvas.eye, at);
                let pointer = Pointer { phase: Phase::Press, at, from: at, mods: Modifiers::NONE, hit };
                edit.pressed_at(&pointer, cx);
                edit.canvas.hold(first(second), cx);
            });
        }
        pass(&mut t, |cx| {
            go_on(&mut edit.canvas, cx);
            assert!(edit.canvas.whole);
            edit.arrive(cx);
            let stands = if presses { PLACES[1] } else { [900.0, 72.0] };
            assert_eq!((here(cx).0, edit.canvas.texts().strip().is_some()), (stands.to_vec(), !presses), "presses: {presses}");
        });
        assert_eq!(of(&edit.canvas)[..3], PLACES.map(|at| at.to_vec()));
    }
}

/// While a word waits for the lines to be shaped the person goes on, here or in the linked side: the word does not lead away from
/// there. What the canvas does by itself meanwhile, or a drag that was under way, leaves it waiting.
#[test]
fn a_word_waits_until_the_person_goes_on() {
    type Does = fn(&mut Edit, TextId, &mut PlaceCx<'_>);
    let cases: [(&str, bool, Does); 13] = [
        ("nothing", true, |_, _, _| {}),
        ("the letter that is held already", true, |edit, _, cx| edit.canvas.hold(edit.canvas.held_spot().unwrap(), cx)),
        ("the letter of the word in the linked side", true, |edit, _, cx| picked_beside(&mut edit.canvas, "h", cx)),
        ("a letter no line has in the linked side", false, |edit, _, cx| picked_beside(&mut edit.canvas, "H", cx)),
        ("the neighbour of a letter that is gone", true, |edit, second, cx| edit.canvas.by_itself(cx, |canvas, cx| canvas.hold(first(second), cx))),
        ("another letter", false, |edit, second, cx| edit.canvas.hold(first(second), cx)),
        ("the letter that is held already in the linked side", false, |edit, _, cx| picked_beside(&mut edit.canvas, "n", cx)),
        ("the line moves", false, |edit, _, cx| {
            let line = edit.canvas.line_in_use().unwrap();
            edit.canvas.move_to(line, Stand::new(vec![300.0, 40.0], None), false, None, cx);
        }),
        ("a drag begins", false, |edit, _, cx| {
            let line = edit.canvas.line_in_use().unwrap();
            edit.canvas.move_to(line, Stand::new(vec![300.0, 40.0], None), true, None, cx);
        }),
        ("another line as a whole", false, |edit, second, cx| edit.canvas.choose_line(second, cx)),
        ("nothing is selected", false, |edit, _, cx| edit.canvas.deselect(cx)),
        ("the letter is let go of", false, |edit, _, cx| edit.canvas.let_go(cx)),
        ("another tool", false, |edit, _, cx| edit.choose("text", cx)),
    ];
    for (what, comes, does) in cases {
        let texts = json!({"texts": PLACES.map(|at| line("n", &at))});
        let mut t = with_glyphs(&texts);
        let mut edit = Edit::default();
        pass(&mut t, |cx| {
            edit.begin(cx);
            edit.canvas.go_on(cx);
            let ids: Vec<_> = edit.canvas.texts().mine().iter().map(|text| text.id).collect();
            edit.canvas.hold(first(ids[0]), cx);
            // Not yet shaped again.
            edit.canvas.whole = false;
            open_word(&mut edit.canvas, Some(Stand::new(vec![900.0, 72.0], None)), cx);
            does(&mut edit, ids[1], cx);
            edit.canvas.whole = true;
            edit.canvas.go_on(cx);
            edit.arrive(cx);
            assert_eq!(edit.canvas.texts().strip().is_some(), comes, "{what}: the word");
        });
    }
    // The drag was under way as the word was opened.
    let mut t = opened(optical(), &json!({"texts": [line("n", &PLACES[0])]}), json!({"glyph": "n"}));
    let mut edit = Edit::default();
    pass(&mut t, |cx| {
        edit.begin(cx);
        edit.canvas.go_on(cx);
        let row = edit.canvas.line_in_use().unwrap();
        edit.canvas.move_to(row, Stand::new(vec![300.0, 40.0], None), true, None, cx);
        open_word(&mut edit.canvas, None, cx);
        edit.canvas.move_to(row, Stand::new(vec![310.0, 40.0], None), true, None, cx);
        assert!(edit.canvas.mine().waits().is_some());
    });
}

/// While the lines are being shaped, the letters the linked side goes to and those one holds here come in any order: the last one is
/// held once the lines are there.
#[test]
fn the_last_letter_counts_after_a_wait() {
    // The items of the word n o h. A step of the linked side goes by the name, one here by the item.
    type Step = fn(usize) -> (bool, usize);
    let (linked, here): (Step, Step) = (|item| (true, item), |item| (false, item));
    let cases = [
        vec![linked(1)],
        vec![linked(1), linked(0)],
        vec![linked(1), linked(2)],
        vec![linked(1), here(2)],
        vec![here(2), linked(1)],
        vec![linked(1), here(2), linked(0)],
        vec![linked(2), linked(1), linked(0)],
        vec![linked(0), here(1), here(0)],
    ];
    for steps in cases {
        let texts = json!({"texts": [line("noh", &PLACES[0])]});
        let mut t = with_glyphs(&texts);
        let mut edit = Edit::default();
        pass(&mut t, |cx| {
            edit.begin(cx);
            edit.canvas.go_on(cx);
            let text = edit.canvas.texts().mine()[0].id;
            edit.canvas.hold(first(text), cx);
            assert!(edit.canvas.whole);
            // Not yet shaped again.
            edit.canvas.whole = false;
            for (follows, item) in &steps {
                if *follows {
                    picked_beside(&mut edit.canvas, ["n", "o", "h"][*item], cx);
                } else {
                    edit.canvas.hold(Spot { item: *item, ..first(text) }, cx);
                }
            }
            edit.canvas.go_on(cx);
            let last = steps.last().map(|(_, item)| ["n", "o", "h"][*item]);
            assert_eq!(edit.canvas.held().map(|(_, letter)| &*letter.name), last, "{steps:?}");
        });
    }
}

/// Letters that are opened one after the other at a place where no line stands come in one offered line.
#[test]
fn three_letters_opened_at_a_place_leave_one_line_more() {
    let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
    for letter in ["n", "h", "o"] {
        go(&mut t, json!({"place": "edit", "glyph": letter, "fit": false, "axes": {"wght": 900, "opsz": 72}}));
        t.frames(8);
        assert_eq!((window(&t), lines(&t)), (vec![900.0, 72.0], PLACES.map(|at| at.to_vec()).to_vec()), "{letter}");
        assert_eq!(at_labels(&mut t, "Optical size").len(), 4, "{letter}");
    }
}

/// A line that was saved at a master is still at that master in the file that is opened again: it goes along when the master moves,
/// and comes back with Undo.
#[test]
fn a_line_from_a_file_goes_along_with_its_master() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-line-places-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Lines.glyphcraft");
    let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": path, "strict": false}}));
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.ok("engine.execute", json!({"command": "file.open", "params": {"path": path}}));
    t.frames(4);
    go(&mut t, json!({"place": "edit", "fit": false}));
    t.frames(4);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(lines(&t), PLACES);
    let moved = |font: &mut glyphcraft_model::Font| {
        Arc::make_mut(&mut font.masters)[3].location = PerAxis::as_read(vec![800.0, 6.0]);
        Ok(())
    };
    t.app.session.edit("a master goes elsewhere", moved).unwrap();
    t.frames(3);
    assert_eq!(lines(&t), [PLACES[0], [800.0, 6.0], PLACES[2]]);
    t.app.session.execute("edit.undo", &json!({})).unwrap();
    t.frames(3);
    assert_eq!(lines(&t), PLACES);
}

/// A letter chosen in Glyphs beside Edit is held in a line that has it, which moves no line. One that no line has changes nothing
/// in Edit, and nothing is offered.
#[test]
fn a_letter_chosen_in_linked_glyphs_is_held_where_a_line_has_it() {
    let mut texts = three();
    texts["texts"][0]["text"] = json!("n");
    let mut t = opened(optical(), &texts, json!({"glyph": "n"}));
    t.beside(Some(("glyphs", Beside::Right)));
    t.frames(4);
    let labels = at_labels(&mut t, "Optical size").len();
    for (letter, nth, held) in [("h", 1, "h"), ("H", 2, "H"), ("o", 2, "H"), ("n", 0, "n")] {
        on_side(&mut t, true, |_, cx| cx.hold(letter));
        t.frames(5);
        let places = t.app.places.as_ref().unwrap();
        assert_eq!((&*places.glyph_of(&t.app.view.state, false), &*places.glyph_of(&t.app.view.state, true)), (held, letter));
        assert_eq!((window(&t), lines(&t)), (PLACES[nth].to_vec(), PLACES.map(|at| at.to_vec()).to_vec()), "{letter}");
        assert_eq!(at_labels(&mut t, "Optical size").len(), labels, "{letter}: nothing is offered");
    }
}

/// What the state has of the Edit on a side: the words of its lines, their names and the held letter.
fn stock(t: &TestApp, second: bool) -> (Vec<(TextId, String)>, Option<Spot>) {
    let edit = t.edit(second);
    (edit.texts().mine().iter().map(|text| (text.id, spell(text.items.items()))).collect(), edit.held())
}

/// Types an o before the line at `nth` of a side and holds it.
fn put_o_before(t: &mut TestApp, second: bool, nth: usize) {
    let items = pass(t, |cx| cx.view.doc.items("o", 1));
    let text = t.edit(second).texts().mine()[nth].id;
    assert!(t.act_edit(second, EditAct::Write { text, range: 0..0, items }));
    t.act_edit(second, EditAct::Hold { spot: first(text), letter: Some(Arc::from("o")) });
    t.frames(4);
}

/// Another place takes that of the Edit on the second side. When Edit shows there again it has the lines it had, with their undo
/// steps, and not those of the first side.
#[test]
fn edit_has_its_lines_again_after_another_place_showed_on_its_side() {
    let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
    go(&mut t, json!({"place": "edit", "second": true}));
    t.link(false);
    t.frames(4);
    let own = stock(&t, false);
    put_o_before(&mut t, true, 1);
    let there = stock(&t, true);
    assert_eq!(there.0.iter().map(|(_, words)| words.as_str()).collect::<Vec<_>>(), ["no", "oh", "H"]);
    for place in ["glyphs", "edit"] {
        go(&mut t, json!({"place": place, "second": true}));
        t.frames(6);
        assert_eq!((stock(&t, true), stock(&t, false)), (there.clone(), own.clone()), "{place}");
    }
    assert!(t.act_edit(true, EditAct::Step { redo: false, alone: false }));
    assert_eq!(stock(&t, true).0[1], (there.0[1].0, "h".to_string()), "the step from before is taken back");
}

/// The lines of a font that went behind another one are there when it comes back, with the held letter and their undo steps. The
/// other font has its own.
#[test]
fn the_lines_of_a_font_wait_behind_another_one() {
    let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
    put_o_before(&mut t, false, 1);
    let there = stock(&t, false);
    let other = glyphcraft_model::Font::clone(optical().font().unwrap());
    t.app.session.add_document(other, None).unwrap();
    t.frames(6);
    let behind = stock(&t, false);
    assert!(!behind.0.is_empty() && behind.0.iter().all(|(id, _)| there.0.iter().all(|(own, _)| own != id)));
    for (index, expected) in [(0, &there), (1, &behind), (0, &there)] {
        t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": index}}));
        t.frames(6);
        assert_eq!(&stock(&t, false), expected, "font {index}");
    }
    assert_eq!(&*t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false), "o");
    assert!(t.act_edit(false, EditAct::Step { redo: false, alone: false }));
    assert_eq!(stock(&t, false).0[1], (there.0[1].0, "h".to_string()), "the step from before is taken back");
}

/// While a macro is recorded, a command reads the letter and the master from the window behind: a line between two drawings stays
/// where it is.
#[test]
fn a_command_in_a_recorded_macro_leaves_a_line_between_two_drawings() {
    let between = [100.0, 40.0];
    let mut t = opened(optical(), &json!({"texts": [line("n", &between), line("h", &PLACES[1])]}), json!({"glyph": "n"}));
    go(&mut t, json!({"place": "edit", "fit": false, "axes": {"wght": between[0], "opsz": between[1]}}));
    t.frames(3);
    t.ok("ui.menu.invoke", json!({"command": "script.recordMacro"}));
    t.ok("ui.menu.invoke", json!({"command": "glyph.duplicateGlyph"}));
    t.frames(4);
    assert!(t.app.session.extensions().recording.is_some());
    assert_eq!(lines(&t), [between, PLACES[1]]);
}

/// The trash can on the only line, which is an offered one: an empty line stays, at its place.
#[test]
fn an_empty_line_stands_where_the_only_offered_one_did() {
    let (mut t, mut canvas, ids) = canvas(&three());
    pass(&mut t, |cx| {
        canvas.hold(first(ids[2]), cx);
        for id in [ids[0], ids[1], ids[2]] {
            canvas.remove_text(id, cx);
        }
        assert_eq!((of(&canvas), here(cx).0), (vec![PLACES[2].to_vec()], PLACES[2].to_vec()), "the last one leaves an empty line");
        canvas.offer_letter(&Arc::from("h"), cx);
        let offered = canvas.texts().strip().unwrap().text.id;
        canvas.remove_text(offered, cx);
        assert!(canvas.texts().strip().is_none());
        assert_eq!((of(&canvas), here(cx).0), (vec![PLACES[2].to_vec()], PLACES[2].to_vec()));
    });
}

/// The value under a line, and what is said below it, stands whole on the paper while the line ends on it, with and without a
/// row over the lower part.
#[test]
fn what_stands_under_a_line_is_not_cut_off_by_the_end_of_the_paper() {
    let mut edit = Edit::default();
    edit.canvas.eye.paper = Rect::from_min_max(pos2(0.0, 0.0), pos2(500.0, 400.0));
    for (covered, expected) in [(0.0, [300.0, 376.0, 405.0]), (20.0, [300.0, 356.0, 405.0])] {
        edit.canvas.covered = covered;
        assert_eq!([300.0, 395.0, 405.0].map(|y| edit.canvas.uncovered(y, 24.0)), expected, "{covered}");
    }
}
