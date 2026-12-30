use glyphcraft_compile::{Options, compile_ttf};
use glyphcraft_model::{Font, NodeKind, Path, Shape};

use super::*;

fn sample() -> Font {
    let mut f = Font::new("Back Again");
    f.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(60.0, 0.0, 560.0, 700.0)));
    f.glyph_mut("A").unwrap().layers[0].width = 620.0;
    f
}

#[test]
fn a_compiled_font_reads_back() {
    let bytes = compile_ttf(&sample(), &Options::default()).unwrap().bytes;
    assert_eq!(sniff(&bytes), Some("TrueType"));
    let d = decompile(&bytes, None).unwrap();
    let f = d.font;
    assert_eq!(f.source.format, glyphcraft_model::SourceFormat::Binary);
    assert_eq!(f.family_name, "Back Again");
    assert_eq!(f.default_master().unwrap().name, "Regular");
    let a = f.glyph("A").unwrap();
    assert_eq!((a.unicodes.clone(), a.layers[0].width), (vec![0x41], 620.0));
    let Shape::Path(p) = &a.layers[0].shapes[0] else { panic!("a path") };
    assert_eq!(p.nodes.len(), 4);
    assert!(p.nodes.iter().all(|n| n.kind == NodeKind::Line));
    let m = f.default_master().unwrap();
    assert_eq!(f.metric_pos(m, glyphcraft_model::metric::ASCENDER, 0.0), 800.0);
    // The glyph order is recorded for a later export.
    assert!(f.extra.get(Family::Glyphs, "customParameters").is_some());
}

/// A full font (65,535 glyphs) has no room for a second `.notdef`.
#[test]
fn a_font_without_glyph_names_keeps_its_count_of_glyphs() {
    let nameless = Options { post_format: Some(3), ..Default::default() };
    let bytes = compile_ttf(&sample(), &nameless).unwrap().bytes;
    let count = |bytes: &[u8]| FontRef::new(bytes).unwrap().maxp().unwrap().num_glyphs();
    let d = decompile(&bytes, None).unwrap();
    let names: Vec<&str> = d.font.glyphs.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names.first(), Some(&".notdef"));
    assert!(names.iter().skip(1).all(|n| n.starts_with("gid")), "{names:?}");
    assert_eq!(count(&compile_ttf(&d.font, &nameless).unwrap().bytes), count(&bytes));
}

#[test]
fn woff_and_woff2_read_as_the_font_they_wrap() {
    let ttf = compile_ttf(&sample(), &Options::default()).unwrap().bytes;
    let plain = decompile(&ttf, None).unwrap().font;
    let woff = glyphcraft_container::woff::encode(&ttf, &glyphcraft_container::Extras::default()).unwrap();
    let woff2 = glyphcraft_container::woff2::encode(&ttf, &glyphcraft_container::woff2::Options::default()).unwrap();
    assert!(woff2_directory(&woff2).unwrap().tables.iter().any(|t| t.transformed()), "glyf is transformed");
    for wrapped in [woff, woff2] {
        let f = decompile(&wrapped, None).unwrap().font;
        assert_eq!(f.family_name, plain.family_name);
        let (a, b) = (f.glyph("A").unwrap(), plain.glyph("A").unwrap());
        assert_eq!((&a.layers[0].shapes, a.layers[0].width), (&b.layers[0].shapes, b.layers[0].width));
    }
}

#[test]
fn cff_outlines_keep_the_fractions_of_their_charstrings() {
    use glyphcraft_compile::{CffOptions, Flavour, compile};
    for units_per_em in [1000, 2048] {
        let mut f = sample();
        f.units_per_em = units_per_em;
        f.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(60.25, -12.5, 507.5, 744.8))];
        // Tolerance 0: the compiler rounds no coordinate.
        let options = Options { cff: CffOptions { round_tolerance: Some(0.0), ..Default::default() }, ..Options::default() };
        let bytes = compile(&f, &f.default_target().unwrap(), Flavour::Cff, &options).unwrap().bytes;
        let back = decompile(&bytes, None).unwrap().font;
        let Shape::Path(p) = &back.glyph("A").unwrap().layers[0].shapes[0] else { panic!("a path") };
        assert_eq!(p.nodes.len(), 4, "{:?}", p.nodes);
        for corner in [(60.25, -12.5), (507.5, -12.5), (507.5, 744.8), (60.25, 744.8)] {
            // A charstring number has 16 binary places.
            let found = p.nodes.iter().any(|n| (n.x - corner.0).abs() < 1e-4 && (n.y - corner.1).abs() < 1e-4);
            assert!(found, "{units_per_em}: {corner:?} in {:?}", p.nodes);
        }
    }
}

