#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
//! Behaviour tests of the variable compile on fonts built in code. The divergent kerning groups
//! and their kerning are the fixture of fontc's `divergent_kern_groups_resolved_against_each_master`
//! (`fontc/src/lib.rs`, Apache-2.0, see `NOTICE`), as is the case of the kernless master.

use std::sync::Arc;

use glyphcraft_model::{
    Axis, Component, Font, Glyph, GlyphTable, Hoi, HoiAxis, HoiCenter, HoiCurve, HoiDirection, HoiTiming, Instance, Layer, Master, Node, NodeKind,
    Param, Path, PerAxis, Rare, Shape, Transform,
};
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::types::GlyphId;
use skrifa::{FontRef, MetadataProvider};

use super::*;

mod feature_axes;
mod interpolatable;
mod left_out;
mod locations;
mod strokes;
mod super_smooth;
mod threads;

fn rect(w: f64) -> Shape {
    Shape::Path(Path::rect(0.0, 0.0, w, 700.0))
}

/// A closed bowl with two cubic segments, `w` units wide.
fn bowl(w: f64) -> Shape {
    let n = |x: f64, y: f64, kind| Node::new(x, y, kind);
    Shape::Path(Path::new(
        true,
        vec![
            n(0.0, 0.0, NodeKind::Line),
            n(0.0, 400.0, NodeKind::OffCurve),
            n(w * 0.2, 700.0, NodeKind::OffCurve),
            n(w, 700.0, NodeKind::Curve),
            n(w, 300.0, NodeKind::OffCurve),
            n(w * 0.8, 0.0, NodeKind::OffCurve),
            n(w * 0.5, 0.0, NodeKind::Curve),
        ],
    ))
}

fn layer(master: &str, width: f64, shapes: Vec<Shape>) -> Layer {
    let mut l = Layer::new(master, width);
    l.id = master.into();
    l.shapes = shapes;
    l
}

fn glyph(name: &str, unicode: u32, layers: Vec<Layer>) -> Glyph {
    let mut g = Glyph::new(name);
    g.unicodes = vec![unicode];
    g.layers = layers;
    g
}

fn scaled(base: &str, s: f64) -> Shape {
    Shape::Component(Component {
        glyph: base.into(),
        transform: Transform::Decomposed { pos: (0.0, 0.0), scale: (s, s), angle: 0.0, slant: (0.0, 0.0) },
        ..Component::new(base, 0.0, 0.0)
    })
}

/// Thin (wght 100) and Black (900), with:
/// - `a`: a rectangle 100 or 300 wide, advances 300 and 500;
/// - `o`: a cubic bowl;
/// - `b`: like `a`, with an intermediate layer at 500 that is 250 wide;
/// - `c`: `a` scaled by 1 in Thin and 1.5 in Black;
/// - `d`: `a` moved by 0 or 50;
/// - `e`: only in Thin.
fn two_masters() -> Font {
    let mut f = Font::new("Var Test");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..Master::default() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    let mut brace = layer("thin", 450.0, vec![rect(250.0)]);
    brace.id = "brace".into();
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    let glyphs = vec![
        glyph("a", 0x61, vec![layer("thin", 300.0, vec![rect(100.0)]), layer("black", 500.0, vec![rect(300.0)])]),
        glyph("o", 0x6F, vec![layer("thin", 300.0, vec![bowl(200.0)]), layer("black", 700.0, vec![bowl(600.0)])]),
        glyph("b", 0x62, vec![layer("thin", 300.0, vec![rect(100.0)]), layer("black", 500.0, vec![rect(300.0)]), brace]),
        glyph("c", 0x63, vec![layer("thin", 300.0, vec![scaled("a", 1.0)]), layer("black", 500.0, vec![scaled("a", 1.5)])]),
        glyph(
            "d",
            0x64,
            vec![
                layer("thin", 300.0, vec![Shape::Component(Component::new("a", 0.0, 0.0))]),
                layer("black", 500.0, vec![Shape::Component(Component::new("a", 50.0, 0.0))]),
            ],
        ),
        glyph("e", 0x65, vec![layer("thin", 300.0, vec![rect(120.0)])]),
    ];
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

fn build(font: &Font, setting: Option<usize>) -> VariableFont {
    compile_variable(font, setting, &Options::default(), &VariableOptions::default()).unwrap()
}

#[derive(Default)]
struct Bounds(Option<(f32, f32, f32, f32)>);

impl Bounds {
    fn add(&mut self, x: f32, y: f32) {
        self.0 = Some(match self.0 {
            None => (x, y, x, y),
            Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x), d.max(y)),
        });
    }
}

impl OutlinePen for Bounds {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add(x, y);
    }
    fn quad_to(&mut self, _: f32, _: f32, x: f32, y: f32) {
        self.add(x, y);
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, x: f32, y: f32) {
        self.add(x, y);
    }
    fn close(&mut self) {}
}

/// The on-curve bounds and the advance of `name` at `wght` (and `CPHT` when given).
fn at(v: &VariableFont, name: &str, coords: &[(&str, f32)]) -> ((f32, f32, f32, f32), f32) {
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gid = GlyphId::new(v.compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
    let location = font.axes().location(coords.iter().copied());
    let mut pen = Bounds::default();
    font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut pen).unwrap();
    let advance = font.glyph_metrics(Size::unscaled(), &location).advance_width(gid).unwrap();
    (pen.0.unwrap_or_default(), advance)
}

/// The tables are added once: a second pass would find them there and say they were left out.
#[test]
fn kept_tables_pass_through_a_variable_font_without_a_warning() {
    let mut f = two_masters();
    let order = build(&f, None).compiled.glyph_order;
    crate::extras::store_tables(&mut f, &[(Tag::new(b"JSTF"), b"JSTF table bytes".as_slice())], &order);
    let options = Options { pass_through_tables: true, ..Options::default() };
    let out = compile_variable(&f, None, &options, &VariableOptions::default()).unwrap().compiled;
    assert_eq!(FontRef::new(&out.bytes).unwrap().table_data(Tag::new(b"JSTF")).unwrap().as_bytes(), b"JSTF table bytes");
    assert!(!out.warnings.iter().any(|w| w.contains("JSTF")), "{:?}", out.warnings);
}

/// Widths by size belong to the drawing at the opened font's default location: the variable font and its origin master
/// take them, no other master does.
#[test]
fn kept_device_tables_go_only_into_a_build_of_the_master_they_were_made_for() {
    let mut f = two_masters();
    // It has no layer for the other master.
    f.glyphs.remove("e");
    for origin in ["thin", "black"] {
        Arc::make_mut(&mut f.info).params.set("Variable Font Origin", glyphcraft_model::plist::Value::String(origin.into()));
        let order = build(&f, None).compiled.glyph_order;
        let bytes = b"twenty bytes of table".as_slice();
        crate::extras::store_tables(&mut f, &[b"hdmx", b"JSTF"].map(|t| (Tag::new(t), bytes)), &order);
        let options = Options { pass_through_tables: true, remove_overlap: false, ..Options::default() };
        let kept = |out: &crate::Compiled| {
            let font = FontRef::new(&out.bytes).unwrap();
            [b"hdmx", b"JSTF"].map(|t| font.table_data(Tag::new(t)).is_some())
        };
        assert_eq!(kept(&compile_variable(&f, None, &options, &VariableOptions::default()).unwrap().compiled), [true, true], "{origin}");
        for master in ["thin", "black"] {
            let target = Target::Master(master.into());
            let out = crate::compile(&f, &target, crate::Flavour::TrueType, &options).unwrap();
            assert_eq!(kept(&out), [master == origin, true], "{master} of a font opened with {origin}");
            assert_eq!(out.warnings.iter().any(|w| w.contains("hdmx") && w.contains("another master")), master != origin, "{:?}", out.warnings);
            let planned = crate::plan::plan(&f, &target, crate::Flavour::TrueType, &options).unwrap();
            assert_eq!(planned.tables.iter().any(|t| t == "hdmx"), master == origin, "the plan says what the build does");
        }
    }
}

#[test]
fn two_masters_vary_outlines_and_advances() {
    let v = build(&two_masters(), None);
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let axis = font.fvar().unwrap().axes().unwrap()[0];
    assert_eq!((axis.min_value().to_f64(), axis.default_value().to_f64(), axis.max_value().to_f64()), (100.0, 100.0, 900.0));
    assert!(font.gvar().is_ok() && font.hvar().is_ok());
    assert_eq!(at(&v, "a", &[("wght", 100.0)]), ((0.0, 0.0, 100.0, 700.0), 300.0));
    assert_eq!(at(&v, "a", &[("wght", 900.0)]), ((0.0, 0.0, 300.0, 700.0), 500.0));
    assert_eq!(at(&v, "a", &[("wght", 500.0)]), ((0.0, 0.0, 200.0, 700.0), 400.0));
    // The bowl's ends follow both masters: its curves were converted with the same points.
    assert_eq!(at(&v, "o", &[("wght", 900.0)]).0.2, 600.0);
    assert_eq!(at(&v, "o", &[("wght", 100.0)]).0.2, 200.0);
    // A glyph with no Black layer does not vary.
    assert_eq!(at(&v, "e", &[("wght", 900.0)]), ((0.0, 0.0, 120.0, 700.0), 300.0));
    assert!(v.compiled.warnings.iter().all(|w| !w.contains("`e`")), "{:?}", v.compiled.warnings);
}

/// `a` in Thin (100), Regular (400) and Black (900), a path 100, 220 and 300 wide drawn by `nodes`, whose list is turned so
/// that it begins `turns` nodes before the first one; and the instance Half at 650.
fn listed(closed: bool, nodes: &dyn Fn(f64) -> Vec<Node>, turns: [usize; 3]) -> Font {
    let mut f = two_masters();
    Arc::make_mut(&mut f.masters)
        .insert(1, Master { id: "regular".into(), name: "Regular".into(), location: PerAxis::as_read(vec![400.0]), ..Master::default() });
    Arc::make_mut(&mut f.instances).push(Instance { name: "Half".into(), location: PerAxis::as_read(vec![650.0]), ..Instance::default() });
    let drawn = |(master, (width, turn)): (&str, (f64, usize))| {
        let mut list = nodes(width);
        list.rotate_right(turn);
        layer(master, width + 200.0, vec![Shape::Path(Path::new(closed, list))])
    };
    let layers = ["thin", "regular", "black"].into_iter().zip([100.0, 220.0, 300.0].into_iter().zip(turns)).map(drawn).collect();
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph("a", 0x61, layers))]);
    f
}

fn blends(f: &Font) -> bool {
    let space = glyphcraft_interp::Designspace::new(f).unwrap();
    let sources = glyphcraft_interp::GlyphSources::of(f, &space, "a").unwrap();
    glyphcraft_interp::compat::check_glyph(f, &sources, &glyphcraft_interp::compat::scope(f, &space)).ok
}

/// The nodes of `a` in the instance Half, from the path's start node on.
fn halfway(f: &Font) -> Vec<(f64, f64, NodeKind)> {
    let instance = glyphcraft_interp::instance::instance_font(f, 0, &glyphcraft_interp::InterpOptions::default()).unwrap();
    let Shape::Path(p) = &instance.glyph("a").unwrap().layers[0].shapes[0] else { panic!("a path") };
    p.from_start().map(|n| ((n.x * 1e6).round() / 1e6, (n.y * 1e6).round() / 1e6, n.kind)).collect()
}

fn table(bytes: &[u8], tag: &[u8; 4]) -> Vec<u8> {
    FontRef::new(bytes).unwrap().table_data(Tag::new(tag)).unwrap().as_bytes().to_vec()
}

/// A UFO may list the off-curve points of a contour's last segment at the end or, in part or whole, before the first
/// on-curve point. The contour is the same, so nothing that blends masters may tell the lists apart.
#[test]
fn a_contour_blends_from_its_first_on_curve_point_wherever_the_lists_begin() {
    // The two handles at the end belong to the segment that ends at the first node.
    let hook = |kind: NodeKind| {
        move |w: f64| {
            let n = |x: f64, y: f64, kind| Node::new(x, y, kind);
            let handles = [n(-w / 2.0, 500.0, NodeKind::OffCurve), n(-w / 4.0, 200.0, NodeKind::OffCurve)];
            let corners = [n(0.0, 0.0, kind), n(w, 0.0, NodeKind::Line), n(w, 700.0, NodeKind::Line), n(0.0, 700.0, NodeKind::Line)];
            corners.into_iter().chain(handles).collect::<Vec<Node>>()
        }
    };
    for kind in [NodeKind::Curve, NodeKind::QCurve] {
        let nodes = hook(kind);
        let plain = listed(true, &nodes, [0; 3]);
        let target = glyphcraft_model::Target::Instance(0);
        let instance = |f: &Font| table(&crate::compile(f, &target, Flavour::TrueType, &Options::default()).unwrap().bytes, b"glyf");
        assert!(blends(&plain));
        assert_eq!(halfway(&plain)[1], (260.0, 0.0, NodeKind::Line));
        assert_eq!(at(&build(&plain, None), "a", &[("wght", 900.0)]).0.2, 300.0);
        for turns in [[0, 1, 2], [1, 2, 0], [2, 0, 1], [2, 2, 2], [0, 0, 1]] {
            let turned = listed(true, &nodes, turns);
            let what = format!("{kind:?} {turns:?}");
            assert!(blends(&turned), "{what}");
            assert_eq!(halfway(&turned), halfway(&plain), "{what}");
            assert_eq!(instance(&turned), instance(&plain), "{what}");
            let (a, b) = (build(&turned, None).compiled.bytes, build(&plain, None).compiled.bytes);
            assert_eq!((table(&a, b"glyf"), table(&a, b"gvar")), (table(&b, b"glyf"), table(&b, b"gvar")), "{what}");
            let (a, b) = (build_cff2(&turned, None).compiled.bytes, build_cff2(&plain, None).compiled.bytes);
            assert_eq!(table(&a, b"CFF2"), table(&b, b"CFF2"), "{what}");
        }
    }

    // A contour of off-curve points alone has no point to begin at: its lists are taken as they are.
    let ring = |w: f64| [(0.0, 0.0), (w, 0.0), (w, 700.0), (0.0, 700.0)].map(|(x, y)| Node::new(x, y, NodeKind::OffCurve)).to_vec();
    assert_eq!(halfway(&listed(true, &ring, [0; 3]))[0], (0.0, 0.0, NodeKind::OffCurve));
    let turned = listed(true, &ring, [0, 1, 0]);
    assert!(blends(&turned));
    assert_eq!(halfway(&turned)[0], (0.0, 350.0, NodeKind::OffCurve), "between (0, 700) and (0, 0)");

    // An open path begins where its list begins.
    let open = |w: f64| {
        let n = |x: f64, y: f64, kind| Node::new(x, y, kind);
        let handles = [n(0.0, 300.0, NodeKind::OffCurve), n(w, 500.0, NodeKind::OffCurve)];
        [n(w, 700.0, NodeKind::Curve), n(w, 0.0, NodeKind::Line), n(0.0, 0.0, NodeKind::Line)].into_iter().chain(handles).collect::<Vec<Node>>()
    };
    assert!(blends(&listed(false, &open, [2; 3])));
    assert!(!blends(&listed(false, &open, [0, 2, 0])));
}

#[test]
fn an_intermediate_layer_is_a_source_of_its_own_glyph_only() {
    let v = build(&two_masters(), None);
    assert_eq!(at(&v, "b", &[("wght", 500.0)]), ((0.0, 0.0, 250.0, 700.0), 450.0));
    assert_eq!(at(&v, "a", &[("wght", 500.0)]).0.2, 200.0);
    assert_eq!(at(&v, "b", &[("wght", 900.0)]).0.2, 300.0);
}

#[test]
fn inactive_sources_are_left_out_of_their_glyph_and_of_its_composites() {
    let mut f = two_masters();
    for (name, id) in [("a", "black"), ("b", "brace")] {
        let mut g = f.glyph_mut(name).unwrap();
        let layer = g.layers.iter_mut().find(|l| l.id == id).unwrap();
        glyphcraft_interp::sources::set_inactive(layer, true);
    }
    let v = build(&f, None);
    assert_eq!(at(&v, "a", &[("wght", 900.0)]), ((0.0, 0.0, 100.0, 700.0), 300.0), "only Thin is left");
    assert_eq!(at(&v, "b", &[("wght", 500.0)]).0.2, 200.0, "halfway between the masters");
    // The decomposed composite draws `a` as it interpolates, not its inactive Black drawing.
    assert_eq!(at(&v, "c", &[("wght", 900.0)]).0, (0.0, 0.0, 150.0, 1050.0));

    std::sync::Arc::make_mut(&mut f.instances).push(Instance {
        name: "Black".into(),
        location: PerAxis::as_read(vec![900.0]),
        ..Instance::default()
    });
    assert_eq!(crate::needs_instance_font(&f, &glyphcraft_model::Target::Instance(0)), Some(0), "an instance at the master interpolates too");
}

