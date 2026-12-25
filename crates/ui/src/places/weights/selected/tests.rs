//! What is marked, what one acts on and what opens are the same drawing, whatever was selected and whatever happened since.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::PerAxis;
use serde_json::json;

use super::super::columns::Source;
use super::super::lists::{Pick, Tab};
use super::super::pick::tests::{View as Screen, pass, put};
use super::*;
use crate::places::frame::arrange::Beside;
use crate::places::testing::{chord, go, optical};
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
                own.info.attrs.coordinates = PerAxis::as_read(vec![Some(at)]);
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

/// The view of a letter with every weight, once it knows what is wrong with n.
fn letter_view(t: &mut TestApp) -> Screen {
    let view = put(t, Weights { mode: Mode::Letter, show: Show::Every, ..Weights::default() });
    for _ in 0..100 {
        if !pass(t, |cx| view.borrow_mut().faults.work(cx)) {
            return view;
        }
    }
    panic!("the faults are not found");
}

/// The held column, after everything that asks for it agreed: its place, its layer, and whether it was chosen.
fn held(view: &Screen, t: &mut TestApp, note: &str) -> (Vec<f64>, Option<String>, bool) {
    pass(t, |cx| {
        let view = view.borrow();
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
        let view = letter_view(&mut t);
        let list = pass(&mut t, |cx| view.borrow().columns(cx));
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
            pass(&mut t, |cx| view.borrow_mut().select_column(column, cx));
            assert_eq!(held(&view, &mut t, &note), (there.clone(), layer.clone(), true), "{note}");
            if let Source::Only(id) = &column.source {
                let own = t.app.session.font().unwrap().glyph("n").unwrap().layers.iter().find(|layer| layer.id == *id).unwrap().clone();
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
            view.borrow_mut().mode = Mode::Masters;
            pass(&mut t, |cx| {
                let view = view.borrow();
                assert_eq!((view.row_at(cx), view.selected_drawing(cx)), (cx.view.weight, (None, None)), "{note}");
            });
            view.borrow_mut().mode = Mode::Letter;
            pass(&mut t, |cx| {
                cx.hold("n");
                if !cx.is_led() {
                    cx.move_to(begin);
                }
            });
        }
    }
}

/// A drawing beside the row is no column by itself. Chosen, it is one, is marked and opens; Display Regular has no fault here.
#[test]
fn a_drawing_beside_the_row_shows_while_it_is_selected() {
    let mut t = window(true);
    let view = letter_view(&mut t);
    let shows = |view: &Screen, t: &mut TestApp| pass(t, |cx| view.borrow().columns(cx).iter().any(|column| column.layer() == Some("m05")));
    assert!(!shows(&view, &mut t));
    pass(&mut t, |cx| view.borrow_mut().select_master("m05", cx));
    assert!(shows(&view, &mut t));
    assert_eq!(held(&view, &mut t, "Display Regular"), (vec![100.0, 72.0], Some("m05".into()), true));
    assert_eq!(pass(&mut t, |cx| cx.stand()).values(), [100.0, 18.0], "no line moved");
}

/// The window with a style at Light and one at Bold as well, and a screen with the lists.
fn lists_window(linked: bool) -> (TestApp, Screen) {
    let mut t = window(linked);
    let styles = |font: &mut glyphcraft_model::Font| {
        let one = font.instances.first().unwrap().clone();
        for (name, wght) in [("Light", 100.0), ("Bold", 900.0)] {
            let style = glyphcraft_model::Instance { name: name.into(), location: PerAxis::as_read(vec![wght, 18.0]), ..one.clone() };
            std::sync::Arc::make_mut(&mut font.instances).push(style);
        }
        Ok(())
    };
    t.app.session.edit("styles", styles).unwrap();
    t.frames(2);
    let view = put(&mut t, Weights { mode: Mode::Masters, ..Weights::default() });
    (t, view)
}

fn style(t: &TestApp, at: &[f64]) -> usize {
    let font = t.app.session.font().unwrap();
    font.instances.iter().position(|style| *style.location.in_order(&font.axes) == *at).unwrap()
}

fn pick(view: &Screen, t: &mut TestApp, pick: &Pick) {
    pass(t, |cx| {
        let mut view = view.borrow_mut();
        let listing = view.read_lists(cx);
        view.pick_row(pick, cx, &listing);
    });
}

/// Selects the master in the lists and moves nothing where the screen is linked, as a picture in Compatibility does.
fn mark(view: &Screen, t: &mut TestApp, id: &str) {
    pass(t, |cx| view.borrow_mut().select_master(id, cx));
}

/// Where the marked row of the front list lies, and the place that Open and Properties take from the lists.
fn marked(view: &Screen, t: &mut TestApp) -> (Option<Vec<f64>>, Option<Vec<f64>>) {
    pass(t, |cx| {
        let mut view = view.borrow_mut();
        let listing = view.read_lists(cx);
        let row = view.marked(cx, &listing).and_then(|row| Some(listing.of(&row)?.weight.location.clone()));
        (row, view.as_seen(cx).place.map(|at| at.values().to_vec()))
    })
}

fn stands(t: &mut TestApp) -> Vec<f64> {
    pass(t, |cx| cx.stand()).values().to_vec()
}

fn lead(t: &mut TestApp, to: &[f64]) {
    pass(t, |cx| cx.move_to(Stand::new(to.to_vec(), None)));
    assert_eq!(stands(t), to);
}

/// The row that is marked in the lists is the one that opens and that the commands act on, and each list has its own.
#[test]
fn what_is_marked_in_the_lists_is_what_opens() {
    let (mut t, view) = lists_window(false);
    let (light, bold) = (style(&t, &[100.0, 18.0]), style(&t, &[900.0, 18.0]));
    let both = |view: &Screen, t: &mut TestApp| {
        pass(t, |cx| {
            let mut view = view.borrow_mut();
            let listing = view.read_lists(cx);
            let front = view.lists.tab;
            let rows = [Tab::Masters, Tab::Styles].map(|tab| {
                view.lists.tab = tab;
                view.marked(cx, &listing).unwrap()
            });
            view.lists.tab = front;
            rows
        })
    };
    let rows = |id: &str, style: usize| [Pick::Master(id.into()), Pick::Style(style)];
    pick(&view, &mut t, &Pick::Master("m01".into()));
    assert_eq!(both(&view, &mut t), rows("m01", light));
    // A pick in one list takes the other one along, whatever was picked there before.
    pick(&view, &mut t, &Pick::Style(bold));
    assert_eq!(both(&view, &mut t), rows("m02", bold));
    pick(&view, &mut t, &Pick::Master("m01".into()));
    assert_eq!(both(&view, &mut t), rows("m01", light));
}

/// A picked row counts until one goes elsewhere. Back where one was, it is the row that lies there, not the one that was picked
/// before.
#[test]
fn a_pick_is_over_once_one_goes_elsewhere() {
    let (light, bold, between) = ([100.0, 18.0], [900.0, 18.0], [500.0, 18.0]);
    for linked in [true, false] {
        let (mut t, view) = lists_window(linked);
        // `true` selects the row as a picture in Compatibility does: beside an Edit that is linked nobody moves.
        let rows = [
            (Pick::Master("m01".into()), false),
            (Pick::Master("m06".into()), false),
            (Pick::Master("m06".into()), true),
            (Pick::Master("m05".into()), true),
            (Pick::Style(style(&t, &light)), false),
            (Pick::Style(style(&t, &between)), false),
        ];
        for (row, only) in rows {
            for away in [bold, between] {
                let note = format!("linked: {linked}, {row:?}, only selected: {only}, away at {away:?}");
                lead(&mut t, &light);
                let own = pass(&mut t, |cx| view.borrow_mut().read_lists(cx).of(&row).unwrap().weight.location.clone());
                match &row {
                    Pick::Master(id) if only => mark(&view, &mut t, id),
                    _ => pick(&view, &mut t, &row),
                }
                assert_eq!(marked(&view, &mut t), (Some(own.clone()), Some(own.clone())), "{note}");
                let from = stands(&mut t);
                assert_eq!(from, if only && linked { light.to_vec() } else { own }, "{note}");
                if from == away {
                    continue;
                }
                lead(&mut t, &away);
                assert_eq!(marked(&view, &mut t).1, None, "{note}");
                lead(&mut t, &from);
                assert_eq!(marked(&view, &mut t), (Some(from), None), "{note}, back");
            }
        }

        // One that is taken out is no pick when Undo brings it back.
        let display = |view: &Screen, t: &mut TestApp| {
            lead(t, &light);
            mark(view, t, "m06");
            assert_eq!(marked(view, t), (Some(vec![900.0, 72.0]), Some(vec![900.0, 72.0])), "linked: {linked}");
        };
        display(&view, &mut t);
        t.ok("engine.execute", json!({"command": "font.master.remove", "params": {"masters": [{"id": "m06"}]}}));
        t.frames(2);
        // Nobody was moved: a screen that is not linked stands where the master was drawn, and between the others.
        assert_eq!(marked(&view, &mut t), (linked.then(|| light.to_vec()), None), "linked: {linked}, without it");
        t.ok("engine.execute", json!({"command": "edit.undo"}));
        t.frames(2);
        assert!(t.app.session.font().unwrap().master("m06").is_ok());
        let there = stands(&mut t);
        assert_eq!(marked(&view, &mut t).0, Some(there.clone()), "linked: {linked}, there again");
        assert!(marked(&view, &mut t).1.is_none_or(|opens| opens == there), "linked: {linked}, there again");

        // Nor is it one in another font that has the same masters.
        display(&view, &mut t);
        t.app.session.add_document(optical().font().unwrap().clone(), None).unwrap();
        t.frames(3);
        lead(&mut t, &light);
        assert_eq!(marked(&view, &mut t), (Some(light.to_vec()), None), "linked: {linked}, another font");
    }
}

/// Dragging the size of the only master at the end of an axis takes a line beyond it along. The master stays selected, so that
/// the drag goes on with it.
#[test]
fn a_master_stays_selected_while_its_own_change_moves_the_line() {
    let (mut t, view) = lists_window(true);
    t.ok("engine.execute", json!({"command": "font.master.remove", "params": {"masters": [{"id": "m05"}]}}));
    t.frames(2);
    lead(&mut t, &[100.0, 60.0]);
    mark(&view, &mut t, "m06");
    let size =
        |v: f64| craft::ui::runtime::commands::CommandRef::with_params("font.master.set", json!({"masters": [{"id": "m06"}], "axes": {"opsz": v}}));
    pass(&mut t, |cx| cx.begin("Optical size"));
    t.frame();
    for v in [66.0, 50.0, 30.0, 64.0, 40.0] {
        pass(&mut t, |cx| cx.preview(size(v)));
        t.frame();
        assert_eq!(marked(&view, &mut t), (Some(vec![900.0, v]), Some(vec![900.0, v])), "at {v}");
    }
    assert_eq!(stands(&mut t), [100.0, 40.0], "the line goes along");
    pass(&mut t, |cx| cx.commit());
    t.frames(2);
    assert_eq!(marked(&view, &mut t), (Some(vec![900.0, 40.0]), Some(vec![900.0, 40.0])), "once it is let go");
    lead(&mut t, &[100.0, 18.0]);
    assert_eq!(marked(&view, &mut t), (Some(vec![100.0, 18.0]), None));
}

/// A key that chooses the master where one stands already unmarks another one that was only selected, whichever side has the
/// keys.
#[test]
fn choosing_the_master_of_the_line_shows_that_one() {
    for second in [false, true] {
        let mut t = window(true);
        go(&mut t, json!({"place": "weights", "view": "masters"}));
        t.app.places.as_mut().unwrap().beside(Some(("edit", Beside::Right)));
        t.app.places.as_mut().unwrap().link(true);
        go(&mut t, json!({"place": "edit", "second": true, "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
        go(&mut t, json!({"place": "weights", "view": "masters", "master": "m06"}));
        t.frames(4);
        let sizes = |t: &mut TestApp| {
            let all = t.ok("ui.elements", json!({"role": "spinButton", "limit": 2000}));
            let fields = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Optical size");
            fields.map(|e| e["value"].as_str().unwrap_or_default().to_string()).collect::<Vec<_>>()
        };
        assert!(sizes(&mut t).contains(&"72".to_string()), "second: {second}");
        t.app.places.as_mut().unwrap().on_second = second;
        chord(&mut t, "1");
        t.frames(4);
        let sizes = sizes(&mut t);
        assert!(!sizes.is_empty() && !sizes.contains(&"72".to_string()), "second: {second}, {sizes:?}");
        assert_eq!(t.app.places.as_ref().unwrap().stand_of(true).unwrap().values(), [100.0, 18.0]);
    }
}

/// Beside an Edit it is linked to, a master that was only selected shows its own numbers in Properties, and a number typed
/// there is written to it and not to the master of the line.
#[test]
fn properties_shows_the_master_that_is_selected() {
    let mut t = window(true);
    // Masters stands at the left, where its Properties shows.
    go(&mut t, json!({"place": "weights", "view": "masters"}));
    t.app.places.as_mut().unwrap().beside(Some(("edit", Beside::Right)));
    t.app.places.as_mut().unwrap().link(true);
    go(&mut t, json!({"place": "edit", "second": true, "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
    let at = |t: &TestApp, id: &str| {
        let font = t.app.session.font().unwrap();
        font.master(id).unwrap().location.in_order(&font.axes).into_owned()
    };
    go(&mut t, json!({"place": "weights", "view": "masters", "master": "m06"}));
    t.frames(4);
    let places = t.app.places.as_ref().unwrap();
    assert_eq!(
        (places.first.place, places.edits(true), places.stand_of(true).unwrap().values()),
        ("weights", true, &[100.0, 18.0][..]),
        "no line moved"
    );
    let all = t.ok("ui.elements", json!({"role": "spinButton", "limit": 2000}));
    let fields = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Optical size");
    let field = fields.clone().find(|e| e["value"] == "72").unwrap_or_else(|| panic!("no field at 72 in {all}"))["id"].as_str().unwrap().to_string();
    crate::places::testing::type_into(&mut t, &field, "60");
    assert_eq!((at(&t, "m06"), at(&t, "m01")), (vec![900.0, 60.0], vec![100.0, 18.0]));
}
