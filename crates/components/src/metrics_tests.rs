//! Derived metrics, offset keys and the re-alignment hook, on fonts built in code.

use std::sync::Arc;

use glyphcraft_model::plist::{Str, Value};
use glyphcraft_model::{
    AlignmentZone, ColorLabel, Component, Extra, Family, Font, Glyph, Guide, Hint, Layer, Master, MetricValue, NameParts, Path, PerAxis, Shape,
};

use crate::ComponentsError;
use crate::align_tests::{M, composite, drawn, font, letter_a, part, part_at, pos, top_mark, with_info};
use crate::metrics::{DerivedMetrics, changed_glyphs, derived_metrics, parse_offset, realign, realign_glyphs};
use crate::propagate::effective_anchors;

fn built_in() -> glyphcraft_glyphdata::GlyphData {
    glyphcraft_glyphdata::GlyphData::new().unwrap()
}

fn layer(f: &Font, glyph: &str) -> Layer {
    f.glyph(glyph).unwrap().layers[0].clone()
}

/// `A`, two top marks, `Aacute`, `Agrave` and `Aacute.ss01` (a single `Aacute` component), all
/// aligned.
fn accents() -> Font {
    let f = font(vec![
        letter_a(),
        top_mark("acutecomb"),
        top_mark("gravecomb"),
        composite("Aacute", vec![part("A"), part("acutecomb")]),
        composite("Agrave", vec![part("A"), part("gravecomb")]),
        composite("Aacute.ss01", vec![part("Aacute")]),
        drawn("B", 610.0, (60.0, 0.0, 560.0, 700.0), &[]),
    ]);
    let all: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).collect();
    realign_glyphs(f, &built_in(), &all).unwrap()
}

#[test]
fn offsets_parse_only_signed_numbers_after_an_equals_sign() {
    assert_eq!(parse_offset("=+18"), Some(18.0));
    assert_eq!(parse_offset("=-12"), Some(-12.0));
    assert_eq!(parse_offset(" = +2.5 "), Some(2.5));
    for other in ["=18", "+18", "=n+5", "=+", "=+inf", "=+NaN", "=+1e3", "=|", "", "=+-3"] {
        assert_eq!(parse_offset(other), None, "{other:?}");
    }
}

#[test]
fn offset_keys_shift_and_widen_an_aligned_composite() {
    let mut f = accents();
    {
        let mut g = f.glyphs.get_mut("Aacute").unwrap();
        g.info.metrics_keys.left = Some("=+20".into());
        g.layers[0].info.metrics_keys.right = Some("=-10".into());
    }
    let f = realign_glyphs(f, &built_in(), &["Aacute".to_string()]).unwrap();
    let l = layer(&f, "Aacute");
    assert_eq!(pos(&l, 0), (20.0, 0.0), "the left offset moves everything right");
    assert_eq!(pos(&l, 1), (320.0, 200.0));
    assert_eq!(l.width, 610.0, "600 + 20 - 10");
    let m = derived_metrics(&f, &built_in(), "Aacute", M).unwrap().unwrap();
    assert_eq!(m, DerivedMetrics { width: 610.0, lsb: Some(40.0), rsb: Some(10.0) });
}

#[test]
fn marks_attached_by_anchors_leave_the_sidebearings_alone() {
    let dotless = drawn("idotless", 200.0, (50.0, 0.0, 150.0, 500.0), &[("top", 100.0, 500.0)]);
    let macron = drawn("macroncomb", 0.0, (-150.0, 560.0, 150.0, 600.0), &[("_top", 0.0, 500.0)]);
    let f = font(vec![dotless, macron, composite("imacron", vec![part("idotless"), part("macroncomb")])]);
    let m = derived_metrics(&f, &built_in(), "imacron", M).unwrap().unwrap();
    assert_eq!(m, DerivedMetrics { width: 200.0, lsb: Some(50.0), rsb: Some(50.0) }, "the macron sticks out; the metrics ignore it");
    assert_eq!(derived_metrics(&f, &built_in(), "idotless", M).unwrap(), None, "a drawn glyph has no derived metrics");
}

