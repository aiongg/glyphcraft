//! `font.transform` on a source: every layer of every master moves as the compiled font's glyphs
//! do, built in code.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_model::{Anchor, Axis, Component, Font, Layer, Master, Path as Contour, Shape, Transform};
use serde_json::json;

use crate::Session;

/// Masters `m01` and `m02`; `A` a rectangle of its own size in each and on an intermediate
/// layer, `B` the component `A` at (30, 40); `A`–`B` kerned −40 and −60.
fn two_masters() -> Font {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        Arc::make_mut(&mut font.axes).push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
        let masters = Arc::make_mut(&mut font.masters);
        if let Some(regular) = masters.get_mut(0) {
            regular.location = vec![400.0];
            let bold = Master {
                id: "m02".into(),
                name: "Bold".into(),
                location: vec![700.0],
                metric_values: regular.metric_values.clone(),
                ..Default::default()
            };
            masters.push(bold);
        }
        for i in 0..font.glyphs.len() {
            let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
            let width = g.layers.first().map_or(500.0, |l| l.width);
            g.layers.push(Layer::new("m02", width + 40.0));
            let name = g.name.clone();
            let mut brace = Layer::new("m02", width + 20.0);
            brace.id = "brace".into();
            brace.info.name = Some("{550}".into());
            brace.info.attrs.coordinates = vec![Some(550.0)];
            if name == "A" {
                g.layers.push(brace.clone());
            }
            for l in &mut g.layers {
                let right = if l.id == "m01" { 200.0 } else { 300.0 };
                if name == "A" {
                    l.shapes.push(Shape::Path(Contour::rect(0.0, 0.0, right, 700.0)));
                    l.anchors.push(Anchor::new("top", 100.0, 700.0));
                }
                if name == "B" {
                    l.shapes.push(Shape::Component(Component::new("A", 30.0, 40.0)));
                }
            }
        }
        let k = Arc::make_mut(&mut font.kerning);
        k.ltr.set("m01", "A", "B", -40.0);
        k.ltr.set("m02", "A", "B", -60.0);
        Ok(())
    })
    .unwrap();
    s.font().unwrap().clone()
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-transform-source-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn saved(dir: &Path, font: &Font) -> PathBuf {
    let path = dir.join("in.glyphcraft");
    crate::io::save(font, &path, crate::io::SaveFormat::Native).unwrap();
    path
}

fn run(input: &Path, output: &Path, mut params: serde_json::Value) -> crate::Result<serde_json::Value> {
    params["font"] = json!(input);
    params["output"] = json!(output);
    Session::new().execute("font.transform", &params)
}

fn layer<'f>(font: &'f Font, glyph: &str, id: &str) -> &'f Layer {
    font.glyph(glyph).unwrap().layers.iter().find(|l| l.id == id).unwrap()
}

fn nodes(layer: &Layer) -> Vec<(f64, f64)> {
    layer.shapes.iter().flat_map(|s| if let Shape::Path(p) = s { p.nodes.iter().map(|n| (n.x, n.y)).collect() } else { Vec::new() }).collect()
}

fn component(layer: &Layer) -> [f64; 6] {
    let Some(Shape::Component(c)) = layer.shapes.first() else { panic!("a component") };
    c.affine().as_coeffs()
}

/// The path commands of glyph `name` in a compiled font, at the default location.
fn drawn(bytes: &[u8], name: &str) -> Vec<String> {
    #[derive(Default)]
    struct Pen(Vec<String>);
    impl skrifa::outline::OutlinePen for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.push(format!("M{x},{y}"));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0.push(format!("L{x},{y}"));
        }
        fn quad_to(&mut self, x0: f32, y0: f32, x: f32, y: f32) {
            self.0.push(format!("Q{x0},{y0},{x},{y}"));
        }
        fn curve_to(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, x: f32, y: f32) {
            self.0.push(format!("C{x0},{y0},{x1},{y1},{x},{y}"));
        }
        fn close(&mut self) {
            self.0.push("Z".into());
        }
    }
    let font = skrifa::FontRef::new(bytes).unwrap();
    let names = skrifa::GlyphNames::new(&font);
    let gid = names.iter().find(|(_, n)| n.as_str() == name).unwrap().0;
    let glyph = skrifa::MetadataProvider::outline_glyphs(&font).get(gid).unwrap();
    let mut pen = Pen::default();
    let settings = skrifa::outline::DrawSettings::unhinted(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default());
    glyph.draw(settings, &mut pen).unwrap();
    pen.0
}