#[test]
fn curves_that_go_on_read_back_smooth_and_corners_do_not() {
    let n = Node::new;
    let mut f = sample();
    // A half disc: the top of the arch goes on smoothly, its two feet are corners.
    let arch = vec![
        n(100.0, 0.0, NodeKind::Line),
        n(100.0, 110.0, NodeKind::OffCurve),
        n(190.0, 201.0, NodeKind::OffCurve),
        n(300.0, 200.0, NodeKind::Curve),
        n(410.0, 200.0, NodeKind::OffCurve),
        n(500.0, 110.0, NodeKind::OffCurve),
        n(500.0, 0.0, NodeKind::Curve),
    ];
    f.glyph_mut("O").unwrap().layers[0].shapes.push(Shape::Path(Path::new(true, arch)));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let back = decompile(&bytes, None).unwrap().font;
    let Shape::Path(path) = &back.glyph("O").unwrap().layers[0].shapes[0] else { panic!("a path") };
    let at = |x: f64, y: f64| path.nodes.iter().find(|node| node.on_curve() && node.x == x && node.y == y).map(|node| node.smooth);
    assert_eq!((at(300.0, 200.0), at(100.0, 0.0), at(500.0, 0.0)), (Some(true), Some(false), Some(false)), "{:?}", path.nodes);
}

#[test]
fn quadratic_contours_stay_quadratic() {
    // A cubic oval compiles to quadratic curves; reading them back must not turn them cubic.
    let mut f = sample();
    let n = Node::new;
    let (cx, cy, r, k) = (300.0, 300.0, 250.0, 0.5523);
    f.glyph_mut("O").unwrap().layers[0].shapes.push(Shape::Path(Path::new(
        true,
        vec![
            n(cx + r, cy, NodeKind::Curve),
            n(cx + r, cy + r * k, NodeKind::OffCurve),
            n(cx + r * k, cy + r, NodeKind::OffCurve),
            n(cx, cy + r, NodeKind::Curve),
            n(cx - r * k, cy + r, NodeKind::OffCurve),
            n(cx - r, cy + r * k, NodeKind::OffCurve),
            n(cx - r, cy, NodeKind::Curve),
            n(cx - r, cy - r * k, NodeKind::OffCurve),
            n(cx - r * k, cy - r, NodeKind::OffCurve),
            n(cx, cy - r, NodeKind::Curve),
            n(cx + r * k, cy - r, NodeKind::OffCurve),
            n(cx + r, cy - r * k, NodeKind::OffCurve),
        ],
    )));
    let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let back = decompile(&bytes, None).unwrap().font;
    let Shape::Path(p) = &back.glyph("O").unwrap().layers[0].shapes[0] else { panic!() };
    // Quadratic: on-curve nodes ending quadratic segments, or (when the converter left every
    // on-curve point implied, as cu2qu does on a symmetric oval) off-curve nodes only.
    assert!(p.nodes.iter().any(|n| n.kind == NodeKind::QCurve) || p.nodes.iter().all(|n| n.kind == NodeKind::OffCurve));
    assert!(!p.nodes.iter().any(|n| n.kind == NodeKind::Curve));
    let area = |b: glyphcraft_geom::BezPath| glyphcraft_geom::Shape::area(&b).abs();
    let before = area(f.outline("O", "m01").unwrap());
    let after = area(back.outline("O", "m01").unwrap());
    assert!((before - after).abs() / before < 0.01, "{before} vs {after}");
}

#[test]
fn collections_need_a_face() {
    let one = compile_ttf(&sample(), &Options::default()).unwrap().bytes;
    // A minimal collection header pointing at the same font twice.
    let mut ttc = b"ttcf\x00\x01\x00\x00\x00\x00\x00\x02".to_vec();
    let base = 12 + 8;
    ttc.extend_from_slice(&(base as u32).to_be_bytes());
    ttc.extend_from_slice(&(base as u32).to_be_bytes());
    // Offsets inside the member font are relative to the collection, so shift them.
    let mut member = one.clone();
    let tables = u16::from_be_bytes([member[4], member[5]]) as usize;
    for i in 0..tables {
        let at = 12 + 16 * i + 8;
        let off = u32::from_be_bytes(member[at..at + 4].try_into().unwrap()) + base as u32;
        member[at..at + 4].copy_from_slice(&off.to_be_bytes());
    }
    ttc.extend_from_slice(&member);
    assert!(matches!(decompile(&ttc, None), Err(DecompileError::ChooseFace { count: 2 })));
    assert!(matches!(decompile(&ttc, Some(5)), Err(DecompileError::NoSuchFace { face: 5 })));
    assert_eq!(decompile(&ttc, Some(1)).unwrap().font.family_name, "Back Again");
}