#[test]
fn a_base_edit_moves_every_composite_and_its_metrics() {
    let old = accents();
    let mut new = old.clone();
    {
        let mut a = new.glyphs.get_mut("A").unwrap();
        let l = &mut a.layers[0];
        l.width = 650.0;
        l.anchors.iter_mut().filter(|an| an.name == "top").for_each(|an| an.x = 325.0);
    }
    let out = realign(&old, new, &built_in()).unwrap();
    assert_eq!(pos(&layer(&out, "Aacute"), 1), (325.0, 200.0));
    assert_eq!(pos(&layer(&out, "Agrave"), 1), (325.0, 200.0));
    assert_eq!(layer(&out, "Aacute").width, 650.0);
    assert_eq!(layer(&out, "Aacute.ss01").width, 650.0, "a composite of a composite follows too");
    assert!(Arc::ptr_eq(out.glyph("B").unwrap(), old.glyph("B").unwrap()), "unrelated glyphs stay shared");
}

#[test]
fn realign_gives_back_the_very_font_when_nothing_moves() {
    let old = accents();
    let mut new = old.clone();
    new.glyphs.get_mut("B").unwrap().layers[0].width = 620.0;
    let glyphs_before: Vec<_> = new.glyphs.as_arcs().to_vec();
    let out = realign(&old, new, &built_in()).unwrap();
    assert!(out.glyphs.as_arcs().iter().zip(&glyphs_before).all(|(a, b)| Arc::ptr_eq(a, b)));
    // Re-aligning an aligned font changes nothing either.
    let all: Vec<String> = out.glyphs.iter().map(|g| g.name.clone()).collect();
    let again = realign_glyphs(out.clone(), &built_in(), &all).unwrap();
    assert!(again.glyphs.as_arcs().iter().zip(out.glyphs.as_arcs()).all(|(a, b)| Arc::ptr_eq(a, b)));
}

#[test]
fn a_path_on_an_aligned_layer_stops_its_alignment() {
    let old = accents();
    let mut new = old.clone();
    new.glyphs.get_mut("Aacute").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
    let new = realign(&old, new, &built_in()).unwrap();
    let mut moved = new.clone();
    moved.glyphs.get_mut("A").unwrap().layers[0].width = 700.0;
    let out = realign(&new, moved, &built_in()).unwrap();
    let l = layer(&out, "Aacute");
    assert_eq!(l.width, 600.0, "the width stays");
    assert_eq!(pos(&l, 1), (300.0, 200.0), "the components keep their stored places");
    assert_eq!(layer(&out, "Agrave").width, 700.0, "a composite without a path follows");
}

#[test]
fn only_the_masters_an_edit_touched_are_realigned() {
    let mut f = accents();
    let mut second = f.masters[0].clone();
    second.id = "m02".into();
    Arc::make_mut(&mut f.masters).push(Master { name: "Bold".into(), ..second });
    for name in ["A", "acutecomb", "Aacute"] {
        let mut g = f.glyphs.get_mut(name).unwrap();
        let mut l = g.layers[0].clone();
        (l.id, l.master) = ("m02".into(), "m02".into());
        if name == "Aacute" {
            l.width = 999.0;
        }
        g.layers.push(l);
    }
    let mut new = f.clone();
    new.glyphs.get_mut("A").unwrap().layers[0].width = 640.0;
    let out = realign(&f, new, &built_in()).unwrap();
    let g = out.glyph("Aacute").unwrap();
    assert_eq!(g.layers[0].width, 640.0);
    assert_eq!(g.layers[1].width, 999.0, "the stale layer of the other master is left as stored");
}

#[test]
fn changed_glyphs_lists_changed_added_and_removed_glyphs() {
    let old = accents();
    let mut new = old.clone();
    new.glyphs.get_mut("Agrave").unwrap().layers[0].width = 5.0;
    new.glyphs.remove("B");
    new.glyphs.push(glyphcraft_model::Glyph::new("C"));
    assert_eq!(changed_glyphs(&old, &new), vec!["Agrave".to_string(), "C".into(), "B".into()]);
    assert!(changed_glyphs(&old, &old.clone()).is_empty());
    let mut off = old.clone();
    Arc::make_mut(&mut off.info).settings.disables_automatic_alignment = Some(true);
    assert_eq!(changed_glyphs(&old, &off).len(), old.glyphs.len(), "the font setting touches every glyph");
}

