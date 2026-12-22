//! Outline repairs on a TrueType font built in code. Expected outlines come from fontTools 4.66
//! `ttLib.removeOverlaps` and AFDKO 5.0.1 `ttfdecomponentizer` run on the same font built with
//! fontTools' FontBuilder (glyphs `.notdef`, `A` to `F` below).

use super::*;
use crate::sfnt::Flavour;

fn square(x: f64, y: f64, size: f64) -> Vec<Pt> {
    // Clockwise, as TrueType outlines run.
    [(x, y), (x, y + size), (x + size, y + size), (x + size, y)].iter().map(|&(x, y)| Pt { x, y, on: true }).collect()
}

fn offset(gid: u16, x: f64, y: f64) -> Comp {
    Comp { flags: 0, gid, anchor: Anchor::Offset(x, y), m: IDENTITY }
}

fn composite(comps: &[Comp], bbox: [i16; 4]) -> Vec<u8> {
    encode_composite(comps, &[], bbox).unwrap()
}

/// `.notdef` empty; `A` two overlapping squares; `B` a square with two instruction bytes; `C` two
/// overlapping `B`s; `D` two `B`s apart; `E` `B` scaled by half at (10, 20); `F` `E` at (100, 0)
/// and `B` at (400, 0). Every advance 600, every side bearing 0; a `TEST` table rides along.
fn font_with(glyphs: Vec<(&str, Vec<u8>)>) -> SfntFont {
    let mut font = SfntFont::new(Flavour::TrueType);
    let count = glyphs.len() as u16;
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    head[50..52].copy_from_slice(&1u16.to_be_bytes());
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    for (_, bytes) in &glyphs {
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        glyf.extend_from_slice(bytes);
    }
    loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&count.to_be_bytes());
    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&count.to_be_bytes());
    let mut hmtx = Vec::new();
    for _ in 0..count {
        hmtx.extend_from_slice(&600u16.to_be_bytes());
        hmtx.extend_from_slice(&0i16.to_be_bytes());
    }
    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0002_0000u32.to_be_bytes());
    post.extend_from_slice(&count.to_be_bytes());
    let mut strings = Vec::new();
    // `.notdef` is standard name 0; the others are the font's own names, 258 on, in order.
    let mut own = 0u16;
    for (name, _) in &glyphs {
        if *name == ".notdef" {
            post.extend_from_slice(&0u16.to_be_bytes());
        } else {
            post.extend_from_slice(&(258 + own).to_be_bytes());
            own += 1;
            strings.push(name.len() as u8);
            strings.extend_from_slice(name.as_bytes());
        }
    }
    post.extend_from_slice(&strings);
    for (tag, data) in [
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"maxp", maxp),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"glyf", glyf),
        (*b"post", post),
        (*b"TEST", b"kept as is".to_vec()),
    ] {
        font.insert(tag, data);
    }
    font
}

fn oracle_font() -> SfntFont {
    let b = encode_simple(&[square(0.0, 0.0, 100.0)], &[0xb0, 0x01]).unwrap();
    font_with(vec![
        (".notdef", Vec::new()),
        ("A", encode_simple(&[square(0.0, 0.0, 100.0), square(50.0, 50.0, 100.0)], &[]).unwrap()),
        ("B", b),
        ("C", composite(&[offset(2, 0.0, 0.0), offset(2, 50.0, 50.0)], [0, 0, 150, 150])),
        ("D", composite(&[offset(2, 0.0, 0.0), offset(2, 300.0, 0.0)], [0, 0, 400, 100])),
        ("E", composite(&[Comp { m: [0.5, 0.0, 0.0, 0.5], ..offset(2, 10.0, 20.0) }], [10, 20, 60, 70])),
        ("F", composite(&[offset(5, 100.0, 0.0), offset(2, 400.0, 0.0)], [110, 0, 500, 100])),
    ])
}

/// The glyphs of a result, read back: `(name, outline as whole-unit points)` or the components.
fn read_back(font: &SfntFont) -> Work {
    Work::read(font).unwrap()
}

fn points(w: &Work, gid: usize) -> Vec<Vec<(i64, i64, bool)>> {
    match &w.glyphs[gid].parsed {
        Parsed::Simple { outline, .. } => outline.iter().map(|c| key(c)).collect(),
        other => panic!("glyph {gid} is not simple: {other:?}"),
    }
}

