//! The row over the axes while the masters of the held letter don't match, as a person uses it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::{Glyph, Node, NodeKind, Path, Shape};
use serde_json::json;

use super::*;
use crate::places::shared::part_names::{Outline, Sort};
use crate::places::testing::{found, go, masters, press, rect, show, started, steps};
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

/// Whether a control is called something with `text` in it, or a line of text has it: those have their words as their value.
fn says(t: &mut TestApp, text: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let has = |e: &serde_json::Value, key: &str| e[key].as_str().is_some_and(|words| words.contains(text));
    all["elements"].as_array().unwrap().iter().any(|e| has(e, "label") || (e["role"] == "label" && has(e, "value")))
}

const ORDER: &str = "Medium is unavailable. The shapes (paths) have another order in Bold";

/// A fault that stays until one closes it stands above the row, whose button may be needed meanwhile.
#[test]
fn what_the_window_says_stands_above_the_row() {
    let mut t = window();
    change(&mut t, |o| o.layers[1].shapes.swap(0, 1));
    t.app.sent.push(crate::app::Msg::run("file.saveAs", json!({"path": "/nowhere/at/all.glyphs"})));
    t.frames(4);
    let (cross, row) = (rect(&mut t, "Close this message"), rect(&mut t, ORDER));
    assert!(cross.bottom() <= row.top(), "{cross} over {row}");
}

/// The numbers under the letter and Add Line can be pressed while the row lies over the lower part of the paper.
#[test]
fn what_stands_under_the_line_moves_over_the_row() {
    let mut t = window();
    show(&mut t, "view.showInfo");
    change(&mut t, |o| o.layers[1].shapes.swap(0, 1));
    let row = rect(&mut t, ORDER);
    for name in ["Width 490", "Add Line"] {
        let place = rect(&mut t, name);
        assert!(place.bottom() <= row.top(), "{name}: {place} over {row}");
    }
}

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
    assert_eq!(o.layers[0].width, o.layers[1].width, "nothing was drawn, so the width comes along");
}

/// The weights between can be calculated, but the path turns inside out on the way.
#[test]
fn a_path_that_runs_the_other_way_distorts_the_styles_between() {
    let mut t = window();
    change(&mut t, |o| {
        if let Shape::Path(path) = &mut o.layers[1].shapes[0] {
            path.reverse();
        }
    });
    assert!(says(&mut t, "Medium is distorted. A shape (path 1) runs the other way round in Bold"));
    press(&mut t, "Fix Direction");
    assert!(!says(&mut t, "is distorted"));
}

/// A line where the other master has a curve is made a curve, and then the two match.
#[test]
fn a_line_against_a_curve_is_named_and_converted() {
    let mut t = window();
    let node = |x: f64, y: f64, kind| Node::new(x, y, kind);
    let bend = [node(700.0, 60.0, NodeKind::OffCurve), node(690.0, 90.0, NodeKind::OffCurve), node(650.0, 90.0, NodeKind::Curve)];
    // One side of the box is round in both masters, a side of the triangle in Regular alone.
    change(&mut t, |o| {
        for (i, layer) in o.layers.iter_mut().enumerate() {
            let arch = [node(460.0, 200.0, NodeKind::OffCurve), node(300.0, 500.0, NodeKind::OffCurve), node(40.0, 500.0, NodeKind::Curve)];
            let mut first = vec![node(40.0, 0.0, NodeKind::Line), node(460.0, 0.0, NodeKind::Line)];
            first.extend(arch);
            let mut second = vec![node(600.0, 0.0, NodeKind::Line), node(700.0, 0.0, NodeKind::Line)];
            if i == 0 {
                second.extend(bend.clone());
            } else {
                second.push(node(650.0, 90.0, NodeKind::Line));
            }
            layer.shapes = [first, second].map(|nodes| Shape::Path(Path::new(true, nodes))).into();
        }
    });
    let bold = masters(&t.app.session)[1].clone();
    // Bold is the one changed last.
    change(&mut t, |o| {
        for layer in o.layers.iter_mut().filter(|layer| layer.id == bold) {
            if let Shape::Path(path) = &mut layer.shapes[1] {
                path.nodes[1].x += 1.0;
            }
        }
    });
    assert!(says(&mut t, "A shape (path 2) has a line in Bold, Regular has a curve"));
    press(&mut t, "Convert Line to Curve");
    assert!(!says(&mut t, "is unavailable"));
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
            Cause { extra: Some(accent), ..of(Kind::Components) },
            "The accent \u{b4} (acutecomb) is in Bold only",
            "The accent \u{b4} (acutecomb) is in Bold only",
            Some("Add Accent to Other Masters"),
        ),
        (
            of(Kind::Line),
            "The hole (path 2) has a line in Bold, the other masters have a curve",
            "The hole (path 2) has a line in Bold, Regular has a curve",
            Some("Convert Line to Curve"),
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
        assert_eq!(words.repair_of(&names, &cause).as_deref(), button, "{rest}");
        assert_eq!(words.cause(&names, &Cause { against: Against::Either, ..cause }, Signs::Written), either);
    }
}

