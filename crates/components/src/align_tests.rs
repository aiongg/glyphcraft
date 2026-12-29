//! Automatic alignment on fonts built in code: the setups of `docs/spec/09-reusing-shapes.md`
//! § 5.4 and each stored alignment value.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_model::{Alignment, Anchor, Component, ComponentInfo, ComponentInfoBox, Font, Glyph, GlyphTable, Layer, Path, Shape, Transform};

use crate::align::{
    AlignMode, Standing, align_layer, aligned_components, aligned_placement, anchored_place, component_alignment, layer_alignment,
    released_components, standing,
};
use crate::propagate::AnchorCache;

fn built_in() -> glyphcraft_glyphdata::GlyphData {
    glyphcraft_glyphdata::GlyphData::new().unwrap()
}

pub(crate) const M: &str = "m01";

/// A font whose glyphs are exactly `glyphs`, on the one master `m01`.
pub(crate) fn font(glyphs: Vec<Glyph>) -> Font {
    let mut f = Font::new("Test");
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

/// A drawn glyph: one rectangle, a width and anchors.
pub(crate) fn drawn(name: &str, width: f64, rect: (f64, f64, f64, f64), anchors: &[(&str, f64, f64)]) -> Glyph {
    let mut g = Glyph::new(name);
    let mut l = Layer::new(M, width);
    l.shapes.push(Shape::Path(Path::rect(rect.0, rect.1, rect.2, rect.3)));
    l.anchors = anchors.iter().map(|(n, x, y)| Anchor::new(*n, *x, *y)).collect();
    g.layers.push(l);
    g
}

/// A glyph made of `parts`, with a stale width of 1.
pub(crate) fn composite(name: &str, parts: Vec<Component>) -> Glyph {
    let mut g = Glyph::new(name);
    let mut l = Layer::new(M, 1.0);
    l.shapes = parts.into_iter().map(Shape::Component).collect();
    g.layers.push(l);
    g
}

pub(crate) fn part(glyph: &str) -> Component {
    Component::new(glyph, 0.0, 0.0)
}

pub(crate) fn part_at(glyph: &str, x: f64, y: f64) -> Component {
    Component::new(glyph, x, y)
}

pub(crate) fn with_info(mut c: Component, info: ComponentInfo) -> Component {
    c.info = ComponentInfoBox::new(info);
    c
}

pub(crate) fn scaled(glyph: &str, x: f64, y: f64, sx: f64, sy: f64) -> Component {
    let mut c = Component::new(glyph, 0.0, 0.0);
    c.transform = Transform::Decomposed { pos: (x, y), scale: (sx, sy), angle: 0.0, slant: (0.0, 0.0) };
    c
}

/// `A`: width 600, outline 20–580, `top` at (300, 700), `bottom` at (300, 0).
pub(crate) fn letter_a() -> Glyph {
    drawn("A", 600.0, (20.0, 0.0, 580.0, 700.0), &[("top", 300.0, 700.0), ("bottom", 300.0, 0.0), ("top_viet", 350.0, 720.0)])
}

/// A zero-width top mark: `_top` at (0, 500), `top` at (0, 650).
pub(crate) fn top_mark(name: &str) -> Glyph {
    drawn(name, 0.0, (-50.0, 520.0, 50.0, 620.0), &[("_top", 0.0, 500.0), ("top", 0.0, 650.0)])
}

/// The position of the component at shape index `i` of `glyph`'s master layer in `layer`.
pub(crate) fn pos(layer: &Layer, i: usize) -> (f64, f64) {
    match &layer.shapes[i] {
        Shape::Component(c) => {
            let k = c.affine().as_coeffs();
            (k[4], k[5])
        }
        other => panic!("shape {i} is not a component: {other:?}"),
    }
}

fn aligned(f: &Font, glyph: &str) -> Layer {
    align_layer(f, &built_in(), glyph, M).unwrap().unwrap_or_else(|| panic!("{glyph} should change"))
}

#[test]
fn a_mark_puts_its_underscore_anchor_on_the_base_anchor() {
    let f = font(vec![letter_a(), top_mark("acutecomb"), composite("Aacute", vec![part_at("A", 37.0, 11.0), part("acutecomb")])]);
    let l = aligned(&f, "Aacute");
    assert_eq!(pos(&l, 0), (0.0, 0.0), "the base sits at the origin");
    assert_eq!(pos(&l, 1), (300.0, 200.0), "_top (0, 500) lands on top (300, 700)");
    assert_eq!(l.width, 600.0, "the width is the base's");
    // Aligned again, nothing moves.
    let mut again = f.clone();
    again.glyphs.get_mut("Aacute").unwrap().layers[0] = l;
    assert_eq!(align_layer(&again, &built_in(), "Aacute", M).unwrap(), None);
}

#[test]
fn marks_stack_in_the_order_they_were_added() {
    let f = font(vec![
        letter_a(),
        top_mark("acutecomb"),
        top_mark("gravecomb"),
        composite("Aacutegrave", vec![part("A"), part("acutecomb"), part("gravecomb")]),
    ]);
    let l = aligned(&f, "Aacutegrave");
    assert_eq!(pos(&l, 1), (300.0, 200.0));
    assert_eq!(pos(&l, 2), (300.0, 350.0), "the grave sits on the acute's top at (300, 850)");
}

#[test]
fn the_anchor_attribute_picks_an_alternative_and_falls_back_when_it_is_gone() {
    let viet = with_info(part("acutecomb"), ComponentInfo { anchor: Some("top_viet".into()), ..Default::default() });
    let gone = with_info(part("acutecomb"), ComponentInfo { anchor: Some("top_gone".into()), ..Default::default() });
    let f = font(vec![letter_a(), top_mark("acutecomb"), composite("viet", vec![part("A"), viet]), composite("gone", vec![part("A"), gone])]);
    assert_eq!(pos(&aligned(&f, "viet"), 1), (350.0, 220.0), "top_viet at (350, 720)");
    assert_eq!(pos(&aligned(&f, "gone"), 1), (300.0, 200.0), "a vanished name falls back to top");
}

#[test]
fn a_vertically_flipped_mark_attaches_through_its_swapped_anchor() {
    // A turned comma: its `_bottom` is on top once flipped, and attaches to `top`.
    let comma = drawn("commaaccentcomb", 0.0, (-30.0, -200.0, 30.0, -20.0), &[("_bottom", 0.0, 10.0), ("bottom", 0.0, -220.0)]);
    let f = font(vec![letter_a(), comma, composite("Acomma", vec![part("A"), scaled("commaaccentcomb", 0.0, 0.0, 1.0, -1.0)])]);
    let l = aligned(&f, "Acomma");
    assert_eq!(pos(&l, 1), (300.0, 710.0), "flipped `_bottom` (0, -10) meets top (300, 700)");
    match &l.shapes[1] {
        Shape::Component(c) => assert!(matches!(c.transform, Transform::Decomposed { scale: (1.0, -1.0), .. }), "the flip is kept"),
        _ => panic!("not a component"),
    }
}

#[test]
fn a_flipped_mark_hangs_at_the_plain_anchor_where_no_base_has_its_longer_name() {
    let acute = drawn("acutecomb.case", 0.0, (-30.0, 720.0, 30.0, 900.0), &[("_UCtop", 0.0, 700.0)]);
    let base = drawn("A", 600.0, (0.0, 0.0, 600.0, 700.0), &[("UCtop", 300.0, 700.0), ("bottom", 320.0, 0.0)]);
    let f = font(vec![base, acute, composite("Abelow", vec![part("A"), scaled("acutecomb.case", 0.0, 0.0, 1.0, -1.0)])]);
    assert_eq!(pos(&aligned(&f, "Abelow"), 1), (320.0, 700.0), "flipped `_UCtop` (0, -700) meets bottom (320, 0)");
    let l = f.glyph("Abelow").unwrap().layers[0].clone();
    assert_eq!(crate::describe::anchor_choices(&f, None, &l, 1), ["bottom"]);
}

/// The anchor menu names anchors as the flips leave them: the flipped comma offers the places
/// above the letter, which alignment then takes.
#[test]
fn a_flipped_mark_is_offered_the_anchors_it_attaches_to() {
    use crate::describe::{anchor_choices, component_box};
    let comma = drawn("commaaccentcomb", 0.0, (-30.0, -200.0, 30.0, -20.0), &[("_bottom", 0.0, 10.0)]);
    let mut f = font(vec![letter_a(), comma, composite("Acomma", vec![part("A"), scaled("commaaccentcomb", 0.0, 0.0, 1.0, -1.0)])]);
    let l = f.glyph("Acomma").unwrap().layers[0].clone();
    assert_eq!(anchor_choices(&f, None, &l, 1), ["top", "top_viet"]);
    assert_eq!(component_box(&f, None, "Acomma", &l, &[1]).unwrap().anchor.as_deref(), Some("top"));
    if let Shape::Component(c) = &mut f.glyphs.get_mut("Acomma").unwrap().layers[0].shapes[1] {
        c.info.anchor = Some("top_viet".into());
    }
    assert_eq!(pos(&aligned(&f, "Acomma"), 1), (350.0, 730.0), "flipped `_bottom` (0, -10) meets top_viet (350, 720)");
}

#[test]
fn several_bases_sit_side_by_side_and_marks_follow_the_base_before_them() {
    let n = drawn("n", 500.0, (50.0, 0.0, 450.0, 500.0), &[("top", 250.0, 500.0)]);
    let o = drawn("o", 520.0, (40.0, 0.0, 480.0, 500.0), &[("top", 260.0, 500.0)]);
    let f = font(vec![n, o, top_mark("acutecomb"), composite("n_o", vec![part("n"), part("acutecomb"), part_at("o", 3.0, 4.0), part("acutecomb")])]);
    let l = aligned(&f, "n_o");
    assert_eq!(pos(&l, 1), (250.0, 0.0), "the first acute sits on n");
    assert_eq!(pos(&l, 2), (500.0, 0.0), "o follows n's advance");
    assert_eq!(pos(&l, 3), (760.0, 0.0), "the second acute sits on o, not on n");
    assert_eq!(l.width, 1020.0, "the advances add up; the font has no kerning");
}

#[test]
fn a_mark_without_a_matching_anchor_stays_put_and_is_reported() {
    let bare = drawn("bare", 400.0, (0.0, 0.0, 400.0, 500.0), &[]);
    let wide_mark = drawn("widecomb", 300.0, (0.0, 520.0, 300.0, 620.0), &[("_top", 150.0, 500.0)]);
    let forced = |x, y| with_info(part_at("widecomb", x, y), ComponentInfo { alignment: Alignment::Forced, ..Default::default() });
    let f = font(vec![bare, wide_mark, letter_a(), composite("barewide", vec![part("bare"), forced(9.0, 9.0), part_at("A", 3.0, 0.0)])]);
    let l = aligned(&f, "barewide");
    assert_eq!(pos(&l, 1), (9.0, 9.0), "the mark stays where it was");
    assert_eq!(pos(&l, 2), (400.0, 0.0), "the next base follows the first, not the mark");
    assert_eq!(l.width, 1000.0, "the mark's 300 units add nothing");
    let g = f.glyph("barewide").unwrap();
    let found = layer_alignment(&f, g, &g.layers[0], &mut AnchorCache::new(&built_in())).unwrap();
    assert_eq!(found.unattached, [1]);
    assert!(found.attachments.iter().all(|a| a.shape != 1), "an unattached mark has no anchor position");
    // A mark alone on the layer is its base.
    let alone =
        font(vec![drawn("widecomb", 300.0, (0.0, 520.0, 300.0, 620.0), &[("_top", 150.0, 500.0)]), composite("solo", vec![forced(5.0, 0.0)])]);
    let solo = alone.glyph("solo").unwrap();
    assert!(layer_alignment(&alone, solo, &solo.layers[0], &mut AnchorCache::new(&built_in())).unwrap().unattached.is_empty());
    assert_eq!(aligned(&alone, "solo").width, 300.0);
}

/// A mark names the anchor that holds it, the letters beside each other are held by nothing.
#[test]
fn what_holds_a_component_is_known_by_name() {
    let stem = drawn("stem", 120.0, (20.0, 0.0, 100.0, 500.0), &[("#exit", 100.0, 400.0)]);
    let arch = drawn("arch", 300.0, (0.0, 300.0, 300.0, 500.0), &[("#entry", 0.0, 400.0)]);
    let free = with_info(part("A"), ComponentInfo { alignment: Alignment::Disabled, ..ComponentInfo::default() });
    let forced = with_info(part("A"), ComponentInfo { alignment: Alignment::Forced, ..ComponentInfo::default() });
    let viet = with_info(part("acute"), ComponentInfo { anchor: Some("top_viet".into()), ..ComponentInfo::default() });
    let f = font(vec![
        letter_a(),
        top_mark("acute"),
        stem,
        arch,
        composite("AAacute", vec![forced, free, part("acute"), viet, part("A")]),
        composite("m", vec![part("stem"), part("arch")]),
        composite("Alpha", vec![part("A")]),
    ]);
    let of = |name: &str| {
        let g = f.glyph(name).unwrap();
        standing(&f, &built_in(), g, g.layer(M).unwrap()).unwrap()
    };
    let held = |name: &str| Standing::Held(name.to_string());
    assert_eq!(of("AAacute"), [(0, Standing::Beside), (2, held("top")), (3, held("top_viet"))], "the last letter is released");
    assert_eq!(of("m"), [(0, Standing::Beside), (1, held("exit"))]);
    assert_eq!(of("Alpha"), [(0, Standing::Alone)]);
    assert!(of("A").is_empty());
}

/// Pixels of the Pixel tool, whatever their glyph's width, are drawing on top of the letters: width, places, marks and
/// what holds a component stay as they are without them.
#[test]
fn painted_pixels_take_no_part_in_the_alignment() {
    let pixel = |x: f64| with_info(part_at("pixel", x, 200.0), ComponentInfo { alignment: Alignment::Disabled, ..ComponentInfo::default() });
    let mut one = drawn("one", 500.0, (0.0, 0.0, 100.0, 700.0), &[]);
    one.info.category = Some("Number".into());
    let f = font(vec![
        letter_a(),
        top_mark("acutecomb"),
        one,
        drawn("pixel", 600.0, (0.0, 0.0, 100.0, 100.0), &[]),
        composite("AAacute", vec![part("A"), part("A"), pixel(300.0), pixel(800.0), part("acutecomb")]),
        composite("AAplain", vec![part("A"), part("A"), part("acutecomb")]),
        composite("onesuperior", vec![part_at("one", 0.0, 300.0), pixel(400.0)]),
        composite("dots", vec![pixel(100.0), pixel(300.0)]),
    ]);
    let with = aligned(&f, "AAacute");
    assert_eq!(with.width, 1200.0);
    assert_eq!([pos(&with, 1), pos(&with, 2), pos(&with, 3)], [(600.0, 0.0), (300.0, 200.0), (800.0, 200.0)]);
    let number = aligned(&f, "onesuperior");
    assert_eq!((number.width, pos(&number, 0)), (500.0, (0.0, 300.0)), "a number alone keeps its height");
    assert!(align_layer(&f, &built_in(), "dots", M).unwrap().is_none(), "a glyph of pixels keeps its width");
    let g = f.glyph("onesuperior").unwrap();
    assert_eq!(standing(&f, &built_in(), g, g.layer(M).unwrap()).unwrap(), [(0, Standing::Alone)]);
    assert_eq!(pos(&aligned(&f, "AAplain"), 2), pos(&with, 4), "the mark sits where it sits without the pixels");
}

#[test]
fn exit_and_entry_anchors_connect_bases() {
    let stem = drawn("_part.stem", 120.0, (20.0, 0.0, 100.0, 500.0), &[("#exit", 100.0, 400.0)]);
    let arch = drawn("_part.arch", 300.0, (0.0, 300.0, 300.0, 500.0), &[("#entry", 0.0, 400.0), ("#exit", 300.0, 400.0)]);
    let f = font(vec![stem, arch, composite("m", vec![part("_part.stem"), part("_part.arch"), part("_part.arch")])]);
    let l = aligned(&f, "m");
    assert_eq!(pos(&l, 1), (100.0, 0.0), "#entry meets the stem's #exit, not its advance at 120");
    assert_eq!(pos(&l, 2), (400.0, 0.0), "the chain continues from the first arch's #exit");
    assert_eq!(l.width, 700.0, "the width ends at the last base's advance");
}

/// The first letter of a right-to-left ligature: 300 wide, outline 20–280, joined at its left edge.
fn rtl_first() -> Glyph {
    drawn("_part.first", 300.0, (20.0, 0.0, 280.0, 500.0), &[("#exit", 0.0, 40.0), ("top", 150.0, 700.0)])
}

/// The last letter: 200 wide, outline 15–190, joined at its right edge.
fn rtl_last() -> Glyph {
    drawn("_part.last", 200.0, (15.0, 0.0, 190.0, 500.0), &[("#entry", 200.0, 10.0)])
}

/// `f` with `layer` as the master layer of `glyph` is aligned as it stands.
fn assert_settled(f: &Font, glyph: &str, layer: &Layer) {
    let mut again = f.clone();
    again.glyphs.get_mut(glyph).unwrap().layers[0] = layer.clone();
    assert_eq!(align_layer(&again, &built_in(), glyph, M).unwrap(), None, "a second run changes nothing");
}

#[test]
fn bases_joined_towards_the_left_start_at_the_origin() {
    use crate::metrics::{DerivedMetrics, derived_metrics};
    let f = font(vec![rtl_first(), rtl_last(), composite("lig", vec![part("_part.first"), part("_part.last")])]);
    let l = aligned(&f, "lig");
    assert_eq!(pos(&l, 0), (200.0, 0.0), "the first base makes room for the one joined to its left");
    assert_eq!(pos(&l, 1), (0.0, 30.0), "#entry (200, 10) meets #exit (200, 40)");
    assert_eq!(l.width, 500.0);
    assert_eq!(derived_metrics(&f, &built_in(), "lig", M).unwrap(), Some(DerivedMetrics { width: 500.0, lsb: Some(15.0), rsb: Some(20.0) }));
    assert_settled(&f, "lig", &l);
}

#[test]
fn a_chain_towards_the_left_moves_with_its_marks_and_offsets() {
    let middle = drawn("_part.middle", 200.0, (0.0, 0.0, 200.0, 500.0), &[("#entry", 200.0, 40.0), ("#exit", 10.0, 40.0), ("top", 100.0, 600.0)]);
    let last = drawn("_part.end", 250.0, (0.0, 0.0, 250.0, 500.0), &[("#entry", 240.0, 40.0), ("top", 120.0, 650.0)]);
    let off = with_info(part_at("acutecomb", 9.0, 9.0), ComponentInfo { alignment: Alignment::Disabled, ..Default::default() });
    // Beside a mark placed by hand only a forced letter goes on standing in the row.
    let first = with_info(part("_part.first"), ComponentInfo { alignment: Alignment::Forced, ..Default::default() });
    let mark = || part("acutecomb");
    let mut lig = composite("lig", vec![first, mark(), part("_part.middle"), mark(), part("_part.end"), mark(), off]);
    lig.info.metrics_keys.left = Some("=+20".into());
    lig.info.metrics_keys.right = Some("=+30".into());
    let f = font(vec![rtl_first(), middle, last, top_mark("acutecomb"), lig]);
    let l = aligned(&f, "lig");
    // The boxes: the end 20–270, the middle 250–450, the first 450–750.
    assert_eq!([0, 2, 4].map(|i| pos(&l, i)), [(450.0, 0.0), (250.0, 0.0), (20.0, 0.0)]);
    assert_eq!([1, 3, 5].map(|i| pos(&l, i)), [(600.0, 200.0), (350.0, 100.0), (140.0, 150.0)], "each mark sits on its own base");
    assert_eq!(pos(&l, 6), (9.0, 9.0), "a mark that is not aligned stays");
    assert_eq!(l.width, 780.0, "730 from the leftmost to the rightmost box, plus 20 and 30");
    assert_settled(&f, "lig", &l);
}

#[test]
fn flipped_bases_join_towards_the_left_inside_their_boxes() {
    // Flipped, `#exit` at the left edge is `#entry` at the right one, and the other way round.
    let turned_last = drawn("_part.lastflip", 200.0, (15.0, 0.0, 190.0, 500.0), &[("#exit", 0.0, 40.0)]);
    let turned_first = drawn("_part.firstflip", 300.0, (20.0, 0.0, 280.0, 500.0), &[("#entry", 300.0, 10.0)]);
    let f = font(vec![
        rtl_first(),
        rtl_last(),
        turned_last,
        turned_first,
        composite("last", vec![part("_part.first"), scaled("_part.lastflip", 0.0, 0.0, -1.0, 1.0)]),
        composite("first", vec![scaled("_part.firstflip", 0.0, 0.0, -1.0, 1.0), part("_part.last")]),
    ]);
    let l = aligned(&f, "last");
    assert_eq!((pos(&l, 0), pos(&l, 1), l.width), ((200.0, 0.0), (200.0, 0.0), 500.0), "the flipped part fills 0–200");
    assert_settled(&f, "last", &l);
    let l = aligned(&f, "first");
    assert_eq!((pos(&l, 0), pos(&l, 1), l.width), ((500.0, 0.0), (0.0, 0.0), 500.0), "the flipped part fills 200–500");
    assert_settled(&f, "first", &l);
}

#[test]
fn a_chain_towards_the_left_stays_between_the_bases_around_it() {
    let f = font(vec![letter_a(), rtl_first(), rtl_last(), composite("mid", vec![part("A"), part("_part.first"), part("_part.last"), part("A")])]);
    let l = aligned(&f, "mid");
    assert_eq!([0, 1, 2, 3].map(|i| pos(&l, i).0), [0.0, 800.0, 600.0, 1100.0]);
    assert_eq!(l.width, 1700.0);
}

#[test]
fn a_base_joined_to_one_that_is_not_aligned_stays_joined() {
    let off = with_info(part_at("_part.first", 50.0, 0.0), ComponentInfo { alignment: Alignment::Disabled, ..Default::default() });
    let f = font(vec![rtl_first(), rtl_last(), composite("lig", vec![off, part("_part.last")])]);
    let l = aligned(&f, "lig");
    assert_eq!((pos(&l, 0), pos(&l, 1)), ((50.0, 0.0), (-150.0, 30.0)));
    assert_eq!(l.width, 1.0, "the width is the designer's: the first base is placed by hand");
}

#[test]
fn a_joined_base_inside_the_box_before_it_does_not_narrow_the_composite() {
    let stem = drawn("_part.stem", 120.0, (20.0, 0.0, 100.0, 500.0), &[("#exit", 40.0, 400.0)]);
    let bar = drawn("_part.bar", 50.0, (0.0, 380.0, 50.0, 420.0), &[("#entry", 0.0, 400.0)]);
    let f = font(vec![stem, bar, composite("barred", vec![part("_part.stem"), part("_part.bar")])]);
    let l = aligned(&f, "barred");
    assert_eq!((pos(&l, 1), l.width), ((40.0, 0.0), 120.0), "the bar's box 40–90 ends inside the stem's");
}

#[test]
fn a_numbered_anchor_attribute_reaches_its_ligature_base() {
    let f_glyph = drawn("f", 300.0, (40.0, 0.0, 260.0, 700.0), &[("top", 150.0, 700.0)]);
    let first = with_info(part("acutecomb"), ComponentInfo { anchor: Some("top_1".into()), ..Default::default() });
    let f = font(vec![f_glyph, top_mark("acutecomb"), composite("f_f", vec![part("f"), part("f"), first])]);
    let l = aligned(&f, "f_f");
    assert_eq!(pos(&l, 1), (300.0, 0.0));
    assert_eq!(pos(&l, 2), (150.0, 200.0), "top_1 is the first f's top, though the second f came last");
}

#[test]
fn a_single_number_component_aligns_horizontally_and_keeps_its_height() {
    let six = drawn("six", 560.0, (40.0, -10.0, 520.0, 710.0), &[]);
    let mut nine = composite("nine", vec![scaled("six", 7.0, 700.0, -1.0, -1.0)]);
    nine.unicodes.push(0x39);
    let f = font(vec![six, nine]);
    assert_eq!(component_alignment(&f, &built_in(), f.glyph("nine").unwrap(), &f.glyph("nine").unwrap().layers[0], 0), Some(AlignMode::Horizontal));
    let l = aligned(&f, "nine");
    assert_eq!(pos(&l, 0), (560.0, 700.0), "turned around, it is shifted by its width; the height is the designer's");
    assert_eq!(l.width, 560.0);
}

#[test]
fn a_single_flipped_component_keeps_the_base_sidebearings_mirrored() {
    let left = drawn("parenleft", 300.0, (80.0, -100.0, 260.0, 700.0), &[]);
    let forced = with_info(scaled("parenleft", 0.0, 50.0, -1.0, 1.0), ComponentInfo { alignment: Alignment::Forced, ..Default::default() });
    let f = font(vec![left, composite("parenright", vec![forced])]);
    let l = aligned(&f, "parenright");
    assert_eq!(pos(&l, 0), (300.0, 50.0), "outline 40–220: the sidebearings 80 and 40 swap");
    assert_eq!(l.width, 300.0);
}

#[test]
fn each_stored_alignment_value_decides_the_component() {
    let forced = with_info(part_at("acutecomb", 5.0, 5.0), ComponentInfo { alignment: Alignment::Forced, ..Default::default() });
    let off = with_info(part_at("acutecomb", 5.0, 5.0), ComponentInfo { alignment: Alignment::Disabled, ..Default::default() });
    let horizontal = with_info(part_at("acutecomb", 5.0, 5.0), ComponentInfo { alignment: Alignment::Horizontal, ..Default::default() });
    let mut mixed = composite("mixed", vec![part("A"), forced]);
    mixed.layers[0].shapes.insert(0, Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
    let f = font(vec![
        letter_a(),
        top_mark("acutecomb"),
        composite("plain", vec![part("A"), part_at("acutecomb", 5.0, 5.0)]),
        composite("off", vec![part("A"), off]),
        composite("horizontal", vec![part("A"), horizontal]),
        mixed,
    ]);
    let layer = |g: &str| f.glyph(g).unwrap().layers[0].clone();

    assert_eq!(
        aligned_components(&f, &built_in(), f.glyph("plain").unwrap(), &layer("plain")),
        vec![(0, AlignMode::Full), (1, AlignMode::Full)],
        "default on a layer of components"
    );
    assert!(
        aligned_components(&f, &built_in(), f.glyph("off").unwrap(), &layer("off")).is_empty(),
        "a component placed by hand releases the letter beside it"
    );
    assert_eq!(released_components(&f, &built_in(), f.glyph("off").unwrap(), &layer("off")), HashSet::from([0]));
    assert!(
        released_components(&f, &built_in(), f.glyph("plain").unwrap(), &layer("plain")).is_empty()
            && released_components(&f, &built_in(), f.glyph("mixed").unwrap(), &layer("mixed")).is_empty()
    );
    assert_eq!(align_layer(&f, &built_in(), "off", M).unwrap(), None);
    assert_eq!(pos(&aligned(&f, "horizontal"), 1), (300.0, 5.0), "horizontal only: the height is kept");

    // A path turns default components off; a forced one is still placed, and the width stays.
    assert_eq!(aligned_components(&f, &built_in(), f.glyph("mixed").unwrap(), &layer("mixed")), vec![(2, AlignMode::Full)]);
    assert_eq!(component_alignment(&f, &built_in(), f.glyph("mixed").unwrap(), &layer("mixed"), 0), None, "a path is not a component");
    let l = aligned(&f, "mixed");
    assert_eq!(pos(&l, 1), (0.0, 0.0), "the default base next to a path keeps its place");
    assert_eq!(pos(&l, 2), (300.0, 200.0));
    assert_eq!(l.width, 1.0, "a layer with a path keeps its width");
}

/// On a layer with paths the layer's own anchors hold the marks: above and below, one on the other, right to left alike.
#[test]
fn a_mark_beside_a_drawing_stands_on_the_anchors_of_the_layer() {
    let forced = |glyph: &str| with_info(part_at(glyph, 5.0, 6.0), ComponentInfo { alignment: Alignment::Forced, ..Default::default() });
    let dot = |name: &str, own: &str, next: &str| drawn(name, 140.0, (0.0, 0.0, 140.0, 140.0), &[(own, 70.0, 20.0), (next, 70.0, 180.0)]);
    let mut beh = drawn("beh-ar", 900.0, (60.0, 0.0, 840.0, 300.0), &[("m2", 378.0, -31.0), ("m1", 400.0, 350.0)]);
    beh.layers[0].shapes.extend(["dotbelow-ar", "dotabove-ar", "dotabove-ar", "acutecomb", "letter"].map(|name| Shape::Component(forced(name))));
    let f = font(vec![
        dot("dotbelow-ar", "_m2", "other"),
        dot("dotabove-ar", "_m1", "m1"),
        top_mark("acutecomb"),
        drawn("letter", 500.0, (0.0, 0.0, 10.0, 10.0), &[]),
        beh,
    ]);
    let l = aligned(&f, "beh-ar");
    assert_eq!(pos(&l, 1), (308.0, -51.0), "the dot below on m2");
    assert_eq!(pos(&l, 2), (330.0, 330.0), "the dot above on m1");
    assert_eq!(pos(&l, 3), (330.0, 490.0), "the next one on the m1 of the dot before it");
    assert_eq!(pos(&l, 4), (5.0, 6.0), "a mark without a counterpart stays where it is");
    assert_eq!(pos(&l, 5), (0.0, 0.0), "a letter is no mark");
    assert_eq!(l.width, 900.0);
    assert_eq!(anchored_place(&f, &built_in(), "beh-ar", M, 1).unwrap().map(|p| (p.x, p.y)), Some((308.0, -51.0)));
    assert_eq!(anchored_place(&f, &built_in(), "beh-ar", M, 4).unwrap(), None);
}

#[test]
fn the_font_setting_turns_every_component_off() {
    let forced = with_info(part_at("acutecomb", 5.0, 5.0), ComponentInfo { alignment: Alignment::Forced, ..Default::default() });
    let mut f = font(vec![letter_a(), top_mark("acutecomb"), composite("Aacute", vec![part_at("A", 9.0, 0.0), forced])]);
    Arc::make_mut(&mut f.info).settings.disables_automatic_alignment = Some(true);
    let l = f.glyph("Aacute").unwrap().layers[0].clone();
    assert!(aligned_components(&f, &built_in(), f.glyph("Aacute").unwrap(), &l).is_empty(), "the font setting wins over forced components");
    assert_eq!(align_layer(&f, &built_in(), "Aacute", M).unwrap(), None);
    assert!(aligned_placement(&f, &built_in(), "Aacute", M).unwrap().is_empty());
}

#[test]
fn placements_report_only_aligned_components() {
    let off = with_info(part("acutecomb"), ComponentInfo { alignment: Alignment::Disabled, ..Default::default() });
    let letter = with_info(part_at("A", 9.0, 0.0), ComponentInfo { alignment: Alignment::Forced, ..Default::default() });
    let f = font(vec![letter_a(), top_mark("acutecomb"), composite("Aacute", vec![letter, off])]);
    let p = aligned_placement(&f, &built_in(), "Aacute", M).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].shape, p[0].mode), (0, AlignMode::Full));
    assert_eq!(p[0].transform, Transform::translate(0.0, 0.0));
    assert!(aligned_placement(&f, &built_in(), "nothing", M).is_err(), "a missing glyph is an error");
}

