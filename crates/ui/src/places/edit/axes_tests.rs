//! Every line has its own place on every axis, and all that is read and changed is of the line in use: on the canvas by itself,
//! where one pass is one call, and in the window.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::rc::Rc;
use std::sync::Arc;

use egui::{Rect, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_window::edit::{EditAct, Waits};
use serde_json::{Value, json};

use super::texts::{RECORD, Spot, TextId, read_texts, reader, spell};
use super::{Canvas, Edit, EditState, Place, PlaceCx, Reads};
use crate::places::shared::stand::Stand;
use crate::places::testing::{OPTICAL, chord, font, found, go, key, masters, optical, press, sides, swipe, two_axes, with_edit_beside};
use crate::testing::TestApp;

/// Where the three lines of [`three`] stand, by weight and optical size, and the masters there.
pub(super) const PLACES: [[f64; 2]; 3] = [[100.0, 18.0], [900.0, 6.0], [100.0, 72.0]];
const DRAWN: [usize; 3] = [0, 3, 4];

/// A letter each, so that a letter says which line it is in. The last one is read from right to left.
pub(super) fn three() -> Value {
    let line = |text: &str, at: [f64; 2], rtl: Value| json!({"text": text, "size": 30.0, "rtl": rtl, "weight": {"name": "", "at": at, "axes": true}});
    json!({"texts": [line("no", PLACES[0], Value::Null), line("h", PLACES[1], Value::Null), line("H", PLACES[2], json!(true))]})
}

/// The window over `s`, in Edit at `at`, with the lines `texts` in the font.
pub(super) fn opened(mut s: Session, texts: &Value, mut at: Value) -> TestApp {
    s.execute("font.record.note", &json!({"name": RECORD, "value": texts})).unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = s;
    t.frames(2);
    (at["place"], at["fit"]) = (json!("edit"), json!(false));
    go(&mut t, at);
    t.frames(4);
    t
}

/// Where the weights of the lines are, as a save writes it.
pub(super) fn lines(t: &TestApp) -> Vec<Vec<f64>> {
    lines_in(&t.app.places.as_ref().unwrap().first)
}

/// [`lines`] of one side of the window.
fn lines_in(side: &crate::places::frame::Slot) -> Vec<Vec<f64>> {
    let state = crate::places::frame::work::whole("edit", side.made["edit"].as_ref());
    let place = |text: &Value| text["weight"]["at"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
    state["texts"]["texts"].as_array().unwrap().iter().map(place).collect()
}

/// Where the window stands: what every panel, Proof and Compare read.
pub(super) fn window(t: &TestApp) -> Vec<f64> {
    let places = t.app.places.as_ref().unwrap();
    places.view_of(&t.app.view.state, false).unwrap().weight().unwrap().location.clone()
}

/// The number fields `name`: the id, the place and the number of each, from the top. The last one is that of the strip.
pub(super) fn fields(t: &mut TestApp, name: &str) -> Vec<(String, Rect, f64)> {
    let all = t.ok("ui.elements", json!({"role": "spinButton", "prefix": name, "limit": 2000}));
    let number = |v: &Value| v.as_f64().or_else(|| v.as_str()?.replace('\u{2212}', "-").parse().ok()).unwrap_or(f64::NAN);
    let one = |e: &Value| {
        let at = |i: usize| e["rect"][i].as_f64().unwrap() as f32;
        (e["id"].as_str().unwrap().to_string(), Rect::from_min_max(pos2(at(0), at(1)), pos2(at(2), at(3))), number(&e["value"]))
    };
    let mut all: Vec<_> = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name && e["rect"].is_array()).map(one).collect();
    all.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
    all
}

/// Those of [`fields`] that stand at the labels of the lines.
pub(super) fn at_labels(t: &mut TestApp, name: &str) -> Vec<(String, Rect, f64)> {
    let paper = t.app.view.canvas.rect;
    fields(t, name).into_iter().filter(|field| paper.contains(field.1.center())).collect()
}

/// Types `text` into the field `id`, and with `enters` ends it with Enter.
fn type_at(t: &mut TestApp, id: &str, text: &str, enters: bool) {
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    chord(t, "a");
    t.ok("ui.text", json!({"text": text}));
    if enters {
        key(t, "Return", json!({}));
        t.frames(4);
    }
}

/// A click on the empty paper under all lines.
pub(super) fn click_empty(t: &mut TestApp) {
    let paper = t.app.view.canvas.rect;
    t.ok("ui.click", json!({"x": paper.right() - 40.0, "y": paper.bottom() - 40.0}));
    t.frames(4);
}

/// What a place does in one pass, without the place that shows.
pub(super) fn pass<R>(t: &mut TestApp, f: impl FnOnce(&mut PlaceCx<'_>) -> R) -> R {
    let mut places = t.app.places.take().unwrap();
    places.read(&mut t.app);
    let out = places.with(&mut t.app, false, |_, cx| f(cx)).unwrap();
    t.app.places = Some(places);
    out
}

/// A canvas begins a pass as [`Edit`] has it do: it reads what the state has by now, and goes on.
pub(super) fn go_on(canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
    canvas.see(&cx.app.view.state, cx.second);
    canvas.go_on(cx);
}

/// A canvas with `texts` over [`optical`], and the names of its lines. The state has them for the first side.
pub(super) fn canvas(texts: &Value) -> (TestApp, Canvas, Vec<TextId>) {
    let mut t = crate::places::testing::started();
    t.app.session = optical();
    t.frames(2);
    // The canvas is asked as one of Edit, whose line says where the window stands.
    go(&mut t, json!({"place": "edit"}));
    let (doc, texts) = pass(&mut t, |cx| (cx.view.doc.id, read_texts(texts, &reader(&cx.view.doc))));
    t.give_texts(false, texts);
    let mut canvas = Canvas { doc: Some(doc), ..Canvas::default() };
    pass(&mut t, |cx| {
        canvas.see(&cx.app.view.state, cx.second);
        canvas.lay(cx);
    });
    let ids = canvas.texts().mine().iter().map(|text| text.id).collect();
    (t, canvas, ids)
}

pub(super) fn of(canvas: &Canvas) -> Vec<Vec<f64>> {
    canvas.texts().texts().map(|text| text.at().values().to_vec()).collect()
}

pub(super) fn first(text: TextId) -> Spot {
    Spot { text, item: 0, nth: 0 }
}

/// The place, the master and the width of n that everything reads now.
pub(super) fn here(cx: &PlaceCx<'_>) -> (Vec<f64>, Option<String>, f64) {
    let weight = cx.view.weight().unwrap();
    (weight.location.clone(), weight.drawn.clone(), cx.view.get("n").width)
}

fn expected(nth: usize, t: &TestApp) -> (Vec<f64>, Option<String>, f64) {
    let master = DRAWN[nth];
    (PLACES[nth].to_vec(), Some(masters(&t.app.session)[master].clone()), OPTICAL[master].1)
}

/// The strip takes the line in use to `to`, as [`Place::lead`] does it.
fn strip(canvas: &mut Canvas, to: [f64; 2], cx: &mut PlaceCx<'_>) {
    let line = canvas.line_in_use().unwrap();
    canvas.move_to(line, Stand::new(to.to_vec(), None), false, None, cx);
}

/// The label of the line `id` takes it to `to` on one axis.
fn at_label(canvas: &mut Canvas, id: TextId, axis: usize, to: f64, cx: &mut PlaceCx<'_>) {
    let to = canvas.stand_in(id).unwrap().with(axis, to);
    canvas.lead_line(id, to, false, cx);
}

/// Where the rows of a line stand.
pub(super) fn rows(canvas: &Canvas, id: TextId) -> Vec<Vec<f64>> {
    canvas.texts().get(id).unwrap().places().map(|at| at.values().to_vec()).collect()
}

/// A line that comes into use has the window at its place in the same pass, whatever brings it: its letter, the line as a whole, a
/// line that takes the place of a deleted one, and Undo.
#[test]
fn the_window_is_at_once_where_the_line_in_use_stands() {
    let (mut t, mut canvas, ids) = canvas(&three());
    let expected = [0, 1, 2].map(|nth| expected(nth, &t));
    pass(&mut t, |cx| {
        for nth in [1, 0, 2, 1, 2, 0] {
            canvas.hold(first(ids[nth]), cx);
            assert_eq!(here(cx), expected[nth], "a letter of line {nth}");
            let other = (nth + 1) % 3;
            canvas.choose_line(ids[other], cx);
            assert_eq!(here(cx), expected[other], "line {other} as a whole");
        }
        canvas.adopt(ids[0], cx);
        canvas.remove_text(ids[0], cx);
        assert_eq!((canvas.in_use(), here(cx)), (Some(ids[1]), expected[1].clone()), "the one in the place of a deleted one");
        assert!(canvas.undo(false, cx));
        assert_eq!((of(&canvas)[0].as_slice(), here(cx)), (PLACES[0].as_slice(), expected[1].clone()));
        let copy = canvas.double_text(ids[2], cx).unwrap();
        at_label(&mut canvas, copy, 1, 6.0, cx);
        assert_eq!(here(cx).0, [100.0, 6.0]);
        assert!(canvas.undo(false, cx));
        assert_eq!((canvas.in_use(), here(cx)), (Some(ids[2]), expected[2].clone()), "after Undo took the copy away");
    });
    assert_eq!(of(&canvas), PLACES);
}

/// Another place at the label of a line that isn't in use is that of this line alone, and it keeps its own weight. The number is
/// given before a press brings another line into use, which stays where it is.
#[test]
fn an_axis_moves_one_line_and_leaves_its_weight() {
    let (mut t, mut canvas, ids) = canvas(&three());
    pass(&mut t, |cx| {
        canvas.hold(first(ids[0]), cx);
        at_label(&mut canvas, ids[1], 1, 72.0, cx);
        assert_eq!(here(cx).0, [900.0, 72.0]);
        canvas.adopt(ids[2], cx);
        assert_eq!(here(cx).0, PLACES[2]);
    });
    for _ in 0..2 {
        pass(&mut t, |cx| go_on(&mut canvas, cx));
        assert_eq!(of(&canvas), [[100.0, 18.0], [900.0, 72.0], [100.0, 72.0]]);
        assert_eq!(canvas.in_use(), Some(ids[2]));
    }
    // Between the drawings, on either axis.
    pass(&mut t, |cx| {
        at_label(&mut canvas, ids[0], 1, 40.0, cx);
        at_label(&mut canvas, ids[0], 0, 450.0, cx);
        canvas.adopt(ids[1], cx);
    });
    pass(&mut t, |cx| go_on(&mut canvas, cx));
    assert_eq!(of(&canvas), [[450.0, 40.0], [900.0, 72.0], [100.0, 72.0]]);
    pass(&mut t, |cx| {
        canvas.adopt(ids[0], cx);
        let (place, drawn, _) = here(cx);
        assert_eq!((place, drawn), (vec![450.0, 40.0], None), "a weight in passing is kept while another line is in use");
        let line = canvas.laid.lines.iter().find(|line| line.text == ids[0]).unwrap();
        assert_eq!(line.view.key(), cx.view.key());
    });
}

/// With no line in use the strip acts on the one that was last, which comes into use and has no letter held.
#[test]
fn with_no_line_in_use_the_strip_moves_the_last_one() {
    let (mut t, mut canvas, ids) = canvas(&three());
    pass(&mut t, |cx| canvas.hold(first(ids[1]), cx));
    pass(&mut t, |cx| go_on(&mut canvas, cx));
    pass(&mut t, |cx| canvas.deselect(cx));
    pass(&mut t, |cx| {
        go_on(&mut canvas, cx);
        assert_eq!((canvas.in_use(), here(cx).0), (None, PLACES[1].to_vec()), "the strip goes on showing it");
        strip(&mut canvas, [100.0, 72.0], cx);
    });
    pass(&mut t, |cx| go_on(&mut canvas, cx));
    assert_eq!(of(&canvas), [[100.0, 18.0], [100.0, 72.0], [100.0, 72.0]]);
    assert_eq!((canvas.in_use(), canvas.held_spot().is_none()), (Some(ids[1]), true));

    // The last one is gone: the line that stands in its place is meant from then on.
    pass(&mut t, |cx| {
        let copy = canvas.double_text(ids[1], cx).unwrap();
        at_label(&mut canvas, copy, 1, 6.0, cx);
        assert_eq!(here(cx).0, [100.0, 6.0]);
        canvas.deselect(cx);
        assert!(canvas.undo(false, cx) && canvas.texts().get(copy).is_none());
    });
    pass(&mut t, |cx| {
        go_on(&mut canvas, cx);
        assert_eq!((canvas.in_use(), here(cx).0), (None, PLACES[2].to_vec()));
        strip(&mut canvas, [100.0, 6.0], cx);
    });
    pass(&mut t, |cx| go_on(&mut canvas, cx));
    assert_eq!((of(&canvas), canvas.in_use()), (vec![vec![100.0, 18.0], vec![100.0, 72.0], vec![100.0, 6.0]], Some(ids[2])));
}

/// A new line is like the one in use, or the one that was last, on every axis and in size and line spacing. The halves of a line
/// that is broken in two, a copy and an offered text stand where that line does, and a line that is joined stands where the
/// upper one does.
#[test]
fn a_new_line_stands_where_the_one_it_comes_from_does() {
    let (mut t, mut canvas, ids) = canvas(&three());
    pass(&mut t, |cx| {
        canvas.measure(ids[1], 90.0, 1.5, cx);
        canvas.deselect(cx);
        let new = canvas.new_text(cx).unwrap();
        let text = canvas.texts().get(new).unwrap();
        assert_eq!((text.at().values(), text.size, text.lead), (PLACES[1].as_slice(), 90.0, 1.5));
        canvas.adopt(new, cx);
        assert_eq!(here(cx).0, PLACES[1]);
        canvas.remove_text(new, cx);

        canvas.hold(first(ids[2]), cx);
        canvas.offer_letter(&Arc::from("n"), cx);
        assert_eq!(canvas.texts().strip().unwrap().text.at().values(), PLACES[2]);
        assert_eq!(here(cx).0, PLACES[2]);
        canvas.close(cx);

        at_label(&mut canvas, ids[0], 1, 6.0, cx);
        canvas.caret(ids[0], 1, 1, cx);
        let under = canvas.split_text(ids[0], cx).unwrap();
        assert_eq!(of(&canvas)[..2], [[100.0, 6.0], [100.0, 6.0]]);
        at_label(&mut canvas, under, 1, 72.0, cx);
        let (over, _) = canvas.join_text(under, cx).unwrap();
        canvas.adopt(over, cx);
        assert_eq!((of(&canvas)[0].as_slice(), here(cx).0.as_slice()), ([100.0, 6.0].as_slice(), [100.0, 6.0].as_slice()));
    });
}

/// A line whose rows have weights of their own: another place on a further axis is that of all its rows, and another weight holds
/// the row of that weight.
#[test]
fn the_rows_of_a_line_go_along_on_the_further_axes_and_keep_their_weights() {
    let weight = |v: f64| json!({"weight": {"name": "", "at": [v, 18.0], "axes": true}});
    let mut texts = three();
    texts["texts"][0]["text"] = json!("n\nn");
    texts["texts"][0]["lines"] = json!({"0": weight(100.0), "1": weight(900.0)});
    let (mut t, mut canvas, ids) = canvas(&texts);
    pass(&mut t, |cx| canvas.hold(first(ids[0]), cx));
    pass(&mut t, |cx| strip(&mut canvas, [100.0, 72.0], cx));
    pass(&mut t, |cx| go_on(&mut canvas, cx));
    assert_eq!(rows(&canvas, ids[0]), [[100.0, 72.0], [900.0, 72.0]]);
    pass(&mut t, |cx| strip(&mut canvas, [900.0, 72.0], cx));
    pass(&mut t, |cx| go_on(&mut canvas, cx));
    assert_eq!(rows(&canvas, ids[0]), [[100.0, 72.0], [900.0, 72.0]], "no row goes to the weight of another, and all together to no other weight");
    assert_eq!(canvas.held_spot().map(|spot| spot.item), Some(2), "the n of the second row");
    assert_eq!(of(&canvas)[1..], PLACES[1..]);
    // Also from the label, with another line in use.
    pass(&mut t, |cx| {
        canvas.hold(first(ids[1]), cx);
        at_label(&mut canvas, ids[0], 1, 6.0, cx);
    });
    pass(&mut t, |cx| go_on(&mut canvas, cx));
    assert_eq!(rows(&canvas, ids[0]), [[100.0, 6.0], [900.0, 6.0]]);
}

/// A place on the axes is no step: rows that Undo and Redo bring back stand where their line does now.
#[test]
fn rows_that_undo_brings_back_stand_where_their_line_does() {
    let weight = |v: f64| json!({"weight": {"name": "", "at": [v, 18.0], "axes": true}});
    let mut texts = three();
    texts["texts"][0]["text"] = json!("n\nn");
    texts["texts"][0]["lines"] = json!({"0": weight(100.0), "1": weight(900.0)});
    let (mut t, mut canvas, ids) = canvas(&texts);
    pass(&mut t, |cx| {
        canvas.hold(first(ids[0]), cx);
        canvas.put(first(ids[0]), &Arc::from("o"), cx).unwrap();
        at_label(&mut canvas, ids[0], 1, 72.0, cx);
        assert_eq!(rows(&canvas, ids[0]), [[100.0, 72.0], [900.0, 72.0]]);
        for redo in [false, true] {
            assert!(canvas.undo(redo, cx));
            assert_eq!((rows(&canvas, ids[0]), here(cx).0), (vec![vec![100.0, 72.0], vec![900.0, 72.0]], vec![100.0, 72.0]), "redo: {redo}");
        }
    });
}

/// The window has the weight of another line when one goes to a line with rows of its own: the line takes none of it.
#[test]
fn a_line_with_rows_takes_no_weight_from_the_line_before() {
    let weight = |v: f64| json!({"weight": {"name": "", "at": [v, 18.0], "axes": true}});
    let mut texts = three();
    texts["texts"][0]["weight"]["at"] = json!([450.0, 18.0]);
    texts["texts"][1]["weight"]["at"] = json!([100.0, 18.0]);
    texts["texts"][1]["text"] = json!("h\nh");
    texts["texts"][1]["lines"] = json!({"0": weight(100.0), "1": weight(900.0)});
    let (mut t, mut canvas, ids) = canvas(&texts);
    pass(&mut t, |cx| {
        canvas.hold(first(ids[0]), cx);
        at_label(&mut canvas, ids[1], 1, 72.0, cx);
        assert_eq!((of(&canvas)[1].clone(), here(cx).0), (vec![100.0, 72.0], vec![100.0, 72.0]));
    });
}

/// Every weight of a letter: its rows are those of the place where the line in use stands.
#[test]
fn every_weight_is_offered_at_the_place_of_the_line_in_use() {
    let (mut t, mut canvas, ids) = canvas(&three());
    pass(&mut t, |cx| {
        canvas.hold(first(ids[1]), cx);
        canvas.offer_weights(&Arc::from("n"), cx);
        let text = &canvas.texts().strip().unwrap().text;
        assert_eq!(rows(&canvas, text.id), [[100.0, 6.0], [900.0, 6.0]]);
        assert_eq!((canvas.held_spot().map(|spot| text.row_of(spot.item)), here(cx).0), (Some(1), PLACES[1].to_vec()));
    });
}

/// A drawing that goes to another optical size takes the lines along that stand at it, and no others.
#[test]
fn a_line_goes_along_with_its_master() {
    let (mut t, mut canvas, ids) = canvas(&three());
    for nth in [2, 0] {
        pass(&mut t, |cx| canvas.hold(first(ids[nth]), cx));
        let to = [60.0, 0.0, 66.0][nth];
        t.app.session.execute("font.master.set", &json!({"masters": [{"id": "m05"}], "axes": {"opsz": to}})).unwrap();
        pass(&mut t, |cx| {
            go_on(&mut canvas, cx);
            assert_eq!(here(cx).0, if nth == 2 { [100.0, to] } else { PLACES[0] });
        });
        assert_eq!(of(&canvas), [vec![100.0, 18.0], vec![900.0, 6.0], vec![100.0, to]], "with line {nth} in use");
        assert!(canvas.texts().noted(t.app.session.font().unwrap()).is_some(), "a save notes it");
    }
}

/// Every way that leads to a letter at a place: a line that stands there and has the letter is taken, else it comes in an offered
/// line there. No line moves.
#[test]
fn a_letter_asked_for_at_a_place_moves_no_line() {
    let line = |text: &str, at: [f64; 2]| json!({"text": text, "size": 30.0, "weight": {"name": "", "at": at, "axes": true}});
    let texts = json!({"texts": [line("no", [100.0, 18.0]), line("H", [100.0, 72.0]), line("n", [900.0, 6.0])]});
    let start = [[100.0, 18.0], [100.0, 72.0], [900.0, 6.0]];
    type Way = fn(&mut TestApp, &str, [f64; 2]);
    let ways: [(&str, Way); 3] = [
        ("a command", |t, letter, at| {
            go(t, json!({"place": "edit", "glyph": letter, "fit": false, "axes": {"wght": at[0], "opsz": at[1]}}));
        }),
        ("a row of a panel, as in Compare", |t, letter, at| {
            let mut places = t.app.places.take().unwrap();
            places.with(&mut t.app, false, |_, cx| cx.hold_at(&Arc::from(letter), Stand::new(at.to_vec(), None)));
            t.app.places = Some(places);
        }),
        ("seen in another place", |t, letter, at| {
            let mut places = t.app.places.take().unwrap();
            places.with(&mut t.app, false, |_, cx| {
                let seen = crate::places::Seen { place: Some(Stand::new(at.to_vec(), None)), ..crate::places::Seen::letter(&Arc::from(letter)) };
                cx.open_in_edit(seen);
            });
            t.app.places = Some(places);
        }),
    ];
    for (name, way) in ways {
        for (letter, at) in [("H", [900.0, 6.0]), ("n", [900.0, 6.0]), ("n", [100.0, 72.0])] {
            let from = if letter == "H" { "o" } else { "n" };
            let mut t = opened(optical(), &texts, json!({"glyph": from}));
            way(&mut t, letter, at);
            t.frames(8);
            assert_eq!((lines(&t), window(&t)), (start.map(|at| at.to_vec()).to_vec(), at.to_vec()), "{name}, {letter} at {at:?}");
            assert_eq!(&*t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false), letter, "{name}");
        }
    }
}

/// The same where every line has what is asked for: the held letter itself, a letter in its word, a word without that letter, a
/// pair. The line that stands at the place is taken. Where none does, an offered one stands there.
#[test]
fn of_several_lines_with_the_same_word_the_one_at_the_place_is_taken() {
    let line = |at: [f64; 2]| json!({"text": "no", "size": 30.0, "weight": {"name": "", "at": at, "axes": true}});
    let texts = json!({"texts": PLACES.map(line)});
    let nowhere = [900.0, 72.0];
    fn with(t: &mut TestApp, f: impl FnOnce(&mut PlaceCx<'_>)) {
        let mut places = t.app.places.take().unwrap();
        places.with(&mut t.app, false, |_, cx| f(cx));
        t.app.places = Some(places);
    }
    fn seen(t: &mut TestApp, item: usize, at: [f64; 2]) {
        let seen = crate::places::Seen {
            place: Some(Stand::new(at.to_vec(), None)),
            word: Some(("no".into(), item)),
            ..crate::places::Seen::letter(&Arc::from("n"))
        };
        with(t, |cx| cx.open_in_edit(seen));
    }
    type Way = fn(&mut TestApp, [f64; 2]);
    let ways: [(&str, Way); 4] = [
        ("the held letter, as in Compare", |t, at| {
            with(t, |cx| cx.hold_at(&Arc::from("n"), Stand::new(at.to_vec(), None)));
        }),
        ("a letter in its word", |t, at| seen(t, 0, at)),
        ("a word without the letter", |t, at| seen(t, 7, at)),
        ("a pair", |t, at| go(t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"], "axes": {"wght": at[0], "opsz": at[1]}}))),
    ];
    for (name, way) in ways {
        let ask = |t: &mut TestApp, at: [f64; 2]| {
            way(t, at);
            t.frames(8);
            assert_eq!((lines(t), window(t)), (PLACES.map(|at| at.to_vec()).to_vec(), at.to_vec()), "{name} at {at:?}");
        };
        let mut t = opened(optical(), &texts, json!({"glyph": "n"}));
        for at in [PLACES[1], PLACES[2], PLACES[0], nowhere] {
            ask(&mut t, at);
        }
        for at in [PLACES[1], nowhere] {
            let mut t = opened(optical(), &texts, json!({"glyph": "n"}));
            click_empty(&mut t);
            ask(&mut t, at);
        }
    }
}

/// A master chosen in another place that shows instead of Edit is for that place: no line moves, and Edit shows as it was left.
/// A letter that was picked there, or is opened from there with a tool, comes at that master.
#[test]
fn a_master_chosen_in_another_place_moves_no_line() {
    let line = |at: [f64; 2]| json!({"text": "no", "size": 30.0, "weight": {"name": "", "at": at, "axes": true}});
    let texts = json!({"texts": PLACES.map(line)});
    for (none, pressed, tool) in [(false, "", ""), (false, "n", ""), (true, "", ""), (true, "", "space"), (true, "", "kern"), (false, "", "space")] {
        let mut t = opened(optical(), &texts, json!({"glyph": "n"}));
        if none {
            click_empty(&mut t);
        }
        go(&mut t, json!({"place": "glyphs"}));
        t.frames(4);
        for name in ["h", pressed].iter().filter(|_| !pressed.is_empty()) {
            go(&mut t, json!({"place": "glyphs", "glyph": name}));
            t.frames(3);
        }
        go(&mut t, json!({"place": "glyphs", "axes": {"wght": PLACES[1][0], "opsz": PLACES[1][1]}}));
        t.frames(3);
        assert_eq!(window(&t), PLACES[1]);
        let at = if tool.is_empty() { json!({"place": "edit"}) } else { json!({"place": "edit", "tool": tool, "glyph": "n", "fit": false}) };
        go(&mut t, at);
        t.frames(8);
        assert_eq!(lines(&t), PLACES, "none in use: {none}, pressed: {pressed}, tool: {tool}");
        let opens = !pressed.is_empty() || !tool.is_empty();
        assert_eq!(window(&t), PLACES[usize::from(opens)], "none in use: {none}, pressed: {pressed}, tool: {tool}");
    }
}

/// A drawing at another optical size is opened as itself, though the row of weights has another one at the same place in it.
#[test]
fn a_drawing_beside_the_row_is_the_one_that_opens() {
    let line = |at: [f64; 2]| json!({"text": "no", "size": 30.0, "weight": {"name": "", "at": at, "axes": true}});
    let mut t = opened(optical(), &json!({"texts": PLACES.map(line)}), json!({"glyph": "n"}));
    for (master, at) in [("m05", PLACES[2]), ("m03", [100.0, 6.0])] {
        let mut places = t.app.places.take().unwrap();
        places.with(&mut t.app, false, |_, cx| {
            let place = Stand::at_master(&cx.view.doc.font, master);
            cx.open_in_edit(crate::places::Seen { place, ..crate::places::Seen::letter(&Arc::from("n")) });
        });
        t.app.places = Some(places);
        t.frames(8);
        assert_eq!((window(&t), lines(&t)), (at.to_vec(), PLACES.map(|at| at.to_vec()).to_vec()), "{master}");
    }
}

/// The linked side went over to another letter: it is held here in the row in use, else in a line that has it. Where none does
/// nothing changes. No line moves and nothing is offered.
#[test]
fn a_letter_held_on_the_other_side_is_held_here_where_a_line_has_it() {
    let mut texts = three();
    texts["texts"][2]["text"] = json!("nH");
    let (mut t, mut canvas, ids) = canvas(&texts);
    pass(&mut t, |cx| canvas.hold(first(ids[0]), cx));
    for (letter, nth, item) in [("h", 1, 0), ("H", 2, 1), ("n", 2, 0), ("o", 0, 1), ("n", 0, 0), ("g", 0, 0)] {
        pass(&mut t, |cx| canvas.act(cx, EditAct::Wait(Waits::Letter(Arc::from(letter)))));
        for _ in 0..2 {
            pass(&mut t, |cx| {
                go_on(&mut canvas, cx);
                assert_eq!((canvas.held_spot(), here(cx).0), (Some(Spot { item, ..first(ids[nth]) }), PLACES[nth].to_vec()), "{letter}");
            });
        }
        assert_eq!((of(&canvas), canvas.texts().strip().is_none()), (PLACES.map(|at| at.to_vec()).to_vec(), true), "{letter}");
    }
}

/// Two linked sides that both show Edit share the letter and not the place: the other side stays where its own line stands.
#[test]
fn two_linked_sides_with_edit_move_no_line_of_each_other() {
    let line = |at: [f64; 2]| json!({"text": "no", "size": 30.0, "weight": {"name": "", "at": at, "axes": true}});
    let mut t = opened(optical(), &json!({"texts": PLACES.map(line)}), json!({"glyph": "n"}));
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false, "second": true}));
    t.frames(6);
    let mut stands = [PLACES[0], PLACES[0]];
    for (at, second, letter) in [(PLACES[1], false, "n"), (PLACES[2], false, "o"), (PLACES[1], true, "n"), (PLACES[2], true, "o")] {
        go(&mut t, json!({"place": "edit", "glyph": letter, "fit": false, "second": second, "axes": {"wght": at[0], "opsz": at[1]}}));
        t.frames(8);
        stands[usize::from(second)] = at;
        // One canvas is drawn on for both. Whichever side is used, neither takes the other's master for one that was chosen.
        for used in [second, !second, second] {
            t.app.places.as_mut().unwrap().on_second = used;
            t.frames(6);
            let places = t.app.places.as_ref().unwrap();
            assert_eq!(
                (lines(&t), lines_in(places.second.as_ref().unwrap())),
                (PLACES.map(|at| at.to_vec()).to_vec(), PLACES.map(|at| at.to_vec()).to_vec())
            );
            let now = [false, true].map(|second| places.view_of(&t.app.view.state, second).unwrap().weight().unwrap().location.clone());
            let held = [false, true].map(|second| places.glyph_of(&t.app.view.state, second).to_string());
            assert_eq!((now, held), (stands.map(|at| at.to_vec()), [letter, letter].map(String::from)), "second: {second}, used: {used}");
            let master = PLACES.iter().position(|at| *at == stands[usize::from(used)]).unwrap();
            assert_eq!(t.app.view.tab().master, Some(masters(&t.app.session)[DRAWN[master]].clone()), "second: {second}, used: {used}");
        }
    }
    // A master chosen for the side in use moves the line there, and no other.
    t.app.places.as_mut().unwrap().on_second = false;
    t.frames(4);
    chord(&mut t, "1");
    t.frames(8);
    let places = t.app.places.as_ref().unwrap();
    let now = [false, true].map(|second| places.view_of(&t.app.view.state, second).unwrap().weight().unwrap().location.clone());
    assert_eq!(now, [PLACES[0].to_vec(), stands[1].to_vec()]);
    assert_eq!(lines_in(places.second.as_ref().unwrap()), PLACES);
}

/// Of a line whose rows stand at several places the row counts that stands where a letter is asked for. The letter one holds stays
/// the held one where its row stands there already.
#[test]
fn a_letter_asked_for_at_a_place_is_held_in_the_row_there() {
    let weight = |v: f64| json!({"weight": {"name": "", "at": [v, 18.0], "axes": true}});
    let mut texts = three();
    texts["texts"][0]["lines"] = json!({"0": weight(100.0), "1": weight(900.0)});
    texts["texts"][1]["text"] = json!("hh");
    // The other row has the letter in another word, or lacks it.
    for (text, item) in [("no\nhn", Some(4)), ("n\nh", None)] {
        texts["texts"][0]["text"] = json!(text);
        let (mut t, mut canvas, ids) = canvas(&texts);
        pass(&mut t, |cx| {
            canvas.hold(first(ids[0]), cx);
            canvas.aim = Some(Stand::new(vec![900.0, 18.0], None));
            assert_eq!(canvas.go("n", cx), item.is_some(), "{text}");
            assert_eq!(canvas.held_spot(), Some(Spot { item: item.unwrap_or(0), ..first(ids[0]) }), "{text}");
            assert_eq!(here(cx).0, [if item.is_some() { 900.0 } else { 100.0 }, 18.0], "{text}");
            assert_eq!(rows(&canvas, ids[0]), [[100.0, 18.0], [900.0, 18.0]], "{text}");

            let second = Spot { item: 1, ..first(ids[1]) };
            canvas.aim = None;
            canvas.hold(second, cx);
            canvas.aim = Some(cx.stand());
            assert!(canvas.go("h", cx));
            assert_eq!(canvas.held_spot(), Some(second), "not the first h of the line");
        });
    }
}

/// Undo of a drawing out of sight goes to the line that stands at that drawing, and leads no other line there: not the one in use,
/// which has the letter too.
#[test]
fn undo_goes_to_the_line_at_the_drawing_that_changed() {
    let line = |text: &str, at: [f64; 2]| json!({"text": text, "size": 30.0, "weight": {"name": "", "at": at, "axes": true}});
    let places = [[100.0, 72.0], [100.0, 18.0], [900.0, 6.0]];
    // Many rows under them: the view goes no further than to where half the paper is empty.
    let under = format!("h{}", "\nh".repeat(25));
    let texts = json!({"texts": [line("H", places[0]), line("nH", places[1]), line(&under, places[2])]});
    let mut t = opened(optical(), &texts, json!({"glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
    assert_eq!(window(&t), places[1]);
    t.ok(
        "engine.execute",
        json!({"command": "path.addRectangle", "params": {"glyph": "H", "layer": "m05", "x": 0, "y": 600, "width": 50, "height": 50}}),
    );
    t.frames(3);
    let at = t.app.view.canvas.rect.center();
    swipe(&mut t, at, vec2(0.0, -3000.0));
    chord(&mut t, "z");
    t.frames(8);
    assert_eq!((lines(&t), window(&t)), (places.map(|at| at.to_vec()).to_vec(), places[0].to_vec()));
    assert_eq!(&*t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false), "H");
}

/// Where no line stands at the drawing, the one that has the letter goes there and none is added, whether that line is in use or
/// not. It is no step of its own: Redo and Undo after it are those of the drawing.
#[test]
fn undo_leads_the_line_with_the_letter_to_the_drawing_that_changed() {
    let line = |text: &str, at: [f64; 2]| json!({"text": text, "size": 30.0, "weight": {"name": "", "at": at, "axes": true}});
    let texts = json!({"texts": [line("o", PLACES[1]), line("nH", PLACES[0])]});
    for (glyph, nth) in [("H", 0), ("n", 0), ("o", 1)] {
        let at = PLACES[nth];
        let mut t = opened(optical(), &texts, json!({"glyph": glyph, "axes": {"wght": at[0], "opsz": at[1]}}));
        assert_eq!(window(&t), at, "{glyph}");
        let shapes = |t: &TestApp| {
            let glyph = t.app.session.font().unwrap().glyph("H").unwrap();
            glyph.layers.iter().find(|layer| layer.id == "m05").unwrap().shapes.len()
        };
        let before = shapes(&t);
        t.ok(
            "engine.execute",
            json!({"command": "path.addRectangle", "params": {"glyph": "H", "layer": "m05", "x": 0, "y": 600, "width": 50, "height": 50}}),
        );
        t.frames(3);
        let led = [PLACES[1].to_vec(), PLACES[2].to_vec()];
        for (redo, expected) in [(false, before), (true, before + 1), (false, before)] {
            key(&mut t, "z", json!({"cmd": true, "shift": redo}));
            t.frames(8);
            assert_eq!((lines(&t), window(&t), shapes(&t)), (led.to_vec(), PLACES[2].to_vec(), expected), "{glyph}, redo {redo}");
            assert_eq!(&*t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false), "H", "{glyph}");
        }
    }
}

/// The place on every axis is kept with the line. In a font of an older build only the weight counted, and all lines stood at
/// one place.
#[test]
fn the_place_is_saved_with_the_line_and_older_fonts_open_as_before() {
    let t = opened(optical(), &three(), json!({"glyph": "h"}));
    assert_eq!(lines(&t), PLACES);
    let mut old = three();
    for text in old["texts"].as_array_mut().unwrap() {
        text["weight"].as_object_mut().unwrap().remove("axes");
    }
    let t = opened(optical(), &old, json!({"glyph": "h"}));
    assert_eq!(lines(&t), [[100.0, 18.0], [900.0, 18.0], [100.0, 18.0]]);
    // What no build writes: another count of axes, no place, a place beyond every drawing. The window has a weight all the same.
    for at in [json!([900.0]), json!([]), json!("6"), json!([1e300, -1e300]), json!([900.0, 6.0, 3.0])] {
        let mut odd = three();
        odd["texts"][0]["weight"]["at"] = at.clone();
        let mut t = opened(optical(), &odd, json!({"glyph": "n"}));
        assert!(window(&t).iter().all(|v| (6.0..=900.0).contains(v)), "{at}: {:?}", window(&t));
        assert_eq!(lines(&t)[1..], PLACES[1..], "{at}");
        assert_eq!(fields(&mut t, "Optical size").len(), 4, "{at}");
    }
}

/// The strip shows the line in use and moves it alone; with none in use it is the last one, which Add Line takes after too.
#[test]
fn the_strip_shows_and_moves_the_line_in_use() {
    let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
    let strip = |t: &mut TestApp| fields(t, "Optical size").last().unwrap().2;
    for (nth, letter) in [(1, "h"), (2, "H"), (0, "n"), (1, "h")] {
        go(&mut t, json!({"place": "edit", "glyph": letter, "fit": false, "axes": {"wght": PLACES[nth][0], "opsz": PLACES[nth][1]}}));
        t.frames(4);
        assert_eq!((window(&t), strip(&mut t)), (PLACES[nth].to_vec(), PLACES[nth][1]), "{letter}");
        assert_eq!(lines(&t), PLACES);
    }
    click_empty(&mut t);
    assert!(found(&mut t, "Delete Line").is_none(), "none is in use");
    assert_eq!(strip(&mut t), 6.0);
    let field = fields(&mut t, "Optical size").pop().unwrap().0;
    type_at(&mut t, &field, "72", true);
    assert_eq!(lines(&t), [[100.0, 18.0], [900.0, 72.0], [100.0, 72.0]]);
    assert!(found(&mut t, "Delete Line").is_some(), "it is in use");
    click_empty(&mut t);
    press(&mut t, "Add Line");
    t.ok("ui.text", json!({"text": "n"}));
    t.frames(4);
    assert_eq!(lines(&t)[3], [900.0, 72.0]);
    // The key of a master does what the strip does.
    click_empty(&mut t);
    chord(&mut t, "1");
    t.frames(4);
    assert_eq!(lines(&t), [[100.0, 18.0], [900.0, 72.0], [100.0, 72.0], [100.0, 18.0]]);
}

/// Each label shows where its own line stands. A number typed at one and ended by a press on another line is that of the first.
#[test]
fn a_number_typed_at_a_label_is_that_of_its_line() {
    let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
    let shown = |t: &mut TestApp| at_labels(t, "Optical size").iter().map(|field| field.2).collect::<Vec<_>>();
    let field = |t: &mut TestApp, nth: usize| at_labels(t, "Optical size")[nth].0.clone();
    assert_eq!(shown(&mut t), [18.0, 6.0, 72.0]);
    let second = field(&mut t, 1);
    type_at(&mut t, &second, "72", true);
    assert_eq!((shown(&mut t), lines(&t)), (vec![18.0, 72.0, 72.0], vec![vec![100.0, 18.0], vec![900.0, 72.0], vec![100.0, 72.0]]));
    let first = field(&mut t, 0);
    // Found before one types: a field that is typed in is no spin button.
    let other = at_labels(&mut t, "Optical size")[2].1.center().y;
    type_at(&mut t, &first, "6", false);
    // Between the fields and the buttons of the label.
    let x = t.app.view.canvas.rect.right() - 120.0;
    t.ok("ui.click", json!({"x": x, "y": other}));
    t.frames(6);
    assert_eq!(lines(&t), [[100.0, 6.0], [900.0, 72.0], [100.0, 72.0]]);
    assert_eq!(window(&t), [100.0, 72.0], "the line that was pressed is in use");
}

/// What Properties writes goes to the drawing of the line in use, and Undo and another line show their own numbers.
#[test]
fn properties_reads_and_writes_the_drawing_of_the_line_in_use() {
    let texts = |at: [f64; 2]| json!({"text": "n", "size": 60.0, "weight": {"name": "", "at": at, "axes": true}});
    let mut t = opened(optical(), &json!({"texts": [texts(PLACES[0]), texts(PLACES[1]), texts(PLACES[2])]}), json!({"glyph": "n"}));
    let number = |t: &mut TestApp| fields(t, "Left sidebearing").last().unwrap().2;
    let kept = |t: &TestApp| (0..6).map(|master| sides(t, "n", master).0).collect::<Vec<_>>();
    let mut left: Vec<f64> = OPTICAL.iter().map(|numbers| numbers.0).collect();
    // The letters stand under each other. The label is a fixed way over its letter, and the room before both is the same.
    let into = |t: &mut TestApp, nth: usize| {
        let (y, x) = (at_labels(t, "Optical size")[nth].1.center().y, crate::places::testing::rect(t, "Move Line").left());
        t.ok("ui.click", json!({"x": x + 56.0, "y": y + 50.0}));
        t.frames(6);
    };
    for (step, nth) in [1, 2, 0, 1].into_iter().enumerate() {
        into(&mut t, nth);
        assert_eq!(window(&t), PLACES[nth], "line {nth}");
        assert_eq!(number(&mut t), left[DRAWN[nth]], "line {nth}");
        let id = fields(&mut t, "Left sidebearing").last().unwrap().0.clone();
        let new = 60.0 + step as f64;
        crate::places::testing::type_into(&mut t, &id, &new.to_string());
        left[DRAWN[nth]] = new;
        assert_eq!((number(&mut t), kept(&t)), (new, left.clone()), "line {nth}");
    }
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(4);
    left[DRAWN[1]] = 60.0;
    assert_eq!((number(&mut t), kept(&t)), (60.0, left));
}

/// Between two optical sizes no drawing is there to change: an arrow key leaves every master as it is.
#[test]
fn between_two_optical_sizes_no_master_changes() {
    let mut texts = three();
    texts["texts"][0]["weight"]["at"] = json!([100.0, 40.0]);
    let mut t = opened(optical(), &texts, json!({"glyph": "n"}));
    assert_eq!(window(&t), [100.0, 40.0]);
    let before = t.app.session.font().unwrap().glyph("n").unwrap().clone();
    chord(&mut t, "a");
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "ArrowUp", json!({"shift": true}));
    t.frames(3);
    let after = t.app.session.font().unwrap().glyph("n").unwrap().clone();
    let shapes = |glyph: &glyphcraft_engine::model::Glyph| glyph.layers.iter().map(|layer| layer.shapes.clone()).collect::<Vec<_>>();
    assert_eq!(shapes(&before), shapes(&after));
}

/// The other places read the font where the line in use stands.
#[test]
fn proof_and_masters_go_where_the_line_in_use_stands() {
    for place in ["proof", "glyphs", "weights"] {
        let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
        go(&mut t, json!({"place": "edit", "glyph": "h", "fit": false, "axes": {"wght": 900, "opsz": 6}}));
        t.frames(3);
        go(&mut t, json!({"place": place}));
        assert_eq!(window(&t), PLACES[1], "{place}");
    }
}

/// A second side that isn't linked has a row of its own: the line in use there moves nothing on the first side.
#[test]
fn an_unlinked_side_stands_by_itself() {
    let mut t = opened(optical(), &three(), json!({"glyph": "n"}));
    go(&mut t, json!({"place": "glyphs", "second": true}));
    t.link(false);
    t.frames(3);
    go(&mut t, json!({"place": "glyphs", "second": true, "axes": {"opsz": 72}}));
    t.frames(4);
    let second = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        places.view_of(&t.app.view.state, true).unwrap().weight().unwrap().location.clone()
    };
    assert_eq!((window(&t), second(&t)), (PLACES[0].to_vec(), vec![100.0, 72.0]));
    go(&mut t, json!({"place": "edit", "glyph": "h", "fit": false, "axes": {"wght": 900, "opsz": 6}}));
    t.frames(4);
    assert_eq!((window(&t), second(&t)), (PLACES[1].to_vec(), vec![100.0, 72.0]));
    assert_eq!(lines(&t), PLACES);
    // Linked again, it holds what the first side does.
    t.link(true);
    t.frames(4);
    assert_eq!((window(&t), second(&t)), (PLACES[1].to_vec(), PLACES[1].to_vec()));
    assert_eq!(lines(&t), PLACES);
}