#[test]
fn composites_keep_moving_components_and_decompose_scaled_ones() {
    let v = build(&two_masters(), None);
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let glyf = font.glyf().unwrap();
    let loca = font.loca(None).unwrap();
    let kind = |name: &str| {
        let gid = GlyphId::new(v.compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
        match loca.get_glyf(gid, &glyf).unwrap() {
            Some(skrifa::raw::tables::glyf::Glyph::Composite(_)) => "composite",
            Some(skrifa::raw::tables::glyf::Glyph::Simple(_)) => "simple",
            None => "empty",
        }
    };
    assert_eq!(kind("d"), "composite");
    assert_eq!(kind("c"), "simple");
    assert_eq!(at(&v, "d", &[("wght", 500.0)]).0, (25.0, 0.0, 225.0, 700.0));
    assert_eq!(at(&v, "c", &[("wght", 900.0)]).0, (0.0, 0.0, 450.0, 1050.0));
}

#[test]
fn incompatible_glyphs_block_the_export() {
    let mut f = two_masters();
    f.glyph_mut("a").unwrap().layers[1].shapes.push(rect(10.0));
    let err = compile_variable(&f, None, &Options::default(), &VariableOptions::default()).unwrap_err();
    assert!(err.to_string().contains("do not match") && err.to_string().contains('a'), "{err}");
}

/// The compatibility gate checks the glyphs the export holds after Export, Keep and Remove Glyphs.
#[test]
fn incompatible_glyph_gate_uses_the_exported_glyph_set() {
    let names = |items: &[&str]| {
        glyphcraft_model::plist::Value::Array(glyphcraft_model::plist::Array {
            items: items.iter().map(|s| glyphcraft_model::plist::Value::String((*s).into())).collect(),
            ..Default::default()
        })
    };
    let set = |f: &mut Font, name: &str, items: &[&str]| Arc::make_mut(&mut f.info).params.0.push(Param::new(name, names(items)));
    let refused = |f: &Font| compile_variable(f, None, &Options::default(), &VariableOptions::default()).err().map(|e| e.to_string());
    let mut f = two_masters();
    f.glyph_mut("o").unwrap().layers[1].shapes.push(rect(10.0));

    let mut removed = f.clone();
    set(&mut removed, "Remove Glyphs", &["o"]);
    let v = build(&removed, None);
    assert!(FontRef::new(&v.compiled.bytes).unwrap().charmap().map(u32::from('o')).is_none(), "o is left out");
    assert!(incompatible_glyphs(&removed, None).unwrap().is_empty());

    let mut kept = f.clone();
    set(&mut kept, "Keep Glyphs", &["o", "a"]);
    let err = refused(&kept).expect("a kept incompatible glyph is refused");
    assert!(err.contains("do not match") && err.contains('o'), "{err}");

    let mut added = f;
    added.glyph_mut("o").unwrap().export = false;
    assert!(refused(&added).is_none(), "a glyph that does not export is not checked");
    set(&mut added, "Export Glyphs", &["o"]);
    let err = refused(&added).expect("a glyph Export Glyphs adds is checked");
    assert!(err.contains("do not match") && err.contains('o'), "{err}");
    assert_eq!(incompatible_glyphs(&added, None).unwrap().first().map(|(g, _)| g.as_str()), Some("o"));
}

/// The check of an export says that a variable font is too large, with `.notdef` counted and Remove Glyphs applied.
#[test]
fn a_variable_font_of_more_glyphs_than_one_file_holds_is_told_before_the_export() {
    let mut f = two_masters();
    let masters: Vec<String> = f.masters.iter().map(|m| m.id.clone()).collect();
    let filler = |i: usize| Glyph { layers: masters.iter().map(|m| Layer::new(m, 500.0)).collect(), ..Glyph::new(format!("x{i}")) };
    let (there, notdef) = (f.glyphs.len(), usize::from(f.glyph(crate::order::NOTDEF).is_none()));
    for i in there..crate::MAX_FONT_GLYPHS - notdef {
        f.glyphs.push(filler(i));
    }
    assert!(fits_in_one_file(&f, None).is_ok());
    f.glyphs.push(filler(0));
    let told = fits_in_one_file(&f, None).unwrap_err();
    assert!(matches!(told, CompileError::TooManyGlyphs(n) if n == crate::MAX_FONT_GLYPHS + 1), "{told}");
    let list = glyphcraft_model::plist::Array { items: vec![glyphcraft_model::plist::Value::String("x0".into())], ..Default::default() };
    Arc::make_mut(&mut f.info).params.0.push(Param::new("Remove Glyphs", glyphcraft_model::plist::Value::Array(list)));
    assert!(fits_in_one_file(&f, None).is_ok());
}

/// Anchors that differ in a glyph that is only drawn in others stop nothing; outlines that differ do.
#[test]
fn the_gate_compares_the_outlines_of_a_component_that_does_not_export() {
    let mut f = two_masters();
    f.glyph_mut("o").unwrap().export = false;
    for l in &mut f.glyph_mut("d").unwrap().layers {
        l.shapes = vec![Shape::Component(Component::new("o", 0.0, 0.0))];
    }
    f.glyph_mut("o").unwrap().layers[0].anchors.push(glyphcraft_model::Anchor::new("top", 100.0, 700.0));
    build(&f, None);
    f.glyph_mut("o").unwrap().layers[1].shapes.push(rect(10.0));
    let err = compile_variable(&f, None, &Options::default(), &VariableOptions::default()).unwrap_err();
    assert!(matches!(&err, CompileError::Incompatible(names) if names == "o (left out, but d is built from it)"), "{err}");
}

#[test]
fn advance_deltas_past_16_bits_are_refused() {
    let mut f = two_masters();
    f.glyph_mut("a").unwrap().layers[1].width = 50_000.0;
    let err = compile_variable(&f, None, &Options::default(), &VariableOptions::default()).unwrap_err().to_string();
    assert!(err.contains("`a`") && err.contains("does not fit"), "{err}");
}

/// [`two_masters`] with a third master Regular at 400 and two variable font settings, the second
/// disabling Black.
fn with_settings() -> Font {
    let mut f = two_masters();
    Arc::make_mut(&mut f.masters)
        .insert(1, Master { id: "regular".into(), name: "Regular".into(), location: PerAxis::as_read(vec![400.0]), ..Master::default() });
    for i in 0..f.glyphs.len() {
        let mut g = f.glyphs.get_mut_at(i).unwrap();
        if let Some(thin) = g.layers.iter().find(|l| l.id == "thin").cloned()
            && let Some(black) = g.layers.iter().find(|l| l.id == "black").cloned()
        {
            let mut mid = black;
            mid.id = "regular".into();
            mid.master = "regular".into();
            mid.width = (mid.width + thin.width) / 2.0;
            g.layers.push(mid);
        }
    }
    f.glyph_mut("e").unwrap().layers.retain(|l| l.id == "thin");
    let setting = |name: &str| Instance { name: name.into(), kind: Some("variable".into()), ..Instance::default() };
    let mut reduced = setting("Reduced");
    reduced.params.0.push(Param::new("Disable Masters", glyphcraft_model::plist::Value::String("Black".into())));
    f.instances = Arc::new(vec![setting("Full"), reduced]);
    f
}

/// A mapped family without a master at an end of its axis gives the font of a family that never had that master: the ends, the
/// map, the outlines, advances, metrics, kerning, `STAT` and the alternate layers.
#[test]
fn a_font_without_an_end_master_is_that_of_a_family_without_it() {
    use glyphcraft_model::plist::{Number, Value};
    const MAP: &[(f64, f64)] = &[(200.0, 100.0), (350.0, 250.0), (400.0, 400.0), (700.0, 900.0)];
    let family = |gone: &str, map: &[(f64, f64)], alternates: Option<glyphcraft_model::AxisRule>| {
        let mut f = with_settings();
        f.glyphs.remove("e");
        let info = Arc::make_mut(&mut f.info);
        info.params = glyphcraft_interp::params::set_axis_mappings(&info.params, "wght", map).unwrap();
        for (m, ascender) in Arc::make_mut(&mut f.masters).iter_mut().zip([700, 720, 800]) {
            m.params.0.push(Param::new("typoAscender", Value::Number(Number::int(ascender))));
        }
        for (master, value) in [("thin", -10.0), ("regular", -40.0), ("black", -90.0)] {
            Arc::make_mut(&mut f.kerning).ltr.set(master, "a", "o", value);
        }
        if let Some(rule) = alternates {
            let mut a = f.glyph_mut("a").unwrap();
            for (master, w) in [("thin", 150.0), ("regular", 250.0), ("black", 350.0)] {
                let mut alt = layer(master, 300.0, vec![rect(w)]);
                alt.id = format!("{master}-alt");
                alt.info.attrs.axis_rules = PerAxis::as_read(vec![rule]);
                a.layers.push(alt);
            }
        }
        let style = |name: &str, at: f64| Instance { name: name.into(), location: PerAxis::as_read(vec![at]), ..Instance::default() };
        let mut setting = Instance { name: "Part".into(), kind: Some("variable".into()), ..Instance::default() };
        setting.params.0.push(Param::new("Disable Masters", Value::String(gone.into())));
        let styles = [style("Thin", 100.0), style("Light", 250.0), style("Regular", 400.0), style("Semi", 650.0), style("Black", 900.0)];
        f.instances = Arc::new([setting].into_iter().chain(styles).collect());
        f
    };
    let rule = |min: Option<f64>, max: Option<f64>| Some(glyphcraft_model::AxisRule { min, max });
    type Case<'a> = (&'a str, &'a [(f64, f64)], Option<glyphcraft_model::AxisRule>, [f64; 3], &'a [(&'a str, f32)]);
    // The master left out, the map up to the others, alternate layers past them, and what `fvar` has.
    let cases: [Case; 2] = [
        ("thin", &MAP[2..], rule(None, Some(200.0)), [400.0, 400.0, 700.0], &[("Regular", 400.0), ("Semi", 550.0), ("Black", 700.0)]),
        ("black", &MAP[..3], rule(Some(800.0), None), [200.0, 200.0, 400.0], &[("Thin", 200.0), ("Light", 350.0), ("Regular", 400.0)]),
    ];
    for (gone, map, alternates, range, styles) in cases {
        let v = build(&family(gone, MAP, alternates), Some(0));
        let mut never = family(gone, map, None);
        Arc::make_mut(&mut never.masters).retain(|m| m.id != gone);
        for i in 0..never.glyphs.len() {
            never.glyphs.get_mut_at(i).unwrap().layers.retain(|l| l.master != gone);
        }
        let never = build(&never, Some(0));

        let font = FontRef::new(&v.compiled.bytes).unwrap();
        let axis = font.fvar().unwrap().axes().unwrap()[0];
        assert_eq!([axis.min_value(), axis.default_value(), axis.max_value()].map(|x| x.to_f64()), range, "without {gone}");
        let named: Vec<(String, f32)> = font
            .named_instances()
            .iter()
            .map(|i| (name_text(&v.compiled.bytes, i.subfamily_name_id()).unwrap(), i.user_coords().next().unwrap()))
            .collect();
        assert_eq!(named.iter().map(|(n, at)| (n.as_str(), *at)).collect::<Vec<_>>(), styles, "without {gone}");
        assert_eq!(v.compiled.glyph_order, never.compiled.glyph_order, "without {gone}");
        let other = FontRef::new(&never.compiled.bytes).unwrap();
        for tag in [b"fvar", b"avar", b"glyf", b"gvar", b"hmtx", b"HVAR", b"MVAR", b"GPOS", b"GSUB", b"STAT"] {
            let table = |f: &FontRef| f.table_data(Tag::new(tag)).map(|d| d.as_bytes().to_vec());
            assert_eq!(table(&font), table(&other), "{} without {gone}", String::from_utf8_lossy(tag));
        }
        assert!([b"HVAR", b"MVAR", b"GPOS"].iter().all(|tag| font.table_data(Tag::new(tag)).is_some()), "without {gone}");
    }
}

/// Where the default stands at the end of the axis, a place just past it still has a normalized value above -1. An intermediate
/// layer there is left out with a note, as one further out is.
#[test]
fn an_intermediate_layer_just_past_an_end_without_its_master_is_left_out() {
    let family = |brace: Option<f64>| {
        let mut f = with_settings();
        f.glyphs.remove("e");
        let setting = Arc::make_mut(&mut f.instances).get_mut(1).unwrap();
        setting.params = Default::default();
        setting.params.0.push(Param::new("Disable Masters", glyphcraft_model::plist::Value::String("Thin".into())));
        if let Some(at) = brace {
            let mut a = f.glyph_mut("a").unwrap();
            let mut layer = a.layers.iter().find(|l| l.id == "regular").unwrap().clone();
            layer.id = "past".into();
            layer.width += 40.0;
            layer.info.attrs.coordinates = PerAxis::as_read(vec![Some(at)]);
            a.layers.push(layer);
        }
        build(&f, Some(1))
    };
    let without = family(None);
    let table = |v: &VariableFont, tag: &[u8; 4]| FontRef::new(&v.compiled.bytes).unwrap().table_data(Tag::new(tag)).map(|d| d.as_bytes().to_vec());
    for at in [350.0, -200.0] {
        let v = family(Some(at));
        assert!(v.compiled.warnings.iter().any(|w| w.contains("lie outside the axes")), "{at}: {:?}", v.compiled.warnings);
        for tag in [b"gvar", b"HVAR"] {
            assert_eq!(table(&v, tag), table(&without, tag), "{at}");
        }
    }
}

/// An intermediate layer on an axis that goes with the master left out is no source: not at the place it has on the axes that
/// stay, where it would be drawn for another style or stand on a master.
#[test]
fn an_intermediate_layer_on_an_axis_that_goes_is_left_out() {
    let family = |brace: Option<[f64; 2]>| {
        let mut f = with_settings();
        f.axes.edit().push(Axis { name: "Width".into(), tag: "wdth".into(), ..Axis::default() });
        let masters = Arc::make_mut(&mut f.masters);
        for (m, weight) in masters.iter_mut().zip([100.0, 400.0, 900.0]) {
            m.location = PerAxis::as_read(vec![weight, 100.0]);
        }
        masters.push(Master { id: "wide".into(), name: "Wide".into(), location: PerAxis::as_read(vec![100.0, 150.0]), ..Master::default() });
        let setting = Arc::make_mut(&mut f.instances).get_mut(1).unwrap();
        setting.params = Default::default();
        setting.params.0.push(Param::new("Disable Masters", glyphcraft_model::plist::Value::String("Wide".into())));
        if let Some(at) = brace {
            let mut a = f.glyph_mut("a").unwrap();
            let mut layer = a.layers.iter().find(|l| l.id == "thin").unwrap().clone();
            layer.id = "wider".into();
            layer.width += 40.0;
            layer.info.attrs.coordinates = PerAxis::as_read(at.map(Some).to_vec());
            a.layers.push(layer);
        }
        build(&f, Some(1))
    };
    let without = family(None);
    let table = |v: &VariableFont, tag: &[u8; 4]| FontRef::new(&v.compiled.bytes).unwrap().table_data(Tag::new(tag)).map(|d| d.as_bytes().to_vec());
    assert!(!without.compiled.warnings.iter().any(|w| w.contains("intermediate layer")), "{:?}", without.compiled.warnings);
    for at in [[100.0, 150.0], [250.0, 150.0]] {
        let v = family(Some(at));
        assert!(v.compiled.warnings.iter().any(|w| w.starts_with("1 intermediate layer stands")), "{at:?}: {:?}", v.compiled.warnings);
        for tag in [b"fvar", b"gvar", b"HVAR"] {
            assert_eq!(table(&v, tag), table(&without, tag), "{at:?}");
        }
    }
}

/// A rule of a designspace stays when a setting leaves out the only master away from the origin on an axis, with a condition
/// on that axis that holds there. One that does not hold there goes.
#[test]
fn a_designspace_rule_stays_when_one_of_its_axes_goes() {
    let has_rule = |width: &str| {
        let mut f = with_settings();
        f.source.format = glyphcraft_model::SourceFormat::Designspace;
        f.axes.edit().push(Axis { name: "Width".into(), tag: "wdth".into(), ..Axis::default() });
        let weight = f.axes[0].name.clone();
        let doc = format!(
            r#"<designspace format="5.0"><rules><rule name="s"><conditionset><condition name="{weight}" minimum="500" maximum="900"/><condition name="Width" {width}/></conditionset><sub name="a" with="b"/></rule></rules></designspace>"#
        );
        Arc::make_mut(&mut f.extra).push(glyphcraft_model::Family::Designspace, "document", glyphcraft_model::plist::Value::String(doc.into()));
        let masters = Arc::make_mut(&mut f.masters);
        for (m, weight) in masters.iter_mut().zip([100.0, 400.0, 900.0]) {
            m.location = PerAxis::as_read(vec![weight, 100.0]);
        }
        masters.push(Master { id: "wide".into(), name: "Wide".into(), location: PerAxis::as_read(vec![100.0, 150.0]), ..Master::default() });
        let setting = Arc::make_mut(&mut f.instances).get_mut(1).unwrap();
        setting.params = Default::default();
        setting.params.0.push(Param::new("Disable Masters", glyphcraft_model::plist::Value::String("Wide".into())));
        let v = build(&f, Some(1));
        FontRef::new(&v.compiled.bytes).unwrap().table_data(Tag::new(b"GSUB")).is_some()
    };
    assert!(has_rule(r#"minimum="75" maximum="125""#));
    assert!(!has_rule(r#"minimum="125" maximum="150""#));
}

/// `mixed` is drawn as contours, so it gets a source where its component `b` has an intermediate
/// layer: its own contour is there what the setting's masters give, not what a disabled one draws.
#[test]
fn a_disabled_master_does_not_shape_the_sources_at_intermediate_layers() {
    let mut f = with_settings();
    let shapes = |w: f64| vec![Shape::Path(Path::rect(1000.0, 0.0, 1000.0 + w, 100.0)), Shape::Component(Component::new("b", 0.0, 0.0))];
    let layers = vec![layer("thin", 300.0, shapes(100.0)), layer("regular", 1000.0, shapes(900.0)), layer("black", 500.0, shapes(300.0))];
    let all = f.glyphs.iter().cloned().chain([Arc::new(glyph("mixed", 0x66, layers))]).collect();
    f.glyphs = GlyphTable::from_glyphs(all);
    let params = &mut Arc::make_mut(&mut f.instances)[1].params;
    params.set("Disable Masters", glyphcraft_model::plist::Value::String("Regular".into()));
    for flavour in [build as fn(&Font, Option<usize>) -> VariableFont, build_cff2] {
        assert_eq!(at(&flavour(&f, Some(1)), "mixed", &[("wght", 500.0)]), ((0.0, 0.0, 1200.0, 700.0), 400.0));
    }
}

/// Overlaps stay in a variable font, those between components too, and the flags say so.
#[test]
fn every_glyph_of_a_variable_font_has_its_overlap_flag() {
    use skrifa::raw::tables::glyf::{CompositeGlyphFlags, Glyph};
    let mut f = two_masters();
    for layer in &mut f.glyph_mut("d").unwrap().layers {
        layer.shapes.push(Shape::Component(Component::new("b", 40.0, 0.0)));
    }
    // Each component's flag, or the one flag of a simple glyph.
    let flags = |bytes: &[u8], order: &[String], name: &str| -> Vec<bool> {
        let font = FontRef::new(bytes).unwrap();
        let gid = GlyphId::new(order.iter().position(|g| g == name).unwrap() as u32);
        match font.loca(None).unwrap().get_glyf(gid, &font.glyf().unwrap()).unwrap().unwrap() {
            Glyph::Simple(simple) => vec![simple.has_overlapping_contours()],
            Glyph::Composite(c) => c.components().map(|c| c.flags.contains(CompositeGlyphFlags::OVERLAP_COMPOUND)).collect(),
        }
    };
    let v = build(&f, None).compiled;
    assert_eq!((flags(&v.bytes, &v.glyph_order, "a"), flags(&v.bytes, &v.glyph_order, "d")), (vec![true], vec![true, false]));
    // In a static font the two components of `d`, which overlap, are joined, or marked where overlaps are kept.
    let thin = |options: &Options| {
        let out = crate::compile(&f, &Target::Master("thin".into()), Flavour::TrueType, options).unwrap();
        (flags(&out.bytes, &out.glyph_order, "a"), flags(&out.bytes, &out.glyph_order, "d"))
    };
    assert_eq!(thin(&Options::default()), (vec![false], vec![false]));
    assert_eq!(thin(&Options { remove_overlap: false, ..Options::default() }), (vec![false], vec![true, false]));
}

/// The glyph order that TTFAutohint control text reads is the one of the font it is for, a setting's too.
#[test]
fn the_exported_order_of_a_setting_is_the_one_of_its_variable_font() {
    use glyphcraft_model::plist::{Array, Value};
    let mut f = with_settings();
    let list = Value::Array(Array { items: vec![Value::String("o".into())], ..Default::default() });
    Arc::make_mut(&mut f.instances)[1].params.0.push(Param::new("Remove Glyphs", list));
    let order = |setting: usize| -> Vec<String> {
        let order = crate::export_params::exported_order(&f, &Target::Instance(setting), &Options::default()).unwrap();
        order.into_iter().map(|(name, _)| name).collect()
    };
    assert_eq!(order(0), build(&f, Some(0)).compiled.glyph_order);
    assert_eq!(order(1), build(&f, Some(1)).compiled.glyph_order);
    assert!(order(0).iter().any(|g| g == "o") && !order(1).iter().any(|g| g == "o"));
}

#[test]
fn each_setting_is_a_font_and_disable_masters_narrows_it() {
    let f = with_settings();
    let targets = variable_targets(&f);
    assert_eq!(targets, vec![Some(0), Some(1)]);
    let full = build(&f, Some(0));
    let reduced = build(&f, Some(1));
    assert_ne!(full.file_stem, reduced.file_stem);
    let max = |v: &VariableFont| FontRef::new(&v.compiled.bytes).unwrap().fvar().unwrap().axes().unwrap()[0].max_value().to_f64();
    assert_eq!((max(&full), max(&reduced)), (900.0, 400.0));
    assert_eq!(at(&reduced, "a", &[("wght", 400.0)]).0.2, 300.0);
    assert_eq!(at(&full, "a", &[("wght", 900.0)]).0.2, 300.0);
}

#[test]
fn prevent_name_id_leaves_out_the_variable_postscript_names() {
    use glyphcraft_model::plist::{Number, Value};
    let mut f = two_masters();
    let params = &mut Arc::make_mut(&mut f.info).params.0;
    params.push(Param::new(names::VARIABLE_POSTSCRIPT_NAME, Value::String("VarTest-VF".into())));
    params.push(Param::new(names::VARIATIONS_POSTSCRIPT_PREFIX, Value::String("VarTest".into())));
    let has = |f: &Font, id: u16| {
        let bytes = build(f, None).compiled.bytes;
        FontRef::new(&bytes).unwrap().name().unwrap().name_record().iter().any(|r| r.name_id().to_u16() == id)
    };
    assert!(has(&f, 6) && has(&f, 25));
    for id in [6, 25] {
        Arc::make_mut(&mut f.info).params.0.push(Param::new("Prevent Name ID", Value::Number(Number::int(id))));
    }
    assert!(!has(&f, 6) && !has(&f, 25));
}

#[test]
fn a_ufo_variable_font_states_the_slant_axis_default_in_post() {
    let mut f = two_masters();
    f.source.format = glyphcraft_model::SourceFormat::Ufo;
    f.axes = vec![Axis { name: "Slant".into(), tag: "slnt".into(), ..Axis::default() }].into();
    let masters = Arc::make_mut(&mut f.masters);
    masters[0].location = PerAxis::as_read(vec![-12.0]);
    masters[1].location = PerAxis::as_read(vec![0.0]);
    // The intermediate layer's weight is no place on this axis.
    f.glyph_mut("b").unwrap().layers.retain(|l| l.id != "brace");
    let bytes = build(&f, None).compiled.bytes;
    let font = FontRef::new(&bytes).unwrap();
    let default = font.fvar().unwrap().axes().unwrap()[0].default_value().to_f64();
    assert_eq!(default, -12.0, "the first master is the origin");
    assert_eq!(font.post().unwrap().italic_angle().to_f64(), default);
}

#[test]
fn a_variable_font_reads_long_spellings_units_per_em_and_the_italic_angle() {
    use glyphcraft_model::plist::{Number, Str, Value};
    let number = |v: i64| Value::Number(Number::int(v));
    let mut f = with_settings();
    for (m, angle) in Arc::make_mut(&mut f.masters).iter_mut().zip(["8", "10", "12"]) {
        m.params.0.push(Param::new("italicAngle", Value::String(Str::new(angle))));
        m.params.0.push(Param::new("typoAscender", number(700)));
    }
    Arc::make_mut(&mut f.info).params.0.push(Param::new("unitsPerEm", number(2048)));
    Arc::make_mut(&mut f.instances)[0].params.0.push(Param::new("openTypeOS2TypoAscender", number(950)));
    for v in [build(&f, Some(0)), build_cff2(&f, Some(0))] {
        let font = FontRef::new(&v.compiled.bytes).unwrap();
        assert_eq!(font.head().unwrap().units_per_em(), 2048);
        assert_eq!(font.os2().unwrap().s_typo_ascender(), 950, "the setting's long name over the masters' short one");
        assert_eq!(font.post().unwrap().italic_angle().to_f64(), -8.0, "the origin master's angle");
        assert_eq!(font.hhea().unwrap().caret_slope_run(), 141);
    }
}

#[test]
fn a_setting_parameter_wins_over_the_origin_masters_own() {
    // WghtVarInstancePanose in the corpus: the font, each master and the setting state a panose,
    // and the variable font takes the setting's, as fontc writes it.
    use glyphcraft_model::plist::{Array, Number, Value};
    let panose = |first: i64| {
        Param::new(
            "panose",
            Value::Array(Array { items: (first..first + 10).map(|n| Value::Number(Number::int(n))).collect(), ..Default::default() }),
        )
    };
    let mut f = with_settings();
    Arc::make_mut(&mut f.info).params.0.push(panose(1));
    for (i, m) in Arc::make_mut(&mut f.masters).iter_mut().enumerate() {
        m.params.0.push(panose(2 + i as i64));
    }
    Arc::make_mut(&mut f.instances)[0].params.0.push(panose(4));
    // PreferableNames: the setting's preferred names stand in for the font's.
    Arc::make_mut(&mut f.info).properties.set("preferredFamilyNames", "Wrong Pref Family", true);
    Arc::make_mut(&mut f.instances)[0].properties.set("preferredFamilyNames", "Pref Family", true);
    let full = build(&f, Some(0));
    let font = FontRef::new(&full.compiled.bytes).unwrap();
    assert_eq!(font.os2().unwrap().panose_10(), &[4, 5, 6, 7, 8, 9, 10, 11, 12, 13]);
    let typographic: Vec<String> = font.localized_strings(skrifa::string::StringId::TYPOGRAPHIC_FAMILY_NAME).map(|s| s.to_string()).collect();
    assert!(typographic.iter().all(|s| s == "Pref Family") && !typographic.is_empty(), "{typographic:?}");
    let reduced = build(&f, Some(1));
    assert_eq!(
        FontRef::new(&reduced.compiled.bytes).unwrap().os2().unwrap().panose_10(),
        &[2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        "without the setting's parameter the origin master's stays"
    );
}

#[test]
fn a_virtual_master_extends_an_axis_for_intermediate_layers() {
    let mut f = two_masters();
    f.axes.edit().push(Axis { name: "Cap".into(), tag: "CPHT".into(), ..Axis::default() });
    for m in Arc::make_mut(&mut f.masters) {
        m.location.set(f.axes[1].id, 700.0);
    }
    let entry = glyphcraft_interp::params::VirtualMasterEntry { coordinates: vec![("Cap".into(), 800.0)] };
    let params = glyphcraft_interp::params::set_virtual_masters(&f.info.params, &[entry]).unwrap();
    Arc::make_mut(&mut f.info).params = params;
    {
        let mut b = f.glyph_mut("b").unwrap();
        b.layers.retain(|l| l.id != "brace");
        let mut tall = b.layers[0].clone();
        tall.id = "tall".into();
        tall.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 800.0))];
        tall.info.attrs.coordinates = PerAxis::as_read(vec![Some(100.0), Some(800.0)]);
        b.layers.push(tall);
    }
    let v = build(&f, None);
    assert_eq!(at(&v, "b", &[("wght", 100.0), ("CPHT", 800.0)]).0, (0.0, 0.0, 100.0, 800.0));
    assert_eq!(at(&v, "a", &[("wght", 100.0), ("CPHT", 800.0)]).0, (0.0, 0.0, 100.0, 700.0));
}

/// `two_masters` with an alternate layer of `a` in each master for wght 600 and up (a wider
/// rectangle); `c` and `d`, made of `a`, get alternate layers through their components.
fn with_alternates() -> Font {
    let mut f = two_masters();
    let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
    let a = glyphs.iter_mut().find(|g| g.name == "a").unwrap();
    for (master, w) in [("thin", 150.0), ("black", 350.0)] {
        let mut alt = layer(master, if master == "thin" { 300.0 } else { 500.0 }, vec![rect(w)]);
        alt.id = format!("{master}-alt");
        alt.info.attrs.axis_rules = PerAxis::as_read(vec![glyphcraft_model::AxisRule { min: Some(600.0), max: None }]);
        a.layers.push(alt);
    }
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

/// The single substitutions `GSUB`'s feature variations put in place at normalized `wght`, by
/// name, with the tag of the feature they go under.
fn variation_subs(v: &VariableFont, wght: f32) -> Vec<(String, String, String)> {
    use skrifa::raw::tables::gsub::{SingleSubst, SubstitutionSubtables};
    use skrifa::raw::tables::layout::Condition;
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gsub = font.gsub().unwrap();
    let fv = gsub.feature_variations().unwrap().unwrap();
    let names = &v.compiled.glyph_order;
    let mut out = Vec::new();
    for record in fv.feature_variation_records() {
        let holds = match record.condition_set(fv.offset_data()).transpose().unwrap() {
            None => true,
            Some(set) => set.conditions().iter().all(|c| match c.unwrap() {
                Condition::Format1AxisRange(r) => {
                    r.axis_index() == 0 && r.filter_range_min_value().to_f32() <= wght && wght <= r.filter_range_max_value().to_f32()
                }
                _ => false,
            }),
        };
        if !holds {
            continue;
        }
        let subst = record.feature_table_substitution(fv.offset_data()).unwrap().unwrap();
        for s in subst.substitutions() {
            let tag = gsub.feature_list().unwrap().feature_records()[usize::from(s.feature_index())].feature_tag().to_string();
            for index in s.alternate_feature(subst.offset_data()).unwrap().lookup_list_indices() {
                let lookup = gsub.lookup_list().unwrap().lookups().get(usize::from(index.get())).unwrap();
                let SubstitutionSubtables::Single(subtables) = lookup.subtables().unwrap() else { panic!("a single substitution") };
                let name = |g: u16| names[usize::from(g)].clone();
                for sub in subtables.iter() {
                    match sub.unwrap() {
                        SingleSubst::Format1(sub) => {
                            for gid in sub.coverage().unwrap().iter() {
                                let to = (i32::from(gid.to_u16()) + i32::from(sub.delta_glyph_id())) as u16;
                                out.push((tag.clone(), name(gid.to_u16()), name(to)));
                            }
                        }
                        SingleSubst::Format2(sub) => {
                            for (gid, to) in sub.coverage().unwrap().iter().zip(sub.substitute_glyph_ids()) {
                                out.push((tag.clone(), name(gid.to_u16()), name(to.get().to_u16())));
                            }
                        }
                    }
                }
            }
        }
        // The first record whose conditions hold is the one applied.
        break;
    }
    out
}

#[test]
fn alternate_layers_become_glyphs_switched_by_rvrn() {
    let v = build(&with_alternates(), None);
    let order = &v.compiled.glyph_order;
    // The alternate glyphs follow the font's glyphs, in name order.
    assert_eq!(&order[order.len() - 3..], ["a.BRACKET.varAlt01", "c.BRACKET.varAlt01", "d.BRACKET.varAlt01"]);
    assert!(!v.compiled.warnings.iter().any(|w| w.contains("alternate")), "{:?}", v.compiled.warnings);
    // Each alternate glyph varies between its own layers: 150 wide in Thin, 350 in Black.
    assert_eq!(at(&v, "a.BRACKET.varAlt01", &[("wght", 100.0)]).0.2, 150.0);
    assert_eq!(at(&v, "a.BRACKET.varAlt01", &[("wght", 900.0)]).0.2, 350.0);
    assert_eq!(at(&v, "a", &[("wght", 900.0)]).0.2, 300.0);
    // A composite's alternate glyph uses the component's alternate glyph (moved by 50 in Black).
    assert_eq!(at(&v, "d.BRACKET.varAlt01", &[("wght", 900.0)]).0.2, 400.0);

    // wght 600 is 0.625 normalized: below it nothing is substituted, from it on both glyphs are.
    assert!(variation_subs(&v, 0.5).is_empty());
    let want = |p: &str| ("rvrn".to_string(), p.to_string(), format!("{p}.BRACKET.varAlt01"));
    assert_eq!(variation_subs(&v, 0.625), vec![want("a"), want("c"), want("d")]);
    assert_eq!(variation_subs(&v, 1.0), vec![want("a"), want("c"), want("d")]);

    // The Feature for Feature Variations parameter picks the feature.
    let mut f = with_alternates();
    Arc::make_mut(&mut f.info).params.0.push(Param::new(featvar::FEATURE_PARAMETER, glyphcraft_model::plist::Value::String("rclt".into())));
    assert_eq!(variation_subs(&build(&f, None), 1.0)[0].0, "rclt");
}

/// A comma-separated feature list (the designspace lib key fontTools reads, which glyphsLib fills
/// from the parameter): every feature gets the record's lookups, in one record per region, as
/// fontmake builds the CustomFeatures source.
#[test]
fn a_feature_list_gives_each_feature_the_variation_lookups() {
    let mut f = with_alternates();
    Arc::make_mut(&mut f.info)
        .params
        .0
        .push(Param::new(featvar::FEATURE_PARAMETER, glyphcraft_model::plist::Value::String("salt, rclt,salt".into())));
    let v = build(&f, None);
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gsub = font.gsub().unwrap();
    let tags: Vec<String> = gsub.feature_list().unwrap().feature_records().iter().map(|r| r.feature_tag().to_string()).collect();
    assert_eq!(tags, ["rclt", "salt"]);
    assert_eq!(gsub.lookup_list().unwrap().lookup_count(), 1);
    assert_eq!(gsub.feature_variations().unwrap().unwrap().feature_variation_records().len(), 1);
    let mut subs = variation_subs(&v, 1.0);
    subs.sort();
    let want = |tag: &str| ["a", "c", "d"].map(|p| (tag.to_string(), p.to_string(), format!("{p}.BRACKET.varAlt01")));
    assert_eq!(subs, [want("rclt"), want("salt")].concat());
    assert!(variation_subs(&v, 0.5).is_empty());
}

#[test]
fn alternate_glyphs_join_feature_code_and_kerning() {
    use glyphcraft_features::evaluate::PairEvaluator;
    use glyphcraft_model::Snippet;
    let mut f = with_alternates();
    Arc::make_mut(&mut f.features).features.push(Snippet { name: "ss01".into(), code: "sub o by b;".into(), ..Default::default() });
    let kerning = Arc::make_mut(&mut f.kerning);
    for master in ["thin", "black"] {
        kerning.ltr.set(master, "a", "o", -40.0);
    }
    let v = build(&f, None);
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gsub = font.gsub().unwrap();
    let tags: Vec<String> = gsub.feature_list().unwrap().feature_records().iter().map(|r| r.feature_tag().to_string()).collect();
    assert!(tags.contains(&"ss01".to_string()) && tags.contains(&"rvrn".to_string()), "{tags:?}");
    // The code's lookup and the variation lookup share the lookup list, rvrn's first.
    assert_eq!(gsub.lookup_list().unwrap().lookup_count(), 2);
    assert_eq!(variation_subs(&v, 1.0).len(), 3);

    let gid = |n: &str| v.compiled.glyph_order.iter().position(|g| g == n).unwrap() as u16;
    let eval = PairEvaluator::new(&v.compiled.bytes).unwrap();
    let dflt = skrifa::raw::types::Tag::new(b"DFLT");
    assert_eq!(eval.value(dflt, gid("a"), gid("o")), -40);
    assert_eq!(eval.value(dflt, gid("a.BRACKET.varAlt01"), gid("o")), -40);
}

/// Overlapping ranges of one glyph: the narrower one applies in the variable font at every
/// location where a static instance takes it, whichever comes first in the glyph.
#[test]
fn the_narrower_of_two_overlapping_ranges_applies_as_in_a_static_font() {
    use glyphcraft_interp::{Designspace, GlyphSources, Location};
    let (inner, outer, high) = ((Some(700.0), Some(800.0)), (Some(600.0), None), (Some(750.0), None));
    for sets in [vec![inner, outer], vec![outer, inner], vec![high, outer, inner], vec![inner, high, outer]] {
        let mut f = two_masters();
        let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
        let o = glyphs.iter_mut().find(|g| g.name == "o").unwrap();
        for (n, (min, max)) in sets.iter().enumerate() {
            for (master, w) in [("thin", 300.0), ("black", 700.0)] {
                let mut alt = layer(master, w + 10.0 * n as f64, vec![bowl(w - 50.0)]);
                alt.id = format!("{master}-alt{n}");
                alt.info.attrs.axis_rules = PerAxis::as_read(vec![glyphcraft_model::AxisRule { min: *min, max: *max }]);
                o.layers.push(alt);
            }
        }
        f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
        let ds = Designspace::new(&f).unwrap();
        let sources = GlyphSources::of(&f, &ds, "o").unwrap();
        let v = build(&f, None);
        // 100 to 900 is 0 to 1.
        for wght in [500.0, 650.0, 720.0, 770.0, 850.0] {
            let subs: Vec<String> = variation_subs(&v, ((wght - 100.0) / 800.0) as f32).into_iter().filter(|s| s.1 == "o").map(|s| s.2).collect();
            let layer = sources.at(&Location(vec![wght])).first().unwrap().layer_id.clone();
            let expected: Vec<String> =
                layer.strip_prefix("thin-alt").map(|n| format!("o.BRACKET.varAlt{:02}", n.parse::<usize>().unwrap() + 1)).into_iter().collect();
            assert_eq!(subs, expected, "{sets:?} at {wght}");
        }
        let at = |range| sets.iter().position(|s| *s == range).map(|n| format!("thin-alt{n}")).unwrap();
        let taken = |wght: f64| sources.at(&Location(vec![wght])).first().unwrap().layer_id.clone();
        assert_eq!((taken(650.0), taken(720.0)), (at(outer), at(inner)), "{sets:?}");
    }
}

#[test]
fn touching_alternate_ranges_switch_as_the_oracles_do() {
    // `o` switches from wght 300 to 600 and `a` from 600 on. At 600 both ranges hold; the
    // oracles' records give `o` there, and the first record that holds is the one applied.
    let mut f = with_alternates();
    let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
    let o = glyphs.iter_mut().find(|g| g.name == "o").unwrap();
    for (master, w) in [("thin", 300.0), ("black", 700.0)] {
        let mut alt = layer(master, w, vec![bowl(w - 50.0)]);
        alt.id = format!("{master}-alt");
        alt.info.attrs.axis_rules = PerAxis::as_read(vec![glyphcraft_model::AxisRule { min: Some(300.0), max: Some(600.0) }]);
        o.layers.push(alt);
    }
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    let v = build(&f, None);
    let names = |subs: Vec<(String, String, String)>| subs.into_iter().map(|s| s.1).collect::<Vec<_>>();
    assert_eq!(names(variation_subs(&v, 0.4)), ["o"]);
    assert_eq!(names(variation_subs(&v, 0.625)), ["o"]);
    assert_eq!(names(variation_subs(&v, 0.75)), ["a", "c", "d"]);
}

/// `compile.nameFeaOverrides`: the names of the axes, the instances and `STAT` take their IDs first and the code's
/// stylistic set label gets the next one, referenced from the feature's parameters.
#[test]
fn feature_code_names_start_above_the_axis_and_instance_names() {
    use glyphcraft_model::Snippet;
    let mut f = two_masters();
    Arc::make_mut(&mut f.instances).push(Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() });
    let code = "featureNames { name \"Swash\"; };\nsub a by b;".to_string();
    Arc::make_mut(&mut f.features).features.push(Snippet { name: "ss01".into(), code, ..Default::default() });
    let v = build(&f, None);
    assert!(!v.compiled.warnings.iter().any(|w| w.contains("left out")), "{:?}", v.compiled.warnings);

    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let name = font.name().unwrap();
    let data = name.string_data();
    let id_of = |text: &str| {
        let ids: Vec<u16> = name
            .name_record()
            .iter()
            .filter(|r| r.platform_id() == 3 && r.string(data).unwrap().chars().collect::<String>() == text)
            .map(|r| r.name_id().to_u16())
            .collect();
        assert_eq!(ids.len(), 1, "{text}: {ids:?}");
        ids[0]
    };
    let (weight, medium, swash) = (id_of("Weight"), id_of("Medium"), id_of("Swash"));
    assert!(weight >= 256 && medium >= 256, "{weight} {medium}");
    let others = name.name_record().iter().map(|r| r.name_id().to_u16()).filter(|id| *id != swash);
    assert_eq!(Some(swash), others.max().map(|last| last + 1));
    let stat = font.stat().unwrap();
    let values = stat.offset_to_axis_values().unwrap().unwrap();
    let named: Vec<u16> = values.axis_values().iter().map(|v| v.unwrap().value_name_id().to_u16()).collect();
    assert!(named.contains(&medium), "STAT names the style: {named:?}");

    let gsub = font.gsub().unwrap();
    let list = gsub.feature_list().unwrap();
    let record = list.feature_records().iter().find(|r| r.feature_tag() == skrifa::raw::types::Tag::new(b"ss01")).unwrap();
    let feature = record.feature(list.offset_data()).unwrap();
    let Some(Ok(skrifa::raw::tables::layout::FeatureParams::StylisticSet(params))) = feature.feature_params() else {
        panic!("ss01 has no stylistic set parameters");
    };
    assert_eq!(params.ui_name_id().to_u16(), swash);
}

/// An axis ends at the origin where a table goes on beyond it and no master stands there, as fontc's fonts do. Past the last master the letter would
/// go back to the origin's, as it does in their fonts of `AxisMappingsBeyondMasters.glyphs`: no font is written.
#[test]
fn an_axis_that_goes_on_past_its_last_master_is_not_built() {
    use glyphcraft_model::AxisRange;
    const MAP: [(f64, f64); 4] = [(300.0, 30.0), (400.0, 80.0), (700.0, 200.0), (900.0, 250.0)];
    let family = |map: &[(f64, f64)]| {
        let mut f = Font::new("Reach");
        f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        let master = |id: &str, at: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
        f.masters = Arc::new(vec![master("regular", 80.0), master("bold", 200.0)]);
        let layers = vec![layer("regular", 200.0, vec![rect(100.0)]), layer("bold", 300.0, vec![rect(200.0)])];
        f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph("a", 0x61, layers))]);
        let info = Arc::make_mut(&mut f.info);
        info.params = glyphcraft_interp::params::set_axis_mappings(&info.params, "wght", map).unwrap();
        f
    };
    let ends = |v: &VariableFont| -> Vec<(f64, f64, f64)> {
        let font = FontRef::new(&v.compiled.bytes).unwrap();
        let axes = font.fvar().unwrap().axes().unwrap();
        axes.iter().map(|a| (a.min_value().to_f64(), a.default_value().to_f64(), a.max_value().to_f64())).collect()
    };
    let v = build(&family(&MAP[..3]), None);
    assert_eq!(ends(&v), [(400.0, 400.0, 700.0)]);
    for (wght, advance) in [(400.0, 200.0), (550.0, 250.0), (700.0, 300.0)] {
        let got = at(&v, "a", &[("wght", wght)]).1;
        assert!((got - advance).abs() <= 1.0, "at {wght}: {got}, not {advance}");
    }
    for map in [&MAP[..], &MAP[1..]] {
        for flavour in [VarFlavour::TrueType, VarFlavour::Cff2] {
            let var = VariableOptions { flavour, ..VariableOptions::default() };
            let e = compile_variable(&family(map), None, &Options::default(), &var).unwrap_err();
            assert!(matches!(&e, CompileError::AxisTurnsBack(faults) if faults.len() == 1 && faults[0].axis == 0), "{map:?}: {e}");
            assert!(e.to_string().contains("the last master on the Weight axis stands at 700, but the axis goes on to 900"), "{e}");
        }
    }

    // A second axis: no master moves on it, then one that moves on both axes at once.
    let mut f = family(&MAP[1..3]);
    let range = Some(AxisRange { minimum: 50.0, default: 100.0, maximum: 150.0 });
    f.axes.edit().push(Axis { name: "Width".into(), tag: "wdth".into(), range, ..Axis::default() });
    Arc::make_mut(&mut f.masters).iter_mut().for_each(|m| m.location.set(f.axes[1].id, 100.0));
    let v = build(&f, None);
    assert_eq!(ends(&v), [(400.0, 400.0, 700.0), (50.0, 100.0, 150.0)]);
    assert_eq!([50.0, 150.0].map(|w| at(&v, "a", &[("wght", 700.0), ("wdth", w)]).1), [300.0, 300.0]);
    let warned = |v: &VariableFont| v.compiled.warnings.iter().any(|w| w.contains("nothing changes on the"));
    assert!(!warned(&v), "{:?}", v.compiled.warnings);
    Arc::make_mut(&mut f.masters)[1].location.set(f.axes[1].id, 150.0);
    let v = build(&f, None);
    assert_eq!([100.0, 150.0].map(|w| at(&v, "a", &[("wght", 700.0), ("wdth", w)]).1), [200.0, 300.0]);
    assert!(warned(&v), "{:?}", v.compiled.warnings);
}

fn build_cff2(font: &Font, setting: Option<usize>) -> VariableFont {
    let var = VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() };
    compile_variable(font, setting, &Options::default(), &var).unwrap()
}

/// Bounds of the drawn outline, curves sampled, so quadratic and cubic outlines of one shape
/// compare.
#[derive(Default)]
struct Drawn {
    bounds: Bounds,
    at: (f32, f32),
}

impl OutlinePen for Drawn {
    fn move_to(&mut self, x: f32, y: f32) {
        self.bounds.add(x, y);
        self.at = (x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (x0, y0) = self.at;
        for i in 1..=32 {
            let t = i as f32 / 32.0;
            let u = 1.0 - t;
            self.bounds.add(u * u * x0 + 2.0 * u * t * cx + t * t * x, u * u * y0 + 2.0 * u * t * cy + t * t * y);
        }
        self.at = (x, y);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (x0, y0) = self.at;
        for i in 1..=32 {
            let t = i as f32 / 32.0;
            let u = 1.0 - t;
            let (p, q, r, s) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.bounds.add(p * x0 + q * ax + r * bx + s * x, p * y0 + q * ay + r * by + s * y);
        }
        self.at = (x, y);
    }
    fn close(&mut self) {}
}

/// The sampled bounds and the advance of `name` at `wght`.
fn drawn_at(v: &VariableFont, name: &str, wght: f32) -> ((f32, f32, f32, f32), f32) {
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gid = GlyphId::new(v.compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
    let location = font.axes().location([("wght", wght)]);
    let mut pen = Drawn::default();
    // At one pixel per unit rather than unscaled, which truncates CFF coordinates to whole units.
    let size = Size::new(f32::from(font.head().unwrap().units_per_em()));
    font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(size, &location), &mut pen).unwrap();
    let advance = font.glyph_metrics(Size::unscaled(), &location).advance_width(gid).unwrap();
    (pen.bounds.0.unwrap_or_default(), advance)
}

/// Every glyph of `cff2` drawn like the TrueType build of the same source at each of
/// `locations` (the TrueType curves are approximations).
fn assert_like_truetype(tt: &VariableFont, cff2: &VariableFont, locations: &[f32]) {
    assert_eq!(tt.compiled.glyph_order, cff2.compiled.glyph_order);
    for name in &tt.compiled.glyph_order {
        for &w in locations {
            let ((a, b), (c, d)) = (drawn_at(tt, name, w), drawn_at(cff2, name, w));
            // The CFF2 reader truncates coordinates to whole units and the TrueType reader rounds them,
            // so a point half a unit off a whole number can read one unit apart.
            let close = [a.0 - c.0, a.1 - c.1, a.2 - c.2, a.3 - c.3, b - d].iter().all(|e| e.abs() <= 1.0);
            assert!(close, "`{name}` at {w}: TrueType {a:?} {b}, CFF2 {c:?} {d}");
        }
    }
}

#[test]
fn cff2_fonts_draw_like_the_truetype_build() {
    let f = two_masters();
    let cff2 = build_cff2(&f, None);
    let font = FontRef::new(&cff2.compiled.bytes).unwrap();
    assert!(font.cff2().is_ok() && font.hvar().is_ok() && font.fvar().is_ok());
    assert!(font.glyf().is_err() && font.gvar().is_err() && font.loca(None).is_err() && font.cff().is_err());
    assert_eq!(font.maxp().unwrap().version(), skrifa::raw::types::Version16Dot16::VERSION_0_5);
    // A CFF2 table holds no names, so `post` does.
    assert_eq!(font.post().unwrap().version(), skrifa::raw::types::Version16Dot16::VERSION_2_0);
    assert_like_truetype(&build(&f, None), &cff2, &[100.0, 300.0, 500.0, 700.0, 900.0]);
    // The intermediate layer of `b` and the moved component of `d`.
    assert_eq!(drawn_at(&cff2, "b", 500.0), ((0.0, 0.0, 250.0, 700.0), 450.0));
    assert_eq!(drawn_at(&cff2, "d", 500.0).0, (25.0, 0.0, 225.0, 700.0));
}

#[test]
fn cff2_with_three_masters_an_intermediate_layer_and_disabled_masters() {
    let f = with_settings();
    let (tt, cff2) = (build(&f, Some(0)), build_cff2(&f, Some(0)));
    assert_like_truetype(&tt, &cff2, &[100.0, 250.0, 400.0, 450.0, 500.0, 650.0, 900.0]);
    let reduced = build_cff2(&f, Some(1));
    let max = FontRef::new(&reduced.compiled.bytes).unwrap().fvar().unwrap().axes().unwrap()[0].max_value().to_f64();
    assert_eq!(max, 400.0);
    assert_eq!(drawn_at(&reduced, "a", 400.0).0.2, 300.0);
    assert_like_truetype(&build(&f, Some(1)), &reduced, &[100.0, 250.0, 400.0]);
}

#[test]
fn cff2_incompatible_glyphs_block_the_export() {
    let mut f = two_masters();
    f.glyph_mut("a").unwrap().layers[1].shapes.push(rect(10.0));
    let var = VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() };
    let err = compile_variable(&f, None, &Options::default(), &var).unwrap_err();
    assert!(err.to_string().contains("do not match"), "{err}");
}

/// A one-axis `CFF2` font of one curve glyph whose every coordinate varies over `regions`
/// regions, each peaking at a different point of the axis.
fn many_regions(regions: usize) -> glyphcraft_cff::cff2::Cff2Font {
    use glyphcraft_cff::cff2::{Blend, BlendOp, Cff2Font, Cff2Glyph, RegionAxis};
    let peaks: Vec<f64> = (1..=regions).map(|i| i as f64 / regions as f64).collect();
    let region = |i: usize| {
        let peak = peaks[i];
        let start = if i == 0 { 0.0 } else { peaks[i - 1] };
        let end = peaks.get(i + 1).copied().unwrap_or(1.0);
        vec![RegionAxis { start, peak, end }]
    };
    // Each coordinate moves by 1 unit per region; at a peak only that region applies.
    let v = |d: f64| Blend { default: d, deltas: vec![1.0; regions] };
    let curve = BlendOp::CurveTo((v(0.0), v(100.0)), (v(50.0), v(200.0)), (v(100.0), v(100.0)));
    let glyph = Cff2Glyph { name: "c".into(), vsindex: 0, path: vec![BlendOp::MoveTo((v(0.0), v(0.0))), curve], hints: None };
    Cff2Font {
        axis_count: 1,
        regions: (0..regions).map(region).collect(),
        region_lists: vec![(0..regions as u16).collect()],
        glyphs: vec![Cff2Glyph { name: ".notdef".into(), ..Cff2Glyph::default() }, glyph],
        round_tolerance: 0.01,
        ..Cff2Font::default()
    }
}

#[test]
fn cff2_blends_past_the_stack_limit_are_split() {
    use skrifa::instance::LocationRef;
    use skrifa::raw::types::F2Dot14;
    // 6 blended operands × 101 values each is past the 513-operand stack.
    let built = glyphcraft_cff::cff2::write_cff2(&many_regions(100)).unwrap();
    let mut b = write_fonts::FontBuilder::new();
    b.add_raw(skrifa::raw::types::Tag::new(b"CFF2"), built.table);
    b.add_table(&write_fonts::tables::maxp::Maxp { num_glyphs: 2, ..Default::default() }).unwrap();
    b.add_table(&write_fonts::tables::head::Head { units_per_em: 1000, ..Default::default() }).unwrap();
    // The outline reader wants horizontal metrics too.
    b.add_table(&write_fonts::tables::hhea::Hhea { number_of_h_metrics: 2, ..Default::default() }).unwrap();
    let metric = write_fonts::tables::hmtx::LongMetric { advance: 500, side_bearing: 0 };
    b.add_table(&write_fonts::tables::hmtx::Hmtx::new(vec![metric.clone(), metric], Vec::new())).unwrap();
    let bytes = b.build();
    let font = FontRef::new(&bytes).unwrap();
    let coords = [F2Dot14::from_f32(0.5)];
    let mut pen = Bounds::default();
    let glyph = font.outline_glyphs().get(GlyphId::new(1)).unwrap();
    glyph.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::new(&coords)), &mut pen).unwrap();
    // At a peak one region applies: every coordinate moves by 1.
    assert_eq!(pen.0.unwrap(), (1.0, 1.0, 101.0, 101.0));
    // A region list with more regions than one blend can hold is refused before any glyph is
    // encoded.
    let err = glyphcraft_cff::cff2::write_cff2(&many_regions(600)).unwrap_err();
    assert!(matches!(err, glyphcraft_cff::cff2::Cff2Error::TooManyBlendRegions(600)), "{err}");
}

