//! Behaviour of composition and default anchors (M6.3): `docs/spec/09-reusing-shapes.md` § 2.1,
//! the rows named in `compose.rs` and `default_anchors.rs`.

use glyphcraft_glyphdata::{GlyphData, Record};
use glyphcraft_model::{Anchor, Component, Font, Node, NodeKind, Path, Shape, Transform, metric};

use crate::ComponentsError;
use crate::compose::{components_for, composite_glyph};
use crate::default_anchors::{default_anchor_names, default_anchors};

const MASTER: &str = "m01";

fn data() -> GlyphData {
    GlyphData::new().unwrap()
}

/// The model's starter font (A–Z, a–z, one master `m01` with x-height 500, cap height 700 and
/// ascender 800) plus empty glyphs with these names; the forms of marks among them are drawn.
fn font_with(names: &[&str]) -> Font {
    let mut font = Font::new("Compose");
    for n in names {
        draw(&mut font, n, 0.0, ACCENT.filter(|_| n.contains("comb.")), &[]);
    }
    font
}

const ACCENT: Option<(f64, f64, f64, f64)> = Some((0.0, 550.0, 100.0, 700.0));

/// Gives `name` (added when missing) a width, an optional box outline and anchors on `m01`.
fn draw(font: &mut Font, name: &str, width: f64, rect: Option<(f64, f64, f64, f64)>, anchors: &[(&str, f64, f64)]) {
    if font.glyph(name).is_none() {
        font.add_glyph(name, Vec::new(), width).unwrap();
    }
    let mut g = font.glyph_mut(name).unwrap();
    let layer = g.layer_mut(MASTER).unwrap();
    layer.width = width;
    layer.shapes = rect.map(|(x0, y0, x1, y1)| Shape::Path(Path::rect(x0, y0, x1, y1))).into_iter().collect();
    layer.anchors = anchors.iter().map(|(n, x, y)| Anchor::new(*n, *x, *y)).collect();
}

