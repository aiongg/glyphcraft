use std::sync::Arc;

use super::*;
use glyphcraft_geom::{Affine, BezPath, CubicBez, ParamCurve, ParamCurveNearest, PathEl, Point};
use glyphcraft_model::{Component, Glyph, Layer, Node, NodeKind, Path, PerAxis, ResolvedComponent, ResolvedGlyph, Shape, Transform};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::Glyph as RawGlyph;
use skrifa::raw::types::{GlyphId, GlyphId16};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};

use crate::outline::{Prepared, Settings, to_quadratic};

mod ufo2ft;

const HEAD_EPOCH_OFFSET: i64 = 2_082_844_800;

fn path(closed: bool, nodes: Vec<Node>) -> Shape {
    Shape::Path(Path::new(closed, nodes))
}

fn sample() -> Font {
    let mut f = Font::new("Slice Sans");
    let n = Node::new;
    let mut a = f.glyph_mut("A").unwrap();
    a.layers[0].width = 620.0;
    a.layers[0].shapes.push(Shape::Path(Path::rect(60.0, 0.0, 560.0, 700.0)));
    drop(a);
    let mut o = f.glyph_mut("O").unwrap();
    // A four-curve oval: cubic input must come out as quadratic TrueType curves.
    let k = 0.5523;
    let (cx, cy, rx, ry) = (350.0, 350.0, 300.0, 360.0);
    o.layers[0].width = 700.0;
    o.layers[0].shapes.push(path(
        true,
        vec![
            n(cx + rx, cy, NodeKind::Curve),
            n(cx + rx, cy + ry * k, NodeKind::OffCurve),
            n(cx + rx * k, cy + ry, NodeKind::OffCurve),
            n(cx, cy + ry, NodeKind::Curve),
            n(cx - rx * k, cy + ry, NodeKind::OffCurve),
            n(cx - rx, cy + ry * k, NodeKind::OffCurve),
            n(cx - rx, cy, NodeKind::Curve),
            n(cx - rx, cy - ry * k, NodeKind::OffCurve),
            n(cx - rx * k, cy - ry, NodeKind::OffCurve),
            n(cx, cy - ry, NodeKind::Curve),
            n(cx + rx * k, cy - ry, NodeKind::OffCurve),
            n(cx + rx, cy - ry * k, NodeKind::OffCurve),
        ],
    ));
    drop(o);
    f.glyph_mut("B").unwrap().layers[0].shapes.push(Shape::Component(Component::new("A", 10.0, 0.0)));
    f
}

fn names(font: &FontRef, id: StringId) -> Vec<String> {
    font.localized_strings(id).map(|s| s.to_string()).collect()
}

fn gid_of(out: &Compiled, name: &str) -> GlyphId {
    GlyphId::new(out.glyph_order.iter().position(|n| n == name).unwrap() as u32)
}

/// The glyph as stored in `glyf`.
fn raw<'a>(font: &FontRef<'a>, gid: GlyphId) -> Option<RawGlyph<'a>> {
    let loca = font.loca(None).unwrap();
    loca.get_glyf(gid, &font.glyf().unwrap()).unwrap()
}

/// The contours skrifa draws for a glyph, as point lists (on-curve and off-curve alike).
#[derive(Default)]
struct Points(Vec<Vec<(f32, f32)>>);
impl OutlinePen for Points {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(vec![(x, y)]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.last_mut().unwrap().push((x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.last_mut().unwrap().extend([(cx, cy), (x, y)]);
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
        self.0.last_mut().unwrap().push((x, y));
    }
    fn close(&mut self) {}
}

fn drawn(font: &FontRef, gid: GlyphId) -> Vec<Vec<(f32, f32)>> {
    let glyph = font.outline_glyphs().get(gid).unwrap();
    let mut pen = Points::default();
    glyph.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).unwrap();
    pen.0
}

/// Twice the signed area of a closed point list: positive when counter-clockwise.
fn area(points: &[(f32, f32)]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            f64::from(a.0) * f64::from(b.1) - f64::from(b.0) * f64::from(a.1)
        })
        .sum()
}

fn compile_sample(f: &Font) -> Compiled {
    compile_ttf(f, &Options::default()).unwrap()
}

#[test]
fn the_compiled_font_reads_back() {
    let out = compile_sample(&sample());
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(out.glyph_order.first().map(String::as_str), Some(".notdef"));
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(font.head().unwrap().units_per_em(), 1000);
    assert_eq!(font.head().unwrap().flags().bits(), 0x0003);
    assert_eq!(usize::from(font.maxp().unwrap().num_glyphs()), out.glyph_order.len());
    let gid = font.charmap().map('A').unwrap();
    assert_eq!(out.glyph_order[gid.to_u32() as usize], "A");
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    assert_eq!(metrics.advance_width(gid), Some(620.0));
    assert_eq!(metrics.left_side_bearing(gid), Some(60.0));
    let bounds = metrics.bounds(gid).unwrap();
    assert_eq!((bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max), (60.0, 0.0, 560.0, 700.0));
    // The component is kept as a composite, and its box is the shifted box of `A`.
    let b = font.charmap().map('B').unwrap();
    assert!(matches!(raw(&font, b), Some(RawGlyph::Composite(_))));
    let bb = metrics.bounds(b).unwrap();
    assert_eq!((bb.x_min, bb.x_max), (70.0, 570.0));
    assert_eq!(metrics.left_side_bearing(b), Some(70.0));
    // The oval kept its extremes through the cubic → quadratic conversion.
    let o = metrics.bounds(font.charmap().map('O').unwrap()).unwrap();
    assert_eq!((o.x_min, o.y_min, o.x_max, o.y_max), (50.0, -10.0, 650.0, 710.0));
    assert_eq!(names(&font, StringId::FAMILY_NAME), ["Slice Sans"]);
    assert_eq!(names(&font, StringId::SUBFAMILY_NAME), ["Regular"]);
    let os2 = font.os2().unwrap();
    assert_eq!(os2.s_cap_height(), Some(700));
    assert_eq!(os2.us_break_char(), Some(0x20));
    assert_eq!(os2.ul_unicode_range_1() & 1, 1, "Basic Latin is covered");
    assert_eq!(font.post().unwrap().glyph_name(GlyphId16::new(gid.to_u32() as u16)), Some("A"));
    let maxp = font.maxp().unwrap();
    assert_eq!((maxp.max_component_elements(), maxp.max_component_depth()), (Some(1), Some(1)));
    assert_eq!((maxp.max_composite_points(), maxp.max_composite_contours()), (Some(4), Some(1)));
}

#[test]
fn compiling_is_deterministic_and_the_timestamp_is_an_input() {
    // Names, composites, vertical metrics, localised names: every table the compiler writes.
    let mut font = sample();
    for (n, v) in [("vheaVertAscender", 500), ("vheaVertDescender", -500), ("vheaVertLineGap", 1000)] {
        int_param(&mut font, n, v);
    }
    Arc::make_mut(&mut font.info).properties.set("designers", "Someone", true);
    let a = compile_sample(&font);
    let b = compile_sample(&font.clone());
    assert_eq!(a.bytes, b.bytes);
    assert!(FontRef::new(&a.bytes).unwrap().vmtx().is_ok());
    let later = compile_ttf(&font, &Options { timestamp: 1_800_000_000, ..Default::default() }).unwrap();
    assert_ne!(a.bytes, later.bytes);
    let head = FontRef::new(&later.bytes).unwrap().head().unwrap().created().as_secs();
    assert_eq!(head, 1_800_000_000 + HEAD_EPOCH_OFFSET);
}

#[test]
fn problems_are_errors_with_the_glyph_named() {
    let mut f = sample();
    f.glyph_mut("C").unwrap().unicodes = vec![0x41];
    assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::DuplicateCodepoint { codepoint: 0x41, .. })));

    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0].shapes.push(path(true, vec![Node::new(0.0, 0.0, NodeKind::Curve)]));
    assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::Model(ModelError::BadOutline { .. }))));
}

#[test]
fn a_font_with_nothing_to_export_still_builds_its_notdef() {
    // fontc builds such sources: glyph 0 alone.
    let mut f = sample();
    for i in 0..f.glyphs.len() {
        if let Some(mut g) = f.glyphs.get_mut_at(i) {
            g.export = false;
        }
    }
    let out = compile_sample(&f);
    assert_eq!(out.glyph_order, [".notdef"]);
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(font.maxp().unwrap().num_glyphs(), 1);
}

#[test]
fn far_points_are_errors_before_any_curve_work() {
    let n = Node::new;
    // On-curve points at any distance, including ones that once exhausted memory in the
    // cubic conversion and overflowed the glyph writer.
    for far in [16_384.0, 40_000.0, 1e5, 1e6] {
        let mut f = sample();
        f.glyph_mut("C").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(-far, -far, far, far)));
        assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::Glyph { glyph, .. }) if glyph == "C"), "{far}");
    }
    // A control point out of range while the curve itself stays inside.
    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0]
        .shapes
        .push(path(true, vec![n(-16_000.0, 0.0, NodeKind::Line), n(30_000.0, 0.0, NodeKind::OffCurve), n(-16_000.0, 10.0, NodeKind::QCurve)]));
    assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::Glyph { glyph, .. }) if glyph == "C"));
    // A huge cubic: an error at once, not a long conversion.
    let mut f = sample();
    let big = MAX_TT_COORDINATE * 50.0;
    f.glyph_mut("C").unwrap().layers[0].shapes.push(path(
        true,
        vec![n(0.0, 0.0, NodeKind::Line), n(big, 0.0, NodeKind::OffCurve), n(0.0, big, NodeKind::OffCurve), n(big, big, NodeKind::Curve)],
    ));
    let start = std::time::Instant::now();
    assert!(compile_ttf(&f, &Options::default()).is_err());
    assert!(start.elapsed().as_millis() < 2000);
    // The largest allowed outline compiles.
    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(
        -MAX_TT_COORDINATE,
        -MAX_TT_COORDINATE,
        MAX_TT_COORDINATE,
        MAX_TT_COORDINATE,
    )));
    compile_sample(&f);
    // A component placed beyond it is an error too, not a wrapped offset.
    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0].shapes.push(Shape::Component(Component::new("A", 20_000.0, 0.0)));
    assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::Glyph { glyph, .. }) if glyph == "C"));
}

#[test]
fn odd_values_become_warnings() {
    let mut f = sample();
    f.glyph_mut("A").unwrap().layers[0].width = 70_000.0;
    f.glyph_mut("C").unwrap().layers[0]
        .shapes
        .push(path(false, vec![Node::new(0.0, 0.0, NodeKind::Line), Node::new(100.0, 0.0, NodeKind::Line), Node::new(100.0, 100.0, NodeKind::Line)]));
    let out = compile_sample(&f);
    assert!(out.warnings.iter().any(|w| w.contains("advance width")));
    assert!(out.warnings.iter().any(|w| w.contains("open path")));
    assert!(FontRef::new(&out.bytes).is_ok());
}

#[test]
fn too_many_points_is_an_error_not_a_corrupt_glyph() {
    let mut f = sample();
    let nodes: Vec<Node> = (0..70_000).map(|i| Node::new(f64::from(i % 1000), f64::from(i / 1000), NodeKind::Line)).collect();
    f.glyph_mut("C").unwrap().layers[0].shapes.push(path(true, nodes));
    // Kept overlaps: the union of this zigzag has far fewer points.
    let options = Options { remove_overlap: false, ..Default::default() };
    assert!(matches!(compile_ttf(&f, &options), Err(CompileError::Glyph { message, .. }) if message.contains("points")));
}

#[test]
fn sidebearings_and_boxes_agree_with_the_glyph_header() {
    // A curve whose control point lies left of the curve itself: the glyph header stores the
    // box of all points, and lsb, hhea and head must say the same.
    let n = Node::new;
    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0].shapes.push(path(
        true,
        vec![n(100.0, 0.0, NodeKind::Line), n(-100.0, 350.0, NodeKind::OffCurve), n(100.0, 700.0, NodeKind::QCurve), n(300.0, 350.0, NodeKind::Line)],
    ));
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    let gid = font.charmap().map('C').unwrap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    assert_eq!(metrics.left_side_bearing(gid), Some(-100.0));
    assert_eq!(font.head().unwrap().x_min(), -100);
    assert_eq!(font.hhea().unwrap().min_left_side_bearing().to_i16(), -100);
}

/// The `post` name of each glyph, by source name.
fn post_names(out: &Compiled) -> std::collections::HashMap<String, String> {
    let font = FontRef::new(&out.bytes).unwrap();
    let post = font.post().unwrap();
    out.glyph_order.iter().enumerate().map(|(gid, n)| (n.clone(), post.glyph_name(GlyphId16::new(gid as u16)).unwrap().to_string())).collect()
}

#[test]
fn glyphs_are_written_under_their_production_names() {
    let mut f = sample();
    f.add_glyph("A-cy", vec![0x410], 500.0).unwrap();
    f.add_glyph("A-cy.sc", vec![], 500.0).unwrap();
    f.add_glyph("lam_alef-ar", vec![], 500.0).unwrap();
    f.add_glyph("adieresis", vec![0xE4], 500.0).unwrap();
    f.add_glyph("foo", vec![], 500.0).unwrap();
    f.add_glyph("stored", vec![], 500.0).unwrap();
    f.glyph_mut("stored").unwrap().info.production = Some("myname".into());
    // Made valid and unique as fontc makes them.
    f.add_glyph("with space", vec![0xE001], 500.0).unwrap();
    f.add_glyph("twin", vec![], 500.0).unwrap();
    f.glyph_mut("twin").unwrap().info.production = Some("foo".into());
    let out = compile_sample(&f);
    let names = post_names(&out);
    for (source, written) in [
        ("A", "A"),
        (".notdef", ".notdef"),
        ("A-cy", "uni0410"),
        ("A-cy.sc", "uni0410.sc"),
        ("lam_alef-ar", "uni06440627"),
        ("adieresis", "adieresis"),
        ("foo", "foo"),
        ("stored", "myname"),
        ("with space", "withspace"),
        ("twin", "foo.1"),
    ] {
        assert_eq!(names[source], written, "{source}");
    }
    assert!(out.warnings.iter().any(|w| w.contains("2 glyph names were changed")), "{:?}", out.warnings);
    // The plan names the same.
    let plan = plan::plan(&f, &f.default_target().unwrap(), Flavour::TrueType, &Options::default()).unwrap();
    let planned: std::collections::HashMap<&String, &String> = plan.glyph_order.iter().zip(&plan.final_names).collect();
    assert!(names.iter().all(|(s, w)| planned[s] == w));
}

#[test]
fn source_names_are_kept_when_production_names_are_off() {
    let mut f = sample();
    f.add_glyph("A-cy", vec![0x410], 500.0).unwrap();
    f.add_glyph(&"n".repeat(200), vec![0xE000], 500.0).unwrap();
    f.add_glyph("with space", vec![0xE001], 500.0).unwrap();
    f.add_glyph("ça", vec![0xE002], 500.0).unwrap();
    let mut by_param = f.clone();
    param(&mut by_param, glyphcraft_model::DONT_USE_PRODUCTION_NAMES, glyphcraft_model::plist::Value::Bool(true));
    let mut by_setting = f.clone();
    Arc::make_mut(&mut by_setting.info).settings.disables_nice_names = Some(true);
    for f in [by_param, by_setting] {
        let out = compile_sample(&f);
        assert_eq!(post_names(&out)["A-cy"], "A-cy");
        // A name post cannot hold is replaced, not written raw.
        assert_eq!(out.warnings.iter().filter(|w| w.contains("not a valid glyph name")).count(), 3);
        let font = FontRef::new(&out.bytes).unwrap();
        let post = font.post().unwrap();
        for ch in ['\u{E000}', '\u{E001}', '\u{E002}'] {
            let gid = font.charmap().map(ch).unwrap().to_u32();
            assert_eq!(post.glyph_name(GlyphId16::new(gid as u16)), Some(format!("glyph{gid:05}").as_str()));
        }
        // The glyph after them still has its own name: the table is not shifted.
        assert_eq!(post.glyph_name(GlyphId16::new(font.charmap().map('z').unwrap().to_u32() as u16)), Some("z"));
    }
}

#[test]
fn a_ufo_is_renamed_only_through_its_own_map() {
    let mut f = sample();
    f.source.format = glyphcraft_model::SourceFormat::Ufo;
    f.add_glyph("A-cy", vec![0x410], 500.0).unwrap();
    f.add_glyph("acutecomb", vec![0x301], 300.0).unwrap();
    let out = compile_sample(&f);
    let names = post_names(&out);
    assert_eq!((names["A-cy"].as_str(), names["acutecomb"].as_str()), ("A-cy", "acutecomb"));
    f.glyph_mut("A").unwrap().info.production = Some("Aprod".into());
    // With a map, every name is made valid, as fontc does.
    let names = post_names(&compile_sample(&f));
    assert_eq!((names["A"].as_str(), names["A-cy"].as_str()), ("Aprod", "Acy"));
}

#[test]
fn a_mark_exports_the_same_before_a_ufo_is_saved_and_after_it_is_opened() {
    use glyphcraft_io_ufo::ufo;
    let advance = |f: &Font| {
        let out = compile_sample(f);
        FontRef::new(&out.bytes).unwrap().hmtx().unwrap().advance(gid_of(&out, "acutecomb"))
    };
    let mut plain = sample();
    plain.source.format = glyphcraft_model::SourceFormat::Ufo;
    let mut f = plain.clone();
    f.add_glyph("acutecomb", vec![0x301], 300.0).unwrap();
    let opened = ufo::read(&ufo::write(&f).unwrap()).unwrap();
    assert_eq!(opened.glyph("acutecomb").unwrap().layers[0].width, 300.0, "the drawn width stays");
    assert_eq!((advance(&f), advance(&opened)), (Some(0), Some(0)));
    // A mark that takes the place of one that was read is a new one.
    let mut again = opened;
    glyphcraft_model::rename_glyphs(&mut again, &[("acutecomb".into(), "other".into())]).unwrap();
    again.add_glyph("acutecomb", vec![], 300.0).unwrap();
    assert_eq!(advance(&again), Some(0));
    // The files of this one have no mark whose advance was written as 0: its advances are as drawn.
    let mut plain = ufo::read(&ufo::write(&plain).unwrap()).unwrap();
    plain.add_glyph("acutecomb", vec![0x301], 300.0).unwrap();
    let opened = ufo::read(&ufo::write(&plain).unwrap()).unwrap();
    assert_eq!((advance(&plain), advance(&opened)), (Some(300), Some(300)));
}

#[test]
fn a_mark_the_database_knows_has_no_advance() {
    let mut f = sample();
    f.add_glyph("acutecomb", vec![0x301], 300.0).unwrap();
    // A stored category wins over the database's.
    f.add_glyph("gravecomb", vec![0x300], 300.0).unwrap();
    f.glyph_mut("gravecomb").unwrap().info.category = Some("Letter".into());
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    let hmtx = font.hmtx().unwrap();
    assert_eq!(hmtx.advance(gid_of(&out, "acutecomb")), Some(0));
    assert_eq!(hmtx.advance(gid_of(&out, "gravecomb")), Some(300));
    assert_eq!(hmtx.advance(gid_of(&out, "A")), Some(620));
}

#[test]
fn glyphs_are_exported_in_the_glyph_order_parameter_s_order() {
    let mut f = sample();
    let list = |names: &[&str]| {
        glyphcraft_model::plist::Value::Array(glyphcraft_model::plist::Array {
            items: names.iter().map(|n| glyphcraft_model::plist::Value::String((*n).into())).collect(),
            ..Default::default()
        })
    };
    // A header, a blank line and a missing name are skipped; unnamed glyphs follow in stored order.
    param(&mut f, glyphcraft_model::GLYPH_ORDER_PARAM, list(&["**Caps**", "O", "", "missing", "B"]));
    let out = compile_sample(&f);
    let stored: Vec<&str> = f.glyphs.iter().map(|g| g.name.as_str()).filter(|n| !matches!(*n, "O" | "B" | ".notdef")).collect();
    let mut want = vec![".notdef", "O", "B"];
    want.extend(stored);
    assert_eq!(out.glyph_order, want);
}

