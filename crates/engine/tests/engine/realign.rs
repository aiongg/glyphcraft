//! Automatic alignment after commands (M6.2): a command that changes a base glyph re-aligns the
//! composites built on it inside its own undo step, previews are aligned as they run, undo gives
//! back the very font, and a re-alignment that fails rolls the command back.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Font, Glyph, Layer, Path, Shape};
use glyphcraft_testkit::{rect, snapshot};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// `A` (outline 20–580, width 600, `top` at (300, 700)), `acutecomb` (`_top` at (0, 500)) and
/// `Aacute`, set up without alignment: `Aacute` still has a stale width of 1.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |f| {
        {
            let mut a = f.glyph_mut("A").unwrap();
            let l = &mut a.layers[0];
            l.shapes.push(Shape::Path(Path::rect(20.0, 0.0, 580.0, 700.0)));
            l.anchors.push(Anchor::new("top", 300.0, 700.0));
        }
        let mut acute = Glyph::new("acutecomb");
        let mut l = Layer::new("m01", 0.0);
        l.shapes.push(Shape::Path(Path::rect(-50.0, 520.0, 50.0, 620.0)));
        l.anchors.push(Anchor::new("_top", 0.0, 500.0));
        acute.layers.push(l);
        f.glyphs.push(acute);
        let mut aacute = Glyph::new("Aacute");
        let mut l = Layer::new("m01", 1.0);
        l.shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
        l.shapes.push(Shape::Component(Component::new("acutecomb", 0.0, 0.0)));
        aacute.layers.push(l);
        f.glyphs.push(aacute);
        Ok(())
    })
    .unwrap();
    s
}

fn aacute(f: &Font) -> (f64, (f64, f64)) {
    let l = &f.glyph("Aacute").unwrap().layers[0];
    let Shape::Component(c) = &l.shapes[1] else { panic!("not a component") };
    let k = c.affine().as_coeffs();
    (l.width, (k[4], k[5]))
}

#[test]
fn a_base_edit_realigns_its_composites_in_the_same_undo_step() {
    let mut s = session();
    let before = s.doc().unwrap().font.clone();
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 70}));
    assert_eq!(aacute(s.font().unwrap()), (650.0, (350.0, 200.0)), "the acute follows A's top, the width follows A's");
    let after = s.doc().unwrap().font.clone();
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "one undo gives back the very font, alignment included");
    run(&mut s, "edit.redo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &after));
}

#[test]
fn a_command_that_touches_no_composite_is_left_alone() {
    let mut s = session();
    run(&mut s, "path.addPath", json!({"glyph": "B", "nodes": rect(0.0, 0.0, 100.0, 100.0)}));
    assert_eq!(aacute(s.font().unwrap()), (1.0, (0.0, 0.0)), "Aacute does not depend on B and keeps what the file stored");
}

#[test]
fn a_failed_realignment_rolls_the_command_back() {
    let mut s = session();
    s.edit("wide", |f| {
        let mut wide = Glyph::new("wide");
        wide.layers.push(Layer::new("m01", 600_000.0));
        f.glyphs.push(wide);
        let mut twice = Glyph::new("twice");
        let mut l = Layer::new("m01", 1.0);
        l.shapes = vec![Shape::Component(Component::new("wide", 0.0, 0.0)), Shape::Component(Component::new("wide", 0.0, 0.0))];
        twice.layers.push(l);
        f.glyphs.push(twice);
        Ok(())
    })
    .unwrap();
    let before = snapshot(&s);
    let font = s.doc().unwrap().font.clone();
    let e = s.execute("path.addPath", &json!({"glyph": "wide", "nodes": rect(0.0, 0.0, 100.0, 100.0)})).unwrap_err();
    assert!(e.to_string().contains("cannot be aligned"), "{e}");
    assert!(Arc::ptr_eq(&font, &s.doc().unwrap().font), "the font is the very same");
    assert_eq!(snapshot(&s), before);
}

