//! What automatic alignment places, by the category of the component's glyph, its stored alignment, its anchors and
//! what stands beside it (`components.autoAlignMixed`, `components.singleNumberComponentShiftsVertically`).

use std::sync::Arc;

use glyphcraft_model::{Alignment, Component, ComponentInfo, Font, Glyph, Shape, metric};

use crate::align::{align_layer, beside_the_rest, derives_width, released_components};
use crate::align_tests::{M, composite, drawn, font, letter_a, part, part_at, pos, with_info};
use crate::metrics::realign;

/// The width a composite stores: the designer's, which no part has.
const OWN: f64 = 777.0;

fn built_in() -> glyphcraft_glyphdata::GlyphData {
    glyphcraft_glyphdata::GlyphData::new().unwrap()
}

fn at(c: Component, alignment: Alignment) -> Component {
    with_info(c, ComponentInfo { alignment, ..Default::default() })
}

/// A composite with the width [`OWN`].
fn made_of(name: &str, parts: Vec<Component>) -> Glyph {
    let mut g = composite(name, parts);
    g.layers[0].width = OWN;
    g
}

/// The places of the components of `glyph` and its width, after alignment.
fn placed(f: &Font, glyph: &str) -> (Vec<(f64, f64)>, f64) {
    let stored = f.glyph(glyph).unwrap().layers[0].clone();
    let l = align_layer(f, &built_in(), glyph, M).unwrap().unwrap_or(stored);
    ((0..l.shapes.len()).map(|i| pos(&l, i)).collect(), l.width)
}

/// Every category with every alignment, with an anchor that finds its counterpart, one that does not and none, alone on
/// the layer and after a letter.
#[test]
fn the_category_the_alignment_and_the_anchor_decide_what_moves() {
    use Alignment::{Default as Rule, Disabled, Forced, Horizontal};
    // The glyph's name, its category in the font, and whether it counts as a letter or number.
    let kinds = [
        ("sample", Some("Letter"), true),
        ("sample", Some("Number"), true),
        ("sample", Some("Punctuation"), false),
        ("sample", Some("Symbol"), false),
        ("sample", Some("Mark"), false),
        ("sample", Some("Ornament of ours"), false),
        ("sample", None, true),
        ("_sample", None, false),
        ("_sample", Some("Letter"), true),
        ("period", None, false),
        ("period", Some("Letter"), true),
        ("n", None, true),
        ("n", Some("Symbol"), false),
    ];
    // `_top` finds the `top` of `A`; nothing offers `ogonek`.
    #[allow(clippy::type_complexity)]
    let anchors: [(&str, &[(&str, f64, f64)]); 3] = [("held", &[("_top", 10.0, 20.0)]), ("lost", &[("_ogonek", 10.0, 20.0)]), ("bare", &[])];
    for (name, category, plain) in kinds {
        for (hold, own) in anchors {
            let mut sample = drawn(name, 300.0, (20.0, 0.0, 280.0, 100.0), own);
            sample.info.category = category.map(Into::into);
            // A glyph nobody knows is a mark once it has an anchor to attach with.
            let unknown = name == "sample" && category.is_none();
            let follows = if unknown { hold == "bare" } else { plain };
            for alignment in [Rule, Forced, Horizontal, Disabled] {
                let alone = made_of("alone", vec![at(part_at(name, 7.0, 50.0), alignment)]);
                let beside = made_of("beside", vec![part_at("A", 7.0, 0.0), at(part_at(name, 40.0, 50.0), alignment)]);
                let f = font(vec![letter_a(), sample.clone(), alone, beside]);
                let case = format!("{name} {category:?} {hold} {alignment:?}");
                let stays = alignment == Disabled || (alignment == Rule && !follows);

                let wanted = if stays { (vec![(7.0, 50.0)], OWN) } else { (vec![(0.0, 50.0)], 300.0) };
                assert_eq!(placed(&f, "alone"), wanted, "{case}, alone");

                let y = |y: f64| if alignment == Horizontal { 50.0 } else { y };
                let waits = hold == "lost" && !plain || (unknown && hold == "lost");
                let wanted = match alignment {
                    Disabled => (vec![(7.0, 0.0), (40.0, 50.0)], OWN),
                    _ if hold == "held" => (vec![(0.0, 0.0), (290.0, y(680.0))], 600.0),
                    _ if stays => (vec![(7.0, 0.0), (40.0, 50.0)], OWN),
                    _ if waits => (vec![(0.0, 0.0), (40.0, 50.0)], 600.0),
                    _ => (vec![(0.0, 0.0), (600.0, y(0.0))], 900.0),
                };
                assert_eq!(placed(&f, "beside"), wanted, "{case}, beside a letter");
                for glyph in ["alone", "beside"] {
                    let g = f.glyph(glyph).unwrap();
                    let own = placed(&f, glyph).1 == OWN;
                    assert_eq!(derives_width(&f, &built_in(), g, &g.layers[0]), !own, "{case}, {glyph}: who gives the width");
                }
            }
        }
    }
}

