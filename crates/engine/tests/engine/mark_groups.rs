//! The kerning groups of the letters `glyph.addMark` adds: those of the base, but none where the mark reaches past it.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, KernGroups, Path, Shape, metric};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A base letter: its name, the anchor the caron goes on, where that stands in each of the two masters, and the letter's
/// left and right group.
type Base = (&'static str, &'static str, [f64; 2], Option<&'static str>, Option<&'static str>);

/// Two masters of `bases`, each a box in a width of 500, and two carons: one 120 wide over its anchor, from 700 to 800, and
/// one 100 wide to the right of its anchor.
fn session(bases: &[Base]) -> (Session, [String; 2]) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    run(&mut s, "glyph.newGlyph", json!({"name": "caroncomb", "unicodes": [0x30C]}));
    run(&mut s, "glyph.newGlyph", json!({"name": "caroncomb.alt", "unicodes": []}));
    s.edit("fixture", |f| {
        for (name, anchor) in [("caroncomb", "_top"), ("caroncomb.alt", "_topright")] {
            for layer in f.glyph_mut(name)?.layers.iter_mut() {
                layer.width = 0.0;
                layer.anchors.push(Anchor::new(anchor, 0.0, 700.0));
            }
        }
        for (name, anchor, at, left, right) in bases {
            let mut g = f.glyph_mut(name)?;
            g.kern_groups = KernGroups { left: left.map(String::from), right: right.map(String::from), ..KernGroups::default() };
            for (layer, x) in g.layers.iter_mut().zip(at) {
                layer.width = 500.0;
                layer.anchors.push(Anchor::new(*anchor, *x, 700.0));
            }
        }
        Ok(())
    })
    .unwrap();
    let boxes = bases.iter().map(|b| (b.0, rect(50.0, 0.0, 450.0, 500.0)));
    let marks = [("caroncomb", rect(-60.0, 700.0, 60.0, 800.0)), ("caroncomb.alt", rect(0.0, 600.0, 100.0, 700.0))];
    for (name, nodes) in boxes.chain(marks) {
        for id in &ids {
            run(&mut s, "path.addPath", json!({"glyph": name, "layer": id, "nodes": nodes}));
        }
    }
    (s, [ids[0].clone(), ids[1].clone()])
}

fn groups(s: &Session, glyph: &str) -> [Option<String>; 2] {
    let g = &s.font().unwrap().glyph(glyph).unwrap().kern_groups;
    [g.left.clone(), g.right.clone()]
}

fn check(s: &mut Session, wanted: &[(&str, Option<&str>, Option<&str>)]) {
    let names: Vec<&str> = wanted.iter().map(|w| w.0).collect();
    let out = run(s, "glyph.addMark", json!({"mark": "caroncomb", "glyphs": names}));
    assert_eq!(out["skipped"], json!([]), "{out}");
    for (glyph, left, right) in wanted {
        assert_eq!(groups(s, glyph), [left.map(String::from), right.map(String::from)], "{glyph}");
    }
}

#[test]
fn an_added_letter_gets_the_groups_of_its_base_but_none_where_the_mark_reaches_past_it() {
    let (mut s, _) = session(&[
        ("e", "top", [250.0, 250.0], Some("e.left"), Some("e.right")),
        ("s", "top", [250.0, 250.0], None, Some("s.right")),
        ("c", "top", [250.0, 250.0], None, None),
        ("d", "topright", [500.0, 500.0], Some("d.left"), Some("d.right")),
        // Past the width in the second master only.
        ("l", "topright", [380.0, 480.0], Some("l.left"), Some("l.right")),
        ("t", "topright", [470.0, 470.0], Some("t.left"), Some("t.right")),
        // 8 units past the width, and on the left side 40 in the second master.
        ("r", "top", [448.0, 448.0], Some("r.left"), Some("r.right")),
        ("n", "top", [250.0, 20.0], Some("n.left"), Some("n.right")),
        ("z", "top", [250.0, 250.0], Some("z.left"), Some("z.right")),
    ]);
    // It is there, empty and in no group.
    run(&mut s, "glyph.newGlyph", json!({"name": "zcaron", "unicodes": [0x17E]}));
    check(
        &mut s,
        &[
            ("ecaron", Some("e.left"), Some("e.right")),
            ("scaron", None, Some("s.right")),
            ("ccaron", None, None),
            ("dcaron", Some("d.left"), None),
            ("lcaron", Some("l.left"), None),
            ("tcaron", Some("t.left"), None),
            ("rcaron", Some("r.left"), Some("r.right")),
            ("ncaron", None, Some("n.right")),
            ("zcaron", None, None),
        ],
    );
}