fn compiled(font: &Font) -> Vec<u8> {
    let options = glyphcraft_compile::Options { remove_overlap: false, ..glyphcraft_compile::Options::default() };
    glyphcraft_compile::compile_ttf(font, &options).unwrap().bytes
}

#[test]
fn a_slanted_source_equals_the_slanted_compiled_font() {
    let dir = scratch("slant");
    let font = two_masters();
    let input = saved(&dir, &font);
    let out = dir.join("out.glyphcraft");
    run(&input, &out, json!({"slant": 10})).unwrap();
    let (after, _) = crate::io::open(&out, None).unwrap();

    let ttf = dir.join("in.ttf");
    std::fs::write(&ttf, compiled(&font)).unwrap();
    let slanted = dir.join("slanted.ttf");
    run(&ttf, &slanted, json!({"slant": 10})).unwrap();
    let (ours, theirs) = (compiled(&after), std::fs::read(&slanted).unwrap());
    for glyph in ["A", "B"] {
        assert_eq!(drawn(&ours, glyph), drawn(&theirs, glyph), "{glyph}");
    }

    // 700 · tan 10° = 123.4, on every master and the intermediate layer.
    for (id, right) in [("m02", 300.0), ("brace", 300.0)] {
        assert_eq!(nodes(layer(&after, "A", id)), [(0.0, 0.0), (right, 0.0), (right + 123.0, 700.0), (123.0, 700.0)], "{id}");
    }
    assert_eq!(layer(&after, "A", "m02").anchors[0].x, 223.0);
    // 30 + 40 · tan 10°: the component moves, and stays unslanted over its slanted base.
    assert_eq!(component(layer(&after, "B", "m02")), [1.0, 0.0, 0.0, 1.0, 37.0, 40.0]);
    assert_eq!(layer(&after, "A", "m01").width, layer(&font, "A", "m01").width);
    assert_eq!(after.kerning.ltr.get("m02", "A", "B"), Some(-60.0), "a slant keeps the kerning");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_scaled_source_scales_kerning_and_transforms_a_composite_once() {
    let dir = scratch("scale");
    let font = two_masters();
    let input = saved(&dir, &font);
    let out = dir.join("out.glyphcraft");
    let r = run(&input, &out, json!({"scale": 2, "translate": [10, 0]})).unwrap();
    assert_eq!(r["matrix"], json!([2.0, 0.0, 0.0, 2.0, 10.0, 0.0]));
    let (after, _) = crate::io::open(&out, None).unwrap();
    assert_eq!(nodes(layer(&after, "A", "m01"))[2], (410.0, 1400.0));
    // The base moved by the same matrix: the component keeps its scale and its offset doubles.
    assert_eq!(component(layer(&after, "B", "m01")), [1.0, 0.0, 0.0, 1.0, 60.0, 80.0]);
    assert_eq!(layer(&after, "A", "m02").width, 2.0 * layer(&font, "A", "m02").width + 10.0);
    assert_eq!(after.kerning.ltr.get("m01", "A", "B"), Some(-80.0));
    assert_eq!(after.kerning.ltr.get("m02", "A", "B"), Some(-120.0));

    // Only the base: the composite shows it transformed once, and kerning stays.
    let some = dir.join("some.glyphcraft");
    run(&input, &some, json!({"scale": 2, "glyphs": ["A"]})).unwrap();
    let (after, _) = crate::io::open(&some, None).unwrap();
    assert_eq!(component(layer(&after, "B", "m01")), [0.5, 0.0, 0.0, 0.5, 30.0, 40.0]);
    assert_eq!(layer(&after, "B", "m01").width, layer(&font, "B", "m01").width);
    assert_eq!(after.kerning.ltr.get("m01", "A", "B"), Some(-40.0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn locked_glyphs_and_bad_options_write_nothing() {
    let dir = scratch("refused");
    let mut font = two_masters();
    font.glyph_mut("A").unwrap().info.locked = true;
    let input = saved(&dir, &font);
    let out = dir.join("out.glyphcraft");
    for params in [
        json!({"rotate": 90, "glyphs": ["A"]}),
        json!({"rotate": 90, "glyphs": ["nope"]}),
        json!({"rotate": 90, "fd": [0]}),
        json!({"scale": 1.0e5}),
        json!({"unitsPerEm": 2000, "glyphs": ["B"]}),
    ] {
        assert!(run(&input, &out, params.clone()).is_err(), "{params}");
        assert!(!out.exists(), "{params}");
    }
    let r = run(&input, &out, json!({"translate": [5, 0]})).unwrap();
    assert!(r["warnings"].to_string().contains("locked"), "{r}");
    let (after, _) = crate::io::open(&out, None).unwrap();
    assert_eq!(nodes(layer(&after, "A", "m01"))[0], (0.0, 0.0));
    // The composite moves; its locked base does not, so the offset takes the whole shift.
    assert_eq!(component(layer(&after, "B", "m01")), [1.0, 0.0, 0.0, 1.0, 35.0, 40.0]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_glyph_table_keeps_and_renames_the_listed_glyphs() {
    let dir = scratch("table");
    let input = saved(&dir, &two_masters());
    let out = dir.join("out.glyphcraft");
    let table = json!([
        {"source": ".notdef", "output": ".notdef", "x": 0, "y": 0},
        {"source": "B", "output": "B.vert", "advance": 1000, "x": 0, "y": 880}
    ]);
    run(&input, &out, json!({"glyphTable": table})).unwrap();
    let (after, _) = crate::io::open(&out, None).unwrap();
    let names: Vec<&str> = after.glyphs.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    let renamed = layer(&after, "B.vert", "m01");
    assert_eq!(renamed.width, 1000.0);
    // Its base is gone, so it is outlines, where the composite was: A at (30, 40) moved by 880.
    assert_eq!(nodes(renamed)[0], (30.0, 920.0));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every file under `dir` with its bytes.
fn contents(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(contents(&path));
        } else {
            out.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    out
}

#[test]
fn a_designspace_keeps_its_ufos_and_a_missing_output_folder_is_made() {
    let dir = scratch("designspace");
    let input = dir.join("In.designspace");
    crate::io::save(&two_masters(), &input, crate::io::SaveFormat::Designspace).unwrap();
    let before = contents(&dir);

    // Beside the input, however the folder is spelled, the copy's UFOs would be the input's.
    let mut s = Session::new();
    assert!(s.execute("font.transform", &json!({"font": input, "translate": [5, 0]})).is_err());
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    assert!(run(&input, &dir.join("sub").join("..").join("Out.designspace"), json!({"translate": [5, 0]})).is_err());
    assert_eq!(contents(&dir), before);

    let new = dir.join("new").join("folder");
    s.execute("font.transform", &json!({"font": input, "translate": [5, 0], "outputDir": new})).unwrap();
    let (after, _) = crate::io::open(&new.join("In.transformed.designspace"), None).unwrap();
    let base = after.masters[0].id.clone();
    let left = nodes(layer(&after, "A", &base)).iter().map(|n| n.0).fold(f64::MAX, f64::min);
    assert_eq!(left, 5.0);
    let _ = std::fs::remove_dir_all(&dir);
}
