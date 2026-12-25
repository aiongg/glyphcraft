//! Where the lines of Edit stand on the axes: what one line does when it is led somewhere, when the font changes under it, and
//! when a step is taken back.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::type_complexity)]

use std::sync::Arc;

use glyphcraft_model::{Font, Glyph};
use glyphcraft_textlayout::{Charmap, Item};
use serde_json::{Value, json};

use crate::edit::EditAct;
use crate::stand::Stand;
use crate::testing::{DOC, Window, alone, at, font, letters, with_glyphs};
use crate::texts::{Codes, Look, Offer, Own, Reader, RowId, Spot, Text, TextId, read_texts};
use crate::{Action, Layout, Shown};

/// Edit over `font` with one line, whose rows stand at `places`: a letter each.
fn line(font: &Arc<Font>, places: &[&[f64]]) -> (Window, TextId) {
    let mut window = Window::new(font);
    let mut items = vec![Item::Missing('a'); 2 * places.len() - 1];
    items.iter_mut().skip(1).step_by(2).for_each(|item| *item = Item::LineBreak);
    window.texts(vec![Text::new(items, at(places[0]), 80.0).with_own(places.iter().map(|to| Own::new(Some(at(to)), None)))]);
    let id = window.text(0);
    (window, id)
}

fn led(text: TextId, row: RowId, to: &[f64]) -> EditAct {
    EditAct::Move { text, row, to: at(to), visit: None }
}

fn drag(text: TextId, row: RowId, to: &[f64]) -> EditAct {
    EditAct::Drag { text, row, to: at(to), visit: None }
}

/// Rows go together on the axes on which all agree. Where one stands at the place already it is the one to go on with, else the
/// row that is led goes there alone.
#[test]
fn a_row_goes_alone_where_the_rows_differ_and_with_all_where_they_agree() {
    let font = font(&["wght", "opsz"], &[&[100.0, 6.0], &[900.0, 6.0], &[100.0, 72.0], &[900.0, 72.0]]);
    let (light, bold) = ([100.0, 6.0], [900.0, 6.0]);
    let rows = [
        ("size, of all", [light, bold], 0, [100.0, 72.0], [[100.0, 72.0], [900.0, 72.0]], 0),
        ("to the weight of the other", [light, bold], 0, bold, [light, bold], 1),
        ("both, and the other is there then", [light, bold], 0, [900.0, 72.0], [[100.0, 72.0], [900.0, 72.0]], 1),
        ("to a weight of its own", [light, bold], 1, [500.0, 6.0], [light, [500.0, 6.0]], 1),
        ("where one stands", [light, bold], 1, bold, [light, bold], 1),
        ("weight, of all", [light, [100.0, 72.0]], 1, [900.0, 72.0], [bold, [900.0, 72.0]], 1),
    ];
    for (what, before, row, to, after, on) in rows {
        let (mut window, id) = line(&font, &[&before[0], &before[1]]);
        let ids = [0, 1].map(|nth| window.row(id, nth));
        window.edit(led(id, ids[row], &to));
        assert_eq!((window.places(id), window.canvas().line_in_use()), (after.map(|at| at.to_vec()).to_vec(), Some((id, ids[on]))), "{what}");
        assert!(!window.edit(led(id, 0, &light)), "{what}: a row that is gone moves nothing");
    }
}