/// At 12 degrees the caron, from 700 to 800, stands 96 to 117 to the right of where it does in an upright master, at -12
/// degrees as far to the left.
#[test]
fn in_a_slanted_master_the_mark_is_measured_along_the_angle() {
    // The angle, where the anchor of e and of n stands, and whether each has its left and right group upright and slanted.
    let cases = [
        (12.0, [500.0, 100.0], [[true, false], [true, true]], [[true, true], [false, true]]),
        (-12.0, [0.0, 400.0], [[false, true], [true, true]], [[true, true], [true, false]]),
    ];
    for (angle, [e, n], upright, slanted) in cases {
        let bases: [Base; 2] = [("e", "top", [e; 2], Some("e.left"), Some("e.right")), ("n", "top", [n; 2], Some("n.left"), Some("n.right"))];
        for (angle, [[e_left, e_right], [n_left, n_right]]) in [(0.0, upright), (angle, slanted)] {
            let (mut s, ids) = session(&bases);
            s.edit("slant", |f| {
                for id in &ids {
                    f.set_metric_pos(id, metric::ITALIC_ANGLE, angle)?;
                }
                Ok(())
            })
            .unwrap();
            check(
                &mut s,
                &[
                    ("ecaron", e_left.then_some("e.left"), e_right.then_some("e.right")),
                    ("ncaron", n_left.then_some("n.left"), n_right.then_some("n.right")),
                ],
            );
        }
    }
}

/// The base e is a component of o: the letter gets the groups of e, and the caron is measured against what e draws.
#[test]
fn a_base_that_is_a_composite_gives_its_own_groups() {
    for (tall, top) in [(500.0, ""), (900.0, "e.top")] {
        let (mut s, ids) =
            session(&[("o", "top", [250.0, 250.0], Some("o.left"), Some("o.right")), ("e", "top", [250.0, 250.0], Some("e.left"), Some("e.right"))]);
        s.edit("composite base", |f| {
            for layer in f.glyph_mut("o")?.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
                layer.shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 450.0, tall))];
            }
            let mut e = f.glyph_mut("e")?;
            e.kern_groups.top = Some("e.top".into());
            for layer in e.layers.iter_mut().filter(|l| ids.contains(&l.id)) {
                layer.shapes = vec![Shape::Component(Component::new("o", 0.0, 0.0))];
            }
            Ok(())
        })
        .unwrap();
        check(&mut s, &[("ecaron", Some("e.left"), Some("e.right"))]);
        assert_eq!(upright(&s, "ecaron")[1], top, "o is {tall} high");
    }
}

/// The groups above and below `glyph`, and its left one.
fn upright(s: &Session, glyph: &str) -> [String; 3] {
    let g = &s.font().unwrap().glyph(glyph).unwrap().kern_groups;
    [&g.left, &g.top, &g.bottom].map(|group| group.clone().unwrap_or_default())
}