/// Glyphs of real fonts that the letters around them, or their base, must not move: every one is as the designer left it.
#[test]
fn punctuation_of_real_fonts_keeps_its_place() {
    let glyphs = |names: &[(&str, f64)]| names.iter().map(|(n, w)| drawn(n, *w, (10.0, 0.0, w - 10.0, 100.0), &[])).collect::<Vec<_>>();
    let mut all = glyphs(&[
        ("period", 200.0),
        ("comma", 210.0),
        ("quoteright", 220.0),
        ("quotesingle", 180.0),
        ("hyphen", 400.0),
        ("endash", 500.0),
        ("exclamdown", 250.0),
        ("periodcentered", 260.0),
        ("fraction", 150.0),
        ("n", 560.0),
        ("L", 520.0),
        ("six", 580.0),
    ]);
    let stay: Vec<(&str, Vec<Component>)> = vec![
        ("colon", vec![part_at("period", 5.0, 0.0), part_at("period", 5.0, 400.0)]),
        ("quotesinglbase", vec![part_at("comma", 12.0, -20.0)]),
        ("quotedblright", vec![part_at("quoteright", 0.0, 0.0), part_at("quoteright", 190.0, 0.0)]),
        ("hyphen.case", vec![part_at("hyphen", 10.0, 120.0)]),
        ("endash.case", vec![part_at("endash", 0.0, 120.0)]),
        ("exclamdown.case", vec![part_at("exclamdown", 0.0, 200.0)]),
        ("anoteleia", vec![part_at("periodcentered", 3.0, 30.0)]),
        ("napostrophe", vec![part_at("quoteright", -30.0, 0.0), part_at("n", 150.0, 0.0)]),
        ("Ldot", vec![part_at("L", 4.0, 0.0), part_at("periodcentered", 300.0, 40.0)]),
        ("onehalf", vec![part_at("six", 6.0, 200.0), part_at("fraction", 300.0, 0.0), part_at("six", 420.0, 0.0)]),
        ("six.tf", vec![part_at("six", 15.0, 0.0)]),
        ("six.sc.tosf", vec![part_at("six", 15.0, 0.0)]),
    ];
    // The font says so: the glyph data counts a fraction as a number.
    all.iter_mut().filter(|g| g.name == "fraction").for_each(|g| g.info.category = Some("Symbol".into()));
    all.extend(stay.iter().map(|(name, parts)| made_of(name, parts.clone())));
    // These follow, one of them raised.
    all.extend([made_of("n.subs", vec![part_at("n", 9.0, -150.0)]), made_of("six.sinf", vec![part_at("six", 9.0, -150.0)])]);
    // A metrics key gives the number its width; an offset only adds to the one it gets.
    let keyed = |name: &str, key: &str| {
        let mut g = made_of(name, vec![part_at("six", 9.0, 0.0)]);
        g.info.metrics_keys.width = (!key.starts_with("=+")).then(|| key.to_string());
        g.info.metrics_keys.right = key.starts_with("=+").then(|| key.to_string());
        g
    };
    all.extend([keyed("six.wide", "=670"), keyed("six.more", "=+10")]);
    let f = font(all);
    for (name, parts) in &stay {
        assert_eq!(align_layer(&f, &built_in(), name, M).unwrap(), None, "{name}");
        let g = f.glyph(name).unwrap();
        assert_eq!(released_components(&f, &built_in(), g, &g.layers[0]).len(), parts.len(), "{name}: every part can be moved");
    }
    assert_eq!(placed(&f, "n.subs"), (vec![(0.0, -150.0)], 560.0));
    assert_eq!(placed(&f, "six.sinf"), (vec![(0.0, -150.0)], 580.0));
    assert_eq!(placed(&f, "six.wide"), (vec![(9.0, 0.0)], OWN));
    assert_eq!(placed(&f, "six.more"), (vec![(0.0, 0.0)], 590.0));
}