#[test]
fn locked_composites_keep_their_drawing() {
    let old = accents();
    let mut new = old.clone();
    new.glyphs.get_mut("Aacute").unwrap().info.locked = true;
    let old = realign(&old, new, &built_in()).unwrap();
    let mut new = old.clone();
    new.glyphs.get_mut("A").unwrap().layers[0].width = 700.0;
    let out = realign(&old, new, &built_in()).unwrap();
    assert_eq!(layer(&out, "Aacute").width, 600.0);
    assert_eq!(layer(&out, "Agrave").width, 700.0);
}

#[test]
fn glyphs_in_a_cycle_are_skipped_and_their_users_too() {
    let f = font(vec![
        composite("a", vec![part("b")]),
        composite("b", vec![part("a")]),
        composite("c", vec![part_at("a", 5.0, 0.0)]),
        letter_a(),
        top_mark("acutecomb"),
        composite("Aacute", vec![part("A"), part("acutecomb")]),
    ]);
    let names: Vec<String> = ["a", "A"].iter().map(|s| s.to_string()).collect();
    let out = realign_glyphs(f.clone(), &built_in(), &names).unwrap();
    for g in ["a", "b", "c"] {
        assert!(Arc::ptr_eq(out.glyph(g).unwrap(), f.glyph(g).unwrap()), "{g} is on or above a cycle");
    }
    assert_eq!(layer(&out, "Aacute").width, 600.0, "the rest of the font is aligned");
}

#[test]
fn a_composite_past_the_coordinate_limit_fails_the_realignment() {
    let old = font(vec![drawn("wide", 400_000.0, (0.0, 0.0, 10.0, 10.0), &[]), composite("twice", vec![part("wide"), part("wide")])]);
    let mut new = old.clone();
    new.glyphs.get_mut("wide").unwrap().layers[0].width = 600_000.0;
    assert!(matches!(realign(&old, new, &built_in()), Err(ComponentsError::BadPlacement { .. })));
}

#[test]
fn turning_the_alignment_setting_off_realigns_what_changed_meanwhile() {
    let aligned = accents();
    let mut on = aligned.clone();
    Arc::make_mut(&mut on.info).settings.disables_automatic_alignment = Some(true);
    let on = realign(&aligned, on, &built_in()).unwrap();
    let mut edited = on.clone();
    edited.glyphs.get_mut("A").unwrap().layers[0].width = 650.0;
    let edited = realign(&on, edited, &built_in()).unwrap();
    assert_eq!(layer(&edited, "Aacute").width, 600.0, "the setting stops alignment");
    let mut off = edited.clone();
    Arc::make_mut(&mut off.info).settings.disables_automatic_alignment = None;
    let out = realign(&edited, off, &built_in()).unwrap();
    assert_eq!(layer(&out, "Aacute").width, 650.0, "turning it off realigns the composites");
    assert_eq!(layer(&out, "Aacute.ss01").width, 650.0);
}

#[test]
fn a_dependent_past_a_limit_is_skipped_and_the_rest_follow() {
    let names: Vec<String> = (0..=crate::MAX_LAYER_ANCHORS).map(|i| format!("x{i}")).collect();
    let anchors: Vec<(&str, f64, f64)> = names.iter().map(|n| (n.as_str(), 0.0, 0.0)).collect();
    let mut f = accents();
    f.glyphs.push(drawn("many", 100.0, (0.0, 0.0, 100.0, 100.0), &anchors));
    f.glyphs.push(composite("Amany", vec![part("A"), part_at("many", 5.0, 0.0)]));
    let mut new = f.clone();
    new.glyphs.get_mut("A").unwrap().layers[0].width = 650.0;
    let out = realign(&f, new, &built_in()).unwrap();
    assert_eq!(layer(&out, "Aacute").width, 650.0, "the edit goes through and the other composites follow");
    assert_eq!(layer(&out, "Amany"), layer(&f, "Amany"), "the layer past the anchor limit keeps what it stored");
}

