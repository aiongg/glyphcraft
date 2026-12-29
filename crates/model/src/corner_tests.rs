//! Corner component tests. The cases are rebuilt from fontc's
//! `resources/testdata/glyphs3/CornerComponents.glyphs` (Apache-2.0), whose `.expectation`
//! glyphs hold the reference app's output; fontc took them from glyphsLib's corner component
//! tests (Apache-2.0). `RULES` and seven of the cases have the output of glyphsLib's corner filter
//! at commit a8ceb23, the version `xtask/corpus.toml` pins.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use super::*;
use crate::{Anchor, Font, Glyph, Layer, LayerInfo, LayerInfoBox, Node, NodeKind, Path, Shape};

/// A test glyph: name, corner hints (glyph, path, node, scale x, scale y, options), paths, and
/// the fitted paths.
type Case = (&'static str, &'static [(&'static str, usize, usize, f64, f64, i64)], &'static [&'static str], &'static [&'static str]);
/// A corner glyph: name, anchors, paths.
type CornerGlyph = (&'static str, &'static [(&'static str, f64, f64)], &'static [&'static str]);

/// The paths are the output of the reference app's build 3436 that the file stores, except in `ad`,
/// `ai`, `ak`, `al`, `am`, `ap` and `ax`: version 3.5 places some nodes of these elsewhere, and they
/// have the output of glyphsLib's filter, which equals that of build 3532 but for one node of `ap`.
const CASES: &[Case] = &[
    (
        "aa_simple_angleinstroke",
        &[("_corner.one", 0, 0, 1.0, 1.0, 0)],
        &["c:(200,100,l),(414,100,l),(100,300,l)"],
        &["c:(175,150,l),(150,150,l),(150,100,l),(225,100,l),(414,100,l),(100,300,l)"],
    ),
    (
        "ab_simple_angled",
        &[("_corner.one", 0, 0, 1.0, 1.0, 0)],
        &["c:(100,100,l),(500,400,l),(100,400,l)"],
        &["c:(100,163,l),(30,110,l),(60,70,l),(120,115,l),(500,400,l),(100,400,l)"],
    ),
    (
        "ac_scale",
        &[("_corner.one", 0, 0, 1.2, 1.5, 0)],
        &["c:(38,86,l),(302,86,l),(412,500,l),(148,500,l)"],
        &["c:(58,161,l),(-22,161,l),(-22,86,l),(68,86,l),(302,86,l),(412,500,l),(148,500,l)"],
    ),
    (
        "ad_curved_instroke",
        &[("_corner.one", 0, 2, 1.0, 1.0, 0)],
        &["c:(162,279,o),(150,200,o),(100,100,c),(500,400,l),(100,400,l)"],
        &["c:(143,315,o),(151,251,o),(134,186,c),(30,110,l),(60,70,l),(120,115,l),(500,400,l),(100,400,l)"],
    ),
    (
        "ae_curved_corner_firstseg",
        &[("_corner.two", 0, 0, 1.0, 1.0, 0)],
        &["c:(100,0,l),(400,0,l),(400,500,l),(100,500,l)"],
        &["c:(100,50,l),(66,50,o),(13,50,o),(13,0,c),(121,0,l),(400,0,l),(400,500,l),(100,500,l)"],
    ),
    (
        "af_curved_corner_firstseg_slanted",
        &[("_corner.two", 0, 0, 1.0, 1.0, 0)],
        &["c:(100,0,l),(400,0,l),(534,500,l),(234,500,l)"],
        &["c:(113,50,l),(79,50,o),(13,50,o),(13,0,c),(121,0,l),(400,0,l),(534,500,l),(234,500,l)"],
    ),
    (
        "ag_curved_corner_bothsegs",
        &[("_corner.three", 0, 0, 1.0, 1.0, 0)],
        &["c:(100,0,l),(400,0,l),(400,500,l),(100,500,l)"],
        &["c:(100,50,l),(75,50,o),(26,53,o),(10,32,c),(0,10,l),(36,32,o),(84,14,o),(120,0,c),(400,0,l),(400,500,l),(100,500,l)"],
    ),
    (
        "ag_curved_corner_bothsegs_rotated",
        &[("_corner.three", 0, 0, 1.0, 1.0, 0)],
        &["c:(-12,83,l),(248,-67,l),(498,367,l),(238,517,l)"],
        &["c:(13,126,l),(-9,139,o),(-50,166,o),(-74,156,c),(-94,142,l),(-51,143,o),(-19,103,o),(5,73,c),(248,-67,l),(498,367,l),(238,517,l)"],
    ),
    (
        "ah_origin",
        &[("_corner.four", 0, 0, 1.0, 1.0, 0)],
        &["c:(50,0,l),(210,0,l),(210,500,l),(50,500,l)"],
        &["c:(50,50,l),(20,2,l),(53,-26,l),(100,0,l),(210,0,l),(210,500,l),(50,500,l)"],
    ),
    (
        "ai_curved_outstroke",
        &[("_corner.one", 0, 0, 1.0, 1.0, 0)],
        &["c:(550,252,l),(526,294,o),(175,497,o),(90,448,c),(290,102,l)"],
        &["c:(505,226,l),(549,181,l),(585,216,l),(533,270,l),(456,333,o),(166,492,o),(90,448,c),(290,102,l)"],
    ),
    (
        "aj_right_alignment",
        &[("_corner.one", 0, 1, 1.0, 1.0, 1)],
        &["c:(84,0,l),(234,0,l),(234,500,l),(84,500,l)"],
        &["c:(84,0,l),(184,0,l),(184,-50,l),(234,-50,l),(234,25,l),(234,500,l),(84,500,l)"],
    ),
    (
        "ak_right_slanted",
        &[("_corner.one", 0, 1, 1.0, 1.0, 1)],
        &["c:(84,0,l),(234,0,l),(534,500,l),(384,500,l)"],
        &["c:(84,0,l),(184,0,l),(184,-50,l),(234,-50,l),(247,21,l),(534,500,l),(384,500,l)"],
    ),
    (
        "al_unaligned",
        &[("_corner.one", 0, 0, 1.0, 1.0, 4)],
        &["c:(236,-29,l),(496,121,l),(246,554,l),(-14,404,l)"],
        &["c:(207,21,l),(186,21,l),(186,-29,l),(258,-17,l),(496,121,l),(246,554,l),(-14,404,l)"],
    ),
    (
        "am_middle",
        &[("_corner.one", 0, 1, 1.0, 1.0, 2)],
        &["c:(325,0,l),(425,0,l),(125,500,l),(25,500,l)"],
        &["c:(325,0,l),(373,0,l),(390,-62,l),(438,-48,l),(412,21,l),(125,500,l),(25,500,l)"],
    ),
    (
        "an_flippy",
        &[("_corner.two", 0, 0, -1.0, 1.0, 0)],
        &["c:(41,0,l),(141,0,l),(141,500,l),(41,500,l)"],
        &["c:(41,21,l),(41,-87,l),(91,-87,o),(91,-34,o),(91,0,c),(141,0,l),(141,500,l),(41,500,l)"],
    ),
    (
        "ao_firstnode",
        &[("_corner.two", 0, 3, 1.0, 1.0, 0)],
        &["c:(41,0,l),(141,0,l),(141,500,l),(41,500,l)"],
        &["c:(91,534,o),(91,587,o),(41,587,c),(41,479,l),(41,0,l),(141,0,l),(141,500,l),(91,500,l)"],
    ),
    (
        "ap_twoofthem",
        &[("_corner.two", 0, 0, 1.0, 1.0, 0), ("_corner.two", 0, 1, -1.0, 1.0, 1)],
        &["c:(148,0,l),(283,50,l),(283,500,l),(148,450,l)"],
        &["c:(148,53,l),(116,42,o),(49,17,o),(66,-30,c),(168,7,l),(263,43,l),(364,80,l),(347,127,o),(315,115,o),(283,103,c),(283,500,l),(148,450,l)"],
    ),
    (
        "aq_rightleg",
        &[("_corner.slab", 0, 1, -1.0, 1.0, 1)],
        &["c:(88,0,l),(188,0,l),(284,500,l),(184,500,l)"],
        &["c:(88,0,l),(179,0,l),(284,0,l),(284,27,l),(193,27,l),(284,500,l),(184,500,l)"],
    ),
    (
        "ar_leftleg",
        &[("_corner.slab", 0, 1, -1.0, 1.0, 1)],
        &["c:(433,0,l),(483,0,l),(110,381,l),(84,359,l)"],
        &["c:(433,0,l),(474,0,l),(579,0,l),(579,27,l),(457,27,l),(110,381,l),(84,359,l)"],
    ),
    (
        "as_closedpaths",
        &[("_corner.pretty", 0, 0, 1.0, 1.0, 0), ("_corner.pretty", 0, 2, 1.0, 1.0, 0)],
        &["c:(152,1,l),(452,1,l),(452,501,l),(152,501,l)"],
        &[
            "c:(152,28,l),(113,66,o),(28,12,o),(7,-51,c),(47,-76,o),(97,-85,o),(161,1,c),(452,1,l),(452,474,l),(491,436,o),(576,490,o),(597,553,c),(557,578,o),(507,587,o),(443,501,c),(152,501,l)",
            "c:(44,-50,o),(34,-40,o),(34,-28,cs),(34,-17,o),(44,-7,o),(55,-7,cs),(67,-7,o),(77,-17,o),(77,-28,cs),(77,-40,o),(67,-50,o),(55,-50,cs)",
            "c:(101,-101,o),(39,-93,o),(-13,-62,c),(16,20,o),(123,86,o),(171,38,c),(179,46,l),(122,101,o),(2,23,o),(-25,-66,c),(30,-101,o),(101,-117,o),(191,3,c),(183,9,l)",
            "c:(560,552,o),(570,542,o),(570,530,cs),(570,519,o),(560,509,o),(549,509,cs),(537,509,o),(527,519,o),(527,530,cs),(527,542,o),(537,552,o),(549,552,cs)",
            "c:(503,603,o),(565,595,o),(617,564,c),(588,482,o),(481,416,o),(433,464,c),(425,456,l),(482,401,o),(602,479,o),(629,568,c),(574,603,o),(503,619,o),(413,499,c),(421,493,l)",
        ],
    ),
    (
        "at_unaligned_lastseg",
        &[("_corner.five", 0, 0, 1.0, 1.0, 0)],
        &["c:(96,0,l),(396,0,l),(396,500,l),(96,500,l)"],
        &["c:(96,28,l),(11,-22,l),(41,-72,l),(163,0,l),(396,0,l),(396,500,l),(96,500,l)"],
    ),
    (
        "aw_direction",
        &[("_corner.large", 0, 4, 1.0, 1.0, 0)],
        &["c:(246,0,l),(246,217,l),(198,154,o),(92,112,o),(37,112,c),(8,0,l)"],
        &["c:(246,0,l),(246,217,l),(198,154,o),(92,112,o),(37,112,c),(24,107,l),(0,12,l),(8,0,l),(8,0,l)"],
    ),
    (
        "ax_curved_instroke2",
        &[("_corner.one", 0, 2, 1.0, 1.0, 0)],
        &["c:(372,469,o),(106,256,o),(106,128,c),(382,0,l),(501,469,l)"],
        &["c:(387,469,o),(168,304,o),(117,177,c),(82,194,l),(61,149,l),(129,117,l),(382,0,l),(501,469,l)"],
    ),
    (
        "au_left_anchoronpath",
        &[("_corner.six", 0, 0, 1.0, 1.0, 0)],
        &["c:(244,-40,l),(503,110,l),(315,579,l),(55,429,l)"],
        &["c:(231,126,l),(101,50,l),(176,-79,l),(327,8,l),(503,110,l),(315,579,l),(55,429,l)"],
    ),
    (
        "av_left_anchoroffpath",
        &[("_corner.seven", 0, 0, 1.0, 1.0, 0)],
        &["c:(100,0,l),(400,0,l),(500,500,l),(200,500,l)"],
        &["c:(130,150,l),(-30,150,l),(-30,0,l),(145,0,l),(400,0,l),(500,500,l),(200,500,l)"],
    ),
];
const CORNERS: &[CornerGlyph] = &[
    ("_corner.five", &[], &["o:(0,24,l),(-84,24,l),(-84,-34,l),(58,-34,l)"]),
    ("_corner.four", &[("origin", 0.0, 500.0)], &["o:(0,550,l),(-30,502,l),(3,474,l),(50,500,l)"]),
    ("_corner.large", &[], &["o:(0,0,l),(8,-11,l),(106,-11,l),(116,0,l)"]),
    ("_corner.one", &[], &["o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)"]),
    (
        "_corner.pretty",
        &[],
        &[
            "o:(0,27,l),(-39,65,o),(-124,11,o),(-145,-52,c),(-105,-77,o),(-55,-86,o),(9,0,c)",
            "c:(-108,-51,o),(-118,-41,o),(-118,-29,cs),(-118,-18,o),(-108,-8,o),(-97,-8,cs),(-85,-8,o),(-75,-18,o),(-75,-29,cs),(-75,-41,o),(-85,-51,o),(-97,-51,cs)",
            "c:(-51,-102,o),(-113,-94,o),(-165,-63,c),(-136,19,o),(-29,85,o),(19,37,c),(27,45,l),(-30,100,o),(-150,22,o),(-177,-67,c),(-122,-102,o),(-51,-118,o),(39,2,c),(31,8,l)",
        ],
    ),
    ("_corner.seven", &[("left", 0.0, 100.0)], &["o:(0,150,l),(-150,150,l),(-150,0,l),(25,0,l)"]),
    ("_corner.six", &[("left", -50.0, 150.0)], &["o:(0,150,l),(-150,150,l),(-150,0,l),(25,0,l)"]),
    ("_corner.slab", &[], &["o:(0,27,l),(-96,27,l),(-96,0,l),(9,0,l)"]),
    ("_corner.three", &[], &["o:(0,50,l),(-25,50,o),(-74,53,o),(-90,32,c),(-100,10,l),(-64,32,o),(-16,14,o),(20,0,c)"]),
    ("_corner.two", &[], &["o:(0,50,l),(-34,50,o),(-87,50,o),(-87,0,c),(21,0,l)"]),
];

/// A path from `c:(x,y,l),(x,y,o),(x,y,cs)…` (`o:` for an open path), as `.glyphs` writes nodes.
fn path(text: &str) -> Path {
    let (kind, list) = text.split_once(':').unwrap();
    let nodes = list
        .trim_matches(|c| c == '(' || c == ')')
        .split("),(")
        .map(|n| {
            let parts: Vec<&str> = n.split(',').collect();
            let (x, y) = (parts[0].parse().unwrap(), parts[1].parse().unwrap());
            let mut node = Node::new(
                x,
                y,
                match parts[2].trim_end_matches('s') {
                    "l" => NodeKind::Line,
                    "c" => NodeKind::Curve,
                    "q" => NodeKind::QCurve,
                    "o" => NodeKind::OffCurve,
                    other => panic!("node kind {other}"),
                },
            );
            node.smooth = parts[2].len() == 2;
            node
        })
        .collect();
    let mut nodes: Vec<Node> = nodes;
    // Written in the reference's file order, a closed path's start node last; the reader moves
    // it to the front.
    if kind == "c" {
        nodes.rotate_right(1);
    }
    Path::new(kind == "c", nodes)
}

fn points(shapes: &[Shape]) -> Vec<Vec<(f64, f64)>> {
    shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p.nodes.iter().map(|n| (n.x, n.y)).collect()) } else { None }).collect()
}

/// Draws `name` on master `m01`, adding the glyph unless the starting glyph set has it.
fn add_glyph(font: &mut Font, name: &str, anchors: &[(&str, f64, f64)], paths: &[&str]) {
    if font.glyph(name).is_none() {
        font.add_glyph(name, Vec::new(), 600.0).unwrap();
    }
    let mut g = font.glyph_mut(name).unwrap();
    let l = g.layer_mut("m01").unwrap();
    l.shapes = paths.iter().map(|p| Shape::Path(path(p))).collect();
    l.anchors = anchors.iter().map(|&(n, x, y)| Anchor::new(n, x, y)).collect();
}

fn set_hints(font: &mut Font, glyph: &str, hints: Vec<Hint>) {
    let mut g = font.glyph_mut(glyph).unwrap();
    g.layer_mut("m01").unwrap().info.hints = hints;
}

/// A font with every corner glyph of the cases and the case glyph `name`.
fn case_font(case: &Case) -> Font {
    let (name, hints, paths, _) = *case;
    let mut font = Font::new("Corners");
    for &(corner, anchors, corner_paths) in CORNERS {
        add_glyph(&mut font, corner, anchors, corner_paths);
    }
    add_glyph(&mut font, name, &[], paths);
    let hints = hints
        .iter()
        .map(|&(corner, shape, node, sx, sy, options)| {
            let mut h = CornerHint::new(corner, shape, node);
            h.scale = Vec2::new(sx, sy);
            h.alignment = CornerAlignment::from_option(options as f64);
            h.to_hint()
        })
        .collect();
    set_hints(&mut font, name, hints);
    font
}

fn fitted(font: &Font, glyph: &str) -> Vec<Shape> {
    fitted_layer(font, font.glyph(glyph).unwrap().layer("m01").unwrap())
}

fn fitted_layer(font: &Font, layer: &Layer) -> Vec<Shape> {
    insert_corners(font, layer).unwrap().unwrap()
}

/// Every case of the test source, mirrored corners (`an_flippy`, `ap_twoofthem`, `aq_rightleg`,
/// `ar_leftleg`), closed paths in the corner glyph, an `origin` anchor and a `left` anchor included.
#[test]
fn corner_components_fit_as_the_reference_draws_them() {
    let mut wrong = Vec::new();
    for case in CASES {
        let font = case_font(case);
        let got = points(&fitted(&font, case.0));
        let want: Vec<Shape> = case.3.iter().map(|p| Shape::Path(path(p))).collect();
        if got != points(&want) {
            wrong.push(format!("{}: got {got:?}", case.0));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_master_without_a_corner_drawing_shows_the_first_masters() {
    let mut glyph = Glyph::new("_corner.a");
    let mut drawn = Layer::new("m01".to_string(), 0.0);
    drawn.shapes = vec![Shape::Path(path("o:(0,0,l),(20,0,l)"))];
    glyph.layers = vec![drawn, Layer::new("m02".to_string(), 0.0)];
    assert_eq!(corner_layer(&glyph, "m02").map(|layer| layer.master.as_str()), Some("m01"));
    assert_eq!(corner_layer(&glyph, "m01").map(|layer| layer.master.as_str()), Some("m01"));
}

const ONE: &str = "o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)";
const BRACKET: &str = "o:(0,60,l),(0,30,o),(-20,0,o),(-40,0,c),(-40,-20,l),(30,-20,l)";
const UPRIGHT: &str = "c:(100,0,l),(400,0,l),(400,500,l),(100,500,l)";
const SLANTED: &str = "c:(100,0,l),(400,0,l),(500,500,l),(200,500,l)";
const ELL: &str = "c:(100,0,l),(400,0,l),(400,100,l),(200,100,l),(200,500,l),(100,500,l)";
const SLANTED_ELL: &str = "c:(100,0,l),(400,0,l),(400,100,l),(200,100,l),(260,500,l),(100,500,l)";
const BENT: &str = "c:(100,0,l),(400,0,l),(480,150,o),(480,350,o),(400,500,c),(100,500,l),(40,350,o),(20,150,o),(100,0,c)";

/// What the row shows, the corner glyph's anchors and path, the host path, the node, the scale, the
/// `options`, and the fitted path.
type Rule = (&'static str, &'static [(&'static str, f64, f64)], &'static str, &'static str, usize, (f64, f64), i64, &'static str);

/// One corner on one path for each rule of the fitting. The expected paths were printed by
/// glyphsLib's corner filter at commit a8ceb23, run on these same outlines.
const RULES: &[Rule] = &[
    (
        "at an inside corner the corner is mirrored to fit",
        &[],
        ONE,
        ELL,
        3,
        (1.0, 1.0),
        0,
        "c:(100,0,l),(400,0,l),(400,100,l),(250,100,l),(250,50,l),(200,50,l),(200,125,l),(200,500,l),(100,500,l)",
    ),
    (
        "mirrored to fit and turned to a slanted stroke",
        &[],
        ONE,
        SLANTED_ELL,
        3,
        (1.0, 1.0),
        0,
        "c:(100,0,l),(400,0,l),(400,100,l),(251,100,l),(242,43,l),(193,51,l),(204,125,l),(260,500,l),(100,500,l)",
    ),
    (
        "mirrored to fit without turning (option 3)",
        &[],
        ONE,
        ELL,
        3,
        (1.0, 1.0),
        3,
        "c:(100,0,l),(400,0,l),(400,100,l),(200,150,l),(250,150,l),(250,100,l),(200,125,l),(200,500,l),(100,500,l)",
    ),
    (
        "an unaligned corner is not mirrored to fit",
        &[],
        ONE,
        ELL,
        3,
        (1.0, 1.0),
        4,
        "c:(100,0,l),(400,0,l),(400,100,l),(200,150,l),(150,150,l),(150,100,l),(200,75,l),(200,500,l),(100,500,l)",
    ),
    (
        "an unaligned corner's ends turn the other way at an inside corner",
        &[],
        ONE,
        SLANTED_ELL,
        3,
        (1.0, 1.0),
        4,
        "c:(100,0,l),(400,0,l),(400,100,l),(200,150,l),(150,150,l),(150,100,l),(204,75,l),(260,500,l),(100,500,l)",
    ),
    (
        "a path running straight on counts as an inside corner",
        &[],
        ONE,
        "c:(100,0,l),(250,0,l),(400,0,l),(400,500,l),(100,500,l)",
        1,
        (1.0, 1.0),
        0,
        "c:(100,0,l),(250,-50,l),(200,-50,l),(200,0,l),(275,0,l),(400,0,l),(400,500,l),(100,500,l)",
    ),
    (
        "an end along its stroke turns with its handle",
        &[],
        BRACKET,
        SLANTED,
        0,
        (1.0, 1.0),
        0,
        "c:(112,59,l),(106,29,o),(83,-11,o),(67,-22,c),(78,-39,l),(136,0,l),(400,0,l),(500,500,l),(200,500,l)",
    ),
    (
        "the same, mirrored, for the path's end",
        &[],
        BRACKET,
        SLANTED,
        1,
        (-1.0, 1.0),
        1,
        "c:(100,0,l),(364,0,l),(422,-39,l),(433,-22,l),(417,-11,o),(406,29,o),(412,59,c),(500,500,l),(200,500,l)",
    ),
    (
        "a left anchor slides the corner along the outgoing stroke",
        &[("left", 0.0, 100.0)],
        ONE,
        SLANTED,
        0,
        (1.0, 1.0),
        0,
        "c:(110,50,l),(70,50,l),(70,0,l),(145,0,l),(400,0,l),(500,500,l),(200,500,l)",
    ),
    (
        "the left anchor belongs to the path's start, whichever way the corner faces",
        &[("left", 0.0, 100.0)],
        "o:(0,50,l),(50,50,l),(50,0,l),(25,0,l)",
        SLANTED,
        0,
        (1.0, 1.0),
        0,
        "c:(110,50,l),(170,50,l),(170,0,l),(145,0,l),(400,0,l),(500,500,l),(200,500,l)",
    ),
    (
        "a mirrored corner exchanges its anchors with its ends",
        &[("left", 0.0, 100.0)],
        ONE,
        SLANTED,
        1,
        (-1.0, 1.0),
        1,
        "c:(100,0,l),(395,0,l),(470,0,l),(470,50,l),(410,50,l),(500,500,l),(200,500,l)",
    ),
    (
        "a right anchor slides the corner along the incoming stroke",
        &[("right", 60.0, 10.0)],
        ONE,
        SLANTED,
        1,
        (1.0, 1.0),
        1,
        "c:(100,0,l),(372,0,l),(372,-50,l),(422,-50,l),(409,24,l),(500,500,l),(200,500,l)",
    ),
    (
        "a mirrored corner without alignment is not turned",
        &[],
        ONE,
        UPRIGHT,
        1,
        (-1.0, 1.0),
        4,
        "c:(100,0,l),(375,0,l),(450,0,l),(450,50,l),(400,50,l),(400,500,l),(100,500,l)",
    ),
    (
        "a corner mirrored top to bottom points along the stem in the middle alignment",
        &[],
        ONE,
        UPRIGHT,
        3,
        (1.0, -1.0),
        2,
        "c:(50,500,l),(50,450,l),(100,450,l),(100,0,l),(400,0,l),(400,500,l),(125,500,l)",
    ),
    (
        "curves are cut by the distance along them",
        &[],
        ONE,
        BENT,
        4,
        (1.0, 1.0),
        2,
        "c:(100,0,l),(400,0,l),(472,135,o),(479,311,o),(422,454,c),(460,462,l),(449,511,l),(375,500,l),(100,500,l),(40,350,o),(20,150,o),(100,0,c)",
    ),
    (
        "ends that lie behind the node are cut by their distance from it",
        &[],
        "o:(40,0,l),(-10,0,l),(-10,-15,l),(-2,-40,l)",
        "c:(300,0,l),(310,100,o),(310,200,o),(300,300,c),(100,300,l),(100,0,l)",
        0,
        (1.0, 1.0),
        0,
        "c:(260,0,l),(310,0,l),(311,15,l),(303,40,l),(310,127,o),(309,213,o),(300,300,c),(100,300,l),(100,0,l)",
    ),
    (
        "an incoming curve shorter than the corner runs straight to its start",
        &[],
        "o:(0,168,l),(-1,47,l),(21,-2,l),(184,0,l)",
        "c:(913,-31,l),(913,300,l),(159,300,l),(159,72,l),(159,56,o),(153,-36,o),(158,-52,c)",
        6,
        (1.0, 1.0),
        0,
        "c:(156,-5,l),(179,-53,l),(342,-47,l),(913,-31,l),(913,300,l),(159,300,l),(159,72,l),(159,87,o),(159,101,o),(159,116,c)",
    ),
    (
        "an outgoing curve shorter than the corner keeps its handles",
        &[],
        "o:(0,50,l),(-50,50,l),(-50,0,l),(150,0,l)",
        "c:(158,-52,l),(170,-52,o),(200,-40,o),(210,-20,c),(210,300,l),(158,300,l)",
        0,
        (1.0, 1.0),
        0,
        "c:(158,7,l),(89,-36,l),(115,-78,l),(286,27,l),(170,-52,o),(200,-40,o),(210,-20,c),(210,300,l),(158,300,l)",
    ),
    (
        "strokes whose handles lie on their nodes",
        &[],
        ONE,
        "c:(100,0,c),(100,0,o),(400,500,o),(400,500,c),(100,500,l),(100,500,o),(100,0,o)",
        0,
        (1.0, 1.0),
        0,
        "c:(100,97,c),(31,-17,l),(74,-43,l),(113,21,l),(170,117,o),(400,500,o),(400,500,c),(100,500,l),(100,500,o),(100,243,o)",
    ),
    (
        "two strokes without length",
        &[],
        ONE,
        "c:(100,0,l),(100,0,l),(100,0,l),(400,500,l),(100,500,l)",
        1,
        (1.0, 1.0),
        0,
        "c:(100,0,l),(50,0,l),(50,-50,l),(100,-50,l),(100,25,l),(100,0,l),(400,500,l),(100,500,l)",
    ),
    (
        "a corner scaled to no width",
        &[],
        ONE,
        UPRIGHT,
        0,
        (0.0, 1.0),
        0,
        "c:(150,0,l),(150,0,l),(100,0,l),(100,0,l),(400,0,l),(400,500,l),(100,500,l)",
    ),
];

/// The host path of the rule as glyph `I`, with the corner on it.
fn rule_font(&(_, anchors, corner, host, node, scale, options, _): &Rule) -> Font {
    let mut font = Font::new("Rules");
    add_glyph(&mut font, "_corner.t", anchors, &[corner]);
    add_glyph(&mut font, "I", &[], &[host]);
    let hint = CornerHint {
        scale: Vec2::new(scale.0, scale.1),
        alignment: CornerAlignment::from_option(options as f64),
        ..CornerHint::new("_corner.t", 0, node)
    };
    set_hints(&mut font, "I", vec![hint.to_hint()]);
    font
}

#[test]
fn each_rule_of_the_fitting_draws_what_the_pinned_filter_draws() {
    let mut wrong = Vec::new();
    for rule in RULES {
        let (got, want) = (points(&fitted(&rule_font(rule), "I")), points(&[Shape::Path(path(rule.7))]));
        if got != want {
            wrong.push(format!("{}: got {got:?}, want {want:?}", rule.0));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The place of a corner holds its mirroring, its turn and its slide: the nodes lie where it puts them, but for an end
/// that was sheared onto a slanted stroke.
#[test]
fn the_place_of_a_corner_puts_its_nodes_where_they_are_drawn() {
    for (what, off) in [
        ("at an inside corner the corner is mirrored to fit", 0.0),
        ("a mirrored corner without alignment is not turned", 0.0),
        ("a corner mirrored top to bottom points along the stem in the middle alignment", 0.0),
        ("a left anchor slides the corner along the outgoing stroke", 10.0),
    ] {
        let font = rule_font(RULES.iter().find(|r| r.0 == what).unwrap());
        let placed = crate::attach::placed(&font, font.glyph("I").unwrap().layer("m01").unwrap());
        assert_eq!(placed.len(), 1, "{what}");
        assert!((placed[0].off - off).abs() < 1e-6, "{what}: {}", placed[0].off);
    }
}

/// The start of the corner is 50 above its origin and 62.5 along a stem that goes 30 across for 40 up: too far for a
/// side 50 long, not for one of 100.
#[test]
fn how_far_a_corner_reaches_is_measured_along_the_side() {
    for (top, wanted) in [("(430,40,l),(130,40,l)", vec![(0, 1)]), ("(460,80,l),(160,80,l)", vec![])] {
        let mut font = Font::new("Reach");
        add_glyph(&mut font, "_corner.one", &[], &[ONE]);
        add_glyph(&mut font, "I", &[], &[&format!("c:(100,0,l),(400,0,l),{top}")]);
        set_hints(&mut font, "I", vec![CornerHint::new("_corner.one", 0, 0).to_hint()]);
        assert_eq!(overreaching(&font, font.glyph("I").unwrap().layer("m01").unwrap()), wanted, "{top}");
    }
}

/// Two corners on the ends of one curve are fitted in the order of their hints: the second measures
/// the curve the first has cut. Of two corners on one node the first is drawn, and the other is
/// listed as repeated. The expected paths come from the same filter as those of `RULES`.
#[test]
fn corners_are_fitted_in_the_order_of_their_hints() {
    let mut font = Font::new("Order");
    add_glyph(&mut font, "_corner.a", &[], &[ONE]);
    add_glyph(&mut font, "_corner.b", &[], &["o:(0,60,l),(-70,60,l),(-70,0,l),(30,0,l)"]);
    let mut fit_on = |host: &str, corners: [(&str, usize); 2]| {
        add_glyph(&mut font, "I", &[], &[host]);
        set_hints(&mut font, "I", corners.map(|(name, node)| CornerHint::new(name, 0, node).to_hint()).to_vec());
        let fit = fit_corners(&font, font.glyph("I").unwrap().layer("m01").unwrap(), None).unwrap().unwrap();
        assert!(fit.failed.is_empty(), "{:?}", fit.failed);
        (points(&fit.shapes), fit.repeated.iter().map(|f| f.hint).collect::<Vec<_>>())
    };
    let drawn = |text: &str| points(&[Shape::Path(path(text))]);
    let ab = "c:(100,0,l),(344,0,l),(333,-22,l),(378,-45,l),(411,22,l),(471,149,o),(476,307,o),(427,440,c),(470,440,l),(470,500,l),(370,500,l),(100,500,l),(40,350,o),(20,150,o),(100,0,c)";
    let ba = "c:(100,0,l),(344,0,l),(333,-22,l),(378,-45,l),(411,22,l),(471,150,o),(476,308,o),(427,440,c),(470,440,l),(470,500,l),(370,500,l),(100,500,l),(40,350,o),(20,150,o),(100,0,c)";
    assert_eq!(fit_on(BENT, [("_corner.a", 1), ("_corner.b", 4)]), (drawn(ab), vec![]));
    assert_eq!(fit_on(BENT, [("_corner.b", 4), ("_corner.a", 1)]), (drawn(ba), vec![]));
    let first = "c:(100,60,l),(30,60,l),(30,0,l),(130,0,l),(400,0,l),(400,500,l),(100,500,l)";
    assert_eq!(fit_on(UPRIGHT, [("_corner.b", 0), ("_corner.a", 0)]), (drawn(first), vec![1]));
}

/// Decomposing either of two corners on one node leaves the outline as it was drawn, with the first
/// corner alone: the second goes with the first, and goes alone without being drawn.
#[test]
fn decomposing_a_repeated_corner_keeps_the_drawn_outline() {
    let mut font = Font::new("Repeated");
    add_glyph(&mut font, "_corner.a", &[], &["o:(0,60,l),(-70,60,l),(-70,0,l),(30,0,l)"]);
    add_glyph(&mut font, "_corner.b", &[], &[ONE]);
    add_glyph(&mut font, "I", &[], &[UPRIGHT]);
    set_hints(&mut font, "I", ["_corner.a", "_corner.b"].map(|name| CornerHint::new(name, 0, 0).to_hint()).to_vec());
    let drawn = points(&fitted(&font, "I"));
    let layer = font.glyph("I").unwrap().layer("m01").unwrap();
    let first = decompose_corners(&font, layer, &[0]).unwrap();
    assert_eq!((points(&first.shapes), first.info.hints.len()), (drawn.clone(), 0));
    let second = decompose_corners(&font, layer, &[1]).unwrap();
    assert_eq!((&second.shapes, second.info.hints.len()), (&layer.shapes, 1));
    assert_eq!(points(&fitted_layer(&font, &second)), drawn);
}

/// The nodes of a corner on an open path's last node go after it, so the path keeps its first node
/// and the hints on the other nodes keep theirs.
#[test]
fn a_corner_on_the_last_node_of_an_open_path_ends_the_path() {
    use crate::attach::{Attachment, CapHint, attachment};
    let mut font = Font::new("Open");
    add_glyph(&mut font, "_corner.one", &[], &[ONE]);
    add_glyph(&mut font, "I", &[], &["o:(100,0,l),(400,0,l),(400,500,l)"]);
    let cap = Attachment::Cap(CapHint::new("_cap.one", 0, 1)).to_hint();
    set_hints(&mut font, "I", vec![CornerHint::new("_corner.one", 0, 2).to_hint(), cap]);
    let decomposed = decompose_corners(&font, font.glyph("I").unwrap().layer("m01").unwrap(), &[0]).unwrap();
    let got = points(&decomposed.shapes);
    assert_eq!(got[0].len(), 6);
    assert_eq!(got[0][..2], [(100.0, 0.0), (400.0, 0.0)]);
    assert_eq!(attachment(&decomposed.info.hints[0]).unwrap().unwrap().origin(), (0, 1));
}

/// A corner glyph with a coordinate that is not a finite number is refused, also where the node that
/// has it gives way to a point of the curve the corner cuts.
#[test]
fn a_corner_with_coordinates_that_are_not_finite_is_refused() {
    for (node, bad) in (0..4).flat_map(|n| [(n, f64::NAN), (n, f64::INFINITY)]) {
        let mut font = Font::new("NotFinite");
        add_glyph(&mut font, "_corner.one", &[], &[ONE]);
        add_glyph(&mut font, "I", &[], &[BENT]);
        if let Shape::Path(p) = &mut font.glyph_mut("_corner.one").unwrap().layer_mut("m01").unwrap().shapes[0] {
            p.nodes[node].x = bad;
        }
        set_hints(&mut font, "I", vec![CornerHint::new("_corner.one", 0, 4).to_hint()]);
        let error = insert_corners(&font, font.glyph("I").unwrap().layer("m01").unwrap()).unwrap_err();
        assert!(error.message.contains("not a finite number"), "node {node}, {bad}: {error}");
    }
}

/// A `right` anchor stands in for the end node: the corner is not tilted by an end node drawn
/// above the baseline, and the end node stays where it was drawn.
#[test]
fn the_exit_anchor_keeps_the_end_node_where_it_was_drawn() {
    let mut font = Font::new("Cup");
    add_glyph(&mut font, "_corner.cup", &[("right", 25.0, 0.0)], &["o:(0,50,l),(-50,50,l),(-50,0,l),(25,5,l)"]);
    add_glyph(&mut font, "I", &[], &["c:(100,0,l),(400,0,l),(400,500,l),(100,500,l)"]);
    set_hints(&mut font, "I", vec![CornerHint::new("_corner.cup", 0, 0).to_hint()]);
    // In the model's order: the start node first.
    let want = vec![vec![(100.0, 500.0), (100.0, 50.0), (50.0, 50.0), (50.0, 0.0), (125.0, 5.0), (400.0, 0.0), (400.0, 500.0)]];
    assert_eq!(points(&fitted(&font, "I")), want);
}

/// The outline of a glyph has its corners, and so has a composite that uses it; the stored
/// shapes keep the hint.
#[test]
fn outlines_have_their_corners_fitted() {
    let case = CASES.iter().find(|c| c.0 == "aa_simple_angleinstroke").unwrap();
    let mut font = case_font(case);
    let want = path(case.3[0]).to_bez().unwrap();
    assert_eq!(font.outline(case.0, "m01").unwrap(), want);
    font.add_glyph("user", Vec::new(), 600.0).unwrap();
    font.glyph_mut("user").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Component(crate::Component::new(case.0, 0.0, 0.0)));
    assert_eq!(font.outline("user", "m01").unwrap(), want);
    assert_eq!(font.glyph(case.0).unwrap().layer("m01").unwrap().info.hints.len(), 1);
}

/// A font with `_corner.one` and the glyph T: a bar and a stem that crosses it, their tops level
/// when `flush`.
fn crossing_font(flush: bool) -> Font {
    let mut font = Font::new("Extra");
    add_glyph(&mut font, "_corner.one", &[], &["o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)"]);
    let stem = if flush { "c:(200,0,l),(300,0,l),(300,500,l),(200,500,l)" } else { "c:(200,0,l),(300,0,l),(300,600,l),(200,600,l)" };
    add_glyph(&mut font, "T", &[], &["c:(0,400,l),(500,400,l),(500,500,l),(0,500,l)", stem]);
    font
}

/// A corner on the crossing of the bar's bottom edge with the stem's left edge (`left`) or its
/// right edge.
fn crossing_corner(left: bool) -> CornerHint {
    let mut hint = CornerHint::new("_corner.one", 0, 1);
    hint.target = CornerTarget::Intersection { shape: 0, node: 1, other_shape: 1, other_node: if left { 0 } else { 2 } };
    hint
}

/// The paths' points, each path turned to its lowest point.
fn turned(shapes: &[Shape]) -> Vec<Vec<(f64, f64)>> {
    let mut paths = points(shapes);
    for p in &mut paths {
        let at = (0..p.len()).min_by(|&a, &b| p[a].partial_cmp(&p[b]).unwrap()).unwrap_or(0);
        p.rotate_left(at);
    }
    paths
}

/// Corners on two extra nodes of a T, one of them with a corner on a node of the stem, are drawn
/// as the same corners on the nodes of the T with its overlap removed. A corner on a node inside
/// the outline goes; the outline fills what it filled.
#[test]
fn corners_on_extra_nodes_are_fitted_on_the_joined_paths() {
    let t = |flush: bool| {
        if flush {
            // The bar's top is cut at the stem's top nodes.
            "c:(200,400,l),(200,0,l),(300,0,l),(300,400,l),(500,400,l),(500,500,l),(300,500,l),(200,500,l),(0,500,l),(0,400,l)"
        } else {
            "c:(200,400,l),(200,0,l),(300,0,l),(300,400,l),(500,400,l),(500,500,l),(300,500,l),(300,600,l),(200,600,l),(200,500,l),(0,500,l),(0,400,l)"
        }
    };
    for flush in [false, true] {
        let mut font = crossing_font(flush);
        add_glyph(&mut font, "Tjoined", &[], &[t(flush)]);
        set_hints(
            &mut font,
            "T",
            vec![crossing_corner(true).to_hint(), crossing_corner(false).to_hint(), CornerHint::new("_corner.one", 1, 1).to_hint()],
        );
        set_hints(&mut font, "Tjoined", [0, 2, 3].map(|n| CornerHint::new("_corner.one", 0, n).to_hint()).to_vec());
        let got = fitted(&font, "T");
        assert_eq!(turned(&got), turned(&fitted(&font, "Tjoined")), "flush: {flush}");
        let area = |g: &str| glyphcraft_geom::Shape::area(&font.outline(g, "m01").unwrap());
        assert!((area("T") - area("Tjoined")).abs() < 1e-6, "flush: {flush}");
    }
}

/// Segments that do not cross, an open path, and paths that cannot be joined leave the corner out
/// and the paths as they were; so does a crossing whose corner glyph does not exist.
#[test]
fn a_corner_on_no_crossing_is_left_out() {
    let mut apart = crossing_corner(true);
    apart.target = CornerTarget::Intersection { shape: 0, node: 2, other_shape: 1, other_node: 2 };
    let mut gone = crossing_corner(true);
    gone.target = CornerTarget::Intersection { shape: 0, node: 1, other_shape: 9, other_node: 2 };
    let missing = CornerHint { name: "_corner.none".into(), ..crossing_corner(true) };
    for hint in [apart, gone, missing] {
        let mut font = crossing_font(false);
        set_hints(&mut font, "T", vec![hint.to_hint()]);
        let layer = font.glyph("T").unwrap().layer("m01").unwrap();
        assert_eq!(corner_hint(&layer.info.hints[0]).unwrap(), Some(hint));
        assert_eq!(insert_corners(&font, layer).unwrap().unwrap(), layer.shapes);
    }
    let mut font = crossing_font(false);
    set_hints(&mut font, "T", vec![crossing_corner(true).to_hint()]);
    if let Shape::Path(p) = &mut font.glyph_mut("T").unwrap().layer_mut("m01").unwrap().shapes[1] {
        p.closed = false;
    }
    let layer = font.glyph("T").unwrap().layer("m01").unwrap();
    assert_eq!(insert_corners(&font, layer).unwrap().unwrap(), layer.shapes);
}

/// Decomposing a corner on a node moves the extra node of another corner with its segment, so the
/// two together draw what they drew before.
#[test]
fn decomposing_a_corner_keeps_an_extra_node_on_its_segments() {
    let mut font = crossing_font(false);
    set_hints(&mut font, "T", vec![CornerHint::new("_corner.one", 0, 0).to_hint(), crossing_corner(true).to_hint()]);
    let both = fitted(&font, "T");
    let layer = font.glyph("T").unwrap().layer("m01").unwrap();
    let once = decompose_corners(&font, layer, &[0]).unwrap();
    assert_eq!(turned(&insert_corners(&font, &once).unwrap().unwrap()), turned(&both));
    assert!(decompose_corners(&font, layer, &[1]).is_err());
}

/// Hostile corners fail with a message and never panic: a scale of 10^9, a path index past the shapes, a corner glyph whose path has one node.
/// The outline is then drawn without the corners, and composites using the glyph still resolve.
#[test]
fn bad_corners_fail_with_a_message() {
    let mut font = Font::new("Bad");
    add_glyph(&mut font, "_corner.one", &[], &["o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)"]);
    add_glyph(&mut font, "_corner.dot", &[], &["o:(0,50,l)"]);
    add_glyph(&mut font, "I", &[], &["c:(100,0,l),(100,0,l),(400,0,l),(400,500,l),(100,500,l)"]);
    add_glyph(&mut font, "Icomp", &[], &[]);
    font.glyph_mut("Icomp").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Component(crate::Component::new("I", 0.0, 0.0)));
    let plain = font.outline("I", "m01").unwrap();
    let mut huge = CornerHint::new("_corner.one", 0, 2);
    huge.scale = Vec2::new(1e9, 1.0);
    for hint in [huge, CornerHint::new("_corner.one", 7, 0), CornerHint::new("_corner.dot", 0, 3)] {
        set_hints(&mut font, "I", vec![hint.to_hint()]);
        let layer = font.glyph("I").unwrap().layer("m01").unwrap();
        assert!(insert_corners(&font, layer).is_err(), "{hint:?}");
        assert_eq!(font.outline("I", "m01").unwrap(), plain, "{hint:?}");
        assert_eq!(font.outline("Icomp", "m01").unwrap(), plain, "{hint:?}");
    }
    // The path a fitting corner sits on is deleted.
    set_hints(&mut font, "I", vec![CornerHint::new("_corner.one", 0, 3).to_hint()]);
    assert_ne!(font.outline("I", "m01").unwrap(), plain);
    font.glyph_mut("I").unwrap().layer_mut("m01").unwrap().shapes.clear();
    assert!(font.outline("I", "m01").unwrap().elements().is_empty());
    assert!(font.outline("Icomp", "m01").unwrap().elements().is_empty());
    // A corner glyph that does not exist is skipped, as the reference compilers skip it.
    set_hints(&mut font, "I", vec![CornerHint::new("_corner.none", 0, 3).to_hint()]);
    assert!(font.outline("I", "m01").is_ok());
}

/// Many corners whose glyph brings a large second path: each would add a copy of it to the layer.
#[test]
fn corners_that_add_more_than_an_outline_holds_are_refused() {
    let mut font = Font::new("Bomb");
    add_glyph(&mut font, "_corner.one", &[], &["o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)"]);
    add_glyph(&mut font, "I", &[], &["c:(100,0,l),(400,0,l),(400,500,l),(100,500,l)"]);
    let plain = font.outline("I", "m01").unwrap();
    let big = Path::new(true, (0..200_000).map(|i| Node::new(f64::from(i % 1000), f64::from(i / 1000), NodeKind::Line)).collect());
    font.glyph_mut("_corner.one").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(big));
    let hints = |n: usize| (0..n).map(|k| CornerHint::new("_corner.one", 0, k).to_hint()).collect::<Vec<_>>();
    set_hints(&mut font, "I", hints(2));
    assert_eq!(fitted(&font, "I").len(), 3, "two copies fit");
    set_hints(&mut font, "I", hints(4));
    let error = insert_corners(&font, font.glyph("I").unwrap().layer("m01").unwrap()).unwrap_err();
    assert!(error.message.contains("too much work"), "{error}");
    assert_eq!(font.outline("I", "m01").unwrap(), plain);
}

/// The hint keys of both format versions read back to the same corner.
#[test]
fn corner_hints_read_both_format_versions() {
    let mut hint = CornerHint::new("_corner.cut", 0, 7);
    hint.scale = Vec2::new(1.1, 0.9);
    hint.alignment = CornerAlignment::Right;
    assert_eq!(corner_hint(&hint.to_hint()).unwrap(), Some(hint.clone()));
    let v2 =
        glyphcraft_plist::openstep::parse_value("{name = _corner.cut; options = 1; origin = \"{0, 7}\"; scale = \"{1.1, 0.9}\"; type = Corner;}")
            .unwrap();
    assert_eq!(corner_hint(&Hint::new(Family::Glyphs, v2)).unwrap(), Some(hint));
}

/// Decomposing the first of two corners on a path gives the same outline as fitting both, and
/// the second hint follows its node.
#[test]
fn decomposing_one_corner_keeps_the_other_on_its_node() {
    let case = CASES.iter().find(|c| c.0 == "ap_twoofthem").unwrap();
    let font = case_font(case);
    let layer = font.glyph(case.0).unwrap().layer("m01").unwrap();
    let once = decompose_corners(&font, layer, &[0]).unwrap();
    assert_eq!(once.info.hints.len(), 1);
    let Some(CornerHint { target: CornerTarget::Node { node, .. }, .. }) = corner_hint(&once.info.hints[0]).unwrap() else { panic!() };
    assert_eq!(node, 5);
    let both = fitted(&font, case.0);
    assert_eq!(points(&insert_corners(&font, &once).unwrap().unwrap()), points(&both));
    let all = decompose_corners(&font, &once, &[0]).unwrap();
    assert!(all.info.hints.is_empty());
    assert_eq!(points(&all.shapes), points(&both));
}

/// Decomposing a corner keeps the cap, segment and brush hints of its path on the nodes they sat on.
#[test]
fn decomposing_a_corner_keeps_attachments_on_their_nodes() {
    use crate::attach::{Attachment, CapHint, SegmentHint, attachment};
    let mut font = Font::new("Attached");
    add_glyph(&mut font, "_corner.one", &[], &["o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)"]);
    add_glyph(&mut font, "I", &[], &["c:(0,0,l),(400,0,l),(400,500,l),(0,500,l)"]);
    let attached = [
        Attachment::Cap(CapHint::new("_cap.one", 0, 1)),
        Attachment::Segment(SegmentHint::new("_segment.one", 0, 2)),
        Attachment::Brush(SegmentHint::new("_brush.one", 0, 3)),
    ];
    let mut hints = vec![CornerHint::new("_corner.one", 0, 0).to_hint()];
    hints.extend(attached.iter().map(Attachment::to_hint));
    set_hints(&mut font, "I", hints);
    let layer = font.glyph("I").unwrap().layer("m01").unwrap();
    // Where each attachment's node lies: the hints count a closed path's start node last.
    let places = |layer: &Layer| -> Vec<(f64, f64)> {
        let Shape::Path(p) = &layer.shapes[0] else { panic!() };
        let origins = layer.info.hints.iter().filter_map(|h| attachment(h).unwrap()).map(|a| a.origin().1);
        origins.map(|n| &p.nodes[(n + 1) % p.nodes.len()]).map(|n| (n.x, n.y)).collect()
    };
    let decomposed = decompose_corners(&font, layer, &[0]).unwrap();
    assert_ne!(decomposed.shapes, layer.shapes);
    assert_eq!(decomposed.info.hints.len(), 3);
    assert_eq!(places(layer), [(400.0, 0.0), (400.0, 500.0), (0.0, 500.0)]);
    assert_eq!(places(&decomposed), places(layer));
}

/// An intermediate layer at 150 % width: a 125 % scale draws the outline halfway between the
/// master layer and that layer, and a height scale still stretches.
#[test]
fn intermediate_width_layers_are_interpolated() {
    let host = ["c:(100,0,l),(400,0,l),(400,500,l),(100,500,l)"];
    let mut layered = Font::new("Layered");
    add_glyph(&mut layered, "_corner.wide", &[], &["o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)"]);
    let mut wide = Layer::new("m01", 600.0);
    wide.id = "wide".into();
    wide.info = LayerInfoBox::new(LayerInfo { name: Some("Width 150 Height 100".into()), ..Default::default() });
    wide.shapes.push(Shape::Path(path("o:(0,50,l),(-100,50,l),(-100,0,l),(25,0,l)")));
    layered.glyph_mut("_corner.wide").unwrap().layers.push(wide);
    add_glyph(&mut layered, "I", &[], &host);
    let mut plain = Font::new("Plain");
    add_glyph(&mut plain, "_corner.wide", &[], &["o:(0,50,l),(-75,50,l),(-75,0,l),(25,0,l)"]);
    add_glyph(&mut plain, "I", &[], &host);
    for (sy, stretch) in [(1.0, 1.0), (2.0, 2.0)] {
        let mut a = CornerHint::new("_corner.wide", 0, 0);
        a.scale = Vec2::new(1.25, sy);
        set_hints(&mut layered, "I", vec![a.to_hint()]);
        let mut b = CornerHint::new("_corner.wide", 0, 0);
        b.scale = Vec2::new(1.0, stretch);
        set_hints(&mut plain, "I", vec![b.to_hint()]);
        assert_eq!(points(&fitted(&layered, "I")), points(&fitted(&plain, "I")), "height {sy}");
    }
}

/// `shapes` mirrored by the factors of `scale`, each path turned round so it keeps its direction.
fn mirrored(shapes: &[Shape], scale: Vec2) -> Vec<Shape> {
    let mut shapes = shapes.to_vec();
    for s in &mut shapes {
        if let Shape::Path(p) = s {
            p.nodes.iter_mut().for_each(|n| (n.x, n.y) = (n.x * scale.x, n.y * scale.y));
            p.nodes.reverse();
        }
    }
    shapes
}

/// A mirrored corner on the mirrored stem draws the mirror image of the plain corner, on upright
/// and slanted stems, with an entry anchor above or below the origin and an exit anchor below a
/// cupped end node. Left and right alignment change places with the strokes.
#[test]
fn a_mirrored_corner_is_the_mirror_image_with_its_anchors() {
    use CornerAlignment::{Both, Left, Right};
    let mut font = Font::new("Mirror");
    let mut fit_on = |anchors: &[(&str, f64, f64)], end: f64, host: &[(f64, f64)], node: usize, scale: Vec2, alignment: CornerAlignment| {
        add_glyph(&mut font, "_corner.s", anchors, &[&format!("o:(0,53,l),(-47,53,l),(-47,0,l),(23,{end},l)")]);
        let nodes: Vec<String> = host.iter().map(|(x, y)| format!("({x},{y},l)")).collect();
        add_glyph(&mut font, "I", &[], &[&format!("c:{}", nodes.join(","))]);
        let hint = CornerHint { scale, alignment, ..CornerHint::new("_corner.s", 0, node) };
        set_hints(&mut font, "I", vec![hint.to_hint()]);
        fitted(&font, "I")
    };
    for slant in [0.0, 60.0, -90.0] {
        let host = [(100.0, 0.0), (400.0, 0.0), (400.0 + slant, 500.0), (100.0 + slant, 500.0)];
        for entry in [None, Some(90.0), Some(-40.0)] {
            for exit in [false, true] {
                let mut anchors: Vec<(&str, f64, f64)> = entry.iter().map(|&y| ("left", 0.0, y)).collect();
                if exit {
                    anchors.push(("right", 23.0, 0.0));
                }
                let end = if exit { 6.0 } else { 0.0 };
                for (plain, opposite) in [(Left, Right), (Right, Left), (Both, Both)] {
                    let want = fit_on(&anchors, end, &host, 0, Vec2::new(1.0, 1.0), plain);
                    for scale in [Vec2::new(-1.0, 1.0), Vec2::new(1.0, -1.0)] {
                        let turned_host: Vec<(f64, f64)> = host.iter().rev().map(|(x, y)| (x * scale.x, y * scale.y)).collect();
                        let got = fit_on(&anchors, end, &turned_host, 3, scale, opposite);
                        assert_eq!(turned(&got), turned(&mirrored(&want, scale)), "slant {slant}, {anchors:?}, {plain:?}, {scale:?}");
                    }
                }
            }
        }
    }
}

/// The anchors of a mirrored corner at their default places, the entry at the origin and the exit
/// at the end node, change nothing when the corner is turned to the other stroke. With the other
/// alignments an entry at the origin gives the start no direction, which moves the corner.
#[test]
fn a_mirrored_corner_with_anchors_at_their_defaults_is_unchanged() {
    let draw = |anchors: &[(&str, f64, f64)]| {
        let mut font = Font::new("Default");
        add_glyph(&mut font, "_corner.s", anchors, &["o:(0,53,l),(-47,53,l),(-47,0,l),(23,0,l)"]);
        add_glyph(&mut font, "I", &[], &["c:(-400,0,l),(-100,0,l),(-160,500,l),(-460,500,l)"]);
        let hint = CornerHint { scale: Vec2::new(-1.0, 1.0), alignment: CornerAlignment::Right, ..CornerHint::new("_corner.s", 0, 1) };
        set_hints(&mut font, "I", vec![hint.to_hint()]);
        points(&fitted(&font, "I"))
    };
    assert_eq!(draw(&[("left", 0.0, 0.0)]), draw(&[]));
    assert_eq!(draw(&[("right", 23.0, 0.0)]), draw(&[]));
}

/// An intermediate layer of a corner glyph.
fn sized_layer(name: &str, anchors: &[(&str, f64, f64)], outline: &str) -> Layer {
    let mut l = Layer::new("m01", 600.0);
    l.id = name.into();
    l.info = LayerInfoBox::new(LayerInfo { name: Some(name.into()), ..Default::default() });
    l.shapes.push(Shape::Path(path(outline)));
    l.anchors = anchors.iter().map(|&(n, x, y)| Anchor::new(n, x, y)).collect();
    l
}

/// The stem `host` with the corner `outline`, drawn with `anchors` and the intermediate `layers`,
/// on its first node at `scale`.
fn stem_with(host: &str, anchors: &[(&str, f64, f64)], outline: &str, layers: &[Layer], scale: (f64, f64)) -> Vec<Vec<(f64, f64)>> {
    let mut font = Font::new("Sized");
    add_glyph(&mut font, "_corner.sized", anchors, &[outline]);
    font.glyph_mut("_corner.sized").unwrap().layers.extend(layers.iter().cloned());
    add_glyph(&mut font, "I", &[], &[host]);
    let hint = CornerHint { scale: Vec2::new(scale.0, scale.1), ..CornerHint::new("_corner.sized", 0, 0) };
    set_hints(&mut font, "I", vec![hint.to_hint()]);
    points(&fitted(&font, "I"))
}

/// The origin, entry and exit anchors of a corner glyph are interpolated with its nodes: at every
/// width the corner is fitted as one drawn at that size, plain and mirrored. An anchor missing on
/// an intermediate layer is where the master layer has it.
#[test]
fn the_anchors_of_a_corner_are_interpolated_with_its_nodes() {
    let slanted = "c:(100,0,l),(400,0,l),(460,500,l),(160,500,l)";
    let anchors = [("origin", 5.0, 3.0), ("left", 5.0, 83.0), ("right", 30.0, 3.0)];
    let outline = "o:(5,53,l),(-45,53,l),(-45,3,l),(30,7,l)";
    let layers = [
        sized_layer(
            "Width 150 Height 100",
            &[("origin", 7.0, 3.0), ("left", 7.0, 91.0), ("right", 48.0, 3.0)],
            "o:(7,53,l),(-83,53,l),(-83,3,l),(52,7,l)",
        ),
        sized_layer(
            "Width 200 Height 100",
            &[("origin", 5.0, 3.0), ("left", 5.0, 103.0), ("right", 66.0, 3.0)],
            "o:(5,53,l),(-145,53,l),(-145,3,l),(66,11,l)",
        ),
        sized_layer(
            "Width 100 Height 150",
            &[("origin", 5.0, 3.0), ("left", 5.0, 123.0), ("right", 30.0, 3.0)],
            "o:(5,73,l),(-45,73,l),(-45,3,l),(30,13,l)",
        ),
    ];
    // Width, height, then the size as drawn from the origin: the entry's height, the exit, the path.
    let cases = [
        (1.0, 1.0, 80.0, 25.0, "o:(0,50,l),(-50,50,l),(-50,0,l),(25,4,l)"),
        (1.25, 1.0, 84.0, 33.0, "o:(0,50,l),(-70,50,l),(-70,0,l),(35,4,l)"),
        (1.5, 1.0, 88.0, 41.0, "o:(0,50,l),(-90,50,l),(-90,0,l),(45,4,l)"),
        (1.75, 1.0, 94.0, 51.0, "o:(0,50,l),(-120,50,l),(-120,0,l),(53,6,l)"),
        (2.0, 1.0, 100.0, 61.0, "o:(0,50,l),(-150,50,l),(-150,0,l),(61,8,l)"),
        // Beyond the layers, on either side.
        (0.75, 1.0, 76.0, 17.0, "o:(0,50,l),(-30,50,l),(-30,0,l),(15,4,l)"),
        (2.5, 1.0, 112.0, 81.0, "o:(0,50,l),(-210,50,l),(-210,0,l),(77,12,l)"),
        // The differences of both axes together.
        (1.25, 1.25, 104.0, 33.0, "o:(0,60,l),(-70,60,l),(-70,0,l),(35,7,l)"),
    ];
    for (w, h, entry, exit, drawn) in cases {
        let at = [("left", 0.0, entry), ("right", exit, 0.0)];
        for sign in [1.0, -1.0] {
            let got = stem_with(slanted, &anchors, outline, &layers, (sign * w, h));
            assert_eq!(got, stem_with(slanted, &at, drawn, &[], (sign, 1.0)), "{w} by {h}, sign {sign}");
        }
    }
    // Without anchors of its own, the wide layer has the master layer's origin and offsets.
    let bare = [sized_layer("Width 150 Height 100", &[], "o:(5,53,l),(-85,53,l),(-85,3,l),(50,7,l)")];
    let at = [("left", 0.0, 80.0), ("right", 25.0, 0.0)];
    let want = stem_with(slanted, &at, "o:(0,50,l),(-90,50,l),(-90,0,l),(45,4,l)", &[], (1.0, 1.0));
    assert_eq!(stem_with(slanted, &anchors, outline, &bare, (1.5, 1.0)), want);
}

/// A layer that varies width and height is drawn at its size, replaces the sum of the two axes'
/// differences there, and leaves scales on one axis alone.
#[test]
fn layers_that_vary_both_sizes_of_a_corner_override_the_sum() {
    let upright = "c:(100,0,l),(400,0,l),(400,500,l),(100,500,l)";
    let outline = "o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)";
    let corner = |height: f64, width: f64, end: f64| format!("o:(0,{height},l),(-{width},{height},l),(-{width},0,l),({end},0,l)");
    let layer = |name: &str, height, width, end| sized_layer(name, &[], &corner(height, width, end));
    let alone = vec![layer("Width 150 Height 150", 60.0, 60.0, 30.0)];
    let two = vec![alone[0].clone(), layer("Width 200 Height 200", 90.0, 70.0, 44.0)];
    let all = vec![
        layer("Width 150 Height 100", 50.0, 90.0, 45.0),
        layer("Width 100 Height 150", 70.0, 50.0, 25.0),
        layer("Width 150 Height 150", 64.0, 84.0, 41.0),
    ];
    // Layers, width, height, then the height, width and end of the corner drawn at that size.
    let cases = [
        (&alone, 1.5, 1.5, corner(60.0, 60.0, 30.0)),
        (&alone, 1.25, 1.25, corner(55.0, 55.0, 27.5)),
        (&alone, 1.5, 1.25, corner(55.0, 67.5, 33.75)),
        (&alone, 2.0, 2.0, corner(70.0, 70.0, 35.0)),
        // One axis alone, and a size on the other side of 100 %, are stretched.
        (&alone, 1.5, 1.0, corner(50.0, 75.0, 37.5)),
        (&alone, 0.5, 1.5, corner(75.0, 25.0, 12.5)),
        (&two, 1.5, 1.5, corner(60.0, 60.0, 30.0)),
        (&two, 1.75, 1.75, corner(75.0, 65.0, 37.0)),
        (&two, 2.0, 2.0, corner(90.0, 70.0, 44.0)),
        (&all, 1.5, 1.5, corner(64.0, 84.0, 41.0)),
        (&all, 1.25, 1.25, corner(57.0, 67.0, 33.0)),
        (&all, 1.5, 1.0, corner(50.0, 90.0, 45.0)),
        (&all, 1.0, 1.5, corner(70.0, 50.0, 25.0)),
    ];
    for (layers, w, h, drawn) in cases {
        let got = stem_with(upright, &[], outline, layers, (w, h));
        assert_eq!(got, stem_with(upright, &[], &drawn, &[], (1.0, 1.0)), "{} layers, {w} by {h}", layers.len());
    }
}

/// Two corners, one of which cannot be fitted: the other is fitted as if it were alone, on a later
/// node of the same path too, and the bad one is named with its place in the hints.
#[test]
fn one_bad_corner_leaves_the_others_fitted() {
    let mut font = Font::new("Half");
    add_glyph(&mut font, "_corner.one", &[], &["o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)"]);
    add_glyph(&mut font, "_corner.dot", &[], &["o:(0,50,l)"]);
    add_glyph(&mut font, "I", &[], &["c:(100,0,l),(400,0,l),(400,500,l),(100,500,l)"]);
    set_hints(&mut font, "I", vec![CornerHint::new("_corner.one", 0, 2).to_hint()]);
    let alone = fitted(&font, "I");
    for bad in [CornerHint::new("_corner.dot", 0, 0), CornerHint::new("_corner.one", 7, 0)] {
        set_hints(&mut font, "I", vec![bad.to_hint(), CornerHint::new("_corner.one", 0, 2).to_hint()]);
        let layer = font.glyph("I").unwrap().layer("m01").unwrap();
        let FittedCorners { shapes, failed, .. } = fit_corners(&font, layer, None).unwrap().unwrap();
        assert_eq!(shapes, alone, "{bad:?}");
        assert_eq!(failed.iter().map(|f| f.hint).collect::<Vec<_>>(), [0], "{bad:?}");
        assert!(insert_corners(&font, layer).is_err());
    }
}

/// The model's on-curve nodes of the first path, from the node at (100, 100).
fn on_curves_from_origin(shapes: &[Shape]) -> Vec<(f64, f64)> {
    let Some(Shape::Path(p)) = shapes.first() else { panic!("no path") };
    let mut out: Vec<(f64, f64)> = p.nodes.iter().filter(|n| n.on_curve()).map(|n| (n.x, n.y)).collect();
    let start = out.iter().position(|&p| p == (100.0, 100.0)).unwrap();
    out.rotate_left(start);
    out
}

/// A corner on either of two nodes in the same place keeps the other node and reads the stroke
/// between them as running straight up (the reference's outline for this case).
#[test]
fn a_corner_next_to_a_node_in_the_same_place() {
    let cases: [(usize, [(f64, f64); 5]); 2] = [
        (1, [(500.0, 100.0), (440.0, 100.0), (440.0, 30.0), (500.0, 30.0), (500.0, 130.0)]),
        (0, [(440.0, 100.0), (440.0, 30.0), (500.0, 30.0), (500.0, 130.0), (500.0, 100.0)]),
    ];
    for (node, expected) in cases {
        let mut font = Font::new("Twice");
        add_glyph(&mut font, "_corner.test", &[], &["o:(0,60,l),(-70,60,l),(-70,0,l),(30,0,l)"]);
        add_glyph(&mut font, "I", &[], &["c:(500,100,l),(500,100,l),(500,500,l),(100,500,l),(100,100,l)"]);
        set_hints(&mut font, "I", vec![CornerHint::new("_corner.test", 0, node).to_hint()]);
        let points = on_curves_from_origin(&fitted(&font, "I"));
        assert_eq!(points.get(1..6), Some(&expected[..]), "node {node}: {points:?}");
    }
}

#[test]
fn a_corner_on_an_off_curve_node_is_refused() {
    let mut font = Font::new("Off");
    add_glyph(&mut font, "_corner.one", &[], &["o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)"]);
    add_glyph(&mut font, "I", &[], &["c:(450,550,l),(150,550,l),(150,400,o),(150,250,o),(150,120,c),(450,120,l)"]);
    set_hints(&mut font, "I", vec![CornerHint::new("_corner.one", 0, 2).to_hint()]);
    let layer = font.glyph("I").unwrap().layer("m01").unwrap();
    let error = insert_corners(&font, layer).unwrap_err();
    assert!(error.message.contains("off-curve"), "{}", error.message);
}

/// A stray handle on either side of the node does not bend the stroke the corner is fitted on.
#[test]
fn a_corner_reads_past_stray_handles() {
    let outline = |host: &str| {
        let mut font = Font::new("Stray");
        add_glyph(&mut font, "_corner.one", &[], &["o:(0,50,l),(-50,50,l),(-50,0,l),(25,0,l)"]);
        add_glyph(&mut font, "I", &[], &[host]);
        let node = if host.contains(",o)") { 2 } else { 1 };
        set_hints(&mut font, "I", vec![CornerHint::new("_corner.one", 0, node).to_hint()]);
        fitted(&font, "I");
        font.outline("I", "m01").unwrap()
    };
    let clean = outline("c:(100,0,l),(400,0,l),(400,500,l),(100,500,l)");
    // One handle before the corner's node and one after it, far off the strokes.
    let stray = outline("c:(100,0,l),(250,90,o),(400,0,l),(480,250,o),(400,500,l),(100,500,l)");
    assert_eq!(stray, clean);
}