fn parts(font: &Font, name: &str) -> Vec<String> {
    components_for(font, &data(), name).unwrap().unwrap_or_else(|| panic!("no composition for {name}"))
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn missing(glyph: &str, parts: &[&str]) -> ComponentsError {
    ComponentsError::MissingParts { glyph: glyph.into(), missing: names(parts) }
}

// ── components_for ──

#[test]
fn accented_letters_decompose_into_base_and_mark() {
    let font = font_with(&["gravecomb", "acutecomb", "ringcomb"]);
    assert_eq!(parts(&font, "Agrave"), names(&["A", "gravecomb"]));
    assert_eq!(parts(&font, "agrave"), names(&["a", "gravecomb"]));
    assert_eq!(parts(&font, "eacute"), names(&["e", "acutecomb"]));
    // The decomposition is expanded fully: U+01FA is Aring plus acute, Aring is A plus ring.
    assert_eq!(parts(&font, "Aringacute"), names(&["A", "ringcomb", "acutecomb"]));
}

#[test]
fn composition_is_all_or_nothing_and_names_every_missing_part() {
    let font = font_with(&[]);
    assert_eq!(components_for(&font, &data(), "Agrave"), Err(missing("Agrave", &["gravecomb"])));
    assert_eq!(components_for(&font, &data(), "Aringacute"), Err(missing("Aringacute", &["ringcomb", "acutecomb"])));
}

#[test]
fn names_no_rule_decomposes_give_none() {
    let font = font_with(&["gravecomb"]);
    for name in ["A", "myGlyph", "Lslash", "period", "", "_part.stem", "uniF8FF"] {
        assert_eq!(components_for(&font, &data(), name), Ok(None), "{name}");
    }
    let long = "a".repeat(300);
    assert!(matches!(components_for(&font, &data(), &long), Err(ComponentsError::LimitExceeded { .. })));
}

#[test]
fn uppercase_composites_prefer_case_marks() {
    let font = font_with(&["gravecomb", "gravecomb.case"]);
    assert_eq!(parts(&font, "Agrave"), names(&["A", "gravecomb.case"]));
    assert_eq!(parts(&font, "agrave"), names(&["a", "gravecomb"]));
}

/// The plain mark stands until the form has a drawing, in every master the plain one is drawn in.
#[test]
fn a_form_without_a_drawing_is_not_used() {
    let mut font = font_with(&["gravecomb", "acutecomb"]);
    for form in ["gravecomb.case", "gravecomb.narrow", "gravecomb_acutecomb"] {
        font.add_glyph(form, Vec::new(), 0.0).unwrap();
    }
    font.add_glyph("idotless", vec![0x131], 0.0).unwrap();
    assert_eq!(parts(&font, "Agrave"), names(&["A", "gravecomb"]));
    assert_eq!(parts(&font, "igrave"), names(&["idotless", "gravecomb"]));
    draw(&mut font, "gravecomb.case", 0.0, ACCENT, &[]);
    draw(&mut font, "gravecomb.narrow", 0.0, ACCENT, &[]);
    assert_eq!(parts(&font, "Agrave"), names(&["A", "gravecomb.case"]));
    assert_eq!(parts(&font, "igrave"), names(&["idotless", "gravecomb.narrow"]));
    font.remove_glyph("gravecomb").unwrap();
    draw(&mut font, "gravecomb.case", 0.0, None, &[]);
    assert_eq!(parts(&font, "Agrave"), names(&["A", "gravecomb.case"]), "the only one there is");
}

#[test]
fn a_suffix_goes_to_the_base_and_preferably_to_the_marks() {
    let mut font = font_with(&["a.sc", "gravecomb", "gravecomb.sc", "gravecomb.case"]);
    assert_eq!(parts(&font, "agrave.sc"), names(&["a.sc", "gravecomb.sc"]));
    font.remove_glyph("gravecomb.sc").unwrap();
    assert_eq!(parts(&font, "agrave.sc"), names(&["a.sc", "gravecomb"]));
    font.remove_glyph("a.sc").unwrap();
    assert_eq!(components_for(&font, &data(), "agrave.sc"), Err(missing("agrave.sc", &["a.sc"])));
}

#[test]
fn i_and_j_are_built_from_the_dotless_letters() {
    let font = font_with(&["idotless", "jdotless", "dotaccentcomb"]);
    assert_eq!(parts(&font, "i"), names(&["idotless", "dotaccentcomb"]));
    assert_eq!(parts(&font, "j"), names(&["jdotless", "dotaccentcomb"]));
    // A small capital i has no dot: without idotless.sc there is nothing to compose.
    assert_eq!(components_for(&font, &data(), "i.sc"), Ok(None));
}

#[test]
fn marks_above_take_the_dot_off_i_and_j_and_prefer_narrow_marks() {
    let mut font = font_with(&["idotless", "jdotless", "macroncomb", "circumflexcomb", "ogonekcomb"]);
    assert_eq!(parts(&font, "imacron"), names(&["idotless", "macroncomb"]));
    assert_eq!(parts(&font, "jcircumflex"), names(&["jdotless", "circumflexcomb"]));
    // A mark below keeps the dot.
    assert_eq!(parts(&font, "iogonek"), names(&["i", "ogonekcomb"]));
    draw(&mut font, "macroncomb.i", 0.0, ACCENT, &[]);
    draw(&mut font, "circumflexcomb.narrow", 0.0, ACCENT, &[]);
    assert_eq!(parts(&font, "imacron"), names(&["idotless", "macroncomb.i"]));
    assert_eq!(parts(&font, "jcircumflex"), names(&["jdotless", "circumflexcomb.narrow"]));
    // Uppercase I keeps its shape and takes case marks, not narrow ones.
    draw(&mut font, "macroncomb.case", 0.0, ACCENT, &[]);
    assert_eq!(parts(&font, "Imacron"), names(&["I", "macroncomb.case"]));
}

#[test]
fn ligatures_are_built_from_their_name_parts() {
    let mut font = font_with(&["f.ss01"]);
    assert_eq!(parts(&font, "f_f_l"), names(&["f", "f", "l"]));
    assert_eq!(parts(&font, "f_f_l.ss01"), names(&["f.ss01", "f.ss01", "l"]));
    font.remove_glyph("l").unwrap();
    assert_eq!(components_for(&font, &data(), "f_f_l"), Err(missing("f_f_l", &["l"])));
}

#[test]
fn our_exceptions_to_the_unicode_decomposition() {
    let mut font = font_with(&["commaaccentcomb", "commaturnedabovecomb", "cedillacomb", "caroncomb", "acutecomb", "horncomb"]);
    // Unicode has the cedilla in these; the letters are drawn with a comma.
    assert_eq!(parts(&font, "Gcommaaccent"), names(&["G", "commaaccentcomb"]));
    assert_eq!(parts(&font, "ncommaaccent"), names(&["n", "commaaccentcomb"]));
    assert_eq!(parts(&font, "gcommaaccent"), names(&["g", "commaturnedabovecomb"]));
    assert_eq!(parts(&font, "scedilla"), names(&["s", "cedillacomb"]));
    // The vertical caron, when the font has one.
    assert_eq!(parts(&font, "dcaron"), names(&["d", "caroncomb"]));
    draw(&mut font, "caroncomb.alt", 0.0, ACCENT, &[]);
    assert_eq!(parts(&font, "dcaron"), names(&["d", "caroncomb.alt"]));
    assert_eq!(parts(&font, "Lcaron"), names(&["L", "caroncomb.alt"]));
    assert_eq!(parts(&font, "ccaron"), names(&["c", "caroncomb"]));
    // A letter with a horn stays whole when the font has it.
    assert_eq!(parts(&font, "Ohornacute"), names(&["O", "horncomb", "acutecomb"]));
    font.add_glyph("Ohorn", Vec::new(), 0.0).unwrap();
    assert_eq!(parts(&font, "Ohornacute"), names(&["Ohorn", "acutecomb"]));
}

/// The other letters with a hamza stand on a letter that has no dots, and keep it.
#[test]
fn a_yeh_with_hamza_is_built_from_the_yeh_without_dots_in_every_form() {
    let mut all = vec!["hamzaabove-ar", "yeh-ar", "yeh-ar.init", "yeh-ar.medi", "yeh-ar.fina", "yehFarsi-ar", "yehFarsi-ar.init"];
    let dotted = font_with(&all);
    all.extend(["alefMaksura-ar", "alefMaksura-ar.fina", "behDotless-ar", "behDotless-ar.init", "behDotless-ar.medi", "waw-ar", "waw-ar.fina"]);
    let own = ["uni0654", "uni064A.init", "uni0649", "uni0649.fina", "uni066E.init", "uni066E.medi"];
    for (font, name, base, hamza) in [
        (font_with(&all), "yehHamzaabove-ar", "alefMaksura-ar", "hamzaabove-ar"),
        (font_with(&all), "yehHamzaabove-ar.fina", "alefMaksura-ar.fina", "hamzaabove-ar"),
        (font_with(&all), "yehHamzaabove-ar.init", "behDotless-ar.init", "hamzaabove-ar"),
        (font_with(&all), "yehHamzaabove-ar.medi", "behDotless-ar.medi", "hamzaabove-ar"),
        (font_with(&all), "wawHamzaabove-ar.fina", "waw-ar.fina", "hamzaabove-ar"),
        (font_with(&own), "yehHamzaabove-ar", "uni0649", "uni0654"),
        (font_with(&own), "yehHamzaabove-ar.init", "uni066E.init", "uni0654"),
        // The Farsi yeh that ends a word has no dots either.
        (dotted.clone(), "yehHamzaabove-ar", "yehFarsi-ar", "hamzaabove-ar"),
    ] {
        assert_eq!(parts(&font, name), names(&[base, hamza]), "{name}");
    }
    // Rather nothing than a letter with dots it does not have.
    let name = "yehHamzaabove-ar.init";
    assert_eq!(components_for(&dotted, &data(), name), Err(missing(name, &["behDotless-ar.init"])));
}

/// Unicode has no decomposition for these. The letters of a word stand on other shapes than the one that ends it: noon, yeh and
/// qaf share theirs with beh and feh there.
#[test]
fn a_dotted_arabic_letter_is_its_shape_and_its_dots_in_every_form() {
    // The letter; its shape alone and at the end, and where another letter follows (none: it has no such form); its marks alone
    // and at the end, and where another letter follows.
    const DOT: [&str; 2] = ["dotabove-ar", "dotbelow-ar"];
    const TWO: [&str; 2] = ["twodotshorizontalabove-ar", "twodotshorizontalbelow-ar"];
    const THREE: [&str; 2] = ["threedotsupabove-ar", "threedotsdownbelow-ar"];
    const TAH: &str = "tahabove-ar";
    type Row<'a> = (&'a str, &'a str, &'a str, &'a [&'a str], &'a [&'a str]);
    let rows: &[Row] = &[
        ("beh", "behDotless", "behDotless", &[DOT[1]], &[DOT[1]]),
        ("teh", "behDotless", "behDotless", &[TWO[0]], &[TWO[0]]),
        ("theh", "behDotless", "behDotless", &[THREE[0]], &[THREE[0]]),
        ("peh", "behDotless", "behDotless", &[THREE[1]], &[THREE[1]]),
        ("tteh", "behDotless", "behDotless", &[TAH], &[TAH]),
        ("noon", "noonghunna", "behDotless", &[DOT[0]], &[DOT[0]]),
        ("yeh", "alefMaksura", "behDotless", &[TWO[1]], &[TWO[1]]),
        ("yehFarsi", "alefMaksura", "behDotless", &[], &[TWO[1]]),
        ("jeem", "hah", "hah", &["dotcenter-ar"], &[DOT[1]]),
        ("tcheh", "hah", "hah", &[THREE[1]], &[THREE[1]]),
        ("khah", "hah", "hah", &[DOT[0]], &[DOT[0]]),
        ("ddal", "dal", "", &[TAH], &[]),
        ("jeh", "reh", "", &[THREE[0]], &[]),
        ("sheen", "seen", "seen", &[THREE[0]], &[THREE[0]]),
        ("dad", "sad", "sad", &[DOT[0]], &[DOT[0]]),
        ("ghain", "ain", "ain", &[DOT[0]], &[DOT[0]]),
        ("feh", "fehDotless", "fehDotless", &[DOT[0]], &[DOT[0]]),
        ("qaf", "qafDotless", "fehDotless", &[TWO[0]], &[TWO[0]]),
        ("kehehThreedotsabove", "keheh", "keheh", &[THREE[0]], &[THREE[0]]),
        ("rehTwodotshorizontalaboveTahabove", "reh", "", &[TWO[0], TAH], &[]),
        ("tehMarbuta", "heh", "", &[TWO[0]], &[]),
        ("alefWasla", "alef", "", &["wasla-ar"], &[]),
    ];
    let mut all: Vec<String> = [&DOT[..], &TWO, &THREE, &[TAH, "dotcenter-ar", "wasla-ar"]].concat().iter().map(|n| n.to_string()).collect();
    for (_, whole, start, ..) in rows {
        all.extend(["", ".fina"].map(|form| format!("{whole}-ar{form}")));
        all.extend(["init", "medi"].iter().filter(|_| !start.is_empty()).map(|form| format!("{start}-ar.{form}")));
    }
    let mut font = font_with(&all.iter().map(String::as_str).collect::<Vec<_>>());
    // The dot in the bowl is taken before the dot below once it is drawn.
    draw(&mut font, "dotcenter-ar", 0.0, ACCENT, &[]);
    for (letter, whole, start, marks, marks_followed) in rows {
        for (form, shape, marks) in [("", whole, marks), (".fina", whole, marks), (".init", start, marks_followed), (".medi", start, marks_followed)]
        {
            let made = components_for(&font, &data(), &format!("{letter}-ar{form}")).unwrap();
            let parts = [&[format!("{shape}-ar{form}")], &names(marks)[..]].concat();
            assert_eq!(made, (!shape.is_empty()).then_some(parts), "{letter}{form}");
        }
    }
    // Other names, and what a font lacks: a sister that is drawn with its dot stands for no shape.
    let own = font_with(&["uni066E.fina", "dotbelow-ar", "behDotless-ar", "beh-ar.init", "dotabove-ar"]);
    assert_eq!(parts(&own, "uni0628.fina"), names(&["uni066E.fina", "dotbelow-ar"]));
    assert_eq!(parts(&own, "beh-ar.isol"), names(&["behDotless-ar", "dotbelow-ar"]));
    let lacks = |name: &str, parts: &[&str]| assert_eq!(components_for(&own, &data(), name), Err(missing(name, parts)));
    lacks("teh-ar.init", &["behDotless-ar.init", TWO[0]]);
    lacks("qaf-ar.medi", &["fehDotless-ar.medi", TWO[0]]);
    lacks("jeem-ar", &["hah-ar"]);
}