fn pts(list: &[(i64, i64)]) -> Vec<(i64, i64, bool)> {
    list.iter().map(|&(x, y)| (x, y, true)).collect()
}

fn as_set(c: &[(i64, i64, bool)]) -> BTreeSet<(i64, i64, bool)> {
    c.iter().copied().collect()
}

#[test]
fn remove_overlaps_matches_the_oracle() {
    let input = oracle_font();
    let report = repair_report(&input, &OutlineOptions::new(OutlineAction::RemoveOverlaps)).unwrap();
    assert_eq!(report.result.changed, vec!["A".to_string(), "C".to_string()]);
    let w = read_back(&report.result.font);
    // The oracle: one contour, clockwise, from (0, 0).
    let expected = pts(&[(0, 0), (0, 100), (50, 100), (50, 150), (150, 150), (150, 50), (100, 50), (100, 0)]);
    for gid in [1, 3] {
        let got = points(&w, gid);
        assert_eq!(got.len(), 1, "glyph {gid}");
        assert_eq!(as_set(&got[0]), as_set(&expected), "glyph {gid}");
        assert!(signed_area(&[got[0].iter().map(|&(x, y, on)| Pt { x: x as f64, y: y as f64, on }).collect()]) < 0.0, "the winding stays clockwise");
    }
    // B loses its instructions; D (no overlap) and E, F stay composites.
    assert!(matches!(&w.glyphs[2].parsed, Parsed::Simple { instructions, .. } if instructions.is_empty()));
    for gid in [4, 5, 6] {
        assert!(matches!(w.glyphs[gid].parsed, Parsed::Composite { .. }), "glyph {gid}");
    }
    assert_eq!(report.result.font.get(*b"TEST"), input.get(*b"TEST"));
    assert_eq!(report.result.font.get(*b"post"), input.get(*b"post"), "untouched tables keep their bytes");
    // maxp as the oracle recalculates it: 8 points, 1 contour; composites 8, 2, 2 elements, depth 2.
    let maxp = report.result.font.get(*b"maxp").unwrap();
    let at = |o: usize| u16_at(maxp, o).unwrap();
    assert_eq!([at(6), at(8), at(10), at(12), at(28), at(30)], [8, 1, 8, 2, 2, 2]);

    let keep = OutlineOptions { keep_hinting: true, ..OutlineOptions::new(OutlineAction::RemoveOverlaps) };
    let w = read_back(&repair(&input, &keep).unwrap().font);
    assert!(matches!(&w.glyphs[2].parsed, Parsed::Simple { instructions, .. } if instructions == &[0xb0, 0x01]));
}

/// An `o` (outer contour and counter) with a bar over its right side: the merged glyph keeps the
/// counter second with its start point, and a glyph of two separate squares stays as it was.
/// With keep_contour_order off the same contours come back in the engine's order.
#[test]
fn remove_overlaps_keeps_the_contour_order() {
    let pt = |list: &[(f64, f64)]| list.iter().map(|&(x, y)| Pt { x, y, on: true }).collect::<Vec<Pt>>();
    // Clockwise outer contour and bar, counter-clockwise counter starting at its top right.
    let counter = pt(&[(400.0, 400.0), (100.0, 400.0), (100.0, 100.0), (400.0, 100.0)]);
    let bar = pt(&[(450.0, 200.0), (450.0, 300.0), (700.0, 300.0), (700.0, 200.0)]);
    let font = font_with(vec![
        (".notdef", Vec::new()),
        ("o", encode_simple(&[square(0.0, 0.0, 500.0), counter, bar], &[]).unwrap()),
        ("u", encode_simple(&[square(300.0, 0.0, 100.0), square(0.0, 0.0, 100.0)], &[]).unwrap()),
    ]);
    let report = repair_report(&font, &OutlineOptions::new(OutlineAction::RemoveOverlaps)).unwrap();
    assert_eq!(report.result.changed, ["o"]);
    let w = read_back(&report.result.font);
    let o = points(&w, 1);
    assert_eq!(o.len(), 2);
    assert_eq!(o[0].first(), Some(&(0, 0, true)), "the merged outline starts where the outer contour started");
    assert_eq!(o[1], pts(&[(400, 400), (100, 400), (100, 100), (400, 100)]), "the counter keeps its place and start point");
    assert_eq!(points(&w, 2), vec![pts(&[(300, 0), (300, 100), (400, 100), (400, 0)]), pts(&[(0, 0), (0, 100), (100, 100), (100, 0)])]);

    let off = OutlineOptions { keep_contour_order: false, ..OutlineOptions::new(OutlineAction::RemoveOverlaps) };
    let w = read_back(&repair(&font, &off).unwrap().font);
    let mut engine_order: Vec<BTreeSet<(i64, i64, bool)>> = points(&w, 1).iter().map(|c| as_set(c)).collect();
    let mut kept: Vec<BTreeSet<(i64, i64, bool)>> = o.iter().map(|c| as_set(c)).collect();
    engine_order.sort();
    kept.sort();
    assert_eq!(engine_order, kept);
}

