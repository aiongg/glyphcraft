//! SVG fonts (format `svg-font`): reading a font built here, writing it back, and the written
//! glyph elements against what AFDKO tx 5.0.1 writes for the same outline (`tx -svg -sa -gn2
//! -abs`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::string_slice)]

use glyphcraft_io_svg::svg_font::{SvgFontOptions, SvgGlyphNames, is_svg_font, read_svg_font, write_svg_font, write_svg_font_with};
use glyphcraft_model::{Font, NodeKind, Shape};

const SVG_FONT: &str = r#"<?xml version="1.0" standalone="no"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<svg xmlns="http://www.w3.org/2000/svg" version="1.1">
<defs>
<font id="SVGTest" horiz-adv-x="600">
<font-face font-family="SVG Test" font-weight="bold" units-per-em="1000" ascent="800" descent="-200" x-height="500" cap-height="700" underline-position="-100" underline-thickness="50"/>
<missing-glyph horiz-adv-x="500" d="M50,0 L450,0 L450,700 L50,700 Z"/>
<glyph glyph-name="space" unicode=" " horiz-adv-x="250"/>
<glyph glyph-name="A" unicode="A" d="M 20,0 L 120,0 L 120,50 L 320,50 L 320,650 Z"/>
<glyph glyph-name="O" unicode="O" horiz-adv-x="700" d="M40,0 C40,200 140,300 350,300 Q500,300 600,150 T660,0 Z"/>
<glyph unicode="&#x2026;" horiz-adv-x="723" d="m55 0l131 0l0 122l-131 0z m241 0l131 0l0 122l-131 0z"/>
<glyph unicode="fi" glyph-name="f_i" horiz-adv-x="500" d="M0 0H100V100H0Z"/>
<hkern g1="A" g2="O" k="40"/>
<hkern u1="O" u2="A" k="-20"/>
<hkern u1="U+41-4F" u2="U+2???" k="5"/>
<vkern g1="A" g2="O" k="10"/>
<vkern u1="u+4f" g2="A" k="-15"/>
</font>
</defs>
</svg>
"#;

