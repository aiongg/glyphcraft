//! TrueType hinting at export, run in skrifa's interpreter.

use std::collections::BTreeMap;

use glyphcraft_hinting::tt::delta_column_key;
use glyphcraft_hinting::{DeltaDir, Direction, NodeRef, StemRef, TtInstruction, TtKind, TtPoint, ZoneRef, set_tt_instructions};
use glyphcraft_model::plist::{Array, Number, Str, Value};
use glyphcraft_model::{Font, Node, NodeKind, Param, Path, PerAxis, Shape, Target};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, SmoothMode, Target as Intent};
use skrifa::raw::TableProvider;
use skrifa::raw::tables::glyf::Glyph as RawGlyph;
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::{Compiled, Options, compile, compile_ttf};

fn node(path: usize, node: usize) -> TtPoint {
    TtPoint::Node(NodeRef::new(path, node))
}

fn instruction(kind: TtKind, direction: Direction, target: TtPoint, origin: Option<TtPoint>, other: Option<TtPoint>) -> TtInstruction {
    let rounding = TtInstruction::default_rounding(&kind);
    TtInstruction { kind, direction, rounding, target, origin, other, source: None }
}

/// An `o` of four cubic curves and an `H`-like bar, each with instructions; the `o`'s Interpolate
/// moves an off-curve node, which only exists in the source as a cubic handle.
fn hinted_font() -> Font {
    let mut f = Font::new("Hint Sans");
    let n = Node::new;
    let (cx, cy, rx, ry, k) = (300.0, 250.0, 250.0, 260.0, 0.5523);
    {
        let mut o = f.glyph_mut("o").unwrap();
        o.layers[0].width = 600.0;
        o.layers[0].shapes.push(Shape::Path(Path::new(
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
        )));
        let column = delta_column_key(&[]);
        let cells = BTreeMap::from([(column, BTreeMap::from([(12u16, DeltaDir::Up)]))]);
        let list = vec![
            instruction(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, node(0, 9), None, None),
            instruction(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, node(0, 3), None, None),
            instruction(TtKind::Interpolate, Direction::Vertical, node(0, 0), Some(node(0, 9)), Some(node(0, 3))),
            instruction(TtKind::Interpolate, Direction::Vertical, node(0, 1), Some(node(0, 9)), Some(node(0, 3))),
            instruction(TtKind::Stem { stem: StemRef::Auto, triple: None }, Direction::Horizontal, node(0, 0), Some(node(0, 6)), None),
            instruction(TtKind::Delta { cells }, Direction::Vertical, node(0, 6), None, None),
        ];
        set_tt_instructions(&mut o.layers[0], &list).unwrap();
    }
    {
        let mut h = f.glyph_mut("H").unwrap();
        h.layers[0].width = 600.0;
        h.layers[0].shapes.push(Shape::Path(Path::rect(50.0, 0.0, 150.0, 700.0)));
        h.layers[0].shapes.push(Shape::Path(Path::rect(450.0, 0.0, 550.0, 700.0)));
        h.layers[0].shapes.push(Shape::Path(Path::rect(100.0, 300.0, 500.0, 380.0)));
        let list = vec![
            instruction(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, node(0, 0), None, None),
            instruction(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, node(0, 2), None, None),
            instruction(TtKind::Stem { stem: StemRef::Auto, triple: None }, Direction::Vertical, node(2, 2), Some(node(2, 0)), None),
            instruction(TtKind::Shift, Direction::Vertical, node(1, 0), Some(node(0, 0)), None),
        ];
        set_tt_instructions(&mut h.layers[0], &list).unwrap();
    }
    f
}

struct Sink;
impl OutlinePen for Sink {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {}
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
    fn close(&mut self) {}
}

/// Runs every glyph program of `bytes` at 8 to 72 PPM in the three rendering intents.
fn runs_everywhere(bytes: &[u8]) {
    let font = FontRef::new(bytes).unwrap();
    let outlines = font.outline_glyphs();
    let intents = [
        Intent::Mono,
        Intent::Smooth { mode: SmoothMode::Normal, symmetric_rendering: true, preserve_linear_metrics: false },
        Intent::Smooth { mode: SmoothMode::Lcd, symmetric_rendering: false, preserve_linear_metrics: false },
    ];
    let count = font.maxp().unwrap().num_glyphs();
    for target in intents {
        for ppem in 8..=72u16 {
            let options = HintingOptions { engine: Engine::Interpreter, target };
            let instance = HintingInstance::new(&outlines, Size::new(f32::from(ppem)), LocationRef::default(), options)
                .unwrap_or_else(|e| panic!("fpgm or prep fails at {ppem} PPM: {e}"));
            for gid in 0..count {
                let glyph = outlines.get(GlyphId::new(u32::from(gid))).unwrap();
                glyph.draw(DrawSettings::hinted(&instance, true), &mut Sink).unwrap_or_else(|e| panic!("glyph {gid} fails at {ppem} PPM: {e}"));
            }
        }
    }
}

fn gid(out: &Compiled, name: &str) -> GlyphId {
    GlyphId::new(u32::try_from(out.glyph_order.iter().position(|n| n == name).unwrap()).unwrap())
}

fn program<'a>(font: &FontRef<'a>, g: GlyphId) -> &'a [u8] {
    let glyf = font.glyf().unwrap();
    let loca = font.loca(None).unwrap();
    match loca.get_glyf(g, &glyf).unwrap() {
        Some(RawGlyph::Simple(s)) => s.instructions(),
        _ => &[],
    }
}

#[test]
fn hinted_glyphs_export_with_their_programs_and_maxp_covers_them() {
    let out = compile_ttf(&hinted_font(), &Options::default()).unwrap();
    assert!(!out.warnings.iter().any(|w| w.contains("left out") || w.contains("problem")), "{:?}", out.warnings);
    let font = FontRef::new(&out.bytes).unwrap();
    for tag in [b"cvt ", b"fpgm", b"prep", b"gasp"] {
        assert!(font.table_data(skrifa::Tag::new(tag)).is_some(), "{}", String::from_utf8_lossy(tag));
    }
    assert_eq!(font.head().unwrap().flags().bits() & 0x000C, 0x000C, "programs depend on whole-pixel sizes");
    let fpgm = font.table_data(skrifa::Tag::new(b"fpgm")).unwrap();
    let prep = font.table_data(skrifa::Tag::new(b"prep")).unwrap();
    let functions = glyphcraft_ttasm::FunctionTable::from_fpgm(fpgm.as_bytes()).unwrap();
    let mut need = glyphcraft_ttasm::analyse(fpgm.as_bytes(), &functions).unwrap();
    need.merge(&glyphcraft_ttasm::analyse(prep.as_bytes(), &functions).unwrap());
    // `maxSizeOfInstructions` counts glyph programs only.
    need.max_size_of_instructions = 0;
    for name in ["o", "H"] {
        let p = program(&font, gid(&out, name));
        assert!(!p.is_empty(), "{name} has a program");
        need.merge(&glyphcraft_ttasm::analyse(p, &functions).unwrap());
    }
    assert!(program(&font, gid(&out, ".notdef")).is_empty());
    let maxp = font.maxp().unwrap();
    assert!(maxp.max_stack_elements().unwrap() >= need.max_stack_elements);
    assert!(maxp.max_function_defs().unwrap() >= need.max_function_defs);
    assert!(maxp.max_storage().unwrap() >= need.max_storage);
    assert!(maxp.max_twilight_points().unwrap() >= need.max_twilight_points);
    assert!(maxp.max_zones().unwrap() >= need.max_zones);
    assert!(maxp.max_size_of_instructions().unwrap() >= need.max_size_of_instructions);
    runs_everywhere(&out.bytes);
}

#[test]
fn point_indexes_name_the_exported_points() {
    let f = hinted_font();
    let out = compile_ttf(&f, &Options::default()).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let glyf = font.glyf().unwrap();
    let loca = font.loca(None).unwrap();
    let Some(RawGlyph::Simple(o)) = loca.get_glyf(gid(&out, "o"), &glyf).unwrap() else { panic!("o is simple") };
    let points: Vec<_> = o.points().collect();
    let map = crate::points::point_indexes(&f, &Target::Master("m01".into()), "o", &Options::default()).unwrap().unwrap();
    assert_eq!(usize::from(map.count), points.len());
    let layer = &f.glyph("o").unwrap().layers[0];
    let Shape::Path(path) = &layer.shapes[0] else { panic!() };
    for (i, n) in path.nodes.iter().enumerate() {
        let at = points[usize::from(map.paths[0][i].unwrap())];
        assert_eq!(at.on_curve, n.on_curve(), "node {i}");
        if n.on_curve() {
            assert_eq!((f64::from(at.x), f64::from(at.y)), (n.x, n.y), "on-curve node {i} keeps its place");
        }
    }
}

/// `I` of a static font of two masters (weights 100 and 200) and three instances: `Medium` at 150,
/// `Light` at 100 and `Auto`, there too with the Autohint parameter on. `I` is two overlapping
/// squares, the second one larger in the bold master, with the own program `text` in both masters.
fn overlapping_with_a_program(text: &str) -> Font {
    let mut f = hinted_font();
    {
        let mut g = f.glyph_mut("I").unwrap();
        g.layers[0].width = 300.0;
        g.layers[0].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 200.0, 200.0)), Shape::Path(Path::rect(100.0, 100.0, 300.0, 300.0))];
        glyphcraft_hinting::imported::set_imported_program(&mut g.layers[0], text.into());
    }
    let mut f = with_second_master(f);
    {
        let mut g = f.glyph_mut("I").unwrap();
        g.layers[1].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 200.0, 200.0)), Shape::Path(Path::rect(100.0, 100.0, 340.0, 340.0))];
        glyphcraft_hinting::imported::set_imported_program(&mut g.layers[1], text.into());
    }
    let instances = std::sync::Arc::make_mut(&mut f.instances);
    for name in ["Light", "Auto"] {
        instances.push(glyphcraft_model::Instance { name: name.into(), location: PerAxis::as_read(vec![100.0]), ..Default::default() });
    }
    instances[2].params.0.push(Param::new("Autohint", Value::Number(Number::int(1))));
    f
}