#[test]
fn previews_are_aligned_and_the_commit_is_one_step() {
    let mut s = session();
    let start = s.doc().unwrap().font.clone();
    s.begin("Drag").unwrap();
    s.preview("spacing.setLeftSidebearing", &json!({"glyphs": ["A"], "value": 40})).unwrap();
    assert_eq!(aacute(s.font().unwrap()), (620.0, (320.0, 200.0)));
    s.preview("spacing.setLeftSidebearing", &json!({"glyphs": ["A"], "value": 70})).unwrap();
    assert_eq!(aacute(s.font().unwrap()), (650.0, (350.0, 200.0)));
    assert!(s.commit().unwrap());
    assert_eq!(aacute(s.font().unwrap()), (650.0, (350.0, 200.0)));
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &start));
}

#[test]
fn the_font_setting_stops_realignment() {
    let mut s = session();
    s.edit("setting", |f| {
        Arc::make_mut(&mut f.info).settings.disables_automatic_alignment = Some(true);
        Ok(())
    })
    .unwrap();
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 70}));
    assert_eq!(aacute(s.font().unwrap()), (1.0, (0.0, 0.0)));
}

#[test]
fn realigned_composites_are_stamped_as_changed() {
    let mut s = session();
    s.set_clock(Some(glyphcraft_engine::clock::fixed_clock(1_791_460_800)));
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 70}));
    let f = s.font().unwrap();
    let stamp = f.glyph("A").unwrap().info.last_change.clone();
    assert!(stamp.is_some());
    assert_eq!(f.glyph("Aacute").unwrap().info.last_change, stamp, "the composite moved with A");
    assert_eq!(f.glyph("acutecomb").unwrap().info.last_change, None, "the mark did not move");
}

/// [`session`] with a ring 1000 wide, `A.circled` (the ring, forced, with an `A` placed by hand at 200) and `A.loose` (an
/// `A` at 40 and an accent placed by hand, 777 wide).
fn mixed() -> Session {
    let mut s = session();
    s.edit("fixture", |f| {
        let part = |glyph: &str, x: f64, alignment| {
            let mut c = Component::new(glyph, x, 0.0);
            c.info.alignment = alignment;
            Shape::Component(c)
        };
        let glyphs = [
            ("ring", 1000.0, vec![Shape::Path(Path::rect(10.0, 0.0, 990.0, 900.0))]),
            ("A.circled", 1000.0, vec![part("ring", 0.0, Alignment::Forced), part("A", 200.0, Alignment::Disabled)]),
            ("A.loose", 777.0, vec![part("A", 40.0, Alignment::Default), part("acutecomb", 9.0, Alignment::Disabled)]),
        ];
        for (name, width, shapes) in glyphs {
            let mut g = Glyph::new(name);
            let mut l = Layer::new("m01", width);
            l.shapes = shapes;
            g.layers.push(l);
            f.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    s
}

/// The width of `glyph` and where its two components stand.
fn placed(s: &Session, glyph: &str) -> (f64, f64, f64) {
    let l = &s.font().unwrap().glyph(glyph).unwrap().layers[0];
    let x = |i: usize| {
        let Shape::Component(c) = &l.shapes[i] else { panic!("not a component") };
        c.affine().as_coeffs()[4]
    };
    (l.width, x(0), x(1))
}

#[test]
fn an_edit_of_a_letter_leaves_the_width_of_the_ring_around_it() {
    let mut s = mixed();
    let before = s.doc().unwrap().font.clone();
    run(&mut s, "spacing.increaseRightSidebearing", json!({"glyphs": ["A"], "amount": 10}));
    assert_eq!((placed(&s, "A.circled"), placed(&s, "A.loose")), ((1000.0, 0.0, 200.0), (777.0, 40.0, 9.0)));
    run(&mut s, "spacing.increaseRightSidebearing", json!({"glyphs": ["ring"], "amount": 10}));
    assert_eq!(placed(&s, "A.circled"), (1010.0, 0.0, 200.0), "the ring gives the width");
    let after = s.doc().unwrap().font.clone();
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(placed(&s, "A.circled"), (1000.0, 0.0, 200.0));
    run(&mut s, "edit.undo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));
    run(&mut s, "edit.redo", json!({}));
    run(&mut s, "edit.redo", json!({}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &after));
}

#[test]
fn a_width_can_be_typed_where_the_first_letter_is_not_in_the_row_and_stays() {
    let mut s = mixed();
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A.loose"], "value": 800}));
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 70}));
    assert_eq!(placed(&s, "A.loose"), (800.0, 40.0, 9.0));
    let e = s.execute("spacing.setWidth", &json!({"glyphs": ["A.circled"], "value": 800})).unwrap_err().to_string();
    assert!(e.contains("aligned automatically"), "the ring gives the width: {e}");
}

#[test]
fn a_letter_placed_by_hand_or_released_keeps_its_drawing_when_its_glyph_gets_more_room() {
    let mut s = mixed();
    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "value": 70, "keepComposites": true}));
    assert_eq!(placed(&s, "A.circled"), (1000.0, 0.0, 150.0), "the drawing of A went 50 to the right");
    assert_eq!(placed(&s, "A.loose"), (777.0, -10.0, 9.0));
    assert_eq!(aacute(s.font().unwrap()), (650.0, (350.0, 200.0)), "an aligned one follows");
}

