#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::{Str, Value};
use glyphcraft_model::{Alignment, Component, Font, Layer, Node, NodeKind, Param, Path, PerAxis, Shape};

use crate::*;

/// Two masters; outlines on `m01` (with `n` shifted on `m02`):
/// n: L50 R70 (w500) · o: L40 R50 (w500) · H: a triangle, L0 R100 at its bounds and L100 R200 at
/// y=350 · ka: L10 · ka-deva: L30 · koKai-thai: L20 · hyphen: L45 · n.alt: a component of n.
fn font() -> Font {
    let mut f = Font::new("Test");
    for name in ["ka", "ka-deva", "koKai-thai", "hyphen", "n.alt"] {
        f.add_glyph(name, vec![], 600.0).unwrap();
    }
    let mut bold = f.masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    Arc::make_mut(&mut f.masters).push(bold);
    let set = |f: &mut Font, name: &str, width: f64, shape: Shape| {
        let mut g = f.glyph_mut(name).unwrap();
        g.layers.retain(|l| l.master == "m01");
        g.layers[0].width = width;
        g.layers[0].shapes = vec![shape];
        let mut second = g.layers[0].clone();
        second.id = "m02".into();
        second.master = "m02".into();
        g.layers.push(second);
    };
    set(&mut f, "n", 500.0, Shape::Path(Path::rect(50.0, 0.0, 430.0, 500.0)));
    set(&mut f, "o", 500.0, Shape::Path(Path::rect(40.0, 0.0, 450.0, 500.0)));
    let tri =
        Path::new(true, vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(400.0, 0.0, NodeKind::Line), Node::new(200.0, 700.0, NodeKind::Line)]);
    set(&mut f, "H", 500.0, Shape::Path(tri));
    set(&mut f, "ka", 200.0, Shape::Path(Path::rect(10.0, 0.0, 110.0, 100.0)));
    set(&mut f, "ka-deva", 400.0, Shape::Path(Path::rect(30.0, 0.0, 330.0, 100.0)));
    set(&mut f, "koKai-thai", 300.0, Shape::Path(Path::rect(20.0, 0.0, 220.0, 100.0)));
    set(&mut f, "hyphen", 300.0, Shape::Path(Path::rect(45.0, 200.0, 255.0, 260.0)));
    set(&mut f, "n.alt", 500.0, Shape::Component(Component::new("n", 0.0, 0.0)));
    for g in f.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
        let mut g = f.glyph_mut(&g).unwrap();
        if !g.layers.iter().any(|l| l.id == "m02") {
            let w = g.layers[0].width;
            g.layers.push(Layer::new("m02", w));
        }
    }
    f.glyph_mut("n").unwrap().layers[1].shapes = vec![Shape::Path(Path::rect(60.0, 0.0, 430.0, 500.0))];
    f
}

fn key(f: &Font, text: &str, field: Field) -> Key {
    match parse_field(text, field, |n| f.glyph(n).is_some()).unwrap() {
        Entry::Key(k) => k,
        Entry::Number(n) => panic!("{text} is the number {n}"),
    }
}

/// The built-in glyph data.
fn data() -> GlyphData {
    GlyphData::new().unwrap()
}

/// `text` evaluated in `field` of `o` on the first master.
fn eval(f: &Font, text: &str, field: Field) -> Result<f64, EvalError> {
    evaluate_key(f, &data(), "o", "m01", field, &key(f, text, field))
}

fn set_glyph_key(f: &mut Font, glyph: &str, field: Field, text: &str) {
    let mut g = f.glyph_mut(glyph).unwrap();
    let keys = &mut g.info.metrics_keys;
    *match field {
        Field::Left => &mut keys.left,
        Field::Right => &mut keys.right,
        Field::Width => &mut keys.width,
        Field::Top => &mut keys.top,
        Field::Bottom => &mut keys.bottom,
        Field::VertWidth => &mut keys.vert_width,
        Field::VertOrigin => &mut keys.vert_origin,
    } = Some(text.into());
}

/// The vertical width and origin take keys like the width: a glyph name, a constant or a
/// calculation, no `|` and no `@`. A stale vertical-width key is found by the scan, and the
/// metric with nothing stored is the master's ascender to descender.
#[test]
fn vertical_width_and_origin_keys_evaluate_and_scan() {
    let mut f = font();
    {
        let mut g = f.glyph_mut("n").unwrap();
        g.layers[0].info.vert_width = Some(900.0);
        g.layers[0].info.vert_origin = Some(-20.0);
    }
    assert_eq!(eval(&f, "n", Field::VertWidth), Ok(900.0));
    assert_eq!(eval(&f, "=n+100", Field::VertWidth), Ok(1000.0));
    assert_eq!(eval(&f, "=n", Field::VertOrigin), Ok(-20.0));
    assert_eq!(eval(&f, "=-30", Field::VertOrigin), Ok(-30.0));
    assert!(matches!(eval(&f, "=n*100", Field::VertWidth), Err(EvalError::OutOfRange { .. })));
    let exists = |n: &str| f.glyph(n).is_some();
    for field in [Field::VertWidth, Field::VertOrigin] {
        for text in ["=|n", "=|", "=n@10"] {
            let e = parse_field(text, field, exists).unwrap_err();
            assert!(matches!(e.kind, KeyErrorKind::NotInField { .. }), "{text} in {field:?}: {e}");
        }
    }
    let o = f.glyph("o").unwrap();
    let m = &f.masters[0];
    let upm = f64::from(f.units_per_em);
    let default = f.metric_pos(m, glyphcraft_model::metric::ASCENDER, upm * 0.8) - f.metric_pos(m, glyphcraft_model::metric::DESCENDER, -upm * 0.2);
    assert_eq!(metric(&f, &o.layers[0], Field::VertWidth), Ok(Some(default)));
    assert_eq!(metric(&f, &o.layers[0], Field::VertOrigin), Ok(Some(0.0)));
    assert_ne!(default, 900.0, "the fixture's default must differ from n's vertical width");
    set_glyph_key(&mut f, "o", Field::VertWidth, "n");
    let all = scan(&f, &data());
    let found: Vec<&Finding> = all.iter().filter(|x| x.glyph == "o" && x.layer == "m01").collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].field, Field::VertWidth);
    assert_eq!(found[0].problem, Problem::OutOfSync { value: 900.0, actual: default });
    f.glyph_mut("o").unwrap().layers[0].info.vert_width = Some(900.0);
    assert!(scan(&f, &data()).iter().all(|x| !(x.glyph == "o" && x.layer == "m01")), "an updated vertical width is in sync");
}