/// The export and the point numbers agree on whether a glyph has its own program, and so on
/// whether its points are its nodes, in every case that decides it.
#[test]
fn point_indexes_follow_the_glyphs_own_program_when_the_export_writes_it() {
    const PLAIN: &str = "SVTCA[0]";
    const CALLS: &str = "PUSHB[ ] 0\nCALL[ ]";
    let main = || Target::Master("m01".into());
    let default = Options::default;
    let edit = |mut f: Font, change: fn(&mut glyphcraft_model::Layer)| {
        change(&mut f.glyph_mut("I").unwrap().layers[0]);
        f
    };
    let with_functions = |mut f: Font| {
        for m in std::sync::Arc::make_mut(&mut f.masters) {
            m.params.0.push(Param::new("fpgm Table Assembly", Value::String(Str::new("PUSHB[ ] 0\nFDEF[ ]\nENDF[ ]"))));
        }
        f
    };
    let without_hints = |mut f: Font| {
        std::sync::Arc::make_mut(&mut f.info).params.0.push(Param::new("Export TrueType Hints", Value::Number(Number::int(0))));
        f
    };
    // The program stored for an outline that has a cubic curve.
    let cubic = |f: Font| {
        edit(f, |l| {
            let n = Node::new;
            l.shapes = vec![Shape::Path(Path::new(
                true,
                vec![
                    n(0.0, 0.0, NodeKind::Line),
                    n(300.0, 0.0, NodeKind::Line),
                    n(300.0, 200.0, NodeKind::OffCurve),
                    n(200.0, 300.0, NodeKind::OffCurve),
                    n(0.0, 300.0, NodeKind::Curve),
                ],
            ))];
            glyphcraft_hinting::imported::set_imported_program(l, PLAIN.into());
        })
    };
    let moved = |l: &mut glyphcraft_model::Layer| {
        let Shape::Path(p) = &mut l.shapes[1] else { panic!("a path") };
        p.nodes[2].x = 350.0;
    };
    let strip = Options { hinting: crate::HintingOptions { strip: true, ..Default::default() }, ..default() };
    let cases: Vec<(&str, Font, Target, Options, bool)> = vec![
        ("a master", overlapping_with_a_program(PLAIN), main(), default(), true),
        ("overlaps kept", overlapping_with_a_program(PLAIN), main(), Options { remove_overlap: false, ..default() }, true),
        ("the other master", overlapping_with_a_program(PLAIN), Target::Master("m02".into()), default(), true),
        ("an instance at its master", overlapping_with_a_program(PLAIN), Target::Instance(1), default(), true),
        ("an instance away from it", overlapping_with_a_program(PLAIN), Target::Instance(0), default(), false),
        ("an instance with Autohint", overlapping_with_a_program(PLAIN), Target::Instance(2), default(), false),
        ("Autohint on", overlapping_with_a_program(PLAIN), main(), autohinted(), false),
        ("hints stripped", overlapping_with_a_program(PLAIN), main(), strip, false),
        ("Export TrueType Hints off", without_hints(overlapping_with_a_program(PLAIN)), main(), default(), false),
        ("an outline changed since", edit(overlapping_with_a_program(PLAIN), moved), main(), default(), false),
        ("a cubic outline", cubic(overlapping_with_a_program(PLAIN)), main(), default(), false),
        ("a program that cannot be assembled", overlapping_with_a_program("NOSUCH[ ]"), main(), default(), false),
        ("calls without functions", overlapping_with_a_program(CALLS), main(), default(), false),
        ("calls with functions", with_functions(overlapping_with_a_program(CALLS)), main(), default(), true),
    ];
    for (case, f, target, options, own) in cases {
        let out = compile(&f, &target, crate::Flavour::TrueType, &options).unwrap();
        let font = FontRef::new(&out.bytes).unwrap();
        let id = gid(&out, "I");
        let written = [PLAIN, CALLS].iter().any(|t| program(&font, id) == glyphcraft_ttasm::assemble(t).unwrap());
        assert_eq!(written, own, "{case}: the export: {:?}", out.warnings);
        let Some(RawGlyph::Simple(glyph)) = font.loca(None).unwrap().get_glyf(id, &font.glyf().unwrap()).unwrap() else { panic!("{case}: simple") };
        let points: Vec<_> = glyph.points().collect();
        let map = crate::points::point_indexes(&f, &target, "I", &options).unwrap().unwrap();
        assert_eq!((map.own_program, usize::from(map.count)), (own, points.len()), "{case}");
        // A map that leaves programs out of account is that of an autohinted export.
        let plain = crate::points::outline_point_indexes(&f, &target, "I", &options).unwrap().unwrap();
        assert!(!plain.own_program, "{case}");
        if !own {
            assert_eq!(map, plain, "{case}");
            continue;
        }
        let layer = usize::from(case == "the other master");
        let glyph = f.glyph("I").unwrap();
        for (pi, shape) in glyph.layers[layer].shapes.iter().enumerate() {
            let Shape::Path(path) = shape else { panic!("a path") };
            for (ni, n) in path.nodes.iter().enumerate() {
                let p = points[usize::from(map.paths[pi][ni].unwrap())];
                assert_eq!((f64::from(p.x), f64::from(p.y), p.on_curve), (n.x, n.y, true), "{case}: node ({pi}, {ni})");
            }
        }
    }
}

#[test]
fn hints_are_left_out_when_stripped_or_switched_off() {
    let mut f = hinted_font();
    let stripped = compile_ttf(&f, &Options { hinting: crate::HintingOptions { strip: true, ..Default::default() }, ..Options::default() }).unwrap();
    assert!(FontRef::new(&stripped.bytes).unwrap().table_data(skrifa::Tag::new(b"fpgm")).is_none());
    std::sync::Arc::make_mut(&mut f.info).params.0.push(Param::new("Export TrueType Hints", Value::Number(Number::int(0))));
    let off = compile_ttf(&f, &Options::default()).unwrap();
    let font = FontRef::new(&off.bytes).unwrap();
    assert!(font.table_data(skrifa::Tag::new(b"prep")).is_none());
    assert!(program(&font, gid(&off, "o")).is_empty());
}

#[test]
fn imported_tables_are_written_as_they_are() {
    let mut f = hinted_font();
    let params = &mut std::sync::Arc::make_mut(&mut f.masters)[0].params.0;
    params.push(Param::new(
        "cvt Table",
        Value::Array(Array { items: vec![Value::Number(Number::int(10)), Value::Number(Number::int(-20))], ..Default::default() }),
    ));
    params.push(Param::new("fpgm Table Assembly", Value::String(Str::new("PUSHB[ ] 0\nFDEF[ ]\nPOP[ ]\nENDF[ ]"))));
    params.push(Param::new("prep Table Assembly", Value::String(Str::new("PUSHB[ ] 1\nPUSHB[ ] 0\nCALL[ ]"))));
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert!(out.warnings.iter().any(|w| w.contains("imported TrueType tables")), "{:?}", out.warnings);
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(font.table_data(skrifa::Tag::new(b"cvt ")).unwrap().as_bytes(), [0, 10, 0xFF, 0xEC]);
    assert_eq!(
        font.table_data(skrifa::Tag::new(b"fpgm")).unwrap().as_bytes(),
        glyphcraft_ttasm::assemble("PUSHB[ ] 0\nFDEF[ ]\nPOP[ ]\nENDF[ ]").unwrap()
    );
    assert!(program(&font, gid(&out, "o")).is_empty(), "manual instructions need our fpgm");
    assert!(font.maxp().unwrap().max_function_defs().unwrap() >= 1);
    runs_everywhere(&out.bytes);
}

/// [`hinted_font`] with a second master at weight 200 whose layers carry no hints, and an
/// instance `Medium` at 150.
fn two_masters() -> Font {
    with_second_master(hinted_font())
}

/// `f` with a second master at weight 200 whose layers copy the first's, without hints.
fn with_second_master(mut f: Font) -> Font {
    f.axes = vec![glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    let masters = std::sync::Arc::make_mut(&mut f.masters);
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
        layer.info.hints.clear();
        g.layers.push(layer);
    }
    let inst = glyphcraft_model::Instance { name: "Medium".into(), location: PerAxis::as_read(vec![150.0]), ..Default::default() };
    f.instances = std::sync::Arc::new(vec![inst]);
    f
}

#[test]
fn an_instance_between_masters_exports_its_programs() {
    let f = two_masters();
    let out = compile(&f, &Target::Instance(0), crate::Flavour::TrueType, &Options::default()).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(!program(&font, gid(&out, "o")).is_empty(), "the main master's instructions apply to the instance: {:?}", out.warnings);
    runs_everywhere(&out.bytes);
}

#[test]
fn a_variable_font_takes_the_main_master_s_programs_without_deltas() {
    let f = two_masters();
    let var = crate::var::compile_variable(&f, None, &Options::default(), &crate::var::VariableOptions::default()).unwrap();
    let out = &var.compiled;
    assert!(out.warnings.iter().any(|w| w.contains("Delta instructions are not written")), "{:?}", out.warnings);
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(font.table_data(skrifa::Tag::new(b"gvar")).is_some());
    assert!(font.table_data(skrifa::Tag::new(b"cvar")).is_none(), "the masters' control values are the same");
    assert!(!program(&font, gid(out, "o")).is_empty(), "{:?}", out.warnings);
    runs_everywhere(&out.bytes);
}