#[test]
fn more_glyphs_than_post_can_name_fall_back_to_a_nameless_table() {
    let mut f = Font::new("Many");
    let master = f.masters[0].id.clone();
    for i in 0..(MAX_POST_NAMES as u32 + 100) {
        let mut g = Glyph::new(format!("glyph{i:05}x"));
        g.layers.push(Layer::new(&master, 500.0));
        f.glyphs.push(g);
    }
    let out = compile_sample(&f);
    assert!(out.warnings.iter().any(|w| w.contains("glyph names were left out")));
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(font.post().unwrap().version(), write_fonts::types::Version16Dot16::VERSION_3_0);
    assert_eq!(usize::from(font.maxp().unwrap().num_glyphs()), f.glyphs.len());
}

#[test]
fn style_names_drive_style_linking() {
    let compile = |style: &str| {
        let mut f = sample();
        Arc::make_mut(&mut f.masters)[0].name = style.to_string();
        compile_sample(&f).bytes
    };
    let bytes = compile("Bold Italic");
    let font = FontRef::new(&bytes).unwrap();
    assert_eq!(font.os2().unwrap().fs_selection().bits() & 0x61, 0x21, "ITALIC and BOLD set, REGULAR clear");
    assert_eq!(font.head().unwrap().mac_style().bits(), 0x3);
    assert_eq!(names(&font, StringId::SUBFAMILY_NAME), ["Bold Italic"]);
    assert!(names(&font, StringId::TYPOGRAPHIC_FAMILY_NAME).is_empty());

    // A style outside the four linked ones is its own legacy family.
    let bytes = compile("Light");
    let font = FontRef::new(&bytes).unwrap();
    assert_eq!(font.os2().unwrap().fs_selection().bits() & 0x61, 0x40, "REGULAR only");
    assert_eq!(names(&font, StringId::FAMILY_NAME), ["Slice Sans Light"]);
    assert_eq!(names(&font, StringId::SUBFAMILY_NAME), ["Regular"]);
    assert_eq!(names(&font, StringId::TYPOGRAPHIC_FAMILY_NAME), ["Slice Sans"]);
    assert_eq!(names(&font, StringId::TYPOGRAPHIC_SUBFAMILY_NAME), ["Light"]);
}

#[test]
fn the_break_character_is_the_space_with_or_without_one() {
    // As ufo2ft and fontc write it.
    let mut f = sample();
    f.remove_glyph("space").unwrap();
    let out = compile_sample(&f);
    assert_eq!(FontRef::new(&out.bytes).unwrap().os2().unwrap().us_break_char(), Some(32));
}

// --- Resolve: the target picks the layers and the names -------------------------------------

fn two_masters() -> Font {
    let mut f = sample();
    f.axes = vec![glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    let masters = Arc::make_mut(&mut f.masters);
    masters[0].location = PerAxis::as_read(vec![100.0]);
    let mut bold = masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold".into();
    bold.location = PerAxis::as_read(vec![200.0]);
    masters.push(bold);
    for i in 0..f.glyphs.len() {
        let mut g = f.glyphs.get_mut_at(i).unwrap();
        let mut layer = g.layers[0].clone();
        layer.id = "m02".into();
        layer.master = "m02".into();
        layer.width += 100.0;
        g.layers.push(layer);
    }
    f
}

/// A context in a form the app does not read is kept in the model and written by no export: each export
/// names those that have a value where the masters it writes take their kerning from, and counts
/// those it does not name.
#[test]
fn an_export_says_that_a_context_it_cannot_read_is_left_out() {
    let mut f = two_masters();
    let context = |name: &str, master: &str| glyphcraft_model::KernContext { context: name.into(), values: vec![(master.into(), -20.0)] };
    let kerning = Arc::make_mut(&mut f.kerning);
    kerning.context = vec![context("A' V T", "m01"), context("T' o period", "m02")];
    let lost = |warnings: &[String]| -> Vec<String> { warnings.iter().filter(|w| w.contains("contextual kerning")).cloned().collect() };

    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!(lost(&out.warnings), ["1 contextual kerning pair was left out of the font: `A' V T`"]);
    let var = crate::var::compile_variable(&f, None, &Options::default(), &crate::var::VariableOptions::default()).unwrap();
    assert_eq!(lost(&var.compiled.warnings), ["2 contextual kerning pairs were left out of the font: `A' V T`, `T' o period`"]);

    // A master linked to the first one shows the first one's kerning, not its own.
    let mut linked = f.clone();
    master_param(&mut linked, 1, "Link Metrics With First Master", glyphcraft_model::plist::Value::Bool(true));
    let out = compile(&linked, &Target::Master("m02".into()), Flavour::TrueType, &Options::default()).unwrap();
    assert_eq!(lost(&out.warnings), ["1 contextual kerning pair was left out of the font: `A' V T`"]);

    Arc::make_mut(&mut f.kerning).context = (0..12).map(|i| context(&format!("context {i}"), "m01")).collect();
    let out = compile_ttf(&f, &Options::default()).unwrap();
    let said = lost(&out.warnings);
    assert!(said.len() == 1 && said[0].starts_with("12 contextual kerning pairs") && said[0].ends_with("`context 9` and 2 more"), "{said:?}");
}

fn master_param(f: &mut Font, master: usize, name: &str, v: glyphcraft_model::plist::Value) {
    Arc::make_mut(&mut f.masters)[master].params.0.push(glyphcraft_model::Param::new(name, v));
}

/// Where the master layer it follows carries a range, the `[]` layer beside it has the width and the height, read from the
/// source as from its plain form.
#[test]
fn a_linked_master_takes_the_advances_of_the_normal_drawing() {
    use glyphcraft_model::AxisRule;
    let mut f = two_masters();
    let mut a = f.glyph_mut("A").unwrap();
    let mut normal = a.layers[0].clone();
    normal.id = "normal".into();
    normal.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule::default()]);
    normal.width = 640.0;
    normal.info.vert_width = Some(1000.0);
    a.layers[0].info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(120.0), ..AxisRule::default() }]);
    a.layers[0].info.vert_width = Some(900.0);
    a.layers[1].info.vert_width = Some(950.0);
    a.layers[1].info.vert_origin = Some(30.0);
    a.layers.push(normal);
    drop(a);
    master_param(&mut f, 1, "Link Metrics With First Master", glyphcraft_model::plist::Value::Bool(true));
    let plain = glyphcraft_model::alternates::in_plain_form(&f).unwrap();
    for font in [&f, &plain] {
        let of = |master: &str| glyphcraft_model::link::stated_vertical(font, font.glyph("A").unwrap(), master);
        assert_eq!((of("m01"), of("m02")), ((Some(1000.0), None), (Some(1000.0), Some(30.0))));
        let resolved = drawing::resolve(font, &Target::Master("m02".into())).unwrap();
        let a = resolved.glyphs.iter().find(|g| g.name == "A").unwrap();
        assert_eq!((a.width, a.vert_width, a.vert_origin), (640.0, Some(1000.0), Some(30.0)));
    }
}

#[test]
fn a_linked_master_compiles_the_advances_of_the_master_it_follows() {
    use glyphcraft_model::plist::{Number, Value as PValue};
    let with_link = |name: &str, v: PValue| {
        let mut f = two_masters();
        for (n, v) in [("vheaVertAscender", 500), ("vheaVertDescender", -500), ("vheaVertLineGap", 1000)] {
            int_param(&mut f, n, v);
        }
        let mut a = f.glyph_mut("A").unwrap();
        a.layers[0].info.vert_width = Some(900.0);
        a.layers[0].info.vert_origin = Some(40.0);
        a.layers[1].info.vert_width = Some(950.0);
        // An intermediate layer of the linked master keeps its own width.
        let mut brace = a.layers[1].clone();
        brace.id = "brace".into();
        brace.width = 810.0;
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(150.0)]);
        a.layers.push(brace);
        drop(a);
        // O has no layer in the first master's place to follow: it keeps its own.
        f.glyph_mut("O").unwrap().layers.retain(|l| l.id != "m01");
        master_param(&mut f, 1, name, v);
        f
    };
    for (param, value) in [
        ("Link Metrics With First Master", PValue::Number(Number::int(1))),
        ("Link Metrics With Master", PValue::String("m01".into())),
        ("Link Metrics With Master", PValue::String("Regular".into())),
    ] {
        let f = with_link(param, value.clone());
        let out = compile(&f, &Target::Master("m02".into()), Flavour::TrueType, &Options::default()).unwrap();
        let font = FontRef::new(&out.bytes).unwrap();
        let what = format!("{param} = {value:?}");
        assert_eq!(font.hmtx().unwrap().advance(gid_of(&out, "A")), Some(620), "{what}");
        assert_eq!(font.hmtx().unwrap().advance(gid_of(&out, "B")), Some(f.glyph("B").unwrap().layers[0].width as u16), "{what}");
        assert_eq!(font.hmtx().unwrap().advance(gid_of(&out, "O")), Some(800), "{what}: no layer to follow");
        let vmtx = font.vmtx().unwrap();
        assert_eq!(vmtx.advance(gid_of(&out, "A")), Some(900), "{what}");
        assert_eq!(vmtx.side_bearing(gid_of(&out, "A")), Some(60), "{what}: origin 40 below the ascender");
        let a = f.glyph("A").unwrap();
        let brace = a.layers.iter().find(|l| l.id == "brace").unwrap();
        assert_eq!(glyphcraft_model::link::metrics_layer(&f, a, brace).width, 810.0, "{what}");
        assert_eq!(glyphcraft_model::link::metrics_layer(&f, a, &a.layers[1]).width, 620.0, "{what}");
        // The master it follows compiles as before.
        let first = compile(&f, &Target::Master("m01".into()), Flavour::TrueType, &Options::default()).unwrap();
        assert_eq!(FontRef::new(&first.bytes).unwrap().hmtx().unwrap().advance(gid_of(&first, "A")), Some(620));
    }
    let unlinked = compile(
        &with_link("Link Metrics With Master", PValue::String("Nowhere".into())),
        &Target::Master("m02".into()),
        Flavour::TrueType,
        &Options::default(),
    )
    .unwrap();
    let font = FontRef::new(&unlinked.bytes).unwrap();
    assert_eq!(font.hmtx().unwrap().advance(gid_of(&unlinked, "A")), Some(720), "a name that matches no master links nothing");
    assert_eq!(font.vmtx().unwrap().advance(gid_of(&unlinked, "A")), Some(950));
}

#[test]
fn a_target_compiles_its_own_master_and_an_instance_at_a_master() {
    let f = two_masters();
    let bold = compile(&f, &Target::Master("m02".into()), Flavour::TrueType, &Options::default()).unwrap();
    let font = FontRef::new(&bold.bytes).unwrap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    assert_eq!(metrics.advance_width(font.charmap().map('A').unwrap()), Some(720.0));
    assert_eq!(names(&font, StringId::SUBFAMILY_NAME), ["Bold"]);

    let mut f = two_masters();
    Arc::make_mut(&mut f.instances).push(glyphcraft_model::Instance {
        name: "Heavy".into(),
        location: PerAxis::as_read(vec![200.0]),
        ..Default::default()
    });
    Arc::make_mut(&mut f.instances).push(glyphcraft_model::Instance {
        name: "Semibold".into(),
        location: PerAxis::as_read(vec![150.0]),
        ..Default::default()
    });
    let heavy = compile(&f, &Target::Instance(0), Flavour::TrueType, &Options::default()).unwrap();
    let font = FontRef::new(&heavy.bytes).unwrap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    assert_eq!(metrics.advance_width(font.charmap().map('A').unwrap()), Some(720.0), "the master's layer");
    assert_eq!(names(&font, StringId::TYPOGRAPHIC_SUBFAMILY_NAME), ["Heavy"]);
    // Between masters: interpolated.
    let semibold = compile(&f, &Target::Instance(1), Flavour::TrueType, &Options::default()).unwrap();
    let font = FontRef::new(&semibold.bytes).unwrap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    assert_eq!(metrics.advance_width(font.charmap().map('A').unwrap()), Some(670.0), "halfway between the masters");
    assert_eq!(names(&font, StringId::TYPOGRAPHIC_SUBFAMILY_NAME), ["Semibold"]);
    // At a master with manual weights: the weights decide, not the master's layer.
    let mut manual = f.clone();
    Arc::make_mut(&mut manual.instances).push(glyphcraft_model::Instance {
        name: "Even".into(),
        location: PerAxis::as_read(vec![200.0]),
        manual_interpolation: true,
        interpolation: vec![("m01".into(), 0.5), ("m02".into(), 0.5)],
        ..Default::default()
    });
    let even = compile(&manual, &Target::Instance(2), Flavour::TrueType, &Options::default()).unwrap();
    let font = FontRef::new(&even.bytes).unwrap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    assert_eq!(metrics.advance_width(font.charmap().map('A').unwrap()), Some(670.0), "the manual weights");
    let mut beyond = f.clone();
    Arc::make_mut(&mut beyond.instances).push(glyphcraft_model::Instance {
        name: "Black".into(),
        location: PerAxis::as_read(vec![300.0]),
        ..Default::default()
    });
    let black = compile(&beyond, &Target::Instance(2), Flavour::TrueType, &Options::default()).unwrap();
    let font = FontRef::new(&black.bytes).unwrap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    assert_eq!(metrics.advance_width(font.charmap().map('A').unwrap()), Some(820.0), "extrapolated");
    assert!(black.warnings.iter().any(|w| w.contains("`Black`") && w.contains("extrapolated")), "{:?}", black.warnings);
    assert!(matches!(
        compile(&f, &Target::Instance(9), Flavour::TrueType, &Options::default()),
        Err(CompileError::Model(ModelError::NoSuchInstance(9)))
    ));
    let otf = compile(&f, &Target::Master("m02".into()), Flavour::Cff, &Options::default()).unwrap();
    assert!(FontRef::new(&otf.bytes).unwrap().cff().is_ok(), "either flavour, at any master");
}

/// A component with `reversePaths` is written as contours that run the other way, in both flavours, also through a glyph
/// that does not export; two reversals cancel, and a composite of such a glyph stays a composite.
#[test]
fn a_reversed_component_is_written_as_turned_contours() {
    let mut f = sample();
    let mut put = |glyph: &str, base: &str, reversed: bool, mirrored: bool| {
        let mut c = Component::new(base, 10.0, 0.0);
        c.info.attrs.reverse_paths = reversed;
        if mirrored {
            c.transform = glyphcraft_model::Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 500.0, 0.0]);
        }
        f.glyph_mut(glyph).unwrap().layers[0].shapes = vec![Shape::Component(c)];
    };
    put("B", "A", true, false);
    put("C", "B", true, false);
    put("D", "B", false, false);
    put("E", "A", true, true);
    put("H", "A", true, false);
    put("I", "H", false, false);
    put("J", "H", true, false);
    f.glyph_mut("H").unwrap().export = false;
    let options = Options { remove_overlap: false, ..Options::default() };
    for flavour in [Flavour::TrueType, Flavour::Cff] {
        let out = compile(&f, &Target::Master("m01".into()), flavour, &options).unwrap();
        let font = FontRef::new(&out.bytes).unwrap();
        let ways = |name: &str| drawn(&font, gid_of(&out, name)).iter().map(|c| area(c) > 0.0).collect::<Vec<_>>();
        let plain = ways("A");
        let turned: Vec<bool> = plain.iter().map(|w| !w).collect();
        assert!(!plain.is_empty());
        for (name, expected) in [("B", &turned), ("C", &plain), ("D", &turned), ("E", &turned), ("I", &turned), ("J", &plain)] {
            assert_eq!(&ways(name), expected, "{flavour:?} {name}");
        }
        if flavour == Flavour::TrueType {
            assert!(matches!(raw(&font, gid_of(&out, "B")), Some(RawGlyph::Simple(_))));
            assert!(matches!(raw(&font, gid_of(&out, "D")), Some(RawGlyph::Composite(_))));
        }
    }
}

/// A glyph with a reversed path is written from its drawing: a mirrored component keeps the direction of its contours
/// there too, and `reversePaths` turns them.
#[test]
fn a_mirrored_component_keeps_its_direction_beside_a_reversed_path() {
    for reversed in [false, true] {
        let mut f = sample();
        let mut beside = Path::rect(1000.0, 0.0, 1100.0, 100.0);
        beside.info.attrs.reverse_paths = true;
        let mut c = Component::new("A", 0.0, 0.0);
        c.transform = glyphcraft_model::Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 620.0, 0.0]);
        c.info.attrs.reverse_paths = reversed;
        f.glyph_mut("B").unwrap().layers[0].shapes = vec![Shape::Path(beside), Shape::Component(c)];
        let out = compile_ttf(&f, &Options { remove_overlap: false, ..Options::default() }).unwrap();
        let font = FontRef::new(&out.bytes).unwrap();
        let way = |name: &str| {
            let contours = drawn(&font, gid_of(&out, name));
            area(contours.iter().find(|c| c.iter().all(|p| p.0 < 900.0)).unwrap()) > 0.0
        };
        assert_eq!(way("B") != way("A"), reversed);
    }
}

// --- Preflight -----------------------------------------------------------------------------

fn rg(name: &str, contours: Vec<BezPath>, components: Vec<(&str, Affine)>) -> ResolvedGlyph {
    let mut g = ResolvedGlyph::new(name, 500.0);
    g.contours = contours;
    g.components = components.into_iter().map(|(base, transform)| ResolvedComponent { base: base.into(), transform, reversed: false }).collect();
    g
}

fn square(x: f64, y: f64, size: f64) -> BezPath {
    let mut p = BezPath::new();
    p.move_to((x, y));
    p.line_to((x + size, y));
    p.line_to((x + size, y + size));
    p.line_to((x, y + size));
    p.line_to((x, y));
    p.close_path();
    p
}

#[test]
fn missing_components_are_dropped_with_a_warning() {
    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0].shapes.push(Shape::Component(Component::new("missing", 0.0, 0.0)));
    f.glyph_mut("C").unwrap().layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
    let out = compile_sample(&f);
    assert_eq!(out.warnings.iter().filter(|w| w.contains("`missing`")).count(), 1, "{:?}", out.warnings);
    // Its sibling is still a component: the missing one did not get the glyph decomposed.
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(matches!(raw(&font, font.charmap().map('C').unwrap()), Some(RawGlyph::Composite(c)) if c.components().count() == 1));
}

#[test]
fn glyphs_not_exported_are_inlined_where_used_then_removed() {
    let mut glyphs = vec![
        rg("_part", vec![square(0.0, 0.0, 100.0)], vec![("dot", Affine::translate((5.0, 5.0)))]),
        rg("dot", vec![square(0.0, 0.0, 10.0)], vec![]),
        rg("user", vec![], vec![("_part", Affine::translate((200.0, 0.0))), ("dot", Affine::IDENTITY)]),
        rg("mirror", vec![], vec![("_part", Affine::scale_non_uniform(-1.0, 1.0))]),
    ];
    glyphs[0].export = false;
    let mut warnings = Vec::new();
    let out = preflight::run(glyphs, &mut warnings).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(out.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["dot", "user", "mirror"]);
    let user = &out[1];
    // The hidden glyph's contour moved in; its component and the glyph's own stay components,
    // in their places, with the transforms combined.
    assert_eq!(user.contours.len(), 1);
    assert_eq!(user.contours[0].elements()[0], PathEl::MoveTo(Point::new(200.0, 0.0)));
    assert_eq!(
        user.components.iter().map(|c| (c.base.as_str(), c.transform)).collect::<Vec<_>>(),
        [("dot", Affine::translate((205.0, 5.0))), ("dot", Affine::IDENTITY)]
    );
    // A mirroring transform reverses the inlined contour, so it keeps its direction.
    let mirrored = &out[2].contours[0];
    let pts: Vec<(f32, f32)> = outline::points(mirrored).map(|p| (p.x as f32, p.y as f32)).collect();
    assert!(area(&pts) > 0.0, "still counter-clockwise: {pts:?}");
}