#[test]
fn cff2_stem_blends_past_the_stack_limit_leave_the_glyph_unhinted_with_a_warning() {
    use glyphcraft_cff::cff2::{Blend, BlendStem, Cff2Hints};
    // With 500 regions a blended stem edge takes 501 operands: after the 12 plain operands of
    // the six fixed stems before it in its operator, it does not fit the 513-operand stack.
    let mut font = many_regions(500);
    let fixed = |edge: f64| BlendStem { edge: Blend::fixed(edge), width: Blend::fixed(20.0) };
    let mut h_stems: Vec<BlendStem> = (0..6).map(|k| fixed(100.0 * f64::from(k))).collect();
    h_stems.push(BlendStem { edge: Blend { default: 700.0, deltas: vec![1.0; 500] }, width: Blend::fixed(20.0) });
    font.glyphs[1].hints = Some(Cff2Hints { h_stems, ..Cff2Hints::default() });
    let mut warnings = Vec::new();
    let built = cff2::write(&font, &mut warnings).unwrap();
    assert_eq!(built.unhinted, vec!["c".to_string()]);
    assert!(warnings.iter().any(|w| w.starts_with("glyph `c`") && w.contains("without hints")), "{warnings:?}");
    assert_eq!(warnings.len(), 1, "{warnings:?}");

    // The same stems over 4 regions fit: the glyph keeps its hints, without a warning.
    let mut font = many_regions(4);
    let mut h_stems: Vec<BlendStem> = (0..6).map(|k| fixed(100.0 * f64::from(k))).collect();
    h_stems.push(BlendStem { edge: Blend { default: 700.0, deltas: vec![1.0; 4] }, width: Blend::fixed(20.0) });
    font.glyphs[1].hints = Some(Cff2Hints { h_stems, ..Cff2Hints::default() });
    let mut warnings = Vec::new();
    assert!(cff2::write(&font, &mut warnings).unwrap().unhinted.is_empty());
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn cff2_sources_without_an_outline_each_are_refused() {
    let master = |l: f64| (vec![l], glyphcraft_cff::PrivateDict::default());
    let glyph = cff2::CubicSources {
        glyph: "a".into(),
        locations: vec![vec![0.0], vec![1.0]],
        paths: vec![vec![glyphcraft_geom::BezPath::new()]],
        layers: Vec::new(),
        samples: 0,
    };
    let masters = [master(0.0), master(1.0)];
    let err = cff2::cff2_font(1, &[glyph], &masters, 1000, None, None, cff2::Cff2Rounding::Whole, &mut Vec::new()).unwrap_err();
    assert!(matches!(&err, CompileError::Glyph { glyph, .. } if glyph == "a"), "{err}");
}

#[test]
fn cff2_composites_of_many_repeated_components_export_quickly() {
    // `m` holds 60000 components cycling over 1000 empty glyphs, and 400 glyphs hold `m`: the
    // walk over each composite's components must not compare every name with every other.
    let mut f = two_masters();
    let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
    let both = |shapes: Vec<Shape>| vec![layer("thin", 300.0, shapes.clone()), layer("black", 500.0, shapes)];
    for i in 0..1000 {
        glyphs.push(glyph(&format!("e{i}"), 0xE000 + i, both(Vec::new())));
    }
    let parts: Vec<Shape> = (0..60_000).map(|i| Shape::Component(Component::new(format!("e{}", i % 1000), 0.0, 0.0))).collect();
    glyphs.push(glyph("m", 0xF000, both(parts)));
    for i in 0..400 {
        glyphs.push(glyph(&format!("t{i}"), 0xF100 + i, both(vec![Shape::Component(Component::new("m", 0.0, 0.0))])));
    }
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    let started = std::time::Instant::now();
    let v = build_cff2(&f, None);
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "took {:?}", started.elapsed());
    assert!(v.compiled.glyph_order.iter().any(|g| g == "t399"));
}