#[test]
fn a_variable_font_keeps_the_imported_programs_of_glyphs_that_match_in_every_master() {
    let f = with_second_master(with_own_programs("SVTCA[0]", "SVTCA[1]"));
    let var = crate::var::compile_variable(&f, None, &Options::default(), &crate::var::VariableOptions::default()).unwrap();
    let out = &var.compiled;
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(program(&font, gid(out, "I")), [0x00], "{:?}", out.warnings);
    assert_eq!(program(&font, gid(out, "J")), [0x01]);
    assert!(!out.warnings.iter().any(|w| w.contains("imported")), "{:?}", out.warnings);
    runs_everywhere(&out.bytes);
}

/// The program numbers the points in the order of the nodes, so `gvar` has to as well: at every
/// location each point is where its node is.
#[test]
fn a_varying_glyph_with_an_imported_program_moves_its_own_points() {
    moves_its_own_points(false);
}

/// In a font opened from TrueType, the paths were turned round and the program still numbers the
/// font's points.
#[test]
fn a_varying_glyph_opened_from_truetype_keeps_the_fonts_points() {
    moves_its_own_points(true);
}

fn moves_its_own_points(turned: bool) {
    let node = |x: f64, y: f64, kind| Node::new(x, y, kind);
    // Two off-curve nodes in a row, and an off-curve node first.
    let shape = |w: f64| {
        Shape::Path(Path::new(
            true,
            vec![
                node(0.0, 300.0, NodeKind::OffCurve),
                node(0.0, 0.0, NodeKind::QCurve),
                node(w, 0.0, NodeKind::Line),
                node(w, 400.0, NodeKind::OffCurve),
                node(w * 0.5, 700.0, NodeKind::OffCurve),
                node(0.0, 600.0, NodeKind::QCurve),
            ],
        ))
    };
    let mut f = with_second_master(hinted_font());
    {
        let mut g = f.glyph_mut("I").unwrap();
        for (layer, w) in g.layers.iter_mut().zip([200.0, 400.0]) {
            layer.info.hints.clear();
            layer.shapes = vec![shape(w)];
        }
        glyphcraft_hinting::imported::set_imported_program(&mut g.layers[0], "SVTCA[0]".into());
        if turned {
            g.layers.iter_mut().for_each(glyphcraft_hinting::imported::turn_layer);
        }
    }
    let var = crate::var::compile_variable(&f, None, &Options::default(), &crate::var::VariableOptions::default()).unwrap();
    let font = FontRef::new(&var.compiled.bytes).unwrap();
    let id = gid(&var.compiled, "I");
    assert_eq!(program(&font, id), [0x00], "{:?}", var.compiled.warnings);
    let Some(RawGlyph::Simple(glyph)) = font.loca(None).unwrap().get_glyf(id, &font.glyf().unwrap()).unwrap() else { panic!("not simple") };
    let points: Vec<(i32, i32)> = glyph.points().map(|p| (i32::from(p.x), i32::from(p.y))).collect();
    let nodes = |w: f64| -> Vec<(i32, i32)> {
        let Shape::Path(p) = shape(w) else { panic!("a path") };
        p.nodes.iter().map(|n| (n.x as i32, n.y as i32)).collect()
    };
    assert_eq!(points, nodes(200.0));
    // Unoptimized, so that every point has its delta.
    let plain = crate::var::VariableOptions { optimize_deltas: Some(false), ..Default::default() };
    let var = crate::var::compile_variable(&f, None, &Options::default(), &plain).unwrap();
    let font = FontRef::new(&var.compiled.bytes).unwrap();
    let data = font.gvar().unwrap().glyph_variation_data(id).unwrap().unwrap();
    let mut moved = points;
    for d in data.tuples().next().unwrap().deltas() {
        if let Some(p) = moved.get_mut(usize::from(d.position)) {
            *p = (p.0 + d.x_delta, p.1 + d.y_delta);
        }
    }
    assert_eq!(moved, nodes(400.0));
}

#[test]
fn masters_that_differ_in_points_do_not_match() {
    let mut f = with_second_master(with_own_programs("SVTCA[0]", "SVTCA[1]"));
    {
        let mut g = f.glyph_mut("J").unwrap();
        let layer = g.layer_mut("m02").unwrap();
        if let Some(Shape::Path(p)) = layer.shapes.last_mut() {
            p.nodes.pop();
        }
    }
    assert!(!crate::tt_hints::masters_match(&f, ["m01", "m02"].into_iter(), "J", f.glyph("J").unwrap().layer("m01").unwrap()));
    assert!(crate::tt_hints::masters_match(&f, ["m01", "m02"].into_iter(), "I", f.glyph("I").unwrap().layer("m01").unwrap()));
}

/// A master whose points differ is no reason to leave a program out of a variable font it is not in:
/// one at another value of a discrete axis, or one the font's setting disables.
#[test]
fn only_the_masters_of_the_variable_font_decide_about_its_programs() {
    let third = |ital: Option<f64>| {
        let mut f = with_second_master(with_own_programs("SVTCA[0]", "SVTCA[1]"));
        let masters = std::sync::Arc::make_mut(&mut f.masters);
        let mut other = masters[0].clone();
        other.id = "m03".into();
        other.name = "Other".into();
        other.location = PerAxis::as_read(vec![150.0]);
        if let Some(ital) = ital {
            let axis = glyphcraft_model::Axis { name: "Italic".into(), tag: "ital".into(), values: vec![0.0, 1.0], ..Default::default() };
            f.axes.edit().push(axis);
            masters.iter_mut().for_each(|m| m.location.set(f.axes[1].id, 0.0));
            other.location = PerAxis::as_read(vec![100.0, ital]);
        }
        masters.push(other);
        for i in 0..f.glyphs.len() {
            let mut g = f.glyphs.get_mut_at(i).unwrap();
            let mut layer = g.layers[0].clone();
            (layer.id, layer.master) = ("m03".into(), "m03".into());
            if g.name == "J"
                && let Some(Shape::Path(p)) = layer.shapes.last_mut()
            {
                p.nodes.pop();
            }
            g.layers.push(layer);
        }
        f
    };
    let programs = |f: &Font, setting: Option<usize>| {
        let var = crate::var::compile_variable(f, setting, &Options::default(), &crate::var::VariableOptions::default()).unwrap();
        let font = FontRef::new(&var.compiled.bytes).unwrap();
        (program(&font, gid(&var.compiled, "I")).to_vec(), program(&font, gid(&var.compiled, "J")).to_vec())
    };
    let own = (vec![0x00], vec![0x01]);

    let mut italic = third(Some(1.0));
    italic.instances = Default::default();
    assert_eq!(programs(&italic, None), own);

    let mut disabled = third(None);
    let mut setting = glyphcraft_model::Instance { name: "Two".into(), kind: Some("variable".into()), ..Default::default() };
    setting.params.0.push(Param::new("Disable Masters", Value::String(Str::new("Other"))));
    disabled.instances = std::sync::Arc::new(vec![setting]);
    assert_eq!(programs(&disabled, Some(0)), own);
}

#[test]
fn an_unhinted_variable_export_of_an_instructed_source_writes_the_plain_points() {
    let glyf = |f: &Font, options: &Options| -> Vec<u8> {
        let var = crate::var::compile_variable(f, None, options, &crate::var::VariableOptions::default()).unwrap();
        FontRef::new(&var.compiled.bytes).unwrap().table_data(skrifa::Tag::new(b"glyf")).unwrap().as_bytes().to_vec()
    };
    let mut plain = two_masters();
    for i in 0..plain.glyphs.len() {
        plain.glyphs.get_mut_at(i).unwrap().layers.iter_mut().for_each(|l| l.info.hints.clear());
    }
    let expected = glyf(&plain, &Options::default());
    let f = two_masters();
    assert_ne!(glyf(&f, &Options::default()), expected, "instructed glyphs keep the on-curve points of their nodes");
    let strip = Options { hinting: crate::HintingOptions { strip: true, ..Default::default() }, ..Options::default() };
    assert_eq!(glyf(&f, &strip), expected, "stripped");
    let mut off = two_masters();
    std::sync::Arc::make_mut(&mut off.info).params.0.push(Param::new("Export TrueType Hints", Value::Number(Number::int(0))));
    assert_eq!(glyf(&off, &Options::default()), expected, "Export TrueType Hints off");
}

/// The lowest and highest y a hinted glyph draws, in pixels.
#[derive(Default)]
struct Extent(Option<(f32, f32)>);
impl OutlinePen for Extent {
    fn move_to(&mut self, _: f32, y: f32) {
        self.add(y);
    }
    fn line_to(&mut self, _: f32, y: f32) {
        self.add(y);
    }
    fn quad_to(&mut self, _: f32, _: f32, _: f32, y: f32) {
        self.add(y);
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, y: f32) {
        self.add(y);
    }
    fn close(&mut self) {}
}
impl Extent {
    fn add(&mut self, y: f32) {
        self.0 = Some(self.0.map_or((y, y), |(lo, hi)| (lo.min(y), hi.max(y))));
    }
}

