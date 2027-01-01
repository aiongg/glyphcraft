//! Small caps, subscripts and superscripts (M13.19): `glyph.addSmallCaps` and
//! `glyph.addSubSuperscripts`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_geom::Shape as _;
use glyphcraft_model::plist::{Str, Value as Plist};
use glyphcraft_model::{Alignment, Anchor, Component, Shape, Transform};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn add_polygon(s: &mut Session, glyph: &str, points: &[(i32, i32)]) {
    let nodes: Vec<Value> = points.iter().map(|(x, y)| json!({"x": x, "y": y})).collect();
    run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes}));
}

/// The nodes of the glyph's first path on the first master, in path order.
fn nodes(s: &Session, glyph: &str) -> Vec<(f64, f64)> {
    let font = s.font().unwrap();
    let g = font.glyph(glyph).unwrap_or_else(|| panic!("no glyph `{glyph}`"));
    let layer = g.layer(&font.masters[0].id).unwrap();
    let Some(Shape::Path(path)) = layer.shapes.first() else { panic!("`{glyph}` has no path") };
    path.nodes.iter().map(|n| (n.x, n.y)).collect()
}

/// The code of the font's feature `tag`.
fn feature(s: &Session, tag: &str) -> String {
    let font = s.font().unwrap();
    let f = font.features.features.iter().find(|f| f.name == tag).unwrap_or_else(|| panic!("no feature `{tag}`"));
    f.code.clone()
}

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

/// `H`: 80-unit stems at 0 and 520, a 60-unit crossbar from 300 to 360, cap height 700. `n`: two
/// 60-unit stems and a 60-unit arch top at the x-height 500.
fn fixture() -> Session {
    let mut s = Session::with_document();
    add_polygon(
        &mut s,
        "H",
        &[(0, 0), (80, 0), (80, 300), (520, 300), (520, 0), (600, 0), (600, 700), (520, 700), (520, 360), (80, 360), (80, 700), (0, 700)],
    );
    add_polygon(&mut s, "n", &[(0, 0), (60, 0), (60, 440), (240, 440), (240, 0), (300, 0), (300, 500), (0, 500)]);
    s
}

#[test]
fn add_small_caps_scales_the_capital_to_the_x_height_with_lowercase_stems() {
    let mut s = fixture();
    let h_before = nodes(&s, "H");
    let out = run(&mut s, "glyph.addSmallCaps", json!({"glyphs": ["H", "space"]}));
    assert_eq!(out["created"], json!(["h.sc"]), "{out}");
    assert_eq!(out["skipped"][0]["glyph"], "space", "{out}");

    // The capital's 80-unit stems, scaled by 500/700, are thickened to the n's 60 units, and the
    // zones stay at the baseline and the x-height.
    let sc = nodes(&s, "h.sc");
    assert_eq!(sc.len(), 12);
    let (left, right) = (sc[1].0 - sc[0].0, sc[5].0 - sc[4].0);
    assert!(near(left, 60.0, 1.5) && near(right, 60.0, 1.5), "stems {left} and {right}: {sc:?}");
    assert!(near(sc[0].1, 0.0, 1.0) && near(sc[6].1, 500.0, 1.0), "heights: {sc:?}");

    // The original is untouched; the features map both cases to the new glyph.
    assert_eq!(nodes(&s, "H"), h_before);
    assert!(feature(&s, "smcp").contains("sub h by h.sc;"));
    assert!(feature(&s, "c2sc").contains("sub H by h.sc;"));

    // A second run remakes the glyph and adds no line twice.
    let again = run(&mut s, "glyph.addSmallCaps", json!({"glyphs": ["h"]}));
    assert_eq!(again["replaced"], json!(["h.sc"]), "{again}");
    assert_eq!(again["created"], json!([]));
    assert_eq!(feature(&s, "smcp").matches("sub h by h.sc;").count(), 1);
    assert_eq!(feature(&s, "c2sc").matches("sub H by h.sc;").count(), 1);

    // Both features stay the app's own: Update writes a small capital drawn later into them.
    run(&mut s, "glyph.newGlyph", json!({"name": "n.sc"}));
    run(&mut s, "font.features.update", json!({}));
    assert!(feature(&s, "smcp").contains("sub n by n.sc;"), "{}", feature(&s, "smcp"));
}