#[test]
fn component_cycles_and_deep_nesting_are_errors() {
    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0].shapes.push(Shape::Component(Component::new("D", 0.0, 0.0)));
    f.glyph_mut("D").unwrap().layers[0].shapes.push(Shape::Component(Component::new("C", 0.0, 0.0)));
    assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::Model(ModelError::ComponentCycle(_)))));

    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0].shapes.push(Shape::Component(Component::new("C", 0.0, 0.0)));
    assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::Model(ModelError::ComponentCycle(_)))));

    // A chain longer than the limit, without a cycle.
    let mut f = sample();
    let depth = glyphcraft_model::MAX_COMPONENT_DEPTH + 5;
    for i in 0..depth {
        f.add_glyph(&format!("chain{i}"), vec![], 500.0).unwrap();
        if i > 0 {
            f.glyph_mut(&format!("chain{i}")).unwrap().layers[0].shapes.push(Shape::Component(Component::new(format!("chain{}", i - 1), 1.0, 0.0)));
        }
    }
    assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::Model(ModelError::ComponentCycle(_)))));
}

#[test]
fn components_that_multiply_are_bounded_work() {
    // Each level uses the one below twice: 2^30 copies of the square at the top.
    let build = |mixed: bool| {
        let mut f = sample();
        f.add_glyph("lvl0", vec![], 500.0).unwrap();
        f.glyph_mut("lvl0").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
        for i in 1..=30 {
            let name = format!("lvl{i}");
            f.add_glyph(&name, vec![], 500.0).unwrap();
            let mut g = f.glyph_mut(&name).unwrap();
            g.layers[0].shapes.push(Shape::Component(Component::new(format!("lvl{}", i - 1), 0.0, 0.0)));
            g.layers[0].shapes.push(Shape::Component(Component::new(format!("lvl{}", i - 1), 1.0, 0.0)));
            if mixed && i == 30 {
                g.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
            }
        }
        f
    };
    for mixed in [false, true] {
        let start = std::time::Instant::now();
        let result = compile_ttf(&build(mixed), &Options::default());
        assert!(matches!(result, Err(CompileError::Model(ModelError::OutlineTooLarge(_)))), "{mixed}: {result:?}");
        assert!(start.elapsed().as_secs() < 10);
    }
}

#[test]
fn a_glyph_with_too_many_components_is_an_error() {
    let mut f = sample();
    let shapes: Vec<Shape> = (0..=MAX_COMPONENTS).map(|i| Shape::Component(Component::new("A", (i % 100) as f64, 0.0))).collect();
    f.glyph_mut("C").unwrap().layers[0].shapes = shapes;
    assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::Glyph { glyph, .. }) if glyph == "C"));
}

#[test]
fn a_code_point_on_two_glyphs_names_both() {
    let glyphs = vec![rg("a", vec![], vec![]), rg("b", vec![], vec![])];
    let mut glyphs = glyphs;
    glyphs[0].unicodes = vec![0x61, 0x62];
    glyphs[1].unicodes = vec![0x62];
    let err = preflight::check_cmap(&glyphs).unwrap_err();
    assert_eq!(err.to_string(), "U+0062 is mapped to both `a` and `b`");
    // The same glyph twice is no conflict.
    glyphs[1].unicodes = vec![];
    glyphs[0].unicodes = vec![0x61, 0x61];
    preflight::check_cmap(&glyphs).unwrap();
}

#[test]
fn more_than_65535_glyphs_with_notdef_is_an_error_before_outline_work() {
    let mut f = Font::new("Full");
    f.remove_glyph(".notdef").unwrap();
    let master = f.masters[0].id.clone();
    while f.glyphs.len() < glyphcraft_model::MAX_COMPILED_GLYPHS {
        let mut g = Glyph::new(format!("g{}", f.glyphs.len()));
        g.layers.push(Layer::new(&master, 500.0));
        f.glyphs.push(g);
    }
    assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::TooManyGlyphs(65_536))));
}

// --- Glyph order -----------------------------------------------------------------------------

#[test]
fn notdef_goes_first_and_is_drawn_when_absent() {
    // Present but not first: moved.
    let mut f = sample();
    let notdef = f.glyphs.remove(".notdef").unwrap();
    f.glyphs.push(Arc::try_unwrap(notdef).unwrap());
    let out = compile_sample(&f);
    assert_eq!(out.glyph_order[0], ".notdef");
    assert_eq!(out.glyph_order[1], "space", "the rest keeps the font's order");

    // Absent: drawn as fontc draws it, from the descender to the ascender.
    let mut f = sample();
    f.remove_glyph(".notdef").unwrap();
    let out = compile_sample(&f);
    assert!(out.warnings.iter().any(|w| w.contains(".notdef")));
    let font = FontRef::new(&out.bytes).unwrap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let notdef = GlyphId::new(0);
    assert_eq!(metrics.advance_width(notdef), Some(500.0));
    let b = metrics.bounds(notdef).unwrap();
    assert_eq!((b.x_min, b.y_min, b.x_max, b.y_max), (50.0, -200.0, 450.0, 800.0));
    let contours = drawn(&font, notdef);
    assert_eq!(contours.iter().map(Vec::len).collect::<Vec<_>>(), [4, 4]);
    assert!(contours[1].contains(&(100.0, -150.0)) && contours[1].contains(&(400.0, 750.0)), "{contours:?}");
    // Written clockwise (outer) and counter-clockwise (inner), like every TrueType contour.
    assert!(area(&contours[0]) < 0.0 && area(&contours[1]) > 0.0);
    assert_ne!(font.charmap().map('A').unwrap().to_u32(), 0, "glyph 0 is .notdef, not a letter");

    // The em sets the box: a 2048-unit font.
    let mut f = sample();
    f.remove_glyph(".notdef").unwrap();
    f.units_per_em = 2048;
    f.set_metric_pos("m01", glyphcraft_model::metric::ASCENDER, 1900.0).unwrap();
    f.set_metric_pos("m01", glyphcraft_model::metric::DESCENDER, -500.0).unwrap();
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    let b = font.glyph_metrics(Size::unscaled(), LocationRef::default()).bounds(GlyphId::new(0)).unwrap();
    assert_eq!((b.x_min, b.y_min, b.x_max, b.y_max), (102.0, -500.0, 922.0, 1900.0));
}

// --- Outline preparation ---------------------------------------------------------------------

fn settings() -> Settings {
    Settings {
        flavour: Flavour::TrueType,
        tolerance: 1.0,
        keep_direction: false,
        curves: outline::CurveMode::Cu2Qu,
        drop_implied: true,
        max_expanded: MAX_EXPANDED_ELEMENTS,
        remove_overlap: false,
        overlapping: crate::overlapping::OverlappingComponents::Leave,
        overlap_time_limit: glyphcraft_pathops::TIME_LIMIT,
        single_precision: false,
    }
}

#[test]
fn decomposition_follows_the_reference_rules() {
    let glyphs = vec![
        rg("base", vec![square(0.0, 0.0, 100.0)], vec![]),
        rg("pure", vec![], vec![("base", Affine::translate((10.0, 0.0)))]),
        rg("scaled", vec![], vec![("base", Affine::scale(1.5))]),
        rg("mixed", vec![square(300.0, 0.0, 10.0)], vec![("base", Affine::IDENTITY)]),
        rg("overflow", vec![], vec![("base", Affine::scale(2.5))]),
        rg("nested", vec![], vec![("pure", Affine::translate((0.0, 50.0)))]),
    ];
    let out = outline::prepare(&glyphs, &settings(), &mut Vec::new()).unwrap();
    let kind = |p: &Prepared| match p {
        Prepared::Empty => "empty",
        Prepared::Simple(_) => "simple",
        Prepared::Composite { .. } => "composite",
        Prepared::Points(_) => "points",
        Prepared::Cubic(_) => "cubic",
    };
    assert_eq!(out.iter().map(kind).collect::<Vec<_>>(), ["simple", "composite", "composite", "simple", "simple", "composite"]);
    let cff = outline::prepare(&glyphs, &Settings { flavour: Flavour::Cff, ..settings() }, &mut Vec::new()).unwrap();
    assert!(cff.iter().all(|p| kind(p) == "simple"), "CFF decomposes every component");
    // A decomposed glyph keeps its own contours first, then its components' breadth first…
    let starts = |glyphs: &[ResolvedGlyph]| -> Vec<f64> {
        let out = outline::prepare(glyphs, &Settings { keep_direction: true, ..settings() }, &mut Vec::new()).unwrap();
        let Some(Prepared::Simple(x)) = out.last() else { panic!("x is decomposed") };
        x.elements().iter().filter_map(|e| if let PathEl::MoveTo(p) = e { Some(p.x) } else { None }).collect()
    };
    let a = rg("a", vec![square(0.0, 0.0, 1.0)], vec![]);
    let c = rg("c", vec![square(20.0, 0.0, 1.0)], vec![]);
    let x = rg("x", vec![square(30.0, 0.0, 1.0)], vec![("b", Affine::IDENTITY), ("c", Affine::IDENTITY)]);
    let b = rg("b", vec![], vec![("a", Affine::translate((100.0, 0.0)))]);
    assert_eq!(starts(&[a.clone(), b, c.clone(), x.clone()]), [30.0, 20.0, 100.0], "own, then c, then b's component a");
    // …and a component that is decomposed itself comes in decomposed (dependencies first).
    let b = rg("b", vec![square(10.0, 0.0, 1.0)], vec![("a", Affine::translate((100.0, 0.0)))]);
    assert_eq!(starts(&[a, b, c, x]), [30.0, 10.0, 100.0, 20.0], "own, then b as decomposed, then c");
}

#[test]
fn composites_are_written_with_their_components_and_flags() {
    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0]
        .shapes
        .push(Shape::Component(Component { transform: Transform::Matrix([1.0, 0.0, 0.0, -1.0, 10.5, -10.5]), ..Component::new("A", 0.0, 0.0) }));
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    let Some(RawGlyph::Composite(c)) = raw(&font, font.charmap().map('C').unwrap()) else { panic!("a composite") };
    let comp = c.components().next().unwrap();
    assert_eq!(comp.glyph.to_u32(), gid_of(&out, "A").to_u32());
    // Offsets rounded half up: 10.5 → 11, −10.5 → −10.
    assert_eq!(comp.anchor, skrifa::raw::tables::glyf::Anchor::Offset { x: 11, y: -10 });
    assert!(comp.flags.contains(skrifa::raw::tables::glyf::CompositeGlyphFlags::ROUND_XY_TO_GRID));
    // The box of the flipped A: y from −700 to 0, moved by the rounded offsets.
    let b = font.glyph_metrics(Size::unscaled(), LocationRef::default()).bounds(font.charmap().map('C').unwrap()).unwrap();
    assert_eq!((b.x_min, b.y_min, b.x_max, b.y_max), (71.0, -710.0, 571.0, -10.0));
}

#[test]
fn contours_are_reversed_for_truetype_unless_kept() {
    // Path::rect is counter-clockwise.
    let out = compile_sample(&sample());
    let font = FontRef::new(&out.bytes).unwrap();
    let a = drawn(&font, font.charmap().map('A').unwrap());
    assert!(area(&a[0]) < 0.0, "clockwise: {a:?}");
    // fontc's start point: the source's start, then the other points backwards.
    assert_eq!(a[0], [(60.0, 0.0), (60.0, 700.0), (560.0, 700.0), (560.0, 0.0)]);
    let kept = compile_ttf(&sample(), &Options { keep_direction: true, ..Default::default() }).unwrap();
    let font = FontRef::new(&kept.bytes).unwrap();
    let a = drawn(&font, font.charmap().map('A').unwrap());
    assert!(area(&a[0]) > 0.0, "counter-clockwise: {a:?}");
}

#[test]
fn coordinates_and_advances_round_half_up() {
    let mut f = sample();
    let mut c = f.glyph_mut("C").unwrap();
    c.layers[0].width = 600.5;
    c.layers[0].shapes.push(Shape::Path(Path::rect(-2.5, 2.5, 100.5, 200.0)));
    drop(c);
    let out = compile_ttf(&f, &Options { keep_direction: true, ..Default::default() }).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let gid = font.charmap().map('C').unwrap();
    assert_eq!(font.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(gid), Some(601.0));
    assert_eq!(drawn(&font, gid)[0], [(-2.0, 3.0), (101.0, 3.0), (101.0, 200.0), (-2.0, 200.0)]);
    assert_eq!((ot_round(-2.5), ot_round(2.5), ot_round(-0.5), ot_round(f64::NAN)), (-2.0, 3.0, 0.0, 0.0));
}

#[test]
fn quadratic_curves_stay_within_the_tolerance() {
    let cubics = [
        CubicBez::new((0.0, 0.0), (0.0, 552.0), (448.0, 1000.0), (1000.0, 1000.0)),
        CubicBez::new((0.0, 0.0), (1000.0, 0.0), (0.0, 1000.0), (1000.0, 1000.0)),
        CubicBez::new((0.0, 0.0), (300.0, 900.0), (700.0, -900.0), (1000.0, 0.0)),
        CubicBez::new((5.0, 5.0), (5.0, 5.0), (5.0, 5.0), (5.0, 5.0)),
    ];
    for tolerance in [1.0, 0.25, 4.0] {
        for cubic in cubics {
            let mut p = BezPath::new();
            p.move_to(cubic.p0);
            p.curve_to(cubic.p1, cubic.p2, cubic.p3);
            let q = to_quadratic(&p, tolerance);
            assert!(q.elements().iter().all(|e| !matches!(e, PathEl::CurveTo(..))));
            // Every point of the quadratic spline is within the tolerance of the cubic.
            let mut last = cubic.p0;
            let mut worst: f64 = 0.0;
            for el in q.elements() {
                if let PathEl::QuadTo(c, e) = *el {
                    let seg = glyphcraft_geom::QuadBez::new(last, c, e);
                    for i in 0..=64 {
                        let p = seg.eval(f64::from(i) / 64.0);
                        worst = worst.max(cubic.nearest(p, 1e-9).distance_sq.sqrt());
                    }
                    last = e;
                }
            }
            assert!(worst <= tolerance + 1e-6, "{cubic:?} at {tolerance}: {worst}");
        }
    }
    // The option is in em: a 2048-unit font gets about 2 units.
    let mut f = sample();
    f.units_per_em = 2048;
    let fine = compile_ttf(&f, &Options { conversion_error: Some(0.0001), ..Default::default() }).unwrap();
    let coarse = compile_ttf(&f, &Options::default()).unwrap();
    let bad = compile_ttf(&f, &Options { conversion_error: Some(f64::NAN), ..Default::default() }).unwrap();
    let points = |out: &Compiled| {
        let font = FontRef::new(&out.bytes).unwrap();
        drawn(&font, font.charmap().map('O').unwrap()).iter().map(Vec::len).sum::<usize>()
    };
    assert!(points(&fine) > points(&coarse));
    assert_eq!(points(&bad), points(&coarse), "a bad option falls back to the default");
}

#[test]
fn hostile_values_are_errors_not_panics() {
    // A transform that is not a number never reaches the compiler's arithmetic.
    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0]
        .shapes
        .push(Shape::Component(Component { transform: Transform::Matrix([f64::NAN, 0.0, 0.0, 1.0, 0.0, 0.0]), ..Component::new("A", 0.0, 0.0) }));
    assert!(compile_ttf(&f, &Options::default()).is_err());
    // An enormous scale is decomposed, and then the points are out of range.
    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0]
        .shapes
        .push(Shape::Component(Component { transform: Transform::Matrix([1e300, 0.0, 0.0, 1e300, 0.0, 0.0]), ..Component::new("A", 0.0, 0.0) }));
    assert!(matches!(compile_ttf(&f, &Options::default()), Err(CompileError::Glyph { glyph, .. }) if glyph == "C"));
    // A degenerate transform (everything on one point) builds.
    let mut f = sample();
    f.glyph_mut("C").unwrap().layers[0]
        .shapes
        .push(Shape::Component(Component { transform: Transform::Matrix([0.0, 0.0, 0.0, 0.0, 5.0, 5.0]), ..Component::new("A", 0.0, 0.0) }));
    compile_sample(&f);
}

#[test]
fn decomposition_over_the_whole_font_is_bounded() {
    // Each glyph alone is small; together they would create more than the limit allows.
    let big: Vec<BezPath> = (0..10).map(|i| square(f64::from(i) * 20.0, 0.0, 10.0)).collect();
    let mut glyphs = vec![rg("big", big, vec![])];
    for i in 0..20 {
        glyphs.push(rg(&format!("user{i}"), vec![square(0.0, 0.0, 1.0)], vec![("big", Affine::IDENTITY)]));
    }
    let tight = Settings { max_expanded: 600, ..settings() };
    assert!(matches!(outline::prepare(&glyphs, &tight, &mut Vec::new()), Err(CompileError::Glyph { message, .. }) if message.contains("decomposed")));
    outline::prepare(&glyphs, &settings(), &mut Vec::new()).unwrap();

    // The same for glyphs that are not exported.
    glyphs[0].export = false;
    let mut hidden = glyphs.clone();
    assert!(preflight::flatten_non_export_components(&mut hidden, 600).is_err());
    preflight::flatten_non_export_components(&mut glyphs, MAX_EXPANDED_ELEMENTS).unwrap();
}

#[test]
fn a_shared_tree_of_empty_composites_is_charged_to_the_font() {
    // Seventeen levels of glyphs without contours, each using the one below twice: every glyph
    // that uses the top visits about 260,000 components, under the per-glyph limit, and
    // nothing is drawn. Two thousand such glyphs are refused once the visits pass the font's
    // limit, instead of walking the tree for each of them.
    let mut glyphs = vec![rg("n0", vec![], vec![])];
    for level in 1..=17 {
        let below = format!("n{}", level - 1);
        glyphs.push(rg(&format!("n{level}"), vec![], vec![(&below, Affine::IDENTITY), (&below, Affine::translate((1.0, 0.0)))]));
    }
    for i in 0..2_000 {
        glyphs.push(rg(&format!("t{i}"), vec![square(0.0, 0.0, 1.0)], vec![("n17", Affine::IDENTITY)]));
    }
    for s in [settings(), Settings { flavour: Flavour::Cff, single_precision: true, ..settings() }] {
        let s = Settings { max_expanded: 1_000_000, ..s };
        let result = outline::prepare(&glyphs, &s, &mut Vec::new());
        assert!(matches!(&result, Err(CompileError::Glyph { message, .. }) if message.contains("decomposed")), "{:?}", result.err());
    }
}

#[test]
fn a_component_past_the_single_precision_range_is_refused() {
    let glyphs = [rg("a", vec![square(0.0, 0.0, 10.0)], vec![]), rg("b", vec![], vec![("a", Affine::scale(1e39))])];
    let s = Settings { flavour: Flavour::Cff, single_precision: true, ..settings() };
    let result = outline::prepare(&glyphs, &s, &mut Vec::new());
    assert!(
        matches!(&result, Err(CompileError::Glyph { glyph, message }) if glyph == "b" && message.contains("single precision")),
        "{:?}",
        result.err()
    );
    // A transform within range that puts points too far out is refused the same way.
    let glyphs = [rg("a", vec![square(0.0, 0.0, 10.0)], vec![]), rg("b", vec![], vec![("a", Affine::translate((2e6, 0.0)))])];
    assert!(outline::prepare(&glyphs, &s, &mut Vec::new()).is_err());
}

// --- Core tables as fontc derives them (M2.2) -----------------------------------------------