#[test]
fn enabling_alignment_beside_a_component_placed_by_hand_forces_it() {
    let mut s = mixed();
    let alignments = |s: &Session| {
        let l = &s.font().unwrap().glyph("A.circled").unwrap().layers[0];
        let of = |shape: &Shape| if let Shape::Component(c) = shape { c.info.alignment } else { panic!("not a component") };
        l.shapes.iter().map(of).collect::<Vec<_>>()
    };
    run(&mut s, "component.disableAutomaticAlignment", json!({"glyph": "A.circled"}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A.circled"], "value": 1300}));
    run(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "A.circled", "components": [0]}));
    assert_eq!(alignments(&s), [Alignment::Forced, Alignment::Disabled]);
    assert_eq!(placed(&s, "A.circled"), (1000.0, 0.0, 200.0), "it is laid out at once");
    run(&mut s, "component.enableAutomaticAlignment", json!({"glyph": "A.circled"}));
    assert_eq!(alignments(&s), [Alignment::Forced; 2], "nothing is left placed by hand, and the ring is no letter");
    assert_eq!(placed(&s, "A.circled"), (1600.0, 0.0, 1000.0));
}

/// A copied layer looks as the first one did, also where a forced letter alone would give it another width, and a letter
/// one placed by hand released does not come to give the width in the copy.
#[test]
fn a_copied_layer_keeps_the_width_of_a_mixed_composite() {
    use Alignment::{Default as Rule, Disabled as Hand, Forced};
    let mut s = mixed();
    s.edit("fixture", |f| {
        // The two letters stand closer than their widths, as a kerned pair does.
        for (name, width, parts) in [
            ("pair", 1180.0, vec![("A", 0.0, 0.0, Forced), ("A", 580.0, 0.0, Rule)]),
            ("forced", 1180.0, vec![("A", 0.0, 0.0, Forced), ("A", 580.0, 0.0, Forced)]),
            ("raised", 600.0, vec![("A", 0.0, 0.0, Rule), ("ring", 0.0, 0.0, Hand), ("acutecomb", 300.0, 260.0, Rule)]),
        ] {
            let mut l = Layer::new("m01", width);
            if name == "raised" {
                // The mark stands on the ring, the letter placed by hand before it.
                f.glyph_mut("ring").unwrap().layers[0].anchors.push(Anchor::new("top", 300.0, 700.0));
            }
            for (glyph, x, y, alignment) in parts {
                let mut c = Component::new(glyph, x, y);
                c.info.alignment = alignment;
                l.shapes.push(Shape::Component(c));
            }
            let mut g = Glyph::new(name);
            g.layers.push(l);
            f.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    let wanted =
        [("pair", 1180.0, vec![Hand, Hand]), ("forced", 1180.0, vec![Hand, Hand]), ("raised", 600.0, vec![Rule, Hand, Alignment::Horizontal])];
    for (glyph, width, want) in wanted {
        let first = s.font().unwrap().glyph(glyph).unwrap().layers[0].clone();
        let r = run(&mut s, "layers.addBackupLayer", json!({"glyphs": [glyph]}));
        let g = s.font().unwrap().glyph(glyph).unwrap();
        let copy = g.layers.iter().find(|l| json!(l.id) == r["layer"]).unwrap();
        let places = |l: &Layer| {
            let of = |shape: &Shape| if let Shape::Component(c) = shape { c.affine().as_coeffs() } else { panic!("not a component") };
            l.shapes.iter().map(of).collect::<Vec<_>>()
        };
        assert_eq!((copy.width, places(copy)), (width, places(&first)), "{glyph}");
        let of = |shape: &Shape| if let Shape::Component(c) = shape { c.info.alignment } else { panic!("not a component") };
        assert_eq!(copy.shapes.iter().map(of).collect::<Vec<_>>(), want, "{glyph}");
    }
}

/// A drawing copied from one whose letter alignment would move gets no width from its letters, also where a mark goes on
/// following its anchor.
#[test]
fn a_copy_says_that_no_letter_gives_its_width() {
    use Alignment::{Default as Rule, Forced};
    let mut s = mixed();
    let cases = [
        ("shifted", 610.0, (5.0, 0.0, Rule), (305.0, 200.0, Forced), true),
        ("raised", 600.0, (0.0, 0.0, Rule), (300.0, 260.0, Rule), false),
        ("usual", 600.0, (0.0, 0.0, Rule), (300.0, 200.0, Rule), false),
    ];
    s.edit("fixture", |f| {
        for (name, width, letter, mark, _) in cases {
            let mut l = Layer::new("m01", width);
            for (glyph, (x, y, alignment)) in [("A", letter), ("acutecomb", mark)] {
                let mut c = Component::new(glyph, x, y);
                c.info.alignment = alignment;
                l.shapes.push(Shape::Component(c));
            }
            let mut g = Glyph::new(name);
            g.layers.push(l);
            f.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    let font = s.font().unwrap();
    for (name, .., keeps) in cases {
        let g = font.glyph(name).unwrap();
        assert_eq!(glyphcraft_engine::cmd::special_layers::keeps_its_parts(font, &s.glyph_data().unwrap(), g, &g.layers[0]), keeps, "{name}");
    }
}

/// `A` of `A.loose` would be laid out once its accent is aligned again.
#[test]
fn a_locked_letter_stays_when_the_accent_that_released_it_is_aligned_again() {
    let accent = json!({"glyph": "A.loose", "components": [1]});
    let mut s = mixed();
    run(&mut s, "component.enableAutomaticAlignment", accent.clone());
    assert_eq!(placed(&s, "A.loose"), (600.0, 0.0, 300.0), "without a lock the letter gives the width");
    let locks = [("component.lock", json!({"glyph": "A.loose", "components": [0]})), ("path.lockPath", json!({"glyph": "A.loose", "shapes": [0]}))];
    for (id, letter) in locks {
        let mut s = mixed();
        run(&mut s, id, letter);
        assert_eq!(placed(&s, "A.loose"), (777.0, 40.0, 9.0), "{id}");
        run(&mut s, "component.enableAutomaticAlignment", accent.clone());
        assert_eq!(placed(&s, "A.loose"), (777.0, 40.0, 340.0), "{id}: the accent goes to the letter");
    }
}