#[test]
fn a_new_small_capital_has_kerning_groups_named_after_its_capitals() {
    let mut s = fixture();
    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["H"], "group": "H"}));
    run(&mut s, "kerning.setRightGroup", json!({"glyphs": ["H"], "group": "stem"}));
    run(&mut s, "glyph.addSmallCaps", json!({"glyphs": ["H"]}));
    let groups = &s.font().unwrap().glyph("h.sc").unwrap().kern_groups;
    assert_eq!((groups.left.as_deref(), groups.right.as_deref()), (Some("H.sc"), Some("stem.sc")));
}

#[test]
fn add_small_caps_appends_to_a_hand_written_feature_and_makes_petite_caps() {
    let mut s = fixture();
    run(&mut s, "font.features.addFeature", json!({"tag": "smcp", "code": "sub a by a.sc;\n"}));
    let out = run(&mut s, "glyph.addSmallCaps", json!({"glyphs": ["H"]}));
    assert_eq!(out["features"][0], json!({"tag": "smcp", "action": "appended", "lines": 1}), "{out}");
    let code = feature(&s, "smcp");
    assert!(code.contains("sub a by a.sc;") && code.contains("sub h by h.sc;"), "{code}");
    assert_eq!(s.font().unwrap().features.features.iter().filter(|f| f.name == "smcp").count(), 1);

    let petite = run(&mut s, "glyph.addSmallCaps", json!({"glyphs": ["H"], "petite": true, "height": 450}));
    assert_eq!(petite["created"], json!(["h.pc"]), "{petite}");
    assert!(feature(&s, "pcap").contains("sub h by h.pc;"));
    assert!(feature(&s, "c2pc").contains("sub H by h.pc;"));
    let pc = nodes(&s, "h.pc");
    assert!(near(pc[6].1, 450.0, 1.0), "{pc:?}");
}

#[test]
fn add_sub_superscripts_scales_shifts_and_keeps_the_strokes() {
    let mut s = fixture();
    run(&mut s, "glyph.newGlyph", json!({"name": "one"}));
    add_polygon(&mut s, "one", &[(200, 0), (280, 0), (280, 700), (200, 700)]);
    let before = nodes(&s, "one");
    let out = run(&mut s, "glyph.addSubSuperscripts", json!({"glyphs": ["one"], "suffix": "sups", "feature": "sups"}));
    assert_eq!(out["created"], json!(["one.sups"]), "{out}");

    // 60 % high, raised 450 units, the 80-unit stem at 84.6 %: less than all of it, as 80 units are not thin.
    let sup = nodes(&s, "one.sups");
    let stem = sup[1].0 - sup[0].0;
    assert!(near(stem, 67.7, 1.0), "stem {stem}: {sup:?}");
    assert!(near(sup[0].1, 450.0, 1.0) && near(sup[2].1, 450.0 + 700.0 * 0.6, 1.0), "{sup:?}");
    assert_eq!(nodes(&s, "one"), before);
    assert!(feature(&s, "sups").contains("sub one by one.sups;"));

    // A subscript feature drops below the baseline by default; a second sups run repeats nothing.
    let sub = run(&mut s, "glyph.addSubSuperscripts", json!({"glyphs": ["one"], "suffix": ".subs", "feature": "subs"}));
    assert_eq!(sub["created"], json!(["one.subs"]), "{sub}");
    assert!(near(nodes(&s, "one.subs")[0].1, -150.0, 1.0));
    run(&mut s, "glyph.addSubSuperscripts", json!({"glyphs": ["one"], "suffix": "sups", "feature": "sups"}));
    assert_eq!(feature(&s, "sups").matches("sub one by one.sups;").count(), 1);
}

