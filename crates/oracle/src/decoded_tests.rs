//! `COLR`, `CPAL`, `CFF ` and `CFF2` compared value by value: pairs of fonts built in code that
//! differ in one value, and pairs that store the same values in another way.

use std::sync::OnceLock;

use glyphcraft_cff::cff2::{Blend, BlendOp, BlendStem, Cff2Font, Cff2Glyph, Cff2Hints, RegionAxis, write_cff2};
use glyphcraft_cff::cid::{CidFont, CidGlyph, FontDict, Ros};
use glyphcraft_cff::{CharstringHints, Mask, Number, PathOp, StemHint, Widths};
use skrifa::raw::TableProvider;
use skrifa::raw::types::GlyphId;
use skrifa::{FontRef, MetadataProvider};

use crate::tests::{build, sample, table, variable_layout_font, with_tables};
use crate::values::Found;
use crate::{AllowList, Difference, Status, compare, variable};

fn d(key: &str, ours: &str, theirs: &str) -> Difference {
    Difference { key: key.into(), ours: ours.into(), theirs: theirs.into() }
}

/// The sample font, compiled once.
fn plain() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build(&sample(), 0))
}

/// The sample font with `data` as its table `tag`.
fn with(tag: &[u8; 4], data: Vec<u8>) -> Vec<u8> {
    with_tables(plain(), |f| f.insert(*tag, data))
}

/// The differences and the status of `tag` in the sample font holding `ours` against `theirs`.
fn compared(tag: &[u8; 4], ours: Vec<u8>, theirs: Vec<u8>) -> (Vec<Difference>, Status) {
    let c = compare::compare(&with(tag, ours), &with(tag, theirs)).unwrap();
    let t = table(&c, std::str::from_utf8(tag).unwrap());
    (t.differences.clone(), t.status)
}

fn gid(name: &str) -> u16 {
    let font = FontRef::new(plain()).unwrap();
    let found = font.glyph_names().iter().find(|(_, n)| n.as_str() == name).unwrap().0;
    u16::try_from(found.to_u32()).unwrap()
}

// ── COLR ───────────────────────────────────────────────────────────────────────────────────────