#[test]
fn damaged_fonts_are_errors_not_panics() {
    let good = compile_ttf(&sample(), &Options::default()).unwrap().bytes;
    for cut in (0..good.len()).step_by(37) {
        let _ = decompile(good.get(..cut).unwrap_or_default(), None);
    }
    for i in (0..good.len()).step_by(11) {
        let mut bad = good.clone();
        bad[i] = bad[i].wrapping_add(97);
        let _ = decompile(&bad, None);
    }
    for junk in [&b""[..], b"wOFF", b"wOFF\0\0\0\0\0\0\0\0\xff\xff", b"wOF2", b"ttcf\0\0\0\0", b"OTTO"] {
        assert!(decompile(junk, None).is_err());
    }
}

#[test]
fn vertical_metrics_read_back_and_export_the_same_vmtx() {
    use glyphcraft_model::plist::{Number, Value};
    let mut f = sample();
    for (n, v) in [("vheaVertAscender", 500), ("vheaVertDescender", -500), ("vheaVertLineGap", 1000)] {
        Arc::make_mut(&mut f.info).params.set(n, Value::Number(Number::int(v)));
    }
    f.glyph_mut("A").unwrap().layers[0].info.vert_width = Some(900.0);
    f.glyph_mut("A").unwrap().layers[0].info.vert_origin = Some(40.0);
    f.glyph_mut("B").unwrap().layers[0].info.vert_width = Some(1200.0);
    let first = compile_ttf(&f, &Options::default()).unwrap().bytes;
    let d = decompile(&first, None).unwrap();
    assert!(!d.warnings.iter().any(|w| w.contains("tables not read") && (w.contains("vhea") || w.contains("vmtx"))), "{:?}", d.warnings);
    let back = d.font;
    let layer = |n: &str| back.glyph(n).unwrap().layers[0].info.clone();
    assert_eq!((layer("A").vert_width, layer("A").vert_origin), (Some(900.0), Some(40.0)));
    assert_eq!((layer("B").vert_width, layer("B").vert_origin), (Some(1200.0), None));
    assert_eq!((layer("C").vert_width, layer("C").vert_origin), (None, None), "defaults stay unset");
    assert_eq!(back.info.params.get("vheaVertAscender").and_then(|v| v.as_num()).map(|n| n.as_f64()), Some(500.0));
    assert_eq!(back.info.params.get("vheaVertLineGap").and_then(|v| v.as_num()).map(|n| n.as_f64()), Some(1000.0));
    let second = compile_ttf(&back, &Options::default()).unwrap().bytes;
    let table = |bytes: &[u8], tag: &[u8; 4]| {
        let font = FontRef::new(bytes).unwrap();
        font.table_data(Tag::new(tag)).map(|d| d.as_bytes().to_vec())
    };
    assert_eq!(table(&first, b"vmtx"), table(&second, b"vmtx"));
    assert_eq!(table(&first, b"vhea"), table(&second, b"vhea"));
}

/// The export gives a `vrt2` target without a vertical width the horizontal advance of the glyph it
/// replaces, so an advance that equals the usual default is stated for such a glyph.
#[test]
fn a_vrt2_target_keeps_an_advance_that_equals_the_default() {
    use glyphcraft_model::plist::{Number, Value};
    let mut f = sample();
    for (n, v) in [("vheaVertAscender", 500), ("vheaVertDescender", -500), ("vheaVertLineGap", 1000)] {
        Arc::make_mut(&mut f.info).params.set(n, Value::Number(Number::int(v)));
    }
    f.add_glyph("A.vert", Vec::new(), 1000.0).unwrap();
    f.glyph_mut("A.vert").unwrap().layers[0].info.vert_width = Some(1000.0);
    Arc::make_mut(&mut f.features).prefixes.push(glyphcraft_model::Snippet {
        name: "Vertical".into(),
        code: "feature vrt2 { sub A by A.vert; } vrt2;".into(),
        ..Default::default()
    });
    let advance = |bytes: &[u8]| {
        let font = FontRef::new(bytes).unwrap();
        let id = (0..font.maxp().unwrap().num_glyphs())
            .map(|g| GlyphId::new(u32::from(g)))
            .find(|g| font.glyph_names().get(*g).is_some_and(|n| n.as_str() == "A.vert"));
        font.vmtx().unwrap().advance(id.unwrap())
    };
    let first = compile_ttf(&f, &Options::default()).unwrap().bytes;
    assert_eq!(advance(&first), Some(1000));
    let back = decompile(&first, None).unwrap().font;
    assert_eq!(back.glyph("A.vert").unwrap().layers[0].info.vert_width, Some(1000.0));
    assert_eq!(back.glyph("A").unwrap().layers[0].info.vert_width, None);
    assert_eq!(advance(&compile_ttf(&back, &Options::default()).unwrap().bytes), Some(1000));
}

#[test]
fn a_font_without_vhea_opens_without_vertical_values() {
    let bytes = compile_ttf(&sample(), &Options::default()).unwrap().bytes;
    let back = decompile(&bytes, None).unwrap().font;
    assert!(back.info.params.get("vheaVertAscender").is_none());
    assert!(back.glyph("A").unwrap().layers[0].info.vert_width.is_none());
}