#[test]
fn hostile_placements_fail_with_an_error() {
    // Bases this wide add up past the model's coordinate limit.
    let wide = drawn("wide", 600_000.0, (0.0, 0.0, 10.0, 10.0), &[]);
    let f = font(vec![wide, composite("twice", vec![part("wide"), part("wide")])]);
    assert!(align_layer(&f, &built_in(), "twice", M).is_err());
    // A component of itself: no crash, whatever propagation reports.
    let f = font(vec![composite("loop", vec![part("loop")])]);
    let _ = align_layer(&f, &built_in(), "loop", M);
}

#[test]
fn a_layer_of_many_marks_with_many_anchors_hits_the_work_limit() {
    // Each mark's plain anchors replace those of the mark before, so the targets stay few while
    // every mark still reads all its anchors.
    let names: Vec<String> = (0..4_095).map(|i| format!("x{i}")).collect();
    let mut anchors: Vec<(&str, f64, f64)> = names.iter().map(|n| (n.as_str(), 0.0, 0.0)).collect();
    anchors.push(("_top", 0.0, 500.0));
    let mark = drawn("heavycomb", 0.0, (-50.0, 520.0, 50.0, 620.0), &anchors);
    let parts: Vec<Component> = std::iter::once(part("A")).chain((0..300).map(|_| part("heavycomb"))).collect();
    let f = font(vec![letter_a(), mark, composite("Aheavy", parts)]);
    let e = aligned_placement(&f, &built_in(), "Aheavy", M).unwrap_err();
    assert_eq!(e, crate::ComponentsError::LimitExceeded { what: "alignment steps on one layer", limit: crate::MAX_ALIGN_WORK });
}