#[test]
fn autohint_instructs_unhinted_glyphs_and_puts_zone_extremes_on_pixel_rows() {
    let mut f = hinted_font();
    for name in ["o", "H"] {
        set_tt_instructions(&mut f.glyph_mut(name).unwrap().layers[0], &[]).unwrap();
    }
    let unhinted = compile_ttf(&f, &Options::default()).unwrap();
    assert!(FontRef::new(&unhinted.bytes).unwrap().table_data(skrifa::Tag::new(b"fpgm")).is_none());

    let options = Options { hinting: crate::HintingOptions { autohint: true, ..Default::default() }, ..Options::default() };
    let out = compile_ttf(&f, &options).unwrap();
    assert!(!out.warnings.iter().any(|w| w.contains("autohint")), "{:?}", out.warnings);
    let font = FontRef::new(&out.bytes).unwrap();
    for name in ["o", "H"] {
        assert!(!program(&font, gid(&out, name)).is_empty(), "{name} has a program");
    }
    runs_everywhere(&out.bytes);
    let outlines = font.outline_glyphs();
    let target = Intent::Smooth { mode: SmoothMode::Normal, symmetric_rendering: true, preserve_linear_metrics: false };
    for ppem in 9..=30u16 {
        let instance = HintingInstance::new(
            &outlines,
            Size::new(f32::from(ppem)),
            LocationRef::default(),
            HintingOptions { engine: Engine::Interpreter, target },
        )
        .unwrap();
        for name in ["o", "H"] {
            let mut e = Extent::default();
            outlines.get(gid(&out, name)).unwrap().draw(DrawSettings::hinted(&instance, true), &mut e).unwrap();
            let (lo, hi) = e.0.unwrap();
            // A round extreme overshoots its row by half a pixel where the zone's size asks for it.
            let steps = if name == "o" { 2.0 } else { 1.0 };
            for y in [lo * steps, hi * steps] {
                assert!((y - y.round()).abs() < 0.04, "{name} at {ppem} PPM: an extreme at {} is off the pixel grid", y / steps);
            }
        }
    }

    // Manual instructions give way to the autohinter.
    let manual = compile_ttf(&hinted_font(), &options).unwrap();
    assert!(manual.warnings.iter().any(|w| w.contains("replaced the manual instructions")), "{:?}", manual.warnings);
}

/// [`hinted_font`] with glyphs `I` and `J`, plain rectangles holding their own programs.
fn with_own_programs(i: &str, j: &str) -> Font {
    let mut f = hinted_font();
    for (name, text) in [("I", i), ("J", j)] {
        let mut g = f.glyph_mut(name).unwrap();
        g.layers[0].width = 300.0;
        g.layers[0].shapes.push(Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)));
        glyphcraft_hinting::imported::set_imported_program(&mut g.layers[0], text.into());
    }
    f
}

#[test]
fn own_programs_are_kept_when_the_instructor_tables_cannot_be_built() {
    let mut f = with_own_programs("SVTCA[0]", "SVTCA[1]");
    std::sync::Arc::make_mut(&mut f.info).params.0.push(Param::new(glyphcraft_hinting::settings::TTF_ZONES, Value::String(Str::new("bad"))));
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert!(out.warnings.iter().any(|w| w.contains("family TT zones cannot be read")), "{:?}", out.warnings);
    let font = FontRef::new(&out.bytes).unwrap();
    assert_eq!(program(&font, gid(&out, "I")), [0x00]);
    assert_eq!(program(&font, gid(&out, "J")), [0x01]);
    assert!(program(&font, gid(&out, "o")).is_empty());
}

#[test]
fn own_programs_that_need_the_original_font_programs_are_left_out() {
    let f = with_own_programs("PUSHB[ ] 0\nCALL[ ]", "SVTCA[0]");
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert!(out.warnings.iter().any(|w| w.contains("`I`") && w.contains("left out")), "{:?}", out.warnings);
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(program(&font, gid(&out, "I")).is_empty(), "CALL 0 would reach our function 0");
    assert_eq!(program(&font, gid(&out, "J")), [0x00]);
    assert!(!program(&font, gid(&out, "o")).is_empty(), "the Instructor hints are still compiled");
    runs_everywhere(&out.bytes);
}

/// `x` (0 to 500) and `H` (0 to 700) in a new font, whose `xHeight` zone at 500 has an overshoot
/// of 16, with `options` and `control` as its TTFAutohint options and control instructions.
fn x_and_h(options: &str, control: &str) -> Font {
    let mut f = Font::new("Scale Sans");
    for (name, right, top) in [("x", 450.0, 500.0), ("H", 550.0, 700.0)] {
        f.glyph_mut(name).unwrap().layers[0].shapes.push(Shape::Path(Path::rect(50.0, 0.0, right, top)));
    }
    let params = &mut std::sync::Arc::make_mut(&mut f.info).params.0;
    for (name, text) in
        [(glyphcraft_hinting::settings::TTF_AUTOHINT_OPTIONS, options), (glyphcraft_hinting::settings::TTF_AUTOHINT_CONTROL_INSTRUCTIONS, control)]
    {
        if !text.is_empty() {
            params.push(Param::new(name, Value::String(Str::new(text))));
        }
    }
    f
}

fn autohinted() -> Options {
    Options { hinting: crate::HintingOptions { autohint: true, ..Default::default() }, ..Options::default() }
}

/// The lowest and highest y of each named glyph, hinted at `ppem` by the interpreter.
fn hinted_extents(out: &Compiled, names: &[&str], ppem: u16, target: Intent) -> Vec<(f32, f32)> {
    let font = FontRef::new(&out.bytes).unwrap();
    let outlines = font.outline_glyphs();
    let instance =
        HintingInstance::new(&outlines, Size::new(f32::from(ppem)), LocationRef::default(), HintingOptions { engine: Engine::Interpreter, target })
            .unwrap();
    names
        .iter()
        .map(|name| {
            let mut e = Extent::default();
            outlines.get(gid(out, name)).unwrap().draw(DrawSettings::hinted(&instance, true), &mut e).unwrap();
            e.0.unwrap()
        })
        .collect()
}

const SMOOTH: Intent = Intent::Smooth { mode: SmoothMode::Normal, symmetric_rendering: true, preserve_linear_metrics: false };