#[test]
fn a_component_pinned_to_another_master_follows_that_master() {
    let mut f = accents();
    let mut second = f.masters[0].clone();
    second.id = "m02".into();
    Arc::make_mut(&mut f.masters).push(Master { name: "Bold".into(), ..second });
    {
        let mut a = f.glyphs.get_mut("A").unwrap();
        let mut l = a.layers[0].clone();
        (l.id, l.master, l.width) = ("m02".into(), "m02".into(), 700.0);
        l.anchors.iter_mut().filter(|an| an.name == "top").for_each(|an| an.x = 350.0);
        a.layers.push(l);
    }
    let info = glyphcraft_model::ComponentInfo { master_id: Some("m02".into()), ..Default::default() };
    f.glyphs.push(composite("Apinned", vec![with_info(part("A"), info), part("acutecomb")]));
    let all: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).collect();
    let f = realign_glyphs(f, &built_in(), &all).unwrap();
    assert_eq!(pos(&layer(&f, "Apinned"), 1), (350.0, 200.0), "the mark sits on the pinned master's top");
    let top = |f: &Font| effective_anchors(f, "Apinned", M).unwrap().into_iter().find(|a| a.name == "top").map(|a| a.x);
    assert_eq!(top(&f), Some(350.0), "propagation reads the pinned master's layer too");

    let mut new = f.clone();
    {
        let mut a = new.glyphs.get_mut("A").unwrap();
        a.layers[1].width = 720.0;
        a.layers[1].anchors.iter_mut().filter(|an| an.name == "top").for_each(|an| an.x = 360.0);
    }
    let out = realign(&f, new, &built_in()).unwrap();
    let l = layer(&out, "Apinned");
    assert_eq!((l.width, pos(&l, 1)), (720.0, (360.0, 200.0)), "an edit of the pinned master moves the composite on its own master");
    assert_eq!(layer(&out, "Aacute").width, 600.0, "composites reading their own master stay");
}

#[test]
fn an_edit_on_a_pinned_master_moves_only_the_layers_that_pin_it() {
    let mut f = accents();
    let mut second = f.masters[0].clone();
    second.id = "m02".into();
    Arc::make_mut(&mut f.masters).push(Master { name: "Bold".into(), ..second });
    {
        let mut a = f.glyphs.get_mut("A").unwrap();
        let mut l = a.layers[0].clone();
        (l.id, l.master, l.width) = ("m02".into(), "m02".into(), 700.0);
        a.layers.push(l);
    }
    let info = glyphcraft_model::ComponentInfo { master_id: Some("m02".into()), ..Default::default() };
    f.glyphs.push(composite("Apinned", vec![with_info(part("A"), info), part("acutecomb")]));
    f.glyphs.push(composite("Apinned.ss01", vec![part("Apinned")]));
    let all: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).collect();
    let mut f = realign_glyphs(f, &built_in(), &all).unwrap();
    f.glyphs.get_mut("Aacute").unwrap().layers[0].width = 999.0;

    let mut new = f.clone();
    new.glyphs.get_mut("A").unwrap().layers[1].width = 720.0;
    let out = realign(&f, new, &built_in()).unwrap();
    assert_eq!(layer(&out, "Apinned").width, 720.0, "the layer pinned to the edited master follows it");
    assert_eq!(layer(&out, "Apinned.ss01").width, 720.0, "a composite built on the pinned layer follows too");
    assert_eq!(layer(&out, "Aacute").width, 999.0, "a layer reading its own master keeps its stale width");
}

/// Re-alignment keeps an index of each glyph's users between edits and updates it from the
/// glyphs that differ: a glyph that gains a component of `A` follows the next edit of `A`, and
/// one that lost its components no longer does.
#[test]
fn the_kept_users_index_follows_components_added_and_removed() {
    let mut glyphs = vec![
        letter_a(),
        top_mark("acutecomb"),
        composite("Aacute", vec![part("A"), part("acutecomb")]),
        drawn("B", 610.0, (60.0, 0.0, 560.0, 700.0), &[]),
    ];
    // Enough other glyphs that a few changes update the kept index instead of rebuilding it.
    glyphs.extend((0..20).map(|i| drawn(&format!("x{i}"), 500.0, (0.0, 0.0, 500.0, 500.0), &[])));
    let all: Vec<String> = glyphs.iter().map(|g| g.name.clone()).collect();
    let start = realign_glyphs(font(glyphs), &built_in(), &all).unwrap();
    let widen = |f: &Font, w: f64| {
        let mut new = f.clone();
        new.glyphs.get_mut("A").unwrap().layers[0].width = w;
        realign(f, new, &built_in()).unwrap()
    };
    let first = widen(&start, 650.0);
    assert_eq!(layer(&first, "Aacute").width, 650.0);

    let mut swapped = first.clone();
    swapped.glyphs.get_mut("B").unwrap().layers[0].shapes = vec![Shape::Component(part("A"))];
    swapped.glyphs.get_mut("Aacute").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0))];
    let second = realign(&first, swapped, &built_in()).unwrap();
    assert_eq!(layer(&second, "B").width, 650.0, "the new composite is aligned");

    let third = widen(&second, 700.0);
    assert_eq!(layer(&third, "B").width, 700.0, "a glyph that gained a component of A follows A");
    assert_eq!(layer(&third, "Aacute").width, 650.0, "a glyph that lost its components keeps its width");
    assert!(Arc::ptr_eq(third.glyph("Aacute").unwrap(), second.glyph("Aacute").unwrap()));
}

