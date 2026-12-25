//! The font at any place on its axes.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use glyphcraft_engine::Session;
use glyphcraft_engine::interp_cache::SessionInterpExt as _;
use glyphcraft_model::Font;
use glyphcraft_model::PerAxis;
use serde_json::json;

use super::*;
use crate::places::shared::stand::Stand;
use crate::places::testing::{font_at, n_at};

/// The store over a font, as the window has it.
struct Desk {
    session: Session,
    doc: Rc<Doc>,
    store: Rc<Store>,
    rows: Rows,
    /// How often the masters were asked how they blend: once for each row that was made.
    made: Cell<usize>,
}

impl Desk {
    fn new(mut session: Session) -> Desk {
        let doc = Doc::read(&mut session, None).unwrap();
        Desk { session, doc, store: Rc::default(), rows: Rows::default(), made: Cell::new(0) }
    }

    fn at(&mut self, values: &[f64], master: Option<&str>) -> View {
        let session = RefCell::new(&mut self.session);
        let space = || {
            self.made.set(self.made.get() + 1);
            session.borrow_mut().designspace().ok()
        };
        self.rows.view(&self.doc, &self.store, &Stand::new(values.to_vec(), master.map(str::to_string)), space)
    }

    /// The left side and the width of n there.
    fn n(&mut self, view: &View) -> (f64, f64) {
        view.get("n");
        self.store.fulfil(&mut self.session);
        let n = view.get("n");
        (n.left(), n.width)
    }
}

fn place(view: &View) -> (Vec<f64>, Option<String>) {
    let weight = view.weight().unwrap();
    (weight.location.clone(), weight.drawn.clone())
}

/// Whatever axes a font has, a place is in the row that is given for it, drawn by its master or made of its neighbors.
#[test]
fn every_place_has_a_weight_in_its_row() {
    let whole = |i: usize| (Some(format!("m{i}")), n_at(i));
    let half = |a: usize, b: usize| {
        let (a, b) = (n_at(a), n_at(b));
        (None, (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1)))
    };
    type Case<'a> = (&'a [f64], (Option<String>, (f64, f64)));
    type Of<'a> = (&'a [&'a str], &'a [&'a [f64]], Vec<Case<'a>>);
    let fonts: Vec<Of<'_>> = vec![
        (&["wght"], &[&[400.0], &[700.0]], vec![(&[400.0], whole(0)), (&[700.0], whole(1)), (&[550.0], half(0, 1))]),
        // No drawing at the corner 700, 72.
        (
            &["wght", "opsz"],
            &[&[400.0, 18.0], &[700.0, 18.0], &[400.0, 72.0]],
            vec![(&[700.0, 18.0], whole(1)), (&[400.0, 72.0], whole(2)), (&[400.0, 45.0], half(0, 2)), (&[700.0, 72.0], (None, (16.0, 560.0)))],
        ),
        (
            &["opsz", "SOFT"],
            &[&[6.0, 0.0], &[72.0, 0.0], &[6.0, 100.0]],
            vec![(&[6.0, 100.0], whole(2)), (&[6.0, 50.0], half(0, 2)), (&[39.0, 0.0], half(0, 1))],
        ),
        (
            &["wght", "wdth", "opsz", "GRAD"],
            &[&[400.0, 100.0, 18.0, 0.0], &[700.0, 100.0, 18.0, 0.0], &[400.0, 100.0, 18.0, 150.0]],
            vec![(&[400.0, 100.0, 18.0, 150.0], whole(2)), (&[400.0, 100.0, 18.0, 75.0], half(0, 2))],
        ),
    ];
    for (axes, masters, cases) in fonts {
        let mut desk = Desk::new(font_at(axes, masters));
        for (values, (drawn, n)) in cases {
            let view = desk.at(values, None);
            assert_eq!(place(&view), (values.to_vec(), drawn), "{axes:?}");
            assert_eq!(desk.n(&view), n, "{axes:?} at {values:?}");
        }
    }
    let mut desk = Desk::new(font_at(&[], &[&[], &[]]));
    for (asked, there) in [(Some("m1"), 1), (Some("m0"), 0), (Some("gone"), 0), (None, 0)] {
        let view = desk.at(&[], asked);
        assert_eq!((place(&view), desk.n(&view)), ((Vec::new(), Some(format!("m{there}"))), n_at(there)), "{asked:?}");
    }
}