#[test]
fn autohint_scales_the_zones_so_the_x_height_lands_on_the_grid_as_ttfautohint_does() {
    // The tops of `x` and `H` at 6 to 30 PPM in ttfautohint 1.8.4's output for this font (an `o`
    // and an `O` added to give it the same zones), with its default options, with `-X -` and
    // with `-x 0`, rendered by FreeType's TrueType interpreter.
    type Case = (&'static str, Option<u16>, bool, [i32; 25], [i32; 25]);
    let cases: [Case; 3] = [
        (
            "",
            Some(14),
            true,
            [3, 4, 4, 5, 5, 6, 7, 7, 8, 8, 8, 9, 9, 10, 10, 11, 11, 12, 13, 13, 14, 14, 15, 15, 15],
            [4, 5, 5, 7, 7, 8, 9, 9, 11, 11, 11, 12, 12, 14, 14, 15, 15, 16, 18, 18, 19, 19, 20, 20, 22],
        ),
        (
            "--x-height-snapping-exceptions=-",
            Some(14),
            false,
            [3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14, 15, 15],
            [4, 5, 6, 6, 7, 8, 8, 9, 10, 11, 11, 12, 13, 13, 14, 15, 15, 16, 17, 18, 18, 19, 20, 20, 21],
        ),
        (
            "-x 0",
            None,
            true,
            [3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 13, 13, 14, 14, 15, 15, 15],
            [4, 5, 5, 7, 7, 8, 8, 9, 10, 11, 11, 12, 12, 14, 14, 15, 15, 16, 18, 18, 19, 19, 20, 20, 22],
        ),
    ];
    for (options, limit, snapping, xs, hs) in cases {
        let out = compile_ttf(&x_and_h(options, ""), &autohinted()).unwrap();
        assert!(!out.warnings.iter().any(|w| w.contains("TTFAutohint")), "{:?}", out.warnings);
        runs_everywhere(&out.bytes);
        let mut checked = 0;
        for (i, ppem) in (6..=30u16).enumerate() {
            // Sizes where a value lies within 0.03 px of a rounding boundary are left out: the
            // interpreters' fixed-point steps can tip them either way.
            let s = 516.0 * f64::from(ppem) / 1000.0;
            let up = if limit.is_some_and(|l| ppem <= l) { 13.0 / 16.0 } else { 5.0 / 8.0 };
            if snapping && !(0.03..=0.97).contains(&(s + up).fract()) {
                continue;
            }
            let factor = if snapping { (s + up).floor() / s } else { 1.0 };
            let tops = hinted_extents(&out, &["x", "H"], ppem, SMOOTH);
            for ((units, want), (bottom, top)) in [(500.0, xs[i]), (700.0, hs[i])].into_iter().zip(tops) {
                assert_eq!(bottom, 0.0, "`{options}` at {ppem} PPM");
                let v: f64 = units * f64::from(ppem) / 1000.0 * factor;
                if (v.fract() - 0.5).abs() < 0.03 {
                    continue;
                }
                assert_eq!(top, want as f32, "`{options}` at {ppem} PPM: the row of {units}");
                checked += 1;
            }
        }
        assert!(checked >= 35, "`{options}`: {checked} rows compared");
    }
}

#[test]
fn autohint_hints_a_glyph_with_components_as_its_outline_and_leaves_composites_alone() {
    let mut f = x_and_h("", "");
    f.add_glyph("xdot", Vec::new(), 600.0).unwrap();
    f.add_glyph("xx", Vec::new(), 600.0).unwrap();
    {
        let mut g = f.glyph_mut("xdot").unwrap();
        g.layers[0].shapes.push(Shape::Component(glyphcraft_model::Component::new("x", 0.0, 0.0)));
        g.layers[0].shapes.push(Shape::Path(Path::rect(200.0, 600.0, 300.0, 700.0)));
    }
    f.glyph_mut("xx").unwrap().layers[0].shapes.push(Shape::Component(glyphcraft_model::Component::new("x", 0.0, 0.0)));
    let out = compile_ttf(&f, &autohinted()).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(!program(&font, gid(&out, "xdot")).is_empty(), "the mixed glyph is hinted as its outline");
    assert!(program(&font, gid(&out, "xx")).is_empty(), "a composite gets no program of its own");
    runs_everywhere(&out.bytes);
    for ppem in 9..=30u16 {
        let e = hinted_extents(&out, &["x", "H", "xdot", "xx"], ppem, SMOOTH);
        let (x, h, xdot, xx) = (e[0], e[1], e[2], e[3]);
        assert_eq!(xdot, (0.0, h.1), "{ppem} PPM: the dot's top on the cap-height row, the base on the baseline");
        assert_eq!(xx, x, "{ppem} PPM: the composite draws its hinted component");
    }
}

#[test]
fn with_hint_composites_a_composite_is_hinted_as_one_outline() {
    let font = |options: &str| {
        let mut f = x_and_h(options, "");
        f.add_glyph("xx", Vec::new(), 600.0).unwrap();
        f.glyph_mut("xx").unwrap().layers[0].shapes.push(Shape::Component(glyphcraft_model::Component::new("x", 0.0, 100.0)));
        f
    };
    let out = compile_ttf(&font("--composites"), &autohinted()).unwrap();
    assert!(!out.warnings.iter().any(|w| w.contains("TTFAutohint")), "{:?}", out.warnings);
    let simple = |out: &Compiled| {
        let font = FontRef::new(&out.bytes).unwrap();
        matches!(font.loca(None).unwrap().get_glyf(gid(out, "xx"), &font.glyf().unwrap()).unwrap(), Some(RawGlyph::Simple(_)))
    };
    assert!(simple(&out));
    runs_everywhere(&out.bytes);
    assert!(!simple(&compile_ttf(&font(""), &autohinted()).unwrap()), "off by default");
    assert!(!simple(&compile_ttf(&font("--composites"), &Options::default()).unwrap()), "only an autohinted build");
    // A font the autohinter may not hint keeps its composites.
    let restricted = |options: &str| {
        let mut f = font(options);
        let bits = Array { items: vec![Value::Number(Number::int(1))], ..Default::default() };
        std::sync::Arc::make_mut(&mut f.info).params.set("fsType", Value::Array(bits));
        simple(&compile_ttf(&f, &autohinted()).unwrap())
    };
    assert!(!restricted("--composites"));
    assert!(restricted("--composites --ignore-restrictions"));
}

#[test]
fn a_font_with_a_restricted_licence_is_autohinted_only_with_ignore_restrictions() {
    let build = |options: &str| {
        let mut f = x_and_h(options, "");
        let params = &mut std::sync::Arc::make_mut(&mut f.info).params.0;
        params.push(Param::new("fsType", Value::Array(Array { items: vec![Value::Number(Number::int(1))], ..Default::default() })));
        let out = compile_ttf(&f, &autohinted()).unwrap();
        let hinted = FontRef::new(&out.bytes).unwrap().table_data(skrifa::Tag::new(b"fpgm")).is_some();
        (hinted, out.warnings.iter().any(|w| w.contains("Ignore Restrictions")))
    };
    assert_eq!(build(""), (false, true));
    assert_eq!(build("--ignore-restrictions"), (true, false));
}

#[test]
fn control_instruction_point_shifts_move_points_after_iup() {
    let shifted = compile_ttf(&x_and_h("", "x point 0-3 yshift 1 @ 12"), &autohinted()).unwrap();
    assert!(!shifted.warnings.iter().any(|w| w.contains("control")), "{:?}", shifted.warnings);
    let plain = compile_ttf(&x_and_h("", ""), &autohinted()).unwrap();
    runs_everywhere(&shifted.bytes);
    let font = FontRef::new(&shifted.bytes).unwrap();
    let text = glyphcraft_hinting::ttasm::disassemble(program(&font, gid(&shifted, "x"))).unwrap();
    let iup = text.rfind("IUP").unwrap();
    assert!(text.get(iup..).unwrap().contains("SVTCA[0]"), "the shifts follow IUP: {text}");
    for ppem in [11u16, 12, 13] {
        let (a, b) = (hinted_extents(&shifted, &["x"], ppem, Intent::Mono)[0], hinted_extents(&plain, &["x"], ppem, Intent::Mono)[0]);
        let lift = if ppem == 12 { 1.0 } else { 0.0 };
        assert_eq!(a, (b.0 + lift, b.1 + lift), "{ppem} PPM");
    }
}

/// Gives `f` an `X` of two crossing bars on every layer. Its main-master layer snaps two extra
/// nodes, where bar 0's bottom edge (ending at node 1) meets bar 1's right edge (ending at node
/// 2) at (200, 100) and where bar 0's top edge meets bar 1's left edge at (100, 200), and one
/// regular node.
fn add_crossing(f: &mut Font) {
    let mut x = f.glyph_mut("X").unwrap();
    for layer in x.layers.iter_mut() {
        layer.width = 400.0;
        layer.shapes.push(Shape::Path(Path::rect(0.0, 100.0, 300.0, 200.0)));
        layer.shapes.push(Shape::Path(Path::rect(100.0, 0.0, 200.0, 300.0)));
    }
    let crossing = |p1, n1, p2, n2| TtPoint::Intersection { a: NodeRef::new(p1, n1), b: NodeRef::new(p2, n2) };
    let snap = |p| instruction(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, p, None, None);
    let list = vec![snap(crossing(0, 1, 1, 2)), snap(crossing(0, 3, 1, 0)), snap(node(1, 2))];
    set_tt_instructions(&mut x.layers[0], &list).unwrap();
}

#[test]
fn a_static_export_moves_an_instruction_on_an_extra_node_to_the_crossing_point() {
    use glyphcraft_hinting::PointMap;
    let mut f = hinted_font();
    add_crossing(&mut f);
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert!(!out.warnings.iter().any(|w| w.contains("left out")), "{:?}", out.warnings);
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(!program(&font, gid(&out, "X")).is_empty());
    let glyf = font.glyf().unwrap();
    let loca = font.loca(None).unwrap();
    let Some(RawGlyph::Simple(x)) = loca.get_glyf(gid(&out, "X"), &glyf).unwrap() else { panic!("X is simple") };
    let points: Vec<_> = x.points().collect();
    let map = crate::points::point_indexes(&f, &Target::Master("m01".into()), "X", &Options::default()).unwrap().unwrap();
    for (a, b, at) in [(NodeRef::new(0, 1), NodeRef::new(1, 2), (200, 100)), (NodeRef::new(0, 3), NodeRef::new(1, 0), (100, 200))] {
        let p = points[usize::from(map.intersection(a, b).unwrap())];
        assert_eq!((p.x, p.y, p.on_curve), (at.0, at.1, true), "the union's corner at the crossing");
    }
    runs_everywhere(&out.bytes);
}

#[test]
fn a_variable_export_drops_instructions_on_extra_nodes_with_one_warning_per_glyph() {
    let mut f = two_masters();
    add_crossing(&mut f);
    let var = crate::var::compile_variable(&f, None, &Options::default(), &crate::var::VariableOptions::default()).unwrap();
    let out = &var.compiled;
    let about_x: Vec<&String> = out.warnings.iter().filter(|w| w.contains("`X`")).collect();
    assert_eq!(about_x.len(), 1, "{:?}", out.warnings);
    assert!(about_x[0].contains("2 TrueType instructions on extra nodes"), "{about_x:?}");
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(!program(&font, gid(out, "X")).is_empty(), "the Snap on a regular node is kept: {:?}", out.warnings);
    runs_everywhere(&out.bytes);
}

/// [`two_masters`] with an intermediate layer of `o` at weight 150 that carries only the first
/// of the main master's instructions.
fn with_brace_layer() -> Font {
    let mut f = two_masters();
    let mut o = f.glyph_mut("o").unwrap();
    let mut brace = o.layers[0].clone();
    brace.id = "brace".into();
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(150.0)]);
    let first = glyphcraft_hinting::tt_instructions(&brace).unwrap().into_iter().take(1).map(|(_, t)| t).collect::<Vec<_>>();
    set_tt_instructions(&mut brace, &first).unwrap();
    o.layers.push(brace);
    drop(o);
    f
}

#[test]
fn a_static_instance_at_an_intermediate_layer_takes_its_instructions() {
    let len = |f: &Font| {
        let out = compile(f, &Target::Instance(0), crate::Flavour::TrueType, &Options::default()).unwrap();
        let font = FontRef::new(&out.bytes).unwrap();
        program(&font, gid(&out, "o")).len()
    };
    let main = len(&two_masters());
    let brace = len(&with_brace_layer());
    assert!(brace > 0 && brace < main, "the brace layer's one instruction, not the main master's six: {brace} against {main}");
    let mut away = with_brace_layer();
    away.instances =
        std::sync::Arc::new(vec![glyphcraft_model::Instance { name: "Near".into(), location: PerAxis::as_read(vec![130.0]), ..Default::default() }]);
    assert_eq!(len(&away), main, "between the layers the main master's instructions apply");
}

