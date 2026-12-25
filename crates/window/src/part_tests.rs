//! What is open inside a letter: how it opens and closes, and what becomes of it with the line and the font.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::type_complexity)]

use std::sync::Arc;

use glyphcraft_components::placed::At;
use glyphcraft_model::{Component, Font, Glyph, Shape, Transform};

use crate::edit::EditAct;
use crate::part::PartAt;
use crate::stand::Stand;
use crate::testing::{Window, alone, each_layer, font, letters, with_glyphs};
use crate::texts::{Spot, Text};
use crate::{Action, Layout, Shown};

/// A has copies of B and C, and B one of D: `copies` in the layers of the masters that are named.
fn accents(copies: &[(&str, &[&str])], at: &[&str]) -> Arc<Font> {
    let bare = with_glyphs(&font(&["wght"], &[&[100.0], &[900.0]]), &[("A", &[]), ("B", &[]), ("C", &[]), ("D", &[]), ("E", &[])]);
    let mut new = bare.clone();
    new.glyphs.retain(|_| false);
    for glyph in bare.glyphs.iter() {
        let mut glyph = Glyph::clone(glyph);
        if let Some((_, copies)) = copies.iter().find(|(name, _)| *name == glyph.name) {
            glyph.layers.retain(|layer| at.contains(&layer.id.as_str()));
            for layer in &mut glyph.layers {
                layer.shapes.extend(copies.iter().map(|copy| Shape::Component(Component::new(*copy, 10.0, 0.0))));
            }
        }
        new.glyphs.push(glyph);
    }
    Arc::new(new)
}

fn both() -> Arc<Font> {
    accents(&[("A", &["B", "C"]), ("B", &["D"])], &["m0", "m1"])
}

fn copy(host: &str, shape: usize, base: &str) -> PartAt {
    PartAt { host: host.into(), layer: "m0".into(), at: At::Shape(shape), base: base.into() }
}

fn hold(window: &Window, item: usize, letter: &str) -> EditAct {
    EditAct::Hold { spot: Spot { text: window.text(0), item, nth: 0 }, letter: Some(letter.into()) }
}

/// Edit on "EAEA", with the first A held and D open in the B in it.
fn opened(font: &Arc<Font>) -> Window {
    let mut window = Window::new(font);
    window.texts(vec![Text::new(letters("EAEA"), Stand::at_master(font, "m0").unwrap(), 80.0)]);
    window.edit(hold(&window, 1, "A"));
    window.edit(EditAct::OpenPart(copy("A", 0, "B")));
    window.edit(EditAct::OpenPart(copy("B", 0, "D")));
    window
}

/// The letter, and what is open in it.
fn seen(window: &Window) -> (String, String) {
    let steps: Vec<&str> = window.canvas().part().into_iter().flat_map(|part| part.steps()).map(|step| &*step.base).collect();
    (window.canvas().letter().unwrap().to_string(), steps.join(" "))
}

#[test]
fn a_copy_opens_in_its_letter_level_by_level_and_closes_the_same_way() {
    let mut window = opened(&both());
    let shows = |window: &Window| window.desk(false).glyph().to_string();
    assert_eq!((seen(&window), shows(&window)), (("A".into(), "B D".into()), "D".into()));
    for nowhere in [copy("D", 0, "A"), copy("E", 0, "B"), copy("A", 5, "D")] {
        assert!(!window.canvas().can_open(&nowhere, &both(), None) && !window.edit(EditAct::OpenPart(nowhere.clone())), "{nowhere:?}");
    }
    window.edit(EditAct::ClosePart);
    assert_eq!((seen(&window), shows(&window)), (("A".into(), "B".into()), "B".into()));
    assert!(window.canvas().can_open(&copy("A", 1, "C"), &both(), None));
    window.edit(EditAct::OpenPart(copy("A", 1, "C")));
    assert_eq!(seen(&window), ("A".into(), "C".into()), "another copy of the letter takes its place");
    window.edit(EditAct::LeavePart);
    assert_eq!((seen(&window), shows(&window)), (("A".into(), String::new()), "A".into()));
}

/// The side that is linked shows the letter of the line and not what is open inside it.
#[test]
fn the_linked_side_shows_the_letter() {
    let mut window = opened(&both());
    window.layout = Layout { second: Some(Shown::Screen), linked: true, ..alone(Shown::Edit) };
    window.act(&Action::Arranged { second_is_new: true, links: true, refused: Vec::new() });
    assert_eq!((&**window.desk(false).glyph(), &**window.desk(true).glyph()), ("D", "A"));
}