/// Of many axes a label shows those on which its own line stands away from where the font starts from.
#[test]
fn a_label_shows_the_axes_its_own_line_stands_away_on() {
    let mut s = two_axes();
    s.edit("two axes more", |font| {
        for (n, name) in ["Lean", "Grade"].into_iter().enumerate() {
            font.axes.edit().push(glyphcraft_model::Axis { name: name.into(), tag: name.to_uppercase(), ..Default::default() });
            let axis = font.axes[n + 2].id;
            Arc::make_mut(&mut font.instances).iter_mut().for_each(|instance| instance.location.set(axis, 0.0));
            let masters = Arc::make_mut(&mut font.masters);
            masters.iter_mut().for_each(|master| master.location.set(axis, 0.0));
            let mut far = masters[0].clone();
            (far.id, far.name) = (format!("far{n}"), format!("Far {name}"));
            far.location.set(axis, 50.0);
            masters.push(far);
            let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
            for name in names {
                let mut g = font.glyph_mut(&name)?;
                let mut layer = g.layers[0].clone();
                (layer.id, layer.master) = (format!("far{n}"), format!("far{n}"));
                g.layers.push(layer);
            }
        }
        Ok(())
    })
    .unwrap();
    let line = |text: &str, at: [f64; 4]| json!({"text": text, "size": 60.0, "weight": {"name": "", "at": at, "axes": true}});
    let texts = json!({"texts": [line("n", [100.0, 100.0, 0.0, 0.0]), line("h", [100.0, 75.0, 0.0, 50.0])]});
    let mut t = opened(s, &texts, json!({"glyph": "n"}));
    let rows: Vec<f32> = at_labels(&mut t, "Line spacing").iter().map(|field| field.1.center().y).collect();
    let mut shows = |name: &str| {
        let all = at_labels(&mut t, name);
        [0, 1].map(|row| all.iter().filter(|field| (field.1.center().y - rows[row]).abs() < 4.0).map(|field| field.2).collect::<Vec<_>>())
    };
    assert_eq!(shows("Width"), [vec![], vec![75.0]]);
    assert_eq!(shows("Grade"), [vec![], vec![50.0]]);
    assert_eq!(shows("Lean"), [Vec::<f64>::new(), vec![]]);
}