/// While a value is dragged the row shows it, also over the place of another row, and is still where it was for a save. It moves
/// when the drag ends, also by whatever the person does next; what the window does by itself lets it go on.
#[test]
fn a_drag_shows_the_place_and_moves_the_row_when_it_ends() {
    let font = font(&["wght"], &[&[100.0], &[900.0]]);
    let start: [&[f64]; 3] = [&[100.0], &[400.0], &[700.0]];
    let ends = |id: TextId| {
        [EditAct::EndDrag, EditAct::LetGo, EditAct::Step { redo: false, alone: false }, EditAct::Caret { text: id, anchor: 0, cursor: 0 }]
    };
    for (path, then, on) in
        [(vec![250.0, 400.0, 700.0], start.map(<[f64]>::to_vec), 2), (vec![700.0, 250.0], [vec![250.0], vec![400.0], vec![700.0]], 0)]
    {
        for nth in 0..4 {
            let (mut window, id) = line(&font, &start);
            let (kept, rows) = (window.stack().kept(&font), [0, 1, 2].map(|nth| window.row(id, nth)));
            for to in &path {
                window.edit(drag(id, rows[0], &[*to]));
                window.edit(EditAct::LaidOut { held: None, letter: None });
                assert_eq!(window.places(id), [vec![*to], vec![400.0], vec![700.0]]);
                assert_eq!((window.stack().kept(&font), window.stack().dragged()), (kept.clone(), Some((id, rows[0]))));
            }
            let end = ends(id)[nth].clone();
            let what = format!("{path:?}, {end:?}");
            window.edit(end);
            assert_eq!((window.places(id), window.stack().dragged()), (then.to_vec(), None), "{what}");
            assert_eq!(window.canvas().line_in_use(), Some((id, rows[on])), "{what}");

            window.edit(drag(id, rows[1], &[500.0]));
            window.edit(EditAct::CancelDrag);
            assert_eq!((window.places(id), window.stack().dragged()), (then.to_vec(), None), "{what}: given up");
        }
    }
}

/// A line that stands at a master goes along with it, also where another one stands at the same spot. One that stands between them
/// stays when a master passes over it. Undo has every line back where it was, but for one that somebody moved since.
#[test]
fn a_line_goes_along_with_its_own_master_and_comes_back_with_undo() {
    let before = font(&["wght"], &[&[100.0], &[900.0], &[900.0]]);
    let mut window = Window::new(&before);
    let stands = [Stand::at_master(&before, "m1").unwrap(), Stand::at_master(&before, "m2").unwrap(), at(&[400.0])];
    window.texts(stands.map(|to| Text::new(vec![Item::Missing('a')], to, 80.0)).to_vec());
    let ids @ [first, second, between] = [0, 1, 2].map(|nth| window.text(nth));
    let of = |window: &Window| ids.map(|id| window.places(id)[0][0]);
    let master = |window: &Window, id| window.stack().get(id).unwrap().at().master().map(str::to_string);
    let moved = |to: f64| font(&["wght"], &[&[100.0], &[900.0], &[to]]);
    let over = moved(400.0);
    window.moves(&over, false);
    assert_eq!(of(&window), [900.0, 400.0, 400.0]);
    assert_eq!(master(&window, between), None, "it doesn't take the line there along");
    window.moves(&moved(200.0), false);
    assert_eq!(of(&window), [900.0, 200.0, 400.0]);
    let row = window.row(between, 0);
    window.edit(led(between, row, &[300.0]));
    window.moves(&over, false);
    assert_eq!(of(&window), [900.0, 400.0, 300.0]);
    window.moves(&before, false);
    assert_eq!(of(&window), [900.0, 900.0, 300.0]);
    assert_eq!([first, second].map(|id| master(&window, id)), [Some("m1".into()), Some("m2".into())]);
}

/// A master that is dragged past a line and back leaves it where it is, whether the change is given up or kept.
#[test]
fn a_change_under_way_carries_the_lines_from_its_beginning() {
    let bold = |at: f64| font(&["wght"], &[&[100.0], &[at]]);
    let before = bold(900.0);
    for kept in [false, true] {
        let (mut window, id) = line(&before, &[&[850.0]]);
        for to in [500.0, 120.0, 870.0] {
            window.tell(&before, &bold(to), &[], true);
            assert_eq!(window.places(id), [[850.0_f64.min(to)]], "{to}");
        }
        if kept {
            let after = bold(600.0);
            window.tell(&before, &after, &[], true);
            window.tell(&before, &after, &[], false);
            assert_eq!(window.places(id), [[600.0]]);
        }
        window.tell(&before, &before, &[], false);
        assert_eq!(window.places(id), [[850.0]], "kept: {kept}");
    }
}