/// Old-style figures on two masters: `one` ends at its master's x-height, `six` ascends to 720.
#[test]
fn numerators_hang_from_the_flat_figures_of_each_master() {
    let mut s = fixture();
    s.edit("figures", |f| {
        f.add_glyph("one", vec![0x31], 300.0)?;
        f.add_glyph("six", vec![0x36], 300.0)?;
        Ok(())
    })
    .unwrap();
    add_polygon(&mut s, "one", &[(200, 0), (280, 0), (280, 500), (200, 500)]);
    add_polygon(&mut s, "six", &[(200, 0), (280, 0), (280, 720), (200, 720)]);
    let out = run(&mut s, "font.master.duplicate", json!({"masters": [0]}));
    let second = out["masters"][0]["id"].as_str().unwrap().to_string();
    s.edit("taller one", |f| {
        for layer in f.glyph_mut("one")?.layers.iter_mut().filter(|l| l.id == second) {
            for shape in &mut layer.shapes {
                if let Shape::Path(path) = shape {
                    path.nodes.iter_mut().filter(|n| n.y > 0.0).for_each(|n| n.y = 560.0);
                }
            }
        }
        Ok(())
    })
    .unwrap();
    let p = json!({"suffix": "numr", "feature": "numr"});
    run(&mut s, "glyph.addSubSuperscripts", p);

    let font = s.font().unwrap();
    let ends = |glyph: &str, master: &str| {
        let outline = font.outline(glyph, master).unwrap().bounding_box();
        (outline.y0, outline.y1)
    };
    for (master, top) in [(font.masters[0].id.as_str(), 500.0), (second.as_str(), 560.0)] {
        let (one, six) = (ends("one.numr", master), ends("six.numr", master));
        assert!(near(one.1, top, 1.0), "{master}: {one:?}");
        // One raise for all of a master's numerators: the taller figure starts no higher.
        assert!(near(six.0, top * 0.4, 1.0) && near(six.0, one.0, 1.0), "{master}: {one:?} {six:?}");
    }

    // A variant made on its own hangs from the same variant of one.
    s.edit("lining figures", |f| {
        f.add_glyph("one.lf", vec![], 300.0)?;
        f.add_glyph("six.lf", vec![], 300.0)?;
        Ok(())
    })
    .unwrap();
    add_polygon(&mut s, "one.lf", &[(200, 0), (280, 0), (280, 720), (200, 720)]);
    add_polygon(&mut s, "six.lf", &[(200, 0), (280, 0), (280, 720), (200, 720)]);
    let p = json!({"glyphs": ["six.lf"], "suffix": "numr", "feature": "numr"});
    run(&mut s, "glyph.addSubSuperscripts", p);
    let font = s.font().unwrap();
    let top = font.outline("six.lf.numr", &font.masters[0].id).unwrap().bounding_box().y1;
    assert!(near(top, 720.0, 1.0), "{top}");
}

/// Figures lower than the capitals: heavier stems grow into the copy, so numerators end where the figures end and
/// denominators are as high as they are.
#[test]
fn small_figures_keep_their_foot_and_top_when_their_stems_get_heavier() {
    let mut s = Session::with_document();
    // Upright and level strokes of 80 units.
    add_polygon(
        &mut s,
        "H",
        &[(0, 0), (80, 0), (80, 300), (520, 300), (520, 0), (600, 0), (600, 700), (520, 700), (520, 380), (80, 380), (80, 700), (0, 700)],
    );
    s.edit("figures", |f| {
        f.add_glyph("one", vec![0x31], 300.0)?;
        f.add_glyph("two", vec![0x32], 300.0)?;
        f.add_glyph("two.osf", vec![], 300.0)?;
        f.add_glyph("six", vec![0x36], 300.0)?;
        Ok(())
    })
    .unwrap();
    for (name, top) in [("one", 460), ("two.osf", 460), ("six", 720)] {
        add_polygon(&mut s, name, &[(200, 0), (280, 0), (280, top), (200, top)]);
    }
    for (tag, foot) in [("numr", 460.0 / 3.0), ("dnom", 0.0)] {
        let p = json!({"glyphs": ["one", "two.osf", "six"], "suffix": tag, "feature": tag, "scale": 2.0 / 3.0, "stemScale": 1.0});
        run(&mut s, "glyph.addSubSuperscripts", p);
        let font = s.font().unwrap();
        for (name, top) in [("one", 460.0), ("two.osf", 460.0), ("six", 720.0)] {
            let bounds = font.outline(&format!("{name}.{tag}"), &font.masters[0].id).unwrap().bounding_box();
            assert!(near(bounds.width(), 80.0, 1.5), "{name}.{tag}: {bounds:?}");
            assert!(near(bounds.y0, foot, 1.0) && near(bounds.y1, foot + top * 2.0 / 3.0, 1.0), "{name}.{tag}: {bounds:?}");
        }
    }
}