#[test]
fn every_documented_form_evaluates_and_keeps_its_text() {
    let f = font();
    use Field::*;
    let cases: &[(&str, Field, f64, &str)] = &[
        ("n", Left, 50.0, "n"),
        ("n", Width, 500.0, "n"),
        ("=n", Left, 50.0, "=n"),
        ("= n + 8", Left, 58.0, "=n+8"),
        ("=n-8", Left, 42.0, "=n-8"),
        ("=n*1.5", Left, 75.0, "=n*1.5"),
        ("=hyphen/2", Left, 23.0, "=hyphen/2"), // 22.5 rounds up
        ("=n/2", Width, 250.0, "=n/2"),
        ("=64", Left, 64.0, "=64"),
        ("=|n", Right, 50.0, "=|n"),
        ("=|n", Left, 70.0, "=|n"),
        ("=|", Left, 50.0, "=|"),
        ("==n", Left, 50.0, "==n"),
        ("=H@350", Left, 100.0, "=H@350"),
        ("=H@350", Right, 200.0, "=H@350"),
        ("=H@800", Left, 0.0, "=H@800"), // no crossing: the bounds
        ("=H+8@350", Left, 108.0, "=H+8@350"),
        ("=+18", Left, 18.0, "=+18"),
        ("=-12", Left, -12.0, "=-12"),
        ("=|n*0.5", Right, 25.0, "=|n*0.5"),
        ("=n", Top, 300.0, "=n"),
        ("=n", Bottom, 200.0, "=n"),
    ];
    for &(text, field, want, display) in cases {
        let k = key(&f, text, field);
        assert_eq!(evaluate_key(&f, &data(), "o", "m01", field, &k), Ok(want), "{text} in {field:?}");
        assert_eq!(k.display(), display, "{text}");
        let again = parse_stored(&k.stored(), k.scope, field, |n| f.glyph(n).is_some()).unwrap();
        assert_eq!(again, k, "{text} reads back from its stored form");
    }
    assert_eq!(key(&f, "==n", Left).scope, Scope::Local);
    assert_eq!(key(&f, "==n", Left).stored(), "=n");
    assert_eq!(parse_field("-20", Left, |_| true), Ok(Entry::Number(-20.0)));
    // Halves round up, also below zero.
    assert_eq!(parse_field("=hyphen/-2", Left, |n| f.glyph(n).is_some()).map_err(|e| (e.kind, e.pos)), Err((KeyErrorKind::ExpectedNumber, 8)));
    assert_eq!(eval(&f, "=hyphen-55.5", Left), Ok(-10.0));
}

#[test]
fn fields_refuse_forms_they_do_not_take_and_results_out_of_range() {
    let f = font();
    let exists = |n: &str| f.glyph(n).is_some();
    for (text, field) in [("=|n", Field::Width), ("=|", Field::Width), ("=n@10", Field::Width), ("=n@10", Field::Top)] {
        let e = parse_field(text, field, exists).unwrap_err();
        assert!(matches!(e.kind, KeyErrorKind::NotInField { .. }), "{text}: {e}");
    }
    for (text, kind) in [
        ("=n+1+2", KeyErrorKind::TwoOperations),
        ("=(n+1)", KeyErrorKind::Unexpected('(')),
        ("=n@5+1", KeyErrorKind::Unexpected('+')),
        ("=", KeyErrorKind::ExpectedName),
        ("=n+", KeyErrorKind::ExpectedNumber),
        ("=n*99999999", KeyErrorKind::NumberTooLarge),
    ] {
        assert_eq!(parse_field(text, Field::Left, exists).map_err(|e| e.kind), Err(kind), "{text}");
    }
    assert!(matches!(eval(&f, "=n*200", Field::Width), Err(EvalError::OutOfRange { .. })));
    assert!(matches!(eval(&f, "=n-40000", Field::Left), Err(EvalError::OutOfRange { .. })));
    assert_eq!(eval(&f, "=n/0", Field::Left), Err(EvalError::DivisionByZero));
}

#[test]
fn hyphenated_names_take_the_longest_glyph_name() {
    let f = font();
    // `ka` exists too; the longer name wins.
    assert_eq!(eval(&f, "=ka-deva/2", Field::Left), Ok(15.0));
    assert_eq!(eval(&f, "ka-deva", Field::Left), Ok(30.0));
    // No shorter glyph `koKai`.
    assert_eq!(eval(&f, "=koKai-thai-5", Field::Left), Ok(15.0));
    assert_eq!(eval(&f, "=ka-5", Field::Left), Ok(5.0));
    // Without `=` the whole text is one name.
    assert_eq!(eval(&f, "ka-5", Field::Left), Err(EvalError::Unlinked("ka-5".into())));
    assert_eq!(eval(&f, "=xa-deva-5", Field::Left), Err(EvalError::Unlinked("xa-deva".into())));
    assert_eq!(eval(&f, "=zz+5", Field::Left), Err(EvalError::Unlinked("zz".into())));
}

#[test]
fn stored_keys_local_wins_and_layers_read_their_own_master() {
    let mut f = font();
    set_glyph_key(&mut f, "o", Field::Left, "=n");
    assert_eq!(evaluate(&f, &data(), "o", "m01", Field::Left), Ok(Some(50.0)));
    assert_eq!(evaluate(&f, &data(), "o", "m02", Field::Left), Ok(Some(60.0)));
    assert_eq!(evaluate(&f, &data(), "o", "m01", Field::Right), Ok(None));
    f.glyph_mut("o").unwrap().layers[1].info.metrics_keys.left = Some("n".into());
    {
        let g = f.glyph("o").unwrap();
        assert_eq!(effective_key(g, &g.layers[1], Field::Left), Some((Scope::Local, "n")));
    }
    f.glyph_mut("o").unwrap().layers[1].info.metrics_keys.left = Some("=n+5".into());
    assert_eq!(evaluate(&f, &data(), "o", "m02", Field::Left), Ok(Some(65.0)));
    assert_eq!(evaluate(&f, &data(), "o", "m01", Field::Left), Ok(Some(50.0)));
    // An intermediate layer reads the layer with its id, else its master's layer.
    let mut mid = f.glyph("o").unwrap().layers[0].clone();
    mid.id = "mid".into();
    mid.info.attrs.coordinates = PerAxis::as_read(vec![Some(50.0)]);
    f.glyph_mut("o").unwrap().layers.push(mid.clone());
    assert_eq!(evaluate(&f, &data(), "o", "mid", Field::Left), Ok(Some(50.0)));
    mid.shapes = vec![Shape::Path(Path::rect(55.0, 0.0, 400.0, 500.0))];
    f.glyph_mut("n").unwrap().layers.push(mid);
    assert_eq!(evaluate(&f, &data(), "o", "mid", Field::Left), Ok(Some(55.0)));
}

