//! The contour direction of an opened TrueType font (FIX.32): the document has its contours the way
//! sources are drawn, and every export gives them the direction the format needs.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::{Str, Value as PValue};
use glyphcraft_engine::model::{Axis, Component, Font, Node, NodeKind, Path, Shape, Transform};
use glyphcraft_hinting::imported::set_imported_program;
use glyphcraft_hinting::settings::PREP_TABLE_ASSEMBLY;
use serde_json::{Value, json};
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider as _;
use skrifa::raw::tables::glyf::Glyph as RawGlyph;
use skrifa::raw::types::Tag;
use skrifa::{FontRef, MetadataProvider as _};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-tt-direction-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Builds the open font as `format` with `outlines`, its overlaps kept unless those say otherwise.
fn build_with(s: &mut Session, dir: &FsPath, name: &str, format: &str, outlines: Value) -> (PathBuf, Vec<u8>) {
    let file = dir.join(name);
    let mut all = json!({"removeOverlaps": false});
    all.as_object_mut().unwrap().extend(outlines.as_object().unwrap().clone());
    run(s, "font.compile", json!({"formats": [format], "destination": file, "timestamp": 0, "outlines": all}));
    let bytes = std::fs::read(&file).unwrap();
    (file, bytes)
}

fn build(s: &mut Session, dir: &FsPath, name: &str, format: &str) -> (PathBuf, Vec<u8>) {
    build_with(s, dir, name, format, json!({}))
}

fn glyf(bytes: &[u8]) -> Vec<u8> {
    FontRef::new(bytes).unwrap().table_data(Tag::new(b"glyf")).unwrap().as_bytes().to_vec()
}

/// The points of a simple glyph (place, on-curve) in order, and its program.
fn points(bytes: &[u8], c: char) -> (Vec<(i16, i16, bool)>, Vec<u8>) {
    let font = FontRef::new(bytes).unwrap();
    let gid = font.charmap().map(c).unwrap();
    let Some(RawGlyph::Simple(g)) = font.loca(None).unwrap().get_glyf(gid, &font.glyf().unwrap()).unwrap() else { panic!("{c} is not simple") };
    (g.points().map(|p| (p.x, p.y, p.on_curve)).collect(), g.instructions().to_vec())
}

/// Twice the signed area of each contour of the glyph of `c`, its on-curve points joined: positive when it runs
/// counter-clockwise. `weight`: the place on the weight axis of a variable font.
fn areas_at(bytes: &[u8], c: char, weight: Option<f32>) -> Vec<f64> {
    #[derive(Default)]
    struct Pen(Vec<Vec<(f64, f64)>>);
    impl Pen {
        fn add(&mut self, x: f32, y: f32) {
            self.0.last_mut().unwrap().push((f64::from(x), f64::from(y)));
        }
    }
    impl OutlinePen for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.push(Vec::new());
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
    let font = FontRef::new(bytes).unwrap();
    let location = font.axes().location(weight.map(|w| ("wght", w)));
    let glyph = font.outline_glyphs().get(font.charmap().map(c).unwrap()).unwrap();
    let mut pen = Pen::default();
    glyph.draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut pen).unwrap();
    let area = |c: &Vec<(f64, f64)>| -> f64 { (0..c.len()).map(|i| (c[i], c[(i + 1) % c.len()])).map(|(p, q)| p.0 * q.1 - q.0 * p.1).sum() };
    pen.0.iter().map(area).collect()
}

fn areas(bytes: &[u8], c: char) -> Vec<f64> {
    areas_at(bytes, c, None)
}

fn all_run(areas: &[f64], clockwise: bool) -> bool {
    !areas.is_empty() && areas.iter().all(|a| (*a < 0.0) == clockwise)
}

/// The program of `H`, which moves its first point.
const PROGRAM: &str = "SVTCA[0]\nPUSHB[ ] 0\nMDAP[1]";
const PROGRAM_BYTES: [u8; 4] = [0x00, 0xB0, 0x00, 0x2F];

