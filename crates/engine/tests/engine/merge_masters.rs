//! `font.mergeMasters` (P12.cli.16, .17): a designspace and its compiled masters made into a
//! variable font.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_compile::var::interpolatable::compile_masters;
use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_compile::{Flavour, Options};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Axis, Component, Font, Glyph, GlyphTable, Layer, Master, Node, NodeKind, Path as Contour, Shape};
use serde_json::{Value, json};
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, MetadataProvider};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-merge-masters-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(params: Value) -> Value {
    Session::new().execute("font.mergeMasters", &params).unwrap_or_else(|e| panic!("{params}: {e}"))
}

fn refused(params: Value) -> String {
    Session::new().execute("font.mergeMasters", &params).unwrap_err().to_string()
}

fn rect(w: f64) -> Shape {
    Shape::Path(Contour::rect(0.0, 0.0, w, 700.0))
}

/// A closed shape with two cubic segments, `w` units wide.
fn bowl(w: f64) -> Shape {
    let nodes = [
        (0.0, 0.0, NodeKind::Line),
        (0.0, 400.0, NodeKind::OffCurve),
        (w * 0.2, 700.0, NodeKind::OffCurve),
        (w, 700.0, NodeKind::Curve),
        (w, 300.0, NodeKind::OffCurve),
        (w * 0.8, 0.0, NodeKind::OffCurve),
        (w * 0.5, 0.0, NodeKind::Curve),
    ];
    Shape::Path(Contour::new(true, nodes.into_iter().map(|(x, y, kind)| Node::new(x, y, kind)).collect()))
}

fn layer(master: &str, width: f64, shape: Shape) -> Layer {
    let mut l = Layer::new(master, width);
    l.shapes = vec![shape];
    l
}