#[test]
fn cycles_long_chains_and_huge_keys_are_errors() {
    let mut f = font();
    set_glyph_key(&mut f, "o", Field::Left, "=o");
    assert_eq!(evaluate(&f, &data(), "o", "m01", Field::Left), Err(EvalError::Cycle));
    set_glyph_key(&mut f, "o", Field::Left, "=|");
    assert_eq!(evaluate(&f, &data(), "o", "m01", Field::Left), Ok(Some(50.0)));
    set_glyph_key(&mut f, "o", Field::Right, "=|");
    assert_eq!(evaluate(&f, &data(), "o", "m01", Field::Left), Err(EvalError::Cycle));
    // A loop the key leads into but is not part of: the key evaluates; the loop's keys report it.
    set_glyph_key(&mut f, "A", Field::Left, "=o");
    assert_eq!(evaluate(&f, &data(), "A", "m01", Field::Left), Ok(Some(40.0)));
    set_glyph_key(&mut f, "n", Field::Left, "=ka");
    set_glyph_key(&mut f, "ka", Field::Left, "=n");
    assert_eq!(evaluate(&f, &data(), "n", "m01", Field::Left), Err(EvalError::Cycle));

    // c0 → c1 → … → c33: 33 steps from c0, 32 from c1.
    for i in 0..=33 {
        f.add_glyph(&format!("c{i}"), vec![], 500.0).unwrap();
        f.glyph_mut(&format!("c{i}")).unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(7.0, 0.0, 100.0, 100.0))];
        if i < 33 {
            set_glyph_key(&mut f, &format!("c{i}"), Field::Left, &format!("=c{}", i + 1));
        }
    }
    assert_eq!(evaluate(&f, &data(), "c0", "m01", Field::Left), Err(EvalError::TooDeep));
    assert_eq!(evaluate(&f, &data(), "c1", "m01", Field::Left), Ok(Some(7.0)));

    let huge = format!("={}", "n".repeat(1 << 20));
    assert_eq!(parse_field(&huge, Field::Left, |_| true).map_err(|e| e.kind), Err(KeyErrorKind::TooLong));
    set_glyph_key(&mut f, "B", Field::Left, &huge);
    set_glyph_key(&mut f, "C", Field::Left, "=n/0");
    set_glyph_key(&mut f, "D", Field::Left, "=missing");
    let found = scan(&f, &data());
    let problem = |g: &str| found.iter().find(|x| x.glyph == g && x.layer == "m01").map(|x| x.problem.clone());
    assert!(matches!(problem("B"), Some(Problem::Error(EvalError::Key(KeyError { kind: KeyErrorKind::TooLong, .. })))));
    assert_eq!(problem("C"), Some(Problem::Error(EvalError::DivisionByZero)));
    assert_eq!(problem("D"), Some(Problem::Unlinked { glyph: "missing".into() }));
    assert_eq!(problem("c0"), Some(Problem::Error(EvalError::TooDeep)));
}

#[test]
fn the_cache_recomputes_only_what_an_edit_reaches() {
    let mut f = font();
    // o's LSB follows n directly; A's follows n.alt, whose outline is a component of n.
    set_glyph_key(&mut f, "o", Field::Left, "=n");
    set_glyph_key(&mut f, "A", Field::Left, "=n.alt");
    for g in ["o", "A"] {
        let mut g = f.glyph_mut(g).unwrap();
        g.layers[0].shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 400.0, 500.0))];
        g.layers[1].shapes = vec![Shape::Path(Path::rect(60.0, 0.0, 400.0, 500.0))];
    }
    let mut font = Arc::new(f);
    let mut cache = SyncCache::default();
    cache.update(&font, &data());
    let n = font.glyphs.len() as u64;
    assert_eq!(cache.computed(), n);
    assert_eq!(cache.all(&font).count(), 0, "{:?}", cache.all(&font).collect::<Vec<_>>());
    assert_eq!(scan(&font, &data()), Vec::new());

    // An unrelated edit: one glyph scanned again, nothing found.
    Arc::make_mut(&mut font).glyph_mut("x").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
    cache.update(&font, &data());
    assert_eq!(cache.computed(), n + 1);
    assert_eq!(cache.all(&font).count(), 0);

    // n moves: n, o (reads n) and A (reads n through n.alt's component) are scanned again.
    Arc::make_mut(&mut font).glyph_mut("n").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(70.0, 0.0, 430.0, 500.0))];
    cache.update(&font, &data());
    assert_eq!(cache.computed(), n + 4, "n, o and A");
    let out_of_sync = |g: &str| cache.glyph(g).to_vec();
    let want = |g: &str| {
        vec![Finding {
            glyph: g.into(),
            layer: "m01".into(),
            field: Field::Left,
            scope: Scope::Glyph,
            key: format!("={}", if g == "o" { "n" } else { "n.alt" }),
            problem: Problem::OutOfSync { value: 70.0, actual: 50.0 },
        }]
    };
    assert_eq!(out_of_sync("o"), want("o"));
    assert_eq!(out_of_sync("A"), want("A"));
    assert_eq!(cache.all(&font).cloned().collect::<Vec<_>>(), scan(&font, &data()));
}

/// Brings `cache` up to date and checks it against a fresh scan.
fn same_as_scan(cache: &mut SyncCache, font: &Arc<Font>, step: &str) {
    cache.update(font, &data());
    assert_eq!(cache.all(font).cloned().collect::<Vec<_>>(), scan(font, &data()), "after {step}");
}

#[test]
fn the_cache_equals_a_full_scan_after_renames_additions_removals_and_edits() {
    let mut f = font();
    set_glyph_key(&mut f, "o", Field::Left, "=n");
    set_glyph_key(&mut f, "A", Field::Left, "=n.alt");
    set_glyph_key(&mut f, "x", Field::Right, "=n");
    // Unlinked until a glyph takes that name.
    set_glyph_key(&mut f, "ka", Field::Left, "=later");
    // Reads ka-deva less 10 until a glyph called ka-deva-10 appears.
    set_glyph_key(&mut f, "hyphen", Field::Left, "=ka-deva-10");
    // A chain whose second key is unlinked.
    set_glyph_key(&mut f, "H", Field::Left, "=koKai-thai");
    set_glyph_key(&mut f, "koKai-thai", Field::Left, "=zz");
    let mut font = Arc::new(f);
    let mut cache = SyncCache::default();
    same_as_scan(&mut cache, &font, "the first update");

    Arc::make_mut(&mut font).glyph_mut("n").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(70.0, 0.0, 430.0, 500.0))];
    same_as_scan(&mut cache, &font, "an edit to a glyph many keys read");

    Arc::make_mut(&mut font).add_glyph("ka-deva-10", vec![], 300.0).unwrap();
    Arc::make_mut(&mut font).glyph_mut("ka-deva-10").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(5.0, 0.0, 200.0, 100.0))];
    same_as_scan(&mut cache, &font, "adding a glyph a key looked up without finding");

    // zz reads H, so H's chain comes back to H.
    let f = Arc::make_mut(&mut font);
    f.add_glyph("zz", vec![], 300.0).unwrap();
    set_glyph_key(f, "zz", Field::Left, "=H");
    same_as_scan(&mut cache, &font, "adding the glyph a chain's unlinked key names");
    assert!(cache.glyph("H").iter().any(|x| x.problem == Problem::Error(EvalError::Cycle)), "{:?}", cache.glyph("H"));

    Arc::make_mut(&mut font).remove_glyph("ka-deva-10").unwrap();
    same_as_scan(&mut cache, &font, "removing a glyph a key read");

    glyphcraft_model::rename_glyphs(Arc::make_mut(&mut font), &[("ka-deva".into(), "later".into()), ("o".into(), "o.ss01".into())]).unwrap();
    same_as_scan(&mut cache, &font, "renames");
    assert!(!cache.glyph("ka").iter().any(|x| matches!(x.problem, Problem::Unlinked { .. })), "{:?}", cache.glyph("ka"));

    Arc::make_mut(&mut font).remove_glyph("n").unwrap();
    same_as_scan(&mut cache, &font, "removing a glyph keys and a component read");
}