#[derive(Default)]
struct StemSink {
    h: Vec<(i32, i32)>,
    v: Vec<(i32, i32)>,
    masks: usize,
}

impl skrifa::raw::ps::cs::CommandSink for StemSink {
    fn move_to(&mut self, _: skrifa::raw::types::Fixed, _: skrifa::raw::types::Fixed) {}
    fn line_to(&mut self, _: skrifa::raw::types::Fixed, _: skrifa::raw::types::Fixed) {}
    fn curve_to(
        &mut self,
        _: skrifa::raw::types::Fixed,
        _: skrifa::raw::types::Fixed,
        _: skrifa::raw::types::Fixed,
        _: skrifa::raw::types::Fixed,
        _: skrifa::raw::types::Fixed,
        _: skrifa::raw::types::Fixed,
    ) {
    }
    fn close(&mut self) {}
    fn hstem(&mut self, y: skrifa::raw::types::Fixed, dy: skrifa::raw::types::Fixed) {
        self.h.push((y.to_i32(), dy.to_i32()));
    }
    fn vstem(&mut self, x: skrifa::raw::types::Fixed, dx: skrifa::raw::types::Fixed) {
        self.v.push((x.to_i32(), dx.to_i32()));
    }
    fn hint_mask(&mut self, _: &[u8]) {
        self.masks += 1;
    }
}

/// Stems as (lower, upper) edges.
type Stems = Vec<(i32, i32)>;

/// The horizontal and vertical stems of `name` in the `CFF2` table of `v` at `wght`, and its
/// number of hint masks.
fn cff2_stems(v: &VariableFont, name: &str, wght: f32) -> (Stems, Stems, usize) {
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let table = font.table_data(skrifa::raw::types::Tag::new(b"CFF2")).unwrap();
    let cff = skrifa::raw::ps::cff::CffFontRef::new_cff2(table.as_bytes(), None).unwrap();
    let location = font.axes().location([("wght", wght)]);
    let coords = location.coords();
    let subfont = cff.subfont(0, coords).unwrap();
    let gid = GlyphId::new(v.compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
    let mut sink = StemSink::default();
    cff.evaluate_charstring(&subfont, gid, coords, &mut sink).unwrap();
    (sink.h, sink.v, sink.masks)
}

#[test]
fn cff2_private_dict_has_the_family_blues_of_each_master() {
    let mut f = two_masters();
    let zones = |top: f64, low: f64| {
        glyphcraft_model::plist::openstep::parse_value(&format!(
            "({{pos = {top}; size = 12;}}, {{pos = 0; size = -12;}}, {{pos = {low}; size = -12;}})"
        ))
        .unwrap()
    };
    let masters = Arc::make_mut(&mut f.masters);
    masters[0].params.0.push(Param::new("Family Alignment Zones", zones(700.0, -200.0)));
    masters[1].params.0.push(Param::new("Family Alignment Zones", zones(720.0, -210.0)));
    let v = build_cff2(&f, None);
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let table = font.table_data(skrifa::raw::types::Tag::new(b"CFF2")).unwrap();
    let cff = skrifa::raw::ps::cff::CffFontRef::new_cff2(table.as_bytes(), None).unwrap();
    let pairs = |b: &skrifa::raw::ps::hinting::Blues| -> Vec<(i32, i32)> { b.values().iter().map(|(a, b)| (a.to_i32(), b.to_i32())).collect() };
    let at = |wght: f32| {
        let location = font.axes().location([("wght", wght)]);
        let (_, params) = cff.subfont_hinted(0, location.coords()).unwrap();
        (pairs(&params.family_blues), pairs(&params.family_other_blues), params.blue_fuzz.to_i32())
    };
    assert_eq!(at(100.0), (vec![(-12, 0), (700, 712)], vec![(-212, -200)], 1));
    assert_eq!(at(900.0), (vec![(-12, 0), (720, 732)], vec![(-222, -210)], 1));
}

#[test]
fn cff2_blends_manual_hints_that_follow_their_nodes() {
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, set_ps_hints};
    let node = |p, n| Edge::Node(NodeRef::new(p, n));
    let hinted = |glyph: &str, hints: &[PsHint]| {
        let mut f = two_masters();
        let mut g = f.glyph_mut(glyph).unwrap();
        set_ps_hints(&mut g.layers[0], hints).unwrap();
        drop(g);
        let options = Options { subroutinize: Some(false), ..Options::default() };
        compile_variable(&f, None, &options, &VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() }).unwrap()
    };
    // `a` is a box 100 units wide in Thin and 300 in Black: a stem from its bottom-left node to
    // 80, a stem across its width and a top ghost on its top-left node.
    let main = [PsHint::stem(true, node(0, 0), Edge::Value(80.0)), PsHint::stem(false, node(0, 0), node(0, 1)), PsHint::ghost(true, node(0, 3))];
    let v = hinted("a", &main);
    for (wght, width) in [(100.0, 100), (500.0, 200), (900.0, 300)] {
        assert_eq!(cff2_stems(&v, "a", wght), (vec![(0, 80), (700, 680)], vec![(0, width)], 0), "at {wght}");
    }
    // `c` draws `a` 1.5 times as large in Black, `d` moves it by 50: they take its hints where its edges lie in them.
    for (wght, c, d) in [
        (100.0, (vec![(0, 80), (700, 680)], vec![(0, 100)], 0), (0, 100)),
        (500.0, (vec![(0, 100), (875, 855)], vec![(0, 275)], 0), (25, 225)),
        (900.0, (vec![(0, 120), (1050, 1030)], vec![(0, 450)], 0), (50, 350)),
    ] {
        assert_eq!(cff2_stems(&v, "c", wght), c, "`c` at {wght}");
        assert_eq!(cff2_stems(&v, "d", wght), (vec![(0, 80), (700, 680)], vec![d], 0), "`d` at {wght}");
    }
    // The charstrings of the glyphs without `a` are those of the unhinted font.
    let plain = hinted("o", &[]);
    let charstrings = |v: &VariableFont| {
        let font = FontRef::new(&v.compiled.bytes).unwrap();
        let table = font.table_data(skrifa::raw::types::Tag::new(b"CFF2")).unwrap();
        glyphcraft_cff::subr::charstrings_of_table(table.as_bytes(), true).unwrap().charstrings
    };
    for (name, (x, y)) in v.compiled.glyph_order.iter().zip(charstrings(&v).iter().zip(charstrings(&plain))) {
        assert_eq!(["a", "c", "d"].contains(&name.as_str()), *x != y, "glyph {name}");
    }

    // A fixed stem from 150 to 200 overlaps the box's stem only in Black, so Black needs hint
    // masks that Thin does not: the masters' hints differ in structure and are left out.
    let fixed = PsHint::stem(false, Edge::Value(150.0), Edge::Value(200.0));
    let v = hinted("a", &[PsHint::stem(false, node(0, 0), node(0, 1)), fixed]);
    assert_eq!(cff2_stems(&v, "a", 100.0), (Vec::new(), Vec::new(), 0));
    assert!(v.compiled.warnings.iter().any(|w| w.starts_with("glyph `a`: its PostScript hints differ in structure")), "{:?}", v.compiled.warnings);
}

#[test]
fn cff2_blends_the_hints_of_intermediate_layers() {
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, set_ps_hints};
    let node = |p, n| Edge::Node(NodeRef::new(p, n));
    let hints = |top: f64| [PsHint::stem(true, node(0, 0), Edge::Value(top)), PsHint::stem(false, node(0, 0), node(0, 1))];
    let build = |brace: Option<f64>| {
        let mut f = two_masters();
        let mut g = f.glyph_mut("b").unwrap();
        set_ps_hints(&mut g.layers[0], &hints(80.0)).unwrap();
        if let Some(top) = brace {
            set_ps_hints(&mut g.layers[2], &hints(top)).unwrap();
        }
        drop(g);
        let options = Options { subroutinize: Some(false), ..Options::default() };
        compile_variable(&f, None, &options, &VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() }).unwrap()
    };
    let dropped = |v: &VariableFont| v.compiled.warnings.iter().any(|w| w.starts_with("glyph `b`"));
    // `b` is 100 wide in Thin, 250 in its intermediate layer at 500 and 300 in Black. Without
    // hints of its own, the intermediate layer takes Thin's through their nodes.
    let v = build(None);
    assert!(!dropped(&v), "{:?}", v.compiled.warnings);
    for (wght, width) in [(100.0, 100), (300.0, 175), (500.0, 250), (900.0, 300)] {
        assert_eq!(cff2_stems(&v, "b", wght), (vec![(0, 80)], vec![(0, width)], 0), "at {wght}");
    }
    // Its own hints in the same structure blend with the masters'.
    let v = build(Some(120.0));
    assert!(!dropped(&v), "{:?}", v.compiled.warnings);
    for (wght, top) in [(100.0, 80), (300.0, 100), (500.0, 120), (700.0, 100), (900.0, 80)] {
        assert_eq!(cff2_stems(&v, "b", wght).0, vec![(0, top)], "at {wght}");
    }
}

#[test]
fn cff2_blends_the_hints_of_a_sparse_alternate_layer() {
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, set_ps_hints};
    // `a`'s alternate layers (150 wide in Thin, 350 in Black) plus an intermediate alternate
    // layer at wght 750, 400 wide: a source of the alternate glyph only. Thin's alternate layer
    // carries the hints; the other layers take them through their nodes.
    let mut f = with_alternates();
    let mut a = f.glyph_mut("a").unwrap();
    let stem = PsHint::stem(false, Edge::Node(NodeRef::new(0, 0)), Edge::Node(NodeRef::new(0, 1)));
    let thin_alt = a.layers.iter_mut().find(|l| l.id == "thin-alt").unwrap();
    set_ps_hints(thin_alt, &[stem]).unwrap();
    let mut brace = layer("thin", 450.0, vec![rect(400.0)]);
    brace.id = "brace-alt".into();
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(750.0)]);
    brace.info.attrs.axis_rules = PerAxis::as_read(vec![glyphcraft_model::AxisRule { min: Some(600.0), max: None }]);
    a.layers.push(brace);
    drop(a);
    let options = Options { subroutinize: Some(false), ..Options::default() };
    let v = compile_variable(&f, None, &options, &VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() }).unwrap();
    assert!(!v.compiled.warnings.iter().any(|w| w.contains("without hints")), "{:?}", v.compiled.warnings);
    for (wght, width) in [(100.0, 150), (750.0, 400), (900.0, 350)] {
        assert_eq!(cff2_stems(&v, "a.BRACKET.varAlt01", wght).1, vec![(0, width)], "at {wght}");
    }
}

#[test]
fn cff2_autohints_the_sources_of_a_glyph_together() {
    // `s`: two bars whose vertical stems overlap in Thin, so its hints need masks, and lie apart
    // in Black, which hinted alone would need none: hinted one by one the masters' hints would
    // differ in structure.
    let mut f = two_masters();
    let list = |text: &str| glyphcraft_model::plist::openstep::parse_value(text).unwrap();
    for m in Arc::make_mut(&mut f.masters).iter_mut() {
        m.zones = vec![glyphcraft_model::AlignmentZone { pos: 0.0, size: -10.0 }, glyphcraft_model::AlignmentZone { pos: 700.0, size: 10.0 }];
        m.params.0.push(Param::new("postscriptStemSnapH", list("(80)")));
        m.params.0.push(Param::new("postscriptStemSnapV", list("(80)")));
    }
    let bars = |x: f64| vec![Shape::Path(Path::rect(100.0, 0.0, 180.0, 300.0)), Shape::Path(Path::rect(x, 400.0, x + 80.0, 700.0))];
    let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
    glyphs.push(glyph("s", 0x73, vec![layer("thin", 400.0, bars(140.0)), layer("black", 500.0, bars(300.0))]));
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    let options = Options { subroutinize: Some(false), hinting: crate::HintingOptions { autohint: true, strip: false }, ..Options::default() };
    let cff2 = VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() };
    let v = compile_variable(&f, None, &options, &cff2).unwrap();
    // `Autohint`: a setting's value stands in for the option, on as well as off.
    let setting = |on: bool| {
        let mut inst = Instance { name: "VF".into(), kind: Some("variable".into()), ..Instance::default() };
        inst.params.set("Autohint", glyphcraft_model::plist::Value::Bool(on));
        inst
    };
    let mut with = f.clone();
    with.instances = Arc::new(vec![setting(true), setting(false)]);
    let plain = Options { subroutinize: Some(false), ..Options::default() };
    let on = compile_variable(&with, Some(0), &plain, &cff2).unwrap();
    assert_eq!(cff2_stems(&on, "s", 900.0), cff2_stems(&v, "s", 900.0));
    let off = compile_variable(&with, Some(1), &options, &cff2).unwrap();
    assert_eq!(cff2_stems(&off, "s", 100.0), (Vec::new(), Vec::new(), 0));

    assert!(!v.compiled.warnings.iter().any(|w| w.contains("without hints") || w.contains("autohinted together")), "{:?}", v.compiled.warnings);
    let (thin_h, thin_v, thin_masks) = cff2_stems(&v, "s", 100.0);
    let (black_h, black_v, black_masks) = cff2_stems(&v, "s", 900.0);
    assert_eq!(thin_v, vec![(100, 180), (140, 220)]);
    assert_eq!(black_v, vec![(100, 180), (300, 380)]);
    assert_eq!(thin_h.len(), black_h.len());
    assert!(thin_masks > 0 && thin_masks == black_masks, "{thin_masks} and {black_masks} masks");
    // The middle of the design space has Thin's structure with the stems in between.
    assert_eq!(cff2_stems(&v, "s", 500.0).1, vec![(100, 180), (220, 300)]);
}

/// The contours of an opened TrueType font run clockwise around the ink.
#[test]
fn cff2_autohints_a_font_opened_from_truetype_by_its_ink() {
    let list = |text: &str| glyphcraft_model::plist::openstep::parse_value(text).unwrap();
    let build = |clockwise: bool, autohint: bool| {
        let mut f = two_masters();
        for m in Arc::make_mut(&mut f.masters).iter_mut() {
            m.zones = vec![glyphcraft_model::AlignmentZone { pos: 0.0, size: -10.0 }, glyphcraft_model::AlignmentZone { pos: 700.0, size: 10.0 }];
            m.params.0.push(Param::new("postscriptStemSnapH", list("(80)")));
            m.params.0.push(Param::new("postscriptStemSnapV", list("(80)")));
        }
        let bars = |x: f64| vec![Path::rect(100.0, 0.0, 180.0, 300.0), Path::rect(x, 400.0, x + 80.0, 700.0)];
        // A box whose top is a shallow dip of two curves, which a static font draws as flex.
        let n = Node::new;
        let dip = |w: f64| {
            vec![Path::new(
                true,
                vec![
                    n(0.0, 0.0, NodeKind::Line),
                    n(2.0 * w, 0.0, NodeKind::Line),
                    n(2.0 * w, 100.0, NodeKind::Line),
                    n(1.7 * w, 95.0, NodeKind::OffCurve),
                    n(1.3 * w, 95.0, NodeKind::OffCurve),
                    n(w, 95.0, NodeKind::Curve),
                    n(0.7 * w, 95.0, NodeKind::OffCurve),
                    n(0.3 * w, 95.0, NodeKind::OffCurve),
                    n(0.0, 100.0, NodeKind::Curve),
                ],
            )]
        };
        let turned = |paths: Vec<Path>| -> Vec<Shape> {
            let turn = |mut p: Path| {
                if clockwise {
                    p.reverse();
                }
                Shape::Path(p)
            };
            paths.into_iter().map(turn).collect()
        };
        let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
        // `s`: vertical stems that overlap in Thin, so its hints need masks. `r`: the same in Thin
        // alone, so it does not vary and is hinted by itself. `f`: the dip.
        glyphs.push(glyph("s", 0x73, vec![layer("thin", 400.0, turned(bars(140.0))), layer("black", 500.0, turned(bars(300.0)))]));
        glyphs.push(glyph("r", 0x72, vec![layer("thin", 400.0, turned(bars(140.0)))]));
        glyphs.push(glyph("f", 0x66, vec![layer("thin", 700.0, turned(dip(300.0))), layer("black", 900.0, turned(dip(400.0)))]));
        f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
        if clockwise {
            f.source.format = glyphcraft_model::SourceFormat::Binary;
        }
        let options = Options { subroutinize: Some(false), hinting: crate::HintingOptions { autohint, strip: false }, ..Options::default() };
        compile_variable(&f, None, &options, &VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() }).unwrap()
    };
    let (drawn, opened, plain) = (build(false, true), build(true, true), build(true, false));
    assert!(!opened.compiled.warnings.iter().any(|w| w.contains("without hints")), "{:?}", opened.compiled.warnings);
    for name in ["s", "r", "f"] {
        for wght in [100.0, 500.0, 900.0] {
            let (h, v, masks) = cff2_stems(&opened, name, wght);
            let (expected_h, expected_v, expected_masks) = cff2_stems(&drawn, name, wght);
            assert_eq!((&h, &v), (&expected_h, &expected_v), "`{name}` at {wght}");
            assert_eq!(masks > 0, expected_masks > 0, "`{name}` at {wght}");
            assert_eq!(drawn_at(&opened, name, wght), drawn_at(&plain, name, wght), "`{name}` at {wght}");
        }
    }
    assert_eq!(cff2_stems(&opened, "s", 100.0).1, vec![(100, 180), (140, 220)]);
    assert!(cff2_stems(&opened, "s", 100.0).2 > 0 && cff2_stems(&opened, "r", 100.0).2 > 0);
}

/// A stem crossed by a bar whose left end lies inside it: hinted with the overlap, the hidden end
/// makes a second vertical stem.
#[test]
fn cff2_autohints_the_sources_of_a_glyph_without_their_overlaps() {
    let mut f = two_masters();
    let list = |text: &str| glyphcraft_model::plist::openstep::parse_value(text).unwrap();
    for m in Arc::make_mut(&mut f.masters).iter_mut() {
        m.zones = vec![glyphcraft_model::AlignmentZone { pos: 0.0, size: -10.0 }, glyphcraft_model::AlignmentZone { pos: 700.0, size: 10.0 }];
        m.params.0.push(Param::new("postscriptStemSnapH", list("(80)")));
        m.params.0.push(Param::new("postscriptStemSnapV", list("(80)")));
    }
    let tee = |x: f64| vec![Shape::Path(Path::rect(x, 0.0, x + 80.0, 700.0)), Shape::Path(Path::rect(x + 40.0, 300.0, x + 400.0, 380.0))];
    let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
    glyphs.push(glyph("t", 0x74, vec![layer("thin", 600.0, tee(100.0)), layer("black", 620.0, tee(110.0))]));
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    let options = Options { subroutinize: Some(false), hinting: crate::HintingOptions { autohint: true, strip: false }, ..Options::default() };
    let v = compile_variable(&f, None, &options, &VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() }).unwrap();
    assert_eq!(cff2_stems(&v, "t", 100.0).1, vec![(100, 180)], "{:?}", v.compiled.warnings);
    assert_eq!(cff2_stems(&v, "t", 900.0).1, vec![(110, 190)]);
}