/// An axis that is taken out and comes back with Undo has the lines where they stood on it. On one that is new they stand where the
/// font starts from.
#[test]
fn a_line_has_its_place_on_an_axis_back() {
    let two = font(&["wght", "opsz"], &[&[100.0, 18.0], &[900.0, 18.0], &[100.0, 72.0]]);
    let one = font(&["wght"], &[&[100.0], &[900.0]]);
    let (mut window, id) = line(&two, &[&[450.0, 40.0], &[900.0, 72.0]]);
    window.moves(&one, false);
    assert_eq!(window.places(id), [[450.0], [900.0]]);
    window.moves(&two, false);
    assert_eq!(window.places(id), [[450.0, 40.0], [900.0, 72.0]]);
    window.moves(&one, false);
    let first = window.row(id, 0);
    window.edit(led(id, first, &[500.0]));
    window.moves(&two, false);
    assert_eq!(window.places(id), [[500.0, 18.0], [900.0, 18.0]], "moved since");
}

/// A place is no step. A row that comes back with a step stands where it stood, and on an axis on which it agreed with the rows that
/// are still there, where they stand now.
#[test]
fn a_row_that_comes_back_goes_along_with_the_others() {
    let font = font(&["wght", "opsz"], &[&[100.0, 6.0], &[900.0, 6.0], &[100.0, 72.0], &[900.0, 72.0]]);
    let (mut window, id) = line(&font, &[&[100.0, 6.0], &[900.0, 6.0]]);
    let gone = window.row(id, 1);
    window.edit(EditAct::Write { text: id, range: 1..3, items: Vec::new() });
    let first = window.row(id, 0);
    window.edit(led(id, first, &[500.0, 72.0]));
    assert_eq!(window.places(id), [[500.0, 72.0]]);
    window.edit(EditAct::Step { redo: false, alone: false });
    assert_eq!((window.places(id), window.row(id, 1)), (vec![vec![500.0, 72.0], vec![900.0, 72.0]], gone));
    window.edit(EditAct::Step { redo: true, alone: false });
    assert_eq!(window.places(id), [[500.0, 72.0]]);
}

/// An offered text one wrote in, or kept, is offered again by the step back, and is the person's again by the step forward.
#[test]
fn a_step_back_offers_a_text_again() {
    let font = font(&["wght"], &[&[100.0], &[900.0]]);
    let offered = Offer { by: "test", name: "a".into(), text: Text::new(vec![Item::Missing('a')], at(&[100.0]), 80.0), hold: None };
    for how in ["kept", "written"] {
        let (mut window, _) = line(&font, &[&[100.0]]);
        window.edit(EditAct::Offer(offered.clone()));
        let id = window.stack().strip().unwrap().text.id;
        window.edit(if how == "kept" { EditAct::Keep } else { EditAct::Write { text: id, range: 0..0, items: vec![Item::Missing('b')] } });
        let state = |window: &Window| (window.stack().mine().len(), window.stack().strip().map(|offer| offer.text.id));
        assert_eq!(state(&window), (2, None), "{how}");
        window.edit(EditAct::Step { redo: false, alone: false });
        assert_eq!(state(&window), (1, Some(id)), "{how}, back");
        assert_eq!(window.stack().get(id).unwrap().items.len(), 1, "{how}, back");
        window.edit(EditAct::Step { redo: true, alone: false });
        assert_eq!(state(&window), (2, None), "{how}, again");
    }
}

/// Letters that go with a step of the font take the place of others without a step of the texts, and a row they begin has a number.
#[test]
fn letters_that_go_with_a_step_of_the_font_are_none_of_the_texts() {
    let font = font(&["wght"], &[&[100.0], &[900.0]]);
    let (mut window, text) = line(&font, &[&[100.0]]);
    let written = window.stack().rewritten();
    let new = vec![Item::Missing('x'), Item::LineBreak, Item::Missing('y')];
    let instead = |range| EditAct::Look { text, look: Look::Instead(range, new.clone()) };
    assert!(window.edit(instead(0..0)));
    assert!(window.stack().get(text).unwrap().items.items().starts_with(&new) && window.row(text, 0) != window.row(text, 1));
    assert_eq!((window.stack().is_next(false, 0), window.stack().rewritten()), (false, written));
    assert!(!window.edit(instead(90..95)), "there is no such place");
}