/// Of the glyphs whose keys lead to an edited glyph, only those that read a metric with another
/// value are scanned again (the docs/plans/M5.md § 5 speed measure).
#[test]
fn an_edit_rescans_only_the_keys_whose_metric_changed() {
    let mut f = font();
    set_glyph_key(&mut f, "o", Field::Left, "=n");
    set_glyph_key(&mut f, "x", Field::Right, "=n");
    // Chains through o, and a key on a composite of n.
    set_glyph_key(&mut f, "B", Field::Left, "=o");
    set_glyph_key(&mut f, "A", Field::Left, "=n.alt");
    let mut font = Arc::new(f);
    let mut cache = SyncCache::default();
    same_as_scan(&mut cache, &font, "the first update");
    let scans = |cache: &mut SyncCache, font: &Arc<Font>, step: &str| {
        let before = cache.computed();
        same_as_scan(cache, font, step);
        cache.computed() - before
    };

    // A wider n has another right sidebearing: n and x.
    Arc::make_mut(&mut font).glyph_mut("n").unwrap().layers[0].width += 10.0;
    assert_eq!(scans(&mut cache, &font, "a width edit"), 2);
    // Its left edge moves: n, o and A, not B, which reads o.
    let shape = |left: f64, right: f64| vec![Shape::Path(Path::rect(left, 0.0, right, 500.0))];
    let right = 430.0;
    Arc::make_mut(&mut font).glyph_mut("n").unwrap().layers[0].shapes = shape(70.0, right);
    same_as_scan(&mut cache, &font, "a first outline");
    Arc::make_mut(&mut font).glyph_mut("n").unwrap().layers[0].shapes = shape(75.0, right);
    assert_eq!(scans(&mut cache, &font, "an edit to the left edge"), 3);
    // The same outline drawn higher changes no metric a key reads.
    Arc::make_mut(&mut font).glyph_mut("n").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(75.0, 20.0, right, 520.0))];
    assert_eq!(scans(&mut cache, &font, "an edit that moves no side"), 1);
    // A key added to the edited glyph can change any chain: every reader is scanned again.
    set_glyph_key(Arc::make_mut(&mut font), "n", Field::Left, "=B");
    same_as_scan(&mut cache, &font, "a key that closes a cycle");
    assert!(cache.glyph("o").iter().any(|x| x.problem == Problem::Error(EvalError::Cycle)), "{:?}", cache.glyph("o"));
    Arc::make_mut(&mut font).glyph_mut("n").unwrap().layers[0].width += 10.0;
    same_as_scan(&mut cache, &font, "a width edit inside the cycle");
}

#[test]
fn a_rename_rescans_only_the_glyphs_that_name_it() {
    let mut f = font();
    set_glyph_key(&mut f, "o", Field::Left, "=n");
    set_glyph_key(&mut f, "x", Field::Left, "=hyphen");
    set_glyph_key(&mut f, "ka", Field::Left, "=dash");
    f.glyph_mut("koKai-thai").unwrap().layers[0].shapes.push(Shape::Component(Component::new("hyphen", 0.0, 0.0)));
    let mut font = Arc::new(f);
    let mut cache = SyncCache::default();
    same_as_scan(&mut cache, &font, "the first update");
    let before = cache.computed();

    // Nothing names H: only H is scanned again.
    glyphcraft_model::rename_glyphs(Arc::make_mut(&mut font), &[("H".into(), "H.ss01".into())]).unwrap();
    same_as_scan(&mut cache, &font, "renaming a glyph nothing names");
    assert_eq!(cache.computed(), before + 1);

    // dash itself, x (its key is rewritten), koKai-thai (its component is) and ka (its unlinked
    // key now finds dash).
    glyphcraft_model::rename_glyphs(Arc::make_mut(&mut font), &[("hyphen".into(), "dash".into())]).unwrap();
    same_as_scan(&mut cache, &font, "renaming a glyph keys and a component name");
    assert_eq!(cache.computed(), before + 5);
    assert!(cache.glyph("ka").iter().all(|x| !matches!(x.problem, Problem::Unlinked { .. })), "{:?}", cache.glyph("ka"));
}

#[test]
fn update_order_puts_what_a_key_reads_first() {
    let mut f = font();
    set_glyph_key(&mut f, "A", Field::Left, "=B");
    set_glyph_key(&mut f, "B", Field::Left, "=C");
    set_glyph_key(&mut f, "o", Field::Right, "=|");
    set_glyph_key(&mut f, "o", Field::Left, "=n");
    set_glyph_key(&mut f, "D", Field::Left, "=E");
    set_glyph_key(&mut f, "E", Field::Left, "=D");
    let slot = |g: &str, field| Slot { glyph: g.into(), layer: "m01".into(), field };
    let given = [
        slot("D", Field::Left),
        slot("A", Field::Left),
        slot("o", Field::Right),
        slot("B", Field::Left),
        slot("o", Field::Left),
        slot("C", Field::Left),
        slot("A", Field::Left),
        slot("E", Field::Left),
    ];
    let got = update_order(&f, &data(), &given);
    let names: Vec<String> = got.iter().map(|s| format!("{}.{}", s.glyph, s.field.name())).collect();
    assert_eq!(names, ["o.left", "o.right", "C.left", "B.left", "A.left", "D.left", "E.left"]);
}