/// Thin (100) and Black (900) with a rectangle `a`, a cubic shape `o`, `b` with an intermediate
/// layer at 500, and `d`, which moves the component `a`.
fn family() -> Font {
    let mut f = Font::new("Merge Test");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master =
        |id: &str, name: &str, at: f64| Master { id: id.into(), name: name.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    f.masters = Arc::new(vec![master("thin", "Thin", 100.0), master("black", "Black", 900.0)]);
    let mut brace = layer("thin", 451.0, rect(250.0));
    brace.id = "brace".into();
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
    let glyph = |name: &str, unicode: u32, layers: Vec<Layer>| {
        let mut g = Glyph::new(name);
        g.unicodes = vec![unicode];
        g.layers = layers;
        Arc::new(g)
    };
    let part = |x: f64| Shape::Component(Component::new("a", x, 0.0));
    f.glyphs = GlyphTable::from_glyphs(vec![
        glyph("a", 0x61, vec![layer("thin", 300.0, rect(100.0)), layer("black", 503.0, rect(301.0))]),
        glyph("o", 0x6F, vec![layer("thin", 300.0, bowl(200.0)), layer("black", 700.0, bowl(600.0))]),
        glyph("b", 0x62, vec![layer("thin", 300.0, rect(100.0)), layer("black", 500.0, rect(300.0)), brace]),
        glyph("d", 0x64, vec![layer("thin", 300.0, part(0.0)), layer("black", 500.0, part(50.0))]),
    ]);
    f
}

/// The source elements of the family's three masters, and its instances.
const SOURCES: &str = r#"<sources>
    <source filename="Thin.ufo" name="thin"><location><dimension name="Weight" xvalue="100"/></location></source>
    <source filename="Thin.ufo" name="thin {500}" layer="{500}"><location><dimension name="Weight" xvalue="500"/></location></source>
    <source filename="Black.ufo" name="black"><location><dimension name="Weight" xvalue="900"/></location></source>
  </sources>
  <instances>
    <instance name="Merge Test Medium" familyname="Merge Test" stylename="Medium"><location><dimension name="Weight" xvalue="500"/></location></instance>
  </instances>"#;

const WEIGHT: &str = r#"<axes><axis tag="wght" name="Weight" minimum="100" default="100" maximum="900"/></axes>"#;

fn designspace(dir: &Path, parts: &[&str]) -> PathBuf {
    let path = dir.join("Merge.designspace");
    std::fs::write(
        &path,
        format!("<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">\n  {}\n</designspace>\n", parts.join("\n  ")),
    )
    .unwrap();
    path
}

/// The family's masters compiled into `dir/masters`, named as fontmake names them.
fn write_masters(dir: &Path) {
    std::fs::create_dir_all(dir.join("masters")).unwrap();
    for made in compile_masters(&family(), Flavour::TrueType, &Options::default()).unwrap() {
        let stem = match (made.source.master.as_str(), &made.source.intermediate) {
            ("thin", None) => "Thin",
            ("black", None) => "Black",
            ("thin", Some(at)) if at == "{500}" => "Thin-{500}",
            other => panic!("{other:?}"),
        };
        std::fs::write(dir.join(format!("masters/{stem}.ttf")), made.compiled.bytes).unwrap();
    }
}

const FINDER: &str = "masters/{stem}.ttf";

#[derive(Default)]
struct Points(Vec<(char, f32, f32)>);

impl OutlinePen for Points {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(('M', x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(('L', x, y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.extend([('C', cx, cy), ('Q', x, y)]);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.extend([('A', ax, ay), ('B', bx, by), ('E', x, y)]);
    }
    fn close(&mut self) {}
}

/// The outline and advance of the glyph for `c` at `wght`.
fn drawn(bytes: &[u8], c: char, wght: f32) -> (Vec<(char, f32, f32)>, f32) {
    let font = FontRef::new(bytes).unwrap();
    let gid = font.charmap().map(c).unwrap();
    let location = font.axes().location([("wght", wght)]);
    let mut pen = Points::default();
    font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut pen).unwrap();
    (pen.0, font.glyph_metrics(Size::unscaled(), &location).advance_width(gid).unwrap())
}

#[test]
fn merged_masters_draw_like_the_variable_font_built_from_the_source() {
    let dir = temp("same");
    write_masters(&dir);
    let input = designspace(&dir, &[WEIGHT, SOURCES]);
    let made = run(json!({ "input": input, "masterFinder": FINDER, "timestamp": 0 }));
    let font = &made["fonts"][0];
    assert_eq!(font["files"][0]["path"], json!(dir.join("Merge-VF.ttf").display().to_string()), "{made}");
    assert_eq!(font["masters"], json!(["thin", "thin {500}", "black"]));
    assert_eq!((&font["warnings"], &made["warnings"]), (&json!([]), &json!([])));
    let merged = std::fs::read(dir.join("Merge-VF.ttf")).unwrap();
    let own = compile_variable(&family(), None, &Options::default(), &VariableOptions::default()).unwrap().compiled.bytes;
    // The masters, and between them.
    for wght in [100.0, 300.0, 500.0, 640.0, 900.0] {
        for c in ['a', 'o', 'b', 'd'] {
            let ((a, advance), (b, own_advance)) = (drawn(&merged, c, wght), drawn(&own, c, wght));
            assert_eq!(a.len(), b.len(), "`{c}` at {wght}");
            // Halves are rounded another way in the two tables' deltas, one unit at most.
            let near = |x: f32, y: f32| (x - y).abs() <= 1.0;
            assert!(a.iter().zip(&b).all(|(p, q)| p.0 == q.0 && near(p.1, q.1) && near(p.2, q.2)), "`{c}` at {wght}: {a:?} and {b:?}");
            assert!(near(advance, own_advance), "`{c}` at {wght}: {advance} and {own_advance}");
        }
    }
    assert_eq!(drawn(&merged, 'b', 500.0).1, 451.0, "the layer's own master");
    let read = FontRef::new(&merged).unwrap();
    let axis = read.fvar().unwrap().axes().unwrap()[0];
    assert_eq!((axis.min_value().to_f64(), axis.default_value().to_f64(), axis.max_value().to_f64()), (100.0, 100.0, 900.0));
    let instances: Vec<String> =
        read.named_instances().iter().map(|i| read.localized_strings(i.subfamily_name_id()).english_or_first().unwrap().chars().collect()).collect();
    assert_eq!(instances, ["Medium"]);
    assert!(read.stat().is_ok());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The conditions `(axis, minimum, maximum)` of the first feature variation record.
fn conditions(bytes: &[u8]) -> Vec<(u16, f32, f32)> {
    let font = FontRef::new(bytes).unwrap();
    let gsub = font.gsub().unwrap();
    let variations = gsub.feature_variations().unwrap().unwrap();
    let record = &variations.feature_variation_records()[0];
    let set = record.condition_set(variations.offset_data()).unwrap().unwrap();
    set.conditions()
        .iter()
        .map(|c| match c.unwrap() {
            skrifa::raw::tables::layout::Condition::Format1AxisRange(c) => {
                (c.axis_index(), c.filter_range_min_value().to_f32(), c.filter_range_max_value().to_f32())
            }
            _ => panic!("an axis range"),
        })
        .collect()
}

#[test]
fn rules_switch_glyphs_and_a_listed_variable_font_names_its_file() {
    let dir = temp("rules");
    write_masters(&dir);
    let rules = r#"<rules processing="last"><rule name="wide a"><conditionset><condition name="Weight" minimum="700"/></conditionset><sub name="a" with="b"/></rule></rules>"#;
    let fonts = r#"<variable-fonts><variable-font name="MergeWeight"><axis-subsets><axis-subset name="Weight"/></axis-subsets></variable-font></variable-fonts>"#;
    let input = designspace(&dir, &[WEIGHT, rules, SOURCES, fonts]);
    let out = dir.join("out");
    let made = run(json!({ "input": input, "masterFinder": FINDER, "containers": ["plain", "woff2"], "outputDir": out }));
    let names: Vec<&str> = made["fonts"][0]["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["MergeWeight.ttf", "MergeWeight.woff2"]);
    let bytes = std::fs::read(out.join("MergeWeight.ttf")).unwrap();
    assert_eq!(conditions(&bytes), [(0, 0.75, 1.0)]);
    let font = FontRef::new(&bytes).unwrap();
    let gsub = font.gsub().unwrap();
    let tags: Vec<String> = gsub.feature_list().unwrap().feature_records().iter().map(|r| r.feature_tag().to_string()).collect();
    assert_eq!(tags, ["rclt"], "processing=\"last\"");

    // A stated file name: its folder and ending are not the font's name.
    for (filename, file) in [("Stated.TTF", "Stated.ttf"), ("vf/Stated.{ext}", "Stated.ttf"), ("Stated1.5", "Stated1.5.ttf")] {
        let named = fonts.replace("name=\"MergeWeight\"", &format!("name=\"MergeWeight\" filename=\"{filename}\""));
        let input = designspace(&dir, &[WEIGHT, rules, SOURCES, &named]);
        let made = run(json!({ "input": input, "masterFinder": FINDER, "outputDir": dir.join("named") }));
        assert_eq!(made["fonts"][0]["files"][0]["name"], file, "{filename}");
    }

    let missing = rules.replace("with=\"b\"", "with=\"b.heavy\"");
    let input = designspace(&dir, &[WEIGHT, &missing, SOURCES]);
    let e = refused(json!({ "input": input, "masterFinder": FINDER }));
    assert!(e.contains("`b.heavy`"), "{e}");
    let e = refused(json!({ "input": input, "masterFinder": FINDER, "variableFonts": "Other" }));
    assert!(e.contains("`variableFonts`"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_rule_on_an_axis_whose_design_values_fall_covers_the_right_end() {
    let dir = temp("falling");
    write_masters(&dir);
    // The user's −12 is the design space's 12.
    let axes = r#"<axes><axis tag="slnt" name="Slant" minimum="-12" default="0" maximum="0"><map input="-12" output="12"/><map input="0" output="0"/></axis></axes>"#;
    let rules = r#"<rules><rule name="slanted"><conditionset><condition name="Slant" minimum="6" maximum="12"/></conditionset><sub name="a" with="b"/></rule></rules>"#;
    let sources = r#"<sources>
    <source filename="masters/Thin.ttf" name="upright"><location><dimension name="Slant" xvalue="0"/></location></source>
    <source filename="masters/Black.ttf" name="slanted"><location><dimension name="Slant" xvalue="12"/></location></source>
  </sources>"#;
    // The sources name the compiled fonts themselves, so the pattern is not needed.
    let input = designspace(&dir, &[axes, rules, sources]);
    let out = dir.join("Slanted.ttf");
    run(json!({ "input": input, "output": out }));
    let bytes = std::fs::read(&out).unwrap();
    assert_eq!(conditions(&bytes), [(0, -1.0, -0.5)]);
    let font = FontRef::new(&bytes).unwrap();
    assert_eq!(font.post().unwrap().italic_angle().to_f64(), 0.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The source states 200 as the default, which the map leads to the source at 100: that source is the default, and the axis
/// begins there.
#[test]
fn a_stated_default_on_a_flat_piece_of_the_map_finds_its_source() {
    let dir = temp("flat");
    write_masters(&dir);
    let axes = r#"<axes><axis tag="wght" name="Weight" minimum="100" default="200" maximum="900"><map input="100" output="100"/><map input="200" output="100"/><map input="900" output="900"/></axis></axes>"#;
    let input = designspace(&dir, &[axes, SOURCES]);
    let out = dir.join("Flat.ttf");
    run(json!({ "input": input, "masterFinder": FINDER, "output": out }));
    let bytes = std::fs::read(&out).unwrap();
    let fvar = FontRef::new(&bytes).unwrap().fvar().unwrap();
    let axis = &fvar.axes().unwrap()[0];
    assert_eq!([axis.min_value(), axis.default_value(), axis.max_value()].map(|v| v.to_f64()), [100.0, 100.0, 900.0]);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_run_that_fails_writes_nothing() {
    let dir = temp("fails");
    write_masters(&dir);
    let out = dir.join("new/out");
    let input = designspace(&dir, &[WEIGHT, SOURCES]);
    let case = |input: &Path, more: Value| {
        let mut p = json!({ "input": input, "masterFinder": FINDER, "outputDir": out });
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        refused(p)
    };
    let e = case(&input, json!({ "masterFinder": "elsewhere/{stem}.ttf" }));
    assert!(e.contains("elsewhere") && e.contains("Thin.ttf"), "{e}");
    let e = case(&input, json!({ "excludeTables": ["glyf"] }));
    assert!(e.contains("'glyf'"), "{e}");
    let e = case(&input, json!({ "inPlace": true, "outputDir": null }));
    assert!(e.contains("never replaces its designspace"), "{e}");
    let e = case(&input, json!({ "outputDir": null, "output": dir.join("one.ttf"), "containers": ["plain", "woff"] }));
    assert!(e.contains("names one file"), "{e}");
    let e = case(&input, json!({ "outputDir": null, "output": dir.join("one.otf") }));
    assert!(e.contains(".otf"), "{e}");
    let e = case(&dir.join("masters/Thin.ttf"), json!({}));
    assert!(e.contains("designspace"), "{e}");

    // Neither the designspace nor a master is written over.
    for kept in [input.clone(), dir.join("masters/Thin.ttf")] {
        let before = std::fs::read(&kept).unwrap();
        let e = case(&input, json!({ "outputDir": null, "output": kept }));
        assert!(e.contains("built from"), "{e}");
        assert_eq!(std::fs::read(&kept).unwrap(), before, "{}", kept.display());
    }

    // The axis says 400 is its default, and no source is there.
    let other = designspace(&dir, &[&WEIGHT.replace("default=\"100\"", "default=\"400\""), SOURCES]);
    let e = case(&other, json!({}));
    assert!(e.contains("no source is at the default location"), "{e}");

    // Black's `a` becomes a glyph of other points.
    let input = designspace(&dir, &[WEIGHT, SOURCES]);
    std::fs::copy(dir.join("masters/Black.ttf"), dir.join("masters/kept.ttf")).unwrap();
    let mut font = family();
    font.glyph_mut("a").unwrap().layers[0].shapes = vec![bowl(100.0)];
    font.glyph_mut("a").unwrap().layers[1].shapes = vec![bowl(300.0)];
    let black = compile_masters(&font, Flavour::TrueType, &Options::default()).unwrap().into_iter().find(|m| m.source.master == "black").unwrap();
    std::fs::write(dir.join("masters/Black.ttf"), black.compiled.bytes).unwrap();
    let e = case(&input, json!({}));
    assert!(e.contains("`a` in master `black`"), "{e}");
    assert!(!dir.join("new").exists(), "no folder is left behind");
    std::fs::rename(dir.join("masters/kept.ttf"), dir.join("masters/Black.ttf")).unwrap();

    // An existing file stays when noClobber is set.
    std::fs::write(dir.join("Merge-VF.ttf"), b"earlier").unwrap();
    let e = refused(json!({ "input": input, "masterFinder": FINDER, "noClobber": true }));
    assert!(e.contains("noClobber"), "{e}");
    assert_eq!(std::fs::read(dir.join("Merge-VF.ttf")).unwrap(), b"earlier");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cff_masters_make_a_cff2_font_that_draws_each_master() {
    let dir = temp("cff");
    std::fs::create_dir_all(dir.join("masters")).unwrap();
    let mut masters = Vec::new();
    for made in compile_masters(&family(), Flavour::Cff, &Options::default()).unwrap() {
        let (stem, wght) = match (made.source.master.as_str(), &made.source.intermediate) {
            ("thin", None) => ("Thin", Some(100.0)),
            ("black", None) => ("Black", Some(900.0)),
            _ => ("Thin-{500}", None),
        };
        std::fs::write(dir.join(format!("masters/{stem}.otf")), &made.compiled.bytes).unwrap();
        masters.extend(wght.map(|wght| (wght, made.compiled.bytes)));
    }
    let input = designspace(&dir, &[WEIGHT, SOURCES]);
    let finder = "masters/{stem}.otf";
    let e = refused(json!({ "input": input, "masterFinder": finder, "format": "variable" }));
    assert!(e.contains("CFF masters"), "{e}");
    let e = refused(json!({ "input": input, "masterFinder": finder, "dropImpliedOncurves": true }));
    assert!(e.contains("TrueType"), "{e}");
    assert!(!dir.join("Merge-VF.otf").exists());

    let made = run(json!({ "input": input, "masterFinder": finder, "format": "variable-cff2", "timestamp": 0 }));
    assert_eq!(made["fonts"][0]["outlines"], json!("cff2"), "{made}");
    let merged = std::fs::read(dir.join("Merge-VF.otf")).unwrap();
    let read = FontRef::new(&merged).unwrap();
    assert!(read.cff2().is_ok() && read.gvar().is_err() && read.hvar().is_ok());
    for (wght, master) in &masters {
        for c in ['a', 'o', 'b', 'd'] {
            let ((a, advance), (b, own_advance)) = (drawn(&merged, c, *wght), drawn(master, c, *wght));
            assert_eq!(a.len(), b.len(), "`{c}` at {wght}");
            let near = |x: f32, y: f32| (x - y).abs() <= 1.0;
            assert!(a.iter().zip(&b).all(|(p, q)| p.0 == q.0 && near(p.1, q.1) && near(p.2, q.2)), "`{c}` at {wght}: {a:?} and {b:?}");
            assert!(near(advance, own_advance), "`{c}` at {wght}: {advance} and {own_advance}");
        }
    }
    // The layer's master is a sparse font without `cmap` and `hhea`; what it holds is the layer's `b`.
    let (b, advance) = drawn(&merged, 'b', 500.0);
    let corners: std::collections::BTreeSet<(i32, i32)> = b.iter().map(|p| (p.1 as i32, p.2 as i32)).collect();
    assert_eq!((corners.into_iter().collect::<Vec<_>>(), advance), (vec![(0, 0), (0, 700), (250, 0), (250, 700)], 451.0), "{b:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}