#[test]
fn decompose_matches_the_oracle() {
    let input = oracle_font();
    let result = repair(&input, &OutlineOptions::new(OutlineAction::Decompose)).unwrap();
    assert_eq!(result.changed, ["C", "D", "E", "F"]);
    let w = read_back(&result.font);
    assert_eq!(points(&w, 5), vec![pts(&[(10, 20), (10, 70), (60, 70), (60, 20)])]);
    assert_eq!(points(&w, 6), vec![pts(&[(110, 20), (110, 70), (160, 70), (160, 20)]), pts(&[(400, 0), (400, 100), (500, 100), (500, 0)])]);
    assert_eq!(points(&w, 4), vec![pts(&[(0, 0), (0, 100), (100, 100), (100, 0)]), pts(&[(300, 0), (300, 100), (400, 100), (400, 0)])]);
    // B keeps its instructions; the decomposed glyphs have none.
    assert!(matches!(&w.glyphs[2].parsed, Parsed::Simple { instructions, .. } if instructions.len() == 2));
    let maxp = result.font.get(*b"maxp").unwrap();
    assert_eq!([u16_at(maxp, 10), u16_at(maxp, 28), u16_at(maxp, 30)], [Some(0), Some(0), Some(0)]);

    // Only F nests a composite: it becomes E's component placed directly.
    let nested = OutlineOptions { nested_only: true, ..OutlineOptions::new(OutlineAction::Decompose) };
    let result = repair(&input, &nested).unwrap();
    assert_eq!(result.changed, ["F"]);
    let w = read_back(&result.font);
    let Parsed::Composite { comps, .. } = &w.glyphs[6].parsed else { panic!("F stays a composite") };
    assert_eq!(comps[0].gid, 2);
    assert_eq!(comps[0].anchor, Anchor::Offset(110.0, 20.0));
    assert_eq!(comps[0].m, [0.5, 0.0, 0.0, 0.5]);

    let transformed = OutlineOptions { transformed_only: true, ..OutlineOptions::new(OutlineAction::Decompose) };
    assert_eq!(repair(&input, &transformed).unwrap().changed, ["E"]);
}

#[test]
fn direction_extremes_and_rounding() {
    let input = oracle_font();
    // A and B already run the TrueType way and start bottom left: nothing to do.
    let auto = repair(&input, &OutlineOptions::new(OutlineAction::CorrectDirection)).unwrap();
    assert!(auto.changed.is_empty());
    assert_eq!(auto.font, input, "with nothing changed the font comes back as it was");
    let ps = OutlineOptions { winding: Winding::PostScript, ..OutlineOptions::new(OutlineAction::CorrectDirection) };
    let w = read_back(&repair(&input, &ps).unwrap().font);
    assert_eq!(points(&w, 2), vec![pts(&[(0, 0), (100, 0), (100, 100), (0, 100)])]);
    let reverse = OutlineOptions { winding: Winding::Reverse, glyphs: vec!["B".into()], ..OutlineOptions::new(OutlineAction::CorrectDirection) };
    let w = read_back(&repair(&input, &reverse).unwrap().font);
    assert_eq!(points(&w, 2), vec![pts(&[(0, 0), (100, 0), (100, 100), (0, 100)])]);

    // A quadratic arch whose top is not a point: the extreme goes in, the off-curve point at 200
    // goes, so the stored bounds drop to the curve's top at 100.
    let arch = vec![Pt { x: 0.0, y: 0.0, on: true }, Pt { x: 100.0, y: 200.0, on: false }, Pt { x: 200.0, y: 0.0, on: true }];
    let font = font_with(vec![(".notdef", Vec::new()), ("arch", encode_simple(&[arch], &[]).unwrap())]);
    let report = repair_report(&font, &OutlineOptions::new(OutlineAction::AddExtremes)).unwrap();
    assert_eq!(report.result.changed, ["arch"]);
    assert!(report.points_added.get("arch").is_some_and(|n| *n >= 1));
    let w = read_back(&report.result.font);
    assert_eq!(bbox_in_header(&w.glyphs[1].bytes), Some([0, 0, 200, 100]));

    let grid = OutlineOptions { grid: 40.0, glyphs: vec!["A".into(), "E".into()], ..OutlineOptions::new(OutlineAction::Round) };
    let report = repair_report(&input, &grid).unwrap();
    let w = read_back(&report.result.font);
    assert_eq!(points(&w, 1)[1], pts(&[(40, 40), (40, 160), (160, 160), (160, 40)]));
    let Parsed::Composite { comps, .. } = &w.glyphs[5].parsed else { panic!("E stays a composite") };
    assert_eq!(comps[0].anchor, Anchor::Offset(0.0, 40.0));
    assert_eq!(w.metrics[1].0, 600, "600 is on the 40-unit grid");
    assert!(report.values_changed > 0);
}