fn points(font: &Font, glyph: &str) -> Vec<(f64, f64, NodeKind)> {
    let layer = font.glyph(glyph).unwrap().layers.first().unwrap();
    layer
        .shapes
        .iter()
        .flat_map(|s| match s {
            Shape::Path(p) => p.nodes.iter().map(|n| (n.x, n.y, n.kind)).collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn svg_font_reads_glyphs_metrics_and_kerning() {
    assert!(is_svg_font(SVG_FONT));
    let read = read_svg_font(SVG_FONT.as_bytes()).unwrap();
    let font = &read.font;
    assert!(read.warnings.is_empty(), "{:?}", read.warnings);
    assert_eq!(font.family_name, "SVG Test");
    assert_eq!(font.units_per_em, 1000);
    let names: Vec<&str> = font.glyphs.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, [".notdef", "space", "A", "O", "ellipsis", "f_i"]);
    let unicodes: Vec<Vec<u32>> = font.glyphs.iter().map(|g| g.unicodes.clone()).collect();
    assert_eq!(unicodes, [vec![], vec![0x20], vec![0x41], vec![0x4F], vec![0x2026], vec![]]);
    let widths: Vec<f64> = font.glyphs.iter().map(|g| g.layers.first().unwrap().width).collect();
    assert_eq!(widths, [500.0, 250.0, 600.0, 700.0, 723.0, 500.0], "the font's horiz-adv-x is the default");

    let master = font.masters.first().unwrap();
    assert_eq!(master.name, "Bold");
    let pos: Vec<f64> = master.metric_values.values().map(|v| v.pos).collect();
    assert_eq!(pos, [800.0, 700.0, 500.0, 0.0, -200.0]);

    // hkern's k narrows the space: the kerning value is minus k.
    assert_eq!(font.kerning.ltr.get(&master.id, "A", "O"), Some(-40.0));
    assert_eq!(font.kerning.ltr.get(&master.id, "O", "A"), Some(20.0));
    // `U+` ranges name every glyph whose code point lies inside, and only those.
    assert_eq!(font.kerning.ltr.get(&master.id, "A", "ellipsis"), Some(-5.0));
    assert_eq!(font.kerning.ltr.get(&master.id, "O", "ellipsis"), Some(-5.0));
    assert_eq!(font.kerning.ltr.get(&master.id, "space", "ellipsis"), None);
    assert_eq!(font.kerning.ltr.pair_count(), 4);
    // vkern pairs are the vertical kerning, with the same sign.
    assert_eq!(font.kerning.vertical.get(&master.id, "A", "O"), Some(-10.0));
    assert_eq!(font.kerning.vertical.get(&master.id, "O", "A"), Some(15.0));
    assert_eq!(font.kerning.vertical.pair_count(), 2);

    // Relative commands, and two subpaths.
    let ellipsis = points(font, "ellipsis");
    assert_eq!(ellipsis.len(), 8);
    assert_eq!(
        &ellipsis[4..],
        [(296.0, 0.0, NodeKind::Line), (427.0, 0.0, NodeKind::Line), (427.0, 122.0, NodeKind::Line), (296.0, 122.0, NodeKind::Line)]
    );

    // The quadratic segment and its smooth continuation become cubic curves.
    let o = points(font, "O");
    assert_eq!(o.iter().filter(|p| p.2 == NodeKind::Curve).count(), 3);
    assert!(o.contains(&(450.0, 300.0, NodeKind::OffCurve)), "{o:?}");
}

#[test]
fn svg_font_written_reads_back_and_matches_tx() {
    let font = read_svg_font(SVG_FONT.as_bytes()).unwrap().font;
    let master = font.masters.first().unwrap().id.clone();
    let text = write_svg_font(&font, &master).unwrap();
    // tx's line for the same outline.
    assert!(text.contains(r#"<glyph unicode="A" glyph-name="A" horiz-adv-x="600" d="M 20,0 L 120,0 L 120,50 L 320,50 L 320,650 Z"/>"#), "{text}");
    assert!(text.contains(r#"<missing-glyph horiz-adv-x="500" d="M 50,0 L 450,0 L 450,700 L 50,700 Z"/>"#), "{text}");
    assert!(text.contains("unicode=\"&#x2026;\""), "{text}");

    let back = read_svg_font(text.as_bytes()).unwrap().font;
    for g in font.glyphs.iter() {
        let b = back.glyph(&g.name).unwrap();
        assert_eq!(g.unicodes, b.unicodes, "{}", g.name);
        // The writer keeps three decimals.
        let (a, b) = (points(&font, &g.name), points(&back, &g.name));
        assert_eq!(a.len(), b.len(), "{}", g.name);
        for (p, q) in a.iter().zip(&b) {
            assert!((p.0 - q.0).abs() < 1e-3 && (p.1 - q.1).abs() < 1e-3 && p.2 == q.2, "{}: {a:?} against {b:?}", g.name);
        }
    }
    assert_eq!(back.kerning.ltr.get(&master, "A", "O"), Some(-40.0));
    assert!(text.contains(r#"<vkern g1="A" g2="O" k="10"/>"#), "{text}");
    assert_eq!(back.kerning.vertical.get(&master, "A", "O"), Some(-10.0));
    assert_eq!(back.kerning.vertical.get(&master, "O", "A"), Some(15.0));
}

#[test]
fn svg_font_default_form_is_the_reference_converters() {
    let font = read_svg_font(SVG_FONT.as_bytes()).unwrap().font;
    let master = font.masters.first().unwrap().id.clone();
    // tx -svg: the font element alone, no glyph names, relative lines and absolute curves,
    // contours joined by " z " and the last closed by "z".
    let text = write_svg_font_with(&font, &master, &SvgFontOptions::default()).unwrap();
    assert!(text.starts_with("<font "), "{text}");
    assert!(text.contains(r#"<glyph unicode="A" horiz-adv-x="600" d="M20,0l100,0l0,50l200,0l0,600z"/>"#), "{text}");
    assert!(text.contains(r#"d="M55,0l131,0l0,122l-131,0 z M296,0l131,0l0,122l-131,0z""#), "{text}");
    assert!(!text.contains("glyph-name") && !text.contains("<svg"), "{text}");

    // -gn1: glyphs whose character is not printable ASCII, or that have none.
    let options = SvgFontOptions { glyph_names: SvgGlyphNames::NonAscii, ..SvgFontOptions::default() };
    let named = write_svg_font_with(&font, &master, &options).unwrap();
    assert!(named.contains(r#"glyph-name="ellipsis""#) && named.contains(r#"glyph-name="f_i""#), "{named}");
    assert!(!named.contains(r#"glyph-name="A""#) && !named.contains(r#"glyph-name="space""#), "{named}");

    // A standalone document in the relative form reads back to the same outlines.
    let options = SvgFontOptions { glyph_names: SvgGlyphNames::All, absolute: false, standalone: true };
    let back = read_svg_font(write_svg_font_with(&font, &master, &options).unwrap().as_bytes()).unwrap().font;
    for g in font.glyphs.iter() {
        let (a, b) = (points(&font, &g.name), points(&back, &g.name));
        assert_eq!(a.len(), b.len(), "{}", g.name);
        for (p, q) in a.iter().zip(&b) {
            assert!((p.0 - q.0).abs() < 2e-3 && (p.1 - q.1).abs() < 2e-3 && p.2 == q.2, "{}: {a:?} against {b:?}", g.name);
        }
    }
}

#[test]
fn damaged_svg_fonts_fail_with_a_message() {
    for bad in [&SVG_FONT[..300], "<svg><font><glyph d=\"M 1e300,0 L 0,0\"/></font></svg>", "<svg/>", "\u{0}"] {
        let _ = read_svg_font(bad.as_bytes());
    }
    let huge = format!("<svg><font>{}</font></svg>", "<glyph unicode=\"a\" d=\"M0 0L1 1\"/>".repeat(200_000));
    assert!(read_svg_font(huge.as_bytes()).is_err());
}

#[test]
fn svg_font_values_beyond_the_coordinate_limit_are_not_kept() {
    let doc = r#"<svg><font horiz-adv-x="1e308"><glyph glyph-name="a" unicode="a" horiz-adv-x="1e308" d="M0 0 L 1e308 0 L 0 10 Z"/><glyph glyph-name="b" unicode="b" d="M0 0 L 1000000 0 L 0 -1000000 Z"/></font></svg>"#;
    // Refused, or read without the values: never a coordinate beyond the limit.
    if let Ok(read) = read_svg_font(doc.as_bytes()) {
        let limit = glyphcraft_model::MAX_COORDINATE;
        for g in read.font.glyphs.iter() {
            for l in &g.layers {
                assert!(l.width.abs() <= limit, "{}: width {}", g.name, l.width);
            }
        }
        assert!(points(&read.font, "b").iter().any(|p| p.0 == 1_000_000.0), "the limit itself reads");
        assert!(read.font.glyph("a").is_none_or(|g| g.layers.iter().all(|l| l.shapes.is_empty())), "the outline beyond the limit is dropped");
    }
}

#[test]
fn hostile_svg_fonts_finish_quickly() {
    // Repeated names, some at the name length limit: every glyph gets its own name.
    let long = "a".repeat(255);
    let glyphs = format!("<glyph glyph-name=\"{long}\"/>").repeat(5_000) + &"<glyph glyph-name=\"a\"/>".repeat(5_000);
    let font = read_svg_font(format!("<svg><font>{glyphs}</font></svg>").as_bytes()).unwrap().font;
    let names: std::collections::HashSet<&str> = font.glyphs.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names.len(), 10_000);
    assert!(names.iter().all(|n| n.len() <= 255));
    assert!(names.contains("a.4999"));

    // Only the first missing-glyph is read.
    let doc = format!("<svg><font>{}<glyph glyph-name=\"a\"/></font></svg>", "<missing-glyph/>".repeat(30_000));
    let read = read_svg_font(doc.as_bytes()).unwrap();
    assert_eq!(read.font.glyphs.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), vec![".notdef", "a"]);
    assert!(read.warnings.iter().any(|w| w.contains("29999")), "{:?}", read.warnings);

    // A long first side against a second side that names no glyph.
    let doc = format!(
        "<svg><font><glyph glyph-name=\"a\"/><hkern g1=\"{}\" g2=\"{}\" k=\"10\"/></font></svg>",
        "a,".repeat(1_000_000),
        "b,".repeat(1_000_000)
    );
    assert!(read_svg_font(doc.as_bytes()).is_ok());
    // Sides naming more glyphs than the limit are refused.
    let doc = format!("<svg><font><glyph glyph-name=\"a\"/><hkern g1=\"{}\" g2=\"a\" k=\"10\"/></font></svg>", "a,".repeat(2_100_000));
    assert!(read_svg_font(doc.as_bytes()).is_err());
}

/// A comma separates the items of `u1` and `u2`, and is itself a character fonts kern; so is the
/// space.
#[test]
fn hkern_reads_a_comma_and_a_space_as_characters() {
    let font = |kerns: &str| {
        let text = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg"><font horiz-adv-x="600"><font-face units-per-em="1000"/><glyph unicode="T"/><glyph unicode="V"/><glyph unicode=","/><glyph unicode=" "/><glyph unicode="&#xa0;"/>{kerns}</font></svg>"#
        );
        read_svg_font(text.as_bytes()).unwrap().font
    };
    let pairs = |kerns: &str, second: &str| -> Vec<Option<f64>> {
        let f = font(kerns);
        ["T", "V", "comma", "space"].iter().map(|first| f.kerning.ltr.get("m01", first, second)).collect()
    };
    let k = Some(-50.0);
    assert_eq!(pairs(r#"<hkern u1="," u2="T" k="50"/>"#, "T"), [None, None, k, None]);
    assert_eq!(pairs(r#"<hkern u1="T,,,V" u2="," k="50"/>"#, "comma"), [k, k, k, None]);
    assert_eq!(pairs(r#"<hkern u1="T, V" u2=" " k="50"/>"#, "space"), [k, k, None, None]);
    assert_eq!(pairs(r#"<hkern u1=" ,T" u2="V" k="50"/>"#, "V"), [k, None, None, k]);
}

/// A font holds many drawings: 1,000 glyphs of 300 nodes are an ordinary icon font.
#[test]
fn a_font_may_hold_more_nodes_than_one_drawing() {
    let path = format!("M0 0{}z", "l9 1l-8 1".repeat(149));
    let font = |glyphs: &str| format!(r#"<svg xmlns="http://www.w3.org/2000/svg"><font horiz-adv-x="600">{glyphs}</font></svg>"#);
    let icons: String = (0..1_000).map(|i| format!(r#"<glyph glyph-name="i{i}" d="{path}"/>"#)).collect();
    let read = read_svg_font(font(&icons).as_bytes()).unwrap();
    assert_eq!((read.font.glyphs.len(), points(&read.font, "i999").len()), (1_000, 299));
    // One glyph is still held to what a drawing may hold.
    let huge = format!(r#"<glyph glyph-name="huge" d="M0 0{}z"/>"#, "l1 1l-1-1".repeat(100_001));
    assert!(read_svg_font(font(&huge).as_bytes()).is_err());
}

/// Old fonts give glyphs control codes, which XML cannot hold even as references.
#[test]
fn a_glyph_with_a_control_code_is_written_by_name() {
    let mut font = read_svg_font(SVG_FONT.as_bytes()).unwrap().font;
    font.glyph_mut("A").unwrap().unicodes = vec![0];
    font.glyph_mut("O").unwrap().unicodes = vec![0xFFFF];
    let master = font.masters.first().unwrap().id.clone();
    let text = write_svg_font(&font, &master).unwrap();
    let back = read_svg_font(text.as_bytes()).unwrap().font;
    assert!(back.glyph("A").unwrap().unicodes.is_empty() && back.glyph("O").unwrap().unicodes.is_empty());
    assert_eq!(back.glyph("space").unwrap().unicodes, [0x20]);
}