/// A source whose TrueType font has:
/// - `A`: two overlapping squares and a contour with a quadratic curve, each clockwise in the font;
/// - `B`: `A` mirrored, a component;
/// - `W`: one contour the font itself has the wrong way round, counter-clockwise;
/// - `H`: a clockwise contour with a program that numbers its points.
fn source() -> Font {
    let mut f = Font::new("Direction");
    let node = |x, y, kind| Node::new(x, y, kind);
    let curved = Path::new(
        true,
        vec![
            node(600.0, 0.0, NodeKind::Line),
            node(800.0, 0.0, NodeKind::Line),
            node(800.0, 400.0, NodeKind::OffCurve),
            node(600.0, 500.0, NodeKind::QCurve),
        ],
    );
    let turned = |mut p: Path| {
        p.reverse();
        p
    };
    f.glyph_mut("A").unwrap().layers[0].shapes =
        [Path::rect(0.0, 0.0, 300.0, 300.0), Path::rect(200.0, 200.0, 500.0, 500.0), curved].into_iter().map(Shape::Path).collect();
    f.glyph_mut("B").unwrap().layers[0].shapes = vec![Shape::Component(Component {
        id: Default::default(),
        glyph: "A".into(),
        transform: Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 900.0, 0.0]),
        info: Default::default(),
        extra: Default::default(),
    })];
    f.glyph_mut("W").unwrap().layers[0].shapes = vec![Shape::Path(turned(Path::rect(10.0, 0.0, 200.0, 300.0)))];
    {
        let mut h = f.glyph_mut("H").unwrap();
        // An own program is written with the nodes in their order, so this is the font's contour.
        h.layers[0].shapes = vec![Shape::Path(turned(Path::rect(50.0, 0.0, 150.0, 700.0)))];
        set_imported_program(&mut h.layers[0], PROGRAM.into());
    }
    // Opening keeps glyph programs only beside a `prep`, `fpgm` or `cvt` table.
    Arc::make_mut(&mut f.masters)[0].params.set(PREP_TABLE_ASSEMBLY, PValue::String(Str::new("PUSHB[ ] 1\nPOP[ ]")));
    f
}

/// `source()` with a second master, at weight 200 against 100, whose `A` is wider.
fn two_masters() -> Font {
    let mut f = source();
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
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
        if g.name == "A" {
            for shape in &mut layer.shapes {
                let Shape::Path(p) = shape else { panic!("paths") };
                p.nodes.iter_mut().for_each(|n| n.x *= 1.5);
            }
        }
        g.layers.push(layer);
    }
    f
}

/// `font` as a session's document, and what it builds as `format`.
fn first(font: Font, dir: &FsPath, format: &str) -> (PathBuf, Vec<u8>) {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    build(&mut s, dir, "first.ttf", format)
}

fn opened(path: &FsPath) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.open", json!({"path": path}));
    s
}

/// The places of the nodes of the first path of `glyph`.
fn nodes(s: &Session, glyph: &str) -> Vec<(f64, f64)> {
    let Some(Shape::Path(p)) = s.font().unwrap().glyph(glyph).unwrap().layers[0].shapes.first().cloned() else { panic!("{glyph}: a path") };
    p.nodes.iter().map(|n| (n.x, n.y)).collect()
}

