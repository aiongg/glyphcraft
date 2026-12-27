//! `font.transform` on a source: every layer of every master moves as the compiled font's glyphs
//! do, built in code.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_model::corner::CornerHint;
use glyphcraft_model::{
    Anchor, Axis, Background, Component, Font, Guide, Layer, Master, Node, NodeKind, Path as Contour, PerAxis, Shape, guide_data,
};
use serde_json::json;

use glyphcraft_engine::Session;

/// Masters `m01` and `m02`; `A` a rectangle of its own size in each and on an intermediate
/// layer, `B` the component `A` at (30, 40); `A`–`B` kerned −40 and −60.
fn two_masters() -> Font {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
        let masters = Arc::make_mut(&mut font.masters);
        if let Some(regular) = masters.get_mut(0) {
            regular.location = PerAxis::as_read(vec![400.0]);
            let bold = Master {
                id: "m02".into(),
                name: "Bold".into(),
                location: PerAxis::as_read(vec![700.0]),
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
            brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0)]);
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
fn locked_glyphs_are_skipped_and_bad_options_write_nothing() {
    let dir = scratch("refused");
    let mut font = two_masters();
    font.glyph_mut("A").unwrap().info.locked = true;
    let input = saved(&dir, &font);
    let out = dir.join("out.glyphcraft");
    for params in [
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
    assert_eq!(r["skipped"], json!([{"glyph": "A", "reason": "the glyph is locked"}]), "{r}");
    let named = dir.join("named.glyphcraft");
    let r = run(&input, &named, json!({"rotate": 90, "glyphs": ["A"]})).unwrap();
    assert_eq!(r["skipped"], json!([{"glyph": "A", "reason": "the glyph is locked"}]), "{r}");
    let (after, _) = crate::io::open(&named, None).unwrap();
    assert_eq!(nodes(layer(&after, "A", "m01")), nodes(layer(&font, "A", "m01")), "a locked glyph that is named stays");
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

/// What a table's renames do not reach is in the warnings.
#[test]
fn a_glyph_table_names_what_keeps_an_old_name() {
    use glyphcraft_model::Param;
    use glyphcraft_model::plist::{Str, Value};
    let dir = scratch("table-still-used");
    let mut font = two_masters();
    Arc::make_mut(&mut font.info).params.0.push(Param::new("Remove Glyphs", Value::String(Str::new("A"))));
    let input = saved(&dir, &font);
    let warnings = |output: &str| {
        let table = json!([
            {"source": ".notdef", "output": ".notdef", "x": 0, "y": 0},
            {"source": "A", "output": output, "x": 0, "y": 0}
        ]);
        run(&input, &dir.join("out.glyphcraft"), json!({"glyphTable": table})).unwrap()["warnings"].clone()
    };
    assert!(!warnings("A").to_string().contains("old glyph names"));
    let told = warnings("Alpha");
    let line = json!("old glyph names still in use; change them by hand: A (parameter `Remove Glyphs`)");
    assert!(told.as_array().unwrap().contains(&line), "{told}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Shifting `A` rewrites the offset of `B`, which the table does not list.
#[test]
fn a_glyph_table_counts_only_changed_glyphs_that_it_writes() {
    let dir = scratch("table-count");
    let input = saved(&dir, &two_masters());
    let table = json!([
        {"source": ".notdef", "output": ".notdef", "x": 0, "y": 0},
        {"source": "A", "output": "A", "x": 5, "y": 0}
    ]);
    let r = run(&input, &dir.join("out.glyphcraft"), json!({"glyphTable": table})).unwrap();
    assert_eq!(r["glyphsChanged"], 1, "{r}");
    // `B` alone does not move, and is written as outlines because `A` goes.
    let table = json!([
        {"source": ".notdef", "output": ".notdef", "x": 0, "y": 0},
        {"source": "B", "output": "B", "x": 0, "y": 0}
    ]);
    let r = run(&input, &dir.join("decomposed.glyphcraft"), json!({"glyphTable": table})).unwrap();
    assert_eq!(r["glyphsChanged"], 1, "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The table shifts nothing: the listed glyphs change because of the ones that go, each through another use of them.
#[test]
fn a_glyph_table_counts_every_glyph_that_loses_what_it_uses() {
    let dir = scratch("table-uses");
    let mut font = two_masters();
    for name in ["_corner.one", "cornered", "keyed", "backed", "alone"] {
        font.add_glyph(name, Vec::new(), 200.0).unwrap();
    }
    let corner = [(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
    font.glyph_mut("_corner.one").unwrap().layers[0].shapes = vec![Shape::Path(Contour::new(false, corner.to_vec()))];
    for name in ["cornered", "alone"] {
        font.glyph_mut(name).unwrap().layers[0].shapes = vec![Shape::Path(Contour::rect(0.0, 0.0, 200.0, 700.0))];
    }
    font.glyph_mut("cornered").unwrap().layers[0].info.hints = vec![CornerHint::new("_corner.one", 0, 0).to_hint()];
    font.glyph_mut("keyed").unwrap().info.metrics_keys.left = Some("=A".into());
    let background = Background { shapes: vec![Shape::Component(Component::new("A", 30.0, 40.0))], ..Background::default() };
    font.glyph_mut("backed").unwrap().layers[0].info.background = Some(background);
    let input = saved(&dir, &font);
    let same = |name: &str| json!({"source": name, "output": name, "x": 0, "y": 0});
    let mut table = vec![same(".notdef")];
    for (name, changed) in [("alone", 0), ("cornered", 1), ("keyed", 2), ("backed", 3)] {
        table.push(same(name));
        let r = run(&input, &dir.join(format!("{name}.glyphcraft")), json!({"glyphTable": table})).unwrap();
        assert_eq!(r["glyphsChanged"], changed, "{name}: {r}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Dropping `A` turns `B` into outlines; `C`, which uses `B`, stays where the UFO puts it.
#[test]
fn a_glyph_table_keeps_the_component_offsets_a_ufo_states() {
    let dir = scratch("table-ufo");
    let mut font = Session::with_document().font().unwrap().clone();
    font.glyph_mut("A").unwrap().layers[0].shapes = vec![Shape::Path(Contour::rect(0.0, 0.0, 200.0, 700.0))];
    font.glyph_mut("B").unwrap().layers[0].shapes = vec![Shape::Component(Component::new("A", 30.0, 40.0))];
    font.glyph_mut("C").unwrap().layers[0].shapes = vec![Shape::Component(Component::new("B", 10.0, 20.0))];
    let (input, out) = (dir.join("in.ufo"), dir.join("out.ufo"));
    for path in [&input, &out] {
        let _ = std::fs::remove_dir_all(path);
    }
    crate::io::save(&font, &input, crate::io::SaveFormat::Ufo).unwrap();
    let table = json!([
        {"source": ".notdef", "output": ".notdef", "x": 0, "y": 0},
        {"source": "B", "output": "B", "x": 0, "y": 0},
        {"source": "C", "output": "C", "x": 0, "y": 0}
    ]);
    run(&input, &out, json!({"glyphTable": table})).unwrap();
    let (after, _) = crate::io::open(&out, None).unwrap();
    let shapes = |glyph: &str| after.glyph(glyph).unwrap().layers[0].shapes.clone();
    assert!(matches!(shapes("B").as_slice(), [Shape::Path(_)]), "{:?}", shapes("B"));
    let c = component(&after.glyph("C").unwrap().layers[0]);
    assert_eq!((c[4], c[5]), (10.0, 20.0));
    assert_ne!(after.info.settings.disables_automatic_alignment, Some(true));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_source_moves_guides_by_what_they_count_from() {
    let dir = scratch("guides");
    let mut font = two_masters();
    let guide = |orientation: Option<&str>, x: f64| Guide { x, y: 20.0, angle: 45.0, orientation: orientation.map(Into::into), ..Default::default() };
    font.glyph_mut("A").unwrap().layers[0].info.guides = vec![guide(None, 10.0), guide(Some("center"), 100.0), guide(Some("right"), -50.0)];
    // Of the masters' guides, one referenced to both counts from the middle, which moves by half the shift.
    std::sync::Arc::make_mut(&mut font.masters)[0].guides = vec![guide(None, 10.0), guide(Some("center"), -30.0), guide(Some("right"), -50.0)];
    let input = saved(&dir, &font);
    let out = dir.join("out.glyphcraft");
    run(&input, &out, json!({"scale": [2, 1], "translate": [10, 30]})).unwrap();
    let (after, _) = crate::io::open(&out, None).unwrap();
    let guides = &layer(&after, "A", "m01").info.guides;
    // The right-referenced guide keeps counting from the advance, which became 2 · width + 10.
    assert_eq!(guides.iter().map(|g| (g.x, g.y)).collect::<Vec<_>>(), [(30.0, 50.0), (210.0, 50.0), (-100.0, 50.0)]);
    let master = &after.master("m01").unwrap().guides;
    assert_eq!(master.iter().map(|g| (g.x, g.y)).collect::<Vec<_>>(), [(30.0, 50.0), (-55.0, 50.0), (-100.0, 50.0)]);
    let turned = 0.5f64.atan().to_degrees();
    assert!(guides.iter().all(|g| (g.angle - turned).abs() < 1e-6), "stretched sideways, a 45° line is flatter: {guides:?}");
    // With the widths kept, neither the right edge nor the middle moves: every guide takes the whole shift.
    let out = dir.join("kept.glyphcraft");
    run(&input, &out, json!({"translate": [10, 30], "widths": "keep"})).unwrap();
    let (after, _) = crate::io::open(&out, None).unwrap();
    let master = &after.master("m01").unwrap().guides;
    assert_eq!(master.iter().map(|g| (g.x, g.y)).collect::<Vec<_>>(), [(20.0, 50.0), (-20.0, 50.0), (-40.0, 50.0)]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_masters_guide_with_no_one_right_place_is_reported() {
    let dir = scratch("guides-kept");
    let mut font = two_masters();
    let guide = |orientation: Option<&str>, x: f64| Guide { x, y: 20.0, orientation: orientation.map(Into::into), ..Default::default() };
    Arc::make_mut(&mut font.masters)[0].guides = vec![guide(None, 10.0), guide(Some("center"), -30.0), guide(Some("right"), -50.0)];
    let out = dir.join("out.glyphcraft");
    let go = |font: &Font, params: serde_json::Value| {
        let report = run(&saved(&dir, font), &out, params).unwrap();
        let told = report["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().starts_with("2 of the masters' guides"));
        let (after, _) = crate::io::open(&out, None).unwrap();
        (told, after.master("m01").unwrap().guides.iter().map(|g| g.x).collect::<Vec<_>>())
    };
    // Twice as wide in the old widths, each glyph's right edge and middle lie somewhere else.
    let twice = json!({"scale": [2, 1], "translate": [10, 0], "widths": "keep"});
    assert_eq!(go(&font, twice.clone()), (true, vec![30.0, -50.0, -90.0]));
    // Following widths and a plain shift have one place for all glyphs.
    assert!(!go(&font, json!({"scale": [2, 1]})).0);
    assert!(!go(&font, json!({"translate": [10, 0], "widths": "keep"})).0);
    // So has a master whose glyphs are all 600 wide: the middle, 300 - 30, goes to 550, and the
    // guide 50 left of the right edge to 1110.
    for i in 0..font.glyphs.len() {
        for l in &mut font.glyphs.get_mut_at(i).unwrap().layers {
            l.width = 600.0;
        }
    }
    assert_eq!(go(&font, twice), (false, vec![30.0, 250.0, 510.0]));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_source_scales_the_thickness_and_markers_of_its_guides() {
    let dir = scratch("guide-data");
    let mut font = two_masters();
    let mut guide = Guide { x: 10.0, y: 20.0, ..Default::default() };
    guide_data::set_thickness(&mut guide, Some(20.0)).unwrap();
    guide_data::set_markers(&mut guide, &[-10.0, 30.0]).unwrap();
    font.glyph_mut("A").unwrap().layers[0].info.guides = vec![guide.clone()];
    Arc::make_mut(&mut font.masters)[0].guides = vec![guide];
    let out = dir.join("out.glyphcraft");
    // Along the horizontal guide lengths grow by 3, across it by 2, and the mirror turns the band over.
    run(&saved(&dir, &font), &out, json!({"scale": [3, -2]})).unwrap();
    let (after, _) = crate::io::open(&out, None).unwrap();
    for g in [&layer(&after, "A", "m01").info.guides[0], &after.master("m01").unwrap().guides[0]] {
        assert_eq!((g.y, guide_data::thickness(g), guide_data::markers(g)), (-40.0, Some(-40.0), vec![-30.0, 90.0]));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_source_goes_into_a_new_output_folder() {
    let dir = scratch("folder");
    let input = saved(&dir, &two_masters());
    let r = Session::new().execute("font.transform", &json!({"font": input, "rotate": 90, "outputDir": dir.join("new/deep")})).unwrap();
    assert!(Path::new(r["output"].as_str().unwrap()).exists(), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_designspace_is_not_written_over_its_own_ufos() {
    let dir = scratch("designspace");
    let input = dir.join("in.designspace");
    crate::io::save(&two_masters(), &input, crate::io::SaveFormat::Designspace).unwrap();
    let e = Session::new().execute("font.transform", &json!({"font": input, "rotate": 90})).unwrap_err().to_string();
    assert!(e.contains("would replace the input's"), "{e}");
    let (after, _) = crate::io::open(&input, None).unwrap();
    let id = after.masters[0].id.clone();
    assert!(nodes(layer(&after, "A", &id)).contains(&(200.0, 700.0)), "the input is as it was");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_glyph_table_can_swap_two_names() {
    let dir = scratch("swap");
    let input = saved(&dir, &two_masters());
    let out = dir.join("out.glyphcraft");
    let table = json!([
        {"source": ".notdef", "output": ".notdef", "x": 0, "y": 0},
        {"source": "A", "output": "B", "x": 0, "y": 0},
        {"source": "B", "output": "A", "x": 0, "y": 0}
    ]);
    run(&input, &out, json!({"glyphTable": table})).unwrap();
    let (after, _) = crate::io::open(&out, None).unwrap();
    assert_eq!(nodes(layer(&after, "B", "m01"))[2], (200.0, 700.0));
    assert!(matches!(&layer(&after, "A", "m01").shapes[0], Shape::Component(c) if c.glyph == "B"));
    let _ = std::fs::remove_dir_all(&dir);
}