/// Updating a base glyph's left sidebearing moves its outline in every composite that shows it,
/// so composites wait for their bases, through components of components too.
#[test]
fn update_order_puts_a_composites_bases_first() {
    let mut f = font();
    f.add_glyph("n.alt2", vec![], 500.0).unwrap();
    for l in &mut f.glyph_mut("n.alt2").unwrap().layers {
        l.shapes = vec![Shape::Component(Component::new("n.alt", 0.0, 0.0))];
    }
    set_glyph_key(&mut f, "n", Field::Left, "=o");
    let slot = |g: &str, field| Slot { glyph: g.into(), layer: "m01".into(), field };
    let names =
        |slots: &[Slot]| -> Vec<String> { update_order(&f, &data(), slots).iter().map(|s| format!("{}.{}", s.glyph, s.field.name())).collect() };
    let given =
        [slot("n.alt2", Field::Left), slot("n.alt", Field::Right), slot("n.alt", Field::Left), slot("n", Field::Left), slot("o", Field::Left)];
    assert_eq!(names(&given), ["o.left", "n.left", "n.alt.right", "n.alt.left", "n.alt2.left"]);
    let given = [slot("n.alt2", Field::Left), slot("n.alt", Field::Right), slot("n", Field::Left), slot("o", Field::Left)];
    assert_eq!(names(&given), ["o.left", "n.left", "n.alt2.left", "n.alt.right"]);
    // The base's right sidebearing and width leave its outline where it is.
    let given = [slot("n.alt", Field::Left), slot("n", Field::Right), slot("n", Field::Width)];
    assert_eq!(names(&given), ["n.alt.left", "n.right", "n.width"]);
}

/// A key that reads a composite waits for the left sidebearings of the glyphs the composite shows,
/// through components of components too.
#[test]
fn update_order_puts_the_bases_of_a_composite_a_key_reads_first() {
    let mut f = font();
    f.add_glyph("n.alt2", vec![], 500.0).unwrap();
    for l in &mut f.glyph_mut("n.alt2").unwrap().layers {
        l.shapes = vec![Shape::Component(Component::new("n.alt", 0.0, 0.0))];
    }
    set_glyph_key(&mut f, "A", Field::Left, "=n.alt2");
    set_glyph_key(&mut f, "B", Field::Width, "=n.alt2");
    set_glyph_key(&mut f, "n", Field::Left, "=o");
    let slot = |g: &str, field| Slot { glyph: g.into(), layer: "m01".into(), field };
    let given = [slot("A", Field::Left), slot("B", Field::Width), slot("n", Field::Left), slot("o", Field::Left)];
    let names: Vec<String> = update_order(&f, &data(), &given).iter().map(|s| format!("{}.{}", s.glyph, s.field.name())).collect();
    assert_eq!(names, ["B.width", "o.left", "n.left", "A.left"], "the base leaves the composite's width alone");
}

/// Setting the left sidebearing changes the width, the top one the vertical width, and the
/// vertical origin the bottom sidebearing, so the changed metric's own key is applied after them,
/// even when it is ready first.
#[test]
fn update_order_puts_a_metric_after_the_ones_that_change_it_on_its_layer() {
    let mut f = font();
    set_glyph_key(&mut f, "A", Field::Left, "=n");
    set_glyph_key(&mut f, "A", Field::Width, "=500");
    for (field, text) in [(Field::Top, "=n"), (Field::VertWidth, "=900"), (Field::Bottom, "=10"), (Field::VertOrigin, "=20")] {
        set_glyph_key(&mut f, "B", field, text);
    }
    let slot = |g: &str, field| Slot { glyph: g.into(), layer: "m01".into(), field };
    let names =
        |slots: &[Slot]| -> Vec<String> { update_order(&f, &data(), slots).iter().map(|s| format!("{}.{}", s.glyph, s.field.name())).collect() };
    assert_eq!(names(&[slot("A", Field::Left), slot("A", Field::Width), slot("n", Field::Left)]), ["n.left", "A.left", "A.width"]);
    assert_eq!(names(&[slot("B", Field::Bottom), slot("B", Field::VertOrigin)]), ["B.vertOrigin", "B.bottom"]);
    assert_eq!(names(&[slot("B", Field::VertWidth), slot("B", Field::Top)]), ["B.top", "B.vertWidth"]);
    // The right sidebearing and the width change each other: the given order stays.
    assert_eq!(names(&[slot("A", Field::Right), slot("A", Field::Width)]), ["A.right", "A.width"]);
    // A key that reads the other metric keeps its place after it.
    set_glyph_key(&mut f, "A", Field::Left, "=|");
    let order = update_order(&f, &data(), &[slot("A", Field::Left), slot("A", Field::Width)]);
    assert_eq!(order.iter().map(|s| s.field).collect::<Vec<_>>(), [Field::Width, Field::Left]);
}

/// `=|` beside a width key is half the sum of the two sidebearings, and is set after the width; what reads either
/// sidebearing, or shows the glyph, comes after it.
#[test]
fn a_self_mirrored_key_beside_a_width_key_centres_in_that_width() {
    let mut f = font();
    // ka: L10 R90 in 200.
    set_glyph_key(&mut f, "ka", Field::Right, "=|");
    assert_eq!(evaluate(&f, &data(), "ka", "m01", Field::Right), Ok(Some(10.0)), "no width key: the other side");
    set_glyph_key(&mut f, "ka", Field::Width, "=ka-deva");
    assert_eq!(evaluate(&f, &data(), "ka", "m01", Field::Right), Ok(Some(50.0)));
    // The vertical width key does not bear on the left and right sides, nor the width key on the top.
    set_glyph_key(&mut f, "o", Field::Left, "=|");
    set_glyph_key(&mut f, "o", Field::VertWidth, "=1000");
    assert_eq!(evaluate(&f, &data(), "o", "m01", Field::Left), Ok(Some(50.0)));

    set_glyph_key(&mut f, "n", Field::Left, "=ka");
    set_glyph_key(&mut f, "H", Field::Right, "=ka");
    let slot = |g: &str, field| Slot { glyph: g.into(), layer: "m01".into(), field };
    let given = [slot("n", Field::Left), slot("H", Field::Right), slot("ka", Field::Right), slot("ka", Field::Width), slot("ka-deva", Field::Width)];
    let order = update_order(&f, &data(), &given);
    let at = |g: &str, field| order.iter().position(|s| *s == slot(g, field)).unwrap();
    assert_eq!(order.len(), given.len());
    assert!(at("ka-deva", Field::Width) < at("ka", Field::Width) && at("ka", Field::Width) < at("ka", Field::Right), "{order:?}");
    assert!(at("ka", Field::Right) < at("n", Field::Left) && at("ka", Field::Right) < at("H", Field::Right), "{order:?}");
}