/// Each side notes its texts in the font, which holds `there`, as a save has them do. Gives what the font holds then.
fn saved(window: &mut Window, there: &Value) -> Value {
    let mut there = there.clone();
    for second in [false, true] {
        let texts = window.desk(second).edit().map(|edit| edit.texts()).filter(|texts| texts.is_changed());
        let Some(note) = texts.map(|texts| texts.joined(&window.font, &there)) else { continue };
        for second in [false, true] {
            window.act(&Action::Edit { doc: DOC, second, act: EditAct::Noted(note.clone()) });
        }
        there = note.now;
    }
    there
}

/// Two sides show the lines of one font. One of them is written in or taken out in the first side, and the font changes so that the
/// lines are saved in another way: the font holds what the first side shows, and no line in the way it was saved before. That is so
/// too where the other side has the lines in another size, or is gone.
#[test]
fn a_line_changed_on_one_side_is_not_brought_back_by_the_other() {
    let glyphs = |font: &Font, first: &str| Arc::new(with_glyphs(font, &[(first, &[]), ("B", &[]), ("C", &[])]));
    let axes = &["wght", "opsz"][..];
    let before = glyphs(&font(axes, &[&[100.0, 18.0], &[900.0, 18.0]]), "A");
    let changes: [(&str, Arc<Font>, &[(&str, &str)]); 3] = [
        ("a master is moved", glyphs(&font(axes, &[&[100.0, 18.0], &[700.0, 18.0]]), "A"), &[]),
        ("an axis is taken out", glyphs(&font(&["wght"], &[&[100.0], &[900.0]]), "A"), &[]),
        ("a letter gets another name", glyphs(&before, "D"), &[("A", "D")]),
    ];
    let sorted = |texts: &Value| {
        let mut all: Vec<String> = texts["texts"].as_array().unwrap().iter().map(Value::to_string).collect();
        all.sort_unstable();
        all
    };
    for (what, after, renames) in changes {
        for (done, first, open) in (0..12).map(|i| (["left alone", "written in", "taken out"][i % 3], i % 2 == 0, i < 6)) {
            let what = format!("{what}, a line is {done}, before that: {first}, the other side is there: {open}");
            let mut window = Window::new(&before);
            window.layout = Layout { first: Shown::Edit, second: Some(Shown::Edit), linked: false };
            let texts =
                vec![Text::new(letters("A"), Stand::at_master(&before, "m1").unwrap(), 80.0), Text::new(letters("B"), at(&[400.0, 40.0]), 80.0)];
            window.texts(texts.clone());
            let own = window.stack().kept(&before);
            for second in [false, true] {
                window.act(&Action::Texts { doc: DOC, second, texts: texts.clone(), own: Some(own.clone()), given: false });
            }
            window.act(&Action::Edit { doc: DOC, second: true, act: EditAct::Fit { from: 80.0, to: 120.0 } });
            if !open {
                window.layout = alone(Shown::Edit);
                window.act(&Action::Arranged { second_is_new: false, links: false, refused: Vec::new() });
            }
            let act = |window: &mut Window| {
                let text = window.text(0);
                match done {
                    "written in" => window.edit(EditAct::Write { text, range: 0..0, items: letters("C") }),
                    "taken out" => window.edit(EditAct::Remove(text)),
                    _ => false,
                }
            };
            if first {
                act(&mut window);
            }
            window.tell(&before, &after, renames, false);
            if !first {
                act(&mut window);
            }
            let there = saved(&mut window, &own);
            assert_eq!(sorted(&there), sorted(&window.stack().kept(&after)), "{what}");
            let there = saved(&mut window, &there);
            assert_eq!(sorted(&there), sorted(&window.stack().kept(&after)), "{what}, saved again");
            if open {
                // The other line, taken out in the other side.
                let other = window.desk(true).edit().unwrap().texts().mine()[1].id;
                window.act(&Action::Edit { doc: DOC, second: true, act: EditAct::Remove(other) });
                let line = window.stack().mine().last().unwrap().saved(&Codes::of(&after));
                let now = saved(&mut window, &there);
                assert_eq!(sorted(&now).len(), sorted(&there).len() - 1, "{what}, and the other line goes");
                assert!(!sorted(&now).contains(&line.to_string()), "{what}, and the other line goes");
                assert_eq!(sorted(&saved(&mut window, &now)), sorted(&now), "{what}, and stays away");
            }
        }
    }
}