fn int_param(f: &mut Font, name: &str, v: i64) {
    Arc::make_mut(&mut f.info)
        .params
        .0
        .push(glyphcraft_model::Param::new(name, glyphcraft_model::plist::Value::Number(glyphcraft_model::plist::Number::int(v))));
}

#[test]
fn metrics_take_the_reference_defaults() {
    let out = compile_sample(&sample());
    let font = FontRef::new(&out.bytes).unwrap();
    let (hhea, os2, post) = (font.hhea().unwrap(), font.os2().unwrap(), font.post().unwrap());
    // Ascender 800, descender -200: typo line gap 1.2 em - 1000 = 200, hhea ascender 1000.
    assert_eq!((hhea.ascender().to_i16(), hhea.descender().to_i16(), hhea.line_gap().to_i16()), (1000, -200, 0));
    assert_eq!((hhea.caret_slope_rise(), hhea.caret_slope_run()), (1000, 0));
    assert_eq!((os2.s_typo_ascender(), os2.s_typo_descender(), os2.s_typo_line_gap()), (800, -200, 200));
    assert_eq!((os2.us_win_ascent(), os2.us_win_descent()), (1000, 200));
    assert_eq!((post.underline_position().to_i16(), post.underline_thickness().to_i16()), (-100, 50));
    assert_eq!(os2.fs_type(), 8, "editable embedding when the source says nothing");
    assert_eq!(os2.fs_selection().bits(), 0x40, "REGULAR only; USE_TYPO_METRICS only when asked for");
    assert_eq!(os2.ach_vend_id(), skrifa::raw::types::Tag::new(b"NONE"));
    assert_eq!(os2.ul_code_page_range_1(), Some(1), "Latin 1 when nothing else applies");
    assert_eq!(font.head().unwrap().flags().bits(), 3);
}

#[test]
fn parameters_override_the_defaults() {
    let mut f = sample();
    int_param(&mut f, "typoLineGap", 0);
    int_param(&mut f, "winDescent", -250);
    int_param(&mut f, "Use Typo Metrics", 1);
    int_param(&mut f, "openTypeHeadLowestRecPPEM", 9);
    Arc::make_mut(&mut f.info).properties.set("vendorID", "    ", false);
    Arc::make_mut(&mut f.info).params.0.push(glyphcraft_model::Param::new(
        "fsType",
        glyphcraft_model::plist::Value::Array(glyphcraft_model::plist::Array { items: vec![], ..Default::default() }),
    ));
    let m = Arc::make_mut(&mut f.masters);
    let angle = f.metrics.iter().find(|d| d.kind == glyphcraft_model::metric::ITALIC_ANGLE).map(|d| d.id).unwrap_or_default();
    if let Some(v) = m[0].metric_values.on_mut(angle) {
        v.pos = 10.0;
    }
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    let os2 = font.os2().unwrap();
    assert_eq!((os2.s_typo_line_gap(), os2.us_win_ascent(), os2.us_win_descent()), (0, 800, 250), "win ascent follows the gap; descent absolute");
    assert_eq!(os2.fs_type(), 0);
    assert_eq!(os2.ach_vend_id(), skrifa::raw::types::Tag::new(b"NONE"), "four spaces are no vendor id (fontc)");
    assert_eq!(font.head().unwrap().lowest_rec_ppem(), 9);
    if f.metrics.iter().any(|d| d.kind == glyphcraft_model::metric::ITALIC_ANGLE) {
        assert_eq!(os2.fs_selection().bits() & 0x81, 0x81, "ITALIC from the angle, USE_TYPO_METRICS");
        assert_eq!(font.post().unwrap().italic_angle().to_f64(), -10.0, "counter-clockwise");
        assert_eq!(font.hhea().unwrap().caret_slope_run(), 176, "1000 × tan 10°");
    }
}

#[test]
fn names_follow_the_reference_fallbacks() {
    let mut f = sample();
    f.version_major = 2;
    f.version_minor = 5;
    Arc::make_mut(&mut f.info).properties.set("designers", "Someone", true);
    Arc::make_mut(&mut f.info)
        .params
        .0
        .push(glyphcraft_model::Param::new("Name Table Entry", glyphcraft_model::plist::Value::String("25; Prefix".into())));
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(names(&font, StringId::VERSION_STRING), ["Version 2.005"]);
    assert_eq!(names(&font, StringId::UNIQUE_ID), ["2.005;NONE;SliceSans-Regular"]);
    assert_eq!(names(&font, StringId::FULL_NAME), ["Slice Sans Regular"]);
    assert_eq!(names(&font, StringId::POSTSCRIPT_NAME), ["SliceSans-Regular"]);
    assert_eq!(names(&font, StringId::DESIGNER), ["Someone"]);
    assert_eq!(names(&font, StringId::new(25)), ["Prefix"]);
    assert_eq!(font.head().unwrap().font_revision().to_f64(), 2.005_004_882_812_5);
}

#[test]
fn a_masters_parameters_replace_the_fonts_as_glyphslib_applies_them() {
    let mut f = sample();
    Arc::make_mut(&mut f.info).properties.set("vendorID", "FONT", false);
    Arc::make_mut(&mut f.info).properties.set("licenses", "Font licence", true);
    let text = |t: &str| glyphcraft_model::plist::Value::String(t.into());
    let m = &mut Arc::make_mut(&mut f.masters)[0];
    m.params.0.push(glyphcraft_model::Param::new("vendorID", text("MAST")));
    m.params.0.push(glyphcraft_model::Param::new("license", text("Master licence")));
    // A selection bit the font sets stays set when the master's parameter is off, and any number
    // but 0 sets it (glyphsLib).
    m.params
        .0
        .push(glyphcraft_model::Param::new("Use Typo Metrics", glyphcraft_model::plist::Value::Number(glyphcraft_model::plist::Number::int(0))));
    int_param(&mut f, "Use Typo Metrics", 2);
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(font.os2().unwrap().ach_vend_id(), skrifa::raw::types::Tag::new(b"MAST"));
    assert_eq!(names(&font, StringId::LICENSE_DESCRIPTION), ["Master licence"]);
    assert!(names(&font, StringId::UNIQUE_ID)[0].contains(";MAST;"));
    assert_eq!(font.os2().unwrap().fs_selection().bits() & 0x80, 0x80);
}

#[test]
fn use_my_metrics_goes_on_the_first_component_with_the_advance() {
    let mut f = sample();
    let mut c = f.glyph_mut("C").unwrap();
    c.layers[0].width = 620.0;
    c.layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 30.0)));
    c.layers[0].shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
    drop(c);
    // The two overlap, and would be joined.
    let out = compile_ttf(&f, &Options { remove_overlap: false, ..Options::default() }).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let flags = |name: &str| -> Vec<bool> {
        let Some(RawGlyph::Composite(c)) = raw(&font, gid_of(&out, name)) else { panic!("{name}") };
        c.components().map(|c| c.flags.contains(skrifa::raw::tables::glyf::CompositeGlyphFlags::USE_MY_METRICS)).collect()
    };
    assert_eq!(flags("C"), [true, false], "a vertical offset is allowed, and only the first gets it");
    assert_eq!(flags("B"), [false], "B is moved sideways");
}

#[test]
fn hmtx_leaves_out_the_trailing_advances_that_repeat() {
    let mut f = sample();
    for name in ["x1", "x2", "x3"] {
        f.add_glyph(name, Vec::new(), 500.0).unwrap();
    }
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    let n = usize::from(font.hhea().unwrap().number_of_h_metrics());
    assert_eq!(n, out.glyph_order.len() - 2, "three equal advances at the end keep one");
}

#[test]
fn vertical_tables_come_with_the_vhea_parameters() {
    let mut f = sample();
    for (n, v) in [("vheaVertAscender", 500), ("vheaVertDescender", -500), ("vheaVertLineGap", 1000)] {
        int_param(&mut f, n, v);
    }
    f.glyph_mut("A").unwrap().layers[0].info.vert_width = Some(900.0);
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    let vhea = font.vhea().unwrap();
    assert_eq!((vhea.ascender().to_i16(), vhea.line_gap().to_i16()), (500, 1000));
    let vmtx = font.vmtx().unwrap();
    assert_eq!(vmtx.advance(gid_of(&out, "A")), Some(900));
    assert_eq!(vmtx.advance(gid_of(&out, "O")), Some(1000), "typo ascender to descender");
    assert_eq!(vmtx.side_bearing(gid_of(&out, "A")), Some(100), "from the typo ascender to the top");
    assert!(FontRef::new(&compile_sample(&sample()).bytes).unwrap().vhea().is_err(), "none without vertical data");
}

/// A font made here that is read in columns: its heights, origin, vertical kerning through a group and `.vert` form reach
/// the exported font without a parameter or feature code of its own.
#[test]
fn a_font_read_in_columns_is_exported_with_its_vertical_data() {
    use skrifa::raw::tables::gsub::{SingleSubst, SubstitutionSubtables};
    let mut f = Font::new("Column Sans");
    for (name, cp, y) in [
        ("uni3042", Some(0x3042), 0.0),
        ("uni3044", Some(0x3044), 0.0),
        ("uni3046", Some(0x3046), 0.0),
        ("uni3001", Some(0x3001), 0.0),
        ("uni3001.vert", None, 500.0),
    ] {
        f.add_glyph(name, cp.into_iter().collect(), 1000.0).unwrap();
        f.glyph_mut(name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(100.0, y, 800.0, 700.0)));
    }
    f.glyph_mut("uni3044").unwrap().layers[0].info.vert_width = Some(900.0);
    f.glyph_mut("uni3046").unwrap().layers[0].info.vert_origin = Some(30.0);
    for name in ["uni3042", "uni3044"] {
        f.glyph_mut(name).unwrap().kern_groups.bottom = Some("a".into());
    }
    let table = glyphcraft_spacing::kerning::Direction::Vertical.table_mut(Arc::make_mut(&mut f.kerning));
    table.set("m01", "@MMK_T_a", "uni3046", -50.0);
    table.set("m01", "uni3046", "uni3001", -80.0);
    table.set("m01", "uni3001", "uni3042", -60.0);
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(font.vhea().is_ok(), "{:?}", out.warnings);
    let vmtx = font.vmtx().unwrap();
    assert_eq!(vmtx.advance(gid_of(&out, "uni3042")), Some(1000));
    assert_eq!(vmtx.advance(gid_of(&out, "uni3044")), Some(900));
    assert_eq!(vmtx.advance(gid_of(&out, "uni3001.vert")), Some(1000), "the em, not the width of the letter it replaces");
    let top = |name: &str| vmtx.side_bearing(gid_of(&out, name)).unwrap();
    assert_eq!(top("uni3042") - top("uni3046"), 30, "the origin of one stands 30 lower");

    let gpos = font.gpos().unwrap();
    assert!(gpos.feature_list().unwrap().feature_records().iter().any(|r| r.feature_tag() == skrifa::raw::types::Tag::new(b"vkrn")));

    let gsub = font.gsub().unwrap();
    let mut forms = Vec::new();
    for record in gsub.feature_list().unwrap().feature_records() {
        let feature = record.feature(gsub.feature_list().unwrap().offset_data()).unwrap();
        for index in feature.lookup_list_indices() {
            let lookup = gsub.lookup_list().unwrap().lookups().get(usize::from(index.get())).unwrap();
            let SubstitutionSubtables::Single(subtables) = lookup.subtables().unwrap() else { continue };
            for sub in subtables.iter() {
                let pairs: Vec<(u16, u16)> = match sub.unwrap() {
                    SingleSubst::Format1(sub) => sub
                        .coverage()
                        .unwrap()
                        .iter()
                        .map(|g| (g.to_u16(), (i32::from(g.to_u16()) + i32::from(sub.delta_glyph_id())) as u16))
                        .collect(),
                    SingleSubst::Format2(sub) => {
                        sub.coverage().unwrap().iter().zip(sub.substitute_glyph_ids()).map(|(g, to)| (g.to_u16(), to.get().to_u16())).collect()
                    }
                };
                forms.extend(pairs.into_iter().map(|(from, to)| {
                    (record.feature_tag().to_string(), out.glyph_order[usize::from(from)].clone(), out.glyph_order[usize::from(to)].clone())
                }));
            }
        }
    }
    for tag in ["vert", "vrt2"] {
        assert!(forms.contains(&(tag.into(), "uni3001".into(), "uni3001.vert".into())), "{forms:?}");
    }
}

/// `fea.table.vmtx`: a glyph a `vrt2` substitution gives, with no vertical advance of its own and
/// none in the `vmtx` block, takes the horizontal advance of the upright glyph it replaces.
#[test]
fn a_vrt2_target_takes_the_horizontal_advance_of_the_glyph_it_replaces() {
    let mut f = sample();
    f.source.format = glyphcraft_model::SourceFormat::Glyphs;
    f.glyph_mut("O").unwrap().layers[0].info.vert_width = Some(900.0);
    for name in ["A.vert", "O.vert", "B.vert", "x1"] {
        f.add_glyph(name, Vec::new(), 1000.0).unwrap();
    }
    f.glyph_mut("O.vert").unwrap().layers[0].info.vert_width = Some(800.0);
    let code = "feature vrt2 { sub A by A.vert; sub O by O.vert; sub B by B.vert; } vrt2;\ntable vmtx { VertAdvanceY B.vert 1100; } vmtx;";
    std::sync::Arc::make_mut(&mut f.features).prefixes.push(glyphcraft_model::Snippet {
        name: "Vertical".into(),
        code: code.into(),
        ..Default::default()
    });
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    let vmtx = font.vmtx().unwrap();
    assert_eq!(vmtx.advance(gid_of(&out, "A.vert")), Some(620), "A's horizontal advance");
    assert_eq!(vmtx.advance(gid_of(&out, "O.vert")), Some(800), "its own vertical width");
    assert_eq!(vmtx.advance(gid_of(&out, "B.vert")), Some(1100), "the vmtx block");
    assert_eq!(vmtx.advance(gid_of(&out, "x1")), Some(1000), "no vrt2 substitution: the typographic ascender to descender");
}

#[test]
fn stated_non_spacing_marks_have_no_advance() {
    let mut f = sample();
    f.add_glyph("acutecomb", vec![0x301], 300.0).unwrap();
    let mut g = f.glyph_mut("acutecomb").unwrap();
    g.info.category = Some("Mark".into());
    g.info.sub_category = Some("Nonspacing".into());
    drop(g);
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(font.hmtx().unwrap().advance(gid_of(&out, "acutecomb")), Some(0));
}

// --- CFF outlines (M2.3b) --------------------------------------------------------------------

use skrifa::raw::ps::cff::dict::{Entry, entries};
use skrifa::raw::types::Fixed;

fn compile_otf(f: &Font) -> Compiled {
    compile(f, &f.default_target().unwrap(), Flavour::Cff, &Options::default()).unwrap()
}

fn param(f: &mut Font, name: &str, v: glyphcraft_model::plist::Value) {
    Arc::make_mut(&mut f.info).params.0.push(glyphcraft_model::Param::new(name, v));
}

fn real(v: f64) -> glyphcraft_model::plist::Value {
    glyphcraft_model::plist::Value::Number(glyphcraft_model::plist::Number::float(v).unwrap())
}

/// The Top DICT and Private DICT entries of a font's `CFF ` table, with the Top DICT's strings
/// looked up.
struct Dicts {
    top: Vec<Entry>,
    private: Vec<Entry>,
    strings: Vec<(String, String)>,
    name: String,
}

fn dicts(bytes: &[u8]) -> Dicts {
    let font = FontRef::new(bytes).unwrap();
    let cff = font.cff().unwrap();
    let top: Vec<Entry> = entries(cff.top_dicts().get(0).unwrap(), None).collect::<Result<_, _>>().unwrap();
    let range = top.iter().find_map(|e| if let Entry::PrivateDictRange(r) = e { Some(r.clone()) } else { None }).unwrap();
    let private = entries(&cff.offset_data().as_bytes()[range], None).collect::<Result<_, _>>().unwrap();
    let text = |sid| String::from_utf8_lossy(cff.string(sid).unwrap()).into_owned();
    let strings = top
        .iter()
        .filter_map(|e| match e {
            Entry::Version(s) => Some(("version", text(*s))),
            Entry::Notice(s) => Some(("Notice", text(*s))),
            Entry::Copyright(s) => Some(("Copyright", text(*s))),
            Entry::FullName(s) => Some(("FullName", text(*s))),
            Entry::FamilyName(s) => Some(("FamilyName", text(*s))),
            Entry::Weight(s) => Some(("Weight", text(*s))),
            _ => None,
        })
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    let name = String::from_utf8_lossy(cff.name(0).unwrap()).into_owned();
    Dicts { top, private, strings, name }
}

fn fixed(v: f64) -> Fixed {
    Fixed::from_f64(v)
}

#[test]
fn a_cff_font_reads_back_with_its_outlines_widths_and_names() {
    let out = compile_otf(&sample());
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(font.cff().is_ok() && font.glyf().is_err() && font.loca(None).is_err(), "CFF outlines, no glyf or loca");
    let maxp = font.maxp().unwrap();
    assert_eq!(maxp.version(), skrifa::raw::types::Version16Dot16::VERSION_0_5);
    assert_eq!(usize::from(maxp.num_glyphs()), out.glyph_order.len());
    assert_eq!(font.post().unwrap().version(), skrifa::raw::types::Version16Dot16::VERSION_3_0);
    assert_eq!(font.head().unwrap().index_to_loc_format(), 0);
    // Glyph names live in the charset.
    let names: Vec<String> = font.glyph_names().iter().map(|(_, n)| n.to_string()).collect();
    assert_eq!(names, out.glyph_order);

    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let a = gid_of(&out, "A");
    assert_eq!(metrics.advance_width(a), Some(620.0));
    assert_eq!(metrics.left_side_bearing(a), Some(60.0));
    // The component is drawn in, moved by its offset.
    let b = gid_of(&out, "B");
    let shifted: Vec<Vec<(f32, f32)>> = drawn(&font, a).into_iter().map(|c| c.into_iter().map(|(x, y)| (x + 10.0, y)).collect()).collect();
    assert_eq!(drawn(&font, b), shifted);
    assert_eq!(metrics.left_side_bearing(b), Some(70.0));
    // Cubic curves stay cubic and keep their drawn direction (counter-clockwise for an outer
    // contour), with the closing line implied.
    let o = gid_of(&out, "O");
    let contours = drawn(&font, o);
    assert_eq!(contours.len(), 1);
    assert_eq!(contours[0].len(), 5, "a move and four curves: {contours:?}");
    assert!(area(&contours[0]) > 0.0);
    assert!(area(&drawn(&font, a)[0]) > 0.0);
    let ob = metrics.bounds(o).unwrap();
    assert_eq!((ob.x_min, ob.y_min, ob.x_max, ob.y_max), (50.0, -10.0, 650.0, 710.0));
    // The font box is the CFF FontBBox, in `head` as well.
    let head = font.head().unwrap();
    let top = dicts(&out.bytes).top;
    let bbox = top.iter().find_map(|e| if let Entry::FontBbox(b) = e { Some(*b) } else { None }).unwrap();
    assert_eq!(bbox.map(|v| v.to_i32() as i16), [head.x_min(), head.y_min(), head.x_max(), head.y_max()]);
    let hhea = font.hhea().unwrap();
    assert_eq!((hhea.min_left_side_bearing().to_i16(), hhea.x_max_extent().to_i16()), (50, 650));
}

#[test]
fn a_zone_stated_twice_is_written_once_and_one_without_height_not_at_all() {
    let z = |pos: f64, size: f64| glyphcraft_model::AlignmentZone { pos, size };
    let mut f = sample();
    f.metrics = Default::default();
    Arc::make_mut(&mut f.masters)[0].zones = vec![z(700.0, 16.0), z(0.0, -16.0), z(0.0, -16.0), z(400.0, 0.0), z(700.0, 12.0)];
    let dicts = dicts(&compile_otf(&f).bytes);
    let zones = dicts.private.iter().find_map(|e| match e {
        Entry::BlueValues(b) => Some(b.values().iter().map(|(a, b)| (a.to_i32(), b.to_i32())).collect::<Vec<_>>()),
        _ => None,
    });
    assert_eq!(zones, Some(vec![(-16, 0), (700, 712), (700, 716)]), "zones of two sizes at one place are two zones");
}