/// The row of weights shows 40 at most, and one can stand at any of the others.
#[test]
fn a_master_past_the_end_of_the_row_is_in_it_while_one_stands_there() {
    let far: Vec<[f64; 1]> = (0..45).map(|i| [100.0 + 10.0 * f64::from(i)]).collect();
    let places: Vec<&[f64]> = far.iter().map(|at| at.as_slice()).collect();
    let none: Vec<&[f64]> = vec![&[]; 45];
    for (axes, places) in [(["wght"].as_slice(), &places), ([].as_slice(), &none)] {
        let mut desk = Desk::new(font_at(axes, places));
        assert!(desk.doc.weights.iter().all(|weight| weight.drawn.as_deref() != Some("m44")));
        let view = desk.at(places[44], Some("m44"));
        assert_eq!(place(&view), (places[44].to_vec(), Some("m44".into())));
        assert_eq!(desk.n(&view), n_at(44));
    }
}

#[test]
fn two_masters_at_one_spot_keep_their_own_drawings_and_nothing_is_written_between() {
    let mut desk = Desk::new(font_at(&["wght"], &[&[400.0], &[700.0], &[700.0]]));
    for (asked, there) in [(None, 1), (Some("m2"), 2), (Some("m1"), 1), (Some("m2"), 2)] {
        let view = desk.at(&[700.0], asked);
        assert_eq!((place(&view), desk.n(&view)), ((vec![700.0], Some(format!("m{there}"))), n_at(there)), "{asked:?}");
    }
    // Such masters do not blend. The place is there all the same, and no master gets what is changed at it.
    let view = desk.at(&[550.0], None);
    assert_eq!(place(&view), (vec![550.0], None));
    assert_eq!(view.weight().unwrap().sources().count(), 0);
}

#[test]
fn places_that_differ_in_weight_alone_share_a_row_that_outlasts_a_change_of_the_letters() {
    let mut desk = Desk::new(font_at(&["wght", "opsz"], &[&[400.0, 18.0], &[700.0, 18.0], &[400.0, 72.0], &[700.0, 72.0]]));
    let (light, bold) = (desk.at(&[400.0, 72.0], None), desk.at(&[700.0, 72.0], None));
    assert!(Rc::ptr_eq(&light.doc, &bold.doc) && light.key() != bold.key());
    let between = desk.at(&[500.0, 72.0], None);
    assert_eq!(desk.made.get(), 2);
    // Many other places, as a drag leaves them, while this one goes on showing.
    for i in 0..300 {
        desk.at(&[401.0 + f64::from(i) / 4.0, 72.0], None);
        assert!(Rc::ptr_eq(&desk.at(&[500.0, 72.0], None).doc, &between.doc), "{i}");
    }
    let kept = |desk: &Desk| (desk.rows.kept.borrow().docs.len(), desk.rows.kept.borrow().rows.len());
    assert_eq!(kept(&desk), (MOST, MOST));
    let made = desk.made.get();
    desk.session.execute("spacing.setWidth", &json!({"glyphs": ["n"], "layer": "m3", "value": 900})).unwrap();
    desk.doc = Doc::read(&mut desk.session, Some(&Rc::clone(&desk.doc))).unwrap();
    let now = desk.at(&[500.0, 72.0], None);
    assert!(Rc::ptr_eq(&now.doc.weights, &between.doc.weights) && !Rc::ptr_eq(&now.doc, &between.doc));
    assert_eq!((desk.made.get(), kept(&desk).0), (made, 2), "no document from before is held on to");
    assert!(desk.n(&now).1 > 600.0, "it reads the letters as they are now");
    // Another place of a master makes another row.
    desk.session
        .edit("a master moves", |font| {
            std::sync::Arc::make_mut(&mut font.masters)[3].location = PerAxis::as_read(vec![800.0, 72.0]);
            Ok(())
        })
        .unwrap();
    desk.doc = Doc::read(&mut desk.session, Some(&Rc::clone(&desk.doc))).unwrap();
    let moved = desk.at(&[500.0, 72.0], None);
    assert!(!Rc::ptr_eq(&moved.doc.weights, &now.doc.weights));
    assert_ne!(moved.weight().unwrap().blend, now.weight().unwrap().blend);
}