/// A smart bar whose `Width` property runs 0–100, with pole layers 200 and 400 units wide and an
/// outline 20 units in from each side.
fn smart_bar() -> Glyph {
    use glyphcraft_model::{LayerAttrs, LayerInfo, LayerInfoBox, PartProperty, SmartPole};
    let mut g = Glyph::new("_smart.bar");
    let property =
        PartProperty { name: "Width".into(), bottom_value: 0.0, top_value: 100.0, bottom_name: None, top_name: None, extra: Default::default() };
    g.info.parts = vec![property];
    for (id, width, top) in [(M, 200.0, false), ("wide", 400.0, true)] {
        let mut l = Layer::new(M, width);
        l.id = id.into();
        l.shapes.push(Shape::Path(Path::rect(20.0, 0.0, width - 20.0, 100.0)));
        let smart_poles = vec![SmartPole { property: "Width".into(), top }];
        l.info = LayerInfoBox::new(LayerInfo { attrs: LayerAttrs { smart_poles, ..Default::default() }, ..Default::default() });
        g.layers.push(l);
    }
    g
}

fn bar_at(value: f64) -> Component {
    use glyphcraft_model::SmartValue;
    with_info(
        part("_smart.bar"),
        ComponentInfo { smart_values: vec![SmartValue { property: "Width".into(), value }], alignment: Alignment::Forced, ..Default::default() },
    )
}