/// [`accents`] on two masters, `m01` and `m02`, with `Agrave` placed otherwise than alignment would on both.
fn placed_by_hand() -> Font {
    let mut f = accents();
    let mut second = f.masters[0].clone();
    (second.id, second.name) = ("m02".into(), "Bold".into());
    Arc::make_mut(&mut f.masters).push(second);
    for name in f.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
        let mut g = f.glyphs.get_mut(&name).unwrap();
        if name == "Agrave" {
            (g.layers[0].width, g.layers[0].shapes[1]) = (777.0, Shape::Component(part_at("gravecomb", 33.0, -40.0)));
        }
        let mut l = g.layers[0].clone();
        (l.id, l.master) = ("m02".into(), "m02".into());
        g.layers.push(l);
    }
    f
}

/// Whether every drawing of `out` is the very one of `new`.
fn nothing_moved(new: &Font, out: &Font) -> bool {
    new.glyphs.iter().zip(out.glyphs.iter()).all(|(a, b)| Arc::ptr_eq(a, b))
}

/// Of a master alignment reads where it is, for intermediate layers alone: no field of one moves a part of a font that
/// has none, and neither does the order of the masters.
#[test]
fn a_change_of_a_master_moves_no_part_placed_by_hand() {
    type Change = fn(&mut Master);
    let changes: [(&str, Change); 14] = [
        ("name", |m| m.name = "Other".into()),
        ("icon", |m| m.icon = Some("Light".into())),
        ("visible", |m| m.visible = !m.visible),
        ("name parts", |m| m.name_parts = NameParts { weight: Some("Heavy".into()), ..NameParts::default() }),
        ("stems", |m| m.stem_values = glyphcraft_model::Keyed::as_read(vec![88.0])),
        ("numbers", |m| m.number_values = glyphcraft_model::Keyed::as_read(vec![7.0])),
        ("zones", |m| m.zones = vec![AlignmentZone { pos: 500.0, size: 12.0 }]),
        ("guides", |m| m.guides = vec![Guide { y: 123.0, ..Guide::default() }]),
        ("metrics, the angle among them", |m| m.metric_values = glyphcraft_model::Keyed::as_read(vec![MetricValue { pos: 12.0, over: 3.0 }; 8])),
        ("parameters", |m| m.params.set("typoAscender", Value::String(Str::new("751")))),
        ("user data", |m| {
            m.user_data.0.insert("com.example", Value::Bool(true));
        }),
        ("records of the file", |m| {
            let mut extra = Extra::new();
            extra.insert(Family::Ufo, "kept", Value::Bool(true));
            m.extra = extra;
        }),
        ("location", |m| m.location = PerAxis::as_read(vec![640.0])),
        ("names", |m| m.properties.set("familyNames", "Other", false)),
    ];
    let old = placed_by_hand();
    for (what, change) in changes {
        let mut new = old.clone();
        change(&mut Arc::make_mut(&mut new.masters)[0]);
        assert!(nothing_moved(&new, &realign(&old, new.clone(), &built_in()).unwrap()), "{what}");
    }
    let mut new = old.clone();
    Arc::make_mut(&mut new.masters).swap(0, 1);
    assert!(nothing_moved(&new, &realign(&old, new.clone(), &built_in()).unwrap()), "the order");
}