#[test]
fn cff_dicts_hold_the_names_numbers_zones_and_stems() {
    let mut f = sample();
    Arc::make_mut(&mut f.info).properties.set("copyrights", "© 2026 José [Test]", true);
    let d = dicts(&compile_otf(&f).bytes);
    let s = |k: &str| d.strings.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
    assert_eq!(d.name, "SliceSans-Regular", "name ID 6");
    assert_eq!(s("version").as_deref(), Some("1.0"));
    assert_eq!(s("Copyright").as_deref(), Some("Copyright 2026 Jose? Test"), "© spelt out, accents decomposed, brackets dropped");
    assert_eq!(s("Notice").as_deref(), Some(""), "written empty when missing");
    assert_eq!(s("FullName").as_deref(), Some("Slice Sans Regular"));
    assert_eq!(s("FamilyName").as_deref(), Some("Slice Sans"));
    assert_eq!(s("Weight"), None);
    assert!(!d.top.iter().any(|e| matches!(e, Entry::FontMatrix(_))), "the default matrix at 1000 units per em");

    // The master's overshoots become blue zones, with the handbook's BlueScale and BlueFuzz.
    let p = &d.private;
    let blues = |e: &Entry| -> Option<Vec<(i32, i32)>> {
        match e {
            Entry::BlueValues(b) => Some(b.values().iter().map(|(a, b)| (a.to_i32(), b.to_i32())).collect()),
            _ => None,
        }
    };
    assert_eq!(p.iter().find_map(blues), Some(vec![(-16, 0), (500, 516), (700, 716), (800, 816)]));
    let other = p.iter().find_map(|e| if let Entry::OtherBlues(b) = e { Some(b.values().to_vec()) } else { None });
    assert_eq!(other, Some(vec![(fixed(-216.0), fixed(-200.0))]));
    assert!(p.contains(&Entry::BlueScale(fixed(0.037))), "{p:?}");
    assert!(!p.iter().any(|e| matches!(e, Entry::BlueFuzz(_) | Entry::BlueShift(_) | Entry::ForceBold(_))), "1, 7 and false are the defaults");
    assert!(!p.iter().any(|e| matches!(e, Entry::StdHw(_) | Entry::StemSnapH(_))), "no stems");

    // Stems of both directions, a zone of the master's own, parameters for the rest, another em.
    let mut f = sample();
    f.units_per_em = 2048;
    f.stems.edit().extend([
        glyphcraft_model::StemDef { horizontal: true, ..Default::default() },
        glyphcraft_model::StemDef { horizontal: true, ..Default::default() },
        glyphcraft_model::StemDef::default(),
    ]);
    let master = &mut Arc::make_mut(&mut f.masters)[0];
    master.stem_values = glyphcraft_model::Keyed::as_read(vec![42.4, 30.0, 80.6]);
    master.zones.push(glyphcraft_model::AlignmentZone { pos: 600.0, size: 12.0 });
    param(&mut f, "blueScale", real(0.05));
    int_param(&mut f, "blueShift", 5);
    int_param(&mut f, "postscriptBlueFuzz", 1);
    param(&mut f, "postscriptForceBold", glyphcraft_model::plist::Value::Bool(true));
    param(&mut f, "postscriptWeightName", glyphcraft_model::plist::Value::String(glyphcraft_model::plist::Str::new("Regular")));
    let d = dicts(&compile_otf(&f).bytes);
    let p = &d.private;
    assert_eq!(p.iter().find_map(blues).unwrap().get(2), Some(&(600, 612)));
    assert!(p.contains(&Entry::BlueScale(fixed(0.05))) && p.contains(&Entry::BlueShift(fixed(5.0))) && p.contains(&Entry::ForceBold(true)));
    assert!(!p.iter().any(|e| matches!(e, Entry::BlueFuzz(_))), "1 is the default");
    assert!(p.contains(&Entry::StdHw(fixed(42.0))) && p.contains(&Entry::StdVw(fixed(81.0))), "the first of each list, rounded: {p:?}");
    let snaps = p.iter().find_map(|e| if let Entry::StemSnapH(s) = e { Some(s.values().to_vec()) } else { None });
    assert_eq!(snaps, Some(vec![fixed(30.0), fixed(42.0)]), "sorted");
    assert_eq!(d.strings.iter().find(|(k, _)| k == "Weight").map(|(_, v)| v.as_str()), Some("Regular"));
    let matrix = d.top.iter().find_map(|e| if let Entry::FontMatrix(m) = e { Some(*m) } else { None });
    assert!(matrix.is_some(), "1/2048 is not the default matrix");

    // One direction of stems only: none written; no zones: no blue entries at all.
    let mut f = sample();
    f.stems.edit().push(glyphcraft_model::StemDef::default());
    let master = &mut Arc::make_mut(&mut f.masters)[0];
    master.stem_values = glyphcraft_model::Keyed::as_read(vec![80.0]);
    master.metric_values.values_mut().for_each(|v| v.over = 0.0);
    let p = dicts(&compile_otf(&f).bytes).private;
    assert!(!p.iter().any(|e| matches!(e, Entry::StdVw(_) | Entry::StemSnapV(_) | Entry::BlueValues(_) | Entry::BlueFuzz(_))), "{p:?}");
}

#[test]
fn stems_and_zones_beyond_the_cff_limits_are_left_out_with_a_warning() {
    let with_stems = |count: usize| {
        let mut f = sample();
        f.stems.edit().push(glyphcraft_model::StemDef { horizontal: true, ..Default::default() });
        f.stems.edit().extend((0..count).map(|_| glyphcraft_model::StemDef::default()));
        let master = &mut Arc::make_mut(&mut f.masters)[0];
        master.stem_values = glyphcraft_model::Keyed::as_read(std::iter::once(30.0).chain((0..count).map(|i| 200.0 - i as f64)).collect());
        f
    };
    let snap_v = |p: &[Entry]| p.iter().find_map(|e| if let Entry::StemSnapV(s) = e { Some(s.values().len()) } else { None });

    // Thirteen vertical stems: the first twelve are written, the 13th (188) is left out.
    let out = compile_otf(&with_stems(13));
    let p = dicts(&out.bytes).private;
    assert_eq!(snap_v(&p), Some(12), "{p:?}");
    assert!(p.contains(&Entry::StdVw(fixed(200.0))));
    let stem_warnings: Vec<&String> = out.warnings.iter().filter(|w| w.contains("vertical stems")).collect();
    assert_eq!(stem_warnings.len(), 1, "{:?}", out.warnings);
    assert!(stem_warnings[0].starts_with("13 vertical stems") && stem_warnings[0].contains("first 12"), "{stem_warnings:?}");

    // Sixty stems used to overflow the dict's operand stack and fail the export.
    let out = compile_otf(&with_stems(60));
    assert_eq!(snap_v(&dicts(&out.bytes).private), Some(12));

    // Nine BlueValues pairs (the baseline zone, the three metric top zones and five more): the
    // first seven are written and one warning names the list.
    let mut f = sample();
    let master = &mut Arc::make_mut(&mut f.masters)[0];
    master.zones.extend([100.0, 150.0, 200.0, 250.0, 300.0].map(|pos| glyphcraft_model::AlignmentZone { pos, size: 10.0 }));
    let out = compile_otf(&f);
    let blues = dicts(&out.bytes).private.iter().find_map(|e| if let Entry::BlueValues(b) = e { Some(b.values().len()) } else { None });
    assert_eq!(blues, Some(7));
    let blue_warnings: Vec<&String> = out.warnings.iter().filter(|w| w.contains("BlueValues")).collect();
    assert_eq!(blue_warnings.len(), 1, "{:?}", out.warnings);
    assert!(blue_warnings[0].contains("9 zone pairs"), "{blue_warnings:?}");
    assert!(!out.warnings.iter().any(|w| w.contains("zones.tooManyTop")), "the writer's warning covers it: {:?}", out.warnings);
}

#[test]
fn the_font_hint_checks_run_at_export() {
    // A zone overlapping the x-height zone (500 to 516).
    let mut f = sample();
    Arc::make_mut(&mut f.masters)[0].zones.push(glyphcraft_model::AlignmentZone { pos: 505.0, size: 5.0 });
    let out = compile_otf(&f);
    assert!(out.warnings.iter().any(|w| w.contains("zones.overlap") && w.contains("overlap")), "{:?}", out.warnings);
    // The sample's zones pass, and a TrueType export does not run the PostScript checks.
    assert!(!compile_otf(&sample()).warnings.iter().any(|w| w.starts_with("PostScript hint settings")));
    assert!(!compile_sample(&f).warnings.iter().any(|w| w.starts_with("PostScript hint settings")));
}

#[test]
fn a_blue_scale_too_large_for_the_tallest_zone_is_reported() {
    let warned = |f: &Font| compile_otf(f).warnings.iter().any(|w| w.contains("BlueScale"));
    // 16-unit zones: 0.037 × 16 stays below 1.
    assert!(!warned(&sample()));
    // A 30-unit zone: 0.037 × 30 does not; the default is still written.
    let mut f = sample();
    Arc::make_mut(&mut f.masters)[0].zones.push(glyphcraft_model::AlignmentZone { pos: 600.0, size: 30.0 });
    let out = compile_otf(&f);
    assert!(out.warnings.iter().any(|w| w.contains("BlueScale 0.037") && w.contains("30 units")), "{:?}", out.warnings);
    assert!(dicts(&out.bytes).private.contains(&Entry::BlueScale(fixed(0.037))));
    // A BlueScale the source sets small enough clears it.
    param(&mut f, "blueScale", real(0.03));
    assert!(!warned(&f));
}

#[test]
fn cff_widths_come_from_the_source_when_it_sets_them() {
    let mut f = sample();
    int_param(&mut f, "postscriptNominalWidthX", 600);
    let d = dicts(&compile_otf(&f).bytes);
    assert!(d.private.contains(&Entry::NominalWidthX(fixed(600.0))) && d.private.contains(&Entry::DefaultWidthX(fixed(200.0))), "{:?}", d.private);
    let font_bytes = compile_otf(&f).bytes;
    let font = FontRef::new(&font_bytes).unwrap();
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    assert_eq!(metrics.advance_width(GlyphId::new(font.charmap().map('A').unwrap().to_u32())), Some(620.0));
}

#[test]
fn cff_paths_leave_out_the_implied_closing_line_and_convert_quadratics_exactly() {
    use glyphcraft_cff::PathOp;
    let mut triangle = BezPath::new();
    triangle.move_to((0.0, 0.0));
    triangle.line_to((100.0, 0.0));
    triangle.line_to((50.0, 80.0));
    triangle.line_to((0.0, 0.0));
    triangle.close_path();
    let ops = cff::path_ops(&triangle, true);
    assert_eq!(ops, [PathOp::MoveTo((0.0, 0.0)), PathOp::LineTo((100.0, 0.0)), PathOp::LineTo((50.0, 80.0))]);
    assert_eq!(cff::path_ops(&triangle, false).len(), 4, "the compiler's own .notdef keeps it");
    // A point that sits on the start keeps the closing line, as the duplicate point it is.
    let mut doubled = BezPath::new();
    doubled.move_to((0.0, 0.0));
    doubled.line_to((100.0, 0.0));
    doubled.line_to((0.0, 0.0));
    doubled.line_to((0.0, 0.0));
    doubled.close_path();
    assert_eq!(cff::path_ops(&doubled, true).len(), 4);
    // An open path keeps its last line.
    let mut open = BezPath::new();
    open.move_to((0.0, 0.0));
    open.line_to((100.0, 0.0));
    open.line_to((0.0, 0.0));
    assert_eq!(cff::path_ops(&open, true).len(), 3);
    // Quadratic: the control points two thirds of the way, computed from each end.
    let mut quad = BezPath::new();
    quad.move_to((0.0, 0.0));
    quad.quad_to((30.0, 90.0), (100.0, 0.0));
    quad.close_path();
    let k = 0.666_666_666_666_666_7;
    assert_eq!(cff::path_ops(&quad, true)[1], PathOp::CurveTo((k * 30.0, k * 90.0), (100.0 + k * (30.0 - 100.0), k * 90.0), (100.0, 0.0)));
}

#[test]
fn postscript_strings_are_reduced_to_printable_ascii() {
    assert_eq!(cff::postscript_string("Fine (c) <2026> 50%"), "Fine c 2026 50");
    assert_eq!(cff::postscript_string("Ærø ﬁ ①"), "?r? fi 1", "no decomposition: one `?` each");
    assert_eq!(cff::postscript_string("Åé"), "A?e?", "a decomposition with a mark: the mark is `?`");
    assert_eq!(cff::postscript_string("line\nbreak"), "line\nbreak");
}

#[test]
fn cff_glyph_boxes_are_rounded_for_the_metrics_tables() {
    let mut f = sample();
    let mut a = f.glyph_mut("A").unwrap();
    a.layers[0].shapes = vec![Shape::Path(Path::rect(60.4, -0.6, 559.5, 700.2))];
    drop(a);
    let out = compile_otf(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    let a = gid_of(&out, "A");
    assert_eq!(font.hmtx().unwrap().side_bearing(a), Some(60));
    let b = font.glyph_metrics(Size::unscaled(), LocationRef::default()).bounds(a).unwrap();
    assert_eq!((b.x_min, b.y_min, b.x_max, b.y_max), (60.0, -1.0, 560.0, 700.0), "points rounded half up in the charstring");
}

#[test]
fn hostile_cff_input_is_an_error_not_a_panic() {
    // Two points 60,000 units apart cannot be told apart in a charstring's 16-bit numbers.
    let mut f = sample();
    f.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(-30_000.0, 0.0, 30_000.0, 10.0))];
    let err = compile(&f, &f.default_target().unwrap(), Flavour::Cff, &Options::default()).unwrap_err();
    assert!(err.to_string().contains("CFF"), "{err}");
    // No family and no style: the name table has no PostScript name, the CFF table still needs one.
    let mut f = sample();
    f.family_name = String::new();
    Arc::make_mut(&mut f.masters)[0].name = String::new();
    let d = dicts(&compile_otf(&f).bytes);
    assert!(!d.name.is_empty(), "{d:?}", d = d.strings);
    // A family name Latin-1 cannot hold is written with a warning.
    let mut f = sample();
    f.family_name = "Slice 字体".into();
    let out = compile_otf(&f);
    assert!(out.warnings.iter().any(|w| w.contains("CFF")), "{:?}", out.warnings);
}

// --- Overlap removal, strokes and masks ------------------------------------------------------

/// A font whose `A` is two overlapping squares.
fn overlapping() -> Font {
    let mut f = Font::new("Overlap Sans");
    let mut a = f.glyph_mut("A").unwrap();
    a.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 400.0, 400.0)));
    a.layers[0].shapes.push(Shape::Path(Path::rect(200.0, 200.0, 600.0, 600.0)));
    drop(a);
    f
}

/// The glyph's outline as skrifa draws it, as Bézier paths.
fn outline_of(out: &Compiled, name: &str) -> Vec<BezPath> {
    #[derive(Default)]
    struct Bez(BezPath);
    impl OutlinePen for Bez {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.move_to((f64::from(x), f64::from(y)));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0.line_to((f64::from(x), f64::from(y)));
        }
        fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
            self.0.quad_to((f64::from(cx), f64::from(cy)), (f64::from(x), f64::from(y)));
        }
        fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
            self.0.curve_to((f64::from(ax), f64::from(ay)), (f64::from(bx), f64::from(by)), (f64::from(x), f64::from(y)));
        }
        fn close(&mut self) {
            self.0.close_path();
        }
    }
    let font = FontRef::new(&out.bytes).unwrap();
    let glyph = font.outline_glyphs().get(gid_of(out, name)).unwrap();
    let mut pen = Bez::default();
    glyph.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).unwrap();
    vec![pen.0]
}

#[test]
fn overlapping_contours_merge_in_both_flavours_unless_kept() {
    let f = overlapping();
    let target = f.default_target().unwrap();
    for flavour in [Flavour::TrueType, Flavour::Cff] {
        let out = compile(&f, &target, flavour, &Options::default()).unwrap();
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        let font = FontRef::new(&out.bytes).unwrap();
        let contours = drawn(&font, gid_of(&out, "A"));
        assert_eq!(contours.len(), 1, "{flavour:?}: one contour");
        // The union: 400² + 400² − 200², whichever way the flavour draws it.
        assert_eq!(area(&contours[0]).abs() / 2.0, 280_000.0, "{flavour:?}");
        let again = compile(&f.clone(), &target, flavour, &Options::default()).unwrap();
        assert_eq!(out.bytes, again.bytes, "{flavour:?}: deterministic");

        let kept = compile(&f, &target, flavour, &Options { remove_overlap: false, ..Default::default() }).unwrap();
        let font = FontRef::new(&kept.bytes).unwrap();
        assert_eq!(drawn(&font, gid_of(&kept, "A")).len(), 2, "{flavour:?}: kept");
    }
}

// A glyph whose overlap removal runs out of time keeps its overlaps, and export says so. A zero
// limit takes the timeout path for any input (`run_with_time_limit` does not start the
// operation), so the test does not depend on finding an input the boolean engine cannot finish.
#[test]
fn a_glyph_whose_overlap_removal_runs_out_of_time_keeps_its_overlaps_with_a_warning() {
    let mut f = Font::new("Hang Sans");
    let mut a = f.glyph_mut("A").unwrap();
    a.layers[0].shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 400.0, 600.0)), Shape::Path(Path::rect(250.0, 300.0, 550.0, 700.0))];
    drop(a);
    let options = Options { overlap_time_limit: std::time::Duration::ZERO, ..Default::default() };
    let out = compile_ttf(&f, &options).unwrap();
    assert!(out.warnings.iter().any(|w| w.contains("`A` keeps its overlapping contours") && w.contains("longer than")), "{:?}", out.warnings);
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(drawn(&font, gid_of(&out, "A")).len(), 2);
    // The same glyph with time to finish merges into one contour, so the count above shows the
    // overlaps were kept.
    let merged = compile_ttf(&f, &Options::default()).unwrap();
    let font = FontRef::new(&merged.bytes).unwrap();
    assert_eq!(drawn(&font, gid_of(&merged, "A")).len(), 1, "{:?}", merged.warnings);
}

#[test]
fn strokes_and_masks_are_compiled_as_the_canvas_draws_them() {
    let mut f = Font::new("Stroke Sans");
    let n = Node::new;
    let mut a = f.glyph_mut("A").unwrap();
    // An open stroked path, a filled square over it, and a mask that cuts both.
    let mut stroke = Path::new(false, vec![n(100.0, 100.0, NodeKind::Line), n(500.0, 500.0, NodeKind::Line)]);
    stroke.info.attrs.stroke_width = Some(glyphcraft_model::Dimension::Number(60.0));
    let mut mask = Path::rect(250.0, 0.0, 350.0, 600.0);
    mask.info.attrs.mask = Some(1);
    a.layers[0].shapes.push(Shape::Path(stroke));
    a.layers[0].shapes.push(Shape::Path(Path::rect(350.0, 50.0, 550.0, 250.0)));
    a.layers[0].shapes.push(Shape::Path(mask));
    let layer = a.layers[0].clone();
    drop(a);
    let expected = drawing::layer_outline(&f, &layer).unwrap();
    for flavour in [Flavour::TrueType, Flavour::Cff] {
        let out = compile(&f, &f.default_target().unwrap(), flavour, &Options::default()).unwrap();
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        let got = outline_of(&out, "A");
        let d = glyphcraft_pathops::coverage_difference(&expected, &got).unwrap();
        assert!(d.within(0.5, 0.005), "{flavour:?}: {d:?}");
        assert!(d.ink > 10_000.0, "the stroke and the square are drawn");
    }
}

