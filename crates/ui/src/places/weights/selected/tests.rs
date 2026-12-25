//! What is marked, what one acts on and what opens are the same drawing, whatever was selected and whatever happened since.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use serde_json::json;

use super::super::columns::Source;
use super::*;
use crate::places::frame::arrange::Beside;
use crate::places::testing::{go, optical};
use crate::testing::TestApp;

/// Masters beside Edit, at Light 18. The letter n has a drawing of its own at 500, which is a weight of the row, and at 650,
/// which is none; Display Bold, which lies beside the row, does not blend.
fn window(linked: bool) -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = optical();
    t.app
        .session
        .edit("drawings of its own", |font| {
            let mut n = font.glyph_mut("n")?;
            let bold = n.layer("m02").unwrap().clone();
            for at in [500.0, 650.0] {
                let mut own = bold.clone();
                own.id = format!("own {at}");
                own.info.attrs.coordinates = vec![Some(at)];
                n.layers.push(own);
            }
            n.layer_mut("m06").unwrap().shapes.clear();
            Ok(())
        })
        .unwrap();
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
    t.app.places.as_mut().unwrap().beside(Some(("weights", Beside::Right)));
    t.app.places.as_mut().unwrap().link(linked);
    t.frames(3);
    t
}

fn pass<R>(t: &mut TestApp, f: impl FnOnce(&mut PlaceCx<'_>) -> R) -> R {
    let mut places = t.app.places.take().unwrap();
    places.read(&mut t.app);
    let out = places.with(&mut t.app, true, |_, cx| f(cx)).unwrap();
    t.app.places = Some(places);
    out
}

/// The view of a letter with every weight, once it knows what is wrong with n.
fn letter_view(t: &mut TestApp) -> Weights {
    let mut view = Weights { mode: Mode::Letter, show: Show::Every, ..Weights::default() };
    for _ in 0..100 {
        if !pass(t, |cx| view.faults.work(cx)) {
            return view;
        }
    }
    panic!("the faults are not found");
}

/// The held column, after everything that asks for it agreed: its place, its layer, and whether it was chosen.
fn held(view: &Weights, t: &mut TestApp, note: &str) -> (Vec<f64>, Option<String>, bool) {
    pass(t, |cx| {
        let list = view.columns(cx);
        let marked = &list[view.column_at(&list, cx).unwrap()];
        let column = view.held_column(cx).unwrap();
        assert_eq!(*marked, column, "{note}");
        let seen = Weights::view_at(&column, cx);
        assert_eq!(seen.weight().unwrap().location, column.weight.location, "{note}: what is measured");
        assert_eq!(view.row_at(cx), column.row.unwrap_or(cx.view.weight), "{note}");
        let (layer, place) = view.selected_drawing(cx);
        if let Some(place) = &place {
            assert_eq!((place, &layer), (&place_of(&column, cx), &column.layer().map(str::to_string)), "{note}: what opens");
        }
        (column.weight.location.clone(), column.layer().map(str::to_string), place.is_some())
    })
}

#[test]
fn what_is_marked_measured_and_opened_is_one_drawing() {
    for linked in [true, false] {
        let mut t = window(linked);
        let mut view = letter_view(&mut t);
        let list = pass(&mut t, |cx| view.columns(cx));
        let has = |is: &dyn Fn(&Column) -> bool| assert!(list.iter().any(is), "{list:?}");
        has(&|c| c.row.is_some() && matches!(c.source, Source::Drawn(_)));
        has(&|c| c.row.is_some() && matches!(c.source, Source::Only(_)));
        has(&|c| c.row.is_none() && matches!(c.source, Source::Only(_)));
        has(&|c| c.row.is_none() && matches!(c.source, Source::Drawn(_)));
        for column in &list {
            let note = format!("linked: {linked}, {:?} at {:?}", column.source, column.weight.location);
            let there = column.weight.location.clone();
            let layer = column.layer().map(str::to_string);
            let begin = pass(&mut t, |cx| cx.stand());
            pass(&mut t, |cx| view.select_column(column, cx));
            assert_eq!(held(&view, &mut t, &note), (there.clone(), layer.clone(), true), "{note}");
            if let Source::Only(id) = &column.source {
                let own = t.app.session.font().unwrap().glyph("n").unwrap().layer(id).unwrap().clone();
                let gone = json!({"command": "layers.delete", "params": {"glyphs": ["n"], "layers": [id]}});
                t.ok("engine.execute", gone);
                t.frames(2);
                let now = held(&view, &mut t, &note);
                // Beside the row nothing is left there: then it is the place of the screen, for all of them.
                assert_eq!((now.0 == there, now.1 == layer, now.2), (column.row.is_some(), false, column.row.is_some()), "{note}, taken out");
                // Not by Undo, which leads the line in Edit to what it changed.
                let back = |font: &mut glyphcraft_model::Font| {
                    font.glyph_mut("n")?.layers.push(own);
                    Ok(())
                };
                t.app.session.edit("drawn again", back).unwrap();
                t.frames(2);
                assert_eq!(held(&view, &mut t, &note), (there.clone(), layer.clone(), true), "{note}, back");
            }
            // The letter o has no drawing of its own.
            pass(&mut t, |cx| cx.hold("o"));
            let other = held(&view, &mut t, &format!("{note}, in o"));
            assert_ne!(other.1.as_deref().map(|id| id.starts_with("own")), Some(true), "{note}");
            // A selection of the letter view is none in the lists.
            view.mode = Mode::Masters;
            pass(&mut t, |cx| assert_eq!((view.row_at(cx), view.selected_drawing(cx)), (cx.view.weight, (None, None)), "{note}"));
            view.mode = Mode::Letter;
            pass(&mut t, |cx| {
                cx.hold("n");
                if !cx.is_led() {
                    cx.move_to(begin);
                }
            });
        }
    }
}