/// What a glyph or a layer holds beside its drawing moves no part, on the composite itself, its base or its mark. What
/// alignment does read of them moves it.
#[test]
fn notes_colors_guides_and_hints_move_no_part() {
    type Change = fn(&mut Glyph);
    let still: [(&str, Change); 6] = [
        ("note", |g| g.info.note = "x".into()),
        ("last change", |g| g.info.last_change = Some("2026-12-24 08:00:00 +0000".into())),
        ("color", |g| g.info.color = Some(ColorLabel::Index(3))),
        ("export", |g| g.export = false),
        ("guides", |g| g.layers[0].info.guides.push(Guide { y: 10.0, ..Guide::default() })),
        ("hints", |g| g.layers[0].info.hints.push(Hint::new(Family::Glyphs, Value::Bool(true)))),
    ];
    let moving: [(&str, Change); 3] = [
        ("width", |g| g.layers[0].width += 10.0),
        ("offset key", |g| g.info.metrics_keys.left = Some("=+20".into())),
        ("category", |g| g.info.category = Some("Number".into())),
    ];
    let old = placed_by_hand();
    for (changes, moves) in [(&still[..], false), (&moving[..], true)] {
        for (what, change) in changes {
            for glyph in ["Agrave", "A", "gravecomb"] {
                let mut new = old.clone();
                change(&mut new.glyphs.get_mut(glyph).unwrap());
                let out = realign(&old, new.clone(), &built_in()).unwrap();
                assert_eq!(!nothing_moved(&new, &out), moves, "{what} of {glyph}");
            }
        }
    }
}

/// A layer that is added to a glyph, changed, moved among the others or taken away moves no other layer of it, nor the
/// composites that read another layer. A composite follows the one it reads.
#[test]
fn a_layer_moves_only_itself_and_what_reads_it() {
    type Change = fn(&mut Glyph);
    fn copy(g: &mut Glyph, id: &str) {
        let mut l = g.layers[0].clone();
        l.id = id.into();
        g.layers.push(l);
    }
    let mut old = placed_by_hand();
    for name in ["Agrave", "A"] {
        copy(&mut old.glyphs.get_mut(name).unwrap(), "kept");
    }
    let changes: [(&str, Change); 4] = [
        ("added", |g| copy(g, "new")),
        ("changed", |g| g.layers[2].width += 10.0),
        ("moved", |g| g.layers.swap(0, 2)),
        ("taken away", |g| {
            g.layers.remove(2);
        }),
    ];
    let find = |f: &Font, id: &str| f.glyph("Agrave").unwrap().layers.iter().find(|l| l.id == id).unwrap().clone();
    for (what, change) in changes {
        for glyph in ["Agrave", "A"] {
            let mut new = old.clone();
            change(&mut new.glyphs.get_mut(glyph).unwrap());
            let out = realign(&old, new, &built_in()).unwrap();
            for id in ["m01", "m02"] {
                assert_eq!(find(&out, id), find(&old, id), "{what} in {glyph}: {id}");
            }
        }
    }
    let mut new = old.clone();
    new.glyphs.get_mut("A").unwrap().layers[2].width = 650.0;
    assert_eq!(find(&realign(&old, new, &built_in()).unwrap(), "kept").width, 650.0, "a component reads the layer with the same id");
}

/// A locked composite keeps its drawing, and what is built on it follows its base all the same.
#[test]
fn a_composite_of_a_locked_one_follows_the_base() {
    let mut old = accents();
    old.glyphs.get_mut("Aacute").unwrap().info.locked = true;
    old.glyphs.get_mut("Aacute.ss01").unwrap().layers[0].width = 1.0;
    let mut new = old.clone();
    new.glyphs.get_mut("A").unwrap().layers[0].width = 700.0;
    let out = realign(&old, new, &built_in()).unwrap();
    assert_eq!((layer(&out, "Aacute").width, layer(&out, "Aacute.ss01").width), (600.0, 600.0));
}