/// A font with superiors of its own: 50 % high, 60 % wide, strokes of 90 %, raised 300. A new superior takes all of it, a
/// new numerator all but the place, a new subscript nothing; what is asked for wins.
#[test]
fn new_small_figures_take_the_numbers_of_those_the_font_has() {
    // A box of 400 by 700 with upright strokes of 80 units and level ones of 60, and its counter.
    let ring = |s: &mut Session, name: &str, (w, h): (i32, i32), (v, l): (i32, i32), up: i32| {
        add_polygon(s, name, &[(0, up), (w, up), (w, up + h), (0, up + h)]);
        add_polygon(s, name, &[(v, up + l), (v, up + h - l), (w - v, up + h - l), (w - v, up + l)]);
    };
    let mut s = fixture();
    s.edit("figures", |f| {
        for (name, codes) in [("zero", vec![0x30]), ("eight", vec![0x38]), ("zero.sups", vec![])] {
            f.add_glyph(name, codes, 300.0)?;
        }
        Ok(())
    })
    .unwrap();
    ring(&mut s, "zero", (400, 700), (80, 60), 0);
    ring(&mut s, "eight", (400, 700), (80, 60), 0);
    ring(&mut s, "zero.sups", (240, 350), (72, 54), 300);

    // (foot, top, width, upright stroke, level stroke) of the copy of eight.
    let of = |s: &Session, name: &str| {
        let font = s.font().unwrap();
        let bounds = font.outline(name, &font.masters[0].id).unwrap().bounding_box();
        let layer = font.glyph(name).unwrap().layer(&font.masters[0].id).unwrap();
        let Some(Shape::Path(counter)) = layer.shapes.get(1) else { panic!("`{name}` has no counter") };
        let least = |of: fn(&glyphcraft_model::Node) -> f64| counter.nodes.iter().map(of).fold(f64::INFINITY, f64::min);
        [bounds.y0, bounds.y1, bounds.width(), least(|n| n.x) - bounds.x0, least(|n| n.y) - bounds.y0]
    };
    let cases = [
        ("sups", json!({}), [300.0, 650.0, 240.0, 72.0, 54.0]),
        ("numr", json!({}), [350.0, 700.0, 240.0, 72.0, 54.0]),
        ("subs", json!({}), [-150.0, 270.0, 260.0, 67.7, 48.3]),
        ("dnom", json!({"scale": 0.7, "stemScale": {"v": 1.0, "h": 0.9}, "shiftY": 10}), [10.0, 500.0, 280.0, 80.0, 54.0]),
    ];
    for (tag, asked, wanted) in cases {
        let mut p = json!({"glyphs": ["eight"], "suffix": tag, "feature": tag});
        p.as_object_mut().unwrap().extend(asked.as_object().unwrap().clone());
        run(&mut s, "glyph.addSubSuperscripts", p);
        let found = of(&s, &format!("eight.{tag}"));
        assert!(found.iter().zip(&wanted).all(|(a, b)| near(*a, *b, 2.0)), "{tag}: {found:?}, not {wanted:?}");
        // The next case finds only zero's again.
        run(&mut s, "glyph.removeGlyph", json!({"glyphs": [format!("eight.{tag}")]}));
    }
}