/// Places that no name of an axis tells apart, or whose masters say nothing of what is between them, are places all the same.
#[test]
fn a_place_is_never_answered_with_another_one() {
    let twice: (&[&str], &[&[f64]]) =
        (&["wght", "GRAD", "GRAD"], &[&[400.0, 0.0, 0.0], &[700.0, 0.0, 0.0], &[400.0, 100.0, 0.0], &[400.0, 0.0, 100.0]]);
    let mut desk = Desk::new(font_at(twice.0, twice.1));
    for (i, at) in twice.1.iter().enumerate() {
        let view = desk.at(at, None);
        assert_eq!((place(&view), desk.n(&view)), ((at.to_vec(), Some(format!("m{i}"))), n_at(i)));
    }
    for at in [[400.0, 40.0, 0.0], [550.0, 100.0, 0.0], [700.0, 0.0, 100.0]] {
        assert_eq!(place(&desk.at(&at, None)), (at.to_vec(), None));
    }
}

/// The place on the second axis called wght is no weight of the row, though it lies between two of them: what is there in
/// passing is the place that was asked for, and a master is none.
#[test]
fn an_axis_with_the_tag_of_the_row_leads_no_weight_into_it() {
    let mut desk = Desk::new(font_at(&["wght", "wght"], &[&[400.0, 0.0], &[700.0, 0.0], &[400.0, 500.0], &[700.0, 500.0]]));
    for (at, master) in [([450.0, 500.0], None), ([400.0, 500.0], Some("m2"))] {
        let view = desk.at(&at, None);
        assert_eq!(view.weight().map(|w| (w.location.clone(), w.drawn.as_deref())), Some((at.to_vec(), master)));
        assert!(view.doc.weights.iter().all(|weight| weight.location[0] != 500.0));
        assert_eq!(view.doc.passing, master.is_none().then_some(view.weight), "{at:?}");
    }
}

/// Only a place between two others that has no name of its own is there in passing: the strip leaves it out of its stops.
#[test]
fn a_place_with_a_drawing_or_past_the_ends_is_a_stop_of_the_row() {
    let far: Vec<[f64; 1]> = (0..45).map(|i| [100.0 + 10.0 * f64::from(i)]).collect();
    let places: Vec<&[f64]> = far.iter().map(|at| at.as_slice()).collect();
    let mut desk = Desk::new(font_at(&["wght"], &places));
    assert_eq!(desk.at(&[540.0], None).doc.passing, None);
    let view = desk.at(&[105.0], None);
    assert_eq!(view.doc.passing, Some(view.weight));
    // At 72 there are Light and Medium, and 700 lies past both.
    let mut desk = Desk::new(font_at(&["wght", "opsz"], &[&[400.0, 18.0], &[700.0, 18.0], &[400.0, 72.0], &[500.0, 72.0]]));
    let view = desk.at(&[700.0, 72.0], None);
    assert_eq!((place(&view), view.doc.passing), ((vec![700.0, 72.0], None), None));
}

#[test]
fn the_rows_of_another_font_go() {
    let mut desk = Desk::new(font_at(&["wght"], &[&[400.0], &[700.0]]));
    desk.at(&[500.0], None);
    let other = Desk::new(font_at(&["wght"], &[&[400.0], &[700.0]]));
    let font = Font::clone(&other.doc.font);
    desk.session.add_document(font, None).unwrap();
    desk.doc = Doc::read(&mut desk.session, None).unwrap();
    desk.rows.go_on(&desk.doc);
    let kept = desk.rows.kept.borrow();
    assert!(kept.docs.is_empty() && kept.rows.is_empty());
}