/// Lines that are the same are counted: a copy made on one side stays beside its original, and one of two that is taken out is gone,
/// though the other side has as many as before and notes its texts as well. So it is where the letters got other names in between,
/// also names that were exchanged.
#[test]
fn lines_that_are_the_same_are_counted() {
    let none: &[(&str, &str)] = &[];
    let glyphs = |names: [&str; 3]| Arc::new(with_glyphs(&font(&["wght"], &[&[100.0], &[900.0]]), &names.map(|name| (name, none))));
    let before = glyphs(["A", "B", "C"]);
    let renamed = glyphs(["D", "B", "C"]);
    type Does = fn(&mut Window, bool);
    let act = |window: &mut Window, second, act| window.act(&Action::Edit { doc: DOC, second, act });
    let first = |window: &Window, second| window.desk(second).edit().unwrap().texts().mine()[0].id;
    let copy: Does = |window, second| {
        let text = window.desk(second).edit().unwrap().texts().mine()[0].id;
        window.act(&Action::Edit { doc: DOC, second, act: EditAct::Twice(text) });
    };
    let remove: Does = |window, second| {
        let text = window.desk(second).edit().unwrap().texts().mine()[0].id;
        window.act(&Action::Edit { doc: DOC, second, act: EditAct::Remove(text) });
    };
    let cases: [(&str, &str, &[(Does, bool)], &str, &str, &str); 6] = [
        ("a copy on one side", "AB", &[(copy, true)], "/A /A /B", "/B /D /D", "/A /B /B"),
        ("a copy on both", "AB", &[(copy, true), (copy, false)], "/A /A /B", "/B /D /D", "/A /B /B"),
        ("one of two is taken out", "AAB", &[(remove, true)], "/A /B", "/B /D", "/A /B"),
        ("one of two is taken out on both", "AAB", &[(remove, true), (remove, false)], "/A /B", "/B /D", "/A /B"),
        ("both are taken out", "AAB", &[(remove, true), (remove, true)], "/B", "/B", "/A"),
        ("the only one is taken out", "AB", &[(remove, true)], "/B", "/B", "/A"),
    ];
    for (what, lines, does, same, other, exchanged) in cases {
        let changes: [(&Arc<Font>, &[(&str, &str)], &str); 3] =
            [(&before, &[], same), (&renamed, &[("A", "D")], other), (&before, &[("A", "B"), ("B", "A")], exchanged)];
        for (after, renames, expected) in changes {
            for turned in [false, true] {
                let what = format!("{what}, {renames:?}, by the first side: {turned}");
                let mut window = Window::new(&before);
                window.layout = Layout { first: Shown::Edit, second: Some(Shown::Edit), linked: false };
                let texts: Vec<Text> = lines.chars().map(|c| Text::new(letters(&c.to_string()), at(&[400.0]), 80.0)).collect();
                window.texts(texts.clone());
                let own = window.stack().kept(&before);
                for second in [false, true] {
                    window.act(&Action::Texts { doc: DOC, second, texts: texts.clone(), own: Some(own.clone()), given: false });
                    // It notes its texts, for something was changed in it and changed back.
                    let top = first(&window, second);
                    act(&mut window, second, EditAct::Shift { text: top, by: 1 });
                    act(&mut window, second, EditAct::Shift { text: top, by: -1 });
                }
                for (does, second) in does {
                    does(&mut window, *second != turned);
                }
                if !renames.is_empty() {
                    window.tell(&before, after, renames, false);
                }
                let there = saved(&mut window, &own);
                assert_eq!(words(&there), expected, "{what}");
                assert_eq!(words(&saved(&mut window, &there)), expected, "{what}, saved again");
            }
        }
    }
}