#[test]
fn refusals_and_damaged_glyphs() {
    let input = oracle_font();
    let mut cff = input.clone();
    cff.remove(*b"glyf");
    cff.insert(*b"CFF ", vec![1, 0, 4, 1]);
    assert!(repair(&cff, &OutlineOptions::new(OutlineAction::Round)).is_err(), "a damaged CFF table fails");
    let mut variable = input.clone();
    variable.insert(*b"gvar", vec![0; 20]);
    assert!(matches!(repair(&variable, &OutlineOptions::new(OutlineAction::RemoveOverlaps)), Err(TablesError::Unsupported(_))));
    let unknown = OutlineOptions { glyphs: vec!["Z".into()], ..OutlineOptions::new(OutlineAction::Round) };
    assert!(matches!(repair(&input, &unknown), Err(TablesError::BadOptions(_))));
    let bad_grid = OutlineOptions { grid: f64::NAN, ..OutlineOptions::new(OutlineAction::Round) };
    assert!(repair(&input, &bad_grid).is_err());

    // Two composites that use each other, and a glyph of junk bytes.
    let cycle = font_with(vec![
        (".notdef", Vec::new()),
        ("P", composite(&[offset(2, 0.0, 0.0)], [0; 4])),
        ("Q", composite(&[offset(1, 0.0, 0.0)], [0; 4])),
        ("J", vec![0, 1, 0xff, 0xff, 0, 0, 0, 0, 0, 0, 0, 9]),
    ]);
    for action in
        [OutlineAction::RemoveOverlaps, OutlineAction::CorrectDirection, OutlineAction::AddExtremes, OutlineAction::Round, OutlineAction::Decompose]
    {
        let strict = repair(&cycle, &OutlineOptions::new(action));
        let lenient = repair_report(&cycle, &OutlineOptions { ignore_errors: true, ..OutlineOptions::new(action) });
        if matches!(action, OutlineAction::RemoveOverlaps | OutlineAction::Decompose) {
            // J cannot be read; P and Q, drawn, never end.
            assert!(strict.is_err(), "{action:?}");
            let report = lenient.unwrap();
            let failed: Vec<&str> = report.failed.iter().map(|f| f.glyph.as_str()).collect();
            let expected: &[&str] = if action == OutlineAction::Decompose { &["P", "Q"] } else { &["J"] };
            assert_eq!(failed, expected, "{action:?}");
        } else {
            let _ = (strict, lenient);
        }
    }
    let truncated = font_with(vec![(".notdef", Vec::new()), ("C", vec![0xff, 0xff, 0, 0])]);
    for action in [OutlineAction::RemoveOverlaps, OutlineAction::Decompose, OutlineAction::Round] {
        let _ = repair_report(&truncated, &OutlineOptions { ignore_errors: true, ..OutlineOptions::new(action) });
    }
}

/// Both points fit in 16 bits, but the step between them does not fit in a delta.
#[test]
fn points_too_far_apart_for_a_delta_are_refused() {
    let line = |a: (f64, f64), b: (f64, f64)| vec![vec![Pt { x: a.0, y: a.1, on: true }, Pt { x: b.0, y: b.1, on: true }]];
    assert!(encode_simple(&line((-20_000.0, 0.0), (20_000.0, 5.0)), &[]).unwrap_err().contains("40000 units apart"));
    assert!(encode_simple(&line((0.0, 16_384.0), (3.0, -16_385.0)), &[]).unwrap_err().contains("32769 units apart"));
    assert!(encode_simple(&line((-16_384.0, 0.0), (16_384.0, 0.0)), &[]).is_err(), "32,768 units up do not fit");
    // A delta is a signed 16-bit number: -32,768 to 32,767. Both ends read back as written.
    for ends in [((-16_383.0, 0.0), (16_384.0, 0.0)), ((0.0, 16_384.0), (3.0, -16_384.0))] {
        let outline = line(ends.0, ends.1);
        let Parsed::Simple { outline: back, .. } = parse(&encode_simple(&outline, &[]).unwrap()) else { panic!("simple") };
        assert_eq!(back, outline);
    }
}