#[test]
fn a_smart_part_advances_by_its_width_at_its_values() {
    use crate::metrics::{DerivedMetrics, derived_metrics};
    let f = font(vec![smart_bar(), composite("bar", vec![bar_at(50.0)]), composite("bars", vec![bar_at(50.0), bar_at(150.0)])]);
    assert_eq!(aligned(&f, "bar").width, 300.0, "halfway between the 200 and 400 pole widths");
    assert_eq!(
        derived_metrics(&f, &built_in(), "bar", M).unwrap(),
        Some(DerivedMetrics { width: 300.0, lsb: Some(20.0), rsb: Some(20.0) }),
        "the sidebearings come from the interpolated outline"
    );
    let l = aligned(&f, "bars");
    assert_eq!(pos(&l, 1), (300.0, 0.0), "the second bar starts where the first one's width ends");
    assert_eq!(l.width, 800.0, "150 lies past the range and extrapolates to 500");
}

/// Aligned components beside ones placed by hand: where each stands and the width, by the alignment of each. A width of
/// 777 is the stored one, the designer's.
#[test]
fn components_placed_by_hand_end_the_row_and_add_nothing_to_the_width() {
    use crate::align::derives_width;
    use crate::metrics::derived_metrics;
    use Alignment::{Default as Rule, Disabled as Hand, Forced};
    let at = |c: Component, alignment| with_info(c, ComponentInfo { alignment, ..Default::default() });
    let ring = || drawn("O", 1000.0, (10.0, 0.0, 990.0, 900.0), &[]);
    let cases: Vec<(&str, Vec<Component>, &[f64], f64)> = vec![
        ("nothing by hand", vec![part_at("O", 5.0, 0.0), part_at("A", 9.0, 0.0)], &[0.0, 1000.0], 1600.0),
        ("a letter by hand inside", vec![at(part_at("O", 5.0, 0.0), Forced), at(part_at("A", 200.0, 0.0), Hand)], &[0.0, 200.0], 1000.0),
        ("a letter by hand past the end", vec![at(part_at("A", 5.0, 0.0), Forced), at(part_at("O", 300.0, 0.0), Hand)], &[0.0, 300.0], 600.0),
        ("released by a letter", vec![at(part_at("A", 7.0, 0.0), Rule), at(part_at("O", 300.0, 0.0), Hand)], &[7.0, 300.0], 777.0),
        ("the first by hand", vec![at(part_at("A", 40.0, 0.0), Hand), at(part_at("O", 300.0, 0.0), Rule)], &[40.0, 300.0], 777.0),
        ("the first by hand, a forced one", vec![at(part_at("A", 40.0, 0.0), Hand), at(part_at("O", 300.0, 0.0), Forced)], &[40.0, 300.0], 777.0),
        ("all by hand", vec![at(part_at("A", 40.0, 0.0), Hand), at(part_at("O", 300.0, 0.0), Hand)], &[40.0, 300.0], 777.0),
        ("a mark on a letter by hand", vec![at(part_at("A", 40.0, 0.0), Hand), part_at("acutecomb", 0.0, 0.0)], &[40.0, 340.0], 777.0),
        ("released by a mark", vec![part_at("A", 7.0, 0.0), at(part_at("acutecomb", 9.0, 0.0), Hand)], &[7.0, 9.0], 777.0),
        ("forced beside a mark by hand", vec![at(part_at("A", 7.0, 0.0), Forced), at(part_at("acutecomb", 9.0, 0.0), Hand)], &[0.0, 9.0], 600.0),
        (
            "a forced letter after one by hand",
            vec![at(part_at("A", 7.0, 0.0), Forced), at(part_at("O", 100.0, 0.0), Hand), at(part_at("A", 250.0, 0.0), Forced)],
            &[0.0, 100.0, 250.0],
            600.0,
        ),
        ("mirrored", vec![at(scaled("A", 7.0, 0.0, -1.0, 1.0), Forced), at(part_at("O", 100.0, 0.0), Hand)], &[600.0, 100.0], 600.0),
        ("half as large", vec![at(scaled("A", 7.0, 0.0, 0.5, 0.5), Forced), at(part_at("O", 100.0, 0.0), Hand)], &[0.0, 100.0], 300.0),
    ];
    for (case, parts, places, width) in cases {
        let mut mixed = composite("mixed", parts);
        mixed.layers[0].width = 777.0;
        let f = font(vec![letter_a(), ring(), top_mark("acutecomb"), mixed]);
        let stored = f.glyph("mixed").unwrap().layers[0].clone();
        let l = align_layer(&f, &built_in(), "mixed", M).unwrap().unwrap_or_else(|| stored.clone());
        let found: Vec<f64> = (0..places.len()).map(|i| pos(&l, i).0).collect();
        assert_eq!((found.as_slice(), l.width), (places, width), "{case}");
        assert_eq!(derives_width(&f, &built_in(), f.glyph("mixed").unwrap(), &stored), width != 777.0, "{case}: who gives the width");
        assert_eq!(derived_metrics(&f, &built_in(), "mixed", M).unwrap().map(|m| m.width), (width != 777.0).then_some(width), "{case}");
        assert_settled(&f, "mixed", &l);
    }
}