/// The words of the texts a font holds.
fn words(texts: &Value) -> String {
    let mut all: Vec<&str> = texts["texts"].as_array().unwrap().iter().map(|text| text["text"].as_str().unwrap().trim()).collect();
    all.sort_unstable();
    all.join(" ")
}

/// The letters got other names, the texts were saved, and the font is the version from before that again, with the texts it had then: each
/// line is there once, also where letters exchanged their names or one has that of the next.
#[test]
fn a_font_that_is_an_earlier_version_again_has_each_line_once() {
    let none: &[(&str, &str)] = &[];
    let glyphs = |names: &[&str]| {
        let glyphs: Vec<(&str, &[(&str, &str)])> = names.iter().map(|name| (*name, none)).collect();
        Arc::new(with_glyphs(&font(&["wght"], &[&[100.0], &[900.0]]), &glyphs))
    };
    let before = glyphs(&["A", "B"]);
    let cases: [(&str, Arc<Font>, &[(&str, &str)]); 3] = [
        ("another name", glyphs(&["D", "B"]), &[("A", "D")]),
        ("exchanged", glyphs(&["A", "B"]), &[("A", "B"), ("B", "A")]),
        ("the name of the next", glyphs(&["B", "C"]), &[("A", "B"), ("B", "C")]),
    ];
    for (what, after, renames) in cases {
        let back: Vec<(&str, &str)> = renames.iter().map(|(from, to)| (*to, *from)).collect();
        for sides in [1, 2] {
            let mut window = Window::new(&before);
            window.layout = Layout { first: Shown::Edit, second: (sides == 2).then_some(Shown::Edit), linked: false };
            let texts: Vec<Text> = ["A", "B"].map(|name| Text::new(letters(name), at(&[400.0]), 80.0)).to_vec();
            window.texts(texts.clone());
            let own = window.stack().kept(&before);
            for second in [false, true].into_iter().take(sides) {
                window.act(&Action::Texts { doc: DOC, second, texts: texts.clone(), own: Some(own.clone()), given: false });
            }
            window.tell(&before, &after, renames, false);
            assert_ne!(saved(&mut window, &own), own, "{what}");
            window.tell(&after, &before, &back, false);
            let there = saved(&mut window, &own);
            assert_eq!(words(&there), "/A /B", "{what}, sides: {sides}");
            assert_eq!(words(&saved(&mut window, &there)), "/A /B", "{what}, sides: {sides}, saved again");
        }
    }
}

/// One side took a line out that the other one still shows. That line is not saved again, also when it is taken out there and comes back
/// with Undo. One that is typed anew is, though it says the same.
#[test]
fn a_line_that_is_typed_again_is_saved_though_the_other_side_took_one_like_it_out() {
    let base = Arc::new(with_glyphs(&font(&["wght"], &[&[100.0], &[900.0]]), &[("A", &[]), ("B", &[])]));
    for (typed, saved_between) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut window = Window::new(&base);
        window.layout = Layout { first: Shown::Edit, second: Some(Shown::Edit), linked: false };
        let texts: Vec<Text> = ["A", "B"].map(|name| Text::new(letters(name), at(&[400.0]), 80.0)).to_vec();
        window.texts(texts.clone());
        let own = window.stack().kept(&base);
        for second in [false, true] {
            window.act(&Action::Texts { doc: DOC, second, texts: texts.clone(), own: Some(own.clone()), given: false });
        }
        let top = |window: &Window, second| window.desk(second).edit().unwrap().texts().mine()[0].id;
        let one = top(&window, false);
        window.edit(EditAct::Remove(one));
        let there = if saved_between { saved(&mut window, &own) } else { own };
        let other = top(&window, true);
        window.act(&Action::Edit { doc: DOC, second: true, act: EditAct::Remove(other) });
        let again = if typed { EditAct::Add { text: texts[0].clone(), at: None } } else { EditAct::Step { redo: false, alone: false } };
        window.act(&Action::Edit { doc: DOC, second: true, act: again });
        assert_eq!(window.desk(true).edit().unwrap().texts().mine().len(), 2);
        let there = saved(&mut window, &there);
        let what = format!("typed: {typed}, saved between: {saved_between}");
        assert_eq!(words(&there), if typed { "/A /B" } else { "/B" }, "{what}");
        assert_eq!(words(&saved(&mut window, &there)), words(&there), "{what}, saved again");
    }
}