/// The window with Masters on the first side, so that the state has no texts there but those of an [`Edit`] that is none of the
/// window's. A font that is opened shows there too, for the window's Edit has the other side.
fn without_edit() -> TestApp {
    let mut t = with_edit_beside("weights", font());
    go(&mut t, json!({"place": "weights", "glyph": "n", "view": "letter"}));
    t.link(false);
    t
}

/// Has `edit` read the font in front for the first side, as the window has the place that shows. Returns the font.
fn read(t: &mut TestApp, edit: &mut Edit, languages: Option<&[String]>) -> u64 {
    pass(t, |cx| {
        Place::see(edit, &cx.app.view.state, false);
        let (doc, at) = (Rc::clone(&cx.view.doc), cx.stand());
        let has_texts = cx.app.view.state.doc(doc.id).unwrap().desk(false).edit().is_some();
        let texts = edit.read(&doc, &Reads { settings: cx.app.session.settings(), languages, at: &at, has_texts });
        if let Some(texts) = texts {
            cx.app.act(&texts.of(doc.id, false));
        }
        doc.id
    })
}

fn ids(edit: &EditState) -> Vec<TextId> {
    edit.texts().mine().iter().map(|text| text.id).collect()
}

/// What the state has for the font in front, until `edit` shows it.
fn came<'a>(t: &'a TestApp, edit: &Edit) -> Option<&'a EditState> {
    let doc = t.app.session.active().unwrap().id;
    edit.arrived.iter().any(|made| made.doc == doc).then(|| t.edit(false))
}