/// `two` is a component of `two.lf` on both masters, `one` is drawn: both superiors are drawn, equally high and with the same
/// share of the strokes, and what they were made from stays as it was.
#[test]
fn a_figure_built_of_its_lining_form_gets_a_superior_with_the_same_strokes_as_a_drawn_one() {
    let mut s = fixture();
    s.edit("figures", |f| {
        f.add_glyph("one", vec![0x31], 300.0)?;
        f.add_glyph("two", vec![0x32], 300.0)?;
        f.add_glyph("two.lf", vec![], 300.0)?;
        f.glyph_mut("two")?.layers[0].shapes.push(Shape::Component(Component::new("two.lf", 0.0, 0.0)));
        Ok(())
    })
    .unwrap();
    add_polygon(&mut s, "one", &[(200, 0), (280, 0), (280, 700), (200, 700)]);
    add_polygon(&mut s, "two.lf", &[(100, 0), (180, 0), (180, 700), (100, 700)]);
    run(&mut s, "font.master.duplicate", json!({"masters": [0]}));
    run(&mut s, "glyph.addSubSuperscripts", json!({"glyphs": ["one", "two"], "suffix": "sups", "feature": "sups"}));

    let font = s.font().unwrap();
    for master in font.masters.iter() {
        let [one, two] = ["one.sups", "two.sups"].map(|name| {
            let layer = font.glyph(name).unwrap().layer(&master.id).unwrap();
            assert!(matches!(layer.shapes.as_slice(), [Shape::Path(path)] if path.nodes.len() == 4), "{name}: {:?}", layer.shapes);
            font.outline(name, &master.id).unwrap().bounding_box()
        });
        assert!(near(two.width(), 67.7, 1.0) && near(two.width(), one.width(), 0.5), "{one:?} {two:?}");
        assert!(near(two.y0, one.y0, 0.5) && near(two.y1, one.y1, 0.5), "{one:?} {two:?}");
        let two = &font.glyph("two").unwrap().layer(&master.id).unwrap().shapes;
        assert!(matches!(two.as_slice(), [Shape::Component(c)] if c.glyph == "two.lf"));
    }
}