/// A size that fits the paper is no change of the person's: the font keeps the size it had, also where a letter got another name.
#[test]
fn a_size_that_fits_is_not_saved_with_another_change() {
    let before = Arc::new(with_glyphs(&font(&[], &[&[]]), &[("A", &[])]));
    let after = Arc::new(with_glyphs(&before, &[("B", &[])]));
    let mut window = Window::new(&before);
    let texts = vec![Text::new(letters("A"), Stand::default(), 80.0)];
    window.texts(texts.clone());
    let own = window.stack().kept(&before);
    window.act(&Action::Texts { doc: DOC, second: false, texts, own: Some(own.clone()), given: false });
    window.edit(EditAct::Fit { from: 80.0, to: 120.0 });
    window.tell(&before, &after, &[("A", "B")], false);
    let line = saved(&mut window, &own)["texts"][0].clone();
    assert_eq!((&line["size"], line["text"] == own["texts"][0]["text"]), (&json!(80.0), false));
}

/// `font` with glyphs of these names, each with the character it stands for.
fn encoded(font: &Font, glyphs: &[(&str, Option<char>)]) -> Arc<Font> {
    let mut new = font.clone();
    new.glyphs.retain(|_| false);
    for (name, code) in glyphs {
        let mut glyph = Glyph::new(*name);
        glyph.unicodes = code.map(u32::from).into_iter().collect();
        new.glyphs.push(glyph);
    }
    Arc::new(new)
}

fn typed(name: &str, c: char) -> Item {
    Item::Glyph { name: name.into(), typed: Some(c) }
}

/// The words go on showing a glyph that gets another name, one entered by its name and a typed one, also after Undo of the rename and
/// in the steps from before it. A rename is no step, and nothing was typed.
#[test]
fn words_keep_a_renamed_glyph() {
    let of = |name| encoded(&font(&["wght"], &[&[100.0]]), &[(name, Some('n')), ("o", Some('o'))]);
    let (before, after) = (of("n"), of("n.new"));
    let mut window = Window::new(&before);
    window.texts(vec![Text::new(vec![Item::glyph("n"), typed("n", 'n'), Item::glyph("o")], Stand::home(&before), 80.0)]);
    let text = window.text(0);
    window.edit(EditAct::Write { text, range: 2..3, items: Vec::new() });
    let written = window.stack().rewritten();
    let words = |window: &Window| window.stack().get(text).unwrap().items.items().to_vec();
    window.tell(&before, &after, &[("n", "n.new")], false);
    assert_eq!(words(&window), [Item::glyph("n.new"), typed("n.new", 'n')]);
    window.tell(&after, &before, &[("n.new", "n")], false);
    assert_eq!(words(&window), [Item::glyph("n"), typed("n", 'n')]);
    window.tell(&before, &after, &[("n", "n.new")], false);
    assert_eq!(window.stack().rewritten(), written, "the view does not go to the caret");
    window.edit(EditAct::Step { redo: false, alone: false });
    assert_eq!(words(&window), [Item::glyph("n.new"), typed("n.new", 'n'), Item::glyph("o")], "the step from before the rename");
}

/// Another glyph takes the name of one that is removed: a typed letter is what its character says then, and one that was entered by its
/// name means the glyph that has it.
#[test]
fn a_typed_letter_does_not_go_over_to_a_glyph_that_takes_its_name() {
    let of = |glyphs: &[(&str, Option<char>)]| encoded(&font(&["wght"], &[&[100.0]]), glyphs);
    let (before, after) = (of(&[("n", Some('n')), ("o", Some('o'))]), of(&[("n", Some('o'))]));
    let mut window = Window::new(&before);
    window.texts(vec![Text::new(vec![Item::glyph("n"), typed("n", 'n'), typed("o", 'o')], Stand::home(&before), 80.0)]);
    window.tell(&before, &after, &[("o", "n")], false);
    assert_eq!(window.stack().mine()[0].items.items(), [Item::glyph("n"), Item::Missing('n'), typed("n", 'o')]);
}