/// The first part of a chain is held by the next one: only what nothing joins is let go.
#[test]
fn a_part_that_the_next_one_joins_begins_the_row() {
    let f = font(vec![
        letter_a(),
        drawn("_part.stem", 120.0, (20.0, 0.0, 100.0, 500.0), &[("#exit", 100.0, 400.0)]),
        drawn("_part.arch", 300.0, (0.0, 300.0, 300.0, 500.0), &[("#entry", 0.0, 400.0), ("#exit", 300.0, 400.0)]),
        drawn("_part.dot", 90.0, (0.0, 0.0, 90.0, 90.0), &[]),
        made_of("n", vec![part_at("_part.stem", 5.0, 0.0), part_at("_part.arch", 9.0, 0.0)]),
        made_of("An", vec![part_at("A", 5.0, 0.0), part_at("_part.stem", 5.0, 0.0), part_at("_part.arch", 9.0, 0.0)]),
        made_of("ndot", vec![part_at("_part.stem", 5.0, 0.0), part_at("_part.arch", 9.0, 0.0), part_at("_part.dot", 50.0, 60.0)]),
        made_of("stem", vec![part_at("_part.stem", 5.0, 0.0)]),
    ]);
    assert_eq!(placed(&f, "n"), (vec![(0.0, 0.0), (100.0, 0.0)], 400.0));
    assert_eq!(placed(&f, "An"), (vec![(0.0, 0.0), (600.0, 0.0), (700.0, 0.0)], 1000.0));
    assert_eq!(placed(&f, "ndot"), (vec![(5.0, 0.0), (105.0, 0.0), (50.0, 60.0)], OWN), "the dot releases the stem, and the arch stays on it");
    assert_eq!(placed(&f, "stem"), (vec![(5.0, 0.0)], OWN), "a part alone");
}

/// In an italic what stands above the baseline stands on the slant, and follows when the angle changes.
#[test]
fn a_raised_component_alone_stands_on_the_slant() {
    let raised = |name: &str, alignment| made_of(&format!("{name}.sups"), vec![at(part_at(name, 0.0, 300.0), alignment)]);
    let glyphs = || {
        vec![
            drawn("two", 500.0, (20.0, 0.0, 480.0, 700.0), &[]),
            drawn("a", 480.0, (20.0, 0.0, 460.0, 500.0), &[]),
            drawn("hyphen", 400.0, (20.0, 200.0, 380.0, 280.0), &[]),
            drawn("plus", 600.0, (20.0, 100.0, 580.0, 600.0), &[]),
            drawn("three", 510.0, (20.0, 0.0, 480.0, 700.0), &[]),
            raised("two", Alignment::Default),
            raised("a", Alignment::Default),
            raised("hyphen", Alignment::Forced),
            raised("plus", Alignment::Default),
            raised("three", Alignment::Horizontal),
        ]
    };
    let upright = font(glyphs());
    let mut italic = upright.clone();
    italic.set_metric_pos(M, metric::ITALIC_ANGLE, 10.0).unwrap();
    // 300 · tan 10° = 52.9
    let wanted = [("two", 53.0, 500.0), ("a", 53.0, 480.0), ("hyphen", 53.0, 400.0), ("plus", 0.0, OWN), ("three", 0.0, 510.0)];
    for (name, x, width) in wanted {
        assert_eq!(placed(&italic, &format!("{name}.sups")), (vec![(x, 300.0)], width), "{name}");
    }
    // Only the angle changes: what leans follows, everything else keeps the width it stores.
    let out = realign(&upright, italic, &built_in()).unwrap();
    for (name, x, width) in [("two", 53.0, 500.0), ("a", 53.0, 480.0), ("hyphen", 53.0, 400.0), ("plus", 0.0, OWN), ("three", 0.0, OWN)] {
        let l = &out.glyph(&format!("{name}.sups")).unwrap().layers[0];
        assert_eq!((pos(l, 0), l.width), ((x, 300.0), width), "{name} after the angle changed");
    }
}