#[test]
fn two_marks_become_their_mark_ligature_when_the_font_has_it() {
    let mut font = font_with(&["circumflexcomb", "gravecomb"]);
    assert_eq!(parts(&font, "Acircumflexgrave"), names(&["A", "circumflexcomb", "gravecomb"]));
    draw(&mut font, "circumflexcomb_gravecomb", 0.0, ACCENT, &[]);
    assert_eq!(parts(&font, "Acircumflexgrave"), names(&["A", "circumflexcomb_gravecomb"]));
    draw(&mut font, "circumflexcomb_gravecomb.case", 0.0, ACCENT, &[]);
    assert_eq!(parts(&font, "Acircumflexgrave"), names(&["A", "circumflexcomb_gravecomb.case"]));
    // The mark ligature itself is composed from its parts.
    assert_eq!(parts(&font, "circumflexcomb_gravecomb"), names(&["circumflexcomb", "gravecomb"]));
}

/// The parts are found by their characters, whatever the font calls them; the forms of a mark carry the name the font
/// gives the mark, or a usual one.
#[test]
fn parts_are_found_by_their_characters() {
    let mut font = font_with(&[]);
    let add = |font: &mut Font, name: &str, code: u32| font.add_glyph(name, vec![code], 0.0).unwrap();
    add(&mut font, "uni0307", 0x307);
    assert_eq!(parts(&font, "Ndotaccent"), names(&["N", "uni0307"]));
    draw(&mut font, "uni0307.case", 0.0, ACCENT, &[]);
    assert_eq!(parts(&font, "Ndotaccent"), names(&["N", "uni0307.case"]));
    assert_eq!(parts(&font, "ndotaccent"), names(&["n", "uni0307"]));
    // A name of the font's own, the dotless i among them.
    add(&mut font, "dotlessi", 0x131);
    add(&mut font, "hat", 0x302);
    add(&mut font, "back", 0x300);
    assert_eq!(parts(&font, "i"), names(&["dotlessi", "uni0307"]));
    assert_eq!(parts(&font, "icircumflex"), names(&["dotlessi", "hat"]));
    assert_eq!(parts(&font, "Acircumflexgrave"), names(&["A", "hat", "back"]));
    draw(&mut font, "hat_back", 0.0, ACCENT, &[]);
    assert_eq!(parts(&font, "Acircumflexgrave"), names(&["A", "hat_back"]));
    // The character comes before the name.
    font.add_glyph("gravecomb", Vec::new(), 0.0).unwrap();
    assert_eq!(parts(&font, "agrave"), names(&["a", "back"]));
    // A glyph that has the character but is no mark is not taken for one.
    font.add_glyph("quotesingle", vec![0x27, 0x301], 300.0).unwrap();
    assert_eq!(components_for(&font, &data(), "aacute"), Err(missing("aacute", &["acutecomb"])));
}

