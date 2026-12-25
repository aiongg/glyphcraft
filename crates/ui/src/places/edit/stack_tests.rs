//! Where the lines of a [`Stack`] stand on the axes, without a window: what one line does when it is led somewhere, when the font
//! changes under it, and when a step is taken back.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::{Axis, Font, Master, PerAxis};
use glyphcraft_textlayout::Item;
use serde_json::json;

use super::texts::{Own, RowId, Stack, Text, TextId};
use crate::app::carry::Names;
use crate::places::shared::doc::Doc;
use crate::places::shared::stand::Stand;
use crate::places::testing::font_at;

/// A font with these axes and a master at each of `places`, called `m0`, `m1` …; it starts from the first.
fn font(tags: &[&str], places: &[&[f64]]) -> Arc<Font> {
    let mut font = Font::new("Lines");
    font.axes = tags.iter().map(|tag| Axis { name: (*tag).into(), tag: (*tag).into(), ..Axis::default() }).collect();
    let one = font.masters.first().unwrap().clone();
    let masters = places.iter().enumerate().map(|(i, at)| Master { id: format!("m{i}"), location: PerAxis::as_read(at.to_vec()), ..one.clone() });
    font.masters = Arc::new(masters.collect());
    Arc::new(font)
}

fn at(values: &[f64]) -> Stand {
    Stand::new(values.to_vec(), None)
}

/// A canvas over `font` with one line, whose rows stand at `places`: a letter each.
fn line(font: &Arc<Font>, places: &[&[f64]]) -> (Stack, TextId) {
    let mut stack = Stack::default();
    stack.carry(font, false);
    let mut items = vec![Item::Missing('a'); 2 * places.len() - 1];
    items.iter_mut().skip(1).step_by(2).for_each(|item| *item = Item::LineBreak);
    let text = Text::new(items, at(places[0]), 80.0).with_own(places.iter().map(|to| Own::new(Some(at(to)), None)));
    let id = stack.add(0, text, None).unwrap();
    (stack, id)
}

fn places(stack: &Stack, id: TextId) -> Vec<Vec<f64>> {
    stack.get(id).unwrap().places().map(|at| at.values().to_vec()).collect()
}

fn row(stack: &Stack, id: TextId, row: usize) -> RowId {
    stack.get(id).unwrap().row_id(row).unwrap()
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
    for (what, before, led, to, after, on) in rows {
        let (mut stack, id) = line(&font, &[&before[0], &before[1]]);
        let ids = [0, 1].map(|nth| row(&stack, id, nth));
        assert_eq!(stack.move_to(id, ids[led], at(&to)), Some(ids[on]), "{what}");
        assert_eq!(places(&stack, id), after, "{what}");
        assert!(stack.move_to(id, 0, at(&light)).is_none() && places(&stack, id) == after, "{what}: a row that is gone moves nothing");
    }
}

/// While a value is dragged the row shows it, also over the place of another row, and is still where it was for a save. It moves
/// once nobody goes on with the drag and no button is down.
#[test]
fn a_drag_shows_the_place_and_moves_the_row_when_it_ends() {
    let font = font(&["wght"], &[&[100.0], &[900.0]]);
    let start: [&[f64]; 3] = [&[100.0], &[400.0], &[700.0]];
    let saved = |stack: &Stack| stack.kept();
    for (path, then, on) in
        [(vec![250.0, 400.0, 700.0], start.map(<[f64]>::to_vec), 2), (vec![700.0, 250.0], [vec![250.0], vec![400.0], vec![700.0]], 0)]
    {
        let (mut stack, id) = line(&font, &start);
        let (kept, rows) = (saved(&stack), [0, 1, 2].map(|nth| row(&stack, id, nth)));
        for to in &path {
            stack.drag_to(id, rows[0], at(&[*to]));
            assert_eq!(places(&stack, id), [vec![*to], vec![400.0], vec![700.0]]);
            assert_eq!((saved(&stack), stack.pass_over(false)), (kept.clone(), None), "a pass in which it moved");
        }
        assert_eq!(stack.pass_over(true), None, "the pointer rests");
        assert_eq!(stack.pass_over(false), Some((id, rows[on])), "{path:?}");
        assert_eq!((places(&stack, id), stack.dragged()), (then.to_vec(), None), "{path:?}");

        let before = places(&stack, id);
        stack.drag_to(id, rows[1], at(&[500.0]));
        stack.cancel_drag();
        assert_eq!((places(&stack, id), stack.dragged()), (before, None), "given up");
    }
}