/// A change of the base's category, or of the composite's name, decides anew.
#[test]
fn a_new_category_or_name_decides_what_the_next_alignment_places() {
    let six = || drawn("six", 580.0, (10.0, 0.0, 570.0, 700.0), &[]);
    let old = font(vec![six(), made_of("circled", vec![part_at("six", 9.0, 40.0)])]);
    let first = realign(&Font::new("Test"), old.clone(), &built_in()).unwrap();
    assert_eq!((pos(&first.glyph("circled").unwrap().layers[0], 0), first.glyph("circled").unwrap().layers[0].width), ((0.0, 40.0), 580.0));

    let mut symbol = old.clone();
    symbol.glyphs.get_mut("six").unwrap().info.category = Some("Symbol".into());
    let mut back = symbol.clone();
    let symbol = realign(&old, symbol, &built_in()).unwrap();
    assert_eq!(symbol.glyph("circled").unwrap().layers[0].width, OWN, "a symbol gives nothing");
    back.glyphs.get_mut("six").unwrap().info.category = None;
    let back = realign(&symbol, back, &built_in()).unwrap();
    assert_eq!(back.glyph("circled").unwrap().layers[0].width, 580.0, "a number again");

    let tabular = font(vec![six(), made_of("six.tf", vec![part_at("six", 9.0, 40.0)])]);
    let out = realign(&old, tabular, &built_in()).unwrap();
    assert_eq!(out.glyph("six.tf").unwrap().layers[0].width, OWN, "a tabular figure has a width of its own");
}

/// What gave a lone number a width of its own is taken away: a width typed in its stead and the place stay, for good.
#[test]
fn a_number_that_loses_its_own_width_is_placed_by_hand() {
    let six = || drawn("six", 580.0, (10.0, 0.0, 570.0, 700.0), &[]);
    let with = |name: &str, width: f64, key: fn(&mut Glyph)| {
        let mut g = made_of(name, vec![part_at("six", 9.0, 40.0)]);
        g.layers[0].width = width;
        key(&mut g);
        g
    };
    let bare = |_: &mut Glyph| ();
    let width: fn(&mut Glyph) = |g| g.info.metrics_keys.width = Some("=670".into());
    let side: fn(&mut Glyph) = |g| g.layers[0].info.metrics_keys.left = Some("=n".into());
    let offset: fn(&mut Glyph) = |g| g.info.metrics_keys.right = Some("=+10".into());
    let held = ((9.0, 40.0), 600.0, Alignment::Disabled);
    let cases = [
        ("the width key", with("six.wide", 670.0, width), with("six.wide", 600.0, bare), held),
        ("the only side key", with("six.wide", 670.0, side), with("six.wide", 600.0, bare), held),
        ("a key for another", with("six.wide", 670.0, width), with("six.wide", 600.0, side), ((9.0, 40.0), 600.0, Alignment::Default)),
        ("an offset for the key", with("six.wide", 670.0, width), with("six.wide", 600.0, offset), ((0.0, 40.0), 590.0, Alignment::Default)),
        ("the name", with("six.tf", 600.0, bare), with("six.alt", 600.0, bare), held),
        ("nothing", with("six.alt", 600.0, bare), with("six.alt", 610.0, bare), ((0.0, 40.0), 580.0, Alignment::Default)),
    ];
    for (what, before, after, wanted) in cases {
        let name = after.name.clone();
        let out = realign(&font(vec![six(), before]), font(vec![six(), after]), &built_in()).unwrap();
        let l = &out.glyph(&name).unwrap().layers[0];
        let Shape::Component(c) = &l.shapes[0] else { panic!("a component") };
        assert_eq!((pos(l, 0), l.width, c.info.alignment), wanted, "{what}");
        // The next edit of the base finds it as it is.
        let mut wider = out.clone();
        wider.glyphs.get_mut("six").unwrap().layers[0].width = 700.0;
        let next = realign(&out, wider, &built_in()).unwrap();
        let follows = wanted.0.0 == 0.0;
        assert_eq!(next.glyph(&name).unwrap().layers[0].width != wanted.1, follows, "{what}: after an edit of the base");
    }
}