#[test]
fn kerning_is_written_to_gpos_with_the_values_that_apply() {
    use glyphcraft_features::evaluate::PairEvaluator;
    use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex};

    let mut f = Font::new("Kern Sans");
    f.add_glyph("Aacute", vec![0xC1], 600.0).unwrap();
    f.add_glyph("oacute", vec![0xF3], 500.0).unwrap();
    f.add_glyph("period", vec![0x2E], 250.0).unwrap();
    for (glyph, side, group) in [
        ("A", GroupSide::Right, "A"),
        ("Aacute", GroupSide::Right, "A"),
        ("V", GroupSide::Left, "V"),
        ("W", GroupSide::Left, "V"),
        ("o", GroupSide::Left, "o"),
        ("oacute", GroupSide::Left, "o"),
    ] {
        let mut g = f.glyph_mut(glyph).unwrap();
        match side {
            GroupSide::Left => g.kern_groups.left = Some(group.into()),
            _ => g.kern_groups.right = Some(group.into()),
        }
    }
    let kerning = Arc::make_mut(&mut f.kerning);
    for (first, second, value) in [
        ("A", "@MMK_R_V", -30.0),
        ("@MMK_L_A", "V", -40.0),
        ("@MMK_L_A", "@MMK_R_V", -50.0),
        ("T", "@MMK_R_o", -60.0),
        ("T", "oacute", 0.0),
        ("V", "period", -10.5),
    ] {
        kerning.ltr.set("m01", first, second, value);
    }
    let out = compile_ttf(&f, &Options::default()).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(font.gpos().is_ok(), "a GPOS");
    assert_eq!(font.os2().unwrap().us_max_context(), Some(2));
    let plan = plan::plan(&f, &f.default_target().unwrap(), Flavour::TrueType, &Options::default()).unwrap();
    assert!(plan.tables.iter().any(|t| t == "GPOS"), "{:?}", plan.tables);

    let index = KernIndex::new(&f);
    let eval = PairEvaluator::new(&out.bytes).unwrap();
    let gid = |name: &str| out.glyph_order.iter().position(|n| n == name).unwrap() as u16;
    let glyphs = ["A", "Aacute", "T", "V", "W", "o", "oacute", "period", "space"];
    for a in glyphs {
        for b in glyphs {
            let want = index.lookup(Direction::Ltr, "m01", a, b).unwrap().map_or(0, |p| ot_round(p.value) as i32);
            assert_eq!(eval.value(skrifa::raw::types::Tag::new(b"latn"), gid(a), gid(b)), want, "{a} {b}");
        }
    }

    // Past one of the writer's caps the font is written without kerning, with a warning.
    let limits = glyphcraft_features::KernLimits { rules: 2, ..Default::default() };
    crate::kern::TEST_LIMITS.with(|l| l.set(Some(limits)));
    let out = compile_ttf(&f, &Options::default());
    crate::kern::TEST_LIMITS.with(|l| l.set(None));
    let out = out.unwrap();
    assert!(FontRef::new(&out.bytes).unwrap().gpos().is_err());
    assert!(out.warnings.iter().any(|w| w.starts_with("the kerning was not written") && w.contains("kerning rules")), "{:?}", out.warnings);
}

/// The kerning pairs `out`'s `GPOS` gives `A V` in `latn`.
fn latn_av(out: &Compiled) -> i32 {
    let eval = glyphcraft_features::evaluate::PairEvaluator::new(&out.bytes).unwrap();
    let gid = |name: &str| out.glyph_order.iter().position(|n| n == name).unwrap() as u16;
    eval.value(skrifa::raw::types::Tag::new(b"latn"), gid("A"), gid("V"))
}

fn kern_font() -> Font {
    use glyphcraft_model::Snippet;
    let mut f = Font::new("Kern Sans");
    for (name, cp) in [("f", Some(0x66)), ("i", Some(0x69)), ("f_i", None)] {
        if f.glyph(name).is_none() {
            f.add_glyph(name, cp.into_iter().collect(), 500.0).unwrap();
        }
    }
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "V", -80.0);
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(Snippet {
        name: "Languagesystems".into(),
        code: "languagesystem DFLT dflt;\nlanguagesystem latn dflt;".into(),
        ..Default::default()
    });
    features.features.push(Snippet { name: "liga".into(), code: "sub f i by f_i;".into(), ..Default::default() });
    f
}

#[test]
fn debug_lookups_write_the_debg_table_only_when_asked() {
    use skrifa::raw::TableProvider as _;
    let f = kern_font();
    let plain = compile_ttf(&f, &Options::default()).unwrap();
    assert!(FontRef::new(&plain.bytes).unwrap().data_for_tag(skrifa::raw::types::Tag::new(b"Debg")).is_none());

    let out = compile_ttf(&f, &Options { debug_lookups: true, ..Options::default() }).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let debg = font.data_for_tag(skrifa::raw::types::Tag::new(b"Debg")).expect("a Debg table");
    let json = std::str::from_utf8(debg.as_bytes()).unwrap();
    assert!(json.contains("com.github.fonttools.feaLib"), "{json}");
    // The liga lookup is placed in the assembled code, after the prefix's three lines, a blank
    // line and the feature's first line, and used by the liga feature.
    assert!(json.contains("\"GSUB\": {\"0\": [\"features.fea:6:1\""), "{json}");
    assert!(json.contains("liga"), "{json}");
    // The generated kerning lookup is in GPOS, with no place.
    assert!(json.contains("\"GPOS\": {\"0\": [\"None\""), "{json}");
}

/// Use Extension Kerning writes the kerning's pair lookups as extension lookups, with the same values; other lookups
/// stay as they are.
#[test]
fn use_extension_kerning_writes_the_pair_lookups_as_extensions() {
    use glyphcraft_model::Snippet;
    use skrifa::raw::tables::gpos::PositionLookup;
    let mut f = kern_font();
    let features = Arc::make_mut(&mut f.features);
    features.features.push(Snippet { name: "cpsp".into(), code: "pos A <5 0 10 0>;".into(), ..Default::default() });
    // Pairs, extensions and single adjustments.
    let count = |f: &Font| {
        let out = compile_ttf(f, &Options::default()).unwrap();
        let list = FontRef::new(&out.bytes).unwrap().gpos().unwrap().lookup_list().unwrap();
        let (mut pairs, mut extensions, mut singles) = (0, 0, 0);
        for lookup in list.lookups().iter() {
            match lookup.unwrap() {
                PositionLookup::Pair(_) => pairs += 1,
                PositionLookup::Extension(_) => extensions += 1,
                PositionLookup::Single(_) => singles += 1,
                _ => {}
            }
        }
        assert_eq!(latn_av(&out), -80, "{:?}", out.warnings);
        (pairs, extensions, singles)
    };
    assert_eq!(count(&f), (1, 0, 1));
    let mut set = |on: bool| {
        let info = Arc::make_mut(&mut f.info);
        info.params.set("Use Extension Kerning", glyphcraft_model::plist::Value::Bool(on));
        count(&f)
    };
    assert_eq!(set(true), (0, 1, 1));
    assert_eq!(set(false), (1, 0, 1));
}

#[test]
fn feature_code_is_compiled_with_the_generated_kerning() {
    use glyphcraft_model::Snippet;
    let f = kern_font();
    let out = compile_ttf(&f, &Options::default()).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(font.gsub().is_ok(), "{:?}", out.warnings);
    assert_eq!(latn_av(&out), -80);

    // A hand-written kern feature gets the generated kerning after its own rules, so both
    // lookups adjust the pair.
    let mut hand = f.clone();
    Arc::make_mut(&mut hand.features).features.push(Snippet { name: "kern".into(), code: "pos A V -100;".into(), ..Default::default() });
    let out = compile_ttf(&hand, &Options::default()).unwrap();
    assert_eq!(latn_av(&out), -180, "{:?}", out.warnings);

    // A UFO's features.fea read as one text, its kern feature without a marker: no generated
    // kerning (the skip mode).
    let mut ufo = f.clone();
    Arc::make_mut(&mut ufo.features).features.clear();
    Arc::make_mut(&mut ufo.features).prefixes =
        vec![Snippet { code: "languagesystem DFLT dflt;\nfeature kern { pos A V -20; } kern;\n".into(), ..Default::default() }];
    let out = compile_ttf(&ufo, &Options::default()).unwrap();
    assert_eq!(latn_av(&out), -20, "{:?}", out.warnings);
    let lookups = FontRef::new(&out.bytes).unwrap().gpos().unwrap().lookup_list().unwrap().lookup_count();
    assert_eq!(lookups, 1);

    // With the marker, the generated lookups go there, and the record they bring for Latin has the code's rule too.
    Arc::make_mut(&mut ufo.features).prefixes[0].code = "languagesystem DFLT dflt;\nfeature kern {\n# Automatic Code\npos A V -20;\n} kern;\n".into();
    let out = compile_ttf(&ufo, &Options::default()).unwrap();
    assert_eq!(latn_av(&out), -100, "{:?}", out.warnings);

    // Skipping features leaves every layout table out.
    let out = compile_ttf(&f, &Options { skip_features: true, ..Options::default() }).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(font.gsub().is_err() && font.gpos().is_err());
}

/// Vertical kerning is written as `vkrn` beside `kern`, in the scripts of both, and leaves the horizontal values alone; a
/// `vkrn` feature in the code keeps it out.
#[test]
fn vertical_kerning_is_exported_as_vkrn() {
    use glyphcraft_model::Snippet;
    let mut f = kern_font();
    glyphcraft_spacing::kerning::Direction::Vertical.table_mut(Arc::make_mut(&mut f.kerning)).set("m01", "A", "V", 25.0);
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!(latn_av(&out), -80, "{:?}", out.warnings);
    let gpos = FontRef::new(&out.bytes).unwrap().gpos().unwrap();
    let features = gpos.feature_list().unwrap();
    let mut tags: Vec<String> = features.feature_records().iter().map(|r| r.feature_tag().to_string()).collect();
    tags.sort();
    assert_eq!(tags, ["kern", "vkrn"]);
    let scripts = gpos.script_list().unwrap();
    let mut seen = Vec::new();
    for record in scripts.script_records() {
        let lang = record.script(scripts.offset_data()).unwrap().default_lang_sys().unwrap().unwrap();
        let has_vkrn = lang.feature_indices().iter().any(|i| features.feature_records()[usize::from(i.get())].feature_tag() == "vkrn");
        seen.push((record.script_tag().to_string(), has_vkrn));
    }
    assert!(seen.iter().all(|(tag, vkrn)| *vkrn && tag != "~fc~") && seen.iter().any(|(tag, _)| tag == "latn"), "{seen:?}");

    // A script with vertical kerning alone has no record, so it reads the default script's, `kern` included; one whose
    // code positions glyphs keeps its record as it is and has `vkrn` in it.
    let mut cjk = f.clone();
    for (name, cp) in [("uni4E00", 0x4E00), ("uni5341", 0x5341)] {
        cjk.add_glyph(name, vec![cp], 1000.0).unwrap();
    }
    glyphcraft_spacing::kerning::Direction::Vertical.table_mut(Arc::make_mut(&mut cjk.kerning)).set("m01", "uni4E00", "uni5341", -40.0);
    let systems = "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nlanguagesystem hani dflt;\nlanguagesystem hani JAN;";
    Arc::make_mut(&mut cjk.features).prefixes[0].code = systems.into();
    let records = |f: &Font| -> Vec<(String, Vec<String>)> {
        let out = compile_ttf(f, &Options::default()).unwrap();
        let gpos = FontRef::new(&out.bytes).unwrap().gpos().unwrap();
        let (features, scripts) = (gpos.feature_list().unwrap(), gpos.script_list().unwrap());
        let tags = |lang: &skrifa::raw::tables::layout::LangSys| -> Vec<String> {
            lang.feature_indices().iter().map(|i| features.feature_records()[usize::from(i.get())].feature_tag().to_string()).collect()
        };
        let mut seen = Vec::new();
        for record in scripts.script_records() {
            let script = record.script(scripts.offset_data()).unwrap();
            seen.push((record.script_tag().to_string(), tags(&script.default_lang_sys().unwrap().unwrap())));
            for lang in script.lang_sys_records() {
                seen.push((format!("{}/{}", record.script_tag(), lang.lang_sys_tag()), tags(&lang.lang_sys(script.offset_data()).unwrap())));
            }
        }
        seen
    };
    let row = |script: &str, tags: &[&str]| (script.to_string(), tags.iter().map(|t| (*t).to_string()).collect::<Vec<_>>());
    assert_eq!(records(&cjk), [row("DFLT", &["kern", "vkrn"]), row("latn", &["kern", "vkrn"])]);
    let palt = "feature palt { script hani; pos uni4E00 <0 0 -10 0>; } palt;";
    Arc::make_mut(&mut cjk.features).prefixes.push(Snippet { code: palt.into(), ..Default::default() });
    assert_eq!(records(&cjk), [row("DFLT", &["kern", "vkrn"]), row("hani", &["palt", "vkrn"]), row("latn", &["kern", "vkrn"])]);

    let mut hand = f.clone();
    Arc::make_mut(&mut hand.features).prefixes.push(Snippet { code: "feature vkrn { pos A V <0 0 0 7>; } vkrn;".into(), ..Default::default() });
    let out = compile_ttf(&hand, &Options::default()).unwrap();
    let gpos = FontRef::new(&out.bytes).unwrap().gpos().unwrap();
    assert_eq!(gpos.lookup_list().unwrap().lookup_count(), 2, "the code's vkrn and the generated kern: {:?}", out.warnings);
}

#[test]
fn the_generated_kerning_reaches_the_code_s_language_systems_and_substitutions() {
    use glyphcraft_model::Snippet;
    let mut f = kern_font();
    for (name, cp) in [("de-cy", Some(0x0434)), ("f_f", None)] {
        f.add_glyph(name, cp.into_iter().collect(), 500.0).unwrap();
    }
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "f_f", "V", -30.0);
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "de-cy", "de-cy", -10.0);
    let features = Arc::make_mut(&mut f.features);
    features.prefixes[0].code = "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nlanguagesystem latn TRK;\nlanguagesystem cyrl dflt;".into();
    features.features.push(Snippet { name: "dlig".into(), code: "sub f f by f_f;".into(), ..Default::default() });
    let out = compile_ttf(&f, &Options::default()).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let gpos = font.gpos().unwrap();
    let scripts = gpos.script_list().unwrap();
    let latn = scripts.script_records().iter().find(|r| r.script_tag() == skrifa::raw::types::Tag::new(b"latn")).unwrap();
    let latn = latn.script(scripts.offset_data()).unwrap();
    let langs: Vec<String> = latn.lang_sys_records().iter().map(|r| r.lang_sys_tag().to_string()).collect();
    assert_eq!(langs, ["TRK "], "{:?}", out.warnings);
    // `f_f` comes from Latin letters through the substitutions, so its pair is not in `cyrl`.
    let eval = glyphcraft_features::evaluate::PairEvaluator::new(&out.bytes).unwrap();
    let gid = |name: &str| out.glyph_order.iter().position(|n| n == name).unwrap() as u16;
    assert_eq!(eval.value(skrifa::raw::types::Tag::new(b"latn"), gid("f_f"), gid("V")), -30);
    assert_eq!(eval.value(skrifa::raw::types::Tag::new(b"cyrl"), gid("f_f"), gid("V")), 0);
}

#[test]
fn a_feature_code_error_stops_the_export_with_the_entry_named() {
    use glyphcraft_model::Snippet;
    let mut f = kern_font();
    Arc::make_mut(&mut f.features).features.push(Snippet { name: "smcp".into(), code: "sub a by a.sc;".into(), ..Default::default() });
    let Err(CompileError::Features(found)) = compile_ttf(&f, &Options::default()) else { panic!("the export should stop") };
    let place = found.iter().find_map(|d| d.place.clone()).expect("a place");
    assert_eq!(place.entry, glyphcraft_features::EntryRef { kind: glyphcraft_features::EntryKind::Feature, index: 1 });

    // An include of a file outside the source folder, or with no folder given, is an error too.
    let mut include = kern_font();
    Arc::make_mut(&mut include.features).prefixes[0].code.push_str("\ninclude(common.fea);");
    assert!(matches!(compile_ttf(&include, &Options::default()), Err(CompileError::Features(_))));
}

#[test]
fn automatic_code_is_regenerated_at_export_unless_update_features_is_off() {
    use glyphcraft_model::{Param, Snippet};
    let mut f = kern_font();
    // Stale automatic code: the glyphs call for `f i`, not this rule.
    Arc::make_mut(&mut f.features).features[0] =
        Snippet { name: "liga".into(), code: "sub i f by f_i;".into(), automatic: true, ..Default::default() };
    let substituted = |out: &Compiled| {
        let font = FontRef::new(&out.bytes).unwrap();
        let gsub = font.gsub().unwrap();
        let lookup = gsub.lookup_list().unwrap().lookups().get(0).unwrap();
        let skrifa::raw::tables::gsub::SubstitutionSubtables::Ligature(subtables) = lookup.subtables().unwrap() else { panic!("a ligature") };
        let coverage = subtables.get(0).unwrap().coverage().unwrap();
        coverage.iter().map(|g| out.glyph_order[g.to_u32() as usize].clone()).collect::<Vec<_>>()
    };
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!(substituted(&out), ["f"], "{:?}", out.warnings);

    Arc::make_mut(&mut f.info).params.0.push(Param::new("Update Features", glyphcraft_model::plist::Value::Bool(false)));
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!(substituted(&out), ["i"], "{:?}", out.warnings);
}

#[test]
fn an_export_says_which_replacements_an_automatic_feature_lost() {
    use glyphcraft_model::{Param, Snippet};
    let automatic = |name: &str, code: &str| Snippet { name: name.into(), code: code.into(), automatic: true, ..Default::default() };
    let font = |features: Vec<Snippet>| {
        let mut f = kern_font();
        // `i_f` is a dlig ligature, `i_f.liga` one of liga.
        for name in ["i_f", "i_f.liga"] {
            f.add_glyph(name, Vec::new(), 500.0).unwrap();
        }
        Arc::make_mut(&mut f.features).features = features;
        f
    };
    let told = |f: &Font| -> Vec<String> {
        compile_ttf(f, &Options::default()).unwrap().warnings.into_iter().filter(|w| w.contains("Update in Features")).collect()
    };

    let liga = automatic("liga", "sub i f by i_f;");
    let lost = font(vec![liga.clone()]);
    assert_eq!(
        told(&lost),
        ["the exported font lacks the replacements by `i_f` that the automatic feature `liga` has in the source; Update in Features adds them"]
    );

    // Update does not bring back `f i`, so nothing is said of it.
    let dlig = automatic("dlig", "sub f i by i_f;");
    let mut kept_back = lost.clone();
    kept_back.glyph_mut("i_f").unwrap().export = false;
    let mut removed = lost.clone();
    Arc::make_mut(&mut removed.info).params.0.push(Param::new("Remove Features", glyphcraft_model::plist::Value::String("dlig".into())));
    let silent = [
        ("dlig is there", font(vec![dlig.clone(), liga.clone()])),
        ("dlig is switched off", font(vec![Snippet { disabled: true, ..dlig }, liga.clone()])),
        ("i_f does not export", kept_back),
        ("dlig is removed on purpose", removed),
        ("written another way", font(vec![automatic("liga", "lookup a {\n  sub  [i]\tf by i_f.liga ;\n} a;")])),
        ("liga is switched off", font(vec![Snippet { disabled: true, ..liga.clone() }])),
        ("liga is written by hand", font(vec![Snippet { automatic: false, ..liga }])),
    ];
    for (case, f) in &silent {
        assert_eq!(told(f), Vec::<String>::new(), "{case}");
    }
}