/// The lines of another font are there as soon as the window reads it. Until Edit shows them the canvas is still that of the
/// font before: when that one comes back meanwhile, nothing happened to it.
#[test]
fn the_lines_of_a_font_are_there_before_edit_shows_them() {
    fn activate(t: &mut TestApp, index: usize) {
        t.app.session.execute("document.activate", &json!({"index": index})).unwrap();
    }
    let mut t = without_edit();
    let mut edit = Edit::default();
    let first = read(&mut t, &mut edit, None);
    let waits = ids(came(&t, &edit).unwrap());
    assert!(!waits.is_empty() && !edit.stays(), "nobody saw them yet");
    pass(&mut t, |cx| edit.begin(cx));
    assert_eq!((ids(edit.canvas.mine()), edit.font, came(&t, &edit)), (waits, Some(first), None), "the same lines show");
    let before = edit.canvas.texts().kept(t.app.session.font().unwrap());
    pass(&mut t, |cx| {
        let (id, doc) = (ids(edit.canvas.mine())[0], Rc::clone(&cx.view.doc));
        let len = edit.canvas.texts().get(id).unwrap().items.len();
        assert!(edit.canvas.write(id, 0..len, doc.items("ohn", 9), cx));
        edit.canvas.hold(Spot { text: id, item: 1, nth: 0 }, cx);
        edit.canvas.offer_letter(&"o".into(), cx);
    });
    let there = edit.canvas.mine().clone();
    assert!(there.texts().strip().is_some() && there.held().is_some());

    let other = glyphcraft_model::Font::clone(&optical().active().unwrap().font);
    t.app.session.add_document(other, None).unwrap();
    let second = read(&mut t, &mut edit, None);
    assert!(second != first && came(&t, &edit).is_some_and(|came| ids(came).iter().all(|id| !ids(&there).contains(id))));
    assert_eq!((edit.canvas.mine(), edit.font), (&there, Some(first)));
    activate(&mut t, 0);
    assert_eq!(read(&mut t, &mut edit, None), first);
    assert_eq!((edit.canvas.mine(), came(&t, &edit)), (&there, None), "with its offered line, and the names of the lines");
    pass(&mut t, |cx| {
        edit.canvas.close(cx);
        assert!(edit.canvas.undo(false, cx));
    });
    assert_eq!(edit.canvas.texts().kept(t.app.session.font().unwrap()), before, "and with its steps");

    // Shown, the other one takes its place, and what waited for a font as it was before does not.
    activate(&mut t, 1);
    read(&mut t, &mut edit, None);
    let waited = ids(came(&t, &edit).unwrap());
    t.app.session.execute("spacing.setWidth", &json!({"glyphs": ["n"], "value": 777})).unwrap();
    pass(&mut t, |cx| edit.begin(cx));
    assert_eq!((edit.font, edit.left.iter().map(|left| left.font).collect::<Vec<_>>()), (Some(second), vec![first]));
    assert_ne!(ids(edit.canvas.mine()), waited);
}