/// A glyph data file names glyphs: the one of that name, else the one it stands for.
#[test]
fn a_written_name_is_that_glyph_first() {
    let mut font = font_with(&["gravecomb"]);
    font.add_glyph("uni0300", vec![0x300], 0.0).unwrap();
    let custom =
        GlyphData::with_custom(vec![vec![Record { name: "Agrave".into(), decompose: Some("A, gravecomb".into()), ..Record::default() }]]).unwrap();
    assert_eq!(components_for(&font, &custom, "Agrave"), Ok(Some(names(&["A", "gravecomb"]))));
    font.remove_glyph("gravecomb").unwrap();
    assert_eq!(components_for(&font, &custom, "Agrave"), Ok(Some(names(&["A", "uni0300"]))));
}

#[test]
fn a_custom_glyph_data_file_overrides_the_decomposition() {
    let font = font_with(&["gravecomb", "gravecomb.alt"]);
    let custom = GlyphData::with_custom(vec![vec![
        Record { name: "Agrave".into(), decompose: Some("A, gravecomb.alt".into()), ..Record::default() },
        Record { name: "selfish".into(), decompose: Some("selfish".into()), ..Record::default() },
    ]])
    .unwrap();
    assert_eq!(components_for(&font, &custom, "Agrave"), Ok(Some(names(&["A", "gravecomb.alt"]))));
    assert!(matches!(components_for(&font_with(&["selfish"]), &custom, "selfish"), Err(ComponentsError::Cycle(_))));
}