/// Corner components and smart components are drawn into the glyphs before the build, so the
/// compiled outlines hold them (`compile.cornerComponents`, `compile.smartComponents`).
#[test]
fn corner_and_smart_components_are_drawn_into_the_compiled_glyphs() {
    use glyphcraft_model::corner::CornerHint;
    use glyphcraft_model::{
        ComponentInfo, ComponentInfoBox, GlyphInfo, GlyphInfoBox, LayerAttrs, LayerInfo, LayerInfoBox, PartProperty, SmartPole, SmartValue,
    };
    let mut f = Font::new("Prepared Sans");
    let n = Node::new;
    let mut corner = Glyph::new("_corner.cut");
    let mut l = Layer::new("m01", 0.0);
    l.shapes.push(path(
        false,
        vec![n(0.0, 50.0, NodeKind::Line), n(-50.0, 50.0, NodeKind::Line), n(-50.0, 0.0, NodeKind::Line), n(25.0, 0.0, NodeKind::Line)],
    ));
    corner.layers.push(l);
    f.glyphs.push(corner);
    {
        let mut i = f.glyph_mut("I").unwrap();
        i.layers[0].shapes.push(Shape::Path(Path::rect(100.0, 0.0, 400.0, 700.0)));
    }
    let plain = compile_ttf(&f, &Options::default()).unwrap();
    f.glyph_mut("I").unwrap().layers[0].info.hints.push(CornerHint::new("_corner.cut", 0, 1).to_hint());

    let mut part = Glyph::new("_part.bar");
    part.info = GlyphInfoBox::new(GlyphInfo {
        parts: vec![PartProperty {
            name: "Width".into(),
            bottom_value: 100.0,
            top_value: 300.0,
            bottom_name: None,
            top_name: None,
            extra: Default::default(),
        }],
        ..Default::default()
    });
    for (id, top, width) in [("m01", false, 100.0), ("wide", true, 300.0)] {
        let mut l = Layer::new("m01", 600.0);
        l.id = id.into();
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, width, 100.0)));
        l.info = LayerInfoBox::new(LayerInfo {
            attrs: LayerAttrs { smart_poles: vec![SmartPole { property: "Width".into(), top }], ..Default::default() },
            ..Default::default()
        });
        part.layers.push(l);
    }
    f.glyphs.push(part);
    let mut c = Component::new("_part.bar", 0.0, 0.0);
    c.info = ComponentInfoBox::new(ComponentInfo { smart_values: vec![SmartValue { property: "Width".into(), value: 200.0 }], ..Default::default() });
    f.glyph_mut("H").unwrap().layers[0].shapes.push(Shape::Component(c));

    let out = compile_ttf(&f, &Options::default()).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let plain_font = FontRef::new(&plain.bytes).unwrap();
    let points = |font: &FontRef, out: &Compiled| drawn(font, gid_of(out, "I")).iter().map(Vec::len).sum::<usize>();
    assert!(points(&font, &out) > points(&plain_font, &plain), "the corner adds nodes to I");
    assert!(matches!(raw(&font, gid_of(&out, "H")), Some(RawGlyph::Simple(_))), "the smart component is written as contours");
    let h = drawn(&font, gid_of(&out, "H"));
    let right = h.iter().flatten().map(|p| p.0).fold(f32::MIN, f32::max);
    assert_eq!(right, 200.0, "the smart component is interpolated at its value");
}

/// A component pinned to another master is written from that master, and a corner on the crossing
/// of two paths is in the compiled outline, with and without overlap removal.
#[test]
fn pinned_components_and_extra_node_corners_are_drawn_into_the_compiled_glyphs() {
    use glyphcraft_model::corner::{CornerHint, CornerTarget};
    let mut f = Font::new("Pinned Sans");
    let mut bold = f.masters[0].clone();
    bold.id = "m02".into();
    Arc::make_mut(&mut f.masters).push(bold);
    let n = |x, y| Node::new(x, y, NodeKind::Line);
    let mut corner = Glyph::new("_corner.cut");
    let mut l = Layer::new("m01", 0.0);
    l.shapes.push(path(false, vec![n(0.0, -40.0), n(-20.0, 20.0), n(40.0, 0.0)]));
    corner.layers.push(l);
    f.glyphs.push(corner);
    {
        let mut t = f.glyph_mut("T").unwrap();
        t.layers[0].shapes = vec![Shape::Path(Path::rect(0.0, 400.0, 500.0, 500.0)), Shape::Path(Path::rect(200.0, 0.0, 300.0, 600.0))];
        // The bar's bottom edge and the stem's right edge, ending at file nodes 0 and 1.
        let mut hint = CornerHint::new("_corner.cut", 0, 0);
        hint.target = CornerTarget::Intersection { shape: 0, node: 0, other_shape: 1, other_node: 1 };
        t.layers[0].info.hints.push(hint.to_hint());
    }
    {
        let mut i = f.glyph_mut("I").unwrap();
        i.layers[0].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 700.0))];
        let mut l = Layer::new("m02", 600.0);
        l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 300.0, 700.0))];
        i.layers.push(l);
    }
    let mut c = Component::new("I", 0.0, 0.0);
    c.info.master_id = Some("m02".into());
    f.glyph_mut("H").unwrap().layers[0].shapes = vec![Shape::Component(c)];
    let target = Target::Master("m01".into());
    for keep in [false, true] {
        let options = Options { remove_overlap: !keep, ..Options::default() };
        let out = compile(&f, &target, Flavour::TrueType, &options).unwrap();
        let font = FontRef::new(&out.bytes).unwrap();
        assert!(matches!(raw(&font, gid_of(&out, "H")), Some(RawGlyph::Simple(_))), "the pinned component is written as contours");
        let right = drawn(&font, gid_of(&out, "H")).iter().flatten().map(|p| p.0).fold(f32::MIN, f32::max);
        assert_eq!(right, 300.0, "it is drawn from its own master");
        let t = drawn(&font, gid_of(&out, "T"));
        assert_eq!(t.len(), 1, "the two paths are one contour: {t:?}");
        assert!(t.concat().contains(&(280.0, 420.0)), "the corner's tip lies in the joined T: {t:?}");
    }
}

/// The measure of M13.40: no reference compiler supports caps, so the check is that both
/// outline flavours build and read back with the cap fitted as the model draws it.
#[test]
fn cap_components_are_fitted_into_both_outline_flavours() {
    use glyphcraft_model::Anchor;
    use glyphcraft_model::attach::CapHint;
    let mut f = Font::new("Capped Sans");
    let n = |x, y| Node::new(x, y, NodeKind::Line);
    let mut cap = Glyph::new("_cap.flag");
    let mut l = Layer::new("m01", 100.0);
    l.shapes.push(path(false, vec![n(0.0, 20.0), n(-40.0, -30.0), n(100.0, -30.0), n(100.0, 20.0)]));
    l.anchors.push(Anchor::new("origin", 0.0, 0.0));
    cap.layers.push(l);
    f.glyphs.push(cap);
    {
        let mut i = f.glyph_mut("I").unwrap();
        i.layers[0].shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 180.0, 700.0))];
        i.layers[0].info.hints.push(CapHint { fit: true, ..CapHint::new("_cap.flag", 0, 1) }.to_hint());
    }
    let ttf = compile_ttf(&f, &Options::default()).unwrap();
    let otf = compile(&f, &f.default_target().unwrap(), Flavour::Cff, &Options::default()).unwrap();
    for out in [&ttf, &otf] {
        assert!(!out.warnings.iter().any(|w| w.contains("was not fitted")), "{:?}", out.warnings);
        let font = FontRef::new(&out.bytes).unwrap();
        let mut points: Vec<(f32, f32)> = drawn(&font, gid_of(out, "I")).concat();
        points.sort_by(|a, b| a.partial_cmp(b).unwrap());
        points.dedup();
        assert_eq!(points, [(100.0, 0.0), (100.0, 680.0), (100.0, 730.0), (180.0, 0.0), (180.0, 680.0), (212.0, 730.0)]);
    }
}

/// A corner or cap whose glyph is gone exports without it and says so, once per missing glyph,
/// counting the glyphs whose exported layers use it.
#[test]
fn a_missing_corner_or_cap_glyph_is_warned_about_once() {
    use glyphcraft_model::attach::CapHint;
    use glyphcraft_model::corner::CornerHint;
    let mut f = Font::new("Gone Sans");
    for name in ["I", "H"] {
        let mut g = f.glyph_mut(name).unwrap();
        g.layers[0].shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 180.0, 700.0))];
        g.layers[0].info.hints = vec![CornerHint::new("_corner.gone", 0, 3).to_hint(), CornerHint::new("_corner.gone", 0, 2).to_hint()];
    }
    f.glyph_mut("I").unwrap().layers[0].info.hints.push(CapHint::new("_cap.gone", 0, 1).to_hint());
    let mut backup = Layer::new("m01", 600.0);
    backup.id = "backup".into();
    backup.info.hints = vec![CornerHint::new("_corner.gone", 0, 0).to_hint(), CornerHint::new("_corner.old", 0, 0).to_hint()];
    f.glyph_mut("E").unwrap().layers.push(backup);

    let expected = [
        "there is no cap glyph `_cap.gone`: 1 glyph that uses it was written without it",
        "there is no corner glyph `_corner.gone`: 2 glyphs that use it were written without it",
    ];
    let missing = |w: &[String]| w.iter().filter(|w| w.starts_with("there is no")).cloned().collect::<Vec<_>>();
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!(missing(&out.warnings), expected);
    // An export prepares the source again for each instance it changes.
    let mut warnings = Vec::new();
    prepare_source(&f, &mut warnings);
    prepare_source(&f, &mut warnings);
    assert_eq!(missing(&warnings), expected);
}

// --- PostScript hints at export -------------------------------------------------------------