#[test]
fn a_composite_whose_base_cannot_be_made_is_skipped_and_a_disabled_feature_is_named() {
    let mut s = fixture();
    s.edit("accented", |f| {
        f.add_glyph("Iacute", vec![0xCD], 300.0)?;
        f.glyph_mut("Iacute")?.layers[0].shapes.push(Shape::Component(Component::new("I", 0.0, 0.0)));
        f.glyph_mut("I")?.layers.clear();
        std::sync::Arc::make_mut(&mut f.features).features.push(glyphcraft_model::Snippet {
            name: "smcp".into(),
            disabled: true,
            ..Default::default()
        });
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "glyph.addSmallCaps", json!({"glyphs": ["H", "I", "Iacute"]}));
    assert_eq!(out["glyphs"], json!(["h.sc"]), "{out}");
    let skipped = out["skipped"].as_array().unwrap();
    assert!(skipped.iter().any(|k| k["glyph"] == "Iacute" && k["reason"].as_str().unwrap().contains("i.sc")), "{out}");
    assert!(s.font().unwrap().glyph("iacute.sc").is_none());
    let smcp = out["features"].as_array().unwrap().iter().find(|f| f["tag"] == "smcp").unwrap();
    assert_eq!((smcp["action"].as_str(), smcp["disabled"].as_bool()), (Some("appended"), Some(true)));
    assert!(out["warnings"].to_string().contains("`smcp` is disabled"), "{out}");
}

/// No generator writes `test`, so its automatic entry stays as it was and the report does not call it regenerated.
#[test]
fn an_automatic_feature_that_cannot_be_regenerated_is_named() {
    let mut s = fixture();
    s.edit("automatic", |f| {
        for tag in ["test", "sups"] {
            std::sync::Arc::make_mut(&mut f.features).features.push(glyphcraft_model::Snippet {
                name: tag.into(),
                automatic: true,
                ..Default::default()
            });
        }
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "glyph.addSubSuperscripts", json!({"glyphs": ["H"], "suffix": "test", "feature": "test"}));
    assert_eq!(out["features"][0]["action"], "notRegenerated", "{out}");
    assert!(out["warnings"].to_string().contains("`test` was not regenerated"), "{out}");
    assert_eq!(feature(&s, "test"), "");
    let out = run(&mut s, "glyph.addSubSuperscripts", json!({"glyphs": ["H"], "suffix": "sups", "feature": "sups"}));
    assert_eq!(out["features"][0]["action"], "automatic", "{out}");
}

/// `i.sc` and `dotlessi.sc` both come from `I`; an accented small capital is built on `I`'s own one.
#[test]
fn a_component_points_at_the_small_cap_of_its_own_base() {
    let mut s = fixture();
    add_polygon(&mut s, "I", &[(0, 0), (80, 0), (80, 700), (0, 700)]);
    s.edit("accented", |f| {
        f.add_glyph("dotlessi", vec![0x131], 300.0)?;
        f.add_glyph("Iacute", vec![0xCD], 300.0)?;
        f.glyph_mut("Iacute")?.layers[0].shapes.push(Shape::Component(Component::new("I", 0.0, 0.0)));
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "glyph.addSmallCaps", json!({"glyphs": ["I", "i", "dotlessi", "Iacute"]}));
    assert_eq!(out["glyphs"], json!(["i.sc", "dotlessi.sc", "iacute.sc"]), "{out}");
    let font = s.font().unwrap();
    let shapes = &font.glyph("iacute.sc").unwrap().layer(&font.masters[0].id).unwrap().shapes;
    assert!(matches!(shapes.as_slice(), [Shape::Component(c)] if c.glyph == "i.sc"), "{shapes:?}");

    // A new one is in the kerning groups of the small capital it is built on; one that was there stays as it was.
    s.edit("groups", |f| {
        f.glyph_mut("i.sc")?.kern_groups.left = Some("i.sc".into());
        f.add_glyph("Igrave", vec![0xCC], 300.0)?;
        f.glyph_mut("Igrave")?.layers[0].shapes.push(Shape::Component(Component::new("I", 0.0, 0.0)));
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "glyph.addSmallCaps", json!({"glyphs": ["Iacute", "Igrave"]}));
    assert_eq!((&out["created"], &out["replaced"]), (&json!(["igrave.sc"]), &json!(["iacute.sc"])), "{out}");
    let group = |name: &str| s.font().unwrap().glyph(name).unwrap().kern_groups.left.clone();
    assert_eq!([group("igrave.sc"), group("iacute.sc")], [Some("i.sc".to_string()), None]);
}

/// The offsets of the glyph's components on the first master, and the layer's width.
fn placement(s: &Session, glyph: &str) -> (Vec<f64>, f64) {
    let font = s.font().unwrap();
    let g = font.glyph(glyph).unwrap_or_else(|| panic!("no glyph `{glyph}`"));
    let layer = g.layer(&font.masters[0].id).unwrap();
    let offsets = layer.shapes.iter().filter_map(|c| if let Shape::Component(c) = c { Some(c.affine().as_coeffs()[4]) } else { None });
    (offsets.collect(), layer.width)
}

/// Stems kept at their full width make `h.sc` 22 units wider than the scaling does (451, not 429).
#[test]
fn a_composite_takes_the_width_of_its_derived_base_and_its_accents_are_centred_again() {
    let mut s = fixture();
    s.edit("marks", |f| {
        f.glyph_mut("H")?.layers[0].width = 600.0;
        f.glyph_mut("H")?.layers[0].anchors.push(Anchor::new("top", 300.0, 700.0));
        f.add_glyph("mark", vec![], 0.0)?;
        f.glyph_mut("mark")?.layers[0].anchors.push(Anchor::new("_top", 0.0, 700.0));
        Ok(())
    })
    .unwrap();
    add_polygon(&mut s, "mark", &[(-50, 750), (50, 750), (50, 850), (-50, 850)]);

    let flipped = Transform::Decomposed { pos: (600.0, 0.0), scale: (-1.0, 1.0), angle: 0.0, slant: (0.0, 0.0) };
    let at = |glyph: &str, x: f64| Component::new(glyph, x, 0.0);
    // (glyph, character, aligned, components, their offsets after the run, width after it)
    let cases = [
        // Built on another composite of the run, and planned before it.
        ("Hdieresis", 0x1E26, false, vec![at("Hcircumflex", 0.0), at("mark", 300.0)], vec![0.0, 225.5], 451.0),
        // One accent in the middle, one near the right side.
        ("Hcircumflex", 0x124, false, vec![at("H", 0.0), at("mark", 300.0), at("mark", 540.0)], vec![0.0, 225.5, 407.0], 451.0),
        // Two bases side by side.
        ("Hbar", 0x126, false, vec![at("H", 0.0), at("H", 600.0), at("mark", 900.0)], vec![0.0, 451.0, 676.5], 902.0),
        ("Hbrevebelow", 0x1E2A, false, vec![Component { transform: flipped, ..at("H", 0.0) }, at("mark", 300.0)], vec![451.0, 225.5], 451.0),
        // Placed by its anchors, which have to follow the stems of the base.
        ("Hdotaccent", 0x1E22, true, vec![at("H", 0.0), at("mark", 300.0)], vec![0.0, 225.5], 451.0),
    ];
    s.edit("composites", |f| {
        for (name, unicode, aligned, parts, _, width) in &cases {
            f.add_glyph(name, vec![*unicode], if *width > 600.0 { 1200.0 } else { 600.0 })?;
            for part in parts {
                let mut part = part.clone();
                if !aligned {
                    part.info.alignment = Alignment::Disabled;
                }
                f.glyph_mut(name)?.layers[0].shapes.push(Shape::Component(part));
            }
        }
        Ok(())
    })
    .unwrap();

    // The composites come first, so the new glyphs are made in the order of `cases`.
    let glyphs: Vec<&str> = cases.iter().map(|c| c.0).chain(["H"]).collect();
    let out = run(&mut s, "glyph.addSmallCaps", json!({"glyphs": glyphs, "stemScale": {"v": 1.0}}));
    let created: Vec<String> = out["created"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect();
    assert_eq!(created.len(), cases.len() + 1, "{out}");
    let (_, base) = placement(&s, "h.sc");
    assert!(near(base, 451.0, 1.0), "h.sc is {base} wide");
    for ((_, _, _, _, offsets, width), wanted) in cases.iter().zip(&created) {
        let (got, got_width) = placement(&s, wanted);
        assert!(near(got_width, *width, 1.0), "{wanted}: width {got_width}, not {width}");
        assert!(got.len() == offsets.len() && got.iter().zip(offsets).all(|(a, b)| near(*a, *b, 1.0)), "{wanted}: {got:?}, not {offsets:?}");
    }
}

/// The master stands upright and Cyrillic leans 10 degrees: an accent of a Cyrillic letter is kept over the middle along
/// that lean, so it goes less far than the one of a Latin letter with the same drawing.
#[test]
fn an_accent_keeps_its_place_along_the_angle_of_its_letters_script() {
    let mut s = fixture();
    s.edit("mark", |f| Ok(f.add_glyph("mark", vec![], 0.0)?)).unwrap();
    add_polygon(&mut s, "mark", &[(-50, 750), (50, 750), (50, 850), (-50, 850)]);
    s.edit("two scripts", |f| {
        std::sync::Arc::make_mut(&mut f.info).params.set("italicAngle", Plist::String(Str::new("cyrillic: 10")));
        f.glyph_mut("H")?.layers[0].width = 600.0;
        let outline = f.glyph("H").unwrap().layers[0].shapes.clone();
        f.add_glyph("Ii-cy", vec![0x418], 600.0)?;
        f.glyph_mut("Ii-cy")?.layers[0].shapes = outline;
        for (name, unicode, base) in [("Hcircumflex", 0x124, "H"), ("Iishort-cy", 0x419, "Ii-cy")] {
            f.add_glyph(name, vec![unicode], 600.0)?;
            for mut part in [Component::new(base, 0.0, 0.0), Component::new("mark", 300.0, 0.0)] {
                part.info.alignment = Alignment::Disabled;
                f.glyph_mut(name)?.layers[0].shapes.push(Shape::Component(part));
            }
        }
        Ok(())
    })
    .unwrap();
    let glyphs = ["Hcircumflex", "Iishort-cy", "H", "Ii-cy"];
    let out = run(&mut s, "glyph.addSmallCaps", json!({"glyphs": glyphs, "stemScale": {"v": 1.0}}));
    let accent = |nth: usize| placement(&s, out["created"][nth].as_str().unwrap()).0[1];
    // The middle of the mark is 571 up after scaling, and the base grew from 429 to 452 units.
    let lean = 800.0 * 500.0 / 700.0 * 10f64.to_radians().tan();
    assert!(near(accent(0), 226.0, 1.0), "latin: {}", accent(0));
    assert!(near(accent(1), 226.0 - lean * (452.0 / 428.6 - 1.0), 1.0), "cyrillic: {}", accent(1));
}