// ── composite_glyph ──

#[test]
fn composite_glyph_holds_the_parts_aligned_on_every_master() {
    let mut font = font_with(&[]);
    draw(&mut font, "A", 600.0, Some((0.0, 0.0, 600.0, 700.0)), &[("top", 300.0, 700.0)]);
    draw(&mut font, "gravecomb", 0.0, Some((-50.0, 550.0, 50.0, 650.0)), &[("_top", 50.0, 500.0)]);
    let g = composite_glyph(&font, &data(), "Agrave", &names(&["A", "gravecomb"])).unwrap();
    assert_eq!(g.name, "Agrave");
    assert_eq!(g.unicodes, vec![0xC0]);
    let layer = g.layer(MASTER).unwrap();
    let comps: Vec<&Component> = layer.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c) } else { None }).collect();
    assert_eq!(comps.iter().map(|c| c.glyph.as_str()).collect::<Vec<_>>(), ["A", "gravecomb"]);
    assert_eq!(layer.width, 600.0);
    let offset = |c: &Component| {
        let a = c.affine().as_coeffs();
        (a[4], a[5])
    };
    assert_eq!(offset(comps[0]), (0.0, 0.0));
    // The mark's _top sits on the base's top (automatic alignment).
    assert_eq!(offset(comps[1]), (250.0, 200.0));
}

#[test]
fn composite_glyph_sets_bases_side_by_side() {
    let mut font = font_with(&[]);
    draw(&mut font, "t", 300.0, Some((0.0, 0.0, 300.0, 600.0)), &[]);
    draw(&mut font, "s", 400.0, Some((0.0, 0.0, 400.0, 500.0)), &[]);
    let g = composite_glyph(&font, &data(), "t_s", &names(&["t", "s"])).unwrap();
    let layer = g.layer(MASTER).unwrap();
    assert_eq!(layer.width, 700.0);
    let xs: Vec<f64> = layer.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c.affine().as_coeffs()[4]) } else { None }).collect();
    assert_eq!(xs, vec![0.0, 300.0]);
}

#[test]
fn composite_glyph_replaces_shapes_and_keeps_anchors_of_an_existing_glyph() {
    let mut font = font_with(&["gravecomb", "Agrave"]);
    draw(&mut font, "Agrave", 500.0, Some((0.0, 0.0, 10.0, 10.0)), &[("top", 1.0, 2.0)]);
    let g = composite_glyph(&font, &data(), "Agrave", &names(&["A", "gravecomb"])).unwrap();
    let layer = g.layer(MASTER).unwrap();
    assert!(layer.shapes.iter().all(|s| matches!(s, Shape::Component(_))));
    assert_eq!(layer.shapes.len(), 2);
    assert_eq!(layer.anchors, vec![Anchor::new("top", 1.0, 2.0)]);
}

#[test]
fn composite_glyph_refuses_missing_parts_cycles_and_empty_lists() {
    let mut font = font_with(&["gravecomb"]);
    assert_eq!(composite_glyph(&font, &data(), "Agrave", &names(&["A", "nothere"])), Err(missing("Agrave", &["nothere"])));
    assert!(matches!(composite_glyph(&font, &data(), "Agrave", &[]), Err(ComponentsError::BadRecipe(_))));
    let too_many = vec!["A".to_string(); crate::MAX_RECIPE_PARTS + 1];
    assert!(matches!(composite_glyph(&font, &data(), "X", &too_many), Err(ComponentsError::LimitExceeded { .. })));
    assert_eq!(composite_glyph(&font, &data(), "A", &names(&["A"])), Err(ComponentsError::Cycle(names(&["A", "A"]))));
    // Rebuilding A from a glyph that already uses A would make a circle.
    let agrave = composite_glyph(&font, &data(), "Agrave", &names(&["A", "gravecomb"])).unwrap();
    font.glyphs.push(agrave);
    assert_eq!(composite_glyph(&font, &data(), "A", &names(&["Agrave"])), Err(ComponentsError::Cycle(names(&["A", "Agrave", "A"]))));
}

// ── default anchors ──

fn anchor_map(font: &Font, glyph: &str) -> Vec<(String, f64, f64)> {
    let round = |v: f64| (v * 100.0).round() / 100.0;
    default_anchors(font, &data(), glyph, MASTER).unwrap().into_iter().map(|a| (a.name, round(a.x), round(a.y))).collect()
}

fn expect(v: &[(&str, f64, f64)]) -> Vec<(String, f64, f64)> {
    v.iter().map(|(n, x, y)| (n.to_string(), *x, *y)).collect()
}