#[test]
fn cff2_hints_overlapping_contours_as_their_merged_shape_in_every_master() {
    let mut f = two_masters();
    let list = |text: &str| glyphcraft_model::plist::openstep::parse_value(text).unwrap();
    for m in Arc::make_mut(&mut f.masters).iter_mut() {
        m.zones = vec![glyphcraft_model::AlignmentZone { pos: 0.0, size: -10.0 }, glyphcraft_model::AlignmentZone { pos: 700.0, size: 10.0 }];
        m.params.0.push(Param::new("postscriptStemSnapH", list("(80)")));
        m.params.0.push(Param::new("postscriptStemSnapV", list("(80)")));
    }
    let bar = |x0: f64, y0: f64, x1: f64, y1: f64| Shape::Path(Path::rect(x0, y0, x1, y1));
    // `t`: a stem and a bar that starts inside it, 10 units further right in Black. The hidden
    // left end of the bar is no stem edge.
    let tee = |dx: f64| vec![bar(100.0 + dx, 0.0, 180.0 + dx, 700.0), bar(140.0 + dx, 300.0, 500.0 + dx, 380.0)];
    // `n`: two strokes of 80 that merge into a stem of 120 in Thin and 140 in Black.
    let strokes = |x: f64| vec![bar(100.0, 0.0, 180.0, 700.0), bar(x, 0.0, x + 80.0, 700.0)];
    let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
    glyphs.push(glyph("t", 0x74, vec![layer("thin", 600.0, tee(0.0)), layer("black", 600.0, tee(10.0))]));
    glyphs.push(glyph("n", 0x6E, vec![layer("thin", 400.0, strokes(140.0)), layer("black", 500.0, strokes(160.0))]));
    // `m`: Thin's strokes with no Black layer, so it does not vary.
    glyphs.push(glyph("m", 0x6D, vec![layer("thin", 400.0, strokes(140.0))]));
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    let export = |autohint: bool| {
        let options = Options { subroutinize: Some(false), hinting: crate::HintingOptions { autohint, strip: false }, ..Options::default() };
        compile_variable(&f, None, &options, &VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() }).unwrap()
    };
    let (v, plain) = (export(true), export(false));
    assert!(!v.compiled.warnings.iter().any(|w| w.contains("hinted with its overlaps") || w.contains("without hints")), "{:?}", v.compiled.warnings);
    for (wght, dx) in [(100.0, 0), (500.0, 5), (900.0, 10)] {
        let (h, stems, masks) = cff2_stems(&v, "t", wght);
        assert_eq!((stems, masks), (vec![(100 + dx, 180 + dx)], 0), "`t` at {wght}");
        assert!(h.contains(&(300, 380)), "`t` at {wght}: {h:?}");
    }
    for (wght, right) in [(100.0, 220), (500.0, 230), (900.0, 240)] {
        assert_eq!(cff2_stems(&v, "n", wght).1, vec![(100, right)], "`n` at {wght}");
        assert_eq!(cff2_stems(&v, "m", wght).1, vec![(100, 220)], "`m` at {wght}");
    }
    // The outline written keeps its contours.
    for name in ["t", "n", "m"] {
        for wght in [100.0, 500.0, 900.0] {
            assert_eq!(moves_at(&v, name, wght), 2, "`{name}` at {wght}");
            assert_eq!(drawn_at(&v, name, wght), drawn_at(&plain, name, wght), "`{name}` at {wght}");
        }
    }
}

/// The number of contours `name` draws in the `CFF2` table of `v` at `wght`.
fn moves_at(v: &VariableFont, name: &str, wght: f32) -> usize {
    #[derive(Default)]
    struct Moves(usize);
    impl OutlinePen for Moves {
        fn move_to(&mut self, _: f32, _: f32) {
            self.0 += 1;
        }
        fn line_to(&mut self, _: f32, _: f32) {}
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
        fn close(&mut self) {}
    }
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gid = GlyphId::new(v.compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
    let location = font.axes().location([("wght", wght)]);
    let mut pen = Moves::default();
    font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut pen).unwrap();
    pen.0
}

#[test]
fn cff2_exports_are_subroutinised_and_draw_as_without_subroutines() {
    // Thirty glyphs in three shapes: whole charstrings and the rectangle's segments repeat.
    let mut f = two_masters();
    let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
    for i in 0..30u32 {
        let w = 200.0 + f64::from(i % 3) * 10.0;
        let layers = vec![layer("thin", 300.0, vec![bowl(w), rect(50.0)]), layer("black", 700.0, vec![bowl(w * 3.0), rect(80.0)])];
        glyphs.push(glyph(&format!("o{i}"), 0xE000 + i, layers));
    }
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    let var = VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() };
    let plain = compile_variable(&f, None, &Options { subroutinize: Some(false), ..Options::default() }, &var).unwrap();
    let subroutinised = build_cff2(&f, None);
    let table =
        |v: &VariableFont| FontRef::new(&v.compiled.bytes).unwrap().table_data(skrifa::raw::types::Tag::new(b"CFF2")).unwrap().as_bytes().to_vec();
    let (without, with) = (table(&plain), table(&subroutinised));
    assert!(with.len() < without.len(), "{} bytes with subroutines, {} without", with.len(), without.len());
    let set = glyphcraft_cff::subr::charstrings_of_table(&with, true).unwrap();
    assert!(!set.global_subrs.is_empty() || set.local_subrs.iter().any(|s| !s.is_empty()));
    assert!(glyphcraft_cff::subr::charstrings_of_table(&without, true).unwrap().global_subrs.is_empty());
    for name in &subroutinised.compiled.glyph_order {
        for w in [100.0, 300.0, 500.0, 900.0] {
            assert_eq!(drawn_at(&plain, name, w), drawn_at(&subroutinised, name, w), "`{name}` at {w}");
        }
    }
}

#[test]
fn unfilled_loops_are_kept_where_a_master_lacks_the_loop() {
    let eared = |ear: f64| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        Shape::Path(Path::new(true, vec![n(0.0, 0.0), n(100.0, 0.0), n(100.0, 100.0 + ear), n(100.0 + ear, 100.0), n(0.0, 100.0)]))
    };
    let with_black = |ear: f64| {
        let mut f = two_masters();
        Arc::make_mut(&mut f.info).params.0.push(glyphcraft_model::Param::new("unfilledLoops", glyphcraft_model::plist::Value::Bool(true)));
        let mut glyphs: Vec<Arc<Glyph>> = f.glyphs.as_arcs().to_vec();
        glyphs[0] = Arc::new(glyph("a", 0x61, vec![layer("thin", 300.0, vec![eared(40.0)]), layer("black", 500.0, vec![eared(ear)])]));
        f.glyphs = GlyphTable::from_glyphs(glyphs);
        build(&f, None)
    };
    // A loop too large to be an open corner goes too.
    let both = with_black(150.0);
    for w in [100.0, 500.0, 900.0] {
        assert_eq!(at(&both, "a", &[("wght", w)]).0, (0.0, 0.0, 100.0, 100.0));
    }
    // A negative ear is a chamfer: the black master has no loop.
    let one = with_black(-20.0);
    assert_eq!(at(&one, "a", &[("wght", 100.0)]).0, (0.0, 0.0, 140.0, 140.0));
    assert!(one.compiled.warnings.iter().any(|w| w.contains("open corners were kept") && w.contains(": a")), "{:?}", one.compiled.warnings);
}

#[test]
fn open_corners_go_only_when_every_master_has_them() {
    let eared = |ear: f64| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        Shape::Path(Path::new(true, vec![n(0.0, 0.0), n(100.0, 0.0), n(100.0, 100.0 + ear), n(100.0 + ear, 100.0), n(0.0, 100.0)]))
    };
    let with_black = |ear: f64| {
        let mut f = two_masters();
        let mut glyphs: Vec<Arc<Glyph>> = f.glyphs.as_arcs().to_vec();
        glyphs[0] = Arc::new(glyph("a", 0x61, vec![layer("thin", 300.0, vec![eared(40.0)]), layer("black", 500.0, vec![eared(ear)])]));
        f.glyphs = GlyphTable::from_glyphs(glyphs);
        build(&f, None)
    };
    let both = with_black(60.0);
    for w in [100.0, 500.0, 900.0] {
        assert_eq!(at(&both, "a", &[("wght", w)]).0, (0.0, 0.0, 100.0, 100.0));
    }
    // The black master's ear is larger than its sides, so it is part of the shape there.
    let one = with_black(150.0);
    assert_eq!(at(&one, "a", &[("wght", 100.0)]).0, (0.0, 0.0, 140.0, 140.0));
    assert_eq!(at(&one, "a", &[("wght", 900.0)]).0, (0.0, 0.0, 250.0, 250.0));
    assert!(one.compiled.warnings.iter().any(|w| w.contains("open corners were kept") && w.contains(": a")), "{:?}", one.compiled.warnings);
}

/// Thin and Black with vertical metrics: typographic ascender 800 and 860, descender -200 and
/// -240.
/// - `A`: its own vertical width (1000, 1100) and origin (20 and 50 below the ascender);
/// - `B`: neither;
/// - `C`: a composite of both, with neither;
/// - `D`: like `A`, with an intermediate layer at 500 (1010, 90 below);
/// - `E`: like `B`, with an intermediate layer at 500.
fn vertical_font() -> Font {
    use glyphcraft_model::plist::{Number, Value};
    let mut f = two_masters();
    let param = |name: &str, v: i64| Param::new(name, Value::Number(Number::int(v)));
    Arc::make_mut(&mut f.info).params.0.extend([param("vheaVertAscender", 500), param("vheaVertDescender", -500), param("vheaVertLineGap", 0)]);
    for (m, (ascender, descender)) in Arc::make_mut(&mut f.masters).iter_mut().zip([(800, -200), (860, -240)]) {
        m.params.0.extend([param("typoAscender", ascender), param("typoDescender", descender)]);
    }
    // The drawn `.notdef` is as high as the master's ascender and descender are apart.
    for (id, ascender, descender) in [("thin", 800.0, -200.0), ("black", 860.0, -240.0)] {
        f.set_metric_pos(id, glyphcraft_model::metric::ASCENDER, ascender).unwrap();
        f.set_metric_pos(id, glyphcraft_model::metric::DESCENDER, descender).unwrap();
    }
    let own = |mut l: Layer, width: f64, origin: f64| {
        l.info.vert_width = Some(width);
        l.info.vert_origin = Some(origin);
        l
    };
    let brace = |mut l: Layer| {
        l.id = "brace".into();
        l.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        l
    };
    let (thin, black) = (|| layer("thin", 600.0, vec![rect(500.0)]), || layer("black", 640.0, vec![rect(560.0)]));
    let pair = |w: f64, dx: f64, master: &str| {
        layer(master, w, vec![Shape::Component(Component::new("A", 0.0, 0.0)), Shape::Component(Component::new("B", dx, 0.0))])
    };
    let glyphs = vec![
        glyph("A", 0x41, vec![own(thin(), 1000.0, 20.0), own(black(), 1100.0, 50.0)]),
        glyph("B", 0x42, vec![thin(), black()]),
        glyph("C", 0x43, vec![pair(900.0, 300.0, "thin"), pair(980.0, 340.0, "black")]),
        glyph("D", 0x44, vec![own(thin(), 1000.0, 20.0), own(black(), 1100.0, 50.0), brace(own(thin(), 1010.0, 90.0))]),
        glyph("E", 0x45, vec![thin(), black(), brace(thin())]),
    ];
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

// The numbers are fontc 1.0.0's and fontmake 3.12.1's on this source (`gvar`, `VVAR`, `VORG`),
// but for the vertical origins of glyphs without an intermediate layer in a CFF2 font (see
// docs/spec/40-compile.md § 4a).
#[test]
fn vertical_metrics_vary_through_vvar_and_the_phantom_points() {
    use skrifa::raw::types::F2Dot14;
    let gid = |v: &VariableFont, name: &str| GlyphId::new(v.compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
    // Per glyph: the deltas of the advance, the vertical origin and the bottom at 500 and at 900.
    let expected = [
        (".notdef", [(50.0, 30.0, -20.0), (100.0, 60.0, -40.0)]),
        ("A", [(50.0, 15.0, -35.0), (100.0, 30.0, -70.0)]),
        ("B", [(50.0, 30.0, -20.0), (100.0, 60.0, -40.0)]),
        ("C", [(50.0, 30.0, -20.0), (100.0, 60.0, -40.0)]),
        ("D", [(10.0, -70.0, -80.0), (100.0, 30.0, -70.0)]),
        ("E", [(0.0, 0.0, 0.0), (100.0, 60.0, -40.0)]),
    ];
    let coords = [[F2Dot14::from_f32(0.5)], [F2Dot14::from_f32(1.0)]];

    let f = vertical_font();
    let tt = build(&f, None);
    let font = FontRef::new(&tt.compiled.bytes).unwrap();
    let (vmtx, vvar, gvar) = (font.vmtx().unwrap(), font.vvar().unwrap(), font.gvar().unwrap());
    let (glyf, loca) = (font.glyf().unwrap(), font.loca(None).unwrap());
    assert!(font.vhea().is_ok() && font.vorg().is_err() && vvar.v_org_mapping().is_none());
    for (name, deltas) in expected {
        let g = gid(&tt, name);
        assert_eq!(vmtx.advance(g), Some(1000), "{name}");
        for (at, (height, top, bottom)) in coords.iter().zip(deltas) {
            assert_eq!(vvar.advance_delta(g, at).unwrap().to_f64(), height, "{name} advance at {at:?}");
            let phantoms = gvar.phantom_point_deltas(&glyf, &loca, at, g).unwrap();
            assert_eq!((phantoms[2].y.to_f64(), phantoms[3].y.to_f64()), (top, bottom), "{name} phantom points at {at:?}");
        }
    }

    let cff2 = build_cff2(&f, None);
    let font = FontRef::new(&cff2.compiled.bytes).unwrap();
    let (vvar, vorg) = (font.vvar().unwrap(), font.vorg().unwrap());
    assert!(font.vhea().is_ok() && font.gvar().is_err());
    for (name, deltas) in expected {
        let g = gid(&cff2, name);
        assert_eq!(vorg.vertical_origin_y(g), if matches!(name, "A" | "D") { 780 } else { 800 }, "{name}");
        for (at, (height, top, _)) in coords.iter().zip(deltas) {
            assert_eq!(vvar.advance_delta(g, at).unwrap().to_f64(), height, "{name} CFF2 advance at {at:?}");
            assert_eq!(vvar.v_origin_y_delta(g, at).unwrap().to_f64(), top, "{name} CFF2 origin at {at:?}");
        }
    }

    // Without vertical metrics there is no table and the phantom points stay put.
    let plain = build(&two_masters(), None);
    let font = FontRef::new(&plain.compiled.bytes).unwrap();
    assert!(font.vvar().is_err() && font.vmtx().is_err());
    let (glyf, loca) = (font.glyf().unwrap(), font.loca(None).unwrap());
    let phantoms = font.gvar().unwrap().phantom_point_deltas(&glyf, &loca, &coords[1], gid(&plain, "a")).unwrap();
    assert_eq!((phantoms[2].y.to_f64(), phantoms[3].y.to_f64()), (0.0, 0.0));
}

// H4.fea.1 (`fea.table.vmtx`): the feature code's vmtx block replaces glyphs' vertical advances
// and origins: a fixed value in `vmtx` and `VORG` at every master, a variable one also through
// `VVAR` and the phantom points.
#[test]
fn the_vmtx_block_overrides_vertical_advances_and_origins() {
    use skrifa::raw::types::F2Dot14;
    let gid = |order: &[String], name: &str| GlyphId::new(order.iter().position(|g| g == name).unwrap() as u32);
    let end = [F2Dot14::from_f32(1.0)];
    let mut f = vertical_font();
    let code = "table vmtx {\n  VertOriginY B 900;\n  VertAdvanceY B 1200;\n  VertAdvanceY A (1000 wght=900:1300);\n  VertOriginY A (780 wght=900:820);\n} vmtx;";
    Arc::make_mut(&mut f.features).prefixes.push(glyphcraft_model::Snippet { name: "Vertical".into(), code: code.into(), ..Default::default() });

    let tt = build(&f, None);
    let font = FontRef::new(&tt.compiled.bytes).unwrap();
    let (vmtx, vvar, gvar) = (font.vmtx().unwrap(), font.vvar().unwrap(), font.gvar().unwrap());
    let (glyf, loca) = (font.glyf().unwrap(), font.loca(None).unwrap());
    let (a, b) = (gid(&tt.compiled.glyph_order, "A"), gid(&tt.compiled.glyph_order, "B"));
    assert_eq!((vmtx.advance(a), vmtx.advance(b)), (Some(1000), Some(1200)));
    // B's own metrics would vary with the masters' ascender and descender; the code fixes them.
    assert_eq!((vvar.advance_delta(a, &end).unwrap().to_f64(), vvar.advance_delta(b, &end).unwrap().to_f64()), (300.0, 0.0));
    let phantoms = gvar.phantom_point_deltas(&glyf, &loca, &end, a).unwrap();
    assert_eq!((phantoms[2].y.to_f64(), phantoms[3].y.to_f64()), (40.0, -260.0));
    let phantoms = gvar.phantom_point_deltas(&glyf, &loca, &end, b).unwrap();
    assert_eq!((phantoms[2].y.to_f64(), phantoms[3].y.to_f64()), (0.0, 0.0));

    let cff2 = build_cff2(&f, None);
    let font = FontRef::new(&cff2.compiled.bytes).unwrap();
    let (vvar, vorg) = (font.vvar().unwrap(), font.vorg().unwrap());
    let (a, b) = (gid(&cff2.compiled.glyph_order, "A"), gid(&cff2.compiled.glyph_order, "B"));
    assert_eq!((vorg.vertical_origin_y(a), vorg.vertical_origin_y(b)), (780, 900));
    assert_eq!((vvar.v_origin_y_delta(a, &end).unwrap().to_f64(), vvar.v_origin_y_delta(b, &end).unwrap().to_f64()), (40.0, 0.0));
    assert_eq!(vvar.advance_delta(a, &end).unwrap().to_f64(), 300.0);

    // A static master export reads each value at the master; the top side bearing follows the
    // origin.
    let plain = vertical_font();
    for (master, a_advance, a_origin) in [("thin", 1000, 780), ("black", 1300, 820)] {
        let target = Target::Master(master.into());
        let with = crate::compile(&f, &target, crate::Flavour::Cff, &Options::default()).unwrap();
        let without = crate::compile(&plain, &target, crate::Flavour::Cff, &Options::default()).unwrap();
        let (font, before) = (FontRef::new(&with.bytes).unwrap(), FontRef::new(&without.bytes).unwrap());
        let (vmtx, vorg) = (font.vmtx().unwrap(), font.vorg().unwrap());
        let (a, b) = (gid(&with.glyph_order, "A"), gid(&with.glyph_order, "B"));
        assert_eq!((vmtx.advance(a), vmtx.advance(b)), (Some(a_advance), Some(1200)), "{master}");
        assert_eq!((vorg.vertical_origin_y(a), vorg.vertical_origin_y(b)), (a_origin, 900), "{master}");
        let old_origin = before.vorg().unwrap().vertical_origin_y(b);
        let moved = vmtx.side_bearing(b).unwrap() - before.vmtx().unwrap().side_bearing(b).unwrap();
        assert_eq!(moved, 900 - old_origin, "{master}");
    }

    // Without vertical metrics the block is left out with a warning.
    let mut flat = two_masters();
    Arc::make_mut(&mut flat.features).prefixes.push(glyphcraft_model::Snippet {
        name: "Vertical".into(),
        code: "table vmtx { VertAdvanceY a 1200; } vmtx;".into(),
        ..Default::default()
    });
    let compiled = crate::compile(&flat, &Target::Master("thin".into()), crate::Flavour::TrueType, &Options::default()).unwrap();
    assert!(FontRef::new(&compiled.bytes).unwrap().vmtx().is_err());
    assert!(compiled.warnings.iter().any(|w| w.contains("the vmtx table block was left out")), "{:?}", compiled.warnings);
}

#[test]
fn a_vertical_width_of_one_layer_is_enough_for_the_vertical_tables() {
    let mut f = two_masters();
    f.glyph_mut("a").unwrap().layers[1].info.vert_width = Some(900.0);
    for v in [build(&f, None), build_cff2(&f, None)] {
        let font = FontRef::new(&v.compiled.bytes).unwrap();
        assert!(font.vhea().is_ok() && font.vmtx().is_ok() && font.vvar().is_ok());
    }
}

/// A 700-high rectangle `right` wide whose bottom right node keeps `curve` on the weight axis.
fn curved(right: f64, curve: Option<HoiCurve>) -> Shape {
    let mut nodes: Vec<Node> =
        [(0.0, 0.0), (right, 0.0), (right, 700.0), (0.0, 700.0)].into_iter().map(|(x, y)| Node::new(x, y, NodeKind::Line)).collect();
    if let Some(curve) = curve {
        let mut info = (*nodes[1].info).clone();
        info.hoi = Hoi(vec![HoiAxis { axis: "wght".into(), curve }]);
        nodes[1].info = Rare::new(info);
    }
    Shape::Path(Path::new(true, nodes))
}

/// [`two_masters`] with `a` bent by `curve` (so its composites `c`, decomposed, and `d` are too).
fn with_curve(curve: Option<HoiCurve>) -> Font {
    let mut f = two_masters();
    f.glyph_mut("a").unwrap().layers[0].shapes = vec![curved(100.0, curve)];
    f.glyph_mut("a").unwrap().layers[1].shapes = vec![curved(300.0, None)];
    f
}

type Box4 = (f64, f64, f64, f64);

/// The bounds of the nodes of `a` in a static instance at `wght`.
fn instance_bounds(f: &Font, wght: f64) -> Box4 {
    let designspace = glyphcraft_interp::Designspace::new(f).unwrap();
    let sources = glyphcraft_interp::GlyphSources::of(f, &designspace, "a").unwrap();
    let options = glyphcraft_interp::InterpOptions::default();
    let layer = glyphcraft_interp::instance::interpolate_layer(f, &sources, &glyphcraft_interp::Location(vec![wght]), &options).unwrap();
    let Some(Shape::Path(p)) = layer.shapes.first() else { panic!("no path") };
    p.nodes.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |b, n| (b.0.min(n.x), b.1.min(n.y), b.2.max(n.x), b.3.max(n.y)))
}

/// The widest difference between drawn bounds and expected ones.
fn off(drawn: (f32, f32, f32, f32), expected: Box4) -> f64 {
    let pairs = [(drawn.0, expected.0), (drawn.1, expected.1), (drawn.2, expected.2), (drawn.3, expected.3)];
    pairs.into_iter().map(|(a, b)| (f64::from(a) - b).abs()).fold(0.0, f64::max)
}

#[test]
fn interpolation_curves_are_followed_along_their_span() {
    let amplitudes = HoiTiming { lower_time: Some(0.6), upper_time: Some(0.2), lower_amplitude: Some(-40.0), upper_amplitude: Some(-70.0) };
    let curves = [
        HoiCurve::Point { x: 450.0, y: -120.0 },
        HoiCurve::Timing(amplitudes),
        HoiCurve::Rotation { center: Some(HoiCenter::At { x: 200.0, y: 0.0 }), direction: Some(HoiDirection::CounterClockwise) },
    ];
    for curve in curves {
        let f = with_curve(Some(curve.clone()));
        let (tt, cff2) = (build(&f, None), build_cff2(&f, None));
        assert!(instance_bounds(&f, 500.0).1 < -40.0, "{curve:?} bends the outline");
        for k in 0..=32u8 {
            let wght = 100.0 + 25.0 * f32::from(k);
            let expected = instance_bounds(&f, f64::from(wght));
            // Half a unit each for the straight lines between sources, a source's rounded points and
            // its rounded deltas; CFF2 outlines are drawn in whole units, rounded down.
            for (what, v, drop) in [("TrueType", &tt, 0.0), ("CFF2", &cff2, 1.0)] {
                let drawn = drawn_at(v, "a", wght).0;
                assert!(off(drawn, expected) <= 1.55 + drop, "{what} {curve:?} at {wght}: {drawn:?} against {expected:?}");
                // `d` moves `a` by up to 50; `c` scales it by up to a half.
                let s = f64::from(k) / 32.0;
                let moved = (expected.0 + 50.0 * s, expected.1, expected.2 + 50.0 * s, expected.3);
                assert!(off(drawn_at(v, "d", wght).0, moved) <= 2.05 + drop, "{what} {curve:?}: the composite at {wght}");
                let m = 1.0 + 0.5 * s;
                let scaled = (expected.0 * m, expected.1 * m, expected.2 * m, expected.3 * m);
                assert!(off(drawn_at(v, "c", wght).0, scaled) <= 3.0 + 1.5 * drop, "{what} {curve:?}: the decomposed composite at {wght}");
            }
        }
    }
}

#[test]
fn planning_curves_stops_when_cancelled_and_has_one_limit_for_the_font() {
    let f = with_curve(Some(HoiCurve::Point { x: 450.0, y: -120.0 }));
    let designspace = glyphcraft_interp::Designspace::new(&f).unwrap();
    let sources = glyphcraft_interp::GlyphSources::of(&f, &designspace, "a").unwrap();
    let sources = std::collections::HashMap::from([("a".to_string(), sources)]);
    let mut notes = Vec::new();
    let planned = hoi::Samples::plan(&f, &designspace, &sources, &mut notes).unwrap();
    assert!(!planned.is_empty() && notes.is_empty(), "{notes:?}");
    let short = hoi::Samples::plan_within(&f, &designspace, &sources, &mut notes, 20).unwrap();
    assert!(short.is_empty() && notes.len() == 1 && notes[0].contains("straight lines"), "{notes:?}");
    // Cancelled once it has begun on the glyph.
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = std::rc::Rc::clone(&asked);
    let ask: crate::stop::Ask = std::rc::Rc::new(move || {
        count.set(count.get() + 1);
        count.get() > 5
    });
    let stopped = crate::stop::with(Some(ask), || hoi::Samples::plan(&f, &designspace, &sources, &mut Vec::new()));
    assert!(matches!(stopped, Err(CompileError::Cancelled)));
}

#[test]
fn curves_that_bend_nothing_add_nothing_and_advances_keep_their_own_regions() {
    let table = |v: &VariableFont, tag: &[u8; 4]| {
        let font = FontRef::new(&v.compiled.bytes).unwrap();
        font.table_data(skrifa::raw::types::Tag::new(tag)).unwrap().as_bytes().to_vec()
    };
    let plain = build(&with_curve(None), None);
    let straight = build(&with_curve(Some(HoiCurve::Timing(HoiTiming::default()))), None);
    let bent = build(&with_curve(Some(HoiCurve::Point { x: 200.0, y: -120.0 })), None);
    for tag in [b"gvar", b"HVAR", b"glyf"] {
        assert_eq!(table(&plain, tag), table(&straight, tag), "{}", String::from_utf8_lossy(tag));
    }
    assert_ne!(table(&plain, b"gvar"), table(&bent, b"gvar"));
    assert_eq!(table(&plain, b"HVAR"), table(&bent, b"HVAR"), "advances vary with the glyph's own layers");
}

#[test]
fn a_curve_fades_along_the_other_axes_as_in_instances() {
    let mut f = two_masters();
    let axis = |name: &str, tag: &str| Axis { name: name.into(), tag: tag.into(), ..Axis::default() };
    f.axes = vec![axis("Weight", "wght"), axis("Width", "wdth")].into();
    let master =
        |id: &str, location: [f64; 2]| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(location.to_vec()), ..Master::default() };
    f.masters = Arc::new(vec![
        master("thin", [100.0, 0.0]),
        master("black", [900.0, 0.0]),
        master("wide", [100.0, 100.0]),
        master("wideblack", [900.0, 100.0]),
    ]);
    let curve = HoiCurve::Point { x: 200.0, y: -120.0 };
    let a = glyph(
        "a",
        0x61,
        vec![
            layer("thin", 300.0, vec![curved(100.0, Some(curve))]),
            layer("black", 500.0, vec![curved(300.0, None)]),
            layer("wide", 400.0, vec![curved(200.0, None)]),
            layer("wideblack", 700.0, vec![curved(500.0, None)]),
        ],
    );
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(a)]);
    let v = build(&f, None);
    for (wdth, bottom) in [(0.0, -120.0), (25.0, -90.0), (50.0, -60.0), (100.0, 0.0)] {
        let (drawn, _) = at(&v, "a", &[("wght", 500.0), ("wdth", wdth)]);
        assert!((drawn.1 - bottom).abs() <= 1.05, "at width {wdth}: {drawn:?}");
    }
}