/// A mark drawn higher than its letter takes the group above away, one drawn lower the group below, also in one master only;
/// one within the letter or a hundredth of the em past it neither.
#[test]
fn the_groups_above_and_below_go_where_the_mark_is_drawn_past_the_letter() {
    // How high the letter's box reaches in each master; the caron's reaches 800.
    let heights = [("e", [500.0, 500.0]), ("h", [810.0, 700.0]), ("k", [810.0, 790.0]), ("n", [900.0, 900.0])];
    let bases = heights.map(|(name, _)| (name, "top", [250.0, 250.0], Some("side"), None));
    let (mut s, ids) = session(&bases);
    s.edit("heights and groups", |f| {
        for (name, tall) in heights {
            let mut g = f.glyph_mut(name)?;
            (g.kern_groups.top, g.kern_groups.bottom) = (Some("above".into()), Some("below".into()));
            for (id, y) in ids.iter().zip(tall) {
                g.layers.iter_mut().find(|l| l.id == *id).unwrap().shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 450.0, y))];
            }
        }
        Ok(())
    })
    .unwrap();
    let names = ["ecaron", "hcaron", "kcaron", "ncaron"];
    let out = run(&mut s, "glyph.addMark", json!({"mark": "caroncomb", "glyphs": names}));
    assert_eq!(out["skipped"], json!([]), "{out}");
    assert_eq!(names.map(|name| upright(&s, name)[1].clone()), ["", "", "above", "above"]);
    assert_eq!(names.map(|name| upright(&s, name)[2].clone()), ["below"; 4]);

    // A dot from 40 to 100 below the baseline, and how low the letter's box reaches in each master.
    let depths = [("e", [0.0, 0.0]), ("h", [-100.0, 0.0]), ("k", [-100.0, -90.0]), ("n", [-200.0, -200.0])];
    let (mut s, ids) = session(&bases);
    run(&mut s, "glyph.newGlyph", json!({"name": "dotbelowcomb", "unicodes": [0x323]}));
    s.edit("below", |f| {
        for layer in f.glyph_mut("dotbelowcomb")?.layers.iter_mut() {
            layer.width = 0.0;
            layer.anchors.push(Anchor::new("_bottom", 0.0, 0.0));
            layer.shapes = vec![Shape::Path(Path::rect(-30.0, -100.0, 30.0, -40.0))];
        }
        for (name, low) in depths {
            let mut g = f.glyph_mut(name)?;
            (g.kern_groups.top, g.kern_groups.bottom) = (Some("above".into()), Some("below".into()));
            for (id, y) in ids.iter().zip(low) {
                let layer = g.layers.iter_mut().find(|l| l.id == *id).unwrap();
                layer.anchors.push(Anchor::new("bottom", 250.0, 0.0));
                layer.shapes = vec![Shape::Path(Path::rect(50.0, y, 450.0, 500.0))];
            }
        }
        Ok(())
    })
    .unwrap();
    let names = ["edotbelow", "hdotbelow", "kdotbelow", "ndotbelow"];
    let out = run(&mut s, "glyph.addMark", json!({"mark": "dotbelowcomb", "glyphs": names}));
    assert_eq!(out["skipped"], json!([]), "{out}");
    assert_eq!(names.map(|name| upright(&s, name)[2].clone()), ["", "", "below", "below"]);
    assert_eq!(names.map(|name| upright(&s, name)[1].clone()), ["above"; 4]);
}

/// A letter that is there keeps its groups though its base has others, and one with an empty mark gets them all.
#[test]
fn a_letter_that_was_there_keeps_its_groups_and_an_empty_mark_takes_none_away() {
    let (mut s, _) =
        session(&[("z", "top", [250.0, 250.0], Some("z.left"), Some("z.right")), ("n", "top", [500.0; 2], Some("n.left"), Some("n.right"))]);
    run(&mut s, "glyph.newGlyph", json!({"name": "zcaron", "unicodes": [0x17E]}));
    s.edit("own groups", |f| {
        f.glyph_mut("zcaron")?.kern_groups.left = Some("own".into());
        f.glyph_mut("n")?.kern_groups.top = Some("n.top".into());
        for mark in ["caroncomb", "caroncomb.alt"] {
            f.glyph_mut(mark)?.layers.iter_mut().for_each(|layer| layer.shapes.clear());
        }
        Ok(())
    })
    .unwrap();
    check(&mut s, &[("zcaron", Some("own"), None), ("ncaron", Some("n.left"), Some("n.right"))]);
    assert_eq!(upright(&s, "ncaron")[1], "n.top");
}