#[test]
fn encoded_glyphs_read_back() {
    let outline = vec![vec![
        Pt { x: 0.0, y: 0.0, on: true },
        Pt { x: 300.0, y: -2.0, on: false },
        Pt { x: 300.0, y: -2.0, on: false },
        Pt { x: -1000.0, y: 5.0, on: true },
    ]];
    let bytes = encode_simple(&outline, &[1, 2, 3]).unwrap();
    let Parsed::Simple { outline: back, instructions, .. } = parse(&bytes) else { panic!("simple") };
    assert_eq!(back, outline);
    assert_eq!(instructions, [1, 2, 3]);
    let comps = [
        Comp { flags: USE_MY_METRICS, gid: 300, anchor: Anchor::Offset(-200.0, 5.0), m: [0.5, 0.25, -0.25, 1.5] },
        Comp { flags: 0, gid: 1, anchor: Anchor::Points(3, 400), m: IDENTITY },
    ];
    let bytes = encode_composite(&comps, &[7], [1, 2, 3, 4]).unwrap();
    let Parsed::Composite { comps: back, instructions, .. } = parse(&bytes) else { panic!("composite") };
    assert_eq!(back[0].flags & USE_MY_METRICS, USE_MY_METRICS);
    assert_eq!((back[0].gid, back[0].anchor, back[0].m), (300, Anchor::Offset(-200.0, 5.0), [0.5, 0.25, -0.25, 1.5]));
    assert_eq!((back[1].gid, back[1].anchor), (1, Anchor::Points(3, 400)));
    assert_eq!(instructions, [7]);
    let g = Glyph { parsed: parse(&bytes), bytes, moved: false };
    let stripped = strip_instructions(&g).unwrap();
    assert!(matches!(parse(&stripped), Parsed::Composite { instructions, .. } if instructions.is_empty()));
}

#[test]
fn deeply_shared_components_count_once_for_maxp_and_stop_at_the_font_wide_budget() {
    // Each composite uses the one before it four times, 30 levels deep, over an empty glyph:
    // the deepest would visit 4^29 components when drawn.
    let names: Vec<String> = (0..32).map(|i| format!("g{i}")).collect();
    let mut glyphs: Vec<(&str, Vec<u8>)> = vec![(".notdef", Vec::new()), ("g1", Vec::new())];
    for k in 2..32u16 {
        let prev = k - 1;
        glyphs.push((
            names[usize::from(k)].as_str(),
            composite(&[offset(prev, 0.0, 0.0), offset(prev, 1.0, 0.0), offset(prev, 2.0, 0.0), offset(prev, 3.0, 0.0)], [0; 4]),
        ));
    }
    // An overlapping glyph for the repair to change, so that maxp is recomputed.
    glyphs.push(("A", encode_simple(&[square(0.0, 0.0, 100.0), square(50.0, 50.0, 100.0)], &[]).unwrap()));
    let options = OutlineOptions { glyphs: vec!["A".into()], ..OutlineOptions::new(OutlineAction::RemoveOverlaps) };
    let started = std::time::Instant::now();
    let report = repair_report(&font_with(glyphs.clone()), &options).unwrap();
    assert!(started.elapsed().as_secs() < 60);
    // As `maxp.recalc` counts them, each composite once: no points below the empty glyph, four
    // components, 30 levels.
    let maxp = report.result.font.get(*b"maxp").unwrap();
    let at = |o: usize| u16_at(maxp, o).unwrap();
    assert_eq!([at(6), at(8), at(10), at(12), at(28), at(30)], [8, 1, 0, 0, 4, 30]);

    // Two composites that use each other make the recalculation fail, as it makes fontTools
    // fail; drawing the composites instead stops at the font-wide budget.
    glyphs.push(("P", composite(&[offset(34, 0.0, 0.0)], [0; 4])));
    glyphs.push(("Q", composite(&[offset(33, 0.0, 0.0)], [0; 4])));
    let started = std::time::Instant::now();
    let result = repair_report(&font_with(glyphs), &options);
    assert!(started.elapsed().as_secs() < 60);
    let Err(e) = result else { panic!("maxp cannot be recomputed within the budget") };
    assert!(e.to_string().contains("20,000,000"), "{e}");
}