/// P12.layout.3: property tokens vary with the masters in rules and table fields, and read the
/// anchors a composite inherits from its base.
#[test]
fn property_tokens_vary_and_read_inherited_anchors() {
    use glyphcraft_features::evaluate::PairEvaluator;
    use skrifa::raw::tables::variations::DeltaSetIndex;
    use skrifa::raw::types::F2Dot14;

    let mut f = two_masters();
    for (master, x) in [("thin", 100.0), ("black", 200.0)] {
        let mut a = f.glyph_mut("a").unwrap();
        a.layer_mut(master).unwrap().anchors.push(glyphcraft_model::Anchor::new("top", x, 600.0));
    }
    // `d` is `a` moved by 0 and by 50, so its inherited `top` is at x 100 and 250.
    let code = "table OS/2 { XHeight ${a:width}; } OS/2;\ntable hhea { CaretOffset ${d:anchors.top.x}; } hhea;";
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(glyphcraft_model::Snippet { name: "Blocks".into(), code: code.into(), ..Default::default() });
    features.features.push(glyphcraft_model::Snippet { name: "kern".into(), code: "pos e e ${a:width};".into(), ..Default::default() });

    let v = build(&f, None);
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let location = font.axes().location([("wght", 500.0)]);
    assert_eq!(font.metrics(Size::unscaled(), &location).x_height, Some(400.0));
    assert_eq!(font.hhea().unwrap().caret_offset(), 100);
    let mvar = font.mvar().unwrap();
    let store = mvar.item_variation_store().unwrap().unwrap();
    let record = mvar.value_records().iter().find(|r| r.value_tag() == "hcof").unwrap();
    let hcof = DeltaSetIndex { outer: record.delta_set_outer_index(), inner: record.delta_set_inner_index() };
    assert_eq!(store.compute_delta(hcof, &[F2Dot14::from_f32(0.5)]).unwrap().to_f64().round(), 75.0);
    let dflt = skrifa::raw::types::Tag::new(b"DFLT");
    let pair = |bytes: &[u8], order: &[String]| {
        let e = order.iter().position(|g| g == "e").unwrap() as u16;
        PairEvaluator::new(bytes).unwrap().value(dflt, e, e)
    };
    assert_eq!(pair(&v.compiled.bytes, &v.compiled.glyph_order), 300);

    let black = crate::compile(&f, &Target::Master("black".into()), Flavour::TrueType, &Options::default()).unwrap();
    let font = FontRef::new(&black.bytes).unwrap();
    assert_eq!(font.os2().unwrap().sx_height(), Some(500));
    assert_eq!(font.hhea().unwrap().caret_offset(), 250);
    assert_eq!(pair(&black.bytes, &black.glyph_order), 500);
}

/// Variable values in the feature code's table blocks (H.fea.1): `MVAR`, the `GDEF` carets and
/// the `BASE` coordinates vary with the masters; a static master or instance gets the values at
/// its location.
#[test]
fn variable_values_in_table_blocks_vary_and_static_fonts_read_them() {
    use skrifa::raw::tables::base::BaseCoord;
    use skrifa::raw::tables::gdef::CaretValue;
    use skrifa::raw::tables::layout::DeviceOrVariationIndex;
    use skrifa::raw::tables::variations::DeltaSetIndex;
    use skrifa::raw::types::F2Dot14;

    let index = |device: DeviceOrVariationIndex| match device {
        DeviceOrVariationIndex::VariationIndex(v) => DeltaSetIndex { outer: v.delta_set_outer_index(), inner: v.delta_set_inner_index() },
        DeviceOrVariationIndex::Device(_) => panic!("a device table"),
    };
    let mid = [F2Dot14::from_f32(0.5)];
    let mut f = two_masters();
    let code = "table OS/2 { XHeight (500 wght=900:540); } OS/2;\n\
                table hhea { CaretOffset (0 wght=900:-20); } hhea;\n\
                table GDEF { LigatureCaretByPos a (100 wght=900:140); } GDEF;\n\
                table BASE { HorizAxis.BaseTagList ideo romn; HorizAxis.BaseScriptList latn romn -120 (0 wght=900:10); } BASE;";
    Arc::make_mut(&mut f.features).prefixes.push(glyphcraft_model::Snippet { name: "Blocks".into(), code: code.into(), ..Default::default() });
    // Its weight class matches its location, so the axis keeps the masters' range (an instance
    // at another user value would make the axis map from the instances).
    let medium = Instance {
        name: "Medium".into(),
        location: PerAxis::as_read(vec![500.0]),
        weight_class: Some(glyphcraft_model::StyleClass::Number(500.0)),
        ..Instance::default()
    };
    Arc::make_mut(&mut f.instances).push(medium);

    let v = build(&f, None);
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    assert_eq!(font.os2().unwrap().sx_height(), Some(500));
    let location = font.axes().location([("wght", 500.0)]);
    assert_eq!(font.metrics(Size::unscaled(), &location).x_height, Some(520.0));
    let mvar = font.mvar().unwrap();
    let store = mvar.item_variation_store().unwrap().unwrap();
    let record = mvar.value_records().iter().find(|r| r.value_tag() == "hcof").unwrap();
    let hcof = DeltaSetIndex { outer: record.delta_set_outer_index(), inner: record.delta_set_inner_index() };
    assert_eq!(store.compute_delta(hcof, &mid).unwrap().to_f64().round(), -10.0);

    let gdef = font.gdef().unwrap();
    let caret = gdef.lig_caret_list().unwrap().unwrap().lig_glyphs().get(0).unwrap().caret_values().get(0).unwrap();
    let CaretValue::Format3(caret) = caret else { panic!("not a variable caret") };
    let delta = gdef.item_var_store().unwrap().unwrap().compute_delta(index(caret.device().unwrap()), &mid).unwrap().to_f64().round();
    assert_eq!((caret.coordinate(), delta), (100, 20.0));

    let base = font.base().unwrap();
    let list = base.horiz_axis().unwrap().unwrap().base_script_list().unwrap();
    let script = list.base_script_records()[0].base_script(list.offset_data()).unwrap();
    let BaseCoord::Format3(romn) = script.base_values().unwrap().unwrap().base_coords().get(1).unwrap() else { panic!("not variable") };
    let delta = base.item_var_store().unwrap().unwrap().compute_delta(index(romn.device().unwrap().unwrap()), &mid).unwrap().to_f64().round();
    assert_eq!((romn.coordinate(), delta), (0, 5.0));

    for (target, x_height, caret) in [(Target::Instance(0), 520, 120), (Target::Master("black".into()), 540, 140)] {
        let compiled = crate::compile(&f, &target, Flavour::TrueType, &Options::default()).unwrap();
        let font = FontRef::new(&compiled.bytes).unwrap();
        assert_eq!(font.os2().unwrap().sx_height(), Some(x_height), "{target:?}");
        let gdef = font.gdef().unwrap();
        let value = gdef.lig_caret_list().unwrap().unwrap().lig_glyphs().get(0).unwrap().caret_values().get(0).unwrap();
        assert!(matches!(value, CaretValue::Format1(t) if t.coordinate() == caret), "{target:?}");
        assert!(font.mvar().is_err(), "{target:?}");
    }
}

/// A range that is wider than the axis map: feature code and the font's axis go on past the end of the map alike, so a
/// condition starts to hold at the user value it names.
#[test]
fn a_condition_past_the_end_of_the_axis_map_holds_from_its_user_value() {
    use glyphcraft_model::plist::{Dict, Number, Value};
    let mut f = two_masters();
    // User 200 is design 40, so user 100 is -60.
    let masters = Arc::make_mut(&mut f.masters);
    masters[0].location = PerAxis::as_read(vec![-60.0]);
    masters[1].location = PerAxis::as_read(vec![640.0]);
    f.glyphs = GlyphTable::from_glyphs(f.glyphs.as_arcs().iter().filter(|g| matches!(g.name.as_str(), "a" | "o")).cloned().collect());
    f.axes.edit()[0].range = Some(glyphcraft_model::AxisRange { minimum: 100.0, default: 100.0, maximum: 900.0 });
    let mut points = Dict::new();
    points.insert("200", Value::Number(Number::int(40)));
    points.insert("900", Value::Number(Number::int(640)));
    let mut map = Dict::new();
    map.insert("wght", Value::Dict(points));
    Arc::make_mut(&mut f.info).params.set("Axis Mappings", Value::Dict(map));
    Arc::make_mut(&mut f.features).prefixes.push(glyphcraft_model::Snippet {
        name: "Conditions".into(),
        code: "conditionset heavy { wght 150 900; } heavy;\nvariation rvrn heavy { sub a by o; } rvrn;".into(),
        ..Default::default()
    });
    let v = build(&f, None);
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    for (user, holds) in [(100.0, false), (149.0, false), (151.0, true), (200.0, true), (900.0, true)] {
        let place = font.axes().location([("wght", user)]).coords()[0].to_f32();
        assert_eq!(!variation_subs(&v, place).is_empty(), holds, "at {user}, normalized {place}");
    }
}

/// The features with rules at the normalized `place`, with and without conditions.
fn features_at(v: &VariableFont, place: f32) -> std::collections::BTreeSet<String> {
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let Ok(gsub) = font.gsub() else { return Default::default() };
    let list = gsub.feature_list().unwrap();
    let plain = list.feature_records().iter().filter(|r| r.feature(list.offset_data()).unwrap().lookup_index_count() > 0);
    let mut out: std::collections::BTreeSet<String> = plain.map(|r| r.feature_tag().to_string()).collect();
    if gsub.feature_variations().is_some() {
        out.extend(variation_subs(v, place).into_iter().map(|(tag, _, _)| tag));
    }
    out
}

/// A condition holds where the design values of the font's own axis (`fvar` and `avar`) lie between its limits, whichever way
/// the axis map runs and wherever it is flat; a condition set, where the user values do.
#[test]
fn feature_code_holds_on_the_right_side_of_every_axis_map() {
    use glyphcraft_model::plist::{Dict, Number, Value};
    // The map as (user, design), the user range, and the masters' design values, the default first.
    type Case<'a> = (&'a str, &'a [(i64, i64)], (f64, f64, f64), &'a [f64]);
    let cases: [Case<'_>; 14] = [
        ("no map", &[], (400.0, 400.0, 800.0), &[400.0, 800.0]),
        ("rising", &[(400, 40), (800, 160)], (400.0, 400.0, 800.0), &[40.0, 160.0]),
        ("rising, default inside", &[(100, 20), (400, 40), (800, 160)], (100.0, 400.0, 800.0), &[40.0, 20.0, 160.0]),
        ("falling", &[(400, 160), (800, 40)], (400.0, 400.0, 800.0), &[160.0, 40.0]),
        ("falling, default inside", &[(100, 200), (400, 160), (800, 40)], (100.0, 400.0, 800.0), &[160.0, 200.0, 40.0]),
        ("falling, default at the upper end", &[(400, 160), (800, 40)], (400.0, 800.0, 800.0), &[40.0, 160.0]),
        ("flat at the lower end", &[(300, 40), (400, 40), (800, 160)], (350.0, 350.0, 800.0), &[40.0, 160.0]),
        ("flat at the upper end", &[(300, 40), (700, 160), (800, 160)], (300.0, 750.0, 750.0), &[160.0, 40.0]),
        ("flat inside", &[(100, 20), (300, 60), (500, 60), (700, 100)], (100.0, 100.0, 700.0), &[20.0, 100.0]),
        ("flat at a default inside", &[(100, 20), (300, 60), (500, 60), (700, 100)], (100.0, 400.0, 700.0), &[60.0, 20.0, 100.0]),
        ("falling, flat at the lower end", &[(300, 160), (400, 160), (800, 40)], (350.0, 350.0, 800.0), &[160.0, 40.0]),
        ("falling, flat at the upper end", &[(300, 160), (700, 40), (800, 40)], (300.0, 750.0, 750.0), &[40.0, 160.0]),
        ("falling, flat at a default inside", &[(100, 100), (300, 60), (500, 60), (700, 20)], (100.0, 400.0, 700.0), &[60.0, 100.0, 20.0]),
        ("points outside the range", &[(100, 20), (300, 40), (400, 80), (700, 150), (900, 200)], (300.0, 400.0, 700.0), &[80.0, 40.0, 150.0]),
    ];
    for (name, map, (minimum, default, maximum), designs) in cases {
        let mut f = two_masters();
        let ids = ["one", "two", "three"];
        f.masters = Arc::new(
            ids.iter()
                .zip(designs)
                .map(|(id, d)| Master { id: (*id).into(), name: (*id).into(), location: PerAxis::as_read(vec![*d]), ..Master::default() })
                .collect(),
        );
        let drawn = || ids.iter().zip(designs).map(|(id, _)| layer(id, 300.0, vec![rect(100.0)])).collect::<Vec<_>>();
        f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph("a", 0x61, drawn())), Arc::new(glyph("o", 0x6F, drawn()))]);
        f.axes.edit()[0].range = Some(glyphcraft_model::AxisRange { minimum, default, maximum });
        if !map.is_empty() {
            let mut points = Dict::new();
            for (user, design) in map {
                points.insert(user.to_string(), Value::Number(Number::int(*design)));
            }
            let mut axes = Dict::new();
            axes.insert("wght", Value::Dict(points));
            Arc::make_mut(&mut f.info).params.set("Axis Mappings", Value::Dict(axes));
        }
        let points: Vec<(f64, f64)> = map.iter().map(|(user, design)| (*user as f64, *design as f64)).collect();
        let to_design = |user: f64| glyphcraft_model::axes::Mapping::new(points.clone(), default).to_design(user);
        let users: Vec<f64> = (0..=16).map(|i| minimum + (maximum - minimum) * f64::from(i) / 16.0).chain([default]).collect();
        let place =
            |v: &VariableFont, user: f64| FontRef::new(&v.compiled.bytes).unwrap().axes().location([("wght", user as f32)]).coords()[0].to_f32();
        let snippet = |name: &str, code: String| glyphcraft_model::Snippet { name: name.into(), code, ..Default::default() };

        let (low, high) = (designs.iter().copied().fold(f64::MAX, f64::min), designs.iter().copied().fold(f64::MIN, f64::max));
        let middle = (low + high) / 2.0;
        let limits = [
            (Some(middle), None),
            (None, Some(middle)),
            (Some(low), Some(middle)),
            (Some(middle), Some(high)),
            (Some(low), None),
            (None, Some(low)),
            (Some(high), None),
            (None, Some(high)),
            (Some(designs[0]), None),
            (None, Some(designs[0])),
            // Past the ends of the axis.
            (Some(low - 10.0), Some(high + 10.0)),
            (Some(high + 10.0), None),
            (None, Some(low - 10.0)),
            // Nothing is between.
            (Some(high), Some(low)),
        ];
        let mut conditional = f.clone();
        for (i, (from, to)) in limits.iter().enumerate() {
            let from = from.map(|v| format!("{v} < ")).unwrap_or_default();
            let to = to.map(|v| format!(" < {v}")).unwrap_or_default();
            let code = format!("condition {from}wght{to};\nsub a by o;");
            Arc::make_mut(&mut conditional.features).features.push(snippet(&format!("ss{:02}", i + 1), code));
        }
        let v = build(&conditional, None);
        for user in &users {
            let design = to_design(*user);
            let found = features_at(&v, place(&v, *user));
            for (i, (from, to)) in limits.iter().enumerate() {
                // Beside a limit between two points of the map the 2.14 numbers of `avar` decide.
                let exact = |l: f64| designs.contains(&l) && design == l;
                if [from, to].into_iter().flatten().any(|l| (design - l).abs() < 0.1 && !exact(*l)) {
                    continue;
                }
                let holds = from.is_none_or(|l| l <= design) && to.is_none_or(|l| design <= l);
                assert_eq!(found.contains(&format!("ss{:02}", i + 1)), holds, "{name}: {from:?} < wght < {to:?} at {user}, design {design}");
            }
        }

        let middle = (minimum + maximum) / 2.0;
        for (from, to) in [(minimum, middle), (middle, maximum)] {
            let mut set = f.clone();
            let code = format!("conditionset part {{ wght {from} {to}; }} part;\nvariation rvrn part {{ sub a by o; }} rvrn;");
            Arc::make_mut(&mut set.features).prefixes.push(snippet("Conditions", code));
            let v = build(&set, None);
            let ends = [to_design(from), to_design(to)];
            for user in users.iter().filter(|u| (**u - middle).abs() > 1.0) {
                // The user values of a flat piece are one place of the font.
                let holds = (from..=to).contains(user) || ends.contains(&to_design(*user));
                assert_eq!(features_at(&v, place(&v, *user)).contains("rvrn"), holds, "{name}: conditionset wght {from} {to} at {user}");
            }
        }
    }
}

/// Where masters stand outside the range the source states, feature code goes by the axis the font gets: drawn out to the
/// masters it keeps, not to one its setting turns off.
#[test]
fn feature_code_goes_by_the_masters_the_font_keeps() {
    use glyphcraft_model::plist::{Dict, Number, Value};
    for mapped in [false, true] {
        let mut f = with_settings();
        f.glyphs = GlyphTable::from_glyphs(f.glyphs.as_arcs().iter().filter(|g| matches!(g.name.as_str(), "a" | "o")).cloned().collect());
        let masters = Arc::make_mut(&mut f.masters);
        // No master is called Regular, so the first is the origin.
        masters[1].name = "Middle".into();
        if mapped {
            for (master, design) in masters.iter_mut().zip([40.0, 100.0, 260.0]) {
                master.location = PerAxis::as_read(vec![design]);
            }
            let mut points = Dict::new();
            for (user, design) in [("100", 40), ("400", 100), ("900", 260)] {
                points.insert(user, Value::Number(Number::int(design)));
            }
            let mut map = Dict::new();
            map.insert("wght", Value::Dict(points));
            Arc::make_mut(&mut f.info).params.set("Axis Mappings", Value::Dict(map));
        }
        f.axes.edit()[0].range = Some(glyphcraft_model::AxisRange { minimum: 100.0, default: 100.0, maximum: 400.0 });
        let snippet = |name: &str, code: String| glyphcraft_model::Snippet { name: name.into(), code, ..Default::default() };
        // The limits of a condition are design values.
        let (at_250, at_500) = if mapped { (70, 132) } else { (250, 500) };
        let mut set = f.clone();
        let code = "conditionset part { wght 250 400; } part;\nvariation rvrn part { sub a by o; } rvrn;";
        Arc::make_mut(&mut set.features).prefixes.push(snippet("Conditions", code.into()));
        let mut conditional = f;
        for (name, limit) in [("ss01", at_250), ("ss02", at_500)] {
            Arc::make_mut(&mut conditional.features).features.push(snippet(name, format!("condition {limit} < wght;\nsub a by o;")));
        }
        // The second setting turns Black off, which stands at 900.
        for (setting, maximum) in [(0, 900.0), (1, 400.0)] {
            let (set, conditional) = (build(&set, Some(setting)), build(&conditional, Some(setting)));
            let font = FontRef::new(&set.compiled.bytes).unwrap();
            assert_eq!(font.axes().get(0).unwrap().max_value(), maximum, "setting {setting}, mapped {mapped}");
            for user in [100.0, 200.0, 300.0, 390.0, 450.0, 600.0, 900.0].into_iter().filter(|user| *user <= maximum) {
                let place = font.axes().location([("wght", user)]).coords()[0].to_f32();
                let case = format!("setting {setting}, mapped {mapped}, at {user}");
                assert_eq!(features_at(&set, place).contains("rvrn"), (250.0..=400.0).contains(&user), "{case}");
                let found = features_at(&conditional, place);
                assert_eq!((found.contains("ss01"), found.contains("ss02")), (user >= 250.0, user >= 500.0), "{case}");
            }
        }
    }
}