#[test]
fn linked_masters_name_their_source() {
    let mut f = font();
    let mut third = f.masters[1].clone();
    third.id = "m03".into();
    third.name = "Black".into();
    Arc::make_mut(&mut f.masters).push(third);
    let link = |f: &mut Font, m: usize, name: &str, v: Value| Arc::make_mut(&mut f.masters)[m].params.0.push(Param::new(name, v));
    assert_eq!(metrics_source(&f, "m02").map(|m| m.id.as_str()), Some("m02"));
    assert_eq!(metrics_source(&f, "nope"), None);
    link(&mut f, 2, LINK_WITH_MASTER, Value::String(Str::from("Bold")));
    assert_eq!(metrics_source(&f, "m03").map(|m| m.id.as_str()), Some("m02"));
    link(&mut f, 1, LINK_WITH_MASTER, Value::String(Str::from("unknown")));
    assert_eq!(metrics_source(&f, "m02").map(|m| m.id.as_str()), Some("m02"));
    link(&mut f, 2, LINK_WITH_FIRST_MASTER, Value::Bool(true));
    assert_eq!(metrics_source(&f, "m03").map(|m| m.id.as_str()), Some("m01"));
    // A linked master's layers are not scanned.
    f.glyph_mut("o").unwrap().layers.push(Layer::new("m03", 500.0));
    set_glyph_key(&mut f, "o", Field::Left, "=99");
    let layers: Vec<String> = scan(&f, &data()).into_iter().filter(|x| x.glyph == "o").map(|x| x.layer).collect();
    assert_eq!(layers, ["m01", "m02"]);
}

#[test]
fn italic_masters_measure_along_the_angle_through_half_the_x_height() {
    let mut f = font();
    f.set_metric_pos("m01", glyphcraft_model::metric::ITALIC_ANGLE, 10.0).unwrap();
    let o = f.glyph("o").unwrap();
    // o is the box 40..450 × 0..500 in a width of 500; half the x-height is 250.
    let lean = 10f64.to_radians().tan() * 250.0;
    let near = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-9);
    assert!(near(metric(&f, &o.layers[0], Field::Left).unwrap(), 40.0 - lean));
    assert!(near(metric(&f, &o.layers[0], Field::Right).unwrap(), 50.0 - lean));
    assert!(near(metric(&f, &o.layers[0], Field::Top).unwrap(), 300.0));
    // The second master is upright.
    assert_eq!(metric(&f, &o.layers[1], Field::Left), Ok(Some(40.0)));
    // At a height, the crossing moves along the angle to half the x-height.
    let (l, r) = sidebearings_at_height(&f, &o.layers[0], 500.0).unwrap().unwrap();
    assert!((l - (40.0 - lean)).abs() < 1e-9 && (r - (50.0 + lean)).abs() < 1e-9, "{l} {r}");
}

/// n.alt holds only a component of n, so alignment derives its width and side sidebearings: keys
/// there are not evaluated, scanned or updated, except that the top and bottom keys still are.
/// With the font's Disable Automatic Alignment option on, the same keys apply again.
#[test]
fn keys_on_an_aligned_composite_leave_its_derived_metrics_alone() {
    let mut f = font();
    let first = |f: &Font| f.glyph("n.alt").unwrap().layers[0].clone();
    assert!(derives_metrics(&f, &data(), f.glyph("n.alt").unwrap(), &first(&f)));
    set_glyph_key(&mut f, "n.alt", Field::Left, "=o");
    set_glyph_key(&mut f, "n.alt", Field::Right, "=+18");
    set_glyph_key(&mut f, "n.alt", Field::Width, "=600");
    set_glyph_key(&mut f, "n.alt", Field::Top, "=99");
    for field in [Field::Left, Field::Right, Field::Width] {
        assert_eq!(evaluate(&f, &data(), "n.alt", "m01", field), Ok(None), "{field:?}");
    }
    assert_eq!(evaluate(&f, &data(), "n.alt", "m01", Field::Top), Ok(Some(99.0)));
    let listed = |found: &[Finding]| found.iter().filter(|x| x.glyph == "n.alt" && x.layer == "m01").map(|x| x.field).collect::<Vec<_>>();
    assert_eq!(listed(&scan(&f, &data())), [Field::Top], "only the top key is compared");

    let offset = key(&f, "=+18", Field::Right);
    assert!(is_offset(&offset, Field::Right) && is_offset(&offset, Field::Left));
    assert!(!is_offset(&offset, Field::Width), "the width takes no offset");
    assert!(!is_offset(&key(&f, "=18", Field::Left), Field::Left), "a constant is not an offset");

    // A disabled component, or a path beside it, leaves the metrics to the keys.
    let mut disabled = first(&f);
    if let Shape::Component(c) = &mut disabled.shapes[0] {
        c.info.alignment = Alignment::Disabled;
    }
    assert!(!derives_metrics(&f, &data(), f.glyph("n.alt").unwrap(), &disabled));
    let mut with_path = first(&f);
    with_path.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
    assert!(!derives_metrics(&f, &data(), f.glyph("n.alt").unwrap(), &with_path));

    // The font option turns alignment off: the cache scans again and every key applies.
    let mut font = Arc::new(f);
    let mut cache = SyncCache::default();
    cache.update(&font, &data());
    assert_eq!(listed(cache.glyph("n.alt")), [Field::Top]);
    Arc::make_mut(&mut Arc::make_mut(&mut font).info).settings.disables_automatic_alignment = Some(true);
    cache.update(&font, &data());
    assert_eq!(listed(cache.glyph("n.alt")), [Field::Left, Field::Right, Field::Width, Field::Top]);
    assert_eq!(listed(cache.glyph("n.alt")), listed(&scan(&font, &data())));
    assert_eq!(evaluate(&font, &data(), "n.alt", "m01", Field::Right), Ok(Some(18.0)), "an offset off alignment is a constant");
}

/// Alignment leaves a hyphen in its place, so an offset has nothing to add to; every other key applies, and with the alignment
/// of the component off the offset is a number.
#[test]
fn an_offset_beside_components_that_keep_their_place_gives_no_value() {
    let mut f = font();
    if let Shape::Component(c) = &mut f.glyph_mut("n.alt").unwrap().layers[0].shapes[0] {
        c.glyph = "hyphen".into();
    }
    assert!(!derives_metrics(&f, &data(), f.glyph("n.alt").unwrap(), &f.glyph("n.alt").unwrap().layers[0]));
    set_glyph_key(&mut f, "n.alt", Field::Right, "=+18");
    set_glyph_key(&mut f, "n.alt", Field::Left, "=o");
    let listed = |f: &Font| scan(f, &data()).iter().filter(|x| x.glyph == "n.alt" && x.layer == "m01").map(|x| x.field).collect::<Vec<_>>();
    assert_eq!(evaluate(&f, &data(), "n.alt", "m01", Field::Right), Ok(None));
    assert_eq!(evaluate(&f, &data(), "n.alt", "m01", Field::Left), Ok(Some(40.0)));
    assert_eq!(listed(&f), [Field::Left]);
    let typed = key(&f, "=+18", Field::Right);
    assert_eq!(evaluate_key(&f, &data(), "n.alt", "m01", Field::Right, &typed), Err(EvalError::NothingToOffset("n.alt".into())));
    set_glyph_key(&mut f, "n.alt", Field::Width, "=+18");
    assert_eq!(evaluate(&f, &data(), "n.alt", "m01", Field::Width), Ok(None), "a file can hold one there");
    if let Shape::Component(c) = &mut f.glyph_mut("n.alt").unwrap().layers[0].shapes[0] {
        c.info.alignment = Alignment::Disabled;
    }
    assert_eq!(evaluate(&f, &data(), "n.alt", "m01", Field::Right), Ok(Some(18.0)));
}