#[test]
fn component_depth_is_worked_out_once_per_glyph() {
    // Glyph k uses glyph k + 1 twice, 40 levels down to a square: walking every path would
    // take 2^40 steps.
    let mut glyphs: Vec<(&str, Vec<u8>)> = vec![(".notdef", Vec::new())];
    for k in 1..=40u16 {
        let name: &str = Box::leak(format!("c{k}").into_boxed_str());
        glyphs.push((name, composite(&[offset(k + 1, 0.0, 0.0), offset(k + 1, 10.0, 0.0)], [0; 4])));
    }
    glyphs.push(("s", encode_simple(&[square(0.0, 0.0, 100.0)], &[]).unwrap()));
    let w = read_back(&font_with(glyphs));
    let depths = w.depths();
    assert_eq!(depths[41], 0);
    assert_eq!(depths[40], 1);
    assert_eq!(depths[9], 32, "32 levels is within the limit");
    assert_eq!(depths[8], 2 * MAX_COMPONENT_DEPTH, "past the limit");
    assert_eq!(depths[1], 2 * MAX_COMPONENT_DEPTH);

    let cycle = read_back(&font_with(vec![
        (".notdef", Vec::new()),
        ("P", composite(&[offset(2, 0.0, 0.0)], [0; 4])),
        ("Q", composite(&[offset(1, 0.0, 0.0)], [0; 4])),
    ]));
    assert_eq!(cycle.depths(), vec![0, 2 * MAX_COMPONENT_DEPTH, 2 * MAX_COMPONENT_DEPTH]);
}

/// Sets bits on the first point flag of a simple glyph without instructions.
fn with_first_flag(mut bytes: Vec<u8>, bits: u8) -> Vec<u8> {
    let contours = usize::from(u16_at(&bytes, 0).unwrap());
    bytes[12 + 2 * contours] |= bits;
    bytes
}

#[test]
fn steps_past_16_bits_are_refused_instead_of_wrapping() {
    // Every point is inside the 16-bit range; the first step is 50,000 units.
    let far = vec![Pt { x: -25_000.0, y: 0.0, on: true }, Pt { x: 25_000.0, y: 0.0, on: true }, Pt { x: 0.0, y: 10.0, on: true }];
    let Err(why) = encode_simple(&[far], &[]) else { panic!("the step was written") };
    assert!(why.contains("50000 units apart"), "{why}");
}

#[test]
fn rewritten_glyphs_keep_the_overlap_mark() {
    let overlapping = with_first_flag(encode_simple(&[square(1.0, 0.0, 100.0), square(51.0, 50.0, 100.0)], &[]).unwrap(), OVERLAP_SIMPLE);
    let plain = encode_simple(&[square(1.0, 0.0, 100.0)], &[]).unwrap();
    let marked = Comp { flags: OVERLAP_COMPOUND, ..offset(2, 0.0, 0.0) };
    let font = font_with(vec![
        (".notdef", Vec::new()),
        ("O", overlapping),
        ("P", plain),
        ("Q", composite(&[offset(1, 0.0, 0.0)], [0; 4])),
        ("R", composite(&[marked, offset(2, 50.0, 0.0)], [0; 4])),
        ("S", composite(&[offset(2, 0.0, 0.0)], [0; 4])),
    ]);
    let marks = |options: OutlineOptions| -> Vec<bool> {
        let w = read_back(&repair(&font, &options).unwrap().font);
        w.glyphs.iter().skip(1).map(|g| matches!(g.parsed, Parsed::Simple { overlap: true, .. })).collect()
    };
    let round = OutlineOptions { grid: 10.0, ..OutlineOptions::new(OutlineAction::Round) };
    assert_eq!(marks(round), [true, false, false, false, false]);
    let reverse = OutlineOptions { winding: Winding::Reverse, ..OutlineOptions::new(OutlineAction::CorrectDirection) };
    assert_eq!(marks(reverse), [true, false, false, false, false]);
    assert_eq!(marks(OutlineOptions::new(OutlineAction::Decompose)), [true, false, true, true, false]);
    let merged = OutlineOptions { glyphs: vec!["O".into()], ..OutlineOptions::new(OutlineAction::RemoveOverlaps) };
    assert_eq!(marks(merged), [false; 5], "a merged glyph has no overlaps left");
}