/// A line that stands at a master goes along with it, also where another one stands at the same spot. One that stands between them
/// stays when a master passes over it. Undo has every line back where it was, but for one that somebody moved since.
#[test]
fn a_line_goes_along_with_its_own_master_and_comes_back_with_undo() {
    let spots: [&[f64]; 3] = [&[100.0], &[900.0], &[900.0]];
    let before = font(&["wght"], &spots);
    let mut stack = Stack::default();
    stack.carry(&before, false);
    let mut add = |to: Stand| stack.add(0, Text::new(vec![Item::Missing('a')], to, 80.0), None).unwrap();
    let [first, second, between] = [Stand::at_master(&before, "m1").unwrap(), Stand::at_master(&before, "m2").unwrap(), at(&[400.0])].map(&mut add);
    let of = |stack: &Stack| [first, second, between].map(|id| places(stack, id)[0][0]);
    let moved = |to: f64| font(&["wght"], &[&[100.0], &[900.0], &[to]]);
    let over = moved(400.0);
    stack.carry(&over, false);
    assert_eq!(of(&stack), [900.0, 400.0, 400.0]);
    assert_eq!(stack.get(between).unwrap().at().master(), None, "it doesn't take the line there along");
    stack.carry(&moved(200.0), false);
    assert_eq!(of(&stack), [900.0, 200.0, 400.0]);
    let id = row(&stack, between, 0);
    stack.move_to(between, id, at(&[300.0]));
    stack.carry(&over, false);
    assert_eq!(of(&stack), [900.0, 400.0, 300.0]);
    stack.carry(&before, false);
    assert_eq!(of(&stack), [900.0, 900.0, 300.0]);
    assert_eq!([first, second].map(|id| stack.get(id).unwrap().at().master().map(str::to_string)), [Some("m1".into()), Some("m2".into())]);
}

/// The texts are read anew when their font comes back to the front. A master that was deleted before that still has its line
/// once undo brings it back.
#[test]
fn a_line_finds_its_master_again_after_another_font_showed() {
    let mut session = font_at(&["wght"], &[&[100.0], &[900.0]]);
    let whole = Doc::read(&mut session, None).unwrap();
    let (mut stack, id) = line(&whole.font, &[&[100.0], &[900.0]]);
    session.execute("font.master.remove", &json!({"masters": ["m1"]})).unwrap();
    let less = Doc::read(&mut session, Some(&whole)).unwrap();
    stack.carry(&less.font, false);
    let gone = places(&stack, id);

    let mut back = Stack::default();
    back.read(&stack.saved(), &less);
    back.take_past(&stack.past());
    let id = back.mine()[0].id;
    assert_eq!(places(&back, id), gone);
    session.execute("edit.undo", &json!({})).unwrap();
    back.carry(&Doc::read(&mut session, Some(&less)).unwrap().font, false);
    assert_eq!(places(&back, id), [[100.0], [900.0]]);
}

/// A master that is dragged past a line and back leaves it where it is, whether the change is given up or kept.
#[test]
fn a_change_under_way_carries_the_lines_from_its_beginning() {
    let bold = |at: f64| font(&["wght"], &[&[100.0], &[at]]);
    let before = bold(900.0);
    for kept in [false, true] {
        let (mut stack, id) = line(&before, &[&[850.0]]);
        for to in [500.0, 120.0, 870.0] {
            stack.carry(&bold(to), true);
            assert_eq!(places(&stack, id), [[850.0_f64.min(to)]], "{to}");
        }
        if kept {
            let after = bold(600.0);
            stack.carry(&after, true);
            stack.carry(&after, false);
            assert_eq!(places(&stack, id), [[600.0]]);
        }
        stack.carry(&before, false);
        assert_eq!(places(&stack, id), [[850.0]], "kept: {kept}");
    }
}

/// An axis that is taken out and comes back with Undo has the lines where they stood on it. On one that is new they stand where the
/// font starts from.
#[test]
fn a_line_has_its_place_on_an_axis_back() {
    let two = font(&["wght", "opsz"], &[&[100.0, 18.0], &[900.0, 18.0], &[100.0, 72.0]]);
    let one = font(&["wght"], &[&[100.0], &[900.0]]);
    let (mut stack, id) = line(&two, &[&[450.0, 40.0], &[900.0, 72.0]]);
    stack.carry(&one, false);
    assert_eq!(places(&stack, id), [[450.0], [900.0]]);
    stack.carry(&two, false);
    assert_eq!(places(&stack, id), [[450.0, 40.0], [900.0, 72.0]]);
    stack.carry(&one, false);
    let first = row(&stack, id, 0);
    stack.move_to(id, first, at(&[500.0]));
    stack.carry(&two, false);
    assert_eq!(places(&stack, id), [[500.0, 18.0], [900.0, 18.0]], "moved since");
}