#[test]
fn a_variable_export_warns_that_an_intermediate_layer_s_instructions_are_left_out() {
    let var = crate::var::compile_variable(&with_brace_layer(), None, &Options::default(), &crate::var::VariableOptions::default()).unwrap();
    let out = &var.compiled;
    let about: Vec<&String> = out.warnings.iter().filter(|w| w.contains("intermediate layers")).collect();
    assert_eq!(about.len(), 1, "{:?}", out.warnings);
    assert!(about[0].contains('o'), "{about:?}");
    let plain = crate::var::compile_variable(&two_masters(), None, &Options::default(), &crate::var::VariableOptions::default()).unwrap();
    assert!(!plain.compiled.warnings.iter().any(|w| w.contains("intermediate layers")));
}

#[test]
fn an_instance_whose_paths_differ_from_the_main_master_warns_that_its_hints_stay_behind() {
    let warned = |f: &Font| {
        let out = compile(f, &Target::Instance(0), crate::Flavour::TrueType, &Options::default()).unwrap();
        out.warnings.into_iter().filter(|w| w.contains("hints are not carried over")).collect::<Vec<_>>()
    };
    assert!(warned(&two_masters()).is_empty(), "same paths: the hints carry over");
    let mut f = two_masters();
    {
        // From weight 140 both masters draw `o` as a rectangle, so the instance at 150 does too.
        let mut o = f.glyph_mut("o").unwrap();
        for master in ["m01", "m02"] {
            let mut alt = glyphcraft_model::Layer::new(master, 600.0);
            alt.id = format!("{master}-alt");
            alt.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 550.0, 500.0)));
            alt.info.attrs.axis_rules = PerAxis::as_read(vec![glyphcraft_model::AxisRule { min: Some(140.0), max: None }]);
            o.layers.push(alt);
        }
    }
    let about = warned(&f);
    assert_eq!(about.len(), 1, "{about:?}");
    assert!(about[0].contains("glyph `o`"), "{about:?}");
}

#[test]
fn masters_with_different_tt_zone_counts_warn_at_an_instance_between_them() {
    let zone = |pos: i64| {
        let mut d = glyphcraft_model::plist::Dict::new();
        d.insert("position", Value::Number(Number::int(pos)));
        d.insert("size", Value::Number(Number::int(16)));
        Value::Dict(d)
    };
    let mut f = two_masters();
    let masters = std::sync::Arc::make_mut(&mut f.masters);
    masters[0].params.0.push(Param::new("TTFZones", Value::Array(Array { items: vec![zone(0), zone(500)], ..Default::default() })));
    masters[1].params.0.push(Param::new("TTFZones", Value::Array(Array { items: vec![zone(0)], ..Default::default() })));
    let out = compile(&f, &Target::Instance(0), crate::Flavour::TrueType, &Options::default()).unwrap();
    let about: Vec<&String> = out.warnings.iter().filter(|w| w.contains("TTFZones and TTFStems differ")).collect();
    assert_eq!(about.len(), 1, "{:?}", out.warnings);
    assert!(about[0].contains("`Bold` has 1 zone and"), "{about:?}");
}

/// The TTFAutohint family suffix renames the autohinted font: the family names (IDs 1, 16, 21)
/// end with it, the full name has it after the family, and the PostScript name has it without
/// spaces after the family without spaces.
#[test]
fn the_family_suffix_renames_an_autohinted_export() {
    let names = |options: &str, id: u16| -> Vec<String> {
        let out = compile_ttf(&x_and_h(options, ""), &autohinted()).unwrap();
        let font = FontRef::new(&out.bytes).unwrap();
        font.localized_strings(skrifa::string::StringId::new(id)).map(|s| s.to_string()).collect()
    };
    let family = names("--family-suffix=\" Hinted\"", 1);
    assert!(!family.is_empty() && family.iter().all(|n| n == "Scale Sans Hinted"), "{family:?}");
    let full = names("-F \" Hinted\"", 4);
    assert!(!full.is_empty() && full.iter().all(|n| n.starts_with("Scale Sans Hinted")), "{full:?}");
    let postscript = names("-F \" Hinted\"", 6);
    assert!(!postscript.is_empty() && postscript.iter().all(|n| n.starts_with("ScaleSansHinted")), "{postscript:?}");
    assert!(names("", 1).iter().all(|n| !n.contains("Hinted")));

    let record = |id: u16, text: &str| crate::info::NameRecord { platform: 3, encoding: 1, language: 0x409, id, text: text.into() };
    let mut list = vec![
        record(1, "Foo Light"),
        record(4, "Foo Light Italic"),
        record(6, "Foo-LightItalic"),
        record(16, "Foo"),
        record(21, "Foo"),
        record(2, "Italic"),
    ];
    crate::tt_hints::add_family_suffix(&mut list, " 1");
    let texts: Vec<&str> = list.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts, ["Foo Light 1", "Foo Light 1 Italic", "Foo1-LightItalic", "Foo 1", "Foo 1", "Italic"]);
}

/// The contours of a split mixed glyph follow the control instructions written for the glyph.
#[test]
fn control_instructions_reach_the_contours_of_a_split_glyph() {
    let build = |control: &str| {
        let mut f = x_and_h("", control);
        f.glyph_mut("H").unwrap().layers[0].shapes.push(Shape::Component(glyphcraft_model::Component::new("x", 700.0, 0.0)));
        let split = Options { components: crate::components_opt::ComponentOptions { split_mixed: true, ..Default::default() }, ..autohinted() };
        let out = crate::compile_ttf(&f, &split).unwrap();
        assert!(!out.warnings.iter().any(|w| w.contains("control")), "{:?}", out.warnings);
        out
    };
    let (plain, shifted) = (build(""), build("H point 0-3 yshift 1 @ 12"));
    let extents = |out: &Compiled, ppem| hinted_extents(out, &["H.0"], ppem, Intent::Mono)[0];
    let (a, b) = (extents(&shifted, 12), extents(&plain, 12));
    assert_eq!(a, (b.0 + 1.0, b.1 + 1.0));
    assert_eq!(extents(&shifted, 13), extents(&plain, 13));
}

/// The program of a split mixed glyph is its contours' new glyph's; a glyph with cubic curves has
/// none, and says so.
#[test]
fn split_glyphs_are_hinted_and_cubic_ones_are_not() {
    let mut f = x_and_h("", "");
    f.glyph_mut("H").unwrap().layers[0].shapes.push(Shape::Component(glyphcraft_model::Component::new("x", 700.0, 0.0)));
    let split = Options { components: crate::components_opt::ComponentOptions { split_mixed: true, ..Default::default() }, ..autohinted() };
    let out = crate::compile_ttf(&f, &split).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(!program(&font, gid(&out, "H.0")).is_empty(), "{:?}", out.warnings);
    assert!(!program(&font, gid(&out, "x")).is_empty());

    let n = |x: f64, y: f64, kind| glyphcraft_model::Node::new(x, y, kind);
    use glyphcraft_model::NodeKind::{Curve, Line, OffCurve};
    let bowl = vec![n(50.0, 0.0, Line), n(450.0, 0.0, Line), n(450.0, 400.0, OffCurve), n(50.0, 700.0, OffCurve), n(50.0, 500.0, Curve)];
    f.glyph_mut("o").unwrap().layers[0].shapes.push(Shape::Path(Path::new(true, bowl)));
    let out = crate::compile_ttf(&f, &Options { curves: crate::outline::CurveMode::KeepCubic, ..autohinted() }).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    assert!(program(&font, gid(&out, "o")).is_empty());
    assert!(!program(&font, gid(&out, "x")).is_empty(), "the other glyphs are still hinted");
    let warned: Vec<&String> = out.warnings.iter().filter(|w| w.contains("no TrueType instructions")).collect();
    assert!(matches!(warned.as_slice(), [w] if w.contains("`o`") && !w.contains("`x`")), "{warned:?}");
}

/// Roman masters `m01` (weight 100) and `m02` (200) and slanted italic ones, `m03` and `m04`, at 1
/// on a discrete axis, with instructions on `m01` and `m03` alone. `o` has six on `m01` and one
/// on `m03`; `H` has some on `m01`; so has `I`, whose italic is a triangle; `J` has one on `m03`.
/// Instances: 0 roman and 1 italic between the masters, 2 at `m03`.
fn roman_and_italic() -> Font {
    let snap = |at: usize| vec![instruction(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, node(0, at), None, None)];
    let mut f = hinted_font();
    for name in ["I", "J"] {
        f.glyph_mut(name).unwrap().layers[0].shapes = vec![Shape::Path(Path::rect(50.0, 0.0, 150.0, 700.0))];
    }
    set_tt_instructions(&mut f.glyph_mut("I").unwrap().layers[0], &snap(0)).unwrap();
    let mut f = with_second_master(f);
    let axis = glyphcraft_model::Axis { name: "Italic".into(), tag: "ital".into(), values: vec![0.0, 1.0], ..Default::default() };
    f.axes.edit().push(axis);
    let masters = std::sync::Arc::make_mut(&mut f.masters);
    let slope = f.axes[1].id;
    masters.iter_mut().for_each(|m| m.location.set(slope, 0.0));
    for (from, id, name) in [(0usize, "m03", "Italic"), (1, "m04", "Bold Italic")] {
        let mut m = masters[from].clone();
        (m.id, m.name) = (id.into(), name.into());
        m.location.set(slope, 1.0);
        masters.push(m);
    }
    for i in 0..f.glyphs.len() {
        let mut g = f.glyphs.get_mut_at(i).unwrap();
        for (from, id) in [(0usize, "m03"), (1, "m04")] {
            let mut layer = g.layers[from].clone();
            (layer.id, layer.master) = (id.into(), id.into());
            layer.info.hints.clear();
            for shape in &mut layer.shapes {
                if let Shape::Path(p) = shape {
                    p.nodes.iter_mut().for_each(|n| n.x += 0.2 * n.y);
                }
            }
            if g.name == "I" {
                let n = |x, y| Node::new(x, y, NodeKind::Line);
                layer.shapes = vec![Shape::Path(Path::new(true, vec![n(50.0, 0.0), n(150.0, 0.0), n(240.0, 700.0)]))];
            }
            g.layers.push(layer);
        }
    }
    set_tt_instructions(f.glyph_mut("o").unwrap().layer_mut("m03").unwrap(), &snap(9)).unwrap();
    set_tt_instructions(f.glyph_mut("J").unwrap().layer_mut("m03").unwrap(), &snap(0)).unwrap();
    let instance =
        |name: &str, location: Vec<f64>| glyphcraft_model::Instance { name: name.into(), location: PerAxis::as_read(location), ..Default::default() };
    f.instances = std::sync::Arc::new(vec![
        instance("Medium", vec![150.0, 0.0]),
        instance("Medium Italic", vec![150.0, 1.0]),
        instance("Italic", vec![100.0, 1.0]),
    ]);
    f
}