#[test]
fn letters_get_top_and_bottom_on_the_metric_lines() {
    let mut font = font_with(&[]);
    draw(&mut font, "a", 500.0, Some((50.0, -10.0, 450.0, 510.0)), &[]);
    draw(&mut font, "d", 500.0, Some((50.0, -10.0, 450.0, 800.0)), &[]);
    draw(&mut font, "A", 600.0, Some((0.0, 0.0, 600.0, 700.0)), &[]);
    draw(&mut font, "n", 500.0, Some((50.0, 0.0, 450.0, 500.0)), &[]);
    assert_eq!(anchor_map(&font, "a"), expect(&[("top", 250.0, 500.0), ("bottom", 250.0, 0.0), ("ogonek", 450.0, 0.0)]));
    assert_eq!(
        anchor_map(&font, "d"),
        expect(&[("top", 250.0, 800.0), ("bottom", 250.0, 0.0), ("center", 250.0, 250.0), ("topright", 450.0, 800.0)])
    );
    assert_eq!(anchor_map(&font, "A"), expect(&[("top", 300.0, 700.0), ("bottom", 300.0, 0.0), ("ogonek", 600.0, 0.0)]));
    assert_eq!(anchor_map(&font, "n"), expect(&[("top", 250.0, 500.0), ("bottom", 250.0, 0.0)]));
}