#[test]
fn what_is_open_goes_with_its_letter() {
    let acts: [(&str, fn(&Window) -> EditAct, &str); 7] = [
        ("the same place", |window| hold(window, 1, "A"), "B D"),
        ("the same letter elsewhere", |window| hold(window, 3, "A"), ""),
        ("another letter", |window| hold(window, 0, "E"), ""),
        ("none", |_| EditAct::LetGo, ""),
        ("letters after it", |window| EditAct::Write { text: window.text(0), range: 2..2, items: letters("E") }, "B D"),
        ("the letter is written over", |window| EditAct::Write { text: window.text(0), range: 0..4, items: letters("EE") }, ""),
        ("shaped", |window| EditAct::LaidOut { held: Some(Spot { text: window.text(0), item: 1, nth: 0 }), letter: Some("A".into()) }, "B D"),
    ];
    for (what, act, open) in acts {
        let mut window = opened(&both());
        window.edit(act(&window));
        assert_eq!(seen(&window).1, open, "{what}");
    }
}

/// The line stands at m0. What the font still has there stays open, wherever it is among the shapes now.
#[test]
fn what_is_open_follows_the_font() {
    let all = ["m0", "m1"];
    let changes: [(&str, Arc<Font>, &[(&str, &str)], (&str, &str)); 6] = [
        ("another order", accents(&[("A", &["C", "B"]), ("B", &["D"])], &all), &[], ("A", "B D")),
        ("the inner copy is gone", accents(&[("A", &["B"]), ("B", &[])], &all), &[], ("A", "B")),
        ("the outer copy is gone", accents(&[("A", &["C"]), ("B", &["D"])], &all), &[], ("A", "")),
        ("two that could be it", accents(&[("A", &["C", "B", "B"]), ("B", &["D"])], &all), &[], ("A", "")),
        ("no drawing at the master", accents(&[("A", &["B"]), ("B", &["D"])], &["m1"]), &[], ("A", "B D")),
        ("other names", accents(&[("A", &["C", "B"]), ("C", &["E"])], &all), &[("B", "C"), ("C", "B"), ("D", "E"), ("E", "D")], ("A", "C E")),
    ];
    for (what, after, renames, now) in changes {
        let mut window = opened(&both());
        let before = Arc::clone(&window.font);
        window.tell(&before, &after, renames, true);
        assert_eq!(seen(&window), ("A".into(), "B D".into()), "{what}: on its way");
        window.tell(&before, &after, renames, false);
        let (letter, open) = seen(&window);
        assert_eq!((letter.as_str(), open.as_str()), now, "{what}");
    }
}

/// [`both`] with the copies in the layers of `master` scaled to nothing.
fn shrunk(master: &str) -> Arc<Font> {
    Arc::new(each_layer(&both(), |layer| {
        for shape in layer.shapes.iter_mut().filter(|_| layer.master == master) {
            if let Shape::Component(component) = shape {
                component.transform = Transform::Matrix([0.0, 0.0, 0.0, 0.0, 10.0, 0.0]);
            }
        }
    }))
}

/// A copy that shows nothing of its original opens alone. Which of the two it is, is asked as it opens and at another weight, and not
/// while the copy changes at this one.
#[test]
fn a_copy_stays_open_as_it_opened_until_the_weight_is_another_one() {
    let open = |font: &Arc<Font>| {
        let mut window = Window::new(font);
        window.texts(vec![Text::new(letters("A"), Stand::at_master(font, "m0").unwrap(), 80.0)]);
        window.edit(hold(&window, 0, "A"));
        window.edit(EditAct::OpenPart(copy("A", 0, "B")));
        window
    };
    let alone = |window: &Window| window.canvas().part().map(|part| part.is_alone());
    for (opens_in, shrinks, then) in [(both(), shrunk("m0"), false), (shrunk("m0"), both(), true)] {
        let mut window = open(&opens_in);
        assert_eq!(alone(&window), Some(then));
        window.tell(&opens_in, &shrinks, &[], false);
        assert_eq!((alone(&window), window.canvas().part().unwrap().asked()), (Some(then), "m0"), "it changed at the same weight");
    }
    let half = shrunk("m0");
    let mut window = open(&half);
    let (text, to) = (window.text(0), Stand::at_master(&half, "m1").unwrap());
    let row = window.row(text, 0);
    window.edit(EditAct::Move { text, row, to, visit: None });
    assert_eq!((alone(&window), window.canvas().part().unwrap().asked()), (Some(false), "m1"), "at another weight");
}