/// The program lengths of `o`, `H`, `I` and `J`.
fn lengths(out: &Compiled) -> [usize; 4] {
    let font = FontRef::new(&out.bytes).unwrap();
    ["o", "H", "I", "J"].map(|name| program(&font, gid(out, name)).len())
}

fn table(out: &Compiled, tag: &[u8; 4]) -> Vec<u8> {
    FontRef::new(&out.bytes).unwrap().table_data(skrifa::Tag::new(tag)).unwrap_or_else(|| panic!("no {tag:?}")).as_bytes().to_vec()
}

/// Checks a font at each value of the discrete axis of [`roman_and_italic`].
fn has_the_hints_of_each_value(roman: &Compiled, italic: &Compiled) {
    let [ro, rh, ri, rj] = lengths(roman);
    let [io, ih, ii, ij] = lengths(italic);
    assert!(rh > 0 && ri > 0 && rj == 0, "the roman has the main master's instructions: {:?}", roman.warnings);
    assert!(io > 0 && io < ro, "the italic's one instruction for `o`, not the roman's: {io} against {ro}, {:?}", italic.warnings);
    assert!(ih > 0, "`H` takes the main master's, which fit: {:?}", italic.warnings);
    assert_eq!(ii, 0, "the main master's do not fit the italic `I`");
    assert!(ij > 0, "an instruction the main master lacks: {:?}", italic.warnings);
    let unfit = |out: &Compiled| out.warnings.iter().filter(|w| w.contains("do not fit their outlines")).cloned().collect::<Vec<_>>();
    assert!(unfit(roman).is_empty(), "{:?}", unfit(roman));
    let about = unfit(italic);
    assert_eq!(about.len(), 1, "{:?}", italic.warnings);
    assert!(about[0].contains("`Italic`") && about[0].contains("`I`") && !about[0].contains("`J`"), "{about:?}");
    runs_everywhere(&roman.bytes);
    runs_everywhere(&italic.bytes);
}

#[test]
fn static_fonts_take_the_instructions_of_the_hint_master_of_their_discrete_value() {
    let f = roman_and_italic();
    let built = |target: Target| compile(&f, &target, crate::Flavour::TrueType, &Options::default()).unwrap();
    for (roman, italic) in [
        (Target::Instance(0), Target::Instance(1)),
        (Target::Instance(0), Target::Instance(2)),
        (Target::Master("m01".into()), Target::Master("m03".into())),
        (Target::Master("m02".into()), Target::Master("m04".into())),
    ] {
        has_the_hints_of_each_value(&built(roman), &built(italic));
    }
}

#[test]
fn the_variable_font_of_each_discrete_value_has_its_hint_master_s_programs() {
    let mut f = roman_and_italic();
    f.instances = Default::default();
    let f = crate::var::with_subspace_settings(&f).unwrap().unwrap();
    let built = |setting: usize| {
        assert!(
            f.instances[setting].location.in_order(&f.axes).ends_with(&[setting as f64]),
            "setting {setting}: {:?}",
            f.instances[setting].location
        );
        crate::var::compile_variable(&f, Some(setting), &Options::default(), &crate::var::VariableOptions::default()).unwrap().compiled
    };
    has_the_hints_of_each_value(&built(0), &built(1));
}

/// Italic masters change nothing in the roman fonts.
#[test]
fn a_roman_font_is_hinted_as_without_its_italic() {
    let f = roman_and_italic();
    let mut alone = f.clone();
    let slope = alone.axes.edit().pop().unwrap().id;
    alone.forget_axis(slope);
    let masters = std::sync::Arc::make_mut(&mut alone.masters);
    masters.truncate(2);
    for i in 0..alone.glyphs.len() {
        alone.glyphs.get_mut_at(i).unwrap().layers.truncate(2);
    }
    let instances = std::sync::Arc::make_mut(&mut alone.instances);
    instances.truncate(1);
    for target in [Target::Master("m01".into()), Target::Master("m02".into()), Target::Instance(0)] {
        let built = |f: &Font| compile(f, &target, crate::Flavour::TrueType, &Options::default()).unwrap();
        let (with, without) = (built(&f), built(&alone));
        for tag in [b"glyf", b"cvt ", b"fpgm", b"prep", b"maxp"] {
            assert_eq!(table(&with, tag), table(&without, tag), "{target:?} {}", String::from_utf8_lossy(tag));
        }
    }
}

#[test]
fn naming_an_italic_master_as_the_main_one_leaves_the_roman_its_own_instructions() {
    let mut f = roman_and_italic();
    let plain = lengths(&compile(&f, &Target::Master("m01".into()), crate::Flavour::TrueType, &Options::default()).unwrap());
    std::sync::Arc::make_mut(&mut f.info).params.0.push(Param::new("Get Hints From Master", Value::String(Str::new("m03"))));
    let out = compile(&f, &Target::Master("m01".into()), crate::Flavour::TrueType, &Options::default()).unwrap();
    let [o, h, i, j] = lengths(&out);
    assert_eq!([o, h, i], plain[..3], "{:?}", out.warnings);
    assert!(j > 0, "`J` takes the italic main master's instruction, which fits: {:?}", out.warnings);
}

/// Instructions name zones by their place in the main master's list, so an italic instance has
/// its zones in that order, not in that of the master it is interpolated from.
/// Only an alternate or intermediate layer's instructions are meant for paths that differ.
#[test]
fn a_backup_layer_does_not_silence_the_unfit_warning() {
    let mut f = roman_and_italic();
    {
        let mut g = f.glyph_mut("I").unwrap();
        let mut backup = g.layers[0].clone();
        (backup.id, backup.master) = ("backup".into(), "m03".into());
        g.layers.push(backup);
    }
    let italic = compile(&f, &Target::Instance(2), crate::Flavour::TrueType, &Options::default()).unwrap();
    assert!(italic.warnings.iter().any(|w| w.contains("do not fit their outlines") && w.contains("`I`")), "{:?}", italic.warnings);
}

#[test]
fn an_italic_instance_lists_its_zones_as_the_main_master_does() {
    let zone = |(name, position): (&str, i64)| {
        let mut d = glyphcraft_model::plist::Dict::new();
        d.insert("name", Value::String(Str::new(name)));
        d.insert("position", Value::Number(Number::int(position)));
        d.insert("size", Value::Number(Number::int(16)));
        Value::Dict(d)
    };
    let zones = |list: [(&str, i64); 2]| Param::new("TTFZones", Value::Array(Array { items: list.map(zone).to_vec(), ..Default::default() }));
    let cvt = |italic: [(&str, i64); 2]| {
        let mut f = roman_and_italic();
        for (i, m) in std::sync::Arc::make_mut(&mut f.masters).iter_mut().enumerate() {
            m.params.0.push(zones(if i < 2 { [("low", 10), ("high", 500)] } else { italic }));
        }
        let built = |target: Target| table(&compile(&f, &target, crate::Flavour::TrueType, &Options::default()).unwrap(), b"cvt ");
        (built(Target::Instance(1)), built(Target::Master("m03".into())), built(Target::Instance(0)))
    };
    let (instance, master, roman) = cvt([("high", 470), ("low", 30)]);
    assert_eq!(instance, master, "the instance has the values its two masters share");
    assert_ne!(instance, roman, "the italic's values, not the roman's");
    let (in_order, ..) = cvt([("low", 30), ("high", 470)]);
    assert_eq!(instance, in_order, "the order of the italic masters' lists does not count");
}