/// A fault in a glyph this one is made of: the cause and the button name that glyph.
#[test]
fn a_fault_in_a_part_names_the_part() {
    let mut t = window();
    change(&mut t, |o| o.layers[1].shapes.swap(0, 1));
    t.app
        .session
        .edit("a glyph made of o", |font| {
            let mut h = font.glyph_mut("h")?;
            for layer in &mut h.layers {
                layer.shapes = vec![Shape::Component(glyphcraft_model::Component::new("o", 0.0, 0.0))];
            }
            Ok(())
        })
        .unwrap();
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": "h"}));
    t.frames(4);
    assert!(says(&mut t, "In o: the shapes (paths) have another order in Bold"));
    press(&mut t, "Fix Order in o");
    assert!(!says(&mut t, "is unavailable"));
}

/// A smart part without drawings for its properties in Bold: the row names the part and the master, and says nothing of
/// weights between.
#[test]
fn a_part_without_drawings_for_its_properties_is_named_with_the_masters() {
    let mut t = window();
    t.app
        .session
        .edit("a smart part", |font| {
            let ids: Vec<String> = font.masters.iter().map(|master| master.id.clone()).collect();
            let corner = |x: f64, y: f64| Node::new(x, y, NodeKind::Line);
            let drawing = |id: &str| {
                let mut layer = glyphcraft_model::Layer::new(id.to_string(), 600.0);
                layer.shapes = vec![Shape::Path(Path::new(true, vec![corner(0.0, 0.0), corner(100.0, 0.0), corner(50.0, 90.0)]))];
                layer
            };
            let mut bar = Glyph::new("_part.bar");
            bar.layers = ids.iter().map(|id| drawing(id)).collect();
            // Only the first master has a second drawing, for the other end of the property.
            let mut narrow = drawing(&ids[0]);
            narrow.id = "narrow".into();
            narrow.info.attrs.smart_poles = vec![glyphcraft_engine::model::SmartPole { property: "Width".into(), top: false }];
            bar.layers.push(narrow);
            bar.info.parts = vec![glyphcraft_engine::model::PartProperty {
                name: "Width".into(),
                bottom_value: 0.0,
                top_value: 100.0,
                bottom_name: None,
                top_name: None,
                extra: Default::default(),
            }];
            font.glyphs.push(bar);
            for layer in &mut font.glyph_mut("o")?.layers {
                layer.shapes = vec![Shape::Component(glyphcraft_model::Component::new("_part.bar", 0.0, 0.0))];
            }
            Ok(())
        })
        .unwrap();
    t.frames(6);
    assert!(says(&mut t, "_part.bar has no drawings for its properties in Bold"));
    assert!(!says(&mut t, "Weights between can’t be calculated"));

    // The first master has a component more, which is not the part to name.
    change(&mut t, |o| {
        if let Some(first) = o.layers.first_mut() {
            first.shapes.push(Shape::Component(glyphcraft_model::Component::new("n", 0.0, 0.0)));
        }
    });
    t.frames(2);
    assert!(says(&mut t, "_part.bar has no drawings for its properties in Bold"));
}