/// A place is no step. A row that comes back with a step stands where it stood, and on an axis on which it agreed with the rows that
/// are still there, where they stand now.
#[test]
fn a_row_that_comes_back_goes_along_with_the_others() {
    let font = font(&["wght", "opsz"], &[&[100.0, 6.0], &[900.0, 6.0], &[100.0, 72.0], &[900.0, 72.0]]);
    let (mut stack, id) = line(&font, &[&[100.0, 6.0], &[900.0, 6.0]]);
    let gone = row(&stack, id, 1);
    stack.write(id, 0, |text| assert!(text.replace(1..3, Vec::new())));
    let first = row(&stack, id, 0);
    stack.move_to(id, first, at(&[500.0, 72.0]));
    assert_eq!(places(&stack, id), [[500.0, 72.0]]);
    assert!(stack.undo(0));
    assert_eq!((places(&stack, id), row(&stack, id, 1)), (vec![vec![500.0, 72.0], vec![900.0, 72.0]], gone));
    assert!(stack.redo(0));
    assert_eq!(places(&stack, id), [[500.0, 72.0]]);
}

/// The words go on showing a glyph that gets another name, one entered by its name and a typed one, also after Undo of the rename and
/// in the steps from before it. A rename is no step.
#[test]
fn words_keep_a_renamed_glyph() {
    let mut session = Session::with_document();
    session.report_font_changes();
    let font = Arc::clone(&session.doc().unwrap().font);
    let mut stack = Stack::default();
    stack.carry(&font, false);
    let typed = |name: &str| Item::Glyph { name: name.into(), typed: Some('n') };
    let id = stack.add(0, Text::new(vec![Item::glyph("n"), typed("n"), Item::glyph("o")], Stand::home(&font), 80.0), None).unwrap();
    assert!(stack.write(id, 0, |text| assert!(text.replace(2..3, Vec::new()))));
    let run = |session: &mut Session, stack: &mut Stack, command: &str, params: serde_json::Value| {
        session.execute(command, &params).unwrap();
        for change in session.take_font_changes() {
            stack.rename(&Names::of(&change).unwrap());
        }
    };
    let words = |stack: &Stack| stack.get(id).unwrap().items.items().to_vec();
    run(&mut session, &mut stack, "glyph.rename", json!({"glyph": "n", "newName": "n.new"}));
    assert_eq!(words(&stack), [Item::glyph("n.new"), typed("n.new")]);
    run(&mut session, &mut stack, "edit.undo", json!({}));
    assert_eq!(words(&stack), [Item::glyph("n"), typed("n")]);
    run(&mut session, &mut stack, "edit.redo", json!({}));
    assert!(stack.undo(0), "the step from before the rename");
    assert_eq!(words(&stack), [Item::glyph("n.new"), typed("n.new"), Item::glyph("o")]);
}

/// A typed letter stays its glyph when the texts are read again, also where a rename gave its character to nobody, or another glyph
/// has it since.
#[test]
fn a_renamed_glyph_comes_back_with_the_texts() {
    let rename = |to: &str| ("glyph.rename", json!({"glyph": "n", "newName": to}));
    let another = [
        rename("n.old"),
        ("glyph.newGlyph", json!({"name": "n", "unicodes": ["006E"]})),
        ("glyph.setExport", json!({"glyphs": ["n.old"], "export": false})),
    ];
    for (steps, name, now) in [(&[rename("eng")][..], "eng", None), (&another[..], "n.old", Some("n"))] {
        let mut session = Session::with_document();
        session.report_font_changes();
        let before = Doc::read(&mut session, None).unwrap();
        let mut stack = Stack::default();
        stack.carry(&before.font, false);
        stack.add(0, Text::new(before.items("no", 9), Stand::home(&before.font), 80.0), None).unwrap();
        for (command, params) in steps {
            session.execute(command, params).unwrap();
        }
        for change in session.take_font_changes() {
            if let Some(names) = Names::of(&change) {
                stack.rename(&names);
            }
            stack.carry(&change.after, false);
        }
        let after = Doc::read(&mut session, Some(&before)).unwrap();
        assert_eq!(after.letter('n').map(|name| &**name), now, "what the character stands for");
        let mut back = Stack::default();
        back.read(&stack.saved(), &after);
        assert_eq!(back.mine()[0].items.items(), [Item::glyph(name), after.items("o", 1).remove(0)]);
    }
}