/// Generate Instances and Instance as Master: the source made from an instance has the
/// instructions of the hint master of its discrete value and interpolated TTFZones, whatever the
/// master that weighs most in it holds; a stem hint without nodes keeps its interpolated numbers.
#[test]
fn a_source_made_from_an_instance_has_the_instructions_the_instance_exports_with() {
    let stem = |place: [i64; 2]| {
        let mut d = glyphcraft_model::plist::Dict::new();
        d.insert("horizontal", Value::Bool(true));
        d.insert("place", Value::Array(Array { items: place.map(|v| Value::Number(Number::int(v))).to_vec(), ..Default::default() }));
        glyphcraft_model::Hint { family: glyphcraft_model::Family::Glyphs, value: Value::Dict(d) }
    };
    let zone = |position: i64| {
        let mut d = glyphcraft_model::plist::Dict::new();
        d.insert("name", Value::String(Str::new("low")));
        d.insert("position", Value::Number(Number::int(position)));
        d.insert("size", Value::Number(Number::int(16)));
        Param::new("TTFZones", Value::Array(Array { items: vec![Value::Dict(d)], ..Default::default() }))
    };
    let mut f = roman_and_italic();
    for (m, position) in std::sync::Arc::make_mut(&mut f.masters).iter_mut().zip([10, 30, 50, 90]) {
        m.params.0.push(zone(position));
    }
    // The bold masters weigh most in the instances, and have instructions that do not count.
    std::sync::Arc::make_mut(&mut f.instances).iter_mut().take(2).for_each(|i| i.location.set(f.axes[0].id, 175.0));
    let snap = [instruction(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, node(0, 3), None, None)];
    for (glyph, id) in [("o", "m02"), ("o", "m04"), ("J", "m04")] {
        set_tt_instructions(f.glyph_mut(glyph).unwrap().layer_mut(id).unwrap(), &snap).unwrap();
    }
    for (id, place) in [("m01", [80, 20]), ("m02", [120, 40]), ("m03", [80, 20]), ("m04", [120, 40])] {
        f.glyph_mut("J").unwrap().layer_mut(id).unwrap().info.hints.insert(0, stem(place));
    }

    let instructions = |l: &glyphcraft_model::Layer| glyphcraft_hinting::tt::join_hints(&[], &l.info.hints);
    let of = |glyph: &str, master: &str| instructions(f.glyph(glyph).unwrap().layer(master).unwrap());
    for (index, own, position) in [(0, "m01", 25.0), (1, "m03", 80.0)] {
        let options = glyphcraft_interp::instance::options_for(&f, index).unwrap();
        let (out, notes) = crate::hinted_instance_font(&f, index, &options).unwrap();
        let layer = |glyph: &str| &out.glyph(glyph).unwrap().layers[0];
        assert_eq!(instructions(layer("o")), of("o", own), "instance {index}: {notes:?}");
        assert_ne!(of("o", "m02"), of("o", own));
        assert_eq!(instructions(layer("H")), of("H", "m01"), "instance {index}: {notes:?}");
        assert_eq!(instructions(layer("J")), of("J", own), "instance {index}: {notes:?}");
        let place = layer("J").info.hints[0].value.as_dict().unwrap().get("place").unwrap().as_array().unwrap();
        let place: Vec<f64> = place.items.iter().map(|v| v.as_num().unwrap().as_f64()).collect();
        assert_eq!(place, [110.0, 35.0], "instance {index}");
        let settings = glyphcraft_hinting::HintSettings::for_master(&out, &out.masters[0].id).unwrap();
        assert_eq!(settings.tt_zones.iter().map(|z| z.position).collect::<Vec<_>>(), [position], "instance {index}");
        assert_eq!(out.masters[0].params.0.len(), f.masters[0].params.0.len(), "instance {index}: only the masters' own parameters");
    }
}

/// A TTFZones or TTFStems parameter of one entry with `deltas`: (column, PPM), one pixel up.
fn with_deltas(param: &str, name: &str, numbers: [(&str, i64); 2], deltas: &[(&str, u16)]) -> Param {
    let mut table = glyphcraft_model::plist::Dict::new();
    for (column, ppm) in deltas {
        let mut cells = glyphcraft_model::plist::Dict::new();
        cells.insert(ppm.to_string(), Value::Number(Number::int(1)));
        table.insert(*column, Value::Dict(cells));
    }
    let mut d = glyphcraft_model::plist::Dict::new();
    d.insert("name", Value::String(Str::new(name)));
    for (key, v) in numbers {
        d.insert(key, Value::Number(Number::int(v)));
    }
    if !deltas.is_empty() {
        d.insert("deltas", Value::Dict(table));
    }
    Param::new(param, Value::Array(Array { items: vec![Value::Dict(d)], ..Default::default() }))
}

/// [`two_masters`] with a zone and a stem that differ between the masters, both with `deltas` on
/// the main master, and the instances Medium (150), Bold (200, not interpolated) and Forced (200,
/// interpolated with weights of its own).
fn with_definitions(deltas: &[(&str, u16)]) -> Font {
    let mut f = two_masters();
    let zone = |at: i64, deltas: &[(&str, u16)]| with_deltas("TTFZones", "xHeight", [("position", at), ("size", 12)], deltas);
    let stem = |width: i64, deltas: &[(&str, u16)]| with_deltas("TTFStems", "thick", [("width", width), ("horizontal", 1)], deltas);
    let masters = std::sync::Arc::make_mut(&mut f.masters);
    masters[0].params.0.extend([zone(500, deltas), stem(60, deltas)]);
    masters[1].params.0.extend([zone(540, &[]), stem(120, &[])]);
    let at = |name: &str, v: f64| glyphcraft_model::Instance { name: name.into(), location: PerAxis::as_read(vec![v]), ..Default::default() };
    let forced = glyphcraft_model::Instance { manual_interpolation: true, interpolation: vec![("m02".into(), 1.0)], ..at("Forced", 200.0) };
    f.instances = std::sync::Arc::new(vec![at("Medium", 150.0), at("Bold", 200.0), forced]);
    f
}

/// The pixel deltas of zones and stems an instance gets (`hinting.tt.zones.deltas`): those of its
/// own column, else of the master it sits at, interpolated or not; between the masters none, with
/// a warning.
#[test]
fn an_instance_takes_the_zone_and_stem_deltas_of_the_master_it_sits_at() {
    let built = |f: &Font, target: Target| {
        let out = compile(f, &target, crate::Flavour::TrueType, &Options::default()).unwrap();
        let lost = out.warnings.iter().filter(|w| w.contains("pixel deltas do not interpolate")).cloned().collect::<Vec<_>>();
        (table(&out, b"prep"), lost)
    };
    let of_masters = with_definitions(&[("m01", 12), ("m02", 14)]);
    assert_eq!(crate::needs_instance_font(&of_masters, &Target::Instance(1)), None);
    assert_eq!(crate::needs_instance_font(&of_masters, &Target::Instance(2)), Some(2), "the fixture tells the two paths apart");
    let (plain, _) = built(&with_definitions(&[]), Target::Master("m02".into()));
    let (light, _) = built(&of_masters, Target::Master("m01".into()));
    let (bold, lost) = built(&of_masters, Target::Master("m02".into()));
    assert!(lost.is_empty(), "{lost:?}");
    assert!(bold != plain && light != plain && light != bold);

    for i in [1, 2] {
        assert_eq!(built(&of_masters, Target::Instance(i)), (bold.clone(), Vec::new()), "instance {i} sits at m02");
    }
    let (between, lost) = built(&of_masters, Target::Instance(0));
    assert_eq!(between, plain, "no deltas between the masters");
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert!(lost[0].contains("`Medium`") && lost[0].contains("zone `xHeight`, stem `thick`"), "{lost:?}");

    // A column named after an instance goes before its master's.
    let named = with_definitions(&[("m02", 14), ("Medium", 12), ("Bold", 12), ("Forced", 12)]);
    for i in 0..3 {
        assert_eq!(built(&named, Target::Instance(i)), (light.clone(), Vec::new()), "instance {i} has a column");
    }
    let of_others = with_definitions(&[("Bold", 12)]);
    assert_eq!(built(&of_others, Target::Instance(0)), (plain.clone(), Vec::new()), "another instance's deltas are no loss");

    // A name that is a master's id does not make the master's column the instance's.
    let mut like_a_master = of_masters.clone();
    std::sync::Arc::make_mut(&mut like_a_master.instances)[0].name = "m01".into();
    let (between, lost) = built(&like_a_master, Target::Instance(0));
    assert_eq!((between, lost.len()), (plain, 1), "{lost:?}");
}

/// A variable font has the default master's deltas, exported with a variable font setting or
/// without one.
#[test]
fn a_variable_font_has_the_deltas_of_the_default_master() {
    let mut f = with_definitions(&[("m01", 12), ("m02", 14)]);
    let setting = glyphcraft_model::Instance { name: "VF".into(), kind: Some("variable".into()), ..Default::default() };
    std::sync::Arc::make_mut(&mut f.instances).push(setting);
    let built = |f: &Font, setting: Option<usize>| {
        let var = crate::var::compile_variable(f, setting, &Options::default(), &crate::var::VariableOptions::default()).unwrap();
        table(&var.compiled, b"prep")
    };
    let light = built(&f, None);
    assert_eq!(built(&f, Some(3)), light);
    assert_ne!(built(&with_definitions(&[]), None), light);
}

/// An interpolated instance at a master that is not the main one has that master's zones, in the
/// order instructions count them in and with the main master's deltas for it.
#[test]
fn an_interpolated_instance_at_the_second_master_lists_its_zones_as_the_main_master_does() {
    let mut f = with_definitions(&[("m02", 14)]);
    let zone = |name: &str, at: i64| with_deltas("TTFZones", name, [("position", at), ("size", 12)], &[]).value;
    let add = |m: &mut glyphcraft_model::Master, first: bool, v: Value| {
        let (Some(Value::Array(list)), Value::Array(mut more)) = (m.params.0.iter_mut().find(|p| p.name == "TTFZones").map(|p| &mut p.value), v)
        else {
            panic!("no zones")
        };
        list.items.insert(if first { 0 } else { 1 }, more.items.remove(0));
    };
    let masters = std::sync::Arc::make_mut(&mut f.masters);
    add(&mut masters[0], false, zone("base", 0));
    add(&mut masters[1], true, zone("base", -8));
    let built = |target: Target| {
        let out = compile(&f, &target, crate::Flavour::TrueType, &Options::default()).unwrap();
        (table(&out, b"cvt "), table(&out, b"prep"))
    };
    assert_eq!(built(Target::Instance(2)), built(Target::Master("m02".into())));
}