/// The word a font is shown with is that of the letters, the languages and the word lists it has when Edit shows, whatever was
/// made ready before.
#[test]
fn the_word_that_shows_is_chosen_for_the_font_as_it_is_then() {
    let few: Vec<u32> = "ante".chars().map(u32::from).collect();
    let more: Vec<u32> = "anterisoldcuhmpg".chars().map(u32::from).collect();
    let font_of = |drawn: &[u32]| glyphcraft_model::Font::clone(&crate::places::testing::font_of(drawn, &[]).active().unwrap().font);
    let word = |edit: &EditState| spell(edit.texts().mine()[0].items.items());
    let ready = |t: &mut TestApp, edit: &mut Edit, languages: Option<&[String]>| {
        read(t, edit, languages);
        came(t, edit).map(|came| (word(came), ids(came)[0]))
    };
    let mut t = without_edit();
    let mut edit = Edit::default();
    pass(&mut t, |cx| edit.begin(cx));
    t.app.session.add_document(font_of(&few), None).unwrap();
    let before = ready(&mut t, &mut edit, None).unwrap();
    assert_eq!(ready(&mut t, &mut edit, None), Some(before.clone()), "nothing changed");
    assert_ne!(ready(&mut t, &mut edit, Some(&["latin/de".to_string()])).unwrap().1, before.1, "other languages");
    // The font before shows again, and this one gets more letters meanwhile.
    ready(&mut t, &mut edit, None);
    t.app.session.execute("document.activate", &json!({"index": 0})).unwrap();
    assert_eq!(ready(&mut t, &mut edit, None), None);
    t.app.session.execute("document.activate", &json!({"index": 1})).unwrap();
    let all = font_of(&more);
    t.app
        .session
        .edit("more letters", |font| {
            *font = all;
            Ok(())
        })
        .unwrap();
    let chosen_now = pass(&mut t, |cx| {
        edit.begin(cx);
        let (doc, at) = (Rc::clone(&cx.view.doc), cx.stand());
        let with = Reads { settings: cx.app.session.settings(), languages: cx.languages.now(), at: &at, has_texts: false };
        spell(Edit::default().first_texts(&doc, &with).texts[0].items.items())
    });
    assert_eq!(word(edit.canvas.mine()), chosen_now);
    assert_ne!(word(edit.canvas.mine()), before.0);
}
