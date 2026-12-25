//! The row over the axes while the masters of the held letter don't match, as a person uses it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::{Glyph, Node, NodeKind, Path, Shape};
use serde_json::json;

use super::*;
use crate::places::shared::part_names::{Outline, Sort};
use crate::places::testing::{found, go, masters, press, started, steps};
use crate::testing::TestApp;

/// Changes o, the letter in hand, as one step.
fn change(t: &mut TestApp, change: impl Fn(&mut Glyph)) {
    t.app
        .session
        .edit("a change", |font| {
            change(&mut *font.glyph_mut("o")?);
            Ok(())
        })
        .unwrap();
    t.frames(4);
}

/// o in Edit, with a box and a triangle in both masters.
fn window() -> TestApp {
    let mut t = started();
    let corner = |x: f64, y: f64| Node::new(x, y, NodeKind::Line);
    change(&mut t, |o| {
        for layer in &mut o.layers {
            layer.shapes.push(Shape::Path(Path::new(true, vec![corner(600.0, 0.0), corner(700.0, 0.0), corner(650.0, 90.0)])));
        }
    });
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    t.frames(4);
    t
}

/// Whether a control is called something with `text` in it.
fn says(t: &mut TestApp, text: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["label"].as_str().is_some_and(|label| label.contains(text)))
}

const ORDER: &str = "Medium is unavailable. The shapes (paths) have another order in Bold";

#[test]
fn the_row_comes_with_a_fault_and_goes_with_its_repair() {
    let mut t = window();
    assert!(found(&mut t, "Medium is unavailable").is_none(), "the masters match");
    change(&mut t, |o| o.layers[1].shapes.swap(0, 1));
    assert!(found(&mut t, ORDER).is_some());
    let before = steps(&t);
    press(&mut t, "Fix Order");
    assert_eq!((found(&mut t, "Medium is unavailable").is_none(), steps(&t)), (true, before + 1), "one step");
    for (command, shows) in [("edit.undo", true), ("edit.redo", false)] {
        t.ok("ui.menu.invoke", json!({"command": command}));
        t.frames(4);
        assert_eq!(found(&mut t, ORDER).is_some(), shows, "{command}");
    }
    // Another letter has its own.
    change(&mut t, |o| o.layers[1].shapes.swap(0, 1));
    assert!(found(&mut t, ORDER).is_some());
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.frames(4);
    assert!(found(&mut t, "Medium is unavailable").is_none());
}

#[test]
fn a_master_without_a_drawing_is_filled_from_another() {
    let mut t = window();
    change(&mut t, |o| o.layers[1].shapes.clear());
    assert!(says(&mut t, "Nothing is drawn in Bold yet"));
    press(&mut t, "Copy from Regular");
    assert!(!says(&mut t, "Nothing is drawn in Bold yet"));
    let o = t.app.session.font().unwrap().glyph("o").unwrap().clone();
    assert_eq!(o.layers[0].shapes, o.layers[1].shapes);
}

#[test]
fn the_row_waits_for_the_end_of_a_drag() {
    let mut t = window();
    let bold = masters(&t.app.session)[1].clone();
    t.app.session.begin("a drag").unwrap();
    t.app.session.preview("path.addRectangle", &json!({"glyph": "o", "layer": bold, "x": 0, "y": 0, "width": 20, "height": 20})).unwrap();
    t.frames(4);
    assert!(found(&mut t, "Medium is unavailable").is_none(), "while it lasts");
    t.app.session.commit().unwrap();
    t.frames(4);
    assert!(found(&mut t, "Medium is unavailable. Bold has 3 shapes (paths), Regular 2").is_some());
}

/// Each cause in the designer's words: named against the rest, and with both masters where nobody can say which one to change.
#[test]
fn a_cause_names_what_one_sees_first() {
    let (words, names) = (MissingWords::default(), PartWords::default());
    let part = |name: &str, sort, sign: Option<&str>| Part { name: name.into(), sort, sign: sign.map(str::to_string) };
    let accent = part("acutecomb", Sort::Accent, Some("\u{b4}"));
    let base = Cause {
        kind: Kind::Empty,
        layer: "b".into(),
        master: "b".into(),
        title: "Bold".into(),
        other: "Regular".into(),
        against: Against::Rest,
        path: 2,
        outline: Outline::Hole,
        begin: None,
        count: 3,
        others: 2,
        made: false,
        parts: vec![part("A", Sort::Letter, Some("A")), accent.clone()],
        lacks: None,
        extra: None,
        repair: vec![json!({})],
    };
    let of = |kind: Kind| Cause { kind, ..base.clone() };
    let table = [
        (of(Kind::Empty), "Nothing is drawn in Bold yet", "Nothing is drawn in Bold yet", Some("Copy from Regular")),
        (
            of(Kind::Kinds),
            "Bold is one drawing, the other masters are built from A and \u{b4} (acutecomb)",
            "Bold is one drawing, Regular is built from A and \u{b4} (acutecomb)",
            Some("Decompose in All Masters"),
        ),
        (
            Cause { lacks: Some(accent.clone()), ..of(Kind::Components) },
            "The accent \u{b4} (acutecomb) is missing in Bold",
            "The accent \u{b4} (acutecomb) is missing in Bold",
            Some("Add Accent to Bold"),
        ),
        (
            Cause { extra: Some(accent), repair: Vec::new(), ..of(Kind::Components) },
            "The accent \u{b4} (acutecomb) is in Bold only",
            "The accent \u{b4} (acutecomb) is in Bold only",
            None,
        ),
        (of(Kind::Paths), "Bold has 3 shapes (paths), the other masters 2", "Bold has 3 shapes (paths), Regular 2", None),
        (
            of(Kind::Order),
            "The shapes (paths) have another order in Bold",
            "The shapes (paths) have another order in Bold than in Regular",
            Some("Fix Order"),
        ),
        (
            of(Kind::Nodes),
            "The hole (path 2) has 3 nodes in Bold, 2 in the other masters",
            "The hole (path 2) has 3 nodes in Bold, 2 in Regular",
            None,
        ),
        (
            of(Kind::Direction),
            "The hole (path 2) runs the other way round in Bold",
            "The hole (path 2) runs the other way round in Bold than in Regular",
            Some("Fix Direction"),
        ),
        (
            of(Kind::Start),
            "The hole (path 2) begins at another node in Bold",
            "The hole (path 2) begins at another node in Bold than in Regular",
            Some("Fix Start Node"),
        ),
    ];
    for (cause, rest, either, button) in table {
        assert_eq!(words.cause(&names, &cause, Signs::Written), rest);
        assert_eq!(words.repair(&names, &cause).as_deref(), button, "{rest}");
        assert_eq!(words.cause(&names, &Cause { against: Against::Either, ..cause }, Signs::Written), either);
    }
}