fn be16(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn be24(v: usize) -> [u8; 3] {
    let [_, a, b, c] = (v as u32).to_be_bytes();
    [a, b, c]
}

/// `COLR` version 1 with one colour glyph, `A`. `list` is the layer list, `clip` the clip box,
/// `store` the variation store; `gap` unused bytes stand before the paint.
fn colr1(paint: &[u8], list: &[u8], clip: Option<[i16; 4]>, store: &[u8], gap: usize) -> Vec<u8> {
    let mut clips = Vec::new();
    if let Some(sides) = clip {
        clips.push(1);
        clips.extend(1u32.to_be_bytes());
        clips.extend(be16(&[gid("A"), gid("A")]));
        clips.extend(be24(12));
        clips.push(1);
        clips.extend(sides.iter().flat_map(|s| s.to_be_bytes()));
    }
    let base = 34;
    let at_list = base + 10 + gap + paint.len();
    let at_clips = at_list + list.len();
    let at_store = at_clips + clips.len();
    let offset = |at: usize, len: usize| if len == 0 { 0u32 } else { at as u32 }.to_be_bytes();
    let mut out = be16(&[1, 0, 0, 0, 0, 0, 0]);
    out.extend((base as u32).to_be_bytes());
    out.extend(offset(at_list, list.len()));
    out.extend(offset(at_clips, clips.len()));
    out.extend(0u32.to_be_bytes());
    out.extend(offset(at_store, store.len()));
    out.extend(1u32.to_be_bytes());
    out.extend(be16(&[gid("A")]));
    out.extend((10 + gap as u32).to_be_bytes());
    out.extend(vec![0xEE; gap]);
    for part in [paint, list, &clips, store] {
        out.extend(part);
    }
    out
}

fn solid(palette: u16) -> Vec<u8> {
    let mut out = vec![2];
    out.extend(be16(&[palette, 0x4000]));
    out
}

/// `glyph` filled with `fill`.
fn filled(glyph: &str, fill: &[u8]) -> Vec<u8> {
    let mut out = vec![10];
    out.extend(be24(6));
    out.extend(be16(&[gid(glyph)]));
    out.extend(fill);
    out
}

/// A linear gradient of two stops, the first at `x0`; with a variation index for its points, the
/// variable form.
fn gradient(x0: i16, index: Option<u32>) -> Vec<u8> {
    let mut out = vec![if index.is_some() { 5 } else { 4 }];
    out.extend(be24(if index.is_some() { 20 } else { 16 }));
    out.extend([x0, 1, 200, 2, 3, 300].iter().flat_map(|v| v.to_be_bytes()));
    out.extend(index.map(u32::to_be_bytes).into_iter().flatten());
    // The colour line: pad, two stops.
    out.extend([0, 0, 2]);
    for (at, palette) in [(0u16, 0u16), (0x4000, 1)] {
        out.extend(be16(&[at, palette, 0x4000]));
        if index.is_some() {
            out.extend(u32::MAX.to_be_bytes());
        }
    }
    out
}

/// A variation store with one region, 0 to 1 on the first axis, and one item of `delta`.
fn store(delta: i8) -> Vec<u8> {
    let mut out = be16(&[1, 0, 12, 1, 0, 22]);
    out.extend(be16(&[1, 1, 0, 0x4000, 0x4000]));
    out.extend(be16(&[1, 0, 1, 0]));
    out.extend(delta.to_be_bytes());
    out
}

fn paint(paint: Vec<u8>) -> Vec<u8> {
    colr1(&paint, &[], None, &[], 0)
}

/// `COLR` version 0: `A` drawn with layers of a glyph and a palette index.
fn colr0(layers: &[(&str, u16)]) -> Vec<u8> {
    let mut out = be16(&[0, 1, 0, 14, 0, 20, layers.len() as u16]);
    out.extend(be16(&[gid("A"), 0, layers.len() as u16]));
    for (glyph, palette) in layers {
        out.extend(be16(&[gid(glyph), *palette]));
    }
    out
}

/// A layer list whose entries are the paints of `layers`, each written where `shared` says no.
fn layers(layers: &[Vec<u8>], shared: bool) -> Vec<u8> {
    let start = 4 + 4 * layers.len();
    let mut offsets = Vec::new();
    let mut paints: Vec<u8> = Vec::new();
    let mut seen: Vec<(&Vec<u8>, usize)> = Vec::new();
    for l in layers {
        let known = seen.iter().find(|(s, _)| shared && *s == l).map(|(_, at)| *at);
        let at = known.unwrap_or(start + paints.len());
        if known.is_none() {
            seen.push((l, at));
            paints.extend(l);
        }
        offsets.extend((at as u32).to_be_bytes());
    }
    [(layers.len() as u32).to_be_bytes().to_vec(), offsets, paints].concat()
}

/// The paint that draws the first `count` layers of the layer list.
fn stack(count: u8) -> Vec<u8> {
    vec![1, count, 0, 0, 0, 0]
}

#[test]
fn a_number_of_a_paint_is_a_difference_of_its_own() {
    let font = |x0| paint(filled("B", &gradient(x0, None)));
    assert_eq!(compared(b"COLR", font(10), font(20)), (vec![d("COLR A fill x0", "10", "20")], Status::Different));
}

#[test]
fn the_glyph_a_paint_draws_is_named() {
    let (diffs, _) = compared(b"COLR", paint(filled("B", &solid(0))), paint(filled("A", &solid(0))));
    assert_eq!(diffs, [d("COLR A glyph", "B", "A (the base glyph)")]);
}

#[test]
fn paints_of_different_kinds_and_a_layer_more_are_named() {
    let (diffs, _) = compared(b"COLR", paint(filled("B", &solid(0))), paint(filled("B", &gradient(10, None))));
    assert_eq!(diffs, [d("COLR A fill paint", "solid", "linear gradient")]);
    let (diffs, _) = compared(b"COLR", colr0(&[("A", 0), ("B", 1), ("z", 2)]), colr0(&[("A", 0), ("B", 1)]));
    assert_eq!(diffs, [d("COLR A layers", "3 layers", "2 layers")]);
}

#[test]
fn a_side_of_a_clip_box_is_a_difference() {
    let font = |top| colr1(&filled("B", &solid(0)), &[], Some([0, -10, 500, top]), &[], 0);
    assert_eq!(compared(b"COLR", font(700), font(720)).0, [d("COLR A clip box", "0 -10 500 700", "0 -10 500 720")]);
    let none = paint(filled("B", &solid(0)));
    assert_eq!(compared(b"COLR", none, font(720)).0, [d("COLR A clip box", "absent", "0 -10 500 720")]);
}

#[test]
fn a_delta_of_a_paint_is_a_difference_and_a_variable_paint_without_any_is_the_static_one() {
    let font = |delta| colr1(&filled("B", &gradient(10, Some(0))), &[], None, &store(delta), 0);
    let (diffs, _) = compared(b"COLR", font(20), font(25));
    assert_eq!(diffs, [d("COLR A fill x0", "10 (axis 0 0..1..1: +20)", "10 (axis 0 0..1..1: +25)")]);
    let still = colr1(&filled("B", &gradient(10, Some(u32::MAX))), &[], None, &store(20), 0);
    assert_eq!(compared(b"COLR", still, paint(filled("B", &gradient(10, None)))), (vec![], Status::Equivalent));
}

#[test]
fn offsets_and_shared_paints_are_no_difference() {
    let glyph = filled("B", &solid(1));
    let apart = colr1(&stack(3), &layers(&[glyph.clone(), glyph.clone(), glyph.clone()], false), None, &[], 0);
    let shared = colr1(&stack(3), &layers(&[glyph.clone(), glyph.clone(), glyph.clone()], true), None, &[], 5);
    assert_ne!(apart, shared);
    assert_eq!(compared(b"COLR", apart.clone(), shared), (vec![], Status::Equivalent));
    let other = colr1(&stack(3), &layers(&[glyph.clone(), glyph, filled("B", &solid(2))], false), None, &[], 0);
    assert_eq!(compared(b"COLR", apart, other).0, [d("COLR A layer 2 fill palette index", "1", "2")]);
}

#[test]
fn version_0_layers_are_compared_with_each_other_and_with_version_1_paints() {
    let ours = colr0(&[("A", 0), ("B", 1)]);
    assert_eq!(
        compared(b"COLR", ours.clone(), colr0(&[("A", 0), ("B", 0xFFFF)])).0,
        [d("COLR A layer 1 fill palette index", "1", "the text colour")]
    );
    let theirs = colr1(&stack(2), &layers(&[filled("A", &solid(0)), filled("B", &solid(1))], false), None, &[], 0);
    assert_eq!(compared(b"COLR", ours, theirs).0, [d("COLR A form", "version 0 layers", "version 1 paint")]);
}

#[test]
fn a_paint_graph_that_never_ends_is_a_difference_and_ends() {
    let good = paint(filled("B", &solid(0)));
    // A translation of itself.
    let cyclic = paint(vec![14, 0, 0, 0, 0, 1, 0, 1]);
    let (diffs, _) = compared(b"COLR", cyclic, good.clone());
    assert_eq!(diffs, [d("COLR A", "unreadable: not compared: paints nested deeper than 64", "readable")]);
    // Each composite draws the next one twice, 2^30 paints in all.
    let mut doubling: Vec<u8> = (0..30).flat_map(|_| [32, 0, 0, 8, 3, 0, 0, 8]).collect();
    doubling.extend(solid(0));
    let (diffs, _) = compared(b"COLR", good, paint(doubling));
    assert_eq!(diffs, [d("COLR A", "readable", "unreadable: not compared: more than 65536 paints and colour stops")]);
}

#[test]
fn a_colr_table_cut_short_is_a_difference() {
    let good = paint(filled("B", &solid(0)));
    for len in 1..good.len() {
        let (diffs, status) = compared(b"COLR", good[..len].to_vec(), good.clone());
        assert_eq!((status, diffs.len()), (Status::Different, 1), "cut to {len} bytes: {diffs:?}");
        assert!(diffs[0].ours.starts_with("unreadable: ") && diffs[0].theirs == "readable", "cut to {len} bytes: {diffs:?}");
    }
}

// ── CPAL ───────────────────────────────────────────────────────────────────────────────────────

/// One palette of two colours; with `extra` (type, label, label of entry 1), version 1.
fn cpal(second: [u8; 4], extra: Option<(u32, u16, u16)>) -> Vec<u8> {
    let version = u16::from(extra.is_some());
    let colors = if extra.is_some() { 36 } else { 14 };
    let mut out = be16(&[version, 2, 1, 2, 0, colors, 0]);
    if let Some((kind, label, entry)) = extra {
        for at in [26u32, 30, 32] {
            out.extend(at.to_be_bytes());
        }
        out.extend(kind.to_be_bytes());
        out.extend(be16(&[label, 0xFFFF, entry]));
    }
    out.extend([1, 2, 3, 255]);
    out.extend(second);
    out
}

#[test]
fn a_colour_a_type_and_a_label_of_a_palette_are_differences() {
    // Blue, green, red, alpha.
    let (red, faint) = ([0, 0, 255, 255], [0, 0, 255, 128]);
    assert_eq!(compared(b"CPAL", cpal(red, None), cpal(faint, None)).0, [d("CPAL palette 0 entry 1", "#FF0000FF", "#FF000080")]);
    let none = 0xFFFF;
    assert_eq!(compared(b"CPAL", cpal(red, None), cpal(red, Some((0, none, none)))), (vec![], Status::Equivalent));
    let (diffs, _) = compared(b"CPAL", cpal(red, Some((1, none, none))), cpal(red, Some((2, none, none))));
    assert_eq!(diffs, [d("CPAL palette 0 type", "0x00000001", "0x00000002")]);
    // Name 1 is the family's.
    for (labelled, key) in [((0, 1, none), "CPAL palette 0 label"), ((0, none, 1), "CPAL entry 1 label")] {
        let (diffs, _) = compared(b"CPAL", cpal(red, Some((0, none, none))), cpal(red, Some(labelled)));
        assert_eq!((diffs.len(), diffs[0].key.as_str(), diffs[0].ours.as_str()), (1, key, "none"));
        assert!(diffs[0].theirs.contains("Oracle Test"), "{diffs:?}");
    }
}

// ── CFF and CFF2 ───────────────────────────────────────────────────────────────────────────────

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<PathOp> {
    vec![PathOp::MoveTo((x0, y0)), PathOp::LineTo((x1, y0)), PathOp::LineTo((x1, y1)), PathOp::LineTo((x0, y1))]
}

fn stem(edge: f64, width: f64) -> StemHint {
    StemHint { edge, width }
}

/// Names and advances of a font's glyphs.
fn glyphs_of(bytes: &[u8]) -> Vec<(String, f64)> {
    let font = FontRef::new(bytes).unwrap();
    let (names, hmtx) = (font.glyph_names(), font.hmtx().unwrap());
    (0..u32::from(font.maxp().unwrap().num_glyphs()))
        .map(GlyphId::new)
        .map(|g| (names.get(g).unwrap().as_str().to_string(), f64::from(hmtx.advance(g).unwrap())))
        .collect()
}

/// A `CFF ` font of the sample's glyphs with alignment zones; `A` has two stems each way, a hint
/// mask at its start and at its third point, and a counter mask.
fn cff(edit: impl FnOnce(&mut glyphcraft_cff::Font)) -> Vec<u8> {
    let glyphs = glyphs_of(plain())
        .into_iter()
        .map(|(name, advance)| {
            let a = name == "A";
            let hints = a.then(|| CharstringHints {
                h_stems: vec![stem(0.0, 20.0), stem(680.0, 20.0)],
                v_stems: vec![stem(60.0, 80.0), stem(480.0, 80.0)],
                masks: vec![(0, mask([true, false], [true, false])), (2, mask([false, true], [true, true]))],
                counters: vec![mask([true, true], [false, false])],
                flex: Vec::new(),
            });
            glyphcraft_cff::Glyph { name, advance, path: if a { rect(60.0, 0.0, 560.0, 700.0) } else { Vec::new() }, hints }
        })
        .collect();
    let mut font = glyphcraft_cff::Font { name: "Oracle-Test".into(), glyphs, ..Default::default() };
    font.top.full_name = Some("Oracle Test".into());
    font.private.blue_values = [-10, 0, 700, 710].map(Number::Int).to_vec();
    edit(&mut font);
    glyphcraft_cff::build(&font).unwrap().table
}

fn mask(h: [bool; 2], v: [bool; 2]) -> Mask {
    Mask { h: h.to_vec(), v: v.to_vec() }
}

fn hints_of_a(font: &mut glyphcraft_cff::Font) -> &mut CharstringHints {
    font.glyphs.iter_mut().find(|g| g.name == "A").unwrap().hints.as_mut().unwrap()
}

#[test]
fn a_dict_value_is_a_difference_of_its_own() {
    let plain = cff(|_| {});
    let check = |edit: fn(&mut glyphcraft_cff::Font), expected: Difference| {
        assert_eq!(compared(b"CFF ", cff(edit), plain.clone()), (vec![expected], Status::Different));
    };
    check(|f| f.top.italic_angle = Number::Int(-12), d("CFF Top ItalicAngle", "-12", "0"));
    check(|f| f.top.full_name = Some("Other".into()), d("CFF Top FullName", "Other", "Oracle Test"));
    check(|f| f.top.weight = Some("Bold".into()), d("CFF Top Weight", "Bold", "absent"));
    check(|f| f.name = "Other".into(), d("CFF font name", "Other", "Oracle-Test"));
    check(|f| f.private.blue_scale = Number::Real(0.037), d("CFF Private BlueScale", "0.037", "0.039625"));
    check(|f| f.private.blue_values = [-10, 0, 700, 712].map(Number::Int).to_vec(), d("CFF Private BlueValues", "-10 0 700 712", "-10 0 700 710"));
    check(|f| f.private.std_hw = Some(Number::Int(20)), d("CFF Private StdHW", "20", "absent"));
    check(|f| f.private.family_blues = [-12, 0].map(Number::Int).to_vec(), d("CFF Private FamilyBlues", "-12 0", "none"));
}

#[test]
fn the_bytes_after_a_charset_are_no_difference_of_the_encoding() {
    let plain = cff(|_| {});
    // Glyph ids or ranges that name `dollar`, which the font has not, wherever the reading starts.
    let mut more = plain.clone();
    more.extend([0, 5, 0].repeat(20));
    assert_eq!(compared(b"CFF ", more, plain).0, []);
}

#[test]
fn a_stem_and_a_mask_are_differences_and_the_operators_are_not() {
    let plain = cff(|_| {});
    let check = |edit: fn(&mut glyphcraft_cff::Font), expected: Difference| {
        assert_eq!(compared(b"CFF ", cff(edit), plain.clone()).0, [expected]);
    };
    check(|f| hints_of_a(f).h_stems[0].width = 24.0, d("CFF A hstems", "0..24 680..700", "0..20 680..700"));
    check(|f| hints_of_a(f).v_stems[1].edge = 470.0, d("CFF A vstems", "60..140 470..550", "60..140 480..560"));
    check(|f| hints_of_a(f).masks[1].1 = mask([false, true], [true, false]), d("CFF A hintmask 2", "h2 v1 at 560 0", "h2 v1 v2 at 560 0"));
    check(|f| hints_of_a(f).masks[1].0 = 3, d("CFF A hintmask 2", "h2 v1 v2 at 560 700", "h2 v1 v2 at 560 0"));
    check(|f| hints_of_a(f).counters[0] = mask([true, true], [true, true]), d("CFF A countermask 1", "h1 h2 v1 v2", "h1 h2"));
    check(|f| hints_of_a(f).counters.clear(), d("CFF A countermasks", "none", "1 mask"));
    // Generic operators draw and hint the same.
    assert_eq!(compared(b"CFF ", cff(|f| f.specialise = false), plain.clone()), (vec![], Status::Equivalent));
}

#[test]
fn a_charstring_width_that_is_not_the_advance_is_a_difference() {
    let narrow = cff(|f| f.glyphs.iter_mut().find(|g| g.name == "A").unwrap().advance = 500.0);
    let (diffs, _) = compared(b"CFF ", narrow, cff(|_| {}));
    assert_eq!(diffs, [d("CFF A width", "500 in the charstring, 600 in hmtx", "600 in the charstring, 600 in hmtx")]);
}

/// A CID-keyed `CFF ` font of the sample's glyphs, CIDs from 0 on, in two sub-fonts.
fn cid(edit: impl FnOnce(&mut CidFont)) -> Vec<u8> {
    let glyphs = (0u32..)
        .zip(glyphs_of(plain()))
        .map(|(cid, (name, advance))| CidGlyph { cid, fd: 0, glyph: glyphcraft_cff::Glyph { name, advance, path: Vec::new(), hints: None } })
        .collect();
    let part = |name: &str| FontDict { name: name.into(), private: Default::default(), widths: Widths::Optimise };
    let mut font = CidFont {
        name: "Oracle-Test".into(),
        top: Default::default(),
        ros: Ros { registry: "Adobe".into(), ordering: "Identity".into(), supplement: 0 },
        cid_count: Some(9_000),
        version: None,
        font_dicts: vec![part("Oracle-One"), part("Oracle-Two")],
        glyphs,
        round_tolerance: 0.5,
        specialise: true,
    };
    edit(&mut font);
    glyphcraft_cff::cid::build(&font).unwrap().table
}

#[test]
fn a_glyphs_sub_font_and_cid_are_differences() {
    let plain = cid(|_| {});
    let check = |edit: fn(&mut CidFont), expected: Difference| {
        assert_eq!(compared(b"CFF ", cid(edit), plain.clone()).0, [expected]);
    };
    check(|f| f.glyphs.iter_mut().find(|g| g.glyph.name == "A").unwrap().fd = 1, d("CFF A FDSelect", "font 1", "font 0"));
    check(|f| f.font_dicts[1].private.std_vw = Some(Number::Int(80)), d("CFF font 1 Private StdVW", "80", "absent"));
    check(|f| f.font_dicts[1].name = "Oracle-Three".into(), d("CFF font 1 FontName", "Oracle-Three", "Oracle-Two"));
    check(|f| f.ros.supplement = 3, d("CFF Top ROS", "Adobe Identity 3", "Adobe Identity 0"));
    let last = glyphs_of(self::plain()).len() - 1;
    let (diffs, _) = compared(b"CFF ", cid(|f| f.glyphs.last_mut().unwrap().cid = 5_000), plain.clone());
    assert_eq!((diffs.len(), diffs[0].ours.as_str(), diffs[0].theirs.clone()), (1, "5000", last.to_string()), "{diffs:?}");
    assert!(diffs[0].key.ends_with(" CID"), "{diffs:?}");
}

/// A variable font with a `CFF2` table beside its outlines: `A` has one stem, 20 wide, that
/// moves by `moves` over the weight axis, and BlueScale grows by `scale`.
fn cff2(moves: f64, scale: f64) -> Vec<u8> {
    let (options, choices) = (glyphcraft_compile::Options::default(), glyphcraft_compile::var::VariableOptions::default());
    let plain = glyphcraft_compile::var::compile_variable(&variable_layout_font(), None, &options, &choices).unwrap().compiled.bytes;
    let point = |x: f64, y: f64| (Blend::fixed(x), Blend::fixed(y));
    let glyphs = glyphs_of(&plain)
        .into_iter()
        .map(|(name, _)| {
            let a = name == "A";
            let stem = BlendStem { edge: Blend { default: 100.0, deltas: vec![moves] }, width: Blend::fixed(20.0) };
            let path = vec![BlendOp::MoveTo(point(0.0, 100.0)), BlendOp::LineTo(point(200.0, 100.0)), BlendOp::LineTo(point(200.0, 120.0))];
            let hints = Cff2Hints { h_stems: vec![stem], v_stems: Vec::new(), masks: Vec::new(), counters: Vec::new() };
            Cff2Glyph { name, vsindex: 0, path: if a { path } else { Vec::new() }, hints: a.then_some(hints) }
        })
        .collect();
    let mut font = Cff2Font {
        axis_count: 1,
        regions: vec![vec![RegionAxis { start: 0.0, peak: 1.0, end: 1.0 }]],
        region_lists: vec![vec![0]],
        glyphs,
        round_tolerance: 0.5,
        ..Cff2Font::default()
    };
    font.private.blue_scale = Some(Blend { default: 0.037, deltas: vec![scale] });
    let table = write_cff2(&font).unwrap().table;
    with_tables(&plain, |f| f.insert(*b"CFF2", table))
}

#[test]
fn a_delta_of_a_cff2_value_and_of_a_stem_is_a_difference() {
    let rows = |ours: &[u8], theirs: &[u8]| {
        let c = variable::compare_variable(ours, theirs, None).unwrap();
        let of = |tag: &str| c.tables.iter().find(|t| t.tag == tag).unwrap().differences.clone();
        (of("CFF2"), of("hints"))
    };
    let plain = cff2(30.0, 0.002);
    assert_eq!(rows(&plain, &plain), (vec![], vec![]));

    let (dicts, hints) = rows(&cff2(30.0, 0.004), &plain);
    assert_eq!(dicts, [d("CFF2 font 0 Private BlueScale", "0.037 (wght 0..1..1: +0.004)", "0.037 (wght 0..1..1: +0.002)")]);
    assert!(hints.is_empty(), "{hints:?}");

    let (dicts, hints) = rows(&cff2(40.0, 0.002), &plain);
    assert!(dicts.is_empty(), "{dicts:?}");
    // Nothing at the default location, where the stems are the same.
    assert!(hints.iter().all(|h| h.key.starts_with("A hstems at ") && !h.key.ends_with("(wght=100)")), "{hints:?}");
    assert!(hints.iter().any(|h| (h.ours.as_str(), h.theirs.as_str()) == ("140..160", "130..150")), "{hints:?}");
}

// ── what is accepted ───────────────────────────────────────────────────────────────────────────

#[test]
fn the_built_in_list_accepts_the_explained_colour_and_hinting_differences_only() {
    let list = AllowList::builtin().unwrap();
    let accepts = |oracle: &str, source: &str, table: &str, d: Difference| list.find(oracle, source, table, &d).is_some();
    let solid = "glyphs3/COLRv1-solid.glyphs";
    assert!(accepts("fontc", solid, "COLR", d("COLR A glyph", "A.color0", "A (the base glyph)")));
    assert!(!accepts("fontc", solid, "COLR", d("COLR A glyph", "A.color0", "B")));
    assert!(!accepts("fontc", solid, "COLR", d("COLR A fill palette index", "1", "2")));
    assert!(!accepts("fontc", solid, "COLR", d("COLR A clip box", "0 0 1 1", "0 0 1 2")));
    assert!(!accepts("fontc", solid, "COLR", d("COLR A form", "version 0 layers", "version 1 paint")));
    assert!(accepts("fontmake", solid, "COLR", d("COLR A form", "version 0 layers", "version 1 paint")));

    assert!(accepts("fontmake", "x.ufo", "CFF", d("CFF Private BlueScale", "0.037", "0.05")));
    assert!(!accepts("fontmake", "x.ufo", "CFF", d("CFF Private BlueScale", "0.06", "0.05")));
    assert!(!accepts("fontmake", "x.ufo", "CFF", d("CFF Private BlueValues", "0 10", "0 12")));
    assert!(accepts("fontmake", "x.ufo", "CFF2", d("CFF2 font 0 Private BlueScale", "0.037 (wght 0..1..1: +0.002625)", "0.046875")));
    assert!(!accepts("fontmake", "x.ufo", "CFF2", d("CFF2 font 0 Private BlueScale", "0.039625", "0.046875")));
    assert!(accepts("fontmake", "x.glyphs", "CFF", d("CFF A hstems", "0..20", "none")));
    assert!(!accepts("fontmake", "x.glyphs", "CFF", d("CFF A hstems", "0..20", "0..24")));
}

#[test]
fn differences_past_the_most_kept_are_noticed() {
    let mut found = Found::default();
    for i in 0..compare::MAX_KEPT + 10 {
        found.push(i.to_string(), String::new(), String::new());
    }
    assert_eq!(found.0.len(), compare::MAX_KEPT + 1);
}