/// A typed letter stays its glyph when the texts are read again, also where a rename gave its character to nobody, or another glyph
/// has it since. So it does in a text that nobody changed, where only the character goes over.
#[test]
fn a_renamed_glyph_comes_back_with_the_texts() {
    let of = |glyphs: &[(&str, Option<char>)]| encoded(&font(&["wght"], &[&[100.0]]), glyphs);
    let before = of(&[("n", Some('n')), ("o", Some('o'))]);
    let cases: [(Arc<Font>, &[(&str, &str)], &str); 3] = [
        (of(&[("eng", None), ("o", Some('o'))]), &[("n", "eng")], "eng"),
        (of(&[("n.old", None), ("o", Some('o')), ("n", Some('n'))]), &[("n", "n.old")], "n.old"),
        (of(&[("n", None), ("o", Some('o')), ("m", Some('n'))]), &[], "n"),
    ];
    for (after, renames, name) in cases {
        let mut window = Window::new(&before);
        let texts = vec![Text::new(vec![typed("n", 'n'), typed("o", 'o')], Stand::home(&before), 80.0)];
        window.texts(texts.clone());
        let own = window.stack().kept(&before);
        window.act(&Action::Texts { doc: DOC, second: false, texts, own: Some(own.clone()), given: false });
        window.tell(&before, &after, renames, false);
        let map = Charmap::new(&after);
        let with = Reader { font: &after, map: &map, along: None };
        for value in [window.stack().kept(&after), window.stack().joined(&after, &own).now] {
            let back = read_texts(&value, &with);
            assert_eq!(back[0].items.items(), [Item::glyph(name), typed("o", 'o')], "{name}");
        }
    }
}

/// A step that breaks a line in two or joins it changes no letter: the one that shows alone stays.
#[test]
fn a_letter_alone_stays_as_its_line_is_broken_and_joined() {
    let font = encoded(&font(&["wght"], &[&[100.0]]), &[("n", Some('n')), ("o", Some('o'))]);
    for lower in [false, true] {
        let mut window = Window::new(&font);
        window.texts(vec![Text::new(vec![typed("n", 'n'), typed("o", 'o')], Stand::home(&font), 80.0)]);
        let text = window.text(0);
        window.edit(EditAct::Caret { text, anchor: 1, cursor: 1 });
        window.edit(EditAct::Split(text));
        let joined = Spot { text, item: usize::from(lower), nth: 0 };
        let broken = if lower { Spot { text: window.text(1), item: 0, nth: 0 } } else { joined };
        window.edit(EditAct::Hold { spot: broken, letter: Some(if lower { "o" } else { "n" }.into()) });
        for (redo, held) in [(false, joined), (true, broken), (false, joined)] {
            assert!(window.edit(EditAct::Step { redo, alone: true }));
            assert_eq!(window.canvas().held(), Some(held), "lower: {lower}, redo: {redo}");
        }
    }
}

/// Of several letters that a step brings back, the first that is no space is held while one shows alone.
#[test]
fn a_step_holds_the_first_letter_that_is_no_space() {
    let font = encoded(&font(&["wght"], &[&[100.0]]), &[("space", Some(' ')), ("n", Some('n')), ("o", Some('o'))]);
    let mut window = Window::new(&font);
    window.texts(vec![Text::new(vec![typed("o", 'o')], Stand::home(&font), 80.0)]);
    let text = window.text(0);
    window.edit(EditAct::Write { text, range: 1..1, items: vec![typed("space", ' '), typed("n", 'n'), typed("space", ' ')] });
    window.edit(EditAct::Step { redo: false, alone: true });
    window.edit(EditAct::Step { redo: true, alone: true });
    assert_eq!(window.canvas().held(), Some(Spot { text, item: 2, nth: 0 }));
}