/// Gives a glyph "interpolated" as its first layer shifted right by `self.0`, so a test can tell
/// the interpolated reading from the master's.
struct Shifted(f64);

impl LayerAt for Shifted {
    fn layer_at(&self, _font: &Font, glyph: &glyphcraft_model::Glyph, _location: &[f64]) -> Result<Layer, String> {
        let mut l = glyph.layers.first().ok_or("no layers")?.clone();
        for s in &mut l.shapes {
            if let Shape::Path(p) = s {
                for n in &mut p.nodes {
                    n.x += self.0;
                }
            }
        }
        Ok(l)
    }
}

#[test]
fn keys_on_brace_layers_read_the_interpolated_glyph_and_the_cache_follows_it() {
    let mut f = font();
    f.axes = vec![glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    for (m, w) in Arc::make_mut(&mut f.masters).iter_mut().zip([100.0, 900.0]) {
        m.location = PerAxis::as_read(vec![w]);
    }
    set_glyph_key(&mut f, "o", Field::Left, "=n");
    {
        let mut o = f.glyph_mut("o").unwrap();
        let mut brace = o.layers[0].clone();
        brace.id = "brace".into();
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        o.layers.push(brace);
    }
    let interp = Shifted(5.0);
    let left = |f: &Font, interp: Option<&dyn LayerAt>| evaluate_with(f, &data(), interp, "o", "brace", Field::Left).unwrap();
    // n's LSB is 50 on m01; interpolated (shifted) it reads 55; without interpolation, the master's 50.
    assert_eq!(left(&f, Some(&interp)), Some(55.0));
    assert_eq!(left(&f, None), Some(50.0));
    assert_eq!(layer_location(&f, &f.glyph("o").unwrap().layers[2]), Some(vec![500.0]));

    // Update Metrics puts the brace layer after every layer of n it reads.
    let slot = |g: &str, l: &str| Slot { glyph: g.into(), layer: l.into(), field: Field::Left };
    set_glyph_key(&mut f, "n", Field::Left, "=60");
    let order = update_order_with(&f, &data(), &[slot("o", "brace"), slot("n", "m02"), slot("n", "m01")], Some(&interp));
    assert_eq!(order.last(), Some(&slot("o", "brace")), "{order:?}");
    set_glyph_key(&mut f, "n", Field::Left, "");

    let mut font = Arc::new(f);
    let mut cache = SyncCache::default();
    let check = |cache: &mut SyncCache, font: &Arc<Font>, step: &str| {
        cache.update_with(font, &data(), Some(&interp));
        assert_eq!(cache.all(font).cloned().collect::<Vec<_>>(), scan_with(font, &data(), Some(&interp)), "after {step}");
    };
    check(&mut cache, &font, "the first scan");
    let brace = |cache: &SyncCache| cache.glyph("o").iter().filter(|f| f.layer == "brace").map(|f| f.problem.clone()).collect::<Vec<_>>();
    assert_eq!(brace(&cache), vec![Problem::OutOfSync { value: 55.0, actual: 40.0 }]);
    // n's outline moves (a metrics-only edit): the brace layer reads the new interpolated value.
    Arc::make_mut(&mut font).glyph_mut("n").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(30.0, 0.0, 430.0, 500.0))];
    check(&mut cache, &font, "moving n");
    assert_eq!(brace(&cache), vec![Problem::OutOfSync { value: 35.0, actual: 40.0 }]);
    // An edit to n's other master also reaches it (the interpolation reads every layer).
    Arc::make_mut(&mut font).glyph_mut("n").unwrap().layers[1].shapes = vec![Shape::Path(Path::rect(65.0, 0.0, 430.0, 500.0))];
    check(&mut cache, &font, "moving n on m02");
    // The same cache without interpolation starts over and reads the master layer.
    cache.update(&font, &data());
    assert_eq!(cache.all(&font).cloned().collect::<Vec<_>>(), scan(&font, &data()));
    assert_eq!(brace(&cache), vec![Problem::OutOfSync { value: 30.0, actual: 40.0 }]);
}

/// `=H@Bold` reads the glyph on the named master, whatever layer the key is on; with a height it
/// reads that height on that master; the key keeps its text, and an unknown master is an error.
#[test]
fn a_key_can_name_the_master_it_reads() {
    let f = font();
    // n: LSB 50 on the first master, 60 on Bold.
    assert_eq!(eval(&f, "=n", Field::Left), Ok(50.0));
    assert_eq!(eval(&f, "=n@Bold", Field::Left), Ok(60.0));
    assert_eq!(eval(&f, "= n + 5 @ Bold", Field::Left), Ok(65.0));
    assert_eq!(eval(&f, "=|n@Bold", Field::Left), Ok(70.0));
    assert_eq!(eval(&f, "=H@Bold@350", Field::Left), Ok(100.0));
    assert_eq!(eval(&f, "=n@m02", Field::Left), Ok(60.0));
    assert_eq!(eval(&f, "=n@Light", Field::Left), Err(EvalError::NoSuchMaster("Light".into())));
    let k = key(&f, "==n+5@Bold@0", Field::Left);
    assert_eq!(k.display(), "==n+5@Bold@0");
    assert_eq!(k.stored(), "=n+5@Bold@0");
    assert_eq!(key(&f, "=n@Bold", Field::Width).stored(), "=n@Bold");
    assert!(parse_field("=n@", Field::Left, |_| true).is_err());
    assert!(parse_field("=n@@200", Field::Left, |_| true).is_err());
    assert!(parse_field("=n@200@Bold", Field::Left, |_| true).is_err());
}

/// A master's name or id may start with digits: only a whole number after the `@` is a height.
#[test]
fn a_key_can_name_a_master_that_starts_with_digits() {
    let mut f = font();
    Arc::make_mut(&mut f.masters)[1].name = "75 Bold".into();
    assert_eq!(eval(&f, "=n@75 Bold", Field::Left), Ok(60.0));
    assert_eq!(eval(&f, "=H@75 Bold@350", Field::Left), Ok(100.0));
    assert_eq!(key(&f, "=n+5@75 Bold", Field::Left).stored(), "=n+5@75Bold");
    assert_eq!(key(&f, "=n@3E7589AA-0B1C", Field::Left).master.as_deref(), Some("3E7589AA-0B1C"));
    assert_eq!(key(&f, "=n@123456789012-0B1C", Field::Left).master.as_deref(), Some("123456789012-0B1C"));
    for (text, height) in [("=n@75", 75.0), ("=n@-75", -75.0), ("=n@7.5", 7.5), ("=n@75.", 75.0), ("=n@.5", 0.5)] {
        let k = key(&f, text, Field::Left);
        assert_eq!((k.at, k.master), (Some(height), None), "{text}");
    }
}