/// A mark made of a part has the part's places where the part is moved, scaled, slanted or mirrored to the other side. A
/// part that is turned, or mirrored so that its places change their names, gives none: the drawing as it stands does. The
/// same with a glyph in between, unless that has places of its own.
#[test]
fn a_mark_made_of_a_turned_part_gets_its_places_from_the_drawing() {
    // About the middle of the macron, (200, 580).
    let turn = |degrees: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [cos, sin, -sin, cos, 200.0 - cos * 200.0 + sin * 580.0, 580.0 - sin * 200.0 - cos * 580.0]
    };
    let drawing = |top: f64| expect(&[("_top", 200.0, 500.0), ("top", 200.0, top)]);
    let part = |x: f64, by: f64| expect(&[("_top", x, 510.0 + by), ("top", x, 590.0 + by)]);
    for (matrix, there) in [
        ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], part(210.0, 0.0)),
        ([1.0, 0.0, 0.0, 1.0, 30.0, 200.0], part(240.0, 200.0)),
        ([0.65, 0.0, 0.0, 1.0, 0.0, 0.0], part(136.5, 0.0)),
        ([-1.0, 0.0, 0.0, 1.0, 400.0, 0.0], part(190.0, 0.0)),
        ([1.0, 0.0, 0.2, 1.0, 0.0, 0.0], expect(&[("_top", 312.0, 510.0), ("top", 328.0, 590.0)])),
        ([1.0, 0.0, 0.0, -1.0, 0.0, 1160.0], drawing(600.0)),
        (turn(180.0), drawing(600.0)),
        (turn(90.0), drawing(680.0)),
        (turn(-90.0), drawing(680.0)),
        (turn(45.0), drawing(664.85)),
    ] {
        let mut font = font_with(&[]);
        draw(&mut font, "macroncomb", 0.0, Some((100.0, 560.0, 300.0, 600.0)), &[("_top", 210.0, 510.0), ("top", 210.0, 590.0)]);
        draw(&mut font, "between", 0.0, None, &[]);
        draw(&mut font, "verticallineabovecomb", 0.0, None, &[]);
        let put = |font: &mut Font, glyph: &str, part: &str, matrix: [f64; 6]| {
            let mut c = Component::new(part, 0.0, 0.0);
            c.transform = Transform::Matrix(matrix);
            font.glyph_mut(glyph).unwrap().layer_mut(MASTER).unwrap().shapes = vec![Shape::Component(c)];
        };
        put(&mut font, "verticallineabovecomb", "macroncomb", matrix);
        assert_eq!(anchor_map(&font, "verticallineabovecomb"), there, "{matrix:?}");

        put(&mut font, "between", "macroncomb", matrix);
        put(&mut font, "verticallineabovecomb", "between", [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(anchor_map(&font, "verticallineabovecomb"), there, "between, {matrix:?}");
        font.glyph_mut("between").unwrap().layer_mut(MASTER).unwrap().anchors =
            vec![Anchor::new("_top", 205.0, 505.0), Anchor::new("top", 205.0, 690.0)];
        assert_eq!(anchor_map(&font, "verticallineabovecomb"), expect(&[("_top", 205.0, 505.0), ("top", 205.0, 690.0)]), "its own, {matrix:?}");
    }
}

#[test]
fn marks_get_their_attaching_and_stacking_anchors() {
    let mut font = font_with(&[]);
    draw(&mut font, "acutecomb", 0.0, Some((-50.0, 550.0, 50.0, 650.0)), &[]);
    draw(&mut font, "acutecomb.case", 0.0, Some((-50.0, 750.0, 50.0, 850.0)), &[]);
    draw(&mut font, "cedillacomb", 0.0, Some((-50.0, -150.0, 50.0, 0.0)), &[]);
    draw(&mut font, "ogonekcomb", 0.0, Some((-80.0, -160.0, 20.0, 0.0)), &[]);
    draw(&mut font, "horncomb", 0.0, Some((-10.0, 450.0, 90.0, 560.0)), &[]);
    draw(&mut font, "caroncomb.alt", 0.0, Some((-5.0, 600.0, 60.0, 790.0)), &[]);
    assert_eq!(anchor_map(&font, "acutecomb"), expect(&[("_top", 0.0, 500.0), ("top", 0.0, 650.0)]));
    assert_eq!(anchor_map(&font, "acutecomb.case"), expect(&[("_top", 0.0, 700.0), ("top", 0.0, 850.0)]));
    assert_eq!(anchor_map(&font, "cedillacomb"), expect(&[("_bottom", 0.0, 0.0), ("bottom", 0.0, -150.0)]));
    assert_eq!(anchor_map(&font, "ogonekcomb"), expect(&[("_ogonek", 20.0, 0.0)]));
    assert_eq!(anchor_map(&font, "horncomb"), expect(&[("_topright", -10.0, 500.0)]));
    assert_eq!(anchor_map(&font, "caroncomb.alt"), expect(&[("_topright", -5.0, 790.0)]));
    // Drawn above the capitals, and off the middle of its advance.
    draw(&mut font, "dotaccentcomb", 600.0, Some((100.0, 760.0, 200.0, 860.0)), &[]);
    assert_eq!(anchor_map(&font, "dotaccentcomb"), expect(&[("_top", 150.0, 700.0), ("top", 150.0, 860.0)]));
    // Drawn under the line of its kind: over the small letters, on the baseline, and across it.
    for (name, bottom, top, over) in [
        ("acutecomb.case", 550.0, 650.0, 500.0),
        ("acutecomb.case", 0.0, 100.0, 0.0),
        ("acutecomb", 60.0, 500.0, 0.0),
        ("acutecomb", -40.0, 60.0, -40.0),
    ] {
        draw(&mut font, name, 0.0, Some((-50.0, bottom, 50.0, top)), &[]);
        assert_eq!(anchor_map(&font, name), expect(&[("_top", 0.0, over), ("top", 0.0, top)]), "{name} {bottom}");
    }
    draw(&mut font, "dotaboverightcomb", 0.0, Some((-50.0, 550.0, 50.0, 650.0)), &[]);
    assert_eq!(anchor_map(&font, "dotaboverightcomb"), expect(&[("_topright", -50.0, 500.0)]));
}

#[test]
fn set_anchors_adds_only_what_the_layer_lacks() {
    let mut font = font_with(&[]);
    draw(&mut font, "a", 500.0, Some((50.0, 0.0, 450.0, 500.0)), &[("top", 1.0, 2.0)]);
    let added: Vec<String> = default_anchors(&font, &data(), "a", MASTER).unwrap().into_iter().map(|a| a.name).collect();
    assert_eq!(added, names(&["bottom", "ogonek"]));
    assert_eq!(default_anchors(&font, &data(), "nothere", MASTER), Err(ComponentsError::MissingGlyph("nothere".into())));
    assert!(matches!(default_anchors(&font, &data(), "a", "no-layer"), Err(ComponentsError::MissingLayer { .. })));
}

/// A letter made of parts takes the places of its base, not those its own outline would give.
#[test]
fn a_composite_takes_the_anchors_of_its_base() {
    let mut font = font_with(&[]);
    draw(&mut font, "e", 500.0, Some((50.0, 0.0, 450.0, 500.0)), &[("top", 270.0, 510.0), ("bottom", 240.0, 0.0)]);
    draw(&mut font, "dotbelowcomb", 0.0, Some((-40.0, -160.0, 100.0, -80.0)), &[("_bottom", 0.0, 0.0), ("bottom", 0.0, -170.0)]);
    draw(&mut font, "edotbelow", 500.0, None, &[]);
    font.glyph_mut("edotbelow").unwrap().layer_mut(MASTER).unwrap().shapes =
        vec![Shape::Component(Component::new("e", 0.0, 0.0)), Shape::Component(Component::new("dotbelowcomb", 240.0, 0.0))];
    let given = anchor_map(&font, "edotbelow");
    assert!(given.contains(&("top".to_string(), 270.0, 510.0)), "{given:?}");
    assert!(given.contains(&("bottom".to_string(), 240.0, -170.0)), "{given:?}");
}

#[test]
fn ligatures_get_carets_dividing_the_width() {
    let mut font = font_with(&[]);
    draw(&mut font, "f_f_l", 900.0, Some((0.0, 0.0, 900.0, 800.0)), &[]);
    assert_eq!(anchor_map(&font, "f_f_l"), expect(&[("caret_1", 300.0, 0.0), ("caret_2", 600.0, 0.0)]));
}

#[test]
fn segments_and_brushes_get_start_and_end() {
    let mut font = font_with(&[]);
    draw(&mut font, "_segment.stem", 300.0, None, &[]);
    {
        let mut g = font.glyph_mut("_segment.stem").unwrap();
        let line = |x, y| Node::new(x, y, NodeKind::Line);
        g.layer_mut(MASTER).unwrap().shapes = vec![Shape::Path(Path::new(false, vec![line(10.0, 0.0), line(150.0, 40.0), line(290.0, 0.0)]))];
    }
    draw(&mut font, "_brush.arrow", 400.0, Some((0.0, -50.0, 400.0, 50.0)), &[]);
    assert_eq!(anchor_map(&font, "_segment.stem"), expect(&[("start", 10.0, 0.0), ("end", 290.0, 0.0)]));
    assert_eq!(anchor_map(&font, "_brush.arrow"), expect(&[("start", 0.0, 0.0), ("end", 400.0, 0.0)]));
}

#[test]
fn centred_anchors_follow_the_italic_angle() {
    let mut font = font_with(&[]);
    font.set_metric_pos(MASTER, metric::ITALIC_ANGLE, 10.0).unwrap();
    draw(&mut font, "n", 500.0, Some((50.0, 0.0, 450.0, 500.0)), &[]);
    let shift = 250.0 * 10f64.to_radians().tan();
    let round = |v: f64| (v * 100.0).round() / 100.0;
    assert_eq!(anchor_map(&font, "n"), expect(&[("top", round(250.0 + shift), 500.0), ("bottom", round(250.0 - shift), 0.0)]));
}

#[test]
fn custom_anchor_lists_and_glyphs_without_anchors() {
    let font = font_with(&["period", "uni4E00"]);
    assert!(default_anchor_names(&font, &data(), "period").is_empty());
    assert!(default_anchor_names(&font, &data(), "uni4E00").is_empty());
    // Marks of other scripts by where they stand; accents with a width of their own attach to nothing.
    for (glyph, first) in [
        ("fatha-ar", Some("_top")),
        ("kasra-ar", Some("_bottom")),
        ("hiriq-hb", Some("_bottom")),
        ("maiEk-thai", Some("_top")),
        ("saraU-thai", Some("_bottom")),
        ("nukta-deva", Some("_bottom")),
        ("pulli-tamil", Some("_top")),
        ("acute", None),
        ("cedilla", None),
        ("ogonek", None),
    ] {
        assert_eq!(default_anchor_names(&font, &data(), glyph).first().map(String::as_str), first, "{glyph}");
    }
    let custom = GlyphData::with_custom(vec![vec![Record { name: "a".into(), anchors: Some("top, , extra".into()), ..Record::default() }]]).unwrap();
    assert_eq!(default_anchor_names(&font, &custom, "a"), names(&["top", "extra"]));
    // A suffixed glyph takes its base glyph's custom list.
    assert_eq!(default_anchor_names(&font, &custom, "a.ss01"), names(&["top", "extra"]));
}

// ── Circled numbers and fractions ──

#[test]
fn fractions_are_built_from_the_figures_of_one_set() {
    let font = font_with(&["one.numr", "two.dnom", "fraction", "onesuperior", "zerosuperior", "onehalf"]);
    assert_eq!(parts(&font, "onehalf"), names(&["one.numr", "fraction", "two.dnom"]));
    // A suffix no part has a glyph with leaves the plain parts.
    assert_eq!(parts(&font, "onehalf.sc"), names(&["one.numr", "fraction", "two.dnom"]));
    // One tenth, by its code point.
    assert_eq!(components_for(&font, &data(), "uni2152"), Err(missing("uni2152", &["one.dnom", "zero.dnom"])));
    assert_eq!(components_for(&font_with(&["fraction"]), &data(), "onehalf"), Err(missing("onehalf", &["one.numr", "two.dnom"])));
}

#[test]
fn the_figures_of_one_number_come_from_one_set() {
    // There is a `one.numr` and no `zero.numr`: the 10 takes both superior figures.
    let font = font_with(&["_part.circle", "one.numr", "onesuperior", "zerosuperior"]);
    assert_eq!(parts(&font, "one_zero.circled"), names(&["_part.circle", "onesuperior", "zerosuperior"]));
}

#[test]
fn a_circled_number_is_its_figures_inside_the_circle() {
    let mut font = font_with(&[]);
    draw(&mut font, "_part.circle", 600.0, Some((0.0, 0.0, 600.0, 600.0)), &[]);
    draw(&mut font, "one.numr", 300.0, Some((0.0, 0.0, 300.0, 400.0)), &[]);
    draw(&mut font, "zero.numr", 300.0, Some((0.0, 0.0, 300.0, 400.0)), &[]);
    // Not two circled figures side by side, as the parts of a ligature would be.
    let ten = parts(&font, "one_zero.circled");
    assert_eq!(ten, names(&["_part.circle", "one.numr", "zero.numr"]));
    let glyph = composite_glyph(&font, &data(), "one_zero.circled", &ten).unwrap();
    let layer = glyph.layer(MASTER).unwrap();
    assert_eq!(layer.width, 600.0);
    let places: Vec<Transform> = layer.shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c.transform) } else { None }).collect();
    // The figures are 600 wide together and may take 420 of the circle: 0.7, and in its middle.
    let small = |x: f64| Transform::Decomposed { pos: (x, 160.0), scale: (0.7, 0.7), angle: 0.0, slant: (0.0, 0.0) };
    assert_eq!(places, [Transform::translate(0.0, 0.0), small(90.0), small(300.0)]);
    // Where the figures go follows from the drawings: without one, nothing is built.
    draw(&mut font, "zero.numr", 300.0, None, &[]);
    assert!(matches!(composite_glyph(&font, &data(), "one_zero.circled", &ten), Err(ComponentsError::BadRecipe(_))));
    let bare = font_with(&["one.numr"]);
    assert_eq!(components_for(&bare, &data(), "one.circled"), Err(missing("one.circled", &[&data().nice_name(0x25EF)])));
}
