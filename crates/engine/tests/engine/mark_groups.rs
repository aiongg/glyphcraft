//! The kerning groups of the letters `glyph.addMark` adds: those of the base, but none where the mark reaches past it.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::{Number, Value as Plist};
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
    // It is there, but empty and in no group, so it is built like the others.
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
            ("zcaron", Some("z.left"), Some("z.right")),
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
    let (mut s, _) = session(&[
        ("e", "top", [250.0, 250.0], Some("e.left"), Some("e.right")),
        ("z", "top", [250.0, 250.0], Some("z.left"), Some("z.right")),
        ("n", "top", [500.0; 2], Some("n.left"), Some("n.right")),
    ]);
    run(&mut s, "glyph.newGlyph", json!({"name": "zcaron", "unicodes": [0x17E]}));
    run(&mut s, "glyph.newGlyph", json!({"name": "ecaron", "unicodes": [0x11B]}));
    s.edit("own groups", |f| {
        f.glyph_mut("zcaron")?.kern_groups.left = Some("own".into());
        // Built already, and in no group.
        for layer in f.glyph_mut("ecaron")?.layers.iter_mut() {
            layer.width = 500.0;
            layer.shapes.push(Shape::Component(Component::new("e", 0.0, 0.0)));
        }
        f.glyph_mut("n")?.kern_groups.top = Some("n.top".into());
        for mark in ["caroncomb", "caroncomb.alt"] {
            f.glyph_mut(mark)?.layers.iter_mut().for_each(|layer| layer.shapes.clear());
        }
        Ok(())
    })
    .unwrap();
    check(&mut s, &[("zcaron", Some("own"), None), ("ecaron", None, None), ("ncaron", Some("n.left"), Some("n.right"))]);
    assert_eq!(upright(&s, "ncaron")[1], "n.top");
}

/// One master of the table below: the height and the origin か states, its `typoAscender`, and how high か is drawn from 0.
#[derive(Clone, Copy)]
struct Tall {
    height: Option<f64>,
    origin: Option<f64>,
    ascender: Option<i64>,
    ink: f64,
}

/// か in one master as most rows have it: it states no height and is drawn 600 high, in a font with an ascender of 800 and a
/// descender of -200.
const PLAIN: Tall = Tall { height: None, origin: None, ascender: None, ink: 600.0 };

/// The groups above and below が when its mark is drawn from `mark[0]` to `mark[1]` in both `masters`; in the second master the
/// metrics follow the first when `linked`.
fn groups_of_ga(masters: [Tall; 2], mark: [f64; 2], linked: bool) -> [String; 2] {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    run(&mut s, "glyph.newGlyph", json!({"name": "uni304B", "unicodes": [0x304B]}));
    run(&mut s, "glyph.newGlyph", json!({"name": "uni3099", "unicodes": [0x3099]}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    s.edit("fixture", |f| {
        for (at, tall) in masters.into_iter().enumerate() {
            f.set_metric_pos(&ids[at], metric::ASCENDER, 800.0)?;
            f.set_metric_pos(&ids[at], metric::DESCENDER, -200.0)?;
            let params = &mut Arc::make_mut(&mut f.masters)[at].params;
            if let Some(ascender) = tall.ascender {
                params.set("typoAscender", Plist::Number(Number::int(ascender)));
            }
            if linked && at == 1 {
                params.set("Link Metrics With First Master", Plist::Bool(true));
            }
            let mut base = f.glyph_mut("uni304B")?;
            base.kern_groups = KernGroups { top: Some("above".into()), bottom: Some("below".into()), ..KernGroups::default() };
            let layer = base.layers.iter_mut().find(|l| l.id == ids[at]).unwrap();
            layer.width = 1000.0;
            (layer.info.vert_width, layer.info.vert_origin) = (tall.height, tall.origin);
            layer.anchors.push(Anchor::new("top", 700.0, 600.0));
            layer.shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 850.0, tall.ink))];
            drop(base);
            let mut dakuten = f.glyph_mut("uni3099")?;
            let layer = dakuten.layers.iter_mut().find(|l| l.id == ids[at]).unwrap();
            layer.width = 0.0;
            layer.anchors.push(Anchor::new("_top", 0.0, 600.0));
            layer.shapes = vec![Shape::Path(Path::rect(-60.0, mark[0], 60.0, mark[1]))];
        }
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "glyph.addMark", json!({"mark": "uni3099", "glyphs": ["ga-hira"]}));
    assert_eq!(out["added"], json!(["ga-hira"]), "{out}");
    let [_, above, below] = upright(&s, "ga-hira");
    [above, below]
}

/// Where か states a height, the mark is measured against that box, which stands where a build puts it; in a master where it
/// states none, against what か draws.
#[test]
fn a_height_the_base_states_is_the_edge_above_and_below() {
    let stated = Tall { height: Some(1000.0), ..PLAIN };
    let (both, above, below, neither) = (["above", "below"], ["above", ""], ["", "below"], ["", ""]);
    let inside = [650.0, 750.0];
    let rows = [
        ("no height: what か draws is the edge", [PLAIN; 2], inside, below),
        ("inside the box, from 800 to -200", [stated; 2], inside, both),
        ("8 past the box", [stated; 2], [650.0, 808.0], both),
        ("20 past the box", [stated; 2], [650.0, 820.0], below),
        ("stated in the first master only", [stated, PLAIN], inside, below),
        ("stated in the second master only", [PLAIN, stated], inside, below),
        ("stated in one, drawn as high as the mark in the other", [stated, Tall { ink: 760.0, ..PLAIN }], inside, both),
        ("the box ends below what か draws", [Tall { height: Some(1000.0), origin: Some(150.0), ink: 760.0, ..PLAIN }; 2], inside, below),
        ("an origin 50 above the ascender", [Tall { origin: Some(-50.0), ..stated }; 2], [650.0, 820.0], both),
        ("an origin and no height", [Tall { origin: Some(-50.0), ..PLAIN }; 2], inside, below),
        ("a height of 0 is none", [Tall { height: Some(0.0), ..PLAIN }; 2], inside, below),
        ("below what か draws, inside the box", [stated; 2], [-150.0, 500.0], both),
        ("below a box that ends at -100", [Tall { height: Some(900.0), ..PLAIN }; 2], [-150.0, 500.0], above),
        ("past the box on both sides", [stated; 2], [-250.0, 850.0], neither),
        ("the typographic ascender is the top, not the ascender", [Tall { ascender: Some(900), ..stated }; 2], [650.0, 880.0], both),
        ("that of the first master only", [Tall { ascender: Some(900), ..stated }, stated], [650.0, 880.0], below),
        ("that of the second master only", [stated, Tall { ascender: Some(900), ..stated }], [650.0, 880.0], below),
    ];
    for (what, masters, mark, wanted) in rows {
        assert_eq!(groups_of_ga(masters, mark, false), wanted, "{what}");
    }
    assert_eq!(groups_of_ga([stated, PLAIN], inside, true), both, "the second master has the height of the first");
    let lower = Tall { origin: Some(150.0), ink: 760.0, ..stated };
    let first = Tall { origin: Some(0.0), ..stated };
    assert_eq!([false, true].map(|linked| groups_of_ga([first, lower], inside, linked)), [below, both], "also where it states its own");
}