/// P12.layout.1: the standard variable syntax in rules, in static fonts: a master and an instance
/// get what the variable font has at their location.
#[test]
fn static_fonts_get_variable_rules_at_their_location() {
    use glyphcraft_features::evaluate::PairEvaluator;
    use skrifa::raw::types::Tag;
    let mut f = two_masters();
    let snippet = |name: &str, code: &str| glyphcraft_model::Snippet { name: name.into(), code: code.into(), ..Default::default() };
    let features = Arc::make_mut(&mut f.features);
    features.prefixes.push(snippet(
        "Conditions",
        "conditionset heavy { wght 600 900; } heavy;\nvariation rvrn heavy { sub a by b; } rvrn;\nvariation ss01 heavy { sub c by d; } ss01;",
    ));
    features.features.push(snippet("kern", "pos a o (-40 wght=900:-80);\npos a b (<0 0 10 0> wght=900:<0 0 -30 0>);"));
    features.features.push(snippet("ss01", "sub o by b;"));
    let instance = |name: &str, wght: f64| Instance {
        name: name.into(),
        location: PerAxis::as_read(vec![wght]),
        weight_class: Some(glyphcraft_model::StyleClass::Number(wght)),
        ..Instance::default()
    };
    Arc::make_mut(&mut f.instances).extend([instance("Medium", 500.0), instance("Bold", 700.0)]);

    for (target, pairs, features) in [
        (Target::Master("thin".into()), [-40, 10], &[("ss01", 1)][..]),
        (Target::Instance(0), [-60, -10], &[("ss01", 1)][..]),
        (Target::Instance(1), [-70, -20], &[("rvrn", 1), ("ss01", 2)][..]),
        (Target::Master("black".into()), [-80, -30], &[("rvrn", 1), ("ss01", 2)][..]),
    ] {
        let compiled = crate::compile(&f, &target, Flavour::TrueType, &Options::default()).unwrap_or_else(|e| panic!("{target:?}: {e:?}"));
        let gid = |n: &str| compiled.glyph_order.iter().position(|g| g == n).unwrap() as u16;
        let eval = PairEvaluator::new(&compiled.bytes).unwrap();
        let value = |second: &str| eval.value(Tag::new(b"DFLT"), gid("a"), gid(second));
        assert_eq!([value("o"), value("b")], pairs, "{target:?}");
        let font = FontRef::new(&compiled.bytes).unwrap();
        let gsub = font.gsub().unwrap();
        assert!(gsub.feature_variations().is_none(), "{target:?}");
        let list = gsub.feature_list().unwrap();
        let mut found: Vec<(String, u16)> = list
            .feature_records()
            .iter()
            .map(|r| (r.feature_tag().to_string(), r.feature(list.offset_data()).unwrap().lookup_index_count()))
            .collect();
        found.sort();
        let want: Vec<(String, u16)> = features.iter().map(|(tag, n)| (tag.to_string(), *n)).collect();
        assert_eq!(found, want, "{target:?}");
    }
}

/// `a` with a ligature caret per master: the caret x values of each master.
fn with_carets(thin: &[f64], black: &[f64]) -> Font {
    let mut f = two_masters();
    let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
    if let Some(a) = glyphs.iter_mut().find(|g| g.name == "a") {
        for (layer, xs) in a.layers.iter_mut().zip([thin, black]) {
            for (i, x) in xs.iter().enumerate() {
                layer.anchors.push(glyphcraft_model::Anchor::new(format!("caret_{}", i + 1), *x, 0.0));
            }
        }
    }
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

/// The carets of `a` in `GDEF` at normalized `wght`, with their variation deltas applied.
fn caret_positions(v: &VariableFont, wght: f32) -> Vec<f32> {
    use skrifa::raw::tables::gdef::CaretValue;
    use skrifa::raw::tables::layout::DeviceOrVariationIndex;
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gdef = font.gdef().unwrap();
    let gid = v.compiled.glyph_order.iter().position(|g| g == "a").unwrap() as u16;
    let list = gdef.lig_caret_list().unwrap().unwrap();
    let index = list.coverage().unwrap().get(skrifa::raw::types::GlyphId16::new(gid)).unwrap() as usize;
    let store = gdef.item_var_store().unwrap().unwrap();
    let location = font.axes().location([("wght", 100.0 + (wght + 1.0) * 400.0)]);
    let mut out = Vec::new();
    for caret in list.lig_glyphs().get(index).unwrap().caret_values().iter() {
        match caret.unwrap() {
            CaretValue::Format1(c) => out.push(f32::from(c.coordinate())),
            CaretValue::Format3(c) => {
                let DeviceOrVariationIndex::VariationIndex(i) = c.device().unwrap() else { panic!("not a variation index") };
                let index = skrifa::raw::tables::variations::DeltaSetIndex { outer: i.delta_set_outer_index(), inner: i.delta_set_inner_index() };
                let delta = store.compute_delta(index, location.coords()).unwrap();
                out.push(f32::from(c.coordinate()) + delta.to_i32() as f32);
            }
            CaretValue::Format2(_) => panic!("point caret"),
        }
    }
    out
}

#[test]
fn ligature_carets_vary_with_the_masters() {
    let v = build(&with_carets(&[300.0], &[400.0]), None);
    assert_eq!(caret_positions(&v, -1.0), vec![300.0]);
    assert_eq!(caret_positions(&v, 1.0), vec![400.0]);
    assert_eq!(caret_positions(&v, 0.0), vec![350.0]);
}

#[test]
fn a_cid_keyed_source_gets_a_font_dict_per_sub_font() {
    use glyphcraft_model::cid::{CidFont, Ros, SubFont};
    use glyphcraft_model::plist::{Array, Number, Value};
    use read_fonts::ps::cff::CffFontRef;
    let mut f = two_masters();
    let mut latin = SubFont::new("Latin");
    latin.glyphs = vec!["a".into(), "o".into(), "c".into()];
    let mut kana = SubFont::new("Kana");
    kana.glyphs = vec!["b".into(), "d".into()];
    let zones = [-120, -100, 880, 900].map(|v| Value::Number(Number::int(v))).to_vec();
    kana.set_private("postscriptBlueValues", Some(Value::Array(Array { items: zones, ..Default::default() })));
    let ros = Ros { registry: "Adobe".into(), ordering: "Identity".into(), supplement: 0 };
    let cids = vec![("a".into(), 1), ("o".into(), 2), ("b".into(), 3), ("c".into(), 4), ("d".into(), 5), ("e".into(), 6)];
    CidFont { ros, font_name: None, cids, subfonts: vec![latin, kana] }.store(&mut f);
    let plain = build_cff2(&two_masters(), None);
    let built = build_cff2(&f, None);
    assert!(built.compiled.warnings.iter().any(|w| w.contains("`e`") && w.contains("no sub-font")), "{:?}", built.compiled.warnings);
    let font = FontRef::new(&built.compiled.bytes).unwrap();
    let table = font.table_data(skrifa::raw::types::Tag::new(b"CFF2")).unwrap();
    let cff = CffFontRef::new_cff2(table.as_bytes(), None).unwrap();
    assert_eq!(cff.num_subfonts(), 2);
    for (gid, name) in built.compiled.glyph_order.iter().enumerate() {
        let want = u16::from(name == "b" || name == "d");
        assert_eq!(cff.subfont_index(GlyphId::new(gid as u32)), Some(want), "`{name}`");
    }
    // The Kana sub-font's zones are its own at every location.
    for at in [0.0f32, 1.0] {
        let coords = [skrifa::raw::types::F2Dot14::from_f32(at)];
        let (_, params) = cff.subfont_hinted(1, &coords).unwrap();
        let blues: Vec<(f64, f64)> = params.blues.values().iter().map(|(a, b)| (a.to_f64(), b.to_f64())).collect();
        assert_eq!(blues, [(-120.0, -100.0), (880.0, 900.0)], "at {at}");
    }
    assert_like_truetype(&plain, &built, &[100.0, 500.0, 900.0]);
}

/// fontc's NonExportWithBraceLayer in small: Light (wght 400) and Bold (900), with
/// - `A`: a rectangle 200, 300 or 400 wide at 400, 700 (an intermediate layer) and 900;
/// - `acute`: a mark; `_moved` (not exported): `acute` at x 500, 700 (intermediate) or 900;
///   `_plain` (not exported): `acute` at x 0; `_dot` (not exported): a square;
/// - `Amoved` = `A` + `_moved`, `Aplain` = `A` + `_plain`, `Adot` = `A` + `_dot`, each 400 or
///   600 wide, as wide as `A` at both masters.
fn brace_composites() -> Font {
    let mut f = Font::new("Brace Composites");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "light".into(), name: "Regular".into(), location: PerAxis::as_read(vec![400.0]), ..Master::default() },
        Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    let brace = |width: f64, shapes: Vec<Shape>| {
        let mut l = layer("light", width, shapes);
        l.id = "brace".into();
        l.info.attrs.coordinates = PerAxis::as_read(vec![Some(700.0)]);
        l
    };
    let at_x = |base: &str, x: f64| Shape::Component(Component::new(base, x, 0.0));
    let mark = Shape::Path(Path::rect(0.0, 800.0, 50.0, 900.0));
    let hidden = |name: &str, layers: Vec<Layer>| {
        let mut g = Glyph::new(name);
        g.export = false;
        g.layers = layers;
        g
    };
    let composite = |name: &str, unicode: u32, other: &str| {
        glyph(
            name,
            unicode,
            vec![layer("light", 400.0, vec![at_x("A", 0.0), at_x(other, 0.0)]), layer("bold", 600.0, vec![at_x("A", 0.0), at_x(other, 0.0)])],
        )
    };
    let glyphs = vec![
        glyph("A", 0x41, vec![layer("light", 400.0, vec![rect(200.0)]), brace(500.0, vec![rect(300.0)]), layer("bold", 600.0, vec![rect(400.0)])]),
        glyph("acute", 0x301, vec![layer("light", 0.0, vec![mark.clone()]), layer("bold", 0.0, vec![mark.clone()])]),
        hidden(
            "_moved",
            vec![
                layer("light", 0.0, vec![at_x("acute", 500.0)]),
                brace(0.0, vec![at_x("acute", 700.0)]),
                layer("bold", 0.0, vec![at_x("acute", 900.0)]),
            ],
        ),
        hidden("_plain", vec![layer("light", 0.0, vec![at_x("acute", 0.0)]), layer("bold", 0.0, vec![at_x("acute", 0.0)])]),
        hidden(
            "_dot",
            vec![
                layer("light", 0.0, vec![Shape::Path(Path::rect(0.0, 800.0, 50.0, 850.0))]),
                layer("bold", 0.0, vec![Shape::Path(Path::rect(0.0, 800.0, 50.0, 850.0))]),
            ],
        ),
        composite("Amoved", 0xC0, "_moved"),
        composite("Aplain", 0xC1, "_plain"),
        composite("Adot", 0xC2, "_dot"),
    ];
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

/// The advance `name`'s phantom points give at `wght` (glyf and gvar, not HVAR).
fn phantom_advance(v: &VariableFont, name: &str, wght: f32) -> f32 {
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gid = GlyphId::new(v.compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
    let location = font.axes().location([("wght", wght)]);
    let metrics = font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut Bounds::default()).unwrap();
    metrics.advance_width.unwrap()
}

#[test]
fn composites_take_the_intermediate_layers_of_what_they_inline_or_decompose() {
    let v = build(&brace_composites(), None);
    // The intermediate layer of `_moved` places the mark at 700 (linear: 740).
    assert_eq!(at(&v, "Amoved", &[("wght", 700.0)]).0.2, 750.0);
    // `Adot` is decomposed (contours and a component), so `A`'s intermediate layer reaches it
    // (linear: 320).
    assert_eq!(at(&v, "Adot", &[("wght", 700.0)]).0.2, 300.0);
    // `_plain` has no intermediate layer: `Aplain` keeps its own two sources, while `A` drawn
    // inside it follows its own.
    assert_eq!(at(&v, "Aplain", &[("wght", 700.0)]).0.2, 300.0);
    // Every advance is the glyph's own (520 at 700, between 400 and 600), from HVAR and from
    // the phantom points alike, which `USE_MY_METRICS` on `A` would make `A`'s 500.
    for name in ["Amoved", "Aplain", "Adot"] {
        assert_eq!(at(&v, name, &[("wght", 700.0)]).1, 520.0, "{name}");
        assert_eq!(phantom_advance(&v, name, 700.0), 520.0, "{name}");
    }
}

/// [`two_masters`] with `m`, a rectangle and the component `a` that moves by 40; `n`, whose
/// component is scaled in Black only; and `p`, a composite of `m`.
fn with_mixed() -> Font {
    let mut f = two_masters();
    let part = |dx: f64| Shape::Component(Component::new("a", dx, 0.0));
    let mut brace = layer("thin", 700.0, vec![Shape::Path(Path::rect(400.0, 0.0, 480.0, 100.0)), part(0.0)]);
    brace.id = "m-brace".into();
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(300.0)]);
    let own = |x: f64| Shape::Path(Path::rect(400.0, 0.0, x, 100.0));
    let composite = || Shape::Component(Component::new("m", 0.0, 0.0));
    let mut glyphs: Vec<Glyph> = f.glyphs.iter().map(|g| (**g).clone()).collect();
    glyphs.extend([
        glyph("m", 0x6D, vec![layer("thin", 500.0, vec![own(450.0), part(0.0)]), layer("black", 900.0, vec![own(650.0), part(40.0)]), brace]),
        glyph("n", 0x6E, vec![layer("thin", 500.0, vec![own(450.0), scaled("a", 1.0)]), layer("black", 900.0, vec![own(650.0), scaled("a", 1.5)])]),
        glyph("p", 0x70, vec![layer("thin", 500.0, vec![composite()]), layer("black", 900.0, vec![composite()])]),
    ]);
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

fn split_options() -> Options {
    Options { components: crate::components_opt::ComponentOptions { split_mixed: true, ..Default::default() }, ..Options::default() }
}

#[test]
fn a_split_mixed_glyph_varies_as_the_whole_one() {
    let f = with_mixed();
    let plain = build(&f, None);
    let split = compile_variable(&f, None, &split_options(), &VariableOptions::default()).unwrap();
    assert!(!plain.compiled.glyph_order.iter().any(|g| g == "m.0"));
    let made: Vec<&String> = split.compiled.glyph_order.iter().filter(|g| g.contains('.') && *g != ".notdef").collect();
    assert_eq!(made, ["m.0"], "`n` is decomposed, so its contours stay in it");
    let font = FontRef::new(&split.compiled.bytes).unwrap();
    let gid = |name: &str| GlyphId::new(split.compiled.glyph_order.iter().position(|g| g == name).unwrap() as u32);
    let glyf = font.glyf().unwrap();
    let is_composite =
        |name: &str| matches!(font.loca(None).unwrap().get_glyf(gid(name), &glyf).unwrap(), Some(skrifa::raw::tables::glyf::Glyph::Composite(_)));
    assert!(is_composite("m") && is_composite("p") && !is_composite("m.0") && !is_composite("n"));
    for wght in [100.0, 300.0, 600.0, 900.0] {
        for name in ["m", "n", "p"] {
            assert_eq!(at(&split, name, &[("wght", wght)]), at(&plain, name, &[("wght", wght)]), "{name} at {wght}");
        }
    }
    // The contours follow the intermediate layer too.
    assert_eq!(at(&split, "m.0", &[("wght", 300.0)]), ((400.0, 0.0, 480.0, 100.0), 700.0));
    // A CFF2 font holds no components: the option changes nothing there.
    let cff2 = VariableOptions { flavour: VarFlavour::Cff2, ..Default::default() };
    let cff2 = compile_variable(&f, None, &split_options(), &cff2).unwrap();
    assert!(!cff2.compiled.glyph_order.iter().any(|g| g == "m.0"));
}

/// The font has a glyph with the name the split would take first, which is not drawn at the
/// intermediate layer's location: every source must still give the split glyph one name.
#[test]
fn a_split_glyph_varies_with_every_source_when_its_first_name_is_taken() {
    for export in [true, false] {
        let mut f = with_mixed();
        let taken = Glyph { export, ..glyph("m.0", 0x71, vec![layer("thin", 300.0, vec![rect(100.0)]), layer("black", 500.0, vec![rect(300.0)])]) };
        let all = f.glyphs.iter().cloned().chain([Arc::new(taken)]).collect();
        f.glyphs = GlyphTable::from_glyphs(all);
        let v = compile_variable(&f, None, &split_options(), &VariableOptions::default()).unwrap();
        assert_eq!(v.compiled.glyph_order.iter().any(|g| g == "m.0"), export);
        assert_eq!(at(&v, "m.1", &[("wght", 300.0)]), ((400.0, 0.0, 480.0, 100.0), 700.0), "export {export}");
    }
}

#[test]
fn interpolatable_masters_split_the_same_glyphs() {
    let mut f = with_mixed();
    // Without its intermediate layer, so the fonts are the two masters and the one of `b`.
    f.glyph_mut("m").unwrap().layers.retain(|l| l.id != "m-brace");
    let fonts = crate::var::interpolatable::compile_masters(&f, Flavour::TrueType, &split_options()).unwrap();
    let orders: Vec<&Vec<String>> = fonts.iter().take(2).map(|m| &m.compiled.glyph_order).collect();
    assert_eq!(orders[0], orders[1]);
    assert_eq!(orders[0].iter().filter(|g| g.starts_with("m.") || g.starts_with("n.")).collect::<Vec<_>>(), ["m.0"]);
}

/// Cubic curves in `glyf`: the deltas number the cubic points, so each master's handles come back.
#[test]
fn keep_cubic_varies_the_handles() {
    let options = |curves| Options { curves, keep_direction: true, ..Options::default() };
    let build =
        |curves| compile_variable(&two_masters(), None, &options(curves), &VariableOptions { optimize_deltas: Some(false), ..Default::default() });
    let v = build(crate::outline::CurveMode::KeepCubic).unwrap();
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    assert_eq!(font.head().unwrap().glyph_data_format(), 1);
    assert_eq!(v.compiled.warnings.iter().filter(|w| w.contains("glyphDataFormat 1")).count(), 1, "{:?}", v.compiled.warnings);
    let gid = GlyphId::new(v.compiled.glyph_order.iter().position(|g| g == "o").unwrap() as u32);
    let Some(skrifa::raw::tables::glyf::Glyph::Simple(o)) = font.loca(None).unwrap().get_glyf(gid, &font.glyf().unwrap()).unwrap() else {
        panic!("a simple glyph")
    };
    let thin: Vec<(i32, i32)> = o.points().map(|p| (i32::from(p.x), i32::from(p.y))).collect();
    let nodes = |w: f64| -> Vec<(i32, i32)> {
        let Shape::Path(p) = bowl(w) else { panic!("a path") };
        p.nodes.iter().map(|n| (n.x as i32, n.y as i32)).collect()
    };
    assert_eq!(thin, nodes(200.0), "the source's nodes, handles included");
    let data = font.gvar().unwrap().glyph_variation_data(gid).unwrap().unwrap();
    let tuple = data.tuples().next().unwrap();
    let mut black = thin.clone();
    for d in tuple.deltas() {
        if let Some(p) = black.get_mut(usize::from(d.position)) {
            *p = (p.0 + d.x_delta, p.1 + d.y_delta);
        }
    }
    assert_eq!(black, nodes(600.0));
    let converted = build(crate::outline::CurveMode::Cu2Qu).unwrap();
    assert_eq!(FontRef::new(&converted.compiled.bytes).unwrap().head().unwrap().glyph_data_format(), 0);
    let refused = build(crate::outline::CurveMode::KeepQuad).unwrap_err().to_string();
    assert!(refused.contains("`o`") && refused.contains("cubic"), "{refused}");
}

/// `two_masters` as a designspace whose Black master has a feature file of its own.
fn with_feature_files(thin: &str, black: &str) -> Font {
    use glyphcraft_model::plist::{Array, Value};
    let mut f = two_masters();
    f.features = Arc::new(glyphcraft_features::per_master::features_of(thin));
    let pair = vec![Value::String(thin.into()), Value::String(black.into())];
    let value = Value::Array(Array { items: pair, ..Default::default() });
    Arc::make_mut(&mut f.masters)[1].extra.push(glyphcraft_model::Family::Ufo, glyphcraft_model::feature_text::UFO_FEATURES, value);
    f
}

/// `compile.featureCompilation`: each master's static build compiles its own file, and the
/// variable font what the same numbers written as variable values give.
#[test]
fn feature_files_that_differ_in_numbers_vary_in_the_variable_font() {
    use glyphcraft_features::evaluate::PairEvaluator;
    use skrifa::raw::tables::variations::DeltaSetIndex;
    use skrifa::raw::types::{F2Dot14, Tag};
    let code = |pair: &str| format!("feature kern {{ pos a o {pair}; }} kern;\n");
    let f = with_feature_files(&code("-40"), &code("-80"));

    let v = build(&f, None);
    assert!(!v.compiled.warnings.iter().any(|w| w.contains("feature code")), "{:?}", v.compiled.warnings);
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let store = font.gdef().unwrap().item_var_store().unwrap().unwrap();
    let delta = store.compute_delta(DeltaSetIndex { outer: 0, inner: 0 }, &[F2Dot14::from_f32(0.5)]).unwrap().to_f64().round();
    assert_eq!(delta, -20.0);

    let mut explicit = two_masters();
    explicit.features = Arc::new(glyphcraft_features::per_master::features_of(&code("(wght=0n:-40 wght=1n:-80)")));
    let explicit = build(&explicit, None);
    let one_shot = FontRef::new(&explicit.compiled.bytes).unwrap();
    for tag in [Tag::new(b"GPOS"), Tag::new(b"GDEF")] {
        assert_eq!(font.table_data(tag).map(|d| d.as_bytes().to_vec()), one_shot.table_data(tag).map(|d| d.as_bytes().to_vec()), "{tag}");
    }

    for (master, want) in [("thin", -40), ("black", -80)] {
        let compiled = crate::compile(&f, &Target::Master(master.into()), Flavour::TrueType, &Options::default()).unwrap();
        let gid = |n: &str| compiled.glyph_order.iter().position(|g| g == n).unwrap() as u16;
        let eval = PairEvaluator::new(&compiled.bytes).unwrap();
        assert_eq!(eval.value(Tag::new(b"DFLT"), gid("a"), gid("o")), want, "{master}");
    }
}