/// A master that comes or goes with its layers leaves the parts on the others; a component that was pinned to a layer
/// that went follows the one it reads now.
#[test]
fn a_master_that_comes_or_goes_moves_only_what_read_it() {
    let two = placed_by_hand();
    let mut three = two.clone();
    let mut third = three.masters[0].clone();
    third.id = "m03".into();
    Arc::make_mut(&mut three.masters).push(third);
    for name in three.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
        let mut g = three.glyphs.get_mut(&name).unwrap();
        let mut l = g.layers[0].clone();
        (l.id, l.master) = ("m03".into(), "m03".into());
        if name == "A" {
            l.width = 700.0;
        }
        g.layers.push(l);
    }
    let width = |f: &Font, glyph: &str, id: &str| f.glyph(glyph).unwrap().layers.iter().find(|l| l.id == id).unwrap().width;
    let mut f = realign(&two, three, &built_in()).unwrap();
    assert_eq!((width(&f, "Agrave", "m01"), width(&f, "Agrave", "m02"), width(&f, "Agrave", "m03")), (777.0, 777.0, 700.0), "added");

    let info = glyphcraft_model::ComponentInfo { master_id: Some("m03".into()), ..Default::default() };
    let pinned: Component = with_info(part("A"), info);
    let mut g = composite("Apinned", vec![pinned]);
    g.layers[0].width = 700.0;
    f.glyphs.push(g);
    let mut fewer = f.clone();
    Arc::make_mut(&mut fewer.masters).retain(|m| m.id != "m03");
    for name in fewer.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
        fewer.glyphs.get_mut(&name).unwrap().layers.retain(|l| l.master != "m03");
    }
    let out = realign(&f, fewer, &built_in()).unwrap();
    assert_eq!((width(&out, "Agrave", "m01"), width(&out, "Agrave", "m02")), (777.0, 777.0), "removed");
    assert_eq!(width(&out, "Apinned", "m01"), 600.0, "the pinned component reads its own master now");
}

/// On two masters: a letter placed by hand in a forced ring, `A.loose` whose first letter a ring placed by hand
/// releases, and a composite of each.
fn mixed() -> Font {
    use glyphcraft_model::{Alignment, ComponentInfo};
    let at = |c: Component, alignment| with_info(c, ComponentInfo { alignment, ..Default::default() });
    let mut f = font(vec![
        letter_a(),
        drawn("ring", 1000.0, (10.0, 0.0, 990.0, 900.0), &[]),
        composite("A.circled", vec![at(part("ring"), Alignment::Forced), at(part_at("A", 200.0, 0.0), Alignment::Disabled)]),
        composite("A.circled.ss01", vec![part("A.circled")]),
        composite("A.loose", vec![part_at("A", 7.0, 0.0), at(part_at("ring", 300.0, 0.0), Alignment::Disabled)]),
        composite("A.loose.ss01", vec![part("A.loose")]),
    ]);
    f.glyphs.get_mut("A.loose").unwrap().layers[0].width = 777.0;
    // The glyph data has it as a symbol, and a symbol alone on its layer gives no width.
    f.glyphs.get_mut("A.circled").unwrap().info.category = Some("Letter".into());
    let all: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).collect();
    let mut f = realign_glyphs(f, &built_in(), &all).unwrap();
    let mut second = f.masters[0].clone();
    (second.id, second.name) = ("m02".into(), "Bold".into());
    Arc::make_mut(&mut f.masters).push(second);
    for name in all {
        let mut g = f.glyphs.get_mut(&name).unwrap();
        let mut l = g.layers[0].clone();
        (l.id, l.master) = ("m02".into(), "m02".into());
        g.layers.push(l);
    }
    f
}

#[test]
fn an_edit_of_a_base_reaches_a_mixed_composite_only_through_its_row() {
    let f = mixed();
    let widths = |f: &Font, glyph: &str| f.glyph(glyph).unwrap().layers.iter().map(|l| l.width).collect::<Vec<_>>();
    assert_eq!((widths(&f, "A.circled"), widths(&f, "A.circled.ss01")), (vec![1000.0; 2], vec![1000.0; 2]));
    assert_eq!((widths(&f, "A.loose"), widths(&f, "A.loose.ss01")), (vec![777.0; 2], vec![777.0; 2]), "a composite takes the width a person set");

    let wider = |glyph: &str| {
        let mut new = f.clone();
        new.glyphs.get_mut(glyph).unwrap().layers[0].width += 50.0;
        realign(&f, new, &built_in()).unwrap()
    };
    let out = wider("A");
    for name in ["A.circled", "A.circled.ss01", "A.loose", "A.loose.ss01"] {
        assert!(Arc::ptr_eq(out.glyph(name).unwrap(), f.glyph(name).unwrap()), "{name}: the width of the letter is not its own");
    }
    let out = wider("ring");
    assert_eq!(widths(&out, "A.circled"), [1050.0, 1000.0], "on the master of the edit alone");
    assert_eq!(widths(&out, "A.circled.ss01"), [1050.0, 1000.0]);
    assert_eq!(pos(&layer(&out, "A.circled"), 1), (200.0, 0.0));
    assert!(Arc::ptr_eq(out.glyph("A.loose").unwrap(), f.glyph("A.loose").unwrap()));
}