#[test]
fn flattening_keeps_only_metrics_both_levels_hand_up() {
    let base = encode_simple(&[square(0.0, 0.0, 100.0)], &[]).unwrap();
    let own = |gid: u16, flags: u16| Comp { flags, ..offset(gid, 0.0, 0.0) };
    let font = font_with(vec![
        (".notdef", Vec::new()),
        ("base", base),
        ("mid", composite(&[own(1, OVERLAP_COMPOUND)], [0; 4])),
        ("midOwn", composite(&[own(1, USE_MY_METRICS)], [0; 4])),
        // `mid` has its own advance: its metrics are not those of `base`.
        ("top", composite(&[own(2, USE_MY_METRICS)], [0; 4])),
        ("topOwn", composite(&[own(3, USE_MY_METRICS)], [0; 4])),
    ]);
    let options = OutlineOptions { nested_only: true, ..OutlineOptions::new(OutlineAction::Decompose) };
    let w = read_back(&repair(&font, &options).unwrap().font);
    let flags = |gid: usize| match &w.glyphs[gid].parsed {
        Parsed::Composite { comps, .. } => (comps[0].gid, comps[0].flags & (USE_MY_METRICS | OVERLAP_COMPOUND)),
        other => panic!("glyph {gid} is not a composite: {other:?}"),
    };
    assert_eq!(flags(4), (1, OVERLAP_COMPOUND));
    assert_eq!(flags(5), (1, USE_MY_METRICS));
}

#[test]
fn cubic_glyphs_are_refused_not_read_as_quadratic() {
    // An off-curve pair of a cubic curve: the first point flag is on the curve, so mark both
    // off-curve flags. The deltas differ, so no flag repeats.
    let glyph = vec![
        Pt { x: 0.0, y: 0.0, on: true },
        Pt { x: 10.0, y: 300.0, on: false },
        Pt { x: 400.0, y: 310.0, on: false },
        Pt { x: 410.0, y: 0.0, on: true },
    ];
    let mut bytes = encode_simple(&[glyph], &[]).unwrap();
    for flag in &mut bytes[15..17] {
        *flag |= CUBIC_POINT;
    }
    let font = font_with(vec![(".notdef", Vec::new()), ("c", bytes), ("d", composite(&[offset(1, 0.0, 0.0)], [0; 4]))]);
    for action in
        [OutlineAction::RemoveOverlaps, OutlineAction::CorrectDirection, OutlineAction::AddExtremes, OutlineAction::Round, OutlineAction::Decompose]
    {
        let Err(e) = repair(&font, &OutlineOptions { grid: 7.0, ..OutlineOptions::new(action) }) else { panic!("{action:?} changed a cubic glyph") };
        assert!(e.to_string().contains("cubic"), "{action:?}: {e}");
    }
}

#[test]
fn a_changed_advance_past_the_shared_ones_is_written() {
    // Three glyphs share the last stored advance, 603; only the middle one is rounded.
    let mut font = oracle_font();
    let count = 7u16;
    let mut hmtx = Vec::new();
    for v in [600u16, 0, 600, 0, 600, 0, 603, 0] {
        hmtx.extend_from_slice(&v.to_be_bytes());
    }
    hmtx.extend_from_slice(&[0; 6]);
    font.insert(*b"hmtx", hmtx);
    let mut hhea = font.get(*b"hhea").unwrap().to_vec();
    hhea[34..36].copy_from_slice(&4u16.to_be_bytes());
    font.insert(*b"hhea", hhea);
    let options = OutlineOptions { grid: 10.0, glyphs: vec!["E".into()], ..OutlineOptions::new(OutlineAction::Round) };
    let report = repair_report(&font, &options).unwrap();
    let w = read_back(&report.result.font);
    let advances: Vec<u16> = w.metrics.iter().map(|m| m.0).collect();
    assert_eq!(advances, [600, 600, 600, 603, 603, 600, 603]);
    let hmtx = report.result.font.get(*b"hmtx").unwrap();
    assert_eq!(hmtx.len(), usize::from(count) * 4, "no bytes of the old table are left behind it");
}