/// What is added and not aligned begins where the layer ends.
#[test]
fn added_parts_stand_beside_the_rest() {
    use Alignment::Forced;
    let mut f = font(vec![
        letter_a(),
        drawn("period", 200.0, (50.0, 0.0, 150.0, 100.0), &[]),
        drawn("acutecomb", 0.0, (-50.0, 520.0, 50.0, 620.0), &[("_ogonek", 0.0, 0.0)]),
        made_of("dots", vec![part("period"), part("period"), part("period")]),
        made_of("Adot", vec![part_at("A", 10.0, 0.0), part("period")]),
        made_of("word", vec![part("A"), part("acutecomb"), part("period"), part("A"), part("acutecomb")]),
        made_of("AA", vec![part("A"), part("A")]),
        made_of("byhand", vec![at(part_at("A", 10.0, 0.0), Alignment::Disabled), part("period")]),
        made_of("ellipsis", vec![at(part("period"), Forced), at(part_at("period", 200.0, 0.0), Forced), part("period"), part("period")]),
        made_of("Aellipsis", vec![at(part("A"), Forced), part("period"), part("A")]),
        made_of("ended", vec![at(part("A"), Forced), part_at("period", 600.0, 0.0), part("A")]),
    ]);
    let after = |f: &Font, glyph: &str, from: usize| {
        let g = f.glyph(glyph).unwrap();
        beside_the_rest(f, f, &built_in(), g, &g.layers[0], from).map(|l| ((0..l.shapes.len()).map(|i| pos(&l, i).0).collect::<Vec<_>>(), l.width))
    };
    assert_eq!(after(&f, "dots", 0), Some((vec![0.0, 200.0, 400.0], 600.0)), "into an empty glyph, whose old width says nothing");
    assert_eq!(after(&f, "dots", 2), Some((vec![0.0, 0.0, OWN], OWN + 200.0)));
    assert_eq!(after(&f, "Adot", 1), Some((vec![10.0, OWN], OWN + 200.0)));
    assert_eq!(after(&f, "word", 0), Some((vec![0.0, 0.0, 600.0, 800.0, 800.0], 1400.0)), "each accent goes to its letter");
    assert_eq!(after(&f, "AA", 1), None, "alignment places letters");
    assert_eq!(after(&f, "byhand", 1), None);
    // Alignment gives the width: what is added joins the row, and stays in it.
    assert_eq!(after(&f, "ellipsis", 2), Some((vec![0.0, 200.0, 400.0, 600.0], 800.0)));
    assert_eq!(after(&f, "Aellipsis", 1), Some((vec![0.0, 600.0, 800.0], 1400.0)), "the letter after the period too");
    let g = f.glyph("Aellipsis").unwrap();
    let joined = beside_the_rest(&f, &f, &built_in(), g, &g.layers[0], 1).unwrap();
    assert!(joined.shapes.iter().all(|s| matches!(s, Shape::Component(c) if c.info.alignment == Forced)));
    assert_eq!(after(&f, "ended", 2), Some((vec![0.0, 600.0, 800.0], OWN)), "behind the last part, and the width stays");
    // The font leaves everything to the person.
    Arc::make_mut(&mut f.info).settings.disables_automatic_alignment = Some(true);
    assert_eq!(after(&f, "dots", 0), None);
}