/// The line about the rules a font loses with its glyphs is the same before the export and in it, also where the
/// masters have feature files of their own and where Rename Glyphs changes what the code calls a glyph.
#[test]
fn the_check_tells_the_rules_the_export_leaves_out() {
    use glyphcraft_model::plist::{Array, Value};
    let told = |font: &Font| build(font, None).compiled.warnings.into_iter().find(|w| crate::layout::tells_rules_left_out(w));
    let checked = |font: &Font| rules_left_out(font, None, &Options::default()).unwrap();
    let without_e = |mut font: Font| {
        font.glyph_mut("e").unwrap().export = false;
        font
    };

    let kern = |value: i32| format!("feature kern {{ pos a e {value}; pos a o {value}; }} kern;\n");
    let numbers = without_e(with_feature_files(&kern(-40), &kern(-80)));
    let line = told(&numbers).unwrap();
    assert!(line.contains("pos a e (") && line.contains("-80"), "{line}");
    assert_eq!(checked(&numbers), Some(line));
    // Of files that differ in more the origin's counts.
    let alone = without_e(with_feature_files("", "feature liga { sub a o by e; } liga;\n"));
    assert_eq!(checked(&alone), told(&alone));

    let renamed = |code: &str| {
        let mut font = without_e(two_masters());
        font.features = Arc::new(glyphcraft_features::per_master::features_of(code));
        let items = vec![Value::String("a=alpha".into())];
        Arc::make_mut(&mut font.info).params.0.push(Param::new("Rename Glyphs", Value::Array(Array { items, ..Default::default() })));
        font
    };
    let new_name = renamed("feature ss01 { sub alpha by o; sub b by e; } ss01;\n");
    let line = told(&new_name).unwrap();
    assert!(line.starts_with("1 rule left out") && line.contains("sub b by e; (e)"), "{line}");
    assert_eq!(checked(&new_name), Some(line));
    // No glyph has the old name any more, which is the export's error and no rule left out.
    let old_name = renamed("feature ss01 { sub a by o; sub b by e; } ss01;\n");
    assert!(compile_variable(&old_name, None, &Options::default(), &VariableOptions::default()).is_err());
    assert_eq!(checked(&old_name), None);
}

/// An instance between masters keeps the default source's code; one at a master has its file.
#[test]
fn instances_compile_the_file_of_the_master_they_lie_on() {
    use glyphcraft_features::evaluate::PairEvaluator;
    use skrifa::raw::types::Tag;
    let mut f = with_feature_files("feature kern { pos a o -40; } kern;", "feature kern { pos a o -80; } kern;");
    let instance = |name: &str, wght: f64| Instance { name: name.into(), location: PerAxis::as_read(vec![wght]), ..Instance::default() };
    Arc::make_mut(&mut f.instances).extend([instance("Medium", 500.0), instance("Black", 900.0)]);
    for (index, want) in [(0, -40), (1, -80)] {
        let compiled = crate::compile(&f, &Target::Instance(index), Flavour::TrueType, &Options::default()).unwrap();
        let gid = |n: &str| compiled.glyph_order.iter().position(|g| g == n).unwrap() as u16;
        let eval = PairEvaluator::new(&compiled.bytes).unwrap();
        assert_eq!(eval.value(Tag::new(b"DFLT"), gid("a"), gid("o")), want, "{index}");
    }
}

/// Glyphs in one group of `groups.plist`, and the pairs of `kerning.plist`.
type Lists<'a> = &'a [(&'a str, &'a [&'a str])];
type Pairs<'a> = &'a [(&'a str, &'a str, f64)];

const DIVERGENT: [&str; 11] = ["A", "B", "C", "D", "E", "H", "T", "W", "X", "Y", "Z"];
const REGULAR_GROUPS: Lists = &[("public.kern1.in_both", &["C", "D", "E"]), ("public.kern2.in_both", &["X", "W", "Y"])];
const REGULAR_PAIRS: Pairs =
    &[("public.kern1.in_both", "T", 200.0), ("public.kern1.in_both", "public.kern2.in_both", 300.0), ("A", "public.kern2.in_both", 100.0)];
const BOLD_GROUPS: Lists = &[
    ("public.kern1.bold_only_e", &["E"]),
    ("public.kern1.in_both", &["C", "D", "H"]),
    ("public.kern2.bold_only_y", &["Y"]),
    ("public.kern2.bold_only_z", &["Z"]),
    ("public.kern2.in_both", &["X", "W"]),
];
const BOLD_PAIRS: Pairs = &[
    ("A", "public.kern2.bold_only_y", -50.0),
    ("A", "public.kern2.in_both", 100.0),
    ("B", "public.kern2.bold_only_z", -30.0),
    ("public.kern1.bold_only_e", "T", -60.0),
    ("public.kern1.bold_only_e", "public.kern2.bold_only_y", -10.0),
    ("public.kern1.in_both", "T", 200.0),
    ("public.kern1.in_both", "public.kern2.in_both", 300.0),
];

fn group_of<'a>(groups: Lists<'a>, side: &str, glyph: &str) -> Option<&'a str> {
    groups.iter().find(|(name, members)| name.starts_with(side) && members.contains(&glyph)).map(|(name, _)| *name)
}

/// The UFO's kerning value lookup, on one master's own files.
fn looked_up(groups: Lists, pairs: Pairs, first: &str, second: &str) -> i32 {
    let (g1, g2) = (group_of(groups, "public.kern1.", first), group_of(groups, "public.kern2.", second));
    [(Some(first), Some(second)), (Some(first), g2), (g1, Some(second)), (g1, g2)]
        .into_iter()
        .find_map(|(a, b)| pairs.iter().find(|(x, y, _)| Some(*x) == a && Some(*y) == b))
        .map_or(0, |(_, _, v)| *v as i32)
}

/// Regular at 0 and Bold at 1000, each with its own groups; the glyphs hold Regular's. `medium`
/// adds a master with other groups and no kerning.
fn divergent(medium: bool) -> Font {
    use glyphcraft_model::plist::{Array, Dict, Value};
    let mut f = Font::new("Divergent");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |id: &str, at: f64, groups: Lists| {
        let mut dict = Dict::new();
        for (name, members) in groups {
            let items = members.iter().map(|m| Value::String((*m).into())).collect();
            dict.insert(*name, Value::Array(Array { items, ..Default::default() }));
        }
        let mut m = Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
        m.extra.push(glyphcraft_model::Family::Ufo, "groups.plist", Value::Dict(dict));
        m
    };
    let mut masters = vec![master("regular", 0.0, REGULAR_GROUPS), master("bold", 1000.0, BOLD_GROUPS)];
    if medium {
        let groups: Lists = &[("public.kern1.other", &["D"]), ("public.kern2.in_both", &["X", "Y"])];
        masters.push(master("medium", 500.0, groups));
    }
    let ids: Vec<String> = masters.iter().map(|m| m.id.clone()).collect();
    f.masters = Arc::new(masters);
    let glyphs = DIVERGENT.iter().map(|name| {
        let layers = ids.iter().map(|id| layer(id, 500.0, vec![rect(100.0)])).collect();
        let mut g = glyph(name, u32::from(name.as_bytes()[0]), layers);
        let short = |side: &str| group_of(REGULAR_GROUPS, side, name).map(|n| n.trim_start_matches(side).to_string());
        g.kern_groups.right = short("public.kern1.");
        g.kern_groups.left = short("public.kern2.");
        Arc::new(g)
    });
    f.glyphs = GlyphTable::from_glyphs(glyphs.collect());
    let kerning = Arc::make_mut(&mut f.kerning);
    let stored = |side: &str| side.replace("public.kern1.", "@MMK_L_").replace("public.kern2.", "@MMK_R_");
    for (master, pairs) in [("regular", REGULAR_PAIRS), ("bold", BOLD_PAIRS)] {
        for (first, second, value) in pairs {
            kerning.ltr.set(master, &stored(first), &stored(second), *value);
        }
    }
    f
}

fn assert_kerning(bytes: &[u8], order: &[String], groups: Lists, pairs: Pairs, what: &str) {
    use glyphcraft_features::evaluate::PairEvaluator;
    let eval = PairEvaluator::new(bytes).unwrap();
    let gid = |n: &str| order.iter().position(|g| g == n).unwrap() as u16;
    let dflt = skrifa::raw::types::Tag::new(b"DFLT");
    for first in DIVERGENT {
        for second in DIVERGENT {
            let want = looked_up(groups, pairs, first, second);
            assert_eq!(eval.value(dflt, gid(first), gid(second)), want, "{what}: {first} {second}");
        }
    }
}

/// `compile.kernGroupReconciliation`: every pair has, at each master, the value that master's own
/// groups give it, in the variable font (read at its default, with either master as the origin)
/// and in the master's static font. A master without kerning changes nothing.
#[test]
fn kerning_groups_that_differ_between_masters_are_read_per_master() {
    use glyphcraft_model::plist::Value;
    assert_eq!(looked_up(BOLD_GROUPS, BOLD_PAIRS, "A", "Y"), -50);
    assert_eq!(looked_up(BOLD_GROUPS, BOLD_PAIRS, "H", "T"), 200);
    assert_eq!(looked_up(REGULAR_GROUPS, REGULAR_PAIRS, "H", "T"), 0);
    for medium in [false, true] {
        for (origin, groups, pairs) in [("regular", REGULAR_GROUPS, REGULAR_PAIRS), ("bold", BOLD_GROUPS, BOLD_PAIRS)] {
            let mut f = divergent(medium);
            Arc::make_mut(&mut f.info).params.0.push(Param::new("Variable Font Origin", Value::String(origin.into())));
            let v = build(&f, None);
            assert_kerning(&v.compiled.bytes, &v.compiled.glyph_order, groups, pairs, &format!("variable at {origin}, {medium}"));

            let compiled = crate::compile(&f, &Target::Master(origin.into()), Flavour::TrueType, &Options::default()).unwrap();
            assert_kerning(&compiled.bytes, &compiled.glyph_order, groups, pairs, &format!("static {origin}"));
        }
    }
}

/// The English text of name ID `id`.
fn name_text(bytes: &[u8], id: skrifa::string::StringId) -> Option<String> {
    FontRef::new(bytes).unwrap().localized_strings(id).english_or_first().map(|s| s.to_string())
}

/// Every name of a variable font has its text tokens expanded as a static font has: for the setting, and for each named
/// instance as that instance's own font has them, a glyph's width at the instance included.
#[test]
fn the_names_of_a_variable_font_have_their_tokens_expanded_as_in_a_static_font() {
    use glyphcraft_model::plist::Value;
    use skrifa::string::StringId;
    let mut f = two_masters();
    let text = |name: &str, v: &str| Param::new(name, Value::String(v.into()));
    Arc::make_mut(&mut f.info).properties.set("designers", "Ada of {{{name}}}", true);
    let mut mid = Instance { name: "Mid".into(), location: PerAxis::as_read(vec![500.0]), exports: true, ..Instance::default() };
    mid.properties.set("postscriptFontName", "W{{{a:width}}}-{{{name}}}", false);
    let mut wide = Instance { name: "Wide {{{a:width}}}".into(), location: PerAxis::as_read(vec![700.0]), exports: true, ..Instance::default() };
    wide.properties.set("postscriptFontName", "Plain-Wide", false);
    let mut setting = Instance { name: "Roman".into(), kind: Some("variable".into()), exports: true, ..Instance::default() };
    setting.params.0.extend([
        text("variablePostscriptFontName", "{{{familyName}}}PS-{{{name}}}"),
        text("variationsPostScriptNamePrefix", "{{{familyName}}}Pre"),
        text("Variable Font Style Name", "{{{name}}} One"),
    ]);
    f.instances = Arc::new(vec![mid, wide, setting]);
    let v = build(&f, Some(2));
    let bytes = &v.compiled.bytes;
    assert_eq!(name_text(bytes, StringId::POSTSCRIPT_NAME).as_deref(), Some("VarTestPS-Roman"));
    assert_eq!(name_text(bytes, StringId::VARIATIONS_POSTSCRIPT_NAME_PREFIX).as_deref(), Some("VarTestPre"));
    assert_eq!(name_text(bytes, StringId::DESIGNER).as_deref(), Some("Ada of Roman"));
    assert_eq!(crate::exported::variable_postscript_name(&f, Some(2)).unwrap().as_deref(), Some("VarTestPS-Roman"));
    let font = FontRef::new(bytes).unwrap();
    let records: Vec<String> =
        font.name().unwrap().name_record().iter().map(|r| r.string(font.name().unwrap().string_data()).unwrap().to_string()).collect();
    assert!(!records.iter().any(|r| r.contains("{{{") || r.contains("familyName") || r.contains("width")), "{records:?}");

    let named: Vec<(Option<String>, Option<String>)> = font
        .named_instances()
        .iter()
        .map(|i| (name_text(bytes, i.subfamily_name_id()), i.postscript_name_id().and_then(|id| name_text(bytes, id))))
        .collect();
    let some = |s: &str| Some(s.to_string());
    assert_eq!(named, [(some("Mid"), some("W400-Mid")), (some("Wide 450"), some("Plain-Wide"))]);
    for (index, (_, postscript)) in named.iter().enumerate() {
        let out = crate::compile(&f, &Target::Instance(index), Flavour::TrueType, &Options::default()).unwrap();
        assert_eq!(name_text(&out.bytes, StringId::POSTSCRIPT_NAME), *postscript, "the static font of instance {index}");
    }

    // A token that names nothing is reported once, and a PostScript name has no braces.
    Arc::make_mut(&mut f.instances)[2].params.set("variablePostscriptFontName", Value::String("A{{{nothing}}}".into()));
    let v = build(&f, Some(2));
    assert_eq!(name_text(&v.compiled.bytes, StringId::POSTSCRIPT_NAME).as_deref(), Some("Anothing"));
    assert_eq!(v.compiled.warnings.iter().filter(|w| w.contains("`nothing`")).count(), 1, "{:?}", v.compiled.warnings);
    // So too where the font states the names, and an entry that is not exported has no name to warn of.
    for key in ["variablePostscriptFontName", "variationsPostScriptNamePrefix"] {
        Arc::make_mut(&mut f.instances)[2].params.remove(key);
    }
    let params = &mut Arc::make_mut(&mut f.info).params;
    params.set("variablePostscriptFontName", Value::String("B{{{nothing}}}".into()));
    params.set("variationsPostScriptNamePrefix", Value::String("C{{{nothing}}}".into()));
    let off = Instance { name: "Off {{{absent}}}".into(), location: PerAxis::as_read(vec![450.0]), exports: false, ..Instance::default() };
    Arc::make_mut(&mut f.instances).push(off);
    let v = build(&f, Some(2));
    assert_eq!(name_text(&v.compiled.bytes, StringId::VARIATIONS_POSTSCRIPT_NAME_PREFIX).as_deref(), Some("Cnothing"));
    assert_eq!(v.compiled.warnings.iter().filter(|w| w.contains("`nothing`")).count(), 1, "{:?}", v.compiled.warnings);
    assert!(!v.compiled.warnings.iter().any(|w| w.contains("absent")), "{:?}", v.compiled.warnings);
    // A second parameter of the name is not read, and a prefix without a character a PostScript name can have is none: its
    // token is reported once too.
    let info = Arc::make_mut(&mut f.info);
    info.params.0.push(text("variationsPostScriptNamePrefix", "D{{{nothing}}}"));
    let v = build(&f, Some(2));
    assert_eq!(v.compiled.warnings.iter().filter(|w| w.contains("`nothing`")).count(), 1, "{:?}", v.compiled.warnings);
    let info = Arc::make_mut(&mut f.info);
    info.params.remove("variationsPostScriptNamePrefix");
    info.properties.set("variationsPostScriptNamePrefix", "{{{\u{e4}}}}", false);
    let v = build(&f, Some(2));
    assert_eq!(name_text(&v.compiled.bytes, StringId::VARIATIONS_POSTSCRIPT_NAME_PREFIX), None);
    assert_eq!(v.compiled.warnings.iter().filter(|w| w.contains("`\u{e4}`")).count(), 1, "{:?}", v.compiled.warnings);
}

/// A master with *Link Metrics* counts with the width and the kerning of the master it follows, in the variable font
/// and in a static instance at that master, beside it and beyond it.
#[test]
fn a_static_instance_follows_linked_metrics_as_the_variable_font_does() {
    use glyphcraft_features::evaluate::PairEvaluator;
    use glyphcraft_model::plist::Value;
    let mut f = two_masters();
    let drawn = |medium: f64| {
        vec![layer("thin", 300.0, vec![rect(100.0)]), layer("medium", medium, vec![rect(180.0)]), layer("black", 500.0, vec![rect(300.0)])]
    };
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph("a", 0x61, drawn(990.0))), Arc::new(glyph("o", 0x6F, drawn(10.0)))]);
    let mut medium = Master { id: "medium".into(), name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..Master::default() };
    medium.params.0.push(Param::new("Link Metrics With Master", Value::String("Black".into())));
    Arc::make_mut(&mut f.masters).insert(1, medium);
    let kerning = Arc::make_mut(&mut f.kerning);
    for (master, value) in [("thin", -100.0), ("medium", 40.0), ("black", -300.0)] {
        kerning.ltr.set(master, "a", "o", value);
    }
    let places = [(300.0, 400.0, -200), (500.0, 500.0, -300), (700.0, 500.0, -300)];
    f.instances = Arc::new(
        places.iter().map(|(at, ..)| Instance { name: format!("W{at}"), location: PerAxis::as_read(vec![*at]), ..Instance::default() }).collect(),
    );
    let kern = |out: &crate::Compiled| {
        let gid = |n: &str| out.glyph_order.iter().position(|g| g == n).unwrap() as u16;
        PairEvaluator::new(&out.bytes).unwrap().value(skrifa::raw::types::Tag::new(b"DFLT"), gid("a"), gid("o"))
    };
    let v = build(&f, None);
    for (i, (wght, width, kerned)) in places.into_iter().enumerate() {
        let out = crate::compile(&f, &Target::Instance(i), Flavour::TrueType, &Options::default()).unwrap();
        let gid = GlyphId::new(out.glyph_order.iter().position(|g| g == "a").unwrap() as u32);
        let font = FontRef::new(&out.bytes).unwrap();
        let advance = font.glyph_metrics(Size::unscaled(), skrifa::instance::LocationRef::default()).advance_width(gid).unwrap();
        assert_eq!((advance, at(&v, "a", &[("wght", wght as f32)]).1), (width, width), "the advance at {wght}, static and variable");
        assert_eq!(kern(&out), kerned, "the static kerning at {wght}");
    }
    // The variable font's kerning is read at its default: at each master in turn.
    for (origin, kerned) in [("Thin", -100), ("Medium", -300), ("Black", -300)] {
        let mut f = f.clone();
        Arc::make_mut(&mut f.info).params.0.push(Param::new("Variable Font Origin", Value::String(origin.into())));
        assert_eq!(kern(&build(&f, None).compiled), kerned, "the variable font's kerning at {origin}");
    }
}

/// The followed master's groups come with its pairs.
#[test]
fn a_static_instance_reads_linked_kerning_with_the_groups_of_the_master_it_follows() {
    use glyphcraft_model::plist::{Number, Value};
    let mut f = divergent(false);
    let link = Param::new("Link Metrics With First Master", Value::Number(Number::int(1)));
    Arc::make_mut(&mut f.masters)[1].params.0.push(link);
    f.instances = Arc::new(vec![Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() }]);
    for target in [Target::Instance(0), Target::Master("bold".into())] {
        let out = crate::compile(&f, &target, Flavour::TrueType, &Options::default()).unwrap();
        assert_kerning(&out.bytes, &out.glyph_order, REGULAR_GROUPS, REGULAR_PAIRS, &format!("{target:?}"));
    }
}

/// The x of every point a `CFF2` charstring draws, at full precision.
#[derive(Default)]
struct PointSink(Vec<f64>);

impl skrifa::raw::ps::cs::CommandSink for PointSink {
    fn move_to(&mut self, x: skrifa::raw::types::Fixed, _: skrifa::raw::types::Fixed) {
        self.0.push(x.to_f64());
    }
    fn line_to(&mut self, x: skrifa::raw::types::Fixed, _: skrifa::raw::types::Fixed) {
        self.0.push(x.to_f64());
    }
    fn curve_to(
        &mut self,
        _: skrifa::raw::types::Fixed,
        _: skrifa::raw::types::Fixed,
        _: skrifa::raw::types::Fixed,
        _: skrifa::raw::types::Fixed,
        x: skrifa::raw::types::Fixed,
        _: skrifa::raw::types::Fixed,
    ) {
        self.0.push(x.to_f64());
    }
    fn close(&mut self) {}
}

#[test]
fn cff2_keeps_hundredths_at_every_source_on_a_grid_finer_than_a_unit() {
    // The left edge of `a` in Thin, the intermediate layer and Black.
    let font = |xs: [f64; 3], subdivision: Option<f64>| {
        let mut f = two_masters();
        let boxed = |x: f64| vec![Shape::Path(Path::rect(x, 0.0, x + 200.0, 700.0))];
        let mut brace = layer("thin", 450.0, boxed(xs[1]));
        brace.id = "brace".into();
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        let a = glyph("a", 0x61, vec![layer("thin", 300.0, boxed(xs[0])), layer("black", 500.0, boxed(xs[2])), brace]);
        f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(a)]);
        Arc::make_mut(&mut f.info).settings.grid_sub_division = subdivision;
        f
    };
    let left = |v: &VariableFont, wght: f32| {
        let font = FontRef::new(&v.compiled.bytes).unwrap();
        let table = font.table_data(skrifa::raw::types::Tag::new(b"CFF2")).unwrap();
        let cff = skrifa::raw::ps::cff::CffFontRef::new_cff2(table.as_bytes(), None).unwrap();
        let location = font.axes().location([("wght", wght)]);
        let coords = location.coords();
        let subfont = cff.subfont(0, coords).unwrap();
        let gid = GlyphId::new(v.compiled.glyph_order.iter().position(|g| g == "a").unwrap() as u32);
        let mut sink = PointSink::default();
        cff.evaluate_charstring(&subfont, gid, coords, &mut sink).unwrap();
        sink.0.into_iter().fold(f64::MAX, f64::min)
    };
    let fine = [10.25, 40.13, 20.77];
    let v = build_cff2(&font(fine, Some(10.0)), None);
    for (wght, want) in [(100.0, 10.25), (500.0, 40.13), (900.0, 20.77)] {
        let got = left(&v, wght);
        assert!((got - want).abs() < 0.01, "at {wght}: {got}, not {want}");
    }
    // The default grid writes what whole-unit sources write, and so does the compile's own
    // tolerance on a fine grid.
    let table = |v: &VariableFont| {
        let font = FontRef::new(&v.compiled.bytes).unwrap();
        font.table_data(skrifa::raw::types::Tag::new(b"CFF2")).unwrap().as_bytes().to_vec()
    };
    let whole = table(&build_cff2(&font([10.0, 40.0, 21.0], None), None));
    assert_eq!(table(&build_cff2(&font(fine, None), None)), whole);
    let options = Options { cff: crate::CffOptions { round_tolerance: Some(0.5), ..Default::default() }, ..Options::default() };
    let var = VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() };
    let asked = compile_variable(&font(fine, Some(10.0)), None, &options, &var).unwrap();
    assert!((left(&asked, 100.0) - 10.0).abs() < 0.01 && (left(&asked, 900.0) - 21.0).abs() < 0.01);
}