mod ps_hints_export {
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, set_ps_hints};
    use glyphcraft_model::plist::Value as PValue;
    use skrifa::raw::ps::cff::CffFontRef;
    use skrifa::raw::ps::cs::CommandSink;
    use skrifa::raw::types::{Fixed, Tag};

    use super::*;

    #[derive(Debug, Default)]
    struct Stems {
        h: Vec<(i32, i32)>,
        v: Vec<(i32, i32)>,
        masks: usize,
        lines: usize,
    }

    impl CommandSink for Stems {
        fn move_to(&mut self, _: Fixed, _: Fixed) {}
        fn line_to(&mut self, _: Fixed, _: Fixed) {
            self.lines += 1;
        }
        fn curve_to(&mut self, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed) {}
        fn close(&mut self) {}
        fn hstem(&mut self, y: Fixed, dy: Fixed) {
            self.h.push((y.to_i32(), dy.to_i32()));
        }
        fn vstem(&mut self, x: Fixed, dx: Fixed) {
            self.v.push((x.to_i32(), dx.to_i32()));
        }
        fn hint_mask(&mut self, _: &[u8]) {
            self.masks += 1;
        }
    }

    /// The stems of `glyph` in a compiled CFF font, as (lower, upper) edges read back.
    fn stems(out: &Compiled, glyph: &str) -> Stems {
        let font = FontRef::new(&out.bytes).unwrap();
        let table = font.table_data(Tag::new(b"CFF ")).unwrap();
        let cff = CffFontRef::new_cff(table.as_bytes(), 0, None).unwrap();
        let subfont = cff.subfont(0, &[]).unwrap();
        let mut sink = Stems::default();
        cff.evaluate_charstring(&subfont, gid_of(out, glyph), &[], &mut sink).unwrap();
        sink
    }

    /// Whether the charstring of `glyph` holds a flex operator (`12 34` to `12 37`).
    fn charstring_has_flex(out: &Compiled, glyph: &str) -> bool {
        let font = FontRef::new(&out.bytes).unwrap();
        let table = font.table_data(Tag::new(b"CFF ")).unwrap();
        let cff = CffFontRef::new_cff(table.as_bytes(), 0, None).unwrap();
        let charstring = cff.charstrings().get(gid_of(out, glyph).to_u32() as usize).unwrap();
        charstring.windows(2).any(|w| w[0] == 12 && (34..=37).contains(&w[1]))
    }

    /// Two masters whose `A` is a box moved between them; the first master's `A` carries a
    /// horizontal stem from its bottom-left node to the number 80, a vertical stem stored right
    /// to left between nodes, and a top ghost on its top-left node; the second master's `A` a
    /// stem of its own. Instances sit at both masters.
    fn hinted() -> Font {
        let mut f = two_masters();
        let mut a = f.glyph_mut("A").unwrap();
        a.layers[1].shapes = vec![Shape::Path(Path::rect(40.0, -10.0, 580.0, 720.0))];
        let node = |p, n| Edge::Node(NodeRef::new(p, n));
        let main = [PsHint::stem(true, node(0, 0), Edge::Value(80.0)), PsHint::stem(false, node(0, 1), node(0, 0)), PsHint::ghost(true, node(0, 3))];
        set_ps_hints(&mut a.layers[0], &main).unwrap();
        set_ps_hints(&mut a.layers[1], &[PsHint::stem(false, Edge::Value(0.0), Edge::Value(10.0))]).unwrap();
        drop(a);
        for (name, at) in [("Regular", 100.0), ("Bold", 200.0)] {
            Arc::make_mut(&mut f.instances).push(glyphcraft_model::Instance {
                name: name.into(),
                location: PerAxis::as_read(vec![at]),
                ..Default::default()
            });
        }
        f
    }

    #[test]
    fn a_hand_hinted_glyph_follows_its_nodes_into_every_master() {
        let f = hinted();
        let cff = |t: Target| compile(&f, &t, Flavour::Cff, &Options::default()).unwrap();
        for (target, h, v) in [
            (Target::Master("m01".into()), vec![(0, 80), (700, 680)], vec![(60, 560)]),
            (Target::Instance(0), vec![(0, 80), (700, 680)], vec![(60, 560)]),
            (Target::Master("m02".into()), vec![(-10, 80), (720, 700)], vec![(40, 580)]),
            (Target::Instance(1), vec![(-10, 80), (720, 700)], vec![(40, 580)]),
        ] {
            let s = stems(&cff(target.clone()), "A");
            assert_eq!((s.h, s.v, s.masks), (h, v, 0), "{target:?}");
        }
        // Unhinted glyphs stay unhinted.
        let s = stems(&cff(Target::Master("m01".into())), "O");
        assert!(s.h.is_empty() && s.v.is_empty());
    }

    #[test]
    fn an_interpolated_instance_takes_the_main_master_s_hints_at_its_nodes() {
        // The second master's own stem is ignored: the main master's hints follow their nodes
        // to the instance halfway between the boxes.
        let mut f = hinted();
        Arc::make_mut(&mut f.instances).push(glyphcraft_model::Instance {
            name: "Medium".into(),
            location: PerAxis::as_read(vec![150.0]),
            ..Default::default()
        });
        let s = stems(&compile(&f, &Target::Instance(2), Flavour::Cff, &Options::default()).unwrap(), "A");
        assert_eq!((s.h, s.v), (vec![(-5, 80), (710, 690)], vec![(50, 570)]));
    }

    /// `A` on master `m01` with `hints` (numbers only) and one box from 0 to 300 by 0 to 200.
    fn valued(hints: &[PsHint]) -> Compiled {
        let mut f = sample();
        let mut a = f.glyph_mut("A").unwrap();
        a.layers[0].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 300.0, 200.0))];
        set_ps_hints(&mut a.layers[0], hints).unwrap();
        drop(a);
        compile(&f, &Target::Master("m01".into()), Flavour::Cff, &Options::default()).unwrap()
    }

    #[test]
    fn a_hint_beyond_the_charstring_number_range_is_left_out_and_the_others_are_written() {
        let value = |a: f64, b: f64| PsHint::stem(true, Edge::Value(a), Edge::Value(b));
        let out = valued(&[value(0.0, 80.0), value(50_000.0, 50_020.0), value(-20_000.0, 20_000.0), value(1e300, -1e300), value(120.0, 200.0)]);
        let s = stems(&out, "A");
        assert_eq!(s.h, vec![(0, 80), (120, 200)]);
        let dropped = out.warnings.iter().filter(|w| w.contains("glyph `A`") && w.contains("left out")).count();
        assert_eq!(dropped, 3, "{:?}", out.warnings);
    }

    #[test]
    fn stems_beyond_the_charstring_limit_are_cut_before_their_offsets_are_checked() {
        // In source order 60000 comes first and 30000 last, the one cut; without it, 60000 lies
        // more than 32767 above the stem written before it.
        let value = |a: f64, b: f64| PsHint::stem(true, Edge::Value(a), Edge::Value(b));
        let mut hints = vec![value(60_000.0, 60_010.0), value(0.0, 10.0)];
        hints.extend((0..94).map(|k| value(100.0 + 3.0 * f64::from(k), 101.0 + 3.0 * f64::from(k))));
        hints.push(value(30_000.0, 30_010.0));
        let out = valued(&hints);
        let s = stems(&out, "A");
        assert_eq!(s.h.len(), 95);
        assert!(!s.h.iter().any(|(a, _)| *a >= 30_000), "{:?}", s.h.last());
        assert!(out.warnings.iter().any(|w| w.contains("more than the 96")), "{:?}", out.warnings);
        assert!(out.warnings.iter().any(|w| w.contains("PostScript hint 0 lies beyond")), "{:?}", out.warnings);
    }

    #[test]
    fn stems_that_overlap_once_rounded_get_hint_masks() {
        // 0..100.3 and 100.4..200 share the edge 100 once the charstring rounds them.
        let out = valued(&[PsHint::stem(true, Edge::Value(0.0), Edge::Value(100.3)), PsHint::stem(true, Edge::Value(100.4), Edge::Value(200.0))]);
        let s = stems(&out, "A");
        assert_eq!(s.h, vec![(0, 100), (100, 200)]);
        assert!(s.masks >= 2, "one mask per stem along the outline, got {}", s.masks);
    }

    #[test]
    fn family_alignment_zones_become_family_blues() {
        let mut f = sample();
        let zones =
            glyphcraft_model::plist::openstep::parse_value("({pos = 700; size = 12;}, {pos = 0; size = -12;}, {pos = -200; size = -12;})").unwrap();
        param(&mut f, "Family Alignment Zones", zones);
        let d = dicts(&compile_otf(&f).bytes);
        let pairs = |b: &skrifa::raw::ps::hinting::Blues| -> Vec<(i32, i32)> { b.values().iter().map(|(a, b)| (a.to_i32(), b.to_i32())).collect() };
        let family = d.private.iter().find_map(|e| if let Entry::FamilyBlues(b) = e { Some(pairs(b)) } else { None });
        let family_other = d.private.iter().find_map(|e| if let Entry::FamilyOtherBlues(b) = e { Some(pairs(b)) } else { None });
        assert_eq!((family, family_other), (Some(vec![(-12, 0), (700, 712)]), Some(vec![(-212, -200)])));
    }

    /// [`hinted`] with zones and standard stems on both masters, and `I`: a stem from 100 to 180.
    fn to_autohint() -> Font {
        let mut f = hinted();
        let list = |text: &str| glyphcraft_model::plist::openstep::parse_value(text).unwrap();
        for m in 0..2 {
            Arc::make_mut(&mut f.masters)[m].zones =
                vec![glyphcraft_model::AlignmentZone { pos: 0.0, size: -10.0 }, glyphcraft_model::AlignmentZone { pos: 700.0, size: 10.0 }];
            master_param(&mut f, m, "postscriptStemSnapH", list("(80)"));
            master_param(&mut f, m, "postscriptStemSnapV", list("(80)"));
        }
        let mut i = f.glyph_mut("I").unwrap();
        for layer in i.layers.iter_mut() {
            layer.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 180.0, 700.0))];
        }
        drop(i);
        f
    }

    #[test]
    fn autohint_hints_glyphs_without_manual_hints_and_keeps_the_manual_ones() {
        let autohint = Options { hinting: crate::HintingOptions { autohint: true, strip: false }, ..Options::default() };
        let f = to_autohint();
        let out = compile(&f, &Target::Master("m01".into()), Flavour::Cff, &autohint).unwrap();
        let s = stems(&out, "I");
        assert_eq!(s.v, vec![(100, 180)], "the autohinter's stem");
        assert!(!s.h.is_empty(), "ghosts at the zones");
        let a = stems(&out, "A");
        assert_eq!((a.h, a.v), (vec![(0, 80), (700, 680)], vec![(60, 560)]), "manual hints win");
        let off = compile(&f, &Target::Master("m01".into()), Flavour::Cff, &Options::default()).unwrap();
        assert!(stems(&off, "I").v.is_empty(), "autohinting is off by default");

        // Disable autohinting for glyphs, and an instance whose Autohint parameter is off.
        let mut f = to_autohint();
        param(&mut f, "Disable autohinting for glyphs", glyphcraft_model::plist::openstep::parse_value("(I)").unwrap());
        let out = compile(&f, &Target::Master("m01".into()), Flavour::Cff, &autohint).unwrap();
        assert!(stems(&out, "I").v.is_empty() && !stems(&out, "O").h.is_empty());
        let mut f = to_autohint();
        Arc::make_mut(&mut f.instances)[0]
            .params
            .0
            .push(glyphcraft_model::Param::new("Autohint", glyphcraft_model::plist::openstep::parse_value("0").unwrap()));
        let out = compile(&f, &Target::Instance(0), Flavour::Cff, &autohint).unwrap();
        assert!(stems(&out, "I").v.is_empty(), "the instance's Autohint parameter wins");
        let out = compile(&f, &Target::Instance(1), Flavour::Cff, &autohint).unwrap();
        assert_eq!(stems(&out, "I").v, vec![(100, 180)]);
    }

    #[test]
    fn the_autohinter_sees_the_path_as_the_charstring_draws_it() {
        use glyphcraft_cff::PathOp::{CurveTo, LineTo, MoveTo};
        let path = [
            MoveTo((0.4, 0.0)),
            LineTo((10.0, 0.0)),
            LineTo((42.0, 0.0)),                              // joined to the line before
            CurveTo((42.0, 0.0), (42.0, 50.0), (42.0, 50.0)), // handles on its ends: a vertical line
            LineTo((42.0, 50.2)),                             // zero length once rounded: dropped
            LineTo((42.0, 80.0)),                             // not joined across the dropped step
            LineTo((0.0, 80.0)),
        ];
        assert_eq!(
            crate::cff_hints::charstring_path(&path),
            vec![MoveTo((0.0, 0.0)), LineTo((42.0, 0.0)), LineTo((42.0, 50.0)), LineTo((42.0, 80.0)), LineTo((0.0, 80.0))]
        );
    }

    /// A flat curve before a line of its direction is written as a line and stays apart from the
    /// line after it, with Autohint on as without.
    #[test]
    fn autohinting_keeps_a_flat_curve_apart_from_the_line_after_it() {
        use glyphcraft_model::{Node, NodeKind};
        let mut f = to_autohint();
        let n = Node::new;
        let flat = Path::new(
            true,
            vec![
                n(100.0, 0.0, NodeKind::Line),
                n(180.0, 0.0, NodeKind::Line),
                n(180.0, 700.0, NodeKind::Line),
                n(180.0, 700.0, NodeKind::OffCurve),
                n(140.0, 700.0, NodeKind::OffCurve),
                n(140.0, 700.0, NodeKind::Curve),
                n(100.0, 700.0, NodeKind::Line),
            ],
        );
        f.glyph_mut("I").unwrap().layers[0].shapes = vec![Shape::Path(flat)];
        let autohint = Options { hinting: crate::HintingOptions { autohint: true, strip: false }, ..Options::default() };
        let export = |options: &Options| compile(&f, &Target::Master("m01".into()), Flavour::Cff, options).unwrap();
        let (plain, hinted) = (stems(&export(&Options::default()), "I"), stems(&export(&autohint), "I"));
        assert_eq!(hinted.v, vec![(100, 180)]);
        assert!(plain.v.is_empty());
        assert_eq!(hinted.lines, plain.lines, "the same number of lines");
    }

    #[test]
    fn the_autohinter_s_flex_reaches_the_charstring_hints() {
        // A box whose top is a shallow dip of two curves (the port's flex sample).
        use glyphcraft_cff::PathOp::{CurveTo, LineTo, MoveTo};
        let path = [
            MoveTo((0.0, 0.0)),
            LineTo((600.0, 0.0)),
            LineTo((600.0, 100.0)),
            CurveTo((500.0, 95.0), (400.0, 95.0), (300.0, 95.0)),
            CurveTo((200.0, 95.0), (100.0, 95.0), (0.0, 100.0)),
        ];
        let zones = glyphcraft_autohint::ZoneSet {
            blue_values: vec![
                glyphcraft_autohint::Zone { bottom: -10.0, top: 0.0, ..Default::default() },
                glyphcraft_autohint::Zone { bottom: 700.0, top: 710.0, ..Default::default() },
            ],
            blue_fuzz: 1.0,
            ..Default::default()
        };
        let stems = glyphcraft_autohint::StemSet { h: vec![80.0], v: vec![80.0] };
        let dict = glyphcraft_autohint::FdDict::new("t", &zones, &stems, None).unwrap();
        let mut warnings = Vec::new();
        let hints = crate::cff_hints::autohinted("flexdip", &path, &dict, &glyphcraft_autohint::Options::default(), &mut warnings).unwrap();
        assert_eq!(hints.flex, vec![3], "{hints:?} {warnings:?}");
        let no_flex = glyphcraft_autohint::Options { no_flex: true, ..Default::default() };
        let hints = crate::cff_hints::autohinted("flexdip", &path, &dict, &no_flex, &mut warnings);
        assert!(hints.is_none_or(|h| h.flex.is_empty()));
    }

    /// The contours of an opened TrueType font run clockwise around the ink.
    #[test]
    fn a_font_opened_from_truetype_is_autohinted_by_its_ink() {
        use glyphcraft_model::{Node, NodeKind};
        let autohint = Options { hinting: crate::HintingOptions { autohint: true, strip: false }, ..Options::default() };
        let export = |shapes: Vec<Path>, options: &Options| {
            let mut f = to_autohint();
            f.source.format = glyphcraft_model::SourceFormat::Binary;
            let turned = |mut p: Path| {
                p.reverse();
                Shape::Path(p)
            };
            f.glyph_mut("I").unwrap().layers[0].shapes = shapes.into_iter().map(turned).collect();
            compile(&f, &Target::Master("m01".into()), Flavour::Cff, options).unwrap()
        };
        let out = export(vec![Path::rect(100.0, 0.0, 180.0, 700.0)], &autohint);
        assert_eq!(stems(&out, "I").v, vec![(100, 180)]);

        // Two boxes whose stems overlap in height need hint replacement.
        let out = export(vec![Path::rect(0.0, 0.0, 200.0, 80.0), Path::rect(400.0, 40.0, 600.0, 120.0)], &autohint);
        let s = stems(&out, "I");
        assert!(s.h.len() >= 2 && s.masks >= 2, "{s:?} {:?}", out.warnings);

        // A box whose top is a shallow dip of two curves takes flex, with Autohint on and off.
        let n = Node::new;
        let dip = Path::new(
            true,
            vec![
                n(0.0, 0.0, NodeKind::Line),
                n(600.0, 0.0, NodeKind::Line),
                n(600.0, 100.0, NodeKind::Line),
                n(500.0, 95.0, NodeKind::OffCurve),
                n(400.0, 95.0, NodeKind::OffCurve),
                n(300.0, 95.0, NodeKind::Curve),
                n(200.0, 95.0, NodeKind::OffCurve),
                n(100.0, 95.0, NodeKind::OffCurve),
                n(0.0, 100.0, NodeKind::Curve),
            ],
        );
        for options in [&autohint, &Options::default()] {
            let out = export(vec![dip.clone()], options);
            assert!(charstring_has_flex(&out, "I"), "{:?}", out.warnings);
        }
    }

    /// Flex needs no hinting: the exporter adds it wherever the outline qualifies.
    #[test]
    fn a_cupped_serif_exported_with_autohint_off_has_flex() {
        use glyphcraft_model::{Node, NodeKind};
        let mut f = hinted();
        // A box whose top is a shallow dip of two curves (the port's flex sample).
        let line = |x, y| Node::new(x, y, NodeKind::Line);
        let off = |x, y| Node::new(x, y, NodeKind::OffCurve);
        let curve = |x, y| Node::new(x, y, NodeKind::Curve);
        let nodes = vec![
            line(0.0, 0.0),
            line(600.0, 0.0),
            line(600.0, 100.0),
            off(500.0, 95.0),
            off(400.0, 95.0),
            curve(300.0, 95.0),
            off(200.0, 95.0),
            off(100.0, 95.0),
            curve(0.0, 100.0),
        ];
        {
            let mut g = f.glyph_mut("I").unwrap();
            g.layers[0].shapes = vec![Shape::Path(Path::new(true, nodes))];
            g.layers[0].info.hints.clear();
        }
        let off_options = Options::default();
        let out = compile(&f, &Target::Master("m01".into()), Flavour::Cff, &off_options).unwrap();
        let hints = stems(&out, "I");
        assert!(hints.h.is_empty() && hints.v.is_empty(), "no stems without autohinting: {hints:?}");
        assert!(charstring_has_flex(&out, "I"), "the two curves are written as flex");
        assert!(!charstring_has_flex(&out, "A"), "straight lines have none");
        int_param(&mut f, "Export PostScript Hints", 0);
        let out = compile(&f, &Target::Master("m01".into()), Flavour::Cff, &off_options).unwrap();
        assert!(!charstring_has_flex(&out, "I"));
    }

    #[test]
    fn get_hints_from_master_and_export_postscript_hints() {
        let mut f = hinted();
        int_param(&mut f, "Export PostScript Hints", 0);
        let out = compile(&f, &Target::Master("m01".into()), Flavour::Cff, &Options::default()).unwrap();
        let s = stems(&out, "A");
        assert!(s.h.is_empty() && s.v.is_empty(), "Export PostScript Hints off writes none");

        let mut f = hinted();
        Arc::make_mut(&mut f.info).params.0.push(glyphcraft_model::Param::new("Get Hints From Master", PValue::String("Bold".into())));
        let out = compile(&f, &Target::Master("m01".into()), Flavour::Cff, &Options::default()).unwrap();
        let s = stems(&out, "A");
        assert_eq!((s.h, s.v), (vec![], vec![(0, 10)]), "the second master's hints");
    }
}

#[test]
fn variable_pos_values_are_resolved_at_a_static_instance() {
    // featureCode.mm.staticVersusVariable, featureCode.variablePosLowering (static half)
    use glyphcraft_features::evaluate::PairEvaluator;
    use glyphcraft_model::Snippet;
    let mut f = two_masters();
    let code = "pos A V -40 (wght:200) -80;\n#ifndef VARIABLE\npos A T 10 (wght:200) 30;\n#endif";
    Arc::make_mut(&mut f.features).features.push(Snippet { name: "kern".into(), code: code.into(), ..Default::default() });
    Arc::make_mut(&mut f.instances).push(glyphcraft_model::Instance {
        name: "Semibold".into(),
        location: PerAxis::as_read(vec![150.0]),
        ..Default::default()
    });
    Arc::make_mut(&mut f.instances).push(glyphcraft_model::Instance {
        name: "Heavy".into(),
        location: PerAxis::as_read(vec![200.0]),
        ..Default::default()
    });
    for (target, av, at) in [(Target::Master("m01".into()), -40, 10), (Target::Instance(0), -60, 20), (Target::Instance(1), -80, 30)] {
        let out = compile(&f, &target, Flavour::TrueType, &Options::default()).unwrap();
        let eval = PairEvaluator::new(&out.bytes).unwrap();
        let gid = |name: &str| out.glyph_order.iter().position(|n| n == name).unwrap() as u16;
        let dflt = skrifa::raw::types::Tag::new(b"DFLT");
        assert_eq!(eval.value(dflt, gid("A"), gid("V")), av, "{target:?}");
        assert_eq!(eval.value(dflt, gid("A"), gid("T")), at, "{target:?}");
    }
}

/// The bytes of one table of a compiled font.
fn table_bytes(out: &Compiled, tag: &[u8; 4]) -> Option<Vec<u8>> {
    let font = FontRef::new(&out.bytes).unwrap();
    font.table_data(skrifa::raw::types::Tag::new(tag)).map(|d| d.as_bytes().to_vec())
}

#[test]
fn every_other_spelling_compiles_as_the_catalogue_name_does() {
    use glyphcraft_model::param_names::VALUE_PARAM_ALIASES;
    let value = |text: &str| glyphcraft_model::plist::openstep::parse_value(text).unwrap();
    // A font in which each parameter shows: blue values for the hinting numbers, and the other
    // two vertical metrics for the third.
    let base = |tested: &str| {
        let mut f = sample();
        param(&mut f, "postscriptBlueValues", value("(-10, 0, 700, 710)"));
        if tested == "isFixedPitch" {
            // Outside a UFO the short name also sets the advances, which the long one leaves alone.
            f.source.format = glyphcraft_model::SourceFormat::Ufo;
        }
        if tested.starts_with("vheaVert") {
            for other in ["vheaVertAscender", "vheaVertDescender", "vheaVertLineGap"].iter().filter(|n| **n != tested) {
                param(&mut f, other, value("431"));
            }
        }
        f
    };
    for (name, others) in VALUE_PARAM_ALIASES {
        let stated = match *name {
            "blueScale" => "0.05",
            "blueShift" => "3",
            "blueFuzz" => "0",
            "fsType" => "(2)",
            "panose" => "(2, 11, 5, 3, 4, 5, 6, 7, 8, 9)",
            "unicodeRanges" => "(2, 9)",
            "codePageRanges" => "(1251)",
            "isFixedPitch" => "1",
            _ => "913",
        };
        let with = |spelling: &str| {
            let mut f = base(name);
            param(&mut f, spelling, value(stated));
            compile_otf(&f).bytes
        };
        let short = with(name);
        assert_ne!(short, compile_otf(&base(name)).bytes, "{name} shows in the font");
        for other in *others {
            assert_eq!(with(other), short, "{other} reads as {name}");
        }
    }
}

#[test]
fn a_more_specific_level_wins_in_any_spelling() {
    let mut f = sample();
    int_param(&mut f, "typoAscender", 900);
    int_param(&mut f, "openTypeOS2TypoDescender", -100);
    int_param(&mut f, "typoDescender", -300);
    Arc::make_mut(&mut f.instances).push(glyphcraft_model::Instance { name: "Display".into(), ..Default::default() });
    let number = |v: i64| glyphcraft_model::plist::Value::Number(glyphcraft_model::plist::Number::int(v));
    Arc::make_mut(&mut f.instances)[0].params.0.push(glyphcraft_model::Param::new("openTypeOS2TypoAscender", number(950)));
    master_param(&mut f, 0, "openTypeHheaAscender", number(870));
    int_param(&mut f, "hheaAscender", 820);
    let out = compile(&f, &Target::Instance(0), Flavour::TrueType, &Options::default()).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let os2 = font.os2().unwrap();
    assert_eq!(os2.s_typo_ascender(), 950, "the instance's long name over the font's short one");
    assert_eq!(os2.s_typo_descender(), -300, "within one list the short name wins");
    assert_eq!(font.hhea().unwrap().ascender().to_i16(), 870, "the master's long name over the font's short one");
}

#[test]
fn units_per_em_changes_the_declared_value_only() {
    let plain = sample();
    let mut declared = sample();
    int_param(&mut declared, "unitsPerEm", 2048);
    let (before, after) = (compile_sample(&plain), compile_sample(&declared));
    assert_eq!(FontRef::new(&after.bytes).unwrap().head().unwrap().units_per_em(), 2048);
    for tag in [b"hmtx", b"hhea", b"glyf", b"OS/2", b"post"] {
        assert_eq!(table_bytes(&after, tag), table_bytes(&before, tag), "{}", String::from_utf8_lossy(tag));
    }
    // The CFF FontMatrix states it too.
    assert_ne!(table_bytes(&compile_otf(&declared), b"CFF "), table_bytes(&compile_otf(&plain), b"CFF "));

    let mut bad = sample();
    int_param(&mut bad, "unitsPerEm", 8);
    let out = compile_sample(&bad);
    assert_eq!(FontRef::new(&out.bytes).unwrap().head().unwrap().units_per_em(), 1000);
    assert!(out.warnings.iter().any(|w| w.contains("unitsPerEm")), "{:?}", out.warnings);
}

#[test]
fn the_italic_angle_parameter_replaces_the_angle_the_tables_state() {
    let text = |s: &str| glyphcraft_model::plist::Value::String(glyphcraft_model::plist::Str::new(s));
    let mut f = sample();
    param(&mut f, "italicAngle", text("9"));
    let out = compile_sample(&f);
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(font.post().unwrap().italic_angle().to_f64(), -9.0);
    assert_eq!(font.hhea().unwrap().caret_slope_run(), 158);
    let os2 = font.os2().unwrap();
    assert_eq!((os2.y_subscript_x_offset(), os2.y_superscript_x_offset()), (-12, 55));
    assert_eq!(table_bytes(&out, b"glyf"), table_bytes(&compile_sample(&sample()), b"glyf"), "outlines are not slanted");
    assert_ne!(table_bytes(&compile_otf(&f), b"CFF "), table_bytes(&compile_otf(&sample()), b"CFF "));

    // An entry for one script does not reach the tables, nor take the place of the plain one.
    let mut scripted = sample();
    param(&mut scripted, "italicAngle", text("5"));
    master_param(&mut scripted, 0, "italicAngle", text("cyrillic: 9"));
    let out = compile_sample(&scripted);
    assert_eq!(FontRef::new(&out.bytes).unwrap().post().unwrap().italic_angle().to_f64(), -5.0);

    let mut bad = sample();
    param(&mut bad, "italicAngle", text("95"));
    let out = compile_sample(&bad);
    assert_eq!(FontRef::new(&out.bytes).unwrap().post().unwrap().italic_angle().to_f64(), 0.0);
    assert!(out.warnings.iter().any(|w| w.contains("italicAngle")), "{:?}", out.warnings);
}

/// A corner that cannot be fitted is named in the export's warnings, and the cap beside it is
/// still in the outline.
#[test]
fn one_bad_corner_leaves_the_cap_in_the_export() {
    use glyphcraft_model::Anchor;
    use glyphcraft_model::attach::CapHint;
    use glyphcraft_model::corner::CornerHint;
    let mut f = Font::new("Half Sans");
    let n = |x, y| Node::new(x, y, NodeKind::Line);
    for (name, anchors, nodes) in [
        ("_cap.flag", vec![Anchor::new("origin", 0.0, 0.0)], vec![n(0.0, 20.0), n(-40.0, -30.0), n(100.0, -30.0), n(100.0, 20.0)]),
        ("_corner.dot", vec![], vec![n(0.0, 50.0)]),
    ] {
        let mut g = Glyph::new(name);
        let mut l = Layer::new("m01", 100.0);
        l.shapes.push(path(false, nodes));
        l.anchors = anchors;
        g.layers.push(l);
        f.glyphs.push(g);
    }
    {
        let mut i = f.glyph_mut("I").unwrap();
        i.layers[0].shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 180.0, 700.0))];
        i.layers[0].info.hints =
            vec![CornerHint::new("_corner.dot", 0, 3).to_hint(), CapHint { fit: true, ..CapHint::new("_cap.flag", 0, 1) }.to_hint()];
    }
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert!(out.warnings.iter().any(|w| w.contains("was not fitted") && w.contains("_corner.dot")), "{:?}", out.warnings);
    let font = FontRef::new(&out.bytes).unwrap();
    let points: Vec<(f32, f32)> = drawn(&font, gid_of(&out, "I")).concat();
    assert!(points.contains(&(212.0, 730.0)) && points.contains(&(100.0, 0.0)), "{points:?}");
}