/// Only what alignment places counts as aligned: a letter that one placed by hand keeps out of the row does not, a mark on
/// its anchor and one that waits for an anchor do.
#[test]
fn a_letter_released_by_one_placed_by_hand_is_not_aligned() {
    let at = |c: Component, alignment| with_info(c, ComponentInfo { alignment, ..Default::default() });
    let parts = vec![
        at(part("A"), Alignment::Forced),
        part("acutecomb"),
        part_at("A", 650.0, 0.0),
        at(part_at("O", 0.0, 0.0), Alignment::Disabled),
        at(part_at("A", 900.0, 0.0), Alignment::Forced),
        part_at("acutecomb", 5.0, 5.0),
        part_at("lost", 5.0, 5.0),
    ];
    let lost = drawn("lost", 0.0, (0.0, 0.0, 10.0, 10.0), &[("_ogonek", 0.0, 0.0)]);
    let ring = drawn("O", 1000.0, (10.0, 0.0, 990.0, 900.0), &[]);
    let f = font(vec![letter_a(), ring, top_mark("acutecomb"), lost, composite("mixed", parts)]);
    let g = f.glyph("mixed").unwrap();
    let l = &g.layers[0];
    assert_eq!(aligned_components(&f, &built_in(), g, l).into_iter().map(|(i, _)| i).collect::<Vec<_>>(), [0, 1, 5, 6]);
    assert_eq!((component_alignment(&f, &built_in(), g, l, 2), component_alignment(&f, &built_in(), g, l, 1)), (None, Some(AlignMode::Full)));
    let found = layer_alignment(&f, g, l, &mut AnchorCache::new(&built_in())).unwrap();
    assert_eq!((found.aligned, found.width, found.unattached), (vec![0, 1, 5, 6], Some(600.0), vec![6]));
}