#[test]
fn an_opened_truetype_font_exports_with_its_own_direction() {
    let dir = temp("export");
    let (ttf, made) = first(source(), &dir, "ttf");
    assert!(all_run(&areas(&made, 'A'), true), "a TrueType font has its outer contours clockwise");
    assert!(all_run(&areas(&made, 'W'), false), "and this one the wrong way round");
    assert_eq!(points(&made, 'H').1, PROGRAM_BYTES);
    let mut s = opened(&ttf);
    assert!(matches!(s.font().unwrap().glyph("B").unwrap().layers[0].shapes[..], [Shape::Component(_)]), "the font keeps `B` a composite");
    assert_eq!(nodes(&s, "A"), [(0.0, 0.0), (300.0, 0.0), (300.0, 300.0), (0.0, 300.0)], "drawn as in any source");

    // The points and their order, the components and the programs.
    for (name, outlines) in [("again.ttf", json!({})), ("kept.ttf", json!({"keepDirection": true}))] {
        let (_, again) = build_with(&mut s, &dir, name, "ttf", outlines);
        assert_eq!(glyf(&again), glyf(&made), "{name}");
    }
    for (name, format, outlines, contours, clockwise) in [
        ("merged.ttf", "ttf", json!({"removeOverlaps": true}), 2, true),
        ("simple.ttf", "ttf", json!({"decomposeComponents": true}), 3, true),
        ("static.otf", "otf", json!({}), 3, false),
        ("merged.otf", "otf", json!({"removeOverlaps": true}), 2, false),
        ("cff2.otf", "otf-cff2", json!({}), 3, false),
    ] {
        let (_, bytes) = build_with(&mut s, &dir, name, format, outlines);
        let a = areas(&bytes, 'A');
        assert!(a.len() == contours && all_run(&a, clockwise), "{name}: {a:?}");
        // A reader mirrors the contours of a composite; decomposed, they keep the direction of the others.
        if name != "merged.ttf" {
            let b = areas(&bytes, 'B');
            assert!(b.len() == contours && all_run(&b, clockwise), "{name}, the mirrored component: {b:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_opened_variable_truetype_font_exports_with_its_own_direction() {
    let dir = temp("variable");
    let (ttf, made) = first(two_masters(), &dir, "variable");
    let mut s = opened(&ttf);
    assert_eq!(s.font().unwrap().masters.len(), 2);
    let (_, again) = build(&mut s, &dir, "again.ttf", "variable");
    for c in ['A', 'H'] {
        assert_eq!(points(&again, c), points(&made, c), "{c}");
    }
    for weight in [100.0, 200.0] {
        let a = areas_at(&made, 'A', Some(weight));
        assert!(a.len() == 3 && all_run(&a, true), "{weight}: {a:?}");
        assert_eq!(areas_at(&again, 'A', Some(weight)), a, "{weight}");
    }
    let (_, cff2) = build(&mut s, &dir, "cff2.otf", "variable-cff2");
    assert!(all_run(&areas_at(&cff2, 'A', Some(200.0)), false));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A contour drawn or pasted into an opened font is drawn as in any source, so it needs the same
/// treatment as the contours that came with the font.
#[test]
fn a_contour_added_to_an_opened_truetype_font_runs_with_the_others() {
    let dir = temp("mixed");
    let (ttf, _) = first(source(), &dir, "ttf");
    let mut s = opened(&ttf);
    let square = json!([{"x": 900, "y": 0}, {"x": 1000, "y": 0}, {"x": 1000, "y": 100}, {"x": 900, "y": 100}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": square}));
    for (name, format, clockwise) in [("mixed.ttf", "ttf", true), ("mixed.otf", "otf", false)] {
        let (_, bytes) = build(&mut s, &dir, name, format);
        let a = areas(&bytes, 'A');
        assert!(a.len() == 4 && all_run(&a, clockwise), "{name}: {a:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Correct Path Direction means the same as in any source: a contour the font has the wrong way
/// round is right in every export after it, and the right ones stay as they are.
#[test]
fn correcting_the_direction_of_an_opened_truetype_font_mends_its_exports() {
    let dir = temp("correct");
    let (ttf, made) = first(source(), &dir, "ttf");
    let mut s = opened(&ttf);
    let before = nodes(&s, "A");
    run(&mut s, "path.correctPathDirection", json!({"glyph": "A"}));
    assert_eq!(nodes(&s, "A"), before);
    run(&mut s, "path.correctPathDirection", json!({"glyph": "W"}));
    let (_, truetype) = build(&mut s, &dir, "corrected.ttf", "ttf");
    assert_eq!(points(&truetype, 'A'), points(&made, 'A'));
    assert!(all_run(&areas(&truetype, 'W'), true));
    let (_, cff) = build(&mut s, &dir, "corrected.otf", "otf");
    assert!(all_run(&areas(&cff, 'W'), false));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Assembly typed for a glyph of an opened TrueType font numbers the points as the font does.
#[test]
fn a_program_set_in_an_opened_truetype_font_numbers_the_fonts_points() {
    let dir = temp("assembly");
    let (ttf, made) = first(source(), &dir, "ttf");
    let mut s = opened(&ttf);
    let ask = |s: &mut Session, glyph: &str, own: bool| run(s, "hint.tt.getPointIndexes", json!({"glyph": glyph, "ownProgram": own}));
    let before = ["A", "H"].map(|glyph| ask(&mut s, glyph, true));
    for glyph in ["A", "H"] {
        run(&mut s, "hint.tt.setAssembly", json!({"target": {"glyph": glyph}, "assembly": "SVTCA[1]"}));
    }
    let (_, again) = build(&mut s, &dir, "again.ttf", "ttf");
    for (c, before) in ['A', 'H'].into_iter().zip(before) {
        let (font, program) = points(&again, c);
        assert_eq!((&font, program), (&points(&made, c).0, vec![0x01]), "{c}");
        // The numbers the command gives for the text, before and after it is set.
        let glyph = c.to_string();
        assert_eq!(ask(&mut s, &glyph, false), before, "{c}");
        assert_eq!(before["count"], json!(font.len()), "{c}");
        for (path, shape) in s.font().unwrap().glyph(&glyph).unwrap().layers[0].shapes.iter().enumerate() {
            let Shape::Path(p) = shape else { panic!("{c}: a path") };
            for (i, n) in p.nodes.iter().enumerate() {
                let at = font[before["paths"][path][i].as_u64().unwrap() as usize];
                assert_eq!((f64::from(at.0), f64::from(at.1), at.2), (n.x, n.y, n.on_curve()), "{c}: node ({path}, {i})");
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_source_saved_from_an_opened_truetype_font_exports_the_same() {
    let dir = temp("saved");
    let (ttf, made) = first(source(), &dir, "ttf");
    for file in ["Saved.glyphcraft", "Saved.glyphs", "Saved.ufo"] {
        let mut s = opened(&ttf);
        run(&mut s, "file.saveAs", json!({"path": dir.join(file)}));
        let mut s = opened(&dir.join(file));
        assert_eq!(nodes(&s, "A"), [(0.0, 0.0), (300.0, 0.0), (300.0, 300.0), (0.0, 300.0)], "{file}");
        let (_, bytes) = build(&mut s, &dir, "saved.ttf", "ttf");
        for c in ['A', 'W', 'H'] {
            assert_eq!(points(&bytes, c), points(&made, c), "{file}: {c}");
        }
        assert_eq!(areas(&bytes, 'B'), areas(&made, 'B'), "{file}");
    }
    let converted = dir.join("Converted.ufo");
    run(&mut Session::new(), "font.convert", json!({"input": ttf, "to": "ufo", "output": converted}));
    let (_, bytes) = build(&mut opened(&converted), &dir, "converted.ttf", "ttf");
    for c in ['A', 'W', 'H'] {
        assert_eq!(points(&bytes, c), points(&made, c), "converted: {c}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `outlines.convertCurves` reverses a source's contours as cu2qu does, for a compile that then
/// keeps their direction; that holds too for a file saved from an opened TrueType font.
#[test]
fn a_converted_file_of_an_opened_truetype_font_keeps_its_direction_on_request() {
    let dir = temp("converted");
    let (ttf, _) = first(source(), &dir, "ttf");
    let saved = dir.join("Saved.glyphcraft");
    run(&mut opened(&ttf), "file.saveAs", json!({"path": saved}));
    for (name, options, clockwise) in [("reversed", json!({}), true), ("drawn", json!({"keepDirection": true}), false)] {
        let converted = dir.join(format!("{name}.glyphcraft"));
        let mut p = json!({"input": saved, "to": "quadratic", "output": converted});
        p.as_object_mut().unwrap().extend(options.as_object().unwrap().clone());
        run(&mut Session::new(), "outlines.convertCurves", p);
        let mut s = opened(&converted);
        let runs_clockwise = nodes(&s, "A")[1] == (0.0, 300.0);
        assert_eq!(runs_clockwise, clockwise, "{name}: {:?}", nodes(&s, "A"));
        let (_, bytes) = build_with(&mut s, &dir, &format!("{name}.ttf"), "ttf", json!({"keepDirection": clockwise}));
        assert!(all_run(&areas(&bytes, 'A'), true), "{name}: {:?}", areas(&bytes, 'A'));
    }
    // The other commands that write a source file back take the saved file too.
    for (id, params) in [("font.transform", json!({"font": saved, "scale": 0.5})), ("font.subset", json!({"font": saved, "keep": {"glyphs": ["A"]}}))]
    {
        let written = dir.join(format!("{id}.glyphcraft"));
        let mut params = params;
        params["output"] = json!(written);
        run(&mut Session::new(), id, params);
        assert!(!nodes(&opened(&written), "A").is_empty(), "{id}");
    }
    let wound = dir.join("wound.glyphcraft");
    run(&mut Session::new(), "outlines.correctDirection", json!({"input": saved, "flavour": "truetype", "output": wound}));
    let (_, bytes) = build_with(&mut opened(&wound), &dir, "wound.ttf", "ttf", json!({"keepDirection": true}));
    assert!(all_run(&areas(&bytes, 'A'), true), "wound: {:?}", areas(&bytes, 'A'));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A native file saved from an opened variable TrueType font is a source, and instances are made from it as from any.
#[test]
fn a_source_saved_from_an_opened_variable_font_gives_instances() {
    let dir = temp("instances");
    let (ttf, _) = first(two_masters(), &dir, "variable");
    let saved = dir.join("Saved.glyphcraft");
    run(&mut opened(&ttf), "file.saveAs", json!({"path": saved}));
    let instance = |to: &str| {
        let output = dir.join(format!("medium.{to}"));
        run(&mut Session::new(), "font.instantiate", json!({"input": saved, "location": {"wght": 150}, "to": to, "output": output}));
        output
    };
    // Halfway between 300 units and one and a half times that.
    assert_eq!(nodes(&opened(&instance("ufo")), "A"), [(0.0, 0.0), (375.0, 0.0), (375.0, 300.0), (0.0, 300.0)]);
    let bytes = std::fs::read(instance("ttf")).unwrap();
    assert!(points(&bytes, 'A').0.contains(&(375, 300, true)), "{:?}", points(&bytes, 'A').0);
    assert!(all_run(&areas(&bytes, 'A'), true), "{:?}", areas(&bytes, 'A'));
    std::fs::remove_dir_all(&dir).unwrap();
}