/// A key is out of sync when it differs from the metric by more than the tolerance: none on its
/// own, one unit with a width key and a sidebearing key on the layer, plus the master's
/// extra-threshold parameter.
#[test]
fn the_sync_tolerance_grows_with_a_width_key_and_the_master_parameter() {
    let left = |f: &Font| scan(f, &data()).into_iter().any(|x| x.glyph == "o" && x.layer == "m01" && x.field == Field::Left);
    let mut f = font();
    set_glyph_key(&mut f, "o", Field::Left, "=41");
    assert!(left(&f), "one unit off, no width key");
    set_glyph_key(&mut f, "o", Field::Width, "=500");
    assert!(!left(&f), "one unit off with a width key");
    set_glyph_key(&mut f, "o", Field::Left, "=42");
    assert!(left(&f), "two units off");
    Arc::make_mut(&mut f.masters)[0].params.0.push(Param::new(EXTRA_SYNC_THRESHOLD, Value::String(Str::from("1.5"))));
    assert!(!left(&f), "two units off with the master's extra threshold");
    set_glyph_key(&mut f, "o", Field::Left, "=45");
    assert!(left(&f), "five units off");
}

/// A key that reads an aligned composite is in a batch after everything that changes the composite's bases; a cycle
/// through a composite ends in one last batch.
#[test]
fn update_batches_break_where_the_composites_are_aligned_again() {
    let mut f = font();
    f.add_glyph("n.alt2", vec![], 500.0).unwrap();
    for l in &mut f.glyph_mut("n.alt2").unwrap().layers {
        l.shapes = vec![Shape::Component(Component::new("n", 0.0, 0.0))];
    }
    set_glyph_key(&mut f, "A", Field::Width, "=n.alt2");
    set_glyph_key(&mut f, "B", Field::Width, "=A");
    set_glyph_key(&mut f, "n", Field::Width, "=o");
    let slot = |g: &str| Slot { glyph: g.into(), layer: "m01".into(), field: Field::Width };
    let given = [slot("B"), slot("A"), slot("n"), slot("o")];
    let names = |f: &Font| -> Vec<Vec<String>> {
        update_batches_with(f, &data(), &given, None).iter().map(|b| b.iter().map(|s| s.glyph.clone()).collect()).collect()
    };
    assert_eq!(names(&f), [vec!["o", "n"], vec!["A", "B"]]);
    set_glyph_key(&mut f, "o", Field::Width, "=A");
    assert_eq!(names(&f), [["B", "A", "n", "o"]], "a cycle keeps the given order");
}

#[test]
fn a_scripts_italic_angle_measures_its_glyphs_and_the_cache_notices_it() {
    let mut f = font();
    set_glyph_key(&mut f, "o", Field::Left, "=n");
    f.glyph_mut("o").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 430.0, 500.0))];
    f.glyph_mut("n").unwrap().info.script = Some("cyrillic".into());
    let mut font = Arc::new(f);
    let mut cache = SyncCache::default();
    same_as_scan(&mut cache, &font, "setup");
    let left = |font: &Font, g: &str| metric(font, &font.glyph(g).unwrap().layers[0], Field::Left).unwrap().unwrap();
    assert_eq!(cache.glyph("o").iter().filter(|f| f.layer == "m01").count(), 0);

    Arc::make_mut(&mut Arc::make_mut(&mut font).info).params.set("italicAngle", Value::String(Str::new("cyrillic: 9")));
    let slanted = 50.0 - 250.0 * 9f64.to_radians().tan();
    assert!((left(&font, "n") - slanted).abs() < 1e-6, "{}", left(&font, "n"));
    assert_eq!(left(&font, "o"), 50.0, "a Latin glyph keeps the master's upright measure");
    same_as_scan(&mut cache, &font, "the parameter");
    assert_eq!(cache.glyph("o").iter().filter(|f| f.layer == "m01").count(), 1, "o reads n, which measures differently now");
}

/// The measures that are given the glyph read its script from it. They do not look for the layer in the font, so
/// measuring every glyph stays linear and a copy of a layer measures as the layer does.
#[test]
fn a_measure_given_the_glyph_takes_its_scripts_angle_for_a_copied_layer() {
    let mut f = font();
    f.glyph_mut("n").unwrap().info.script = Some("cyrillic".into());
    Arc::make_mut(&mut f.info).params.set("italicAngle", Value::String(Str::new("cyrillic: 9")));
    let n = f.glyph("n").unwrap();
    let layer = &n.layers[0];
    let copy = layer.clone();
    let tan = 9f64.to_radians().tan();
    let upright = crate::measure::upright_bounds(&f, layer).unwrap().unwrap();
    for field in [Field::Left, Field::Right, Field::Top, Field::Width] {
        let given = glyph_metric(&f, n, &copy, field).unwrap();
        assert_eq!(given, metric(&f, layer, field).unwrap(), "{field:?}");
    }
    let left = glyph_metric(&f, n, &copy, Field::Left).unwrap().unwrap();
    assert!((left - upright.x0).abs() > 10.0, "slanted back: {left}");
    let bounds = crate::measure::glyph_bounds(&f, n, &copy).unwrap().unwrap();
    assert_eq!(bounds.x0, left);
    let outline = crate::measure::glyph_measured_outline(&f, n, &copy).unwrap();
    assert_eq!(glyphcraft_geom::Shape::bounding_box(&outline), bounds);
    // 100 units higher, the measuring line has moved right by 100 times the tangent.
    let at = |y: f64| glyph_sidebearings_at_height(&f, n, &copy, y).unwrap().unwrap();
    assert_eq!(at(100.0), sidebearings_at_height(&f, layer, 100.0).unwrap().unwrap());
    assert!((at(100.0).0 - at(200.0).0 - 100.0 * tan).abs() < 1e-6, "{:?} {:?}", at(100.0), at(200.0));
}

#[test]
fn a_mask_is_applied_before_the_sidebearings_are_measured() {
    let mut f = font();
    let mut mask = Path::rect(300.0, -50.0, 500.0, 750.0);
    mask.info.attrs.mask = Some(1);
    f.glyph_mut("n").unwrap().layers[0].shapes.push(Shape::Path(mask));
    let n = f.glyph("n").unwrap();
    // The stem from 50 to 430 is cut at 300, in an advance of 500.
    assert_eq!(glyph_metric(&f, n, &n.layers[0], Field::Right).unwrap(), Some(200.0));
}