#[test]
fn the_top_side_bearing_follows_the_bounds() {
    let arch = vec![Pt { x: 0.0, y: 0.0, on: true }, Pt { x: 100.0, y: 200.0, on: false }, Pt { x: 200.0, y: 0.0, on: true }];
    let mut font = font_with(vec![(".notdef", Vec::new()), ("arch", encode_simple(&[arch], &[]).unwrap())]);
    let mut vhea = vec![0u8; 36];
    vhea[34..36].copy_from_slice(&1u16.to_be_bytes());
    font.insert(*b"vhea", vhea);
    // One long metric, then the second glyph's top side bearing, 680: its origin is at 880.
    font.insert(*b"vmtx", [1000u16, 0, 680].iter().flat_map(|v| v.to_be_bytes()).collect());
    let out = repair(&font, &OutlineOptions::new(OutlineAction::AddExtremes)).unwrap().font;
    let vmtx = out.get(*b"vmtx").unwrap();
    assert_eq!((u16_at(vmtx, 0), i16_at(vmtx, 2), i16_at(vmtx, 4)), (Some(1000), Some(0), Some(780)));
}

#[test]
fn a_font_of_dense_glyphs_cannot_fill_memory() {
    // One glyph of 65,535 points takes a few hundred bytes.
    let point = Pt { x: 0.0, y: 0.0, on: true };
    let dense = encode_simple(&[vec![point; MAX_GLYPH_POINTS]], &[]).unwrap();
    assert!(dense.len() < 1_000);
    let names: Vec<String> = (0..20).map(|i| format!("g{i}")).collect();
    let glyphs: Vec<(&str, Vec<u8>)> = names.iter().map(|n| (n.as_str(), dense.clone())).collect();
    let result = repair(&font_with(glyphs), &OutlineOptions { glyphs: vec!["g1".into()], ..OutlineOptions::new(OutlineAction::Round) });
    assert_eq!(result, Err(TablesError::TooLarge { what: "the number of points in the font's glyphs", limit: MAX_FONT_POINTS }));
}

#[test]
fn the_outline_check_repairs_tidy_merge_and_drop() {
    let p = |x: f64, y: f64| Pt { x, y, on: true };
    // A square with a doubled corner and a point in the middle of its bottom edge, and a
    // contour of 9 square units beside it.
    let flawed = vec![p(0.0, 0.0), p(0.0, 100.0), p(100.0, 100.0), p(100.0, 100.0), p(100.0, 0.0), p(50.0, 0.0)];
    let speck = vec![p(200.0, 200.0), p(200.0, 203.0), p(203.0, 203.0), p(203.0, 200.0)];
    let bytes = encode_simple(&[flawed, speck], &[0xb0, 0x01]).unwrap();
    let font = font_with(vec![
        (".notdef", Vec::new()),
        ("A", bytes.clone()),
        ("B", bytes),
        // C places a second A by a point number of the first.
        ("C", composite(&[offset(2, 0.0, 0.0), Comp { anchor: Anchor::Points(0, 0), ..offset(2, 0.0, 0.0) }], [0, 0, 203, 203])),
    ]);
    let clean = |overlaps, basic, glyphs: &[&str]| {
        let options = OutlineOptions {
            glyphs: glyphs.iter().map(|g| g.to_string()).collect(),
            tolerance: Some(0.0),
            ..OutlineOptions::new(OutlineAction::Clean { overlaps, basic, keep_order: true })
        };
        repair_report(&font, &options).unwrap()
    };
    let square_set = as_set(&pts(&[(0, 0), (0, 100), (100, 100), (100, 0)]));

    let report = clean(true, true, &["A"]);
    assert_eq!(report.result.changed, ["A"]);
    let w = read_back(&report.result.font);
    assert_eq!(points(&w, 1).len(), 1, "the speck goes");
    assert_eq!(points(&w, 1)[0].len(), 4);
    assert_eq!(as_set(&points(&w, 1)[0]), square_set);
    assert!(matches!(&w.glyphs[1].parsed, Parsed::Simple { instructions, .. } if instructions.is_empty()));

    let w = read_back(&clean(false, true, &["A"]).result.font);
    assert_eq!(points(&w, 1).len(), 2, "without the overlap tests the speck stays");
    assert_eq!(points(&w, 1)[0].len(), 4);

    // B's point numbers are in use: it stays and is reported.
    let report = clean(true, true, &["B"]);
    assert!(report.result.changed.is_empty());
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].glyph, "B");
    assert_eq!(report.result.font, font);
}
